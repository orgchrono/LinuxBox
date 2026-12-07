//! Pure FCIS HTTP, CSRF, routing, URL form decoding, and API helpers for headless `web-hub`.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use serde_json::Value;

pub const MAX_HTTP_HEAD_BYTES: usize = 32 * 1024;
pub const MAX_HTTP_BODY_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: String,
    pub target: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub type ParsedHttpHead = (String, String, String, Vec<(String, String)>, usize);

pub fn parse_http_head(raw_head: &[u8]) -> Result<ParsedHttpHead, (u16, &'static str)> {
    let head_str = String::from_utf8_lossy(raw_head);
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().unwrap_or("").trim();
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("/").to_string();
    if method.is_empty() {
        return Err((400, "Bad Request"));
    }
    let path = target.split('?').next().unwrap_or("/").to_string();
    let mut headers = Vec::new();
    let mut content_len = 0usize;
    for ln in lines {
        if ln.is_empty() {
            continue;
        }
        let Some((k, v)) = ln.split_once(':') else {
            continue;
        };
        let key = k.trim().to_string();
        let val = v.trim().to_string();
        if key.eq_ignore_ascii_case("content-length") {
            content_len = val.parse::<usize>().unwrap_or(0);
            if content_len > MAX_HTTP_BODY_BYTES {
                return Err((413, "Payload Too Large"));
            }
        }
        headers.push((key, val));
    }
    Ok((method, target, path, headers, content_len))
}

pub fn precheck_json_csrf(req: &HttpRequest, expected_csrf: &str) -> Result<Value, (u16, String)> {
    let raw = String::from_utf8_lossy(&req.body);
    let body_obj: Value = if raw.trim().is_empty() {
        Value::Object(serde_json::Map::default())
    } else {
        serde_json::from_str(&raw).map_err(|_| {
            (400, serde_json::json!({"ok": false, "error": "Invalid JSON"}).to_string())
        })?
    };
    let Some(obj) = body_obj.as_object() else {
        return Err((
            400,
            serde_json::json!({"ok": false, "error": "Payload must be JSON object"}).to_string(),
        ));
    };
    let tok = req
        .header("x-csrf-token")
        .or_else(|| obj.get("token").and_then(Value::as_str))
        .unwrap_or("");
    if !constant_time_eq(tok, expected_csrf) {
        return Err((
            403,
            serde_json::json!({"ok": false, "error": "Invalid CSRF token"}).to_string(),
        ));
    }
    Ok(body_obj)
}

pub fn map_kodi_remote_action(act: &str) -> Option<(&'static str, Option<Value>)> {
    Some(match act {
        "up" => ("Input.Up", None),
        "down" => ("Input.Down", None),
        "left" => ("Input.Left", None),
        "right" => ("Input.Right", None),
        "select" => ("Input.Select", None),
        "back" => ("Input.Back", None),
        "home" => ("Input.Home", None),
        "context" => ("Input.ContextMenu", None),
        "info" => ("Input.Info", None),
        "play_pause" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "playpause"}))),
        "stop" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "stop"}))),
        "vol_up" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "volumeup"}))),
        "vol_down" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "volumedown"}))),
        "mute" => ("Application.SetMute", Some(serde_json::json!({"mute": "toggle"}))),
        "subtitles" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "showsubtitles"}))),
        "next_subtitle" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "nextsubtitle"}))),
        "aspect" => ("Input.ExecuteAction", Some(serde_json::json!({"action": "aspectratio"}))),
        "bookmark" => ("GUI.ActivateWindow", Some(serde_json::json!({"window": "videobookmarks"}))),
        "favourites" => ("GUI.ActivateWindow", Some(serde_json::json!({"window": "favourites"}))),
        _ => return None,
    })
}

pub fn head_content_type(path: &str) -> &'static str {
    if matches!(
        path,
        "/api/dev/board.toml" | "/api/dev/remote.toml" | "/api/dev/logs"
    ) {
        "text/plain; charset=utf-8"
    } else if path == "/api/qr.png" {
        "image/png"
    } else {
        "application/json; charset=utf-8"
    }
}

pub fn query_param(target: &str, key: &str) -> Option<String> {
    let (_, qs) = target.split_once('?')?;
    parse_form_urlencoded(qs).remove(key)
}

pub fn parse_form_urlencoded(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for pair in raw.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        map.insert(percent_decode(k), percent_decode(v));
    }
    map
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(val) = u8::from_str_radix(&String::from_utf8_lossy(&bytes[i + 1..i + 3]), 16)
        {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        502 => "Bad Gateway",
        _ => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_http_head_and_rejects_bad_csrf() {
        let raw = b"POST /api/leds HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nX-CSRF-Token: wrong\r\nContent-Length: 2";
        let (method, _, path, headers, clen) = parse_http_head(raw).unwrap();
        assert_eq!(method, "POST");
        assert_eq!(path, "/api/leds");
        assert_eq!(clen, 2);

        let req = HttpRequest {
            method,
            target: "/api/leds".into(),
            path,
            headers,
            body: b"{}".to_vec(),
        };
        let err = precheck_json_csrf(&req, "expected123").unwrap_err();
        assert_eq!(err.0, 403);
        assert!(err.1.contains("Invalid CSRF token"));

        let ok_req = HttpRequest {
            method: "POST".into(),
            target: "/api/remote".into(),
            path: "/api/remote".into(),
            headers: vec![("X-CSRF-Token".into(), "expected123".into())],
            body: br#"{"action":"up"}"#.to_vec(),
        };
        assert!(precheck_json_csrf(&ok_req, "expected123").is_ok());
    }

    #[test]
    fn decodes_form_and_maps_remote_actions() {
        let form = parse_form_urlencoded("token=abc%20123&op=mode_linuxtv");
        assert_eq!(form.get("token").map(String::as_str), Some("abc 123"));
        assert_eq!(form.get("op").map(String::as_str), Some("mode_linuxtv"));
        assert_eq!(map_kodi_remote_action("up").unwrap().0, "Input.Up");
        assert_eq!(map_kodi_remote_action("mute").unwrap().0, "Application.SetMute");
        assert_eq!(map_kodi_remote_action("subtitles").unwrap().0, "Input.ExecuteAction");
        assert_eq!(map_kodi_remote_action("aspect").unwrap().0, "Input.ExecuteAction");
        assert_eq!(map_kodi_remote_action("bookmark").unwrap().0, "GUI.ActivateWindow");
        assert_eq!(map_kodi_remote_action("favourites").unwrap().0, "GUI.ActivateWindow");
        assert!(map_kodi_remote_action("bogus").is_none());
    }

    #[test]
    fn rejects_oversized_body_malformed_http_and_invalid_json_csrf_attempts() {
        assert_eq!(parse_http_head(b"\r\n"), Err((400, "Bad Request")));
        let too_big = format!("POST /api/leds HTTP/1.1\r\nContent-Length: {}", MAX_HTTP_BODY_BYTES + 1);
        assert_eq!(parse_http_head(too_big.as_bytes()), Err((413, "Payload Too Large")));

        for bad_body in [b"{not-json".as_slice(), b"[1,2,3]"] {
            let req = HttpRequest {
                method: "POST".into(),
                target: "/api/leds".into(),
                path: "/api/leds".into(),
                headers: vec![("x-csrf-token".into(), "tok".into())],
                body: bad_body.to_vec(),
            };
            assert_eq!(precheck_json_csrf(&req, "tok").unwrap_err().0, 400);
        }
        assert_eq!(head_content_type("/health"), "application/json; charset=utf-8");
        assert_eq!(head_content_type("/api/qr.png"), "image/png");
    }
}
