use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Result};

use super::flash_core::{
    DetectedUsbFlashState, RockusbPlan, build_rkdeveloptool_commands, build_rockusb_plan,
    format_board_flash_hints, parse_rkdeveloptool_ld,
};
use super::sources::resolve_rkbin_loader;
use super::FlashOptions;
use crate::context::AppContext;

pub(crate) fn command_exists(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

pub(crate) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub(crate) fn to_wsl_path(p: &Path) -> String {
    let abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let raw = abs.to_string_lossy();
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    if trimmed.len() >= 2 && trimmed.as_bytes()[1] == b':' {
        let drive = (trimmed.as_bytes()[0] as char).to_ascii_lowercase();
        let rest = trimmed[2..].replace('\\', "/");
        format!("/mnt/{drive}{rest}")
    } else {
        trimmed.replace('\\', "/")
    }
}

/// Picks the first non-Docker-desktop WSL distribution name from `wsl --list --quiet` output.
#[must_use]
pub fn pick_wsl_distro_from_list(raw_bytes: &[u8]) -> Option<String> {
    let looks_utf16le = raw_bytes.starts_with(&[0xFF, 0xFE])
        || (raw_bytes.len() >= 4 && raw_bytes.len().is_multiple_of(2) && raw_bytes[1] == 0);
    let text = if looks_utf16le {
        let (pairs, _) = raw_bytes.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw_bytes).into_owned()
    };

    for raw_line in text.lines() {
        let trimmed = raw_line.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}' || c == '\0');
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "docker-desktop" || lower == "docker-desktop-data" {
            continue;
        }
        return Some(trimmed.to_string());
    }
    None
}

pub(crate) fn detect_wsl_linux_distro() -> Option<String> {
    let out = Command::new("wsl").args(["--list", "--quiet"]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    pick_wsl_distro_from_list(&out.stdout)
}

pub(crate) fn wsl_bash_command(distro: Option<&str>, script: &str) -> Command {
    let mut cmd = Command::new("wsl");
    if let Some(d) = distro {
        cmd.args(["-d", d, "--"]);
    }
    cmd.args(["bash", "-lc", script]);
    cmd
}

fn resolve_default_flash_image(ctx: &AppContext) -> PathBuf {
    let out_dir = ctx.root.join(".linuxbox/out");
    let preferred = out_dir.join(format!(
        "linuxbox-{}-{}.img",
        ctx.plan.effective_edition_id(),
        ctx.board.id
    ));
    if preferred.is_file() {
        return preferred;
    }
    let default_fallback = out_dir.join(format!("linuxbox-linuxbox-{}.img", ctx.board.id));
    if default_fallback.is_file() {
        return default_fallback;
    }
    if let Ok(entries) = fs::read_dir(&out_dir) {
        let mut imgs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("img"))
            .collect();
        imgs.sort();
        if let Some(first) = imgs.into_iter().next() {
            return first;
        }
    }
    preferred
}

fn resolve_adb_bin() -> Option<PathBuf> {
    if let Some(p) = env::var_os("ADB_BIN").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    if command_exists("adb") {
        return Some(PathBuf::from("adb"));
    }
    if cfg!(windows)
        && let Some(local) = env::var_os("LOCALAPPDATA")
    {
        let sdk_adb = PathBuf::from(local).join("Android/Sdk/platform-tools/adb.exe");
        if sdk_adb.is_file() {
            return Some(sdk_adb);
        }
    }
    None
}

fn adb_reboot_loader(ctx: &AppContext) -> Result<()> {
    if let Some(adb) = resolve_adb_bin()
        && let Ok(out) = Command::new(&adb).arg("devices").output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let ready = stdout
            .lines()
            .skip(1)
            .any(|ln| ln.split_whitespace().nth(1) == Some("device"));
        if ready {
            println!("[flash] Rebooting attached ADB device into Level 1 Loader mode...");
            let st = Command::new(&adb).args(["reboot", "bootloader"]).status()?;
            if st.success() {
                println!("[flash] Sent 'adb reboot bootloader'. Run 'linuxbox flash --probe' next.");
                return Ok(());
            }
            bail!("'adb reboot bootloader' failed with status {st}");
        }
    }

    println!("[flash] No online ADB device detected for 'adb reboot bootloader'.");
    for line in format_board_flash_hints(&ctx.board.id, &ctx.board.flash) {
        println!("{line}");
    }
    println!(
        "[flash] If LinuxBox SSH is running, you can run 'sudo /usr/local/bin/enter-loader' inside the box."
    );
    Ok(())
}

fn probe_usb_flash_state(wsl_distro: Option<&str>) -> (DetectedUsbFlashState, String) {
    let out = if cfg!(target_os = "linux") {
        Command::new("sudo").args(["rkdeveloptool", "ld"]).output().ok()
    } else if cfg!(windows) {
        wsl_bash_command(
            wsl_distro,
            "command -v rkdeveloptool >/dev/null 2>&1 && sudo rkdeveloptool ld || true",
        )
        .output()
        .ok()
    } else {
        None
    };

    let Some(res) = out else {
        return (DetectedUsbFlashState::None, String::new());
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    (parse_rkdeveloptool_ld(&text), text.trim().to_string())
}

fn format_path_for_runner(p: &Path, use_wsl: bool) -> String {
    if use_wsl {
        to_wsl_path(p)
    } else {
        p.to_string_lossy().into_owned()
    }
}

fn run_rkdeveloptool_cmds(cmds: &[Vec<String>], wsl_distro: Option<&str>) -> Result<()> {
    if cfg!(target_os = "linux") {
        for argv in cmds {
            let st = Command::new("sudo").args(argv).status()?;
            if !st.success() {
                bail!("Command 'sudo {}' failed ({st})", argv.join(" "));
            }
        }
        return Ok(());
    }
    if cfg!(windows) {
        let joined = cmds
            .iter()
            .map(|argv| {
                let quoted = argv.iter().map(|a| sh_quote(a)).collect::<Vec<_>>().join(" ");
                format!("sudo {quoted}")
            })
            .collect::<Vec<_>>()
            .join(" && ");
        let st = wsl_bash_command(wsl_distro, &joined).status()?;
        if !st.success() {
            bail!("WSL2 rkdeveloptool sequence failed ({st})");
        }
        return Ok(());
    }
    bail!("Direct rkdeveloptool execution is unsupported on this host OS")
}

fn resolve_backup_dest(ctx: &AppContext, plan: &RockusbPlan, opts: &FlashOptions) -> Result<Option<PathBuf>> {
    if plan.backup_sectors.is_none() {
        return Ok(None);
    }
    let path = opts.backup_emmc.clone().unwrap_or_else(|| {
        ctx.root
            .join(".linuxbox/backups")
            .join(format!("{}-emmc-pre-flash.img", ctx.board.id))
    });
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // Touch/truncate an empty placeholder so canonicalize inside to_wsl_path resolves cleanly.
    if !path.exists() {
        fs::File::create(&path)?;
    }
    Ok(Some(path))
}

fn print_windows_usbipd_instructions(ctx: &AppContext, image: &Path) {
    println!("==================================================================");
    println!(" USB FLASHING ON WINDOWS VIA WSL2");
    println!("==================================================================");
    for line in format_board_flash_hints(&ctx.board.id, &ctx.board.flash) {
        println!(" {line}");
    }
    println!(" 1. Attach Rockchip USB ({}) to WSL from Admin PowerShell:", ctx.board.flash.usb_vid_pid);
    println!("      usbipd list");
    println!("      usbipd bind --busid <BUSID>");
    println!("      usbipd attach --wsl --busid <BUSID>");
    println!(" 2. Install 'rkdeveloptool' in WSL and run again:");
    println!("      linuxbox flash --image \"{}\"", image.display());
    println!(" Native Windows alternative (RKDevTool / upgrade_tool):");
    println!("      {}", image.display());
    println!("==================================================================");
}

/// Flashes, probes, or enters bootloader Loader/Maskrom mode according to [`FlashOptions`].
///
/// # Errors
/// Returns an error if the image is missing, board flash SSOT rejects the mode, or flashing fails.
pub fn run_flash_with_options(ctx: &AppContext, opts: &FlashOptions) -> Result<()> {
    if opts.enter_loader {
        adb_reboot_loader(ctx)?;
        if !opts.probe && opts.image.is_none() {
            return Ok(());
        }
    }

    let wsl_distro = if cfg!(windows) { detect_wsl_linux_distro() } else { None };
    let (detected, ld_raw) = probe_usb_flash_state(wsl_distro.as_deref());

    if opts.probe {
        for line in format_board_flash_hints(&ctx.board.id, &ctx.board.flash) {
            println!("{line}");
        }
        println!("[flash] USB state : {}", detected.label());
        if !ld_raw.is_empty() {
            println!("[flash] rkdeveloptool ld: {ld_raw}");
        }
        return Ok(());
    }

    let default_img = resolve_default_flash_image(ctx);
    let image = opts.image.as_deref().unwrap_or(&default_img);
    if !image.is_file() {
        bail!("Flash image not found at '{}'. Run 'linuxbox build' or pass --image.", image.display());
    }

    if detected == DetectedUsbFlashState::None {
        if cfg!(windows) {
            print_windows_usbipd_instructions(ctx, image);
            return Ok(());
        }
        for line in format_board_flash_hints(&ctx.board.id, &ctx.board.flash) {
            eprintln!("{line}");
        }
        bail!("No Rockchip Loader/Maskrom USB device detected");
    }

    let plan = match build_rockusb_plan(&ctx.board.flash, opts.mode, detected, !opts.no_backup) {
        Ok(p) => p,
        Err(msg) => bail!("{msg}"),
    };
    let loader_path = if plan.needs_miniloader {
        Some(
            resolve_rkbin_loader(ctx)?
                .ok_or_else(|| anyhow::anyhow!("Maskrom mode requires sources.toml [rkbin] miniloader"))?,
        )
    } else {
        None
    };
    let backup_path = resolve_backup_dest(ctx, &plan, opts)?;

    let use_wsl = cfg!(windows);
    let ldr_str = loader_path.as_deref().map(|p| format_path_for_runner(p, use_wsl));
    let bkp_str = backup_path.as_deref().map(|p| format_path_for_runner(p, use_wsl));
    let img_str = format_path_for_runner(image, use_wsl);
    let cmds = match build_rkdeveloptool_commands(&plan, ldr_str.as_deref(), bkp_str.as_deref(), &img_str) {
        Ok(c) => c,
        Err(msg) => bail!("{msg}"),
    };

    println!("[flash] Detected: {} -> executing {} step(s)...", plan.effective_state.label(), cmds.len());
    run_rkdeveloptool_cmds(&cmds, wsl_distro.as_deref())?;
    println!("[flash] Write complete! Unplug the USB A-to-A cable before powering on TV.");
    Ok(())
}

/// Flashes the default or specified OS image with automatic Loader/Maskrom detection.
///
/// # Errors
/// Returns an error if the image is missing or flashing fails.
pub fn run_flash(ctx: &AppContext, image_opt: Option<&Path>) -> Result<()> {
    let opts = FlashOptions {
        image: image_opt.map(Path::to_path_buf),
        ..FlashOptions::default()
    };
    run_flash_with_options(ctx, &opts)
}
