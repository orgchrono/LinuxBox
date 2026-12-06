pub mod match_board;
pub mod probe;
pub mod profiles;
pub mod types;

use std::fs;

use anyhow::Result;

use crate::context::AppContext;
use crate::discover::pick_target_host;

pub use match_board::{
    format_board_scaffold_toml, list_boards_summary, match_boards_against_probe,
};
pub use types::{
    BoardAction, BoardMatch, BoardProbeReport, BoardSummary, DevAction, ProbeInspectJson,
    ProbeLedPin,
};
use probe::{fetch_remote_exported_toml, probe_host_report, run_dev_toggle};
use profiles::classify_arm_profile;

fn print_board_matches(matches: &[BoardMatch], limit: usize) {
    for m in matches.iter().take(limit) {
        let id_pad = format!("{:<20}", m.id);
        let score_pad = format!("{:>3}", m.score);
        println!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::CliBoardMatchLine,
                &[
                    ("id", &id_pad),
                    ("score", &score_pad),
                    ("reasons", &m.reasons.join(", ")),
                ],
            )
        );
    }
}

/// Executes the `linuxbox board` CLI subcommand.
///
/// # Errors
/// Returns an error if reading SSOT boards or probing over SSH fails.
pub fn handle_board(ctx: &mut AppContext, action: BoardAction) -> Result<()> {
    match action {
        BoardAction::List => {
            let rows = list_boards_summary(&ctx.root.join("boards"))?;
            println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliBoardTableHeader));
            println!("{}", "-".repeat(86));
            for r in rows {
                println!(
                    "{:<18} {:<10} {:>4}MB  {:<18} {:<16} {:>4} {:>5}",
                    r.id, r.soc, r.ram_mb, r.storage, r.remote, r.led_count, r.protected_count
                );
            }
        }
        BoardAction::Probe { host, out } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            let rep = probe_host_report(ctx, &ip)?;

            println!(
                "{}",
                linuxbox_i18n::tf(linuxbox_i18n::MsgKey::CliBoardProbeHeader, &[("host", &ip)])
            );
            println!("  Model      : {}", rep.model);
            if !rep.soc.is_empty() {
                println!("  SoC/Arch   : {} ({}) | {} ({})", rep.soc, rep.soc_family, rep.arch, rep.uname_arch);
            }
            println!("  Compatible : {}", rep.compatible.join(", "));
            println!("  RAM        : {} MiB", rep.ram_mb);
            println!("  Storage    : {}", rep.blocks.join(", "));
            println!(
                "  Network    : {} | OUIs: {} | BT: {}",
                rep.net_ifaces.join(", "),
                rep.mac_ouis.join(", "),
                rep.bt_adapters.join(", ")
            );
            if !rep.wifi_hints.is_empty() {
                println!("  Wi-Fi/SDIO : {}", rep.wifi_hints.join(", "));
            }
            println!("  ALSA Cards : {}", rep.alsa_cards.join(" | "));
            println!("  Inputs     : {}", rep.input_devices.join(" | "));
            if let Some(ref insp) = rep.led_inspect {
                println!(
                    "  GPIO Insp  : protected={} | known_leds={} | free_unclaimed={}",
                    insp.protected.len(),
                    insp.known_leds.len(),
                    insp.free_unclaimed.len()
                );
            }
            if let Ok(matches) = match_boards_against_probe(&ctx.root.join("boards"), &rep) {
                print_board_matches(&matches, 3);
            }
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let scaffold = format_board_scaffold_toml(&rep);
                fs::write(&out_path, scaffold.replace("\r\n", "\n"))?;
                println!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::CliBoardProbeSaved,
                        &[("path", &out_path.display().to_string())],
                    )
                );
            }
        }
        BoardAction::Match { host } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            let rep = probe_host_report(ctx, &ip)?;
            let matches = match_boards_against_probe(&ctx.root.join("boards"), &rep)?;
            println!(
                "{}",
                linuxbox_i18n::tf(linuxbox_i18n::MsgKey::CliBoardProbeHeader, &[("host", &ip)])
            );
            print_board_matches(&matches, usize::MAX);
        }
    }
    Ok(())
}

/// Executes the `linuxbox dev` CLI subcommand.
///
/// # Errors
/// Returns an error if probing or toggling device developer state via SSH fails.
pub fn handle_dev(ctx: &mut AppContext, action: DevAction) -> Result<()> {
    match action {
        DevAction::Status { host } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            let rep = probe_host_report(ctx, &ip)?;
            let dev = rep.dev_mode.as_ref();
            let flag = |k: &str| dev.and_then(|v| v.get(k)).and_then(serde_json::Value::as_bool).unwrap_or(false);
            let enabled = flag("enabled");
            let adb_on = enabled && flag("adb_enabled");
            let osd_on = enabled && flag("kodi_debug_osd");
            let plat = classify_arm_profile(&rep);
            let soc = if rep.soc.is_empty() { plat.soc } else { rep.soc.as_str() };
            let arch = if rep.arch.is_empty() { plat.arch } else { rep.arch.as_str() };
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliDevStatusLine,
                    &[
                        ("host", &ip),
                        ("enabled", &enabled.to_string()),
                        ("soc", soc),
                        ("arch", arch),
                    ],
                )
            );
            let adb_port = linuxbox_schema::DEFAULTS.network.adb_tcp_port;
            println!(
                "  ADB TCP    : {}",
                if adb_on { format!("ON (adb connect {ip}:{adb_port})") } else { "OFF".to_string() }
            );
            println!("  Kodi OSD   : {}", if osd_on { "ON" } else { "OFF" });
        }
        DevAction::Enable { host, kodi_osd, adb } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            let patch = serde_json::json!({
                "enabled": true,
                "kodi_debug_osd": kodi_osd,
                "adb_enabled": adb,
            })
            .to_string();
            run_dev_toggle(ctx, &ip, &format!("'--dev-set', {patch:?}"))?;
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliDevToggled,
                    &[("host", &ip), ("state", "enabled")],
                )
            );
            if adb {
                println!("  ADB TCP    : adb connect {ip}:{}", linuxbox_schema::DEFAULTS.network.adb_tcp_port);
            }
        }
        DevAction::Disable { host } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            run_dev_toggle(ctx, &ip, "'--dev-disable'")?;
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliDevToggled,
                    &[("host", &ip), ("state", "disabled")],
                )
            );
        }
        DevAction::Probe { host } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            let rep = probe_host_report(ctx, &ip)?;
            println!("{}", serde_json::to_string_pretty(&rep)?);
        }
        DevAction::ExportRemote {
            host,
            remote_id,
            out,
        } => {
            let ip = pick_target_host(ctx, host.as_deref(), true)?;
            let toml_txt = fetch_remote_exported_toml(ctx, &ip, &remote_id)?;
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(&out_path, &toml_txt)?;
                println!(
                    "{}",
                    linuxbox_i18n::tf(
                        linuxbox_i18n::MsgKey::CliIrCaptureSaved,
                        &[("path", &out_path.display().to_string())],
                    )
                );
            } else {
                print!("{toml_txt}");
            }
        }
    }
    Ok(())
}
