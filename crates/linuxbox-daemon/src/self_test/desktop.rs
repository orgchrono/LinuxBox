//! Desktop-suite checks for native `linuxbox-daemon self-test`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::thread;
use std::time::Duration;

use super::desktop_core::{
    extract_exec_binary, extract_menu_catalog_commands, parse_desktop_entry,
    parse_e16_menu_execs, parse_e16_menu_submenus, validate_desktop_filename_set,
};
use super::helpers::{
    CheckResult, SelfTestSpec, cmd_basename, get_ps_lines, is_executable, is_socket_file,
    lookup_passwd, read_text, run_cmd, send_sigterm, which_bin,
};

pub fn check_xwrapper_readable(spec: &SelfTestSpec) -> CheckResult {
    let (rc, stdout, stderr) = run_cmd("su-exec", &[&spec.user, "cat", "/etc/X11/Xwrapper.config"]);
    let ok = rc == 0 && stdout.contains("allowed_users=anybody");
    let detail = if ok {
        format!("readable as {}", spec.user)
    } else {
        format!("rc={rc} err={}", stderr.trim())
    };
    (ok, detail)
}

pub fn check_xorg_running(_spec: &SelfTestSpec) -> CheckResult {
    let has_xorg = get_ps_lines().iter().any(|(_, _, args)| args.contains("Xorg"));
    let has_sock = is_socket_file(Path::new("/tmp/.X11-unix/X0"));
    (has_xorg && has_sock, format!("xorg={has_xorg} socket_X0={has_sock}"))
}

pub fn check_wm_non_root(spec: &SelfTestSpec) -> CheckResult {
    let mut found: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (_, u, args) in get_ps_lines() {
        let base = cmd_basename(&args);
        if base == "e16" {
            found.entry("e16").or_default().push(u);
        } else if base == "tint2" {
            found.entry("tint2").or_default().push(u);
        } else if base.contains("dbus-daemon") && args.contains("--session") {
            found.entry("dbus-session").or_default().push(u);
        }
    }
    let missing: Vec<&str> = ["e16", "tint2", "dbus-session"]
        .into_iter()
        .filter(|k| !found.contains_key(k))
        .collect();
    let wrong_user: Vec<String> = found
        .iter()
        .filter(|(_, us)| us.iter().any(|u| u != &spec.user))
        .map(|(k, us)| format!("{k}={us:?}"))
        .collect();
    let ok = missing.is_empty() && wrong_user.is_empty();
    let summary = found
        .iter()
        .map(|(k, us)| format!("{k}={us:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut detail = String::new();
    if !missing.is_empty() {
        let _ = write!(detail, "missing={missing:?} ");
    }
    if !wrong_user.is_empty() {
        let _ = write!(detail, "wrong_user={wrong_user:?} ");
    }
    detail.push_str(&summary);
    (ok, detail.trim().to_string())
}

fn find_browser_pids() -> BTreeSet<String> {
    get_ps_lines()
        .into_iter()
        .filter_map(|(pid, _, args)| {
            ["firefox-esr", "firefox", "chromium"]
                .iter()
                .any(|b| args.contains(b))
                .then_some(pid)
        })
        .collect()
}

pub fn check_browser_launch(spec: &SelfTestSpec) -> CheckResult {
    let Some(pw) = lookup_passwd(&spec.user) else {
        return (false, format!("missing user '{}'", spec.user));
    };
    let log_path = Path::new("/tmp/linuxbox-browser.log");
    let pre_len = fs::metadata(log_path).map_or(0, |m| m.len());
    let pre_pids = find_browser_pids();
    let url = format!("http://127.0.0.1:{}/health", spec.web_hub_port);
    let xauth = format!("XAUTHORITY={}/.Xauthority", pw.home);
    let xdg = format!("XDG_RUNTIME_DIR=/tmp/linuxbox-runtime-{}", pw.uid);
    let home_env = format!("HOME={}", pw.home);

    let (rc, _, _) = run_cmd(
        "su-exec",
        &[&spec.user, "env", "DISPLAY=:0", &xauth, &xdg, &home_env, "/usr/local/bin/open-url", &url],
    );
    let mut new_log = String::new();
    for _ in 0..20 {
        new_log.clear();
        if let Ok(mut f) = File::open(log_path) {
            if fs::metadata(log_path).map_or(0, |m| m.len()) >= pre_len {
                let _ = f.seek(SeekFrom::Start(pre_len));
            }
            let _ = f.read_to_string(&mut new_log);
        }
        if new_log.contains("started successfully") || new_log.contains("exited with code") || new_log.contains("FAIL:") {
            break;
        }
        thread::sleep(Duration::from_millis(150));
    }
    let post_pids = find_browser_pids();
    let new_pids: Vec<String> = post_pids.difference(&pre_pids).cloned().collect();

    for npid in &new_pids {
        send_sigterm(npid);
    }
    if !new_pids.is_empty() {
        thread::sleep(Duration::from_millis(250));
    }

    let ok = rc == 0
        && (new_log.contains("started successfully") || new_log.contains("exited with code 0"))
        && !new_log.contains("FAIL:")
        && !new_log.contains("ERR:");
    let last_line = new_log.trim().lines().last().unwrap_or("(no new log)");
    (ok, format!("rc={rc} new_pids={new_pids:?} | {last_line}"))
}

fn user_home(spec: &SelfTestSpec) -> String {
    lookup_passwd(&spec.user).map_or_else(|| format!("/home/{}", spec.user), |pw| pw.home)
}

fn resolve_cmd_binary(cmd: &str) -> bool {
    let Some(bin) = extract_exec_binary(cmd) else {
        return false;
    };
    if bin.starts_with('/') {
        is_executable(Path::new(bin))
    } else {
        which_bin(bin).is_some()
    }
}

pub fn check_tray_and_wallpaper(spec: &SelfTestSpec) -> CheckResult {
    const WALLPAPER: &str = "/usr/share/backgrounds/linuxbox_cyber_hd.ppm";
    let wall_bytes = fs::metadata(WALLPAPER).map_or(0, |m| m.len());
    let mut errors = Vec::new();
    if wall_bytes == 0 {
        errors.push(format!("missing or empty wallpaper: {WALLPAPER}"));
    }

    let mut running_for_user = BTreeSet::new();
    for (_, owner, args) in get_ps_lines() {
        if owner == spec.user {
            running_for_user.insert(cmd_basename(&args).to_string());
        }
    }
    if !running_for_user.contains("pcmanfm") {
        errors.push(format!("pcmanfm not running as {}", spec.user));
    }
    if !running_for_user.contains("linuxbox-perf-hud") {
        errors.push(format!("linuxbox-perf-hud not running as {}", spec.user));
    }
    if running_for_user.contains("conky") {
        errors.push("legacy duplicate conky HUD must not run".to_string());
    }
    for tray in ["volumeicon", "nm-applet"] {
        if which_bin(tray).is_some() && !running_for_user.contains(tray) {
            errors.push(format!("{tray} installed but not running as {}", spec.user));
        }
    }

    let ok = errors.is_empty();
    let detail = if ok {
        format!("wallpaper={wall_bytes}B pcmanfm+perf-hud running user={} (conky=off)", spec.user)
    } else {
        errors.join("; ")
    };
    (ok, detail)
}

pub fn check_desktop_shortcuts_valid(spec: &SelfTestSpec) -> CheckResult {
    let desktop_dir = Path::new(&user_home(spec)).join("Desktop");
    let Ok(rd) = fs::read_dir(&desktop_dir) else {
        return (false, format!("cannot read {}", desktop_dir.display()));
    };

    let mut desktop_paths = Vec::new();
    let mut filenames = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("desktop")
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
        {
            filenames.push(name.to_string());
            desktop_paths.push((name.to_string(), path));
        }
    }
    filenames.sort();

    let mut errors = validate_desktop_filename_set(&filenames);
    for (name, path) in desktop_paths {
        let Some(p_str) = path.to_str() else {
            continue;
        };
        let parsed = parse_desktop_entry(&read_text(p_str));
        if parsed.name.is_empty() {
            errors.push(format!("{name}: missing Name"));
        }
        if parsed.has_banned_legacy {
            errors.push(format!("{name}: contains legacy Web Hub/settings reference"));
        }
        if !resolve_cmd_binary(&parsed.exec) {
            errors.push(format!("{name}: unresolvable Exec '{}'", parsed.exec));
        }
        if parsed.icon.starts_with('/') && !Path::new(&parsed.icon).is_file() {
            errors.push(format!("{name}: missing Icon '{}'", parsed.icon));
        }
    }

    let ok = errors.is_empty();
    let detail = if ok {
        format!("{} curated desktop entries verified", filenames.len())
    } else {
        errors.join("; ")
    };
    (ok, detail)
}

pub fn check_e16_menu_paths_valid(spec: &SelfTestSpec) -> CheckResult {
    let menus_dir = Path::new(&user_home(spec)).join(".e16/menus");
    let menu_path = menus_dir.join("file.menu");
    let raw = read_text(menu_path.to_str().unwrap_or_default());
    if raw.trim().is_empty() {
        return (false, format!("missing or empty {}", menu_path.display()));
    }

    let mut errors = Vec::new();
    let mut combined = raw.clone();
    for sub in parse_e16_menu_submenus(&raw) {
        let sub_path = menus_dir.join(&sub);
        let sub_raw = read_text(sub_path.to_str().unwrap_or_default());
        if sub_raw.trim().is_empty() {
            errors.push(format!("missing submenu {}", sub_path.display()));
        } else {
            combined.push('\n');
            combined.push_str(&sub_raw);
        }
    }
    if combined.contains("localhost:8080") {
        errors.push("E16 menus still contain hardcoded localhost:8080".to_string());
    }
    let execs = parse_e16_menu_execs(&combined);
    if execs.len() < 10 {
        errors.push(format!("expected >= 10 menu exec entries, found {}", execs.len()));
    }
    for required in [
        "--open-network",
        "--open-audio",
        "--open-bluetooth",
        "--open-display",
        "--open-appearance",
        "--open-files",
        "--open-terminal",
        "--open-leds",
        "--open-cast",
        "--open-qr",
        "mode-switch linuxtv",
    ] {
        if !execs.iter().any(|cmd| cmd.contains(required)) {
            errors.push(format!("missing menu action containing '{required}'"));
        }
    }
    for cmd in &execs {
        if !resolve_cmd_binary(cmd) {
            errors.push(format!("menu command unresolvable: '{cmd}'"));
        }
    }

    let detail = if errors.is_empty() {
        format!("{} E16 menu exec paths resolved", execs.len())
    } else {
        errors.join("; ")
    };
    (errors.is_empty(), detail)
}

pub fn check_native_linux_tools_ready(_spec: &SelfTestSpec) -> CheckResult {
    let mut errors = Vec::new();
    let (rc_menu, out_menu, err_menu) =
        run_cmd("/usr/local/bin/linuxbox-daemon", &["desktop-ctl", "--dump-menu"]);
    if rc_menu != 0 {
        errors.push(format!("desktop-ctl --dump-menu rc={rc_menu} ({})", err_menu.trim()));
    } else {
        match extract_menu_catalog_commands(&out_menu) {
            Ok(cmds) => {
                for (id, cmd) in cmds {
                    if !resolve_cmd_binary(&cmd) {
                        errors.push(format!("menu item '{id}' unresolvable: '{cmd}'"));
                    }
                }
            }
            Err(e) => errors.push(e),
        }
    }

    let (rc_state, out_state, _) =
        run_cmd("/usr/local/bin/linuxbox-daemon", &["desktop-ctl", "--print-state"]);
    if rc_state != 0 || serde_json::from_str::<serde_json::Value>(&out_state).is_err() {
        errors.push(format!("desktop-ctl --print-state failed rc={rc_state}"));
    }

    let tool_groups: &[(&str, &[&str])] = &[
        ("network", &["nm-connection-editor", "nmtui"]),
        ("audio", &["pavucontrol", "alsamixer"]),
        ("bluetooth", &["blueman-manager", "bluetoothctl"]),
        ("terminal", &["lxterminal", "xterm"]),
        ("display", &["arandr", "xrandr"]),
        ("appearance", &["lxappearance"]),
        ("files", &["pcmanfm"]),
        ("editor", &["geany", "mousepad"]),
        ("calculator", &["galculator"]),
        ("media", &["mpv"]),
        ("monitor", &["htop"]),
        ("control_ui", &["/usr/local/bin/linuxbox-control"]),
        ("desktop_hud", &["/usr/local/bin/linuxbox-perf-hud"]),
        ("loader", &["/usr/local/bin/enter-loader"]),
        ("mode_switch", &["/usr/local/bin/mode-switch"]),
        ("open_url", &["/usr/local/bin/open-url"]),
    ];
    for (group, candidates) in tool_groups {
        if !candidates.iter().any(|c| resolve_cmd_binary(c)) {
            errors.push(format!("missing tool group '{group}' ({candidates:?})"));
        }
    }

    let detail = if errors.is_empty() {
        format!("desktop-ctl catalog + {} native tool groups ready", tool_groups.len())
    } else {
        errors.join("; ")
    };
    (errors.is_empty(), detail)
}
