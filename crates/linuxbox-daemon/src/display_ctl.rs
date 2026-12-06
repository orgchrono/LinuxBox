#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Imperative display persistence (`/etc/linuxbox/display.json`, Kodi `guisettings.xml`, `xrandr`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, load_json_file};
use crate::display_core::{
    DisplayConfig, display_status_json, patch_guisettings_display_values, validate_and_merge_display,
};

pub const DISPLAY_JSON_PATH: &str = "/etc/linuxbox/display.json";

pub fn load_display_config() -> DisplayConfig {
    let val = load_json_file(DISPLAY_JSON_PATH);
    DisplayConfig::from_value(&val)
}

pub fn build_display_status() -> Value {
    display_status_json(&load_display_config())
}

fn save_display_config(cfg: &DisplayConfig) -> Result<(), String> {
    let val = display_status_json(cfg);
    let txt = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())? + "\n";
    atomic_write_file(DISPLAY_JSON_PATH, txt.as_bytes(), 0o644)
        .map_err(|e| format!("Failed writing {DISPLAY_JSON_PATH}: {e}"))
}

fn sync_xrandr_best_effort(rt: &RuntimeConfig, cfg: &DisplayConfig) {
    let xauth = format!("/home/{}/.Xauthority", rt.user);
    if !Path::new("/tmp/.X11-unix/X0").exists() {
        return;
    }
    let out = Command::new("su-exec")
        .args([&rt.user, "env", "DISPLAY=:0", &format!("XAUTHORITY={xauth}"), "xrandr", "--query"])
        .output();
    let Ok(res) = out else { return };
    if !res.status.success() {
        return;
    }
    let stdout = String::from_utf8_lossy(&res.stdout);
    let Some(output_name) = stdout
        .lines()
        .find(|l| l.contains(" connected"))
        .and_then(|l| l.split_whitespace().next())
    else {
        return;
    };
    let dim_factor = 1.0 - (f64::from(cfg.dim_pct.min(55)) / 100.0) * 0.7;
    let bright_factor = (f64::from(cfg.brightness) / 50.0).clamp(0.4, 1.4);
    let total_bright = (dim_factor * bright_factor).clamp(0.35, 1.35);
    let gamma = match cfg.night_mode.as_str() {
        "warm" => "1.0:0.86:0.68",
        "night" => "1.0:0.74:0.48",
        _ => "1.0:1.0:1.0",
    };
    let _ = Command::new("su-exec")
        .args([
            &rt.user,
            "env",
            "DISPLAY=:0",
            &format!("XAUTHORITY={xauth}"),
            "xrandr",
            "--output",
            output_name,
            "--brightness",
            &format!("{total_bright:.2}"),
            "--gamma",
            gamma,
        ])
        .status();
}

pub fn apply_display_patch(rt: &RuntimeConfig, patch: &Map<String, Value>) -> Result<Value, String> {
    let cur = load_display_config();
    let next = validate_and_merge_display(&cur, patch)?;
    save_display_config(&next)?;

    let gui_path = PathBuf::from(format!("/home/{}/.kodi/userdata/guisettings.xml", rt.user));
    if gui_path.is_file()
        && let Ok(raw) = fs::read_to_string(&gui_path)
    {
        let (updated, changed) =
            patch_guisettings_display_values(&raw, next.brightness, next.contrast);
        if changed {
            let _ = atomic_write_file(&gui_path, updated.as_bytes(), 0o644);
            #[cfg(target_os = "linux")]
            let _ = Command::new("chown")
                .arg(format!("{}:{}", rt.user, rt.user))
                .arg(&gui_path)
                .status();
        }
    }
    sync_xrandr_best_effort(rt, &next);
    Ok(display_status_json(&next))
}

fn run_display_patch_with_sudo(rt: &RuntimeConfig, args: &[String], patch: &Map<String, Value>) -> i32 {
    match apply_display_patch(rt, patch) {
        Ok(v) => {
            println!("{}", json!({"ok": true, "display": v}));
            0
        }
        Err(e) if e.contains("Permission denied") && std::env::var_os("LINUXBOX_SUDO_REEXEC").is_none() => {
            if let Ok(st) = Command::new("sudo")
                .args(["-n", "env", "LINUXBOX_SUDO_REEXEC=1", "/usr/local/bin/linuxbox-daemon", "display-ctl"])
                .args(args)
                .status() { st.code().unwrap_or(1) } else {
                println!("{}", json!({"ok": false, "error": e}));
                1
            }
        }
        Err(e) => {
            println!("{}", json!({"ok": false, "error": e}));
            1
        }
    }
}

pub fn run_cli(rt: &RuntimeConfig, args: &[String]) -> i32 {
    let sub = args.first().map_or("status", String::as_str);
    match sub {
        "status" => {
            println!("{}", build_display_status());
            0
        }
        "reset" => {
            let mut m = Map::new();
            m.insert("reset".into(), json!(true));
            run_display_patch_with_sudo(rt, args, &m)
        }
        "set" => {
            let mut m = Map::new();
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--brightness" => {
                        if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<i64>().ok()) {
                            m.insert("brightness".into(), json!(v));
                            i += 2;
                            continue;
                        }
                    }
                    "--contrast" => {
                        if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<i64>().ok()) {
                            m.insert("contrast".into(), json!(v));
                            i += 2;
                            continue;
                        }
                    }
                    "--dim-pct" => {
                        if let Some(v) = args.get(i + 1).and_then(|s| s.parse::<i64>().ok()) {
                            m.insert("dim_pct".into(), json!(v));
                            i += 2;
                            continue;
                        }
                    }
                    "--night-mode" => {
                        if let Some(v) = args.get(i + 1) {
                            m.insert("night_mode".into(), json!(v));
                            i += 2;
                            continue;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            run_display_patch_with_sudo(rt, args, &m)
        }
        _ => {
            eprintln!("Usage: linuxbox-daemon display-ctl <status|reset|set [--brightness N] [--contrast N] [--night-mode off|warm|night] [--dim-pct N]>");
            2
        }
    }
}
