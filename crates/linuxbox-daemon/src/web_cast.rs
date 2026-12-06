//! HTTP handlers and view renderer for Web Hub `/cast` (Mirroring + Zero-WebView Input).

use std::net::TcpStream;

use serde_json::{Value, json};

use crate::cast_ctl::{
    adb_connect, adb_pair, build_cast_status, start_airplay, start_scrcpy, start_vnc,
    stop_airplay, stop_scrcpy, stop_vnc,
};
use crate::input_bridge_core::parse_json_command;
use crate::web_core::{HttpRequest, status_reason};
use crate::web_dash::render_screen;
use crate::web_hub::HubShared;
use crate::web_proxy::{parse_json_csrf_or_reply, send_bytes};

const HTML_CAST: &str = include_str!("../../../assets/web/cast.html");

fn send_json(stream: &mut TcpStream, code: u16, body: &Value) {
    let raw = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        code,
        status_reason(code),
        "application/json; charset=utf-8",
        Some(&raw),
        &[("Cache-Control", "no-store")],
    );
}

pub(crate) fn render_cast_html(shared: &HubShared) -> String {
    let st = build_cast_status(&shared.cfg, &shared.input_bridge.token());
    render_screen(
        &shared.cfg,
        HTML_CAST,
        &shared.csrf_token,
        "__INITIAL_CAST_JSON__",
        &st,
    )
}

pub(crate) fn handle_get_api_cast(stream: &mut TcpStream, shared: &HubShared) {
    let st = build_cast_status(&shared.cfg, &shared.input_bridge.token());
    send_json(stream, 200, &st);
}

pub(crate) fn handle_post_api_cast(stream: &mut TcpStream, req: &HttpRequest, shared: &HubShared) {
    let Some(body_obj) = parse_json_csrf_or_reply(stream, req, &shared.csrf_token) else {
        return;
    };
    let act = body_obj
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let res: Result<Option<String>, String> = match act.as_str() {
        "airplay_start" => start_airplay(&shared.cfg).map(|()| None),
        "airplay_stop" => {
            stop_airplay();
            Ok(None)
        }
        "vnc_start" => start_vnc(&shared.cfg).map(Some),
        "vnc_stop" => {
            stop_vnc(&shared.cfg);
            Ok(None)
        }
        "adb_pair" => {
            let addr = body_obj.get("addr").and_then(Value::as_str).unwrap_or("");
            let code = body_obj.get("code").and_then(Value::as_str).unwrap_or("");
            adb_pair(addr, code).map(Some)
        }
        "adb_connect" => {
            let addr = body_obj.get("addr").and_then(Value::as_str).unwrap_or("");
            adb_connect(addr).map(Some)
        }
        "scrcpy_start" => {
            let serial = body_obj.get("serial").and_then(Value::as_str).unwrap_or("");
            start_scrcpy(&shared.cfg, serial).map(|()| None)
        }
        "scrcpy_stop" => {
            stop_scrcpy();
            Ok(None)
        }
        "rotate_input_token" => {
            let _ = shared.input_bridge.rotate_token();
            Ok(None)
        }
        _ => Err(format!("Unknown cast action: {act}")),
    };
    match res {
        Ok(msg) => {
            let mut st = build_cast_status(&shared.cfg, &shared.input_bridge.token());
            if let Some(obj) = st.as_object_mut() {
                obj.insert("ok".into(), Value::Bool(true));
                if let Some(m) = msg {
                    obj.insert("message".into(), Value::String(m));
                }
            }
            send_json(stream, 200, &st);
        }
        Err(err) => {
            send_json(stream, 400, &json!({"ok": false, "error": err}));
        }
    }
}

pub(crate) fn handle_post_api_input(stream: &mut TcpStream, req: &HttpRequest, shared: &HubShared) {
    let Some(body_obj) = parse_json_csrf_or_reply(stream, req, &shared.csrf_token) else {
        return;
    };
    match parse_json_command(&body_obj)
        .map_err(str::to_string)
        .and_then(|cmd| shared.input_bridge.execute(&cmd))
    {
        Ok(()) => send_json(stream, 200, &json!({"ok": true})),
        Err(err) => send_json(stream, 400, &json!({"ok": false, "error": err})),
    }
}
