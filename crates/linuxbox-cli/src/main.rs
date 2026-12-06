//! Entrypoint & command dispatcher for the `linuxbox` host CLI.

mod cli_args;

use std::env;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{CommandFactory, Parser};

use cli_args::{Cli, Commands, SchemaAction};
use linuxbox_cli::board_probe::{handle_board, handle_dev};
use linuxbox_cli::builder_cmd::{BuildOptions, FlashOptions, run_build_with_options, run_flash_with_options};
use linuxbox_cli::context::AppContext;
use linuxbox_cli::daemon_build::{build_daemon_for_arch, musl_target_for_arch};
use linuxbox_cli::discover::discover_box;
use linuxbox_cli::dtb::extract_dtbs_from_image;
use linuxbox_cli::init_cmd::{InitOptions, run_init};
use linuxbox_cli::ir_cmd::handle_ir;
use linuxbox_cli::leds::handle_leds;
use linuxbox_cli::logs::capture_logs;
use linuxbox_cli::mcp::run_mcp_stdio;
use linuxbox_cli::patch_dtb_cmd::run_patch_dtb;
use linuxbox_cli::pipeline::{PipelineOptions, run_pipeline};
use linuxbox_cli::remote_cmd::run_remote;
use linuxbox_cli::screen::run_screen;
use linuxbox_cli::sources_cmd::run_sources;
use linuxbox_cli::ssh::{resolve_ssh_target, run_interactive_ssh};
use linuxbox_cli::stage::render_to_dir;
use linuxbox_cli::test_suite::run_ssh_tests;
use linuxbox_cli::tui::run_tui;
use linuxbox_cli::uart::run_uart_monitor;
use linuxbox_i18n::{MsgKey, detect_locale, set_locale, tf};
use linuxbox_schema::{DEFAULTS, export_json_schemas};

#[inline(never)]
fn with_ctx<F>(
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
    f: F,
) -> Result<()>
where
    F: FnOnce(&mut AppContext) -> Result<()>,
{
    let mut ctx = AppContext::load(root_opt, cfg_opt)?;
    let has_explicit_lang = cli_lang.is_some()
        || env::var("LINUXBOX_LANG")
            .is_ok_and(|v| !v.trim().is_empty());
    if !has_explicit_lang {
        set_locale(detect_locale(
            None,
            Some(&ctx.config.desktop.locale),
            &DEFAULTS.defaults.lang,
        ));
    }
    f(&mut ctx)
}

fn dispatch_catalog_and_ota(
    cmd: Commands,
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
) -> Result<()> {
    match cmd {
        Commands::Init {
            edition,
            board,
            remote,
            profiles,
            user,
            hostname,
            ssh_pubkey,
            ssh_password,
            led_preset,
            out,
            force,
        } => {
            let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
            let defaults = InitOptions::default();
            let opts = InitOptions {
                edition: edition.unwrap_or(defaults.edition),
                board: board.unwrap_or(defaults.board),
                remote,
                profiles: profiles.unwrap_or(defaults.profiles),
                user: user.unwrap_or(defaults.user),
                hostname: hostname.unwrap_or(defaults.hostname),
                ssh_pubkey,
                ssh_password,
                led_preset: led_preset.unwrap_or(defaults.led_preset),
                out: out.unwrap_or(defaults.out),
                force,
            };
            let _ = run_init(&root, &opts)?;
        }
        Commands::Validate => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let profiles_str = ctx.profiles.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ");
            println!(
                "{}",
                tf(
                    MsgKey::CliValidateOk,
                    &[
                        ("path", &ctx.config_path.display().to_string()),
                        ("edition", ctx.plan.effective_edition_id()),
                        ("board", &ctx.board.id),
                        ("soc", &ctx.board.soc),
                        ("ram_mb", &ctx.board.ram_mb.to_string()),
                        ("profiles", &profiles_str),
                        ("led_count", &ctx.board.leds.len().to_string()),
                    ],
                )
            );
            Ok(())
        })?,
        Commands::Sources { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| run_sources(ctx, action))?,
        Commands::Schema { action } => match action {
            SchemaAction::Export { out } => {
                let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
                let target = if out.is_absolute() { out } else { root.join(out) };
                for f in export_json_schemas(&target)? {
                    println!("{}", tf(MsgKey::CliSchemaWritten, &[("path", &f.display().to_string())]));
                }
            }
        },
        Commands::Render { out } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let out_rel = out.unwrap_or_else(|| PathBuf::from(&DEFAULTS.paths.stage_relpath));
            let target = if out_rel.is_absolute() { out_rel } else { ctx.root.join(&out_rel) };
            render_to_dir(ctx, &target)?;
            println!("{}", tf(MsgKey::CliRenderDone, &[("path", &target.display().to_string())]));
            Ok(())
        })?,
        Commands::Deploy {
            host,
            plan,
            skip_packages,
            skip_tests,
            no_rollback,
            force_x_restart,
            suite,
            from,
            to,
        } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let opts = PipelineOptions {
                host,
                plan_only: plan,
                skip_packages,
                skip_tests,
                no_rollback,
                force_x_restart,
                suite,
                from,
                to,
            };
            let _ = run_pipeline(ctx, &opts)?;
            Ok(())
        })?,
        Commands::Ota { host, dry_run, out, full } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let opts = linuxbox_cli::ota::OtaOptions { full, ..Default::default() };
            let _ = linuxbox_cli::ota::run_ota_with_options(ctx, host.as_deref(), dry_run, out.as_deref(), &opts, false)?;
            Ok(())
        })?,
        other => return dispatch_device_and_build(other, root_opt, cfg_opt, cli_lang),
    }
    Ok(())
}

fn dispatch_device_and_build(
    cmd: Commands,
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
) -> Result<()> {
    match cmd {
        Commands::Discover { subnet } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let _ = discover_box(ctx, subnet.as_deref())?;
            Ok(())
        })?,
        Commands::Ssh { host } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let ip = resolve_ssh_target(host.as_deref(), &ctx.config.device, &ctx.state.last_discovered_ip);
            run_interactive_ssh(&ip, &ctx.config.device, None)
        })?,
        Commands::Logs { host, out } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let _ = capture_logs(ctx, host.as_deref(), out.as_deref())?;
            Ok(())
        })?,
        Commands::Test { host, suite, json, out } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let _ = run_ssh_tests(ctx, host.as_deref(), suite, json, out.as_deref())?;
            Ok(())
        })?,
        Commands::Leds { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_leds(ctx, action))?,
        Commands::Uart { port, baud } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            run_uart_monitor(ctx, port.as_deref(), baud)
        })?,
        Commands::ExtractDtb { image, out, max } => {
            let root = linuxbox_cli::context::resolve_repo_root(root_opt)?;
            let out_rel = out.unwrap_or_else(|| PathBuf::from(&DEFAULTS.paths.out_relpath).join("extracted_dtb"));
            let target = if out_rel.is_absolute() { out_rel } else { root.join(out_rel) };
            let (dtbs, rep) = extract_dtbs_from_image(&image, &target, max)?;
            println!(
                "{}",
                tf(
                    MsgKey::CliExtractDtbDone,
                    &[
                        ("count", &dtbs.len().to_string()),
                        ("out", &target.display().to_string()),
                        ("report", &rep.display().to_string()),
                    ],
                )
            );
        }
        Commands::Build { target, runner, base_image, rootfs_cache, uboot_fdt, compress } => {
            with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
                let opts = BuildOptions { rootfs_cache, uboot_fdt, compress };
                run_build_with_options(ctx, target, runner, base_image.as_deref(), &opts)
            })?;
        }
        Commands::Flash {
            image,
            mode,
            probe,
            enter_loader,
            backup_emmc,
            no_backup,
        } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let opts = FlashOptions {
                image,
                mode: mode.into(),
                probe,
                enter_loader,
                backup_emmc,
                no_backup,
            };
            run_flash_with_options(ctx, &opts)
        })?,
        Commands::Screen { host, mode, out, obs_url } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            run_screen(ctx, host.as_deref(), mode, out.as_deref(), obs_url.as_deref())?;
            Ok(())
        })?,
        Commands::Ir { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_ir(ctx, action))?,
        Commands::Board { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_board(ctx, action))?,
        Commands::Dev { action } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| handle_dev(ctx, action))?,
        Commands::BuildDaemon { arch } => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| {
            let target_arch = arch.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&ctx.board.arch);
            let triple = musl_target_for_arch(target_arch).ok_or_else(|| {
                anyhow::anyhow!("Unsupported target architecture '{target_arch}' for static linuxbox-daemon build")
            })?;
            let bin_path = build_daemon_for_arch(&ctx.root, target_arch)?;
            let size = std::fs::metadata(&bin_path).map_or(0, |m| m.len());
            println!("Built linuxbox-daemon ({triple}, {size} bytes): {}", bin_path.display());
            Ok(())
        })?,
        Commands::PatchDtb(args) => run_patch_dtb(&args)?,
        Commands::Remote(args) => with_ctx(root_opt, cfg_opt, cli_lang, |ctx| run_remote(ctx, &args))?,
        Commands::Mcp => run_mcp_stdio(root_opt, cfg_opt)?,
        _ => unreachable!(),
    }
    Ok(())
}

#[inline(never)]
fn run_tui_or_help(
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
) -> Result<()> {
    if !std::io::stdout().is_terminal() {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    }
    with_ctx(root_opt, cfg_opt, cli_lang, |_| Ok(()))?;
    run_tui(root_opt, cfg_opt)
}

#[inline(never)]
fn dispatch(
    cmd: Commands,
    root_opt: Option<&Path>,
    cfg_opt: Option<&Path>,
    cli_lang: Option<&str>,
) -> Result<()> {
    match cmd {
        Commands::Tui => run_tui_or_help(root_opt, cfg_opt, cli_lang),
        other => {
            dispatch_catalog_and_ota(other, root_opt, cfg_opt, cli_lang)?;
            Ok(())
        }
    }
}

#[cfg(windows)]
fn init_windows_utf8_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetConsoleOutputCP(wCodePageID: u32) -> i32;
        fn SetConsoleCP(wCodePageID: u32) -> i32;
    }
    // SAFETY: Standard Win32 console initialization to UTF-8 (CP 65001) to prevent mojibake.
    unsafe {
        let _ = SetConsoleOutputCP(65001);
        let _ = SetConsoleCP(65001);
    }
}

fn main() -> Result<()> {
    #[cfg(windows)]
    init_windows_utf8_console();

    if env::var("LINUXBOX_ASKPASS_ACTIVE").as_deref() == Ok("1")
        || env::var("BTV_ASKPASS_ACTIVE").as_deref() == Ok("1")
    {
        if let Ok(secret) = env::var("LINUXBOX_ASKPASS_SECRET").or_else(|_| env::var("BTV_ASKPASS_SECRET")) {
            println!("{secret}");
        }
        return Ok(());
    }

    let cli = Cli::parse();
    if cli.internal_askpass {
        if let Ok(secret) = env::var("LINUXBOX_ASKPASS_SECRET").or_else(|_| env::var("BTV_ASKPASS_SECRET")) {
            println!("{secret}");
        }
        return Ok(());
    }

    set_locale(detect_locale(cli.lang.as_deref(), None, &DEFAULTS.defaults.lang));
    let root_opt = cli.root.as_deref();
    let cfg_opt = cli.config.as_deref();
    let cli_lang = cli.lang.as_deref();

    let Some(cmd) = cli.command else {
        return run_tui_or_help(root_opt, cfg_opt, cli_lang);
    };

    dispatch(cmd, root_opt, cfg_opt, cli_lang)
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
