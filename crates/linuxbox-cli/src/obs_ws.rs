#![forbid(unsafe_code)]
//! Minimal OBS WebSocket v5 client (`127.0.0.1:4455`) for zero-config live HDMI capture.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::screen::decode_base64;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const B64_ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[must_use]
pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHA[((n >> 18) & 63) as usize] as char);
        out.push(B64_ALPHA[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64_ALPHA[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_ALPHA[(n & 63) as usize] as char } else { '=' });
    }
    out
}

#[must_use]
pub fn compute_obs_auth(password: &str, salt: &str, challenge: &str) -> String {
    let secret = encode_base64(&Sha256::digest(format!("{password}{salt}").as_bytes()));
    encode_base64(&Sha256::digest(format!("{secret}{challenge}").as_bytes()))
}

fn ws_write_text(stream: &mut TcpStream, text: &str) -> Result<()> {
    let payload = text.as_bytes();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let mut frame = Vec::with_capacity(14 + payload.len());
    frame.push(0x81);
    let low_mask = u32::try_from(nanos & 0xFFFF_FFFF).unwrap_or(0);
    let mask = (low_mask ^ 0xA55A_5AA5).to_be_bytes();
    if payload.len() < 126 {
        frame.push(0x80 | u8::try_from(payload.len()).unwrap_or(125));
    } else if let Ok(len16) = u16::try_from(payload.len()) {
        frame.push(0x80 | 0x7Eu8);
        frame.extend_from_slice(&len16.to_be_bytes());
    } else {
        frame.push(0x80 | 0x7Fu8);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (idx, &b) in payload.iter().enumerate() {
        frame.push(b ^ mask[idx & 3]);
    }
    stream.write_all(&frame)?;
    Ok(())
}

fn ws_read_json(stream: &mut TcpStream) -> Result<Value> {
    loop {
        let mut hdr = [0u8; 2];
        stream.read_exact(&mut hdr)?;
        let opcode = hdr[0] & 0x0F;
        let masked = (hdr[1] & 0x80) != 0;
        let mut len = u64::from(hdr[1] & 0x7F);
        if len == 126 {
            let mut ext = [0u8; 2];
            stream.read_exact(&mut ext)?;
            len = u64::from(u16::from_be_bytes(ext));
        } else if len == 127 {
            let mut ext = [0u8; 8];
            stream.read_exact(&mut ext)?;
            len = u64::from_be_bytes(ext);
        }
        if len > 32 * 1024 * 1024 {
            bail!("OBS WebSocket frame too large: {len} bytes");
        }
        let mut mask = [0u8; 4];
        if masked {
            stream.read_exact(&mut mask)?;
        }
        let len_usize = usize::try_from(len).context("OBS WebSocket frame exceeds addressable size")?;
        let mut data = vec![0u8; len_usize];
        stream.read_exact(&mut data)?;
        if masked {
            for (i, b) in data.iter_mut().enumerate() {
                *b ^= mask[i & 3];
            }
        }
        match opcode {
            0x9 => {
                let plen = data.len().min(125);
                let mut pong = Vec::with_capacity(6 + plen);
                pong.push(0x8A);
                pong.push(0x80 | u8::try_from(plen).unwrap_or(125));
                pong.extend_from_slice(&[0u8; 4]);
                pong.extend_from_slice(&data[..plen]);
                let _ = stream.write_all(&pong);
            }
            0x8 => bail!("OBS WebSocket closed connection"),
            0x1 => return serde_json::from_slice(&data).context("Invalid OBS JSON frame"),
            _ => {}
        }
    }
}

/// Captures the active OBS program scene as a PNG byte buffer over OBS WebSocket v5.
///
/// # Errors
/// Returns an error if the TCP/WebSocket handshake fails, authentication fails, or the payload is invalid PNG.
pub fn capture_obs_websocket_png(host: &str, port: u16, password: Option<&str>, width: u32) -> Result<Vec<u8>> {
    let addr = format!("{host}:{port}").to_socket_addrs()?.next().context("Invalid OBS address")?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    stream.set_read_timeout(Some(Duration::from_secs(6)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;

    let ws_key = encode_base64(b"linuxbox-obs-v5!");
    let req = format!(
        "GET / HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(req.as_bytes())?;
    let mut hdr = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while !hdr.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        hdr.push(byte[0]);
        if hdr.len() > 8192 {
            bail!("OBS HTTP handshake header exceeded 8 KiB");
        }
    }
    let status_line = String::from_utf8_lossy(&hdr).lines().next().unwrap_or("").to_string();
    if !status_line.contains("101") {
        bail!("OBS WebSocket upgrade rejected: {status_line}");
    }

    let hello = ws_read_json(&mut stream)?;
    let mut ident_d = json!({ "rpcVersion": 1 });
    if let Some(auth) = hello["d"]["authentication"].as_object()
        && let (Some(salt), Some(chal)) = (auth.get("salt").and_then(Value::as_str), auth.get("challenge").and_then(Value::as_str))
    {
        let pw = password.filter(|s| !s.is_empty()).context("OBS WebSocket requires authentication; set LINUXBOX_OBS_PASSWORD")?;
        ident_d["authentication"] = json!(compute_obs_auth(pw, salt, chal));
    }
    ws_write_text(&mut stream, &json!({ "op": 1, "d": ident_d }).to_string())?;
    let ident_ack = ws_read_json(&mut stream)?;
    if ident_ack["op"].as_u64() != Some(2) {
        bail!("OBS WebSocket Identify failed: {ident_ack}");
    }

    ws_write_text(&mut stream, &json!({ "op": 6, "d": { "requestType": "GetCurrentProgramScene", "requestId": "lb_1" } }).to_string())?;
    let scene_rsp = ws_read_json(&mut stream)?;
    let scene_name = scene_rsp["d"]["responseData"]["currentProgramSceneName"]
        .as_str()
        .or_else(|| scene_rsp["d"]["responseData"]["sceneName"].as_str())
        .filter(|s| !s.is_empty())
        .context("OBS returned empty active program scene")?;

    ws_write_text(
        &mut stream,
        &json!({ "op": 6, "d": { "requestType": "GetSourceScreenshot", "requestId": "lb_2", "requestData": { "sourceName": scene_name, "imageFormat": "png", "imageWidth": width } } }).to_string(),
    )?;
    let shot_rsp = ws_read_json(&mut stream)?;
    if !shot_rsp["d"]["requestStatus"]["result"].as_bool().unwrap_or(false) {
        bail!("OBS GetSourceScreenshot failed: {shot_rsp}");
    }
    let img_data = shot_rsp["d"]["responseData"]["imageData"].as_str().context("OBS screenshot missing imageData")?;
    let b64 = img_data.split_once(',').map_or(img_data, |(_, r)| r);
    let png = decode_base64(b64)?;
    if !png.starts_with(PNG_MAGIC) {
        bail!("OBS screenshot payload is not a valid PNG ({} bytes)", png.len());
    }
    Ok(png)
}

fn print_obs_saved(out_path: &Path, byte_len: usize) {
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliScreenObsSaved,
            &[
                ("path", &out_path.display().to_string()),
                ("bytes", &byte_len.to_string()),
            ],
        )
    );
}

/// Captures a live OBS frame via HTTP snapshot URL or OBS WebSocket and saves it to `out_path`.
///
/// # Errors
/// Returns an error if an HTTP `--obs-url` fetch fails or writes invalid PNG bytes.
pub fn run_obs_screen_capture(out_path: &Path, obs_url_opt: Option<&str>) -> Result<PathBuf> {
    if let Some(obs_url) = obs_url_opt.filter(|u| !u.trim().is_empty()) {
        let trimmed = obs_url.trim();
        let st = Command::new("curl")
            .args(["-fsSL", "--connect-timeout", "5", "-o"])
            .arg(out_path)
            .arg(trimmed)
            .status()
            .context("Failed to execute curl for --obs-url")?;
        if !st.success() {
            bail!(
                "{}",
                linuxbox_i18n::tf(linuxbox_i18n::MsgKey::ErrorsObsHttpFailed, &[("status", &st.to_string()), ("url", trimmed)])
            );
        }
        let bytes = fs::read(out_path)?;
        if !bytes.starts_with(PNG_MAGIC) {
            bail!("{}", linuxbox_i18n::tf(linuxbox_i18n::MsgKey::ErrorsObsNotPng, &[("url", trimmed)]));
        }
        print_obs_saved(out_path, bytes.len());
        return Ok(out_path.to_path_buf());
    }
    let obs_port = linuxbox_schema::DEFAULTS.network.obs_websocket_port;
    let obs_pw = std::env::var("LINUXBOX_OBS_PASSWORD").ok().filter(|s| !s.is_empty());
    match capture_obs_websocket_png("127.0.0.1", obs_port, obs_pw.as_deref(), 1280) {
        Ok(bytes) => {
            fs::write(out_path, &bytes)?;
            print_obs_saved(out_path, bytes.len());
            return Ok(out_path.to_path_buf());
        }
        Err(err) => eprintln!("[warn] OBS WebSocket ({obs_port}): {err}"),
    }
    println!("==================================================================");
    println!(" {}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliScreenObsHeader));
    println!("==================================================================");
    println!("{}", linuxbox_i18n::tf(linuxbox_i18n::MsgKey::CliScreenObsStep1, &[("port", &obs_port.to_string())]));
    println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliScreenObsStep2));
    println!("       linuxbox screen --mode obs --obs-url http://127.0.0.1:{obs_port}/snapshot.png");
    println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliScreenObsStep3));
    println!("       linuxbox screen --mode kodi --host <IP>");
    println!("==================================================================");
    Ok(out_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn computes_obs_auth_and_captures_loopback_scene_screenshot() {
        let auth = compute_obs_auth("secret", "salt", "chal");
        assert!(!auth.is_empty() && auth.len() == 44);

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake_png = [PNG_MAGIC.as_slice(), b"\x00\x00\x00\rIHDR"].concat();
        let data_uri = format!("data:image/png;base64,{}", encode_base64(&fake_png));
        let srv = thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req = Vec::new();
            let mut b = [0u8; 1];
            while !req.ends_with(b"\r\n\r\n") {
                s.read_exact(&mut b).unwrap();
                req.push(b[0]);
            }
            s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n").unwrap();
            let send_raw = |st: &mut TcpStream, msg: &str| {
                let p = msg.as_bytes();
                let mut f = vec![0x81];
                if p.len() < 126 {
                    f.push(u8::try_from(p.len()).unwrap_or(125));
                } else {
                    f.push(126);
                    f.extend_from_slice(&u16::try_from(p.len()).unwrap_or(u16::MAX).to_be_bytes());
                }
                f.extend_from_slice(p);
                st.write_all(&f).unwrap();
            };
            send_raw(&mut s, r#"{"op":0,"d":{"rpcVersion":1}}"#);
            let _ = ws_read_json(&mut s).unwrap();
            send_raw(&mut s, r#"{"op":2,"d":{"negotiatedRpcVersion":1}}"#);
            let _ = ws_read_json(&mut s).unwrap();
            send_raw(&mut s, r#"{"op":7,"d":{"requestId":"lb_1","requestStatus":{"result":true},"responseData":{"currentProgramSceneName":"Cena"}}}"#);
            let _ = ws_read_json(&mut s).unwrap();
            send_raw(&mut s, &json!({"op":7,"d":{"requestId":"lb_2","requestStatus":{"result":true},"responseData":{"imageData":data_uri}}}).to_string());
        });
        let got = capture_obs_websocket_png("127.0.0.1", port, None, 1280).unwrap();
        srv.join().unwrap();
        assert_eq!(got, fake_png);
    }
}
