//! Imperative HTTP handlers for /api/dev, /api/dev/logs, and POST /leds/apply.

use std::fs;
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;

use serde_json::{Map, Value, json};

use crate::common::{RuntimeConfig, ct_eq};
use crate::hw_probe_cmd::{apply_dev_patch, collect_probe_value, load_dev_mode_value};
use crate::ir_cli::{
    assign_override_cmd, capture_one_cmd, list_bindings_value, reset_overrides_cmd,
    unbind_override_cmd,
};
use crate::web_core::{
    HttpRequest, parse_form_urlencoded, precheck_json_csrf, query_param, status_reason,
};
use crate::web_dash::render_screen;
use crate::web_dev_core::{parse_leds_apply_form, sanitize_log_text, tail_sanitized_lines};
use crate::web_leds::run_led_ctl;
use crate::web_proxy::{send_bytes, send_text};

const HTML_DEV: &str = include_str!("../../../assets/web/dev.html");

#[must_use]
pub fn render_dev_html(cfg: &RuntimeConfig, csrf_token: &str) -> String {
    render_screen(
        cfg,
        HTML_DEV,
        csrf_token,
        "__INITIAL_DEV_JSON__",
        &build_dev_status_value(cfg, false),
    )
}

fn send_json(stream: &mut TcpStream, code: u16, body: &Value) {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        code,
        status_reason(code),
        "application/json; charset=utf-8",
        Some(&bytes),
        &[("Cache-Control", "no-store")],
    );
}

fn load_recent_ir_events(cfg: &RuntimeConfig, limit: usize) -> Vec<Value> {
    let Ok(txt) = fs::read_to_string(&cfg.ir_last_events_path) else {
        return Vec::new();
    };
    let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&txt) else {
        return Vec::new();
    };
    let start = arr.len().saturating_sub(limit);
    arr[start..].to_vec()
}

pub fn handle_get_api_dev_board_toml(stream: &mut TcpStream, cfg: &RuntimeConfig) {
    let txt = crate::hw_probe_cmd::export_board_toml_str(cfg, false);
    send_bytes(
        stream,
        200,
        "OK",
        "text/plain; charset=utf-8",
        Some(txt.as_bytes()),
        &[
            ("Cache-Control", "no-store"),
            ("Content-Disposition", "attachment; filename=\"board-probed.toml\""),
        ],
    );
}

pub fn handle_get_api_dev_remote_toml(stream: &mut TcpStream, cfg: &RuntimeConfig) {
    let txt = crate::hw_probe_cmd::export_remote_toml_str(cfg, "custom-captured");
    send_bytes(
        stream,
        200,
        "OK",
        "text/plain; charset=utf-8",
        Some(txt.as_bytes()),
        &[
            ("Cache-Control", "no-store"),
            ("Content-Disposition", "attachment; filename=\"remote-custom.toml\""),
        ],
    );
}

pub(crate) fn build_dev_status_value(cfg: &RuntimeConfig, refresh_probe: bool) -> Value {
    let mut probe = collect_probe_value(cfg, refresh_probe);
    let dev_mode = load_dev_mode_value(cfg);
    if let Value::Object(ref mut m) = probe {
        m.insert("dev_mode".into(), dev_mode.clone());
    }
    let (bindings, _) = list_bindings_value(cfg);
    json!({
        "dev_mode": dev_mode,
        "adb_port": cfg.adb_tcp_port,
        "probe": probe,
        "ir_bindings": bindings,
        "ir_last_events": load_recent_ir_events(cfg, 20),
    })
}

pub fn handle_get_api_dev(stream: &mut TcpStream, cfg: &RuntimeConfig, target: &str) {
    let refresh = query_param(target, "refresh")
        .is_some_and(|v| matches!(v.as_str(), "1" | "true" | "yes"));
    send_json(stream, 200, &build_dev_status_value(cfg, refresh));
}

pub fn handle_get_api_dev_logs(stream: &mut TcpStream, cfg: &RuntimeConfig, target: &str) {
    let src = query_param(target, "source").unwrap_or_else(|| "kodi".into()).trim().to_ascii_lowercase();
    let max_lines = query_param(target, "lines")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(80)
        .clamp(10, 250);
    let text = match src.as_str() {
        "kodi" => {
            let p = format!("/home/{}/.kodi/temp/kodi.log", cfg.user);
            if Path::new(&p).is_file() {
                fs::read_to_string(&p).map_or_else(|e| format!("(Failed reading {p}: {e})\n"), |raw| tail_sanitized_lines(&raw, max_lines))
            } else {
                format!("(Kodi log not yet available at {p})\n")
            }
        }
        "dmesg" => match Command::new("dmesg").output() {
            Ok(out) if out.status.success() => tail_sanitized_lines(&String::from_utf8_lossy(&out.stdout), max_lines),
            Ok(out) => format!("(Failed running dmesg: {})\n", String::from_utf8_lossy(&out.stderr).trim()),
            Err(e) => format!("(Failed running dmesg: {e})\n"),
        },
        "ir" => {
            let evs = load_recent_ir_events(cfg, max_lines);
            if evs.is_empty() {
                format!("(No IR events recorded at {})\n", cfg.ir_last_events_path)
            } else {
                let lines: Vec<String> = evs
                    .iter()
                    .map(|ev| {
                        let s = |k: &str| ev.get(k).and_then(Value::as_str).unwrap_or("");
                        let act = s("action");
                        format!(
                            "{}  {}  [{}]  action={}  result={}",
                            s("scancode"),
                            s("key"),
                            s("mode"),
                            if act.is_empty() { "-" } else { act },
                            s("disposition")
                        )
                    })
                    .collect();
                sanitize_log_text(&(lines.join("\n") + "\n"))
            }
        }
        _ => format!("Unknown log source '{src}'. Use kodi, dmesg, or ir.\n"),
    };
    send_bytes(
        stream,
        200,
        "OK",
        "text/plain; charset=utf-8",
        Some(text.as_bytes()),
        &[("Cache-Control", "no-store")],
    );
}

pub fn handle_post_api_dev(stream: &mut TcpStream, req: &HttpRequest, csrf: &str, cfg: &RuntimeConfig) {
    let body = match precheck_json_csrf(req, csrf) {
        Ok(v) => v,
        Err((code, err)) => {
            send_bytes(stream, code, status_reason(code), "application/json; charset=utf-8", Some(err.as_bytes()), &[]);
            return;
        }
    };
    let Some(obj) = body.as_object() else {
        send_json(stream, 400, &json!({"ok": false, "error": "Invalid payload"}));
        return;
    };
    let mut act = obj.get("action").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    if act.is_empty() && ["enabled", "kodi_debug_osd", "adb_enabled", "auto_capture_ir"].iter().any(|k| obj.contains_key(*k)) {
        act = "set_dev".into();
    }

    let ok_with_status = |extra: Option<(&str, Value)>| {
        let mut st = build_dev_status_value(cfg, false);
        if let Value::Object(ref mut m) = st {
            m.insert("ok".into(), Value::Bool(true));
            if let Some((ek, ev)) = extra {
                m.insert(ek.into(), ev);
            }
        }
        st
    };

    let run_assign = |scope: &str, target_act: &str, sc: &str, kc: u16, proto: &str| {
        let ares = assign_override_cmd(cfg, sc, scope, target_act, kc, proto);
        if ares["ok"].as_bool().unwrap_or(false) {
            (true, ok_with_status(Some(("assigned", ares))))
        } else {
            (false, json!({"ok": false, "error": ares["error"].as_str().unwrap_or("Assignment failed.")}))
        }
    };

    let (ok, resp) = match act.as_str() {
        "set_dev" => {
            let mut sub = Map::new();
            for k in ["enabled", "kodi_debug_osd", "adb_enabled", "auto_capture_ir"] {
                if let Some(v) = obj.get(k).and_then(Value::as_bool) {
                    sub.insert(k.into(), Value::Bool(v));
                }
            }
            if obj.get("enabled").and_then(Value::as_bool) == Some(false) {
                sub.entry("adb_enabled").or_insert(Value::Bool(false));
            }
            match apply_dev_patch(cfg, &sub) {
                Ok(_) => (true, ok_with_status(None)),
                Err(e) => (false, json!({"ok": false, "error": e})),
            }
        }
        "capture_assign" | "assign_manual" => {
            let scope = obj.get("scope").and_then(Value::as_str).unwrap_or("").trim();
            let target_act = obj.get("target_action").and_then(Value::as_str).unwrap_or("").trim();
            if act == "assign_manual" {
                let sc = obj.get("scancode").and_then(Value::as_str).unwrap_or("").trim();
                if scope.is_empty() || target_act.is_empty() || sc.is_empty() {
                    (false, json!({"ok": false, "error": "Specify 'scope', 'target_action', and 'scancode'."}))
                } else {
                    let kc = u16::try_from(obj.get("keycode").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0);
                    run_assign(scope, target_act, sc, kc, "nec")
                }
            } else if scope.is_empty() || target_act.is_empty() {
                (false, json!({"ok": false, "error": "Specify 'scope' and 'target_action'."}))
            } else {
                let dflt = cfg.constants.get("ir").and_then(|v| v.get("learn_timeout_sec")).and_then(Value::as_i64).unwrap_or(10);
                let tsec = f64::from(i32::try_from(obj.get("timeout_sec").and_then(Value::as_i64).unwrap_or(dflt).clamp(2, 20)).unwrap_or(10));
                let cap = capture_one_cmd(cfg, tsec);
                if cap["blocked_nav"].as_bool().unwrap_or(false) {
                    let kn = cap["key_name"].as_str().or(cap["scancode"].as_str()).unwrap_or("");
                    (false, json!({"ok": false, "error": format!("Protected navigation key: {kn}")}))
                } else if !cap["ok"].as_bool().unwrap_or(false) || cap["scancode"].as_str().unwrap_or("").is_empty() {
                    let msg = cap["error"].as_str().unwrap_or(if cap["timeout"].as_bool().unwrap_or(false) { "Timeout waiting for IR signal." } else { "IR capture failed." });
                    (false, json!({"ok": false, "error": msg}))
                } else {
                    let sc = cap["scancode"].as_str().unwrap_or("");
                    let kc = u16::try_from(cap["keycode"].as_u64().unwrap_or(0)).unwrap_or(0);
                    let proto = cap["protocol"].as_str().unwrap_or("nec");
                    run_assign(scope, target_act, sc, kc, proto)
                }
            }
        }
        "unbind" => {
            let scope = obj.get("scope").and_then(Value::as_str).unwrap_or("").trim();
            let target_act = obj.get("target_action").and_then(Value::as_str).unwrap_or("").trim();
            let _ = unbind_override_cmd(cfg, scope, target_act);
            (true, ok_with_status(None))
        }
        "reset_ir" => {
            let _ = reset_overrides_cmd(cfg);
            (true, ok_with_status(None))
        }
        _ => (false, json!({"ok": false, "error": format!("Unknown developer action: {act}")})),
    };
    send_json(stream, if ok { 200 } else { 400 }, &resp);
}

pub fn handle_post_leds_apply(stream: &mut TcpStream, req: &HttpRequest, csrf: &str, led_ctl_bin: &str) {
    let form = parse_form_urlencoded(&String::from_utf8_lossy(&req.body));
    let tok = form.get("token").map_or("", String::as_str);
    if !ct_eq(tok, csrf) {
        send_text(stream, 403, "text/plain; charset=utf-8", "Invalid CSRF token");
        return;
    }
    let patch = parse_leds_apply_form(&form);
    if patch.as_object().is_some_and(|m| !m.is_empty()) {
        let _ = run_led_ctl(led_ctl_bin, &["--apply-json", &patch.to_string()]);
    }
    send_bytes(stream, 303, "See Other", "text/html; charset=utf-8", None, &[("Location", "/leds")]);
}
