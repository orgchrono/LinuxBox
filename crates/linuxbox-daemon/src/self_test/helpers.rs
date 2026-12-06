//! Shared helpers for the native Rust `linuxbox-daemon self-test` runner.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct SelfTestSpec {
    pub user: String,
    pub web_hub_port: u16,
    pub kodi_jsonrpc_host: String,
    pub kodi_jsonrpc_port: u16,
    pub audio_output: String,
    pub cma_mb: u32,
    pub suite: String,
    pub protected_gpios: Vec<String>,
    pub expected_led_states: Vec<String>,
    pub expected_default_services: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswdEntry {
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    pub shell: String,
}

#[derive(Debug, Clone)]
pub struct CheckOutcome {
    pub suite: String,
    pub name: String,
    pub passed: bool,
    pub detail: String,
    pub duration_ms: u64,
}

impl CheckOutcome {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "suite": self.suite,
            "name": self.name,
            "passed": self.passed,
            "detail": self.detail,
            "duration_ms": self.duration_ms,
        })
    }
}

pub type CheckResult = (bool, String);
pub type CheckFn = fn(&SelfTestSpec) -> CheckResult;

pub fn decode_hex(raw: &str) -> Result<Vec<u8>, String> {
    let clean = raw.trim();
    if !clean.len().is_multiple_of(2) {
        return Err("Odd hex payload length".into());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.as_bytes().as_chunks::<2>().0 {
        let s = std::str::from_utf8(pair).map_err(|e| e.to_string())?;
        let byte = u8::from_str_radix(s, 16).map_err(|e| format!("Invalid hex '{s}': {e}"))?;
        out.push(byte);
    }
    Ok(out)
}

impl SelfTestSpec {
    pub fn from_hex(spec_hex: &str) -> Result<Self, String> {
        let bytes = decode_hex(spec_hex)?;
        let val: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Invalid spec JSON: {e}"))?;
        let str_vec = |k: &str| -> Vec<String> {
            val.get(k)
                .and_then(Value::as_array)
                .map_or_default(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
        };
        Ok(Self {
            user: val.get("user").and_then(Value::as_str).unwrap_or("box").to_string(),
            web_hub_port: u16::try_from(val.get("web_hub_port").and_then(Value::as_u64).unwrap_or(8080)).unwrap_or(8080),
            kodi_jsonrpc_host: val.get("kodi_jsonrpc_host").and_then(Value::as_str).unwrap_or("").to_string(),
            kodi_jsonrpc_port: u16::try_from(val.get("kodi_jsonrpc_port").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(0),
            audio_output: val.get("audio_output").and_then(Value::as_str).unwrap_or("HDMI").to_string(),
            cma_mb: u32::try_from(val.get("cma_mb").and_then(Value::as_u64).unwrap_or(128)).unwrap_or(128),
            suite: val.get("suite").and_then(Value::as_str).unwrap_or("all").to_string(),
            protected_gpios: str_vec("protected_gpios"),
            expected_led_states: str_vec("expected_led_states"),
            expected_default_services: str_vec("expected_default_services"),
        })
    }
}

pub fn record_check(out: &mut Vec<CheckOutcome>, suite: &str, name: &str, spec: &SelfTestSpec, f: CheckFn) {
    let t0 = Instant::now();
    let (passed, detail) = f(spec);
    let duration_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
    out.push(CheckOutcome {
        suite: suite.to_string(),
        name: name.to_string(),
        passed,
        detail,
        duration_ms,
    });
}

#[must_use]
pub fn read_text(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

pub fn run_cmd(bin: &str, args: &[&str]) -> (i32, String, String) {
    match Command::new(bin).args(args).stdin(Stdio::null()).output() {
        Ok(out) => (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ),
        Err(e) => (-1, String::new(), e.to_string()),
    }
}

#[must_use]
pub fn parse_ps_output(raw: &str) -> Vec<(String, String, String)> {
    raw.lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.is_empty() {
                return None;
            }
            let (pid, rest) = t.split_once(char::is_whitespace)?;
            let rest = rest.trim_start();
            let (user, args) = rest.split_once(char::is_whitespace)?;
            Some((pid.to_string(), user.to_string(), args.trim_start().to_string()))
        })
        .collect()
}

#[must_use]
pub fn get_ps_lines() -> Vec<(String, String, String)> {
    let (_, stdout, _) = run_cmd("ps", &["-eo", "pid=,user=,args="]);
    parse_ps_output(&stdout)
}

#[must_use]
pub fn cmd_basename(args: &str) -> &str {
    let first = args.split_whitespace().next().unwrap_or("");
    Path::new(first)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(first)
}

#[must_use]
pub fn parse_passwd_entry(raw: &str, user: &str) -> Option<PasswdEntry> {
    for line in raw.lines() {
        let mut parts = line.split(':');
        if parts.next()? == user {
            let _pw = parts.next()?;
            let uid = parts.next()?.parse().ok()?;
            let gid = parts.next()?.parse().ok()?;
            let _gecos = parts.next()?;
            let home = parts.next()?.to_string();
            let shell = parts.next()?.to_string();
            return Some(PasswdEntry { uid, gid, home, shell });
        }
    }
    None
}

#[must_use]
pub fn lookup_passwd(user: &str) -> Option<PasswdEntry> {
    parse_passwd_entry(&read_text("/etc/passwd"), user)
}

pub fn with_user_passwd<F>(user: &str, f: F) -> CheckResult
where
    F: FnOnce(&PasswdEntry) -> CheckResult,
{
    match lookup_passwd(user) {
        Some(pw) => f(&pw),
        None => (false, format!("missing user '{user}'")),
    }
}

#[must_use]
pub fn parse_user_groups(group_raw: &str, user: &str, primary_gid: u32) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in group_raw.lines() {
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() >= 4 {
            let gid_match = cols[2].parse::<u32>().ok() == Some(primary_gid);
            let mem_match = cols[3].split(',').any(|m| m.trim() == user);
            if gid_match || mem_match {
                out.insert(cols[0].to_string());
            }
        }
    }
    out
}

#[must_use]
pub fn which_bin(name: &str) -> Option<PathBuf> {
    let paths_env = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&paths_env) {
        let cand = dir.join(name);
        if is_executable(&cand) {
            return Some(cand);
        }
    }
    for dir in ["/usr/local/bin", "/usr/bin", "/bin", "/usr/local/sbin", "/usr/sbin", "/sbin"] {
        let cand = Path::new(dir).join(name);
        if is_executable(&cand) {
            return Some(cand);
        }
    }
    None
}

#[cfg(unix)]
#[must_use]
pub fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
}

#[cfg(not(unix))]
#[must_use]
pub fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(unix)]
#[must_use]
pub fn stat_uid_gid_mode(path: &Path) -> Option<(u32, u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| (m.uid(), m.gid(), m.mode() & 0o777))
}

#[cfg(not(unix))]
#[must_use]
pub fn stat_uid_gid_mode(path: &Path) -> Option<(u32, u32, u32)> {
    path.exists().then_some((0, 0, 0o755))
}

#[cfg(unix)]
#[must_use]
pub fn is_socket_file(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    fs::metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

#[cfg(not(unix))]
#[must_use]
pub fn is_socket_file(path: &Path) -> bool {
    path.exists()
}

#[cfg(unix)]
#[must_use]
pub fn effective_uid() -> u32 {
    // SAFETY: `libc::geteuid()` is side-effect free and takes no pointers.
    unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
#[must_use]
pub fn effective_uid() -> u32 {
    0
}

pub fn send_sigterm(pid_str: &str) {
    let _ = Command::new("kill")
        .args(["-TERM", pid_str])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn http_request(
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
    timeout_ms: u64,
) -> Result<(u16, String), String> {
    let addr: SocketAddr = format!("{host}:{port}")
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| format!("Cannot resolve {host}:{port}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms))
        .map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(timeout_ms)));
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n");
    for (k, v) in extra_headers {
        let _ = write!(req, "{k}: {v}\r\n");
    }
    if !body.is_empty() || method == "POST" {
        let _ = write!(req, "Content-Length: {}\r\n", body.len());
    }
    req.push_str("\r\n");
    req.push_str(body);
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let code = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| "Malformed HTTP response".to_string())?;
    Ok((code, resp_body.to_string()))
}

#[must_use]
pub fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[must_use]
pub fn format_utc_iso(secs: u64) -> String {
    format!(
        "{}Z",
        crate::linuxtv_xml_core::format_utc_timestamp(secs).replace(' ', "T")
    )
}
