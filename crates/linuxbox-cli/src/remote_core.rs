#![forbid(unsafe_code)]
//! Pure FCIS wire formatters, pairing URI parser, and minimal ADB packet codec for `linuxbox remote`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairParams {
    pub host: String,
    pub http_port: u16,
    pub udp_port: u16,
    pub adb_port: u16,
    pub vnc_port: u16,
    pub kodi_port: u16,
    pub token: String,
}

fn with_tok(token: &str, cmd: &str) -> String {
    if token.is_empty() {
        cmd.to_string()
    } else {
        format!("{token} {cmd}")
    }
}

#[must_use]
pub fn format_ping(token: &str) -> String {
    with_tok(token, "PING")
}

#[must_use]
pub fn format_move(token: &str, dx: i32, dy: i32) -> String {
    with_tok(token, &format!("M {} {}", dx.clamp(-127, 127), dy.clamp(-127, 127)))
}

#[must_use]
pub fn format_wheel(token: &str, delta: i32) -> String {
    with_tok(token, &format!("W {}", delta.clamp(-16, 16)))
}

    /// Formats a mouse button click/hold command.
    ///
    /// # Errors
    /// Returns an error if `button` is not `left`, `right`, or `middle`.
    pub fn format_button(token: &str, button: &str, action: u8) -> Result<String, &'static str> {
    let b = match button.trim().to_ascii_lowercase().as_str() {
        "left" => "left",
        "right" => "right",
        "middle" => "middle",
        _ => return Err("button must be left, right, or middle"),
    };
    let act = action.min(2);
    Ok(with_tok(token, &format!("B {b} {act}")))
}

/// Formats a key press/release/tap command.
///
/// # Errors
/// Returns an error if `key` is empty or contains whitespace.
pub fn format_key(token: &str, key: &str, action: u8) -> Result<String, &'static str> {
    let k = key.trim();
    if k.is_empty() || k.contains(char::is_whitespace) {
        return Err("invalid key name");
    }
    let act = action.min(2);
    Ok(with_tok(token, &format!("K {k} {act}")))
}

/// Formats a text-typing command (capped at 160 characters).
///
/// # Errors
/// Returns an error if `text` is empty after stripping newlines.
pub fn format_text(token: &str, text: &str) -> Result<String, &'static str> {
    if text.is_empty() {
        return Err("empty text");
    }
    let clean: String = text.chars().filter(|&c| c != '\n' && c != '\r').take(160).collect();
    if clean.is_empty() {
        return Err("empty text");
    }
    Ok(with_tok(token, &format!("T {clean}")))
}

/// Formats a virtual gamepad button event from `<btn>:<0|1>`.
///
/// # Errors
/// Returns an error if the button name or state value is invalid.
pub fn format_gamepad_btn(token: &str, spec: &str) -> Result<String, &'static str> {
    let (btn, state_raw) = spec.split_once(':').unwrap_or((spec, "1"));
    let btn_clean = btn.trim();
    if btn_clean.is_empty() || btn_clean.contains(char::is_whitespace) {
        return Err("invalid gamepad button");
    }
    let state = match state_raw.trim() {
        "1" | "true" | "down" => "1",
        "0" | "false" | "up" => "0",
        _ => return Err("gamepad state must be 0 or 1"),
    };
    Ok(with_tok(token, &format!("G {btn_clean} {state}")))
}

/// Parses a relative movement pair formatted as `dx,dy`.
///
/// # Errors
/// Returns an error if `dx` or `dy` is missing or non-numeric.
pub fn parse_move_pair(raw: &str) -> Result<(i32, i32), &'static str> {
    let (x, y) = raw.split_once(',').ok_or("expected dx,dy")?;
    let dx = x.trim().parse::<i32>().map_err(|_| "invalid dx")?;
    let dy = y.trim().parse::<i32>().map_err(|_| "invalid dy")?;
    Ok((dx.clamp(-127, 127), dy.clamp(-127, 127)))
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&String::from_utf8_lossy(&b[i + 1..i + 3]), 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses a `linuxbox://pair?...` companion pairing URI.
///
/// # Errors
/// Returns an error if the URI scheme is invalid or the `host` parameter is missing.
pub fn parse_pair_uri(uri: &str) -> Result<PairParams, &'static str> {
    let rest = uri.trim().strip_prefix("linuxbox://pair?").ok_or("expected linuxbox://pair? URI")?;
    let mut out = PairParams {
        host: String::new(),
        http_port: 8080,
        udp_port: 8086,
        adb_port: 5555,
        vnc_port: 5900,
        kodi_port: 8085,
        token: String::new(),
    };
    for pair in rest.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let val = pct_decode(v);
        match k {
            "host" => out.host = val,
            "http" => out.http_port = val.parse().unwrap_or(out.http_port),
            "udp" => out.udp_port = val.parse().unwrap_or(out.udp_port),
            "adb" => out.adb_port = val.parse().unwrap_or(out.adb_port),
            "vnc" => out.vnc_port = val.parse().unwrap_or(out.vnc_port),
            "kodi" => out.kodi_port = val.parse().unwrap_or(out.kodi_port),
            "token" => out.token = val,
            _ => {}
        }
    }
    if out.host.is_empty() {
        return Err("missing host in pair URI");
    }
    Ok(out)
}

#[must_use]
pub fn pack_adb_frame(cmd: u32, arg0: u32, arg1: u32, body: &[u8]) -> Vec<u8> {
    let crc = body.iter().fold(0u32, |acc, &x| acc.wrapping_add(u32::from(x)));
    let len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    let words = [cmd, arg0, arg1, len, crc, cmd ^ 0xFFFF_FFFF];
    let mut out = Vec::with_capacity(24 + body.len());
    for w in words {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out.extend_from_slice(body);
    out
}

#[must_use]
pub fn unpack_adb_frame_header(raw: &[u8; 24]) -> Option<(u32, u32, u32, usize)> {
    let rd = |o: usize| u32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
    let (cmd, a0, a1, len, magic) = (rd(0), rd(4), rd(8), rd(12), rd(20));
    if magic != (cmd ^ 0xFFFF_FFFF) || len > 1024 * 1024 {
        return None;
    }
    Some((cmd, a0, a1, len as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_commands_and_parses_pair_uri() {
        assert_eq!(format_ping("tok"), "tok PING");
        assert_eq!(format_move("tok", 200, -5), "tok M 127 -5");
        assert_eq!(format_gamepad_btn("tok", "a:1"), Ok("tok G a 1".into()));
        assert_eq!(parse_move_pair("10,-8"), Ok((10, -8)));

        let p = parse_pair_uri("linuxbox://pair?host=192.168.100.21&udp=8086&adb=5555&token=deadbeef").unwrap();
        assert_eq!(p.host, "192.168.100.21");
        assert_eq!(p.udp_port, 8086);
        assert_eq!(p.adb_port, 5555);
        assert_eq!(p.token, "deadbeef");

        let frame = pack_adb_frame(0x4e58_4e43, 0x0100_0001, 65536, b"host::test\0");
        assert_eq!(unpack_adb_frame_header(frame[..24].try_into().unwrap()), Some((0x4e58_4e43, 0x0100_0001, 65536, 11)));
    }
}
