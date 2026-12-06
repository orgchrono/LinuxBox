//! Web Hub HTTP handlers for `GET /api/wifi` and CSRF-protected `POST /api/wifi`.

use std::net::TcpStream;

use serde_json::{Map, Value};

use crate::common::RuntimeConfig;
use crate::web_core::{HttpRequest, query_param};
use crate::web_proxy::{handle_csrf_json_post, send_bytes};
use crate::wifi_ctl::{
    collect_wifi_status, connect_wifi, disconnect_wifi, forget_wifi, set_wifi_radio,
};

fn str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> &'a str {
    obj.get(key).and_then(Value::as_str).unwrap_or("")
}

pub fn handle_get_api_wifi(stream: &mut TcpStream, cfg: &RuntimeConfig, target: &str) {
    let rescan = matches!(query_param(target, "rescan").as_deref(), Some("1" | "true"));
    let body = serde_json::to_vec(&collect_wifi_status(cfg, rescan)).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some(&body),
        &[("Cache-Control", "no-store")],
    );
}

pub fn handle_post_api_wifi(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
    cfg: &RuntimeConfig,
) {
    handle_csrf_json_post(stream, req, csrf_token, |obj| {
        let act = str_field(obj, "action").trim().to_ascii_lowercase();
        match act.as_str() {
            "scan" => Ok(collect_wifi_status(cfg, true)),
            "connect" => {
                let ssid = str_field(obj, "ssid");
                let pw = str_field(obj, "password");
                let open = obj.get("open").and_then(Value::as_bool).unwrap_or(false);
                connect_wifi(cfg, ssid, pw, open)
            }
            "disconnect" => disconnect_wifi(cfg),
            "forget" => forget_wifi(cfg, str_field(obj, "ssid")),
            "radio" => {
                let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
                set_wifi_radio(cfg, enabled)
            }
            _ => Err(format!("Unsupported Wi-Fi action: {act}")),
        }
    });
}
