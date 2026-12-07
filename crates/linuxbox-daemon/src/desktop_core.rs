#![forbid(unsafe_code)]
//! Pure action resolver and launcher catalog for `PCBox` Nura OS desktop (`desktop_core`).

use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DesktopAction {
    Exec { prog: String, args: Vec<String>, fm_runtime_dir: bool },
}

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

pub(crate) fn terminal_cmd<F>(cmd_args: &[&str], has_bin: &F) -> DesktopAction
where
    F: Fn(&str) -> bool,
{
    if has_bin("lxterminal") {
        let mut args = Vec::new();
        if !cmd_args.is_empty() {
            args.push("-e".to_string());
            args.extend(cmd_args.iter().map(|s| (*s).to_string()));
        }
        return DesktopAction::Exec { prog: "lxterminal".into(), args, fm_runtime_dir: false };
    }
    let mut args = svec(&[
        "-fa", "DejaVu Sans Mono", "-fs", "11", "-bg", "#0f172a", "-fg", "#e2e8f0",
    ]);
    if !cmd_args.is_empty() {
        args.push("-e".to_string());
        args.extend(cmd_args.iter().map(|s| (*s).to_string()));
    }
    DesktopAction::Exec { prog: "xterm".into(), args, fm_runtime_dir: false }
}

fn native_or_term<F>(gui_prog: &str, term_cmd: &[&str], has_bin: &F) -> DesktopAction
where
    F: Fn(&str) -> bool,
{
    if has_bin(gui_prog) {
        DesktopAction::Exec { prog: gui_prog.into(), args: Vec::new(), fm_runtime_dir: false }
    } else {
        terminal_cmd(term_cmd, has_bin)
    }
}

fn first_gui_or<F>(candidates: &[(&str, &[&str])], fallback: DesktopAction, has_bin: &F) -> DesktopAction
where
    F: Fn(&str) -> bool,
{
    for (bin, args) in candidates {
        if has_bin(bin) {
            return DesktopAction::Exec { prog: (*bin).into(), args: svec(args), fm_runtime_dir: false };
        }
    }
    fallback
}

const CONTROL_BIN: &str = "/usr/local/bin/linuxbox-control";

fn native_control_or<F>(tab: &str, fallback: DesktopAction, has_bin: &F) -> DesktopAction
where
    F: Fn(&str) -> bool,
{
    if has_bin(CONTROL_BIN) || has_bin("linuxbox-control") {
        DesktopAction::Exec { prog: CONTROL_BIN.into(), args: svec(&["--tab", tab]), fm_runtime_dir: false }
    } else {
        fallback
    }
}

fn resolve_appliance_action<F>(has: &dyn Fn(&str) -> bool, args: &[String], has_bin: &F) -> Option<DesktopAction>
where
    F: Fn(&str) -> bool,
{
    if has("--open-leds") {
        return Some(native_control_or("leds", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "led-ctl", "--status-json"], has_bin), has_bin));
    }
    if has("--open-cast") {
        return Some(native_control_or("cast", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "cast-ctl", "status"], has_bin), has_bin));
    }
    if has("--open-qr") || has("--open-hub") {
        return Some(native_control_or("qr", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "cast-ctl", "status"], has_bin), has_bin));
    }
    if has("--open-dev") {
        return Some(native_control_or("sys", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "hw-probe", "--summary"], has_bin), has_bin));
    }
    if !has("--open-settings") {
        return None;
    }
    let tab = args.windows(2).find(|w| w[0] == "--tab").map(|w| w[1].trim().to_ascii_lowercase()).filter(|t| !t.is_empty());
    Some(match tab.as_deref() {
        Some("audio" | "som") => native_or_term("pavucontrol", &["alsamixer"], has_bin),
        Some("network" | "wifi" | "rede") => native_control_or("wifi", native_or_term("nm-connection-editor", &["nmtui"], has_bin), has_bin),
        Some("bluetooth" | "bt") => native_or_term("blueman-manager", &["bluetoothctl"], has_bin),
        Some("display" | "tela") => DesktopAction::Exec { prog: "arandr".into(), args: Vec::new(), fm_runtime_dir: false },
        Some("appearance" | "theme" | "tema") => DesktopAction::Exec { prog: "lxappearance".into(), args: Vec::new(), fm_runtime_dir: false },
        Some("leds") => native_control_or("leds", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "led-ctl", "--status-json"], has_bin), has_bin),
        Some("cast") => native_control_or("cast", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "cast-ctl", "status"], has_bin), has_bin),
        Some("qr" | "hub") => native_control_or("qr", terminal_cmd(&["/usr/local/bin/linuxbox-daemon", "cast-ctl", "status"], has_bin), has_bin),
        _ => {
            let fb_bin = ["lxappearance", "arandr", "nm-connection-editor"].into_iter().find(|b| has_bin(b)).unwrap_or("lxappearance");
            native_control_or("sys", DesktopAction::Exec { prog: fb_bin.into(), args: Vec::new(), fm_runtime_dir: false }, has_bin)
        }
    })
}

/// Resolves a `desktop-ctl --...` invocation purely from available native tools (never opens browser for appliance menus).
pub(crate) fn resolve_desktop_action<F>(_web_hub_port: u16, args: &[String], has_bin: &F) -> Option<DesktopAction>
where
    F: Fn(&str) -> bool,
{
    let has = |f: &str| args.iter().any(|a| a == f);
    if let Some(app_act) = resolve_appliance_action(&has, args, has_bin) {
        return Some(app_act);
    }
    if has("--open-network") {
        return Some(native_control_or("wifi", native_or_term("nm-connection-editor", &["nmtui"], has_bin), has_bin));
    }
    if has("--open-audio") {
        return Some(native_or_term("pavucontrol", &["alsamixer"], has_bin));
    }
    if has("--open-bluetooth") {
        return Some(native_or_term("blueman-manager", &["bluetoothctl"], has_bin));
    }
    if has("--open-display") {
        return Some(DesktopAction::Exec { prog: "arandr".into(), args: Vec::new(), fm_runtime_dir: false });
    }
    if has("--open-appearance") {
        return Some(DesktopAction::Exec { prog: "lxappearance".into(), args: Vec::new(), fm_runtime_dir: false });
    }
    if has("--open-terminal") {
        return Some(terminal_cmd(&[], has_bin));
    }
    if has("--open-files") {
        return Some(DesktopAction::Exec { prog: "pcmanfm".into(), args: Vec::new(), fm_runtime_dir: true });
    }
    if has("--open-htop") {
        return Some(terminal_cmd(&["htop"], has_bin));
    }
    if has("--open-monitor") {
        let term_mon = if has_bin("btop") { &["btop"][..] } else { &["htop"][..] };
        return Some(native_or_term("xfce4-taskmanager", term_mon, has_bin));
    }
    if has("--open-launcher") {
        return Some(first_gui_or(
            &[("rofi", &["-show", "drun"])],
            DesktopAction::Exec { prog: "eesh".into(), args: svec(&["menus", "show", "file.menu"]), fm_runtime_dir: false },
            has_bin,
        ));
    }
    if has("--open-editor") {
        return Some(first_gui_or(&[("geany", &[]), ("mousepad", &[])], terminal_cmd(&["nano"], has_bin), has_bin));
    }
    if has("--open-music") {
        return Some(first_gui_or(
            &[("audacious", &[]), ("mpv", &["--player-operation-mode=pseudo-gui"])],
            DesktopAction::Exec { prog: "mpv".into(), args: Vec::new(), fm_runtime_dir: false },
            has_bin,
        ));
    }
    if has("--open-pdf") {
        return Some(first_gui_or(
            &[("zathura", &[]), ("mupdf", &[])],
            DesktopAction::Exec { prog: "pcmanfm".into(), args: Vec::new(), fm_runtime_dir: true },
            has_bin,
        ));
    }
    if has("--open-images") {
        return Some(first_gui_or(
            &[("ristretto", &[]), ("gpicview", &[]), ("feh", &["-F", "-Z", "/usr/share/backgrounds"])],
            DesktopAction::Exec { prog: "pcmanfm".into(), args: Vec::new(), fm_runtime_dir: true },
            has_bin,
        ));
    }
    if has("--open-screenshot") {
        return Some(first_gui_or(
            &[("xfce4-screenshooter", &[]), ("scrot", &[])],
            DesktopAction::Exec { prog: "/usr/local/bin/linuxbox-fbgrab".into(), args: svec(&["/tmp/linuxbox-shot.png"]), fm_runtime_dir: false },
            has_bin,
        ));
    }
    if has("--open-disk-usage") {
        return Some(if has_bin("ncdu") { terminal_cmd(&["ncdu", "/"], has_bin) } else { terminal_cmd(&["htop"], has_bin) });
    }
    if has("--open-loader") {
        return Some(terminal_cmd(&["/usr/local/bin/enter-loader"], has_bin));
    }
    None
}

/// Builds canonical Nura OS desktop launcher categories preferring native Linux & GTK3 tools.
pub(crate) fn build_menu_catalog(_web_hub_port: u16) -> Value {
    let dctl = "/usr/local/bin/linuxbox-daemon";
    json!({
        "categories": [
            {
                "id": "internet",
                "items": [
                    {"id": "browser", "cmd": ["/usr/local/bin/open-url", "https://duckduckgo.com"]},
                    {"id": "web_hub", "cmd": [dctl, "desktop-ctl", "--open-qr"]}
                ]
            },
            {
                "id": "media_tv",
                "items": [
                    {"id": "linuxtv", "cmd": ["/usr/local/bin/mode-switch", "linuxtv"]},
                    {"id": "mpv", "cmd": ["mpv", "--player-operation-mode=pseudo-gui"]},
                    {"id": "music", "cmd": [dctl, "desktop-ctl", "--open-music"]},
                    {"id": "images", "cmd": [dctl, "desktop-ctl", "--open-images"]}
                ]
            },
            {
                "id": "accessories",
                "items": [
                    {"id": "launcher", "cmd": [dctl, "desktop-ctl", "--open-launcher"]},
                    {"id": "files", "cmd": [dctl, "desktop-ctl", "--open-files"]},
                    {"id": "terminal", "cmd": [dctl, "desktop-ctl", "--open-terminal"]},
                    {"id": "editor", "cmd": [dctl, "desktop-ctl", "--open-editor"]},
                    {"id": "pdf", "cmd": [dctl, "desktop-ctl", "--open-pdf"]},
                    {"id": "calculator", "cmd": ["galculator"]},
                    {"id": "screenshot", "cmd": [dctl, "desktop-ctl", "--open-screenshot"]},
                    {"id": "monitor", "cmd": [dctl, "desktop-ctl", "--open-monitor"]},
                    {"id": "disk_usage", "cmd": [dctl, "desktop-ctl", "--open-disk-usage"]},
                    {"id": "perf_hud", "cmd": [dctl, "desktop-ctl", "--toggle-perf-hud"]},
                    {"id": "perf_hud_mode", "cmd": [dctl, "desktop-ctl", "--perf-hud-mode"]}
                ]
            },
            {
                "id": "system_settings",
                "items": [
                    {"id": "network", "cmd": [dctl, "desktop-ctl", "--open-network"]},
                    {"id": "audio", "cmd": [dctl, "desktop-ctl", "--open-audio"]},
                    {"id": "bluetooth", "cmd": [dctl, "desktop-ctl", "--open-bluetooth"]},
                    {"id": "display", "cmd": [dctl, "desktop-ctl", "--open-display"]},
                    {"id": "appearance", "cmd": [dctl, "desktop-ctl", "--open-appearance"]}
                ]
            },
            {
                "id": "hardware_appliance",
                "items": [
                    {"id": "leds", "cmd": [dctl, "desktop-ctl", "--open-leds"]},
                    {"id": "cast_remote", "cmd": [dctl, "desktop-ctl", "--open-cast"]},
                    {"id": "phone_qr", "cmd": [dctl, "desktop-ctl", "--open-qr"]},
                    {"id": "appliance_settings", "cmd": [dctl, "desktop-ctl", "--open-settings", "--tab", "sys"]},
                    {"id": "loader", "cmd": [dctl, "desktop-ctl", "--open-loader"]}
                ]
            }
        ],
        "power": [
            {"id": "reboot", "cmd": ["sudo", "/sbin/reboot"]},
            {"id": "poweroff", "cmd": ["sudo", "/sbin/poweroff"]}
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_catalog_prefers_native_tools_and_clean_leds_path() {
        let menu = build_menu_catalog(8085);
        let raw = menu.to_string();
        assert!(raw.contains("--open-network") && raw.contains("--open-monitor") && raw.contains("--perf-hud-mode"));
        assert!(raw.contains("--open-leds") && raw.contains("--open-qr") && !raw.contains("/#leds"));
        assert!(!raw.contains("127.0.0.1:8085/settings"));
        assert!(raw.contains("\"/usr/local/bin/mode-switch\",\"linuxtv\""));
    }

    #[test]
    fn resolves_native_tools_and_fallbacks_cleanly() {
        let s = |v: &str| v.to_string();
        let all_gui = |_: &str| true;
        let term_only = |b: &str| b == "xterm";

        assert_eq!(resolve_desktop_action(8080, &[s("--open-network")], &all_gui), Some(DesktopAction::Exec { prog: s(CONTROL_BIN), args: svec(&["--tab", "wifi"]), fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-network")], &term_only), Some(DesktopAction::Exec { prog: s("xterm"), args: svec(&["-fa", "DejaVu Sans Mono", "-fs", "11", "-bg", "#0f172a", "-fg", "#e2e8f0", "-e", "nmtui"]), fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-monitor")], &all_gui), Some(DesktopAction::Exec { prog: s("xfce4-taskmanager"), args: vec![], fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-editor")], &all_gui), Some(DesktopAction::Exec { prog: s("geany"), args: vec![], fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-settings"), s("--tab"), s("leds")], &all_gui), Some(DesktopAction::Exec { prog: s(CONTROL_BIN), args: svec(&["--tab", "leds"]), fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-qr")], &all_gui), Some(DesktopAction::Exec { prog: s(CONTROL_BIN), args: svec(&["--tab", "qr"]), fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-cast")], &all_gui), Some(DesktopAction::Exec { prog: s(CONTROL_BIN), args: svec(&["--tab", "cast"]), fm_runtime_dir: false }));
        assert_eq!(resolve_desktop_action(8080, &[s("--open-files")], &all_gui), Some(DesktopAction::Exec { prog: s("pcmanfm"), args: vec![], fm_runtime_dir: true }));
    }
}
