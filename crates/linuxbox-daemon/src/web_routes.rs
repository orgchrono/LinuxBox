//! HTTP route dispatch (with closure factories for HTML/API views) and action handlers.

use std::net::{IpAddr, TcpStream};

use serde_json::Value;

use crate::accounts_cmd::{handle_get_api_accounts, handle_post_api_accounts, render_accounts_html};
use crate::common::{RuntimeConfig, ct_eq, kodi_jsonrpc, spawn_as_user, spawn_detached};
use crate::web_auth::{
    enforce_lan_auth, handle_get_api_auth_status, handle_post_auth_login,
    handle_post_auth_logout, handle_post_auth_password, handle_post_auth_request_pin,
    render_login_html,
};
use crate::web_cast::{
    handle_get_api_cast, handle_post_api_cast, handle_post_api_input, render_cast_html,
};
use crate::web_core::{
    HttpRequest, head_content_type, map_kodi_remote_action, parse_form_urlencoded, status_reason,
};
use crate::web_dash::{render_clock_html, render_dash_html};
use crate::web_dev::{
    handle_get_api_dev, handle_get_api_dev_board_toml, handle_get_api_dev_logs,
    handle_get_api_dev_remote_toml, handle_post_api_dev, handle_post_leds_apply, render_dev_html,
};
use crate::web_hub::HubShared;
use crate::web_leds::{handle_get_api_leds, handle_post_api_leds, render_leds_html};
use crate::web_proxy::{send_bytes, send_text};
use crate::web_qr_core::build_qr_png_response;
use crate::web_settings::{
    handle_get_api_settings, handle_post_api_settings, handle_post_settings_apply,
    render_settings_html,
};
use crate::web_telemetry::collect_telemetry;
use crate::web_wifi::{handle_get_api_wifi, handle_post_api_wifi};

type HtmlRenderer = fn(&RuntimeConfig, &str) -> String;

const STATIC_ASSETS: &[(&str, &str, &str)] = &[
    ("/static/common.css", "text/css; charset=utf-8", include_str!("../../../assets/web/common.css")),
    ("/static/fp-core.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/fp-core.js")),
    ("/static/qr.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/qr.js")),
    ("/static/common.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/common.js")),
    ("/static/clock.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/clock.js")),
    ("/static/login.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/login.js")),
    ("/static/dash.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/dash.js")),
    ("/static/accounts.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/accounts.js")),
    ("/static/leds.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/leds.js")),
    ("/static/settings.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/settings.js")),
    ("/static/settings-wifi.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/settings-wifi.js")),
    ("/static/cast.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/cast.js")),
    ("/static/dev.js", "application/javascript; charset=utf-8", include_str!("../../../assets/web/dev.js")),
];

fn send_rendered_html(stream: &mut TcpStream, html: &str, no_store: bool) {
    let headers: &[(&str, &str)] = if no_store {
        &[("Cache-Control", "no-store")]
    } else {
        &[]
    };
    send_bytes(
        stream,
        200,
        "OK",
        "text/html; charset=utf-8",
        Some(html.as_bytes()),
        headers,
    );
}

fn send_html_page(stream: &mut TcpStream, shared: &HubShared, render: HtmlRenderer, no_store: bool) {
    send_rendered_html(stream, &render(&shared.cfg, &shared.csrf_token), no_store);
}

fn send_json_error(stream: &mut TcpStream, code: u16, msg: &str) {
    let body = serde_json::json!({"ok": false, "error": msg}).to_string();
    send_bytes(
        stream,
        code,
        status_reason(code),
        "application/json; charset=utf-8",
        Some(body.as_bytes()),
        &[],
    );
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
        "GET" => match STATIC_ASSETS.iter().find(|&&(p, _, _)| p == req.path.as_str()) {
            Some(&(_, ctype, body)) => {
                send_bytes(stream, 200, "OK", ctype, Some(body.as_bytes()), &[("Cache-Control", "public, max-age=300")]);
            }
            None => match req.path.as_str() {
                "/login" => send_html_page(stream, shared, render_login_html, true),
                "/leds" => send_html_page(stream, shared, render_leds_html, true),
                "/dev" => send_html_page(stream, shared, render_dev_html, true),
                "/settings" => send_html_page(stream, shared, render_settings_html, true),
                "/accounts" => send_html_page(stream, shared, render_accounts_html, true),
                "/cast" => send_rendered_html(stream, &render_cast_html(shared), true),
                "/clock" => send_html_page(stream, shared, render_clock_html, false),
                "/api/auth/status" => handle_get_api_auth_status(stream, peer, req, shared),
                "/api/telemetry" => {
                    let body = serde_json::to_vec(&collect_telemetry(&shared.cfg)).unwrap_or_else(|_| b"{}".to_vec());
                    send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(&body), &[("Cache-Control", "no-store")]);
                }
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
                _ => send_html_page(stream, shared, render_dash_html, false),
            },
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
    send_bytes(stream, 303, "See Other", "text/plain; charset=utf-8", None, &[("Location", "/")]);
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
