//! HTTP / MJPEG / chunked / file camera snapshot acquisition for LED optical calibration.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use image::RgbImage;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}

#[derive(Debug, Clone)]
struct ParsedHttpUrl {
    host: String,
    port: u16,
    path: String,
    auth: Option<String>,
}

fn parse_http_url(url: &str) -> Result<ParsedHttpUrl> {
    let rest = url.trim().strip_prefix("http://").with_context(|| {
        format!(
            "Camera URL '{url}' must start with http:// (e.g. http://<camera-ip>:<port>/shot.jpg or /video)"
        )
    })?;
    let (authority, path_part) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (auth, host_port) = match authority.rsplit_once('@') {
        Some((creds, hp)) => (Some(creds.to_string()), hp),
        None => (None, authority),
    };
    let (host, port) = if let Some(hp) = host_port.strip_prefix('[') {
        let end = hp.find(']').context("Invalid IPv6 host in camera URL")?;
        let h = &hp[..end];
        let p = if let Some(p_str) = hp[end + 1..].strip_prefix(':') {
            p_str.parse::<u16>().context("Invalid port in camera URL")?
        } else {
            80
        };
        (format!("[{h}]"), p)
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        (h.to_string(), p_str.parse::<u16>().context("Invalid port in camera URL")?)
    } else {
        (host_port.to_string(), 80)
    };
    if host.is_empty() {
        bail!("Missing host in camera URL '{url}'");
    }
    Ok(ParsedHttpUrl {
        host,
        port,
        path: if path_part.is_empty() { "/".to_string() } else { path_part.to_string() },
        auth,
    })
}

fn resolve_redirect(base: &ParsedHttpUrl, location: &str) -> String {
    let loc = location.trim();
    if loc.starts_with("http://") {
        return loc.to_string();
    }
    let path = if loc.starts_with('/') { loc.to_string() } else { format!("/{loc}") };
    let creds = base.auth.as_ref().map_or_default(|a| format!("{a}@"));
    format!("http://{creds}{}:{}{path}", base.host, base.port)
}

fn read_http_headers(stream: &mut TcpStream) -> Result<(u16, HashMap<String, String>, Vec<u8>)> {
    let mut raw = Vec::new();
    let mut tmp = [0u8; 4096];
    let hdr_end;
    let sep_len;
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            bail!("Unexpected EOF while reading HTTP headers from camera");
        }
        raw.extend_from_slice(&tmp[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            hdr_end = pos;
            sep_len = 4;
            break;
        }
        if let Some(pos) = raw.windows(2).position(|w| w == b"\n\n") {
            hdr_end = pos;
            sep_len = 2;
            break;
        }
        if raw.len() > MAX_HEADER_BYTES {
            bail!("HTTP response headers exceeded {MAX_HEADER_BYTES} bytes");
        }
    }

    let hdr_text = String::from_utf8_lossy(&raw[..hdr_end]);
    let mut lines = hdr_text.lines();
    let status_line = lines.next().context("Empty HTTP response from camera")?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .with_context(|| format!("Invalid HTTP status line: '{status_line}'"))?;

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok((status_code, headers, raw[hdr_end + sep_len..].to_vec()))
}

fn read_chunked_body(stream: &mut TcpStream, leftover: Vec<u8>) -> Result<Vec<u8>> {
    let mut raw = leftover;
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut buf = [0u8; 8192];

    loop {
        let line_end = loop {
            if let Some(rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") {
                break pos + rel;
            }
            let n = stream.read(&mut buf)?;
            if n == 0 {
                bail!("Unexpected EOF in chunked HTTP camera stream");
            }
            if raw.len() + n > MAX_FRAME_BYTES * 2 {
                bail!("Chunked HTTP stream exceeded safety cap");
            }
            raw.extend_from_slice(&buf[..n]);
        };

        let size_line = String::from_utf8_lossy(&raw[pos..line_end]);
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .with_context(|| format!("Invalid HTTP chunk size '{size_hex}'"))?;
        pos = line_end + 2;
        if chunk_len == 0 {
            break;
        }
        if out.len() + chunk_len > MAX_FRAME_BYTES {
            bail!("Camera frame exceeded {MAX_FRAME_BYTES} bytes limit");
        }
        while raw.len() < pos + chunk_len + 2 {
            let n = stream.read(&mut buf)?;
            if n == 0 {
                bail!("Unexpected EOF inside HTTP chunk payload");
            }
            raw.extend_from_slice(&buf[..n]);
        }
        out.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len + 2;
    }
    Ok(out)
}

fn extract_first_jpeg_from_stream(stream: &mut TcpStream, leftover: Vec<u8>) -> Result<Vec<u8>> {
    let mut acc = leftover;
    let mut tmp = [0u8; 8192];
    loop {
        if let Some(soi) = acc.windows(2).position(|w| w == [0xFF, 0xD8])
            && let Some(eoi_rel) = acc[soi + 2..].windows(2).position(|w| w == [0xFF, 0xD9])
        {
            return Ok(acc[soi..soi + 2 + eoi_rel + 2].to_vec());
        }
        if acc.len() > MAX_FRAME_BYTES {
            if let Some(soi) = acc.windows(2).position(|w| w == [0xFF, 0xD8]) {
                acc.drain(..soi);
            } else {
                bail!("No JPEG frame found inside MJPEG stream within 4MB");
            }
        }
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            bail!("MJPEG stream ended before delivering a complete JPEG frame");
        }
        acc.extend_from_slice(&tmp[..n]);
    }
}

fn read_exact_or_eof(
    stream: &mut TcpStream,
    leftover: Vec<u8>,
    content_length: Option<usize>,
) -> Result<Vec<u8>> {
    let mut out = leftover;
    let mut tmp = [0u8; 8192];
    if let Some(len) = content_length {
        if len > MAX_FRAME_BYTES {
            bail!("Camera image Content-Length ({len}) exceeds 4MB limit");
        }
        while out.len() < len {
            let n = stream.read(&mut tmp)?;
            if n == 0 {
                bail!("Truncated camera image ({}/{} bytes)", out.len(), len);
            }
            out.extend_from_slice(&tmp[..n]);
        }
        out.truncate(len);
        return Ok(out);
    }

    while out.len() < MAX_FRAME_BYTES {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&tmp[..n]);
    }
    if out.len() > MAX_FRAME_BYTES {
        bail!("Camera snapshot exceeded 4MB limit");
    }
    Ok(out)
}

fn fetch_http_bytes(url: &str, timeout: Duration, hops_left: u8) -> Result<Vec<u8>> {
    let parsed = parse_http_url(url)?;
    let dial_host = parsed.host.trim_start_matches('[').trim_end_matches(']');
    let addr = format!("{dial_host}:{}", parsed.port)
        .to_socket_addrs()
        .with_context(|| format!("Failed to resolve camera host '{}'", parsed.host))?
        .next()
        .with_context(|| format!("No IP address resolved for '{}'", parsed.host))?;

    let mut stream = TcpStream::connect_timeout(&addr, timeout)
        .with_context(|| format!("Failed to connect to camera at {url}"))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;

    let host_hdr = if parsed.port == 80 {
        parsed.host.clone()
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    };
    let mut req = format!(
        "GET {} HTTP/1.1\r\nHost: {host_hdr}\r\nUser-Agent: linuxbox-led-vision/1.0\r\nAccept: image/jpeg,image/png,multipart/x-mixed-replace,*/*\r\nConnection: close\r\n",
        parsed.path
    );
    if let Some(ref creds) = parsed.auth {
        let _ = write!(req, "Authorization: Basic {}\r\n", encode_base64(creds.as_bytes()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes())?;
    stream.flush()?;

    let (status, headers, leftover) = read_http_headers(&mut stream)?;
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        if hops_left == 0 {
            bail!("Too many HTTP redirects from camera '{url}'");
        }
        let loc = headers.get("location").context("HTTP redirect missing Location header")?;
        return fetch_http_bytes(&resolve_redirect(&parsed, loc), timeout, hops_left - 1);
    }
    if status >= 400 {
        bail!("Camera HTTP endpoint returned status {status} for '{url}'");
    }

    let ctype = headers.get("content-type").map_or_default(|s| s.to_ascii_lowercase());
    let te = headers.get("transfer-encoding").map_or_default(|s| s.to_ascii_lowercase());
    let clen = headers.get("content-length").and_then(|s| s.trim().parse::<usize>().ok());

    if ctype.contains("multipart/x-mixed-replace") {
        extract_first_jpeg_from_stream(&mut stream, leftover)
    } else if te.contains("chunked") {
        read_chunked_body(&mut stream, leftover)
    } else {
        read_exact_or_eof(&mut stream, leftover, clen)
    }
}

/// Fetches and decodes a single RGB snapshot from a local path, `file://` URI, or HTTP/MJPEG URL.
///
/// # Errors
/// Returns an error if reading, fetching over HTTP, or decoding JPEG/PNG bytes fails.
pub fn fetch_camera_frame(source: &str, timeout: Duration) -> Result<RgbImage> {
    let trimmed = source.trim();
    let bytes = if let Some(rest) = trimmed.strip_prefix("file://") {
        let local = if rest.starts_with('/') && rest.as_bytes().get(2) == Some(&b':') {
            &rest[1..]
        } else {
            rest
        };
        std::fs::read(local).with_context(|| format!("Failed to read camera file '{local}'"))?
    } else if Path::new(trimmed).is_file() {
        std::fs::read(trimmed).with_context(|| format!("Failed to read camera file '{trimmed}'"))?
    } else {
        fetch_http_bytes(trimmed, timeout, 1)?
    };

    let dyn_img = image::load_from_memory(&bytes)
        .with_context(|| format!("Failed to decode camera snapshot ({} bytes) as JPEG/PNG", bytes.len()))?;
    Ok(dyn_img.to_rgb8())
}
