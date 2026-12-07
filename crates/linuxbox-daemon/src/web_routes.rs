//! Pure headless HTTP JSON API & QR route dispatch and action handlers.

use std::net::{IpAddr, TcpStream};

use serde_json::{Value, json};

use crate::accounts_cmd::{handle_get_api_accounts, handle_post_api_accounts};
use crate::common::{ct_eq, kodi_jsonrpc, spawn_as_user, spawn_detached};
use crate::web_auth::{
    enforce_lan_auth, handle_get_api_auth_status, handle_post_auth_login,
    handle_post_auth_logout, handle_post_auth_password, handle_post_auth_request_pin,
};
use crate::web_cast::{handle_get_api_cast, handle_post_api_cast, handle_post_api_input};
use crate::web_core::{
    HttpRequest, head_content_type, map_kodi_remote_action, parse_form_urlencoded, status_reason,
};
use crate::web_dev::{
    handle_get_api_dev, handle_get_api_dev_board_toml, handle_get_api_dev_logs,
    handle_get_api_dev_remote_toml, handle_post_api_dev, handle_post_leds_apply,
};
use crate::web_hub::HubShared;
use crate::web_leds::{handle_get_api_leds, handle_post_api_leds};
use crate::web_proxy::{send_bytes, send_text};
use crate::web_qr_core::build_qr_png_response;
use crate::web_settings::{
    handle_get_api_settings, handle_post_api_settings, handle_post_settings_apply,
};
use crate::web_telemetry::collect_telemetry;
use crate::web_wifi::{handle_get_api_wifi, handle_post_api_wifi};

fn send_json_ok(stream: &mut TcpStream, body: &Value) {
    let raw = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some(&raw),
        &[("Cache-Control", "no-store")],
    );
}

fn send_json_error(stream: &mut TcpStream, code: u16, msg: &str) {
    let body = json!({"ok": false, "error": msg}).to_string();
    send_bytes(
        stream,
        code,
        status_reason(code),
        "application/json; charset=utf-8",
        Some(body.as_bytes()),
        &[],
    );
}

fn send_service_index(stream: &mut TcpStream, shared: &HubShared) {
    let body = json!({
        "ok": true,
        "service": "linuxbox-api",
        "version": env!("CARGO_PKG_VERSION"),
        "mode": "headless-native",
        "endpoints": [
            "/health",
            "/api/auth/status",
            "/api/telemetry",
            "/api/perf-hud",
            "/api/leds",
            "/api/settings",
            "/api/wifi",
            "/api/accounts",
            "/api/cast",
            "/api/dev",
            "/api/qr.png",
        ],
        "ports": {
            "http": shared.cfg.web_hub_port,
            "input_udp": shared.cfg.input_udp_port,
            "vnc": shared.cfg.vnc_port,
            "kodi_rpc": shared.cfg.kodi_rpc_port,
            "adb": shared.cfg.adb_tcp_port,
        },
    });
    send_json_ok(stream, &body);
}

pub(crate) fn dispatch_request(stream: &mut TcpStream, peer: IpAddr, req: &HttpRequest, shared: &HubShared) {
    if !enforce_lan_auth(stream, peer, req, shared) {
        return;
    }
    match req.method.as_str() {
        "HEAD" => {
            let ctype = head_content_type(&req.path);
            send_bytes(stream, 200, "OK", ctype, None, &[]);
        }
        "GET" => match req.path.as_str() {
            "/" | "/health" => send_service_index(stream, shared),
            "/api/auth/status" => handle_get_api_auth_status(stream, peer, req, shared),
            "/api/telemetry" => send_json_ok(stream, &collect_telemetry(&shared.cfg)),
            "/api/perf-hud" => {
                let body = crate::perf_hud::read_or_sample_snapshot();
                send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(body.as_bytes()), &[("Cache-Control", "no-store")]);
            }
            "/api/leds" => handle_get_api_leds(stream, &shared.cfg.led_ctl_bin),
            "/api/settings" => handle_get_api_settings(stream, &shared.cfg, &req.target),
            "/api/wifi" => handle_get_api_wifi(stream, &shared.cfg, &req.target),
            "/api/accounts" => handle_get_api_accounts(stream, &shared.cfg),
            "/api/cast" => handle_get_api_cast(stream, shared),
            "/api/dev" => handle_get_api_dev(stream, &shared.cfg, &req.target),
            "/api/dev/board.toml" => handle_get_api_dev_board_toml(stream, &shared.cfg),
            "/api/dev/remote.toml" => handle_get_api_dev_remote_toml(stream, &shared.cfg),
            "/api/dev/logs" => handle_get_api_dev_logs(stream, &shared.cfg, &req.target),
            "/api/qr.png" => match build_qr_png_response(&req.target) {
                Ok(png) => send_bytes(stream, 200, "OK", "image/png", Some(&png), &[("Cache-Control", "no-store")]),
                Err((code, err)) => send_bytes(stream, code, status_reason(code), "application/json; charset=utf-8", Some(err.as_bytes()), &[]),
            },
            _ => send_json_error(stream, 404, "Not Found"),
        },
        "POST" => match req.path.as_str() {
            "/api/auth/request-pin" => handle_post_auth_request_pin(stream, peer, req, shared),
            "/api/auth/login" => handle_post_auth_login(stream, peer, req, shared),
            "/api/auth/logout" => handle_post_auth_logout(stream, req, shared),
            "/api/auth/password" => handle_post_auth_password(stream, req, shared),
            "/api/remote" => handle_post_api_remote(stream, req, shared),
            "/api/leds" => handle_post_api_leds(stream, req, &shared.csrf_token, &shared.cfg.led_ctl_bin),
            "/leds/apply" => handle_post_leds_apply(stream, req, &shared.csrf_token, &shared.cfg.led_ctl_bin),
            "/api/dev" => handle_post_api_dev(stream, req, &shared.csrf_token, &shared.cfg),
            "/api/settings" => handle_post_api_settings(stream, req, &shared.csrf_token, &shared.cfg),
            "/settings/apply" => handle_post_settings_apply(stream, req, &shared.csrf_token, &shared.cfg),
            "/api/wifi" => handle_post_api_wifi(stream, req, &shared.csrf_token, &shared.cfg),
            "/api/accounts" => handle_post_api_accounts(stream, req, &shared.csrf_token, &shared.cfg),
            "/api/cast" => handle_post_api_cast(stream, req, shared),
            "/api/input" => handle_post_api_input(stream, req, shared),
            "/action" => handle_post_action(stream, req, shared),
            _ => send_text(stream, 404, "text/plain; charset=utf-8", "Not Found"),
        },
        _ => send_text(stream, 405, "text/plain; charset=utf-8", "Method Not Allowed"),
    }
}

fn handle_post_api_remote(stream: &mut TcpStream, req: &HttpRequest, shared: &HubShared) {
    let Some(body_obj) = crate::web_proxy::parse_json_csrf_or_reply(stream, req, &shared.csrf_token) else {
        return;
    };

    let act = body_obj
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if act == "restart_kodi" {
        if spawn_detached(&shared.cfg.mode_switch_bin, &["linuxtv"]) {
            let b = serde_json::json!({"ok": true, "action": act, "dispatched": true}).to_string();
            send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        } else {
            send_json_error(stream, 400, "Failed to restart Kodi");
        }
        return;
    }
    if act == "fstrim" {
        let ok = if is_root_uid() {
            spawn_detached("fstrim", &["/"])
        } else {
            spawn_detached("sudo", &["-n", "fstrim", "/"])
        };
        if ok {
            let b = serde_json::json!({"ok": true, "action": act, "dispatched": true}).to_string();
            send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        } else {
            send_json_error(stream, 400, "Failed to run fstrim");
        }
        return;
    }
    if act == "perf_hud" {
        let enabled = crate::perf_hud::toggle_perf_hud();
        let b = serde_json::json!({"ok": true, "action": act, "enabled": enabled}).to_string();
        send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
        return;
    }

    let Some((method, params)) = map_kodi_remote_action(&act) else {
        send_json_error(stream, 400, "Invalid remote action.");
        return;
    };

    if let Ok(res) = kodi_jsonrpc(&shared.cfg.kodi_rpc_host, shared.cfg.kodi_rpc_port, method, params, 1200) {
        let b = serde_json::json!({"ok": true, "action": act, "dispatched": true, "kodi": res}).to_string();
        send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(b.as_bytes()), &[]);
    } else {
        let err_msg = shared.cfg.i18n_msg("webhub", "kodi_offline", "Kodi offline or unreachable.");
        send_json_error(stream, 400, &err_msg);
    }
}

fn handle_post_action(stream: &mut TcpStream, req: &HttpRequest, shared: &HubShared) {
    let raw = String::from_utf8_lossy(&req.body);
    let form = parse_form_urlencoded(&raw);
    let tok = form.get("token").map_or("", String::as_str);
    if !ct_eq(tok, &shared.csrf_token) {
        send_text(stream, 403, "text/plain; charset=utf-8", "Invalid CSRF token");
        return;
    }
    let op = form.get("op").map_or("", String::as_str);
    let user = &shared.cfg.user;
    match op {
        "theme_cyber" => { spawn_as_user(user, "/usr/local/bin/theme-switcher", &["Nura-CyberDark"]); }
        "theme_nordic" => { spawn_as_user(user, "/usr/local/bin/theme-switcher", &["Nura-Nordic-Blue"]); }
        "theme_macos" => { spawn_as_user(user, "/usr/local/bin/theme-switcher", &["Nura-MacOS-Glass"]); }
        "theme_next" => { spawn_as_user(user, "/usr/local/bin/theme-switcher", &["--next"]); }
        "photoframe" => { spawn_as_user(user, "feh", &["-F", "-Z", "-D", "8", "/usr/share/backgrounds"]); }
        "mode_linuxtv" => { spawn_detached(&shared.cfg.mode_switch_bin, &["linuxtv"]); }
        "mode_pcbox" | "mode_desktop" => { spawn_detached(&shared.cfg.mode_switch_bin, &["pcbox"]); }
        "install" => {
            let prof = form.get("profile").map_or("", String::as_str);
            if shared.allowed_profiles.contains(prof) {
                spawn_detached("/usr/local/bin/appliance-ctl", &["install", prof]);
            }
        }
        _ => {}
    }
    send_json_ok(stream, &json!({"ok": true, "op": op}));
}

fn is_root_uid() -> bool {
    #[cfg(target_os = "linux")]
    // SAFETY: `libc::geteuid()` takes no pointers and always succeeds.
    unsafe {
        libc::geteuid() == 0
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}
