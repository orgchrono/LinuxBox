#![forbid(unsafe_code)]
//! Pure FCIS wire-protocol codec and destination parser for the opt-in ADB TCP bridge.

pub const A_CNXN: u32 = 0x4e58_4e43;
pub const A_OPEN: u32 = 0x4e45_504f;
pub const A_OKAY: u32 = 0x5941_4b4f;
pub const A_CLSE: u32 = 0x4553_4c43;
pub const A_WRTE: u32 = 0x4554_5257;

pub const A_VERSION_LEGACY: u32 = 0x0100_0000;
pub const A_VERSION_SKIP_CHECKSUM: u32 = 0x0100_0001;
pub const MAX_ADB_PAYLOAD: usize = 65_536;
pub const MAX_ADB_FRAME_LEN: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdbHeader {
    pub command: u32,
    pub arg0: u32,
    pub arg1: u32,
    pub data_length: u32,
    pub data_crc32: u32,
    pub magic: u32,
}

impl AdbHeader {
    pub fn decode(raw: &[u8; 24]) -> Result<Self, String> {
        let u32_at = |off: usize| -> u32 {
            u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]])
        };
        let command = u32_at(0);
        let arg0 = u32_at(4);
        let arg1 = u32_at(8);
        let data_length = u32_at(12);
        let data_crc32 = u32_at(16);
        let magic = u32_at(20);
        if magic != (command ^ 0xFFFF_FFFF) {
            return Err(format!("invalid adb magic {magic:#010x} for cmd {command:#010x}"));
        }
        if (data_length as usize) > MAX_ADB_FRAME_LEN {
            return Err(format!("adb frame length {data_length} exceeds cap"));
        }
        Ok(Self { command, arg0, arg1, data_length, data_crc32, magic })
    }

    pub fn encode(&self) -> [u8; 24] {
        let mut out = [0u8; 24];
        out[0..4].copy_from_slice(&self.command.to_le_bytes());
        out[4..8].copy_from_slice(&self.arg0.to_le_bytes());
        out[8..12].copy_from_slice(&self.arg1.to_le_bytes());
        out[12..16].copy_from_slice(&self.data_length.to_le_bytes());
        out[16..20].copy_from_slice(&self.data_crc32.to_le_bytes());
        out[20..24].copy_from_slice(&self.magic.to_le_bytes());
        out
    }
}

pub fn adb_checksum(data: &[u8]) -> u32 {
    data.iter().fold(0u32, |acc, &b| acc.wrapping_add(u32::from(b)))
}

pub fn verify_payload_checksum(hdr: &AdbHeader, data: &[u8], peer_version: u32) -> bool {
    if data.len() != hdr.data_length as usize {
        return false;
    }
    if peer_version >= A_VERSION_SKIP_CHECKSUM && hdr.data_crc32 == 0 {
        return true;
    }
    hdr.data_crc32 == adb_checksum(data)
}

pub fn encode_packet(command: u32, arg0: u32, arg1: u32, data: &[u8]) -> Vec<u8> {
    let hdr = AdbHeader {
        command,
        arg0,
        arg1,
        data_length: u32::try_from(data.len()).unwrap_or(u32::MAX),
        data_crc32: adb_checksum(data),
        magic: command ^ 0xFFFF_FFFF,
    };
    let mut buf = Vec::with_capacity(24 + data.len());
    buf.extend_from_slice(&hdr.encode());
    buf.extend_from_slice(data);
    buf
}

pub fn negotiate_cnxn(peer_version: u32, peer_maxdata: u32) -> (u32, usize) {
    let ver = peer_version.clamp(A_VERSION_LEGACY, A_VERSION_SKIP_CHECKSUM);
    let maxd = (peer_maxdata as usize).clamp(4096, MAX_ADB_PAYLOAD);
    (ver, maxd)
}

fn sanitize_banner_val(raw: &str, fallback: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .collect();
    if clean.is_empty() { fallback.to_string() } else { clean }
}

/// Builds classic ADB device banner (deliberately omitting `shell_v2` so `adb` uses classic streams).
pub fn build_cnxn_banner(product_name: &str, soc: &str, model: &str) -> Vec<u8> {
    let p = sanitize_banner_val(product_name, "linuxbox");
    let m = sanitize_banner_val(model, "linuxbox");
    let d = sanitize_banner_val(soc, "generic");
    format!("device::ro.product.name={p};ro.product.model={m};ro.product.device={d};").into_bytes()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdbService {
    Shell(String),
    Exec(String),
    InputStream,
    InputOneShot(String),
    Sync,
    TcpLoopback(u16),
    Unsupported(String),
}

fn parse_shell_or_exec(cmd: &str, is_exec: bool) -> AdbService {
    let trimmed = cmd.trim();
    if trimmed == "input" || trimmed.starts_with("input ") {
        return AdbService::InputOneShot(trimmed.to_string());
    }
    if is_exec {
        AdbService::Exec(cmd.to_string())
    } else {
        AdbService::Shell(cmd.to_string())
    }
}

pub fn parse_open_service(raw: &[u8]) -> AdbService {
    let trimmed = match raw.iter().position(|&b| b == 0) {
        Some(pos) => &raw[..pos],
        None => raw,
    };
    let dest = String::from_utf8_lossy(trimmed).trim_end_matches('\0').to_string();
    if dest == "sync:" || dest == "sync" {
        return AdbService::Sync;
    }
    if dest == "linuxbox:input" || dest == "linuxbox:input:" {
        return AdbService::InputStream;
    }
    if let Some(cmd) = dest.strip_prefix("shell:") {
        return parse_shell_or_exec(cmd, false);
    }
    if dest.starts_with("shell,")
        && let Some(colon) = dest.find(':')
    {
        return parse_shell_or_exec(&dest[colon + 1..], false);
    }
    if let Some(cmd) = dest.strip_prefix("exec:") {
        return parse_shell_or_exec(cmd, true);
    }
    if let Some(rest) = dest.strip_prefix("tcp:") {
        let mut parts = rest.split(':');
        let port = parts.next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(0);
        let host = parts.next().unwrap_or("");
        if port > 0 && matches!(host, "" | "127.0.0.1" | "localhost") && parts.next().is_none() {
            return AdbService::TcpLoopback(port);
        }
        return AdbService::Unsupported(dest);
    }
    AdbService::Unsupported(dest)
}

pub fn parse_send_spec(spec: &str) -> Result<(&str, u32), String> {
    let Some((path, mode_str)) = spec.rsplit_once(',') else {
        return Err("missing mode in sync send spec".to_string());
    };
    if path.is_empty() {
        return Err("empty path in sync send spec".to_string());
    }
    let mode = mode_str
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("invalid sync mode '{mode_str}'"))?;
    Ok((path, mode))
}

pub fn encode_sync_status(id: [u8; 4], arg: u32) -> [u8; 8] {
    let mut out = [0u8; 8];
    out[0..4].copy_from_slice(&id);
    out[4..8].copy_from_slice(&arg.to_le_bytes());
    out
}

pub fn encode_sync_stat(mode: u32, size: u32, mtime: u32) -> [u8; 16] {
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(b"STAT");
    out[4..8].copy_from_slice(&mode.to_le_bytes());
    out[8..12].copy_from_slice(&size.to_le_bytes());
    out[12..16].copy_from_slice(&mtime.to_le_bytes());
    out
}

pub fn encode_sync_dent(mode: u32, size: u32, mtime: u32, name: &str) -> Vec<u8> {
    let name_bytes = name.as_bytes();
    let mut out = Vec::with_capacity(20 + name_bytes.len());
    out.extend_from_slice(b"DENT");
    out.extend_from_slice(&mode.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&mtime.to_le_bytes());
    out.extend_from_slice(&u32::try_from(name_bytes.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(name_bytes);
    out
}

pub fn encode_sync_done_dent() -> [u8; 20] {
    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(b"DONE");
    out
}

pub fn encode_sync_fail(msg: &str) -> Vec<u8> {
    let bytes = msg.as_bytes();
    let mut out = Vec::with_capacity(8 + bytes.len());
    out.extend_from_slice(&encode_sync_status(
        *b"FAIL",
        u32::try_from(bytes.len()).unwrap_or(u32::MAX),
    ));
    out.extend_from_slice(bytes);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_checksum_cnxn_and_service_parsing_work() {
        let pkt = encode_packet(A_OPEN, 7, 0, b"shell:id\0");
        let hdr = AdbHeader::decode(pkt[..24].try_into().unwrap()).unwrap();
        assert_eq!(hdr.command, A_OPEN);
        assert_eq!(hdr.arg0, 7);
        assert!(verify_payload_checksum(&hdr, &pkt[24..], A_VERSION_LEGACY));

        let mut zero_crc = hdr;
        zero_crc.data_crc32 = 0;
        assert!(!verify_payload_checksum(&zero_crc, &pkt[24..], A_VERSION_LEGACY));
        assert!(verify_payload_checksum(&zero_crc, &pkt[24..], A_VERSION_SKIP_CHECKSUM));

        let mut bad = [0u8; 24];
        bad[0..4].copy_from_slice(&A_CNXN.to_le_bytes());
        assert!(AdbHeader::decode(&bad).is_err());

        let (ver, maxd) = negotiate_cnxn(0x0100_0005, 1_048_576);
        assert_eq!((ver, maxd), (A_VERSION_SKIP_CHECKSUM, MAX_ADB_PAYLOAD));
        let banner = String::from_utf8(build_cnxn_banner("linuxbox", "RK3229", "BTV E9")).unwrap();
        assert!(banner.starts_with("device::") && !banner.contains("shell_v2"));

        assert_eq!(parse_open_service(b"shell:\0"), AdbService::Shell(String::new()));
        assert_eq!(parse_open_service(b"shell,raw:uname -a\0"), AdbService::Shell("uname -a".into()));
        assert_eq!(parse_open_service(b"exec:cat /proc/meminfo\0"), AdbService::Exec("cat /proc/meminfo".into()));
        assert_eq!(parse_open_service(b"linuxbox:input\0"), AdbService::InputStream);
        assert_eq!(
            parse_open_service(b"shell:input keyevent 19\0"),
            AdbService::InputOneShot("input keyevent 19".into())
        );
        assert_eq!(parse_open_service(b"sync:\0"), AdbService::Sync);
        assert_eq!(parse_open_service(b"tcp:8085\0"), AdbService::TcpLoopback(8085));
        assert_eq!(parse_open_service(b"tcp:8080:127.0.0.1\0"), AdbService::TcpLoopback(8080));
        assert!(matches!(parse_open_service(b"tcp:80:192.168.1.5\0"), AdbService::Unsupported(_)));
        assert_eq!(parse_send_spec("/tmp/a,b.txt,33188").unwrap(), ("/tmp/a,b.txt", 33188));
        assert_eq!(encode_sync_stat(0o100_644, 12, 34).len(), 16);
        assert_eq!(encode_sync_dent(0o040_755, 0, 0, "tmp").len(), 23);
        assert_eq!(&encode_sync_done_dent()[0..4], b"DONE");
        assert!(encode_sync_fail("nope").starts_with(b"FAIL"));
    }
}
