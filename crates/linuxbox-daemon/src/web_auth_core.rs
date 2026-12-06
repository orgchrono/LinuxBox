//! Pure FCIS authentication helpers, cookie parser, PIN store, and rate-limiter for Web Hub.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::web_core::constant_time_eq;

pub const SESSION_TTL_SECS: u64 = 86_400;
pub const PIN_TTL_SECS: u64 = 300;
pub const LOCKOUT_SECS: u64 = 60;
pub const MAX_AUTH_FAILURES: u32 = 5;
const MAX_ACTIVE_SESSIONS: usize = 64;
const MAX_TRACKED_FAILURES: usize = 128;

#[must_use]
pub fn is_loopback_peer_str(ip: &str) -> bool {
    let trimmed = ip.trim();
    if trimmed == "::1" || trimmed == "[::1]" {
        return true;
    }
    let v4_part = trimmed
        .strip_prefix("::ffff:")
        .or_else(|| trimmed.strip_prefix("::FFFF:"))
        .unwrap_or(trimmed);
    let mut octets = v4_part.split('.');
    let Some(first) = octets.next().and_then(|o| o.parse::<u8>().ok()) else {
        return false;
    };
    let rest_valid = octets.clone().count() == 3 && octets.all(|o| o.parse::<u8>().is_ok());
    rest_valid && first == 127
}

#[must_use]
pub fn is_public_path(method: &str, path: &str) -> bool {
    match method {
        "HEAD" => true,
        "GET" => path == "/login" || path.starts_with("/static/") || path == "/api/auth/status",
        "POST" => matches!(
            path,
            "/api/auth/request-pin" | "/api/auth/login" | "/api/auth/logout"
        ),
        _ => false,
    }
}

#[must_use]
pub fn login_redirect_location(path: &str) -> String {
    match path {
        "/leds" | "/settings" | "/accounts" | "/dev" | "/cast" | "/clock" => {
            format!("/login?next={path}")
        }
        _ => "/login".to_string(),
    }
}

#[must_use]
pub fn pin_response_payload(
    ttl_sec: u64,
    tv_notified: bool,
    pin: &str,
    loopback: bool,
) -> Value {
    let mut body = json!({
        "ok": true,
        "ttl_sec": ttl_sec,
        "tv_notified": tv_notified,
    });
    if loopback {
        body["pin"] = json!(pin);
    }
    body
}

#[must_use]
pub fn extract_cookie_value(cookie_header: &str, name: &str) -> Option<String> {
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        if k.trim() == name {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

#[must_use]
pub fn format_six_digit_pin(raw_u32: u32) -> String {
    format!("{:06}", raw_u32 % 1_000_000)
}

#[derive(Debug, Default)]
pub struct AuthSessionStore {
    sessions: BTreeMap<String, u64>,
    current_pin: Option<(String, u64)>,
    failures: BTreeMap<String, (u32, u64)>,
}

impl AuthSessionStore {
    pub fn prune(&mut self, now_secs: u64) {
        self.sessions.retain(|_, &mut exp| exp > now_secs);
        self.failures
            .retain(|_, &mut (_, lock_until)| lock_until == 0 || lock_until > now_secs);
        if let Some((_, exp)) = &self.current_pin
            && *exp <= now_secs
        {
            self.current_pin = None;
        }
    }

    #[must_use]
    pub fn is_locked_out(&mut self, peer_key: &str, now_secs: u64) -> Option<u64> {
        self.prune(now_secs);
        if let Some(&(_, lock_until)) = self.failures.get(peer_key)
            && lock_until > now_secs
        {
            return Some(lock_until - now_secs);
        }
        None
    }

    pub fn record_failure(&mut self, peer_key: &str, now_secs: u64) {
        self.prune(now_secs);
        if self.failures.len() >= MAX_TRACKED_FAILURES
            && !self.failures.contains_key(peer_key)
            && let Some(first_key) = self.failures.keys().next().cloned()
        {
            self.failures.remove(&first_key);
        }
        let entry = self.failures.entry(peer_key.to_string()).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= MAX_AUTH_FAILURES {
            entry.1 = now_secs.saturating_add(LOCKOUT_SECS);
            entry.0 = 0;
        }
    }

    pub fn clear_failures(&mut self, peer_key: &str) {
        self.failures.remove(peer_key);
    }

    pub fn issue_pin(&mut self, pin: String, now_secs: u64) {
        self.prune(now_secs);
        self.current_pin = Some((pin, now_secs.saturating_add(PIN_TTL_SECS)));
    }

    pub fn verify_and_consume_pin(&mut self, candidate: &str, now_secs: u64) -> bool {
        self.prune(now_secs);
        let Some((expected, exp)) = self.current_pin.as_ref() else {
            return false;
        };
        if *exp <= now_secs {
            self.current_pin = None;
            return false;
        }
        let ok = constant_time_eq(candidate.trim(), expected);
        if ok {
            self.current_pin = None;
        }
        ok
    }

    pub fn create_session(&mut self, sid: String, now_secs: u64) {
        self.prune(now_secs);
        if self.sessions.len() >= MAX_ACTIVE_SESSIONS
            && let Some(oldest_sid) = self
                .sessions
                .iter()
                .min_by_key(|(_, exp)| *exp)
                .map(|(k, _)| k.clone())
        {
            self.sessions.remove(&oldest_sid);
        }
        self.sessions.insert(sid, now_secs.saturating_add(SESSION_TTL_SECS));
    }

    #[must_use]
    pub fn validate_session(&mut self, sid: &str, now_secs: u64) -> bool {
        self.prune(now_secs);
        self.sessions.get(sid).is_some_and(|&exp| exp > now_secs)
    }

    pub fn revoke_session(&mut self, sid: &str) {
        self.sessions.remove(sid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_loopback_and_ipv4_mapped_loopback() {
        assert!(is_loopback_peer_str("127.0.0.1"));
        assert!(is_loopback_peer_str("127.0.1.1"));
        assert!(is_loopback_peer_str("::1"));
        assert!(is_loopback_peer_str("::ffff:127.0.0.1"));
        assert!(!is_loopback_peer_str("192.168.100.50"));
        assert!(!is_loopback_peer_str("127.1"));
    }

    #[test]
    fn enforces_public_paths_and_parses_cookies() {
        assert!(is_public_path("GET", "/login"));
        assert!(is_public_path("GET", "/static/common.css"));
        assert!(is_public_path("POST", "/api/auth/login"));
        assert!(!is_public_path("GET", "/api/dev"));
        assert!(!is_public_path("GET", "/"));
        assert!(!is_public_path("POST", "/api/auth/password"));

        let hdr = "theme=dark; linuxbox_sid=abc123def; foo=bar";
        assert_eq!(extract_cookie_value(hdr, "linuxbox_sid").as_deref(), Some("abc123def"));
        assert_eq!(extract_cookie_value(hdr, "missing"), None);
    }

    #[test]
    fn manages_single_use_pin_sessions_and_lockout_deterministically() {
        let mut store = AuthSessionStore::default();
        store.issue_pin(format_six_digit_pin(42), 1000);
        assert!(!store.verify_and_consume_pin("000001", 1010));
        assert!(store.verify_and_consume_pin("000042", 1010));
        assert!(!store.verify_and_consume_pin("000042", 1011));

        store.issue_pin("123456".into(), 2000);
        assert!(!store.verify_and_consume_pin("123456", 2000 + PIN_TTL_SECS));

        for _ in 0..MAX_AUTH_FAILURES {
            store.record_failure("192.168.100.5", 3000);
        }
        assert_eq!(store.is_locked_out("192.168.100.5", 3010), Some(LOCKOUT_SECS - 10));
        assert_eq!(store.is_locked_out("192.168.100.5", 3000 + LOCKOUT_SECS), None);

        store.create_session("sid-1".into(), 4000);
        assert!(store.validate_session("sid-1", 4005));
        store.revoke_session("sid-1");
        assert!(!store.validate_session("sid-1", 4006));
    }

    #[test]
    fn builds_safe_login_redirect_and_loopback_pin_payload() {
        assert_eq!(login_redirect_location("/"), "/login");
        assert_eq!(login_redirect_location("/unknown"), "/login");
        assert_eq!(login_redirect_location("/leds"), "/login?next=/leds");
        assert_eq!(login_redirect_location("/cast"), "/login?next=/cast");
        assert_eq!(login_redirect_location("/settings"), "/login?next=/settings");

        let lan_body = pin_response_payload(300, true, "654321", false);
        assert_eq!(lan_body.get("ok"), Some(&json!(true)));
        assert_eq!(lan_body.get("pin"), None);

        let local_body = pin_response_payload(300, true, "654321", true);
        assert_eq!(local_body.get("pin"), Some(&json!("654321")));
    }
}
