#![forbid(unsafe_code)]
//! Pure FCIS QR URL builders, companion pairing URI generator, and `/api/qr.png` adapter.

use serde_json::json;

use crate::accounts_core::url_encode_component;
use crate::qr_core::render_qr_png;
use crate::web_core::query_param;

#[must_use]
pub fn build_hub_lan_url(ip: &str, port: u16) -> String {
    let trimmed = ip.trim();
    let host = if trimmed.is_empty() { "linuxbox.local" } else { trimmed };
    if port == 80 {
        format!("http://{host}")
    } else {
        format!("http://{host}:{port}")
    }
}

#[must_use]
pub fn build_companion_pair_uri(
    host: &str,
    http_port: u16,
    udp_port: u16,
    adb_port: u16,
    vnc_port: u16,
    kodi_port: u16,
    token: &str,
) -> String {
    let clean_host = if host.trim().is_empty() { "127.0.0.1" } else { host.trim() };
    format!(
        "linuxbox://pair?host={}&http={http_port}&udp={udp_port}&adb={adb_port}&vnc={vnc_port}&kodi={kodi_port}&token={}",
        url_encode_component(clean_host),
        url_encode_component(token.trim()),
    )
}

pub fn build_qr_png_response(target: &str) -> Result<Vec<u8>, (u16, String)> {
    let data = query_param(target, "data").unwrap_or_default();
    if data.is_empty() || data.len() > 210 {
        let err = json!({"ok": false, "error": "Missing or oversized 'data' parameter (max 210 bytes)"});
        return Err((400, err.to_string()));
    }
    render_qr_png(&data, 8, 4)
        .map_err(|e| (400, json!({"ok": false, "error": e}).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_lan_urls_companion_uri_and_qr_png_bytes() {
        assert_eq!(build_hub_lan_url("192.168.100.21", 8080), "http://192.168.100.21:8080");
        assert_eq!(build_hub_lan_url("", 80), "http://linuxbox.local");
        let pair = build_companion_pair_uri("192.168.100.21", 8080, 8086, 5555, 5900, 8085, "abcd1234");
        assert!(pair.starts_with("linuxbox://pair?host=192.168.100.21&http=8080&udp=8086&adb=5555&vnc=5900&kodi=8085&token=abcd1234"));
        let png = build_qr_png_response("/api/qr.png?data=https%3A%2F%2Fexample.org").unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(build_qr_png_response("/api/qr.png").is_err());
    }
}
