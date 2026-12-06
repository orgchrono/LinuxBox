//! LAN session authentication, TV PIN challenge, and blind password rotation handlers.

use std::fs::File;
use std::io::Read;
use std::net::{IpAddr, TcpStream};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::auth_ctl::{build_auth_status, rotate_user_password, verify_user_password};
use crate::common::{RuntimeConfig, atomic_write_file, kodi_jsonrpc, random_hex_16_bytes};
use crate::web_dash::render_screen;

const HTML_LOGIN: &str = include_str!("../../../assets/web/login.html");

#[must_use]
pub fn render_login_html(cfg: &RuntimeConfig, csrf_token: &str) -> String {
    let sec = build_auth_status(&cfg.user);
    render_screen(cfg, HTML_LOGIN, csrf_token, "__INITIAL_AUTH_JSON__", &sec)
}
use crate::web_auth_core::{
    PIN_TTL_SECS, SESSION_TTL_SECS, extract_cookie_value, format_six_digit_pin,
    is_loopback_peer_str, is_public_path, login_redirect_location, pin_response_payload,
};

fn is_loopback_peer(peer: IpAddr) -> bool {
    match peer {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
                || is_loopback_peer_str(&peer.to_string())
        }
    }
}
use crate::web_core::{HttpRequest, status_reason};
use crate::web_hub::HubShared;
use crate::web_proxy::{parse_json_csrf_or_reply, send_bytes};

const COOKIE_NAME: &str = "linuxbox_sid";
const PIN_FILE_PATH: &str = "/run/linuxbox-web-pin.txt";

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn generate_six_digit_pin() -> String {
    let mut buf = [0u8; 4];
    if let Ok(mut f) = File::open("/dev/urandom")
        && f.read_exact(&mut buf).is_ok()
    {
        return format_six_digit_pin(u32::from_le_bytes(buf));
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    format_six_digit_pin(nanos ^ std::process::id())
}

fn send_json(stream: &mut TcpStream, code: u16, body: &Value, extra_headers: &[(&str, &str)]) {
    let raw = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        code,
        status_reason(code),
        "application/json; charset=utf-8",
        Some(&raw),
        extra_headers,
    );
}

#[must_use]
pub(crate) fn is_authenticated(req: &HttpRequest, peer: IpAddr, shared: &HubShared) -> bool {
    if is_loopback_peer(peer) {
        return true;
    }
    let Some(cookie_hdr) = req.header("cookie") else {
        return false;
    };
    let Some(sid) = extract_cookie_value(cookie_hdr, COOKIE_NAME) else {
        return false;
    };
    let now = now_unix_secs();
    let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    store.validate_session(&sid, now)
}

#[must_use]
pub(crate) fn enforce_lan_auth(
    stream: &mut TcpStream,
    peer: IpAddr,
    req: &HttpRequest,
    shared: &HubShared,
) -> bool {
    if is_public_path(&req.method, &req.path) || is_authenticated(req, peer, shared) {
        return true;
    }
    if req.path.starts_with("/api/") || req.method == "POST" {
        let body = json!({
            "ok": false,
            "error": "Authentication required",
            "login_url": "/login",
        });
        send_json(stream, 401, &body, &[("Cache-Control", "no-store")]);
    } else {
        let loc = login_redirect_location(&req.path);
        send_bytes(
            stream,
            303,
            "See Other",
            "text/plain; charset=utf-8",
            None,
            &[("Location", loc.as_str()), ("Cache-Control", "no-store")],
        );
    }
    false
}

pub(crate) fn handle_get_api_auth_status(
    stream: &mut TcpStream,
    peer: IpAddr,
    req: &HttpRequest,
    shared: &HubShared,
) {
    let body = json!({
        "ok": true,
        "authenticated": is_authenticated(req, peer, shared),
        "loopback": is_loopback_peer(peer),
        "security": build_auth_status(&shared.cfg.user),
    });
    send_json(stream, 200, &body, &[("Cache-Control", "no-store")]);
}

pub(crate) fn handle_post_auth_request_pin(
    stream: &mut TcpStream,
    peer: IpAddr,
    req: &HttpRequest,
    shared: &HubShared,
) {
    if parse_json_csrf_or_reply(stream, req, &shared.csrf_token).is_none() {
        return;
    }

    let pin = generate_six_digit_pin();
    let now = now_unix_secs();
    {
        let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.issue_pin(pin.clone(), now);
    }
    let _ = atomic_write_file(PIN_FILE_PATH, format!("{pin}\n").as_bytes(), 0o600);

    let tv_title = shared.cfg.i18n_msg("webhub", "auth_tv_pin_title", "LinuxBox Web Hub PIN");
    let tv_msg = shared
        .cfg
        .i18n_msg("webhub", "auth_tv_pin_msg", "Enter PIN {pin} to sign in")
        .replace("{pin}", &pin);
    let tv_ok = kodi_jsonrpc(
        &shared.cfg.kodi_rpc_host,
        shared.cfg.kodi_rpc_port,
        "GUI.ShowNotification",
        Some(json!({
            "title": tv_title,
            "message": tv_msg,
            "displaytime": 20_000,
        })),
        1500,
    )
    .is_ok();

    let body = pin_response_payload(PIN_TTL_SECS, tv_ok, &pin, is_loopback_peer(peer));
    send_json(stream, 200, &body, &[("Cache-Control", "no-store")]);
}

pub(crate) fn handle_post_auth_login(
    stream: &mut TcpStream,
    peer: IpAddr,
    req: &HttpRequest,
    shared: &HubShared,
) {
    let Some(body_val) = parse_json_csrf_or_reply(stream, req, &shared.csrf_token) else {
        return;
    };

    let peer_key = peer.to_string();
    let now = now_unix_secs();
    {
        let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(wait_sec) = store.is_locked_out(&peer_key, now) {
            let body = json!({
                "ok": false,
                "error": format!("Too many failed attempts; retry in {wait_sec}s"),
                "retry_after": wait_sec,
            });
            send_json(stream, 429, &body, &[("Cache-Control", "no-store")]);
            return;
        }
    }

    let pin = body_val.get("pin").and_then(Value::as_str).unwrap_or("").trim();
    let pw = body_val.get("password").and_then(Value::as_str).unwrap_or("");

    let valid = if !pin.is_empty() {
        let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.verify_and_consume_pin(pin, now)
    } else if !pw.is_empty() {
        verify_user_password(&shared.cfg.user, pw)
    } else {
        false
    };

    if !valid {
        let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.record_failure(&peer_key, now);
        send_json(
            stream,
            401,
            &json!({"ok": false, "error": "Invalid PIN or password"}),
            &[("Cache-Control", "no-store")],
        );
        return;
    }

    let sid = random_hex_16_bytes();
    {
        let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.clear_failures(&peer_key);
        store.create_session(sid.clone(), now);
    }
    let cookie = format!(
        "{COOKIE_NAME}={sid}; HttpOnly; SameSite=Strict; Path=/; Max-Age={SESSION_TTL_SECS}"
    );
    send_json(
        stream,
        200,
        &json!({"ok": true}),
        &[("Set-Cookie", &cookie), ("Cache-Control", "no-store")],
    );
}

pub(crate) fn handle_post_auth_logout(
    stream: &mut TcpStream,
    req: &HttpRequest,
    shared: &HubShared,
) {
    if parse_json_csrf_or_reply(stream, req, &shared.csrf_token).is_none() {
        return;
    }
    if let Some(cookie_hdr) = req.header("cookie")
        && let Some(sid) = extract_cookie_value(cookie_hdr, COOKIE_NAME)
    {
        let mut store = shared.auth.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        store.revoke_session(&sid);
    }
    let clear = format!("{COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0");
    send_json(
        stream,
        200,
        &json!({"ok": true}),
        &[("Set-Cookie", &clear), ("Cache-Control", "no-store")],
    );
}

pub(crate) fn handle_post_auth_password(
    stream: &mut TcpStream,
    req: &HttpRequest,
    shared: &HubShared,
) {
    let Some(body_val) = parse_json_csrf_or_reply(stream, req, &shared.csrf_token) else {
        return;
    };

    let cur = body_val.get("current_password").and_then(Value::as_str).unwrap_or("");
    let new_pw = body_val.get("new_password").and_then(Value::as_str).unwrap_or("");
    let confirm = body_val.get("confirm_password").and_then(Value::as_str).unwrap_or("");
    if new_pw != confirm {
        send_json(
            stream,
            400,
            &json!({"ok": false, "error": "Password confirmation does not match"}),
            &[],
        );
        return;
    }

    let sec = build_auth_status(&shared.cfg.user);
    let has_pw = sec.get("user_has_password").and_then(Value::as_bool).unwrap_or(false);
    if has_pw && !verify_user_password(&shared.cfg.user, cur) {
        send_json(
            stream,
            403,
            &json!({"ok": false, "error": "Current password is invalid"}),
            &[],
        );
        return;
    }

    match rotate_user_password(&shared.cfg.user, new_pw) {
        Ok(()) => send_json(
            stream,
            200,
            &json!({"ok": true, "security": build_auth_status(&shared.cfg.user)}),
            &[("Cache-Control", "no-store")],
        ),
        Err(err) => send_json(stream, 400, &json!({"ok": false, "error": err}), &[]),
    }
}
