//! Imperative appliance settings adapter (locale, keymap, timezone, TV display) for Web Hub.

use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, ct_eq, parse_env_file, read_trimmed};
use crate::ir_mouse_cfg_core::{IrMouseSettings, ir_mouse_settings_json, parse_ir_mouse_settings};
use crate::web_core::{HttpRequest, parse_form_urlencoded};
use crate::web_dash::render_screen;
use crate::web_proxy::{handle_csrf_json_post, send_bytes};

const HTML_SETTINGS: &str = include_str!("../../../assets/web/settings.html");

#[must_use]
pub fn render_settings_html(cfg: &RuntimeConfig, csrf_token: &str) -> String {
    render_screen(
        cfg,
        HTML_SETTINGS,
        csrf_token,
        "__INITIAL_SETTINGS_JSON__",
        &build_settings_status(cfg),
    )
}
pub use crate::web_settings_apply::apply_settings_patch;
use crate::web_settings_core::{
    ALLOWED_KEYMAPS, ALLOWED_LOCALES, ALLOWED_TIMEZONES, find_keymap, parse_settings_form,
    update_env_lines,
};

pub(crate) const XORG_KBD_CONF_PATH: &str = "/etc/X11/xorg.conf.d/00-keyboard.conf";

pub(crate) fn run_cmd(args: &[&str], input_bytes: Option<&[u8]>) -> (i32, String, String) {
    let mut cmd = Command::new(args[0]);
    cmd.args(&args[1..]).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if input_bytes.is_some() { Stdio::piped() } else { Stdio::null() });
    let Ok(mut child) = cmd.spawn() else {
        return (1, String::new(), "spawn failed".into());
    };
    if let Some(data) = input_bytes && let Some(mut sin) = child.stdin.take() {
        let _ = sin.write_all(data);
    }
    match child.wait_with_output() {
        Ok(out) => (
            out.status.code().unwrap_or(1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        Err(e) => (1, String::new(), e.to_string()),
    }
}

pub(crate) fn runtime_env_path(cfg: &RuntimeConfig) -> &str {
    cfg.constants
        .get("paths")
        .and_then(|p| p.get("runtime_env"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("/etc/linuxbox/runtime.env")
}

fn load_env_map(cfg: &RuntimeConfig) -> std::collections::BTreeMap<String, String> {
    let rp = runtime_env_path(cfg);
    let m = parse_env_file(rp);
    if m.is_empty() && rp == "/etc/linuxbox/runtime.env" {
        parse_env_file("/etc/btv/runtime.env")
    } else {
        m
    }
}

pub(crate) fn update_runtime_env_file(cfg: &RuntimeConfig, updates: &[(&str, &str)]) {
    let rp = runtime_env_path(cfg);
    if let Ok(raw) = fs::read_to_string(rp) {
        let next = update_env_lines(&raw, updates);
        let _ = atomic_write_file(rp, next.as_bytes(), 0o644);
    }
}

fn locale_status(cfg: &RuntimeConfig) -> Value {
    let env = load_env_map(cfg);
    let mut loc = env
        .get("LINUXBOX_LOCALE")
        .or_else(|| env.get("BTV_LOCALE"))
        .map_or("pt_BR.UTF-8", String::as_str);
    if !ALLOWED_LOCALES.iter().any(|&(k, _)| k == loc) {
        loc = "pt_BR.UTF-8";
    }
    let x11 = env
        .get("LINUXBOX_KEYMAP_X11")
        .or_else(|| env.get("BTV_KEYMAP_X11"))
        .map_or("br", String::as_str);
    let Some((_, cons, _)) = find_keymap(x11) else {
        return locale_status_val(loc, "br", "br-abnt2");
    };
    locale_status_val(loc, x11, cons)
}

fn locale_status_val(loc: &str, x11: &str, cons: &str) -> Value {
    let tz = read_trimmed("/etc/timezone")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "America/Sao_Paulo".into());
    let locales: Vec<Value> = ALLOWED_LOCALES
        .iter()
        .map(|&(id, label)| json!({"id": id, "label": label}))
        .collect();
    let keymaps: Vec<Value> = ALLOWED_KEYMAPS
        .iter()
        .map(|&(id, c, label)| json!({"id": id, "console": c, "label": label}))
        .collect();
    json!({
        "locale": loc,
        "keymap": x11,
        "keymap_console": cons,
        "timezone": tz,
        "locales": locales,
        "keymaps": keymaps,
        "timezones": ALLOWED_TIMEZONES,
    })
}

pub fn load_ir_mouse_settings(cfg: &RuntimeConfig) -> IrMouseSettings {
    fs::read_to_string(&cfg.ir_mouse_path)
        .map_or_else(|_| IrMouseSettings::default(), |raw| parse_ir_mouse_settings(&raw))
}

pub fn build_settings_status(cfg: &RuntimeConfig) -> Value {
    json!({
        "locale": locale_status(cfg),
        "display": crate::display_ctl::build_display_status(),
        "mouse": ir_mouse_settings_json(&load_ir_mouse_settings(cfg)),
    })
}

pub fn handle_get_api_settings(stream: &mut TcpStream, cfg: &RuntimeConfig, _target: &str) {
    let body = serde_json::to_vec(&build_settings_status(cfg)).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some(&body),
        &[("Cache-Control", "no-store")],
    );
}

pub fn handle_post_api_settings(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
    cfg: &RuntimeConfig,
) {
    handle_csrf_json_post(stream, req, csrf_token, |patch| apply_settings_patch(cfg, patch));
}

pub fn handle_post_settings_apply(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
    cfg: &RuntimeConfig,
) {
    let raw = String::from_utf8_lossy(&req.body);
    let form = parse_form_urlencoded(&raw);
    if !ct_eq(form.get("token").map_or("", String::as_str), csrf_token) {
        send_bytes(stream, 403, "Forbidden", "text/plain; charset=utf-8", Some(b"Invalid CSRF token"), &[]);
        return;
    }
    let patch = parse_settings_form(&raw);
    if !patch.is_empty() {
        let _ = apply_settings_patch(cfg, &patch);
    }
    send_bytes(stream, 303, "See Other", "text/plain; charset=utf-8", None, &[("Location", "/settings")]);
}

pub fn run_settings_status_json(cfg: &RuntimeConfig) -> i32 {
    println!("{}", serde_json::to_string(&build_settings_status(cfg)).unwrap_or_else(|_| "{}".into()));
    0
}

pub fn run_apply_settings_json(cfg: &RuntimeConfig, raw_json: &str) -> i32 {
    let Ok(Value::Object(patch)) = serde_json::from_str::<Value>(raw_json) else {
        println!("{}", json!({"ok": false, "error": "Invalid JSON"}));
        return 1;
    };
    match apply_settings_patch(cfg, &patch) {
        Ok(st) => {
            println!("{}", json!({"ok": true, "status": st}));
            0
        }
        Err(e) => {
            println!("{}", json!({"ok": false, "error": e}));
            1
        }
    }
}
