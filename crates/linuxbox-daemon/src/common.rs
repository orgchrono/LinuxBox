//! Shared runtime helpers (signals, atomic writes, HTTP/JSON-RPC, process spawning).
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

pub use crate::common_cfg::{
    RuntimeConfig, detect_board_soc, is_rk322x_soc, json_str, load_json_file, parse_env_file,
    parse_int_auto,
};

pub static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
pub static RELOAD_REQUESTED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
extern "C" fn handle_stop_sig(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

#[cfg(target_os = "linux")]
extern "C" fn handle_reload_sig(_sig: libc::c_int) {
    RELOAD_REQUESTED.store(true, Ordering::SeqCst);
}

pub fn install_signal_handlers() {
    #[cfg(target_os = "linux")]
    // SAFETY: Async-signal-safe sigaction registration writing only atomic flags.
    unsafe {
        let mut sa_stop: libc::sigaction = std::mem::zeroed();
        sa_stop.sa_sigaction = handle_stop_sig as *const () as usize;
        libc::sigemptyset(&raw mut sa_stop.sa_mask);
        sa_stop.sa_flags = 0;
        libc::sigaction(libc::SIGTERM, &raw const sa_stop, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &raw const sa_stop, std::ptr::null_mut());

        let mut sa_hup: libc::sigaction = std::mem::zeroed();
        sa_hup.sa_sigaction = handle_reload_sig as *const () as usize;
        libc::sigemptyset(&raw mut sa_hup.sa_mask);
        sa_hup.sa_flags = 0;
        libc::sigaction(libc::SIGHUP, &raw const sa_hup, std::ptr::null_mut());

        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

pub fn take_reload_flag() -> bool {
    RELOAD_REQUESTED.swap(false, Ordering::SeqCst)
}

pub fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn unix_now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn atomic_write_file(path: impl AsRef<Path>, bytes: &[u8], mode_octal: u32) -> std::io::Result<()> {
    let target = path.as_ref();
    if let Some(parent) = target.parent() && !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }
    let pid = std::process::id();
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
    let tmp = target.with_file_name(format!(".{file_name}.tmp.{pid}"));
    {
        let mut f = OpenOptions::new().create(true).write(true).truncate(true).open(&tmp)?;
        f.write_all(bytes)?;
        f.flush()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode_octal));
    }
    #[cfg(not(unix))]
    let _ = mode_octal;
    fs::rename(tmp, target)
}

pub fn write_pid_file(path: &str) {
    let content = format!("{}\n", std::process::id());
    let _ = atomic_write_file(path, content.as_bytes(), 0o644);
}

pub fn is_linuxtv_mode(primary_path: &str) -> bool {
    for cand in [primary_path, "/run/btv-session-mode"] {
        if let Some(txt) = read_trimmed(cand) {
            return txt.eq_ignore_ascii_case("linuxtv");
        }
    }
    false
}

pub fn port_open(host: &str, port: u16, timeout_ms: u64) -> bool {
    let Ok(mut addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    let Some(addr) = addrs.next() else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms.max(20))).is_ok()
}

pub fn kodi_jsonrpc(
    host: &str,
    port: u16,
    method: &str,
    params: Option<Value>,
    timeout_ms: u64,
) -> Result<Value, String> {
    let mut payload = serde_json::json!({
        "jsonrpc": "2.0",
        "method": method,
        "id": 1
    });
    if let Some(p) = params {
        payload["params"] = p;
    }
    let body = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let addr: SocketAddr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| "cannot resolve kodi address".to_string())?;

    let timeout = Duration::from_millis(timeout_ms.max(100));
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let req = format!(
        "POST /jsonrpc HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    stream.write_all(&body).map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let body_bytes = extract_http_body(&raw)?;
    let parsed: Value = serde_json::from_slice(&body_bytes).map_err(|e| e.to_string())?;
    if let Some(err) = parsed.get("error") {
        return Err(err.to_string());
    }
    Ok(parsed.get("result").cloned().unwrap_or(Value::Null))
}

pub fn extract_http_body(raw: &[u8]) -> Result<Vec<u8>, String> {
    let Some(split_pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
        return Err("malformed HTTP response".to_string());
    };
    let head = String::from_utf8_lossy(&raw[..split_pos]).to_ascii_lowercase();
    let rest = &raw[split_pos + 4..];
    if head.contains("transfer-encoding: chunked") {
        Ok(decode_chunked_body(rest))
    } else {
        Ok(rest.to_vec())
    }
}

fn decode_chunked_body(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    while idx < raw.len() {
        let Some(rel_crlf) = raw[idx..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let len_line = String::from_utf8_lossy(&raw[idx..idx + rel_crlf]);
        let hex_len = len_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(hex_len, 16) else {
            break;
        };
        idx += rel_crlf + 2;
        if chunk_len == 0 || idx + chunk_len > raw.len() {
            break;
        }
        out.extend_from_slice(&raw[idx..idx + chunk_len]);
        idx += chunk_len + 2;
    }
    out
}

pub fn spawn_detached(prog: &str, args: &[&str]) -> bool {
    Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub fn spawn_led_ctl(fallback_bin: &str, args: &[&str]) -> bool {
    if let Ok(exe) = std::env::current_exe() {
        let mut native_args = Vec::with_capacity(args.len() + 1);
        native_args.push("led-ctl");
        native_args.extend_from_slice(args);
        if Command::new(exe)
            .args(&native_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return true;
        }
    }
    spawn_detached(fallback_bin, args)
}

pub fn resolve_user_ids(username: &str) -> (u32, u32, PathBuf) {
    if let Ok(file) = File::open("/etc/passwd") {
        let reader = BufReader::new(file);
        for line in reader.lines().map_while(Result::ok) {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 6
                && parts[0] == username
                && let (Ok(uid), Ok(gid)) = (parts[2].parse::<u32>(), parts[3].parse::<u32>())
            {
                return (uid, gid, PathBuf::from(parts[5]));
            }
        }
    }
    (0, 0, PathBuf::from(format!("/home/{username}")))
}

pub fn spawn_as_user(username: &str, prog: &str, args: &[&str]) -> bool {
    let (uid, _, home) = resolve_user_ids(username);
    let lb_rt = format!("/tmp/linuxbox-runtime-{uid}");
    let xdg_rt = if Path::new(&lb_rt).is_dir() {
        lb_rt
    } else {
        format!("/run/user/{uid}")
    };
    let home_str = home.to_string_lossy().into_owned();
    let user_xauth = home.join(".Xauthority");
    let xauth = if user_xauth.exists() {
        user_xauth.to_string_lossy().into_owned()
    } else {
        "/root/.Xauthority".to_string()
    };

    let use_su_exec = find_in_path("su-exec").is_some();
    let mut cmd = if use_su_exec {
        let mut c = Command::new("su-exec");
        c.arg(username).arg(prog).args(args);
        c
    } else {
        let mut c = Command::new(prog);
        c.args(args);
        c
    };
    cmd.env("DISPLAY", ":0")
        .env("HOME", &home_str)
        .env("XDG_RUNTIME_DIR", &xdg_rt)
        .env("XAUTHORITY", &xauth)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub fn find_in_path(bin: &str) -> Option<PathBuf> {
    let p = Path::new(bin);
    if p.is_absolute() && p.is_file() {
        return Some(p.to_path_buf());
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

pub fn random_hex_16_bytes() -> String {
    let mut buf = [0u8; 16];
    let mut got_random = false;
    if let Ok(mut f) = File::open("/dev/urandom") && f.read_exact(&mut buf).is_ok() {
        got_random = true;
    }
    if !got_random {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let pid = u128::from(std::process::id());
        let mix1 = nanos ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mix2 = nanos.rotate_left(37) ^ 0xA076_1D64_78BD_642F;
        buf[..16].copy_from_slice(&(mix1 ^ mix2).to_le_bytes());
    }
    let mut out = String::with_capacity(32);
    for b in buf {
        out.push(hex_nibble(b >> 4));
        out.push(hex_nibble(b & 0x0f));
    }
    out
}

fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'a' + (n - 10)) as char,
        _ => '0',
    }
}

pub use crate::web_core::constant_time_eq as ct_eq;

/// Waits up to `timeout_ms` for `raw_fd` to become readable using `poll(2)`, avoiding busy loops.
#[cfg(target_os = "linux")]
pub fn poll_fd_readable(raw_fd: std::os::fd::RawFd, timeout_ms: i32) -> bool {
    let mut pfd = libc::pollfd {
        fd: raw_fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `pfd` points to a single valid initialized `libc::pollfd` for the duration of `poll(2)`.
    unsafe { libc::poll(&raw mut pfd, 1, timeout_ms) > 0 && (pfd.revents & libc::POLLIN) != 0 }
}

/// Waits up to `timeout_ms` for an incoming connection on `listener`.
pub fn wait_listener_or_sleep(listener: &std::net::TcpListener, timeout_ms: i32) {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let _ = poll_fd_readable(listener.as_raw_fd(), timeout_ms);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = listener;
        let ms = u64::try_from(timeout_ms.max(1)).unwrap_or(100);
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_runtime_env_and_soc_detection() {
        let tmp = std::env::temp_dir().join("lb_daemon_common_test.env");
        fs::write(&tmp, "# comment\nLINUXBOX_USER=\"box\"\nBTV_LOCALE=\"pt_BR.UTF-8\"\n").unwrap();
        let map = parse_env_file(tmp.to_str().unwrap());
        let _ = fs::remove_file(&tmp);
        assert_eq!(map.get("LINUXBOX_USER").map(String::as_str), Some("box"));
        assert_eq!(map.get("LINUXBOX_LOCALE").map(String::as_str), Some("pt_BR.UTF-8"));

        assert!(is_rk322x_soc(Some("RK3229")));
        assert!(!is_rk322x_soc(Some("S905X3")));
        assert!(!is_rk322x_soc(Some("H616")));
        assert!(ct_eq("abc123", "abc123"));
        assert!(!ct_eq("abc123", "abc124"));
        assert!(!ct_eq("abc", "abcd"));
        let cfg = RuntimeConfig::load();
        assert_eq!(cfg.i18n_ir("nonexistent_key", "Fallback Label"), "Fallback Label");
    }
}
