pub mod calibrate;
pub mod cli;
pub mod ops;
pub mod toml_fmt;

use std::fmt::Write as _;

use anyhow::{bail, Result};
use linuxbox_schema::{load_toml, BoardSpec};

use crate::context::AppContext;
use crate::discover::pick_target_host;
use crate::led_vision::{run_camera_calibration, CameraCalibOptions};
use crate::ssh::run_interactive_ssh;

pub use calibrate::apply_calibration_json_to_board_toml;
pub use cli::LedsAction;
use calibrate::{parse_pins_tuples, resolve_board_toml_path, save_and_maybe_apply_calibration};
use ops::{
    run_gen_dts, run_led_ssh_query, run_led_status, run_synced_privileged_led_cmd,
    sync_led_script_and_conf,
};

fn validate_ident(label: &str, val: &str) -> Result<()> {
    if val.is_empty()
        || !val
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        bail!("Invalid {label} '{val}': use ASCII letters, digits, '_' or '-'");
    }
    Ok(())
}

fn interactive_electrical_probe_cmd(ctx: &AppContext) -> String {
    let base = format!(
        "{} led-ctl --electrical-probe",
        linuxbox_schema::DEFAULTS.paths.daemon_bin
    );
    if ctx.config.device.user == "root" {
        base
    } else {
        format!("sudo {base}")
    }
}

// CLI calibration action options unpacked directly from `LedsAction::Calibrate`.
#[allow(clippy::struct_excessive_bools)]
struct CalibrateReq {
    host: Option<String>,
    all_free: bool,
    binary: bool,
    window: String,
    pins: Option<String>,
    camera: Option<String>,
    settle_ms: u64,
    apply_board: bool,
    out: Option<std::path::PathBuf>,
}

fn handle_calibrate_action(
    ctx: &mut AppContext,
    req: CalibrateReq,
    quiet: bool,
    captured: &mut String,
) -> Result<()> {
    let win_norm = req.window.trim().to_ascii_lowercase();
    if !matches!(win_norm.as_str(), "all" | "power" | "net" | "ir") {
        bail!("Invalid --window '{}': expected all, power, net, or ir", req.window);
    }
    let parsed_tuples = match req.pins.as_deref() {
        Some(raw) => Some(parse_pins_tuples(raw, &ctx.board.soc)?),
        None => None,
    };
    let ip = pick_target_host(ctx, req.host.as_deref(), quiet)?;
    sync_led_script_and_conf(ctx, &ip)?;

    if let Some(cam_url) = req.camera {
        let opts = CameraCalibOptions {
            host: ip,
            window: win_norm,
            explicit_pins: parsed_tuples,
            all_free: req.all_free,
            camera_url: cam_url,
            settle_ms: req.settle_ms,
        };
        let (payload, cam_log) = run_camera_calibration(ctx, &opts, quiet)?;
        captured.push_str(&cam_log);
        let json_pretty = serde_json::to_string_pretty(&payload)?;
        save_and_maybe_apply_calibration(ctx, &json_pretty, req.apply_board, req.out, quiet, captured)?;
    } else {
        let _ = (req.settle_ms, &win_norm, &parsed_tuples, req.all_free, req.binary, req.apply_board, &req.out);
        let msg = "[leds] Native calibration requires --camera <URL> (GPIO RPC). Running native electrical probe...";
        let _ = writeln!(captured, "{msg}");
        if !quiet {
            println!("{msg}");
        }
        let cmd = interactive_electrical_probe_cmd(ctx);
        run_interactive_ssh(&ip, &ctx.config.device, Some(&cmd))?;
    }
    Ok(())
}

/// Executes `linuxbox leds` and returns captured log output.
///
/// # Errors
/// Returns an error if validation, SSH transfer, or LED controller invocation fails.
pub fn handle_leds_capture(
    ctx: &mut AppContext,
    action: LedsAction,
    quiet: bool,
) -> Result<String> {
    let mut captured = String::new();
    match action {
        LedsAction::GenDts { out } => run_gen_dts(ctx, out, quiet, &mut captured)?,
        LedsAction::Status { host } => run_led_status(ctx, host.as_deref(), quiet, &mut captured)?,
        LedsAction::Inspect { host, json } => {
            let flag = if json { "--inspect-json" } else { "--inspect" };
            run_synced_privileged_led_cmd(ctx, host.as_deref(), flag, "LED inspect failed", quiet, &mut captured)?;
        }
        LedsAction::ElectricalProbe { host, all_free, json } => {
            let flag = if json { "--electrical-probe-json" } else { "--electrical-probe" };
            let extra = if all_free { " --all-free" } else { "" };
            run_synced_privileged_led_cmd(
                ctx, host.as_deref(), &format!("{flag}{extra}"), "LED electrical-probe failed", quiet, &mut captured,
            )?;
        }
        LedsAction::Set { host, power_mode, intensity, net_mode } => {
            validate_ident("power_mode", &power_mode)?;
            validate_ident("net_mode", &net_mode)?;
            let args = format!("--mode {power_mode} {} {net_mode}", intensity.clamp(5, 100));
            run_synced_privileged_led_cmd(ctx, host.as_deref(), &args, "Failed to set LED mode", quiet, &mut captured)?;
            let msg = format!("[leds] Applied: power_mode={power_mode}, intensity={intensity}%, net_mode={net_mode}");
            let _ = writeln!(captured, "{msg}");
            if !quiet { println!("{msg}"); }
        }
        LedsAction::State { host, name } => {
            validate_ident("state", &name)?;
            run_synced_privileged_led_cmd(
                ctx, host.as_deref(), &format!("--state {name}"), &format!("Failed to set LED state '{name}'"), quiet, &mut captured,
            )?;
        }
        LedsAction::Semantic { host, role } => {
            let normalized = role.trim().to_ascii_lowercase();
            let flag = match normalized.as_str() {
                "booting" | "online" | "wake" | "busy" | "warning" | "standby" | "shutdown" | "night" | "all-off" => normalized.as_str(),
                "all_off" => "all-off",
                _ => bail!("Invalid semantic LED role '{role}': expected booting, online, wake, busy, warning, standby, shutdown, night, or all-off"),
            };
            run_synced_privileged_led_cmd(
                ctx, host.as_deref(), &format!("--{flag}"), &format!("Failed to apply semantic LED role '{flag}'"), quiet, &mut captured,
            )?;
            let msg = format!("[leds] Applied semantic role: {flag}");
            let _ = writeln!(captured, "{msg}");
            if !quiet { println!("{msg}"); }
        }
        LedsAction::Preset { host, name, list } => {
            if list || name.is_none() {
                let ip = pick_target_host(ctx, host.as_deref(), quiet)?;
                sync_led_script_and_conf(ctx, &ip)?;
                run_led_ssh_query(ctx, &ip, "--list-presets", quiet, &mut captured, Some("Failed to list LED presets"))?;
            } else if let Some(preset_name) = name {
                let normalized = preset_name.trim().to_ascii_lowercase();
                validate_ident("preset", &normalized)?;
                run_synced_privileged_led_cmd(
                    ctx, host.as_deref(), &format!("--preset {normalized}"), &format!("Failed to apply LED preset '{normalized}'"), quiet, &mut captured,
                )?;
            }
        }
        LedsAction::TestCycle { host, delay, group } => {
            let g_norm = group.trim().to_ascii_lowercase();
            if !matches!(g_norm.as_str(), "all" | "power" | "net") {
                bail!("Invalid group '{group}': expected all, power, or net");
            }
            let clamped = delay.clamp(0.2, 10.0);
            run_synced_privileged_led_cmd(
                ctx, host.as_deref(), &format!("--test-cycle {clamped:.1} {g_norm}"), "LED test-cycle failed", quiet, &mut captured,
            )?;
        }
        LedsAction::Calibrate { host, all_free, binary, window, pins, camera, settle_ms, apply_board, out } => {
            let req = CalibrateReq { host, all_free, binary, window, pins, camera, settle_ms, apply_board, out };
            handle_calibrate_action(ctx, req, quiet, &mut captured)?;
        }
        LedsAction::Import { file, board } => {
            let board_id = board.as_deref().unwrap_or(&ctx.board.id);
            let board_toml = resolve_board_toml_path(&ctx.root.join("boards"), board_id)?;
            let board_spec: BoardSpec = load_toml(&board_toml)?;
            let mut tmp_cfg = ctx.config.clone();
            tmp_cfg.board = board_spec.id;
            let count = apply_calibration_json_to_board_toml(&board_toml, &file, &tmp_cfg, &ctx.profiles)?;
            let msg = format!("[leds] Imported {count} [[led_states]] entries from '{}' into '{}'", file.display(), board_toml.display());
            let _ = writeln!(captured, "{msg}");
            if !quiet { println!("{msg}"); }
        }
        LedsAction::Probe { host } => {
            let ip = pick_target_host(ctx, host.as_deref(), quiet)?;
            sync_led_script_and_conf(ctx, &ip)?;
            let cmd = interactive_electrical_probe_cmd(ctx);
            run_interactive_ssh(&ip, &ctx.config.device, Some(&cmd))?;
        }
    }
    Ok(captured)
}

/// Executes `linuxbox leds` writing output directly to stdout/stderr.
///
/// # Errors
/// Returns an error if validation, SSH transfer, or LED controller invocation fails.
pub fn handle_leds(ctx: &mut AppContext, action: LedsAction) -> Result<()> {
    handle_leds_capture(ctx, action, false).map(|_| ())
}
