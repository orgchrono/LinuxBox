//! Imperative shell for extlinux.conf synchronization and Kodi JSON-RPC ping check.

use std::fs;
use std::path::Path;

use crate::common::{RuntimeConfig, atomic_write_file, kodi_jsonrpc, parse_env_file, read_trimmed};
use crate::extlinux_core::sync_extlinux_text;

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let mut cma_mb: u32 = 128;
    let mut include_linuxtv = false;
    let mut timeout_override: Option<u32> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--cma-mb" => {
                if let Some(val) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    cma_mb = val.clamp(32, 512);
                    i += 2;
                    continue;
                }
            }
            "--include-linuxtv" => {
                include_linuxtv = true;
            }
            "--timeout-ds" => {
                if let Some(val) = args.get(i + 1).and_then(|s| s.parse::<u32>().ok()) {
                    timeout_override = Some(val.clamp(1, 100));
                    i += 2;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let timeout_ds = timeout_override.unwrap_or_else(|| {
        fs::read_to_string("/etc/linuxbox/runtime.env")
            .ok()
            .and_then(|raw| parse_env_file(&raw).get("LINUXBOX_BOOT_TIMEOUT_DS")?.parse::<u32>().ok())
            .map_or(10, |v| v.clamp(1, 100))
    });

    let default_mode = read_trimmed("/etc/linuxbox/default-mode")
        .filter(|s| !s.is_empty())
        .or_else(|| read_trimmed("/etc/btv/default-mode").filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "linuxtv".into());

    let mut parts = Vec::new();
    for path_str in ["/extlinux/extlinux.conf", "/boot/extlinux/extlinux.conf"] {
        let p = Path::new(path_str);
        if !p.is_file() {
            parts.push(format!("{path_str}=absent"));
            continue;
        }
        let Ok(raw) = fs::read_to_string(p) else {
            parts.push(format!("{path_str}=read_error"));
            continue;
        };
        match sync_extlinux_text(&raw, cma_mb, include_linuxtv, &default_mode, timeout_ds) {
            Err(status) => parts.push(format!("{path_str}={status}")),
            Ok(None) => parts.push(format!("{path_str}=unchanged")),
            Ok(Some(updated)) => {
                #[cfg(unix)]
                let mode = {
                    use std::os::unix::fs::PermissionsExt;
                    fs::metadata(p).map_or(0o644, |m| m.permissions().mode() & 0o777)
                };
                #[cfg(not(unix))]
                let mode = 0o644;
                if atomic_write_file(p, updated.as_bytes(), mode).is_err() {
                    parts.push(format!("{path_str}=write_error"));
                } else {
                    parts.push(format!("{path_str}=updated"));
                }
            }
        }
    }
    let _ = cfg;
    println!("OK: extlinux sync ({})", parts.join(", "));
    0
}

pub fn run_kodi_ping(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let timeout_ms = args
        .windows(2)
        .find_map(|w| if w[0] == "--timeout-ms" { w[1].parse::<u64>().ok() } else { None })
        .unwrap_or(1500)
        .clamp(200, 10_000);
    match kodi_jsonrpc(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, "JSONRPC.Ping", None, timeout_ms) {
        Ok(v) if v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("pong")) => {
            println!("pong");
            0
        }
        _ => 1,
    }
}

/// Gracefully stops active Kodi players (saving resume bookmarks) and requests `Application.Quit`.
pub fn run_kodi_graceful_stop(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let total_ms = args
        .windows(2)
        .find_map(|w| if w[0] == "--timeout-ms" { w[1].parse::<u64>().ok() } else { None })
        .unwrap_or(7000)
        .clamp(1500, 15_000);
    let started = std::time::Instant::now();
    let deadline = std::time::Duration::from_millis(total_ms);

    let Ok(players_val) = kodi_jsonrpc(
        &cfg.kodi_rpc_host,
        cfg.kodi_rpc_port,
        "Player.GetActivePlayers",
        None,
        800,
    ) else {
        println!("OK: kodi graceful stop (kodi offline)");
        return 0;
    };

    let mut stopped_players = 0usize;
    if let Some(arr) = players_val.as_array() {
        for item in arr {
            if let Some(pid) = item.get("playerid").and_then(serde_json::Value::as_i64) {
                let _ = kodi_jsonrpc(
                    &cfg.kodi_rpc_host,
                    cfg.kodi_rpc_port,
                    "Player.Stop",
                    Some(serde_json::json!({ "playerid": pid })),
                    1200,
                );
                stopped_players += 1;
            }
        }
    }

    if stopped_players > 0 {
        let stop_wait_cap = std::time::Duration::from_millis(3000);
        while started.elapsed() < deadline && started.elapsed() < stop_wait_cap {
            let still_active = kodi_jsonrpc(
                &cfg.kodi_rpc_host,
                cfg.kodi_rpc_port,
                "Player.GetActivePlayers",
                None,
                500,
            )
            .ok()
            .and_then(|v| v.as_array().map(|a| !a.is_empty()))
            .unwrap_or(false);
            if !still_active {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    let quit_sent = kodi_jsonrpc(
        &cfg.kodi_rpc_host,
        cfg.kodi_rpc_port,
        "Application.Quit",
        None,
        1000,
    )
    .is_ok();

    let mut exited = !quit_sent;
    while started.elapsed() < deadline {
        if kodi_jsonrpc(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, "JSONRPC.Ping", None, 400).is_err()
        {
            exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    println!(
        "OK: kodi graceful stop (stopped_players={stopped_players}, quit={})",
        if exited { "ok" } else { "pending" }
    );
    0
}

pub fn run_playback_plan(args: &[String]) -> i32 {
    let val_after = |f: &str| args.windows(2).find_map(|w| if w[0] == f { Some(w[1].as_str()) } else { None });
    if let Some(ch) = val_after("--chapter") {
        if let Some(kind) = crate::playback_markers_core::classify_chapter_name(ch) {
            println!("{kind}");
        }
        return 0;
    }
    let raw = if let Some(json_arg) = val_after("--json") {
        json_arg.to_string()
    } else if args.iter().any(|a| a == "--stdin") {
        use std::io::Read;
        let mut buf = String::new();
        if std::io::stdin().read_to_string(&mut buf).is_err() {
            return 1;
        }
        buf
    } else {
        eprintln!("Usage: linuxbox-daemon playback-plan <--json <payload> | --stdin | --chapter <name>>");
        return 2;
    };
    let Ok(input) = crate::playback_markers_core::parse_plan_input_json(&raw) else {
        eprintln!("Invalid playback-plan JSON");
        return 1;
    };
    let plan = crate::playback_markers_core::build_playback_plan(&input);
    println!("{}", crate::playback_markers_core::plan_to_json(&plan));
    0
}
