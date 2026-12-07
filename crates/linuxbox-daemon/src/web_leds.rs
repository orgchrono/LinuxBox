use std::net::TcpStream;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::web_core::HttpRequest;
use crate::web_proxy::send_bytes;

pub fn handle_get_api_leds(stream: &mut TcpStream, led_ctl_bin: &str) {
    match run_led_ctl(led_ctl_bin, &["--status-json"]) {
        Ok(body) => {
            send_bytes(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                Some(&body),
                &[("Cache-Control", "no-store")],
            );
        }
        Err(msg) => {
            let err = serde_json::json!({"ok": false, "error": msg}).to_string();
            send_bytes(
                stream,
                503,
                "Service Unavailable",
                "application/json; charset=utf-8",
                Some(err.as_bytes()),
                &[("Cache-Control", "no-store")],
            );
        }
    }
}

pub fn handle_post_api_leds(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
    led_ctl_bin: &str,
) {
    let Some(body_obj) = crate::web_proxy::parse_json_csrf_or_reply(stream, req, csrf_token) else {
        return;
    };

    let patch_json = body_obj.to_string();
    match run_led_ctl(led_ctl_bin, &["--apply-json", &patch_json]) {
        Ok(status_bytes) => {
            let parsed: Value = serde_json::from_slice(&status_bytes).unwrap_or(Value::Null);
            let out = match parsed {
                Value::Object(mut obj) => {
                    obj.entry("ok").or_insert_with(|| Value::Bool(true));
                    Value::Object(obj).to_string()
                }
                _ => serde_json::json!({"ok": true}).to_string(),
            };
            send_bytes(
                stream,
                200,
                "OK",
                "application/json; charset=utf-8",
                Some(out.as_bytes()),
                &[("Cache-Control", "no-store")],
            );
        }
        Err(msg) => {
            let err = serde_json::json!({"ok": false, "error": msg}).to_string();
            send_bytes(
                stream,
                400,
                "Bad Request",
                "application/json; charset=utf-8",
                Some(err.as_bytes()),
                &[("Cache-Control", "no-store")],
            );
        }
    }
}

pub(crate) fn run_led_ctl(led_ctl_bin: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut native_args = Vec::with_capacity(args.len() + 1);
    native_args.push("led-ctl");
    native_args.extend_from_slice(args);

    let out = if let Ok(exe) = std::env::current_exe() {
        Command::new(exe)
            .args(&native_args)
            .stdin(Stdio::null())
            .output()
            .or_else(|_| Command::new(led_ctl_bin).args(args).stdin(Stdio::null()).output())
    } else {
        Command::new(led_ctl_bin).args(args).stdin(Stdio::null()).output()
    }
    .map_err(|e| format!("Failed to launch {led_ctl_bin}: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let msg = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("led-ctl exited with status {}", out.status)
        };
        return Err(msg);
    }

    let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if trimmed.is_empty() {
        return Err("Empty response from led-ctl".into());
    }
    let val: Value = serde_json::from_str(&trimmed)
        .map_err(|e| format!("Invalid JSON from led-ctl: {e}"))?;
    if !val.is_object() {
        return Err("Expected JSON object from led-ctl".into());
    }
    Ok(trimmed.into_bytes())
}
