//! Imperative Nura OS desktop launcher shell (`desktop-ctl`).

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, find_in_path, spawn_detached};
use crate::desktop_core::{DesktopAction, build_menu_catalog, resolve_desktop_action, terminal_cmd};
use crate::perf_hud::{is_perf_hud_enabled, toggle_perf_hud, toggle_perf_hud_mode};
use crate::web_leds::run_led_ctl;
use crate::web_settings::build_settings_status;

fn collect_state_json(cfg: &RuntimeConfig) -> Value {
    let settings = build_settings_status(cfg);
    let leds = run_led_ctl(&cfg.led_ctl_bin, &["--status-json"])
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or_else(|| json!({"available": false}));
    json!({"settings": settings, "leds": leds})
}

fn current_euid() -> u32 {
    #[cfg(target_os = "linux")]
    // SAFETY: `libc::geteuid()` takes no pointers and always succeeds.
    unsafe {
        libc::geteuid()
    }
    #[cfg(not(target_os = "linux"))]
    {
        1000
    }
}

fn execute_desktop_action(act: &DesktopAction) -> i32 {
    match act {
        DesktopAction::OpenUrl(url) => {
            if spawn_detached("/usr/local/bin/open-url", &[url]) || spawn_detached("xdg-open", &[url]) {
                return 0;
            }
            eprintln!("Failed to open URL: {url}");
            1
        }
        DesktopAction::Exec { prog, args, fm_runtime_dir } => {
            let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
            if *fm_runtime_dir {
                let dir = PathBuf::from(format!("/tmp/linuxbox-fm-{}", current_euid()));
                let _ = fs::create_dir_all(&dir);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
                }
                let ok = Command::new(prog)
                    .args(&arg_refs)
                    .env("XDG_RUNTIME_DIR", &dir)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .is_ok();
                return i32::from(!ok);
            }
            if spawn_detached(prog, &arg_refs) {
                return 0;
            }
            eprintln!("Failed to launch desktop tool '{prog}'");
            1
        }
    }
}

fn toggle_conky(cfg: &RuntimeConfig) -> i32 {
    let killed = Command::new("killall")
        .args(["-q", "conky"])
        .status()
        .is_ok_and(|s| s.success());
    if killed {
        return 0;
    }
    if find_in_path("conky").is_some() {
        let conf = format!("/home/{}/.config/conky/conky.conf", cfg.user);
        let ok = if PathBuf::from(&conf).is_file() {
            spawn_detached("conky", &["-c", &conf])
        } else {
            spawn_detached("conky", &[])
        };
        return i32::from(!ok);
    }
    let fb = terminal_cmd(&["htop"], &|b| find_in_path(b).is_some());
    execute_desktop_action(&fb)
}

/// CLI entrypoint for `linuxbox-daemon desktop-ctl`.
pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--print-state") {
        println!("{}", collect_state_json(cfg));
        return 0;
    }
    if args.iter().any(|a| a == "--dump-menu") {
        println!("{}", build_menu_catalog(cfg.web_hub_port));
        return 0;
    }
    if args.iter().any(|a| a == "--toggle-perf-hud") {
        let on = toggle_perf_hud();
        println!("{}", json!({"ok": true, "enabled": on}));
        return 0;
    }
    if args.iter().any(|a| a == "--perf-hud-mode") {
        let mode = toggle_perf_hud_mode();
        println!("{}", json!({"ok": true, "enabled": is_perf_hud_enabled(), "mode": mode}));
        return 0;
    }
    if args.iter().any(|a| a == "--open-conky") {
        return toggle_conky(cfg);
    }
    if let Some(act) = resolve_desktop_action(cfg.web_hub_port, args, &|b| find_in_path(b).is_some()) {
        return execute_desktop_action(&act);
    }
    eprintln!(
        "Usage: linuxbox-daemon desktop-ctl [--print-state|--dump-menu|--toggle-perf-hud|--perf-hud-mode|--open-launcher|--open-monitor|--open-editor|--open-music|--open-pdf|--open-images|--open-screenshot|--open-disk-usage|--open-conky|--open-network|--open-audio|--open-bluetooth|--open-display|--open-appearance|--open-terminal|--open-files|--open-htop|--open-loader|--open-leds|--open-cast|--open-hub|--open-settings [--tab <name>]]"
    );
    1
}
