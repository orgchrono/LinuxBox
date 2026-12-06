//! HTTP wire framing helpers for Web Hub.

use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::{Map, Value, json};

use crate::web_core::{
    HttpRequest, MAX_HTTP_HEAD_BYTES, parse_http_head, precheck_json_csrf, status_reason,
};

pub fn read_http_request(stream: &mut TcpStream) -> Result<Option<HttpRequest>, (u16, &'static str)> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let mut head_end = None;

    while head_end.is_none() {
        match stream.read(&mut tmp) {
            Ok(0) => {
                if buf.is_empty() {
                    return Ok(None);
                }
                return Err((400, "Incomplete HTTP Request"));
            }
            Ok(n) => {
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    head_end = Some(pos);
                } else if buf.len() > MAX_HTTP_HEAD_BYTES {
                    return Err((431, "Request Header Fields Too Large"));
                }
            }
            Err(_) => return Err((408, "Request Timeout")),
        }
    }

    let split_pos = head_end.unwrap_or(0);
    let (method, target, path, headers, content_len) = parse_http_head(&buf[..split_pos])?;
    let mut body = buf[split_pos + 4..].to_vec();
    while body.len() < content_len {
        let need = (content_len - body.len()).min(tmp.len());
        match stream.read(&mut tmp[..need]) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&tmp[..n]),
            Err(_) => return Err((408, "Body Read Timeout")),
        }
    }
    body.truncate(content_len);

    Ok(Some(HttpRequest {
        method,
        target,
        path,
        headers,
        body,
    }))
}

pub fn send_text(stream: &mut TcpStream, code: u16, ctype: &str, msg: &str) {
    send_bytes(stream, code, status_reason(code), ctype, Some(msg.as_bytes()), &[]);
}

pub fn send_bytes(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    ctype: &str,
    body: Option<&[u8]>,
    extra_headers: &[(&str, &str)],
) {
    use std::fmt::Write;
    let len = body.map_or(0, <[u8]>::len);
    let mut head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {len}\r\nConnection: close\r\n"
    );
    for (k, v) in extra_headers {
        let _ = write!(head, "{k}: {v}\r\n");
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    if let Some(data) = body {
        let _ = stream.write_all(data);
    }
    let _ = stream.flush();
}

pub(crate) fn parse_json_csrf_or_reply(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
) -> Option<Value> {
    match precheck_json_csrf(req, csrf_token) {
        Ok(v) => Some(v),
        Err((code, msg)) => {
            send_bytes(
                stream,
                code,
                status_reason(code),
                "application/json; charset=utf-8",
                Some(msg.as_bytes()),
                &[],
            );
            None
        }
    }
}

pub fn handle_csrf_json_post<F>(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
    apply: F,
) where
    F: FnOnce(&Map<String, Value>) -> Result<Value, String>,
{
    let Some(body_val) = parse_json_csrf_or_reply(stream, req, csrf_token) else {
        return;
    };
    let mut patch = body_val.as_object().cloned().unwrap_or_default();
    patch.remove("token");
    match apply(&patch) {
        Ok(mut res) => {
            if let Some(obj) = res.as_object_mut() {
                obj.insert("ok".into(), json!(true));
            }
            let txt = serde_json::to_string(&res).unwrap_or_else(|_| "{\"ok\":true}".into());
            send_bytes(stream, 200, "OK", "application/json; charset=utf-8", Some(txt.as_bytes()), &[("Cache-Control", "no-store")]);
        }
        Err(err) => {
            let txt = json!({"ok": false, "error": err}).to_string();
            send_bytes(stream, 400, "Bad Request", "application/json; charset=utf-8", Some(txt.as_bytes()), &[("Cache-Control", "no-store")]);
        }
    }
}
