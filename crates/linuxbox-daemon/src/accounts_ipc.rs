//! Kodi IPC, LAN IP discovery, and ytfree search history.

use std::fs;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::accounts_store::{atomic_write_json_owned, chown_home_owner};
use crate::common::{RuntimeConfig, unix_now_secs};

fn ipc_path(cfg: &RuntimeConfig, key: &str, def: &str) -> PathBuf {
    PathBuf::from(cfg.constants.get("paths").and_then(|p| p.get(key)).and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(def))
}

pub fn ensure_kodi_ipc_dir(cfg: &RuntimeConfig, home_dir: &Path) -> PathBuf {
    let dir = ipc_path(cfg, "kodi_ipc_dir", "/tmp/linuxbox-kodi-ipc");
    let _ = fs::create_dir_all(&dir);
    #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)); }
    chown_home_owner(&dir, home_dir);
    if let Ok(rd) = fs::read_dir("/tmp") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if std::path::Path::new(&n).extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) && (n.starts_with("linuxbox-kodi-action") || n.starts_with("linuxbox-active-qr") || n.starts_with("linuxbox-account-autofill")) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    dir
}

pub fn read_active_qr(cfg: &RuntimeConfig) -> Value {
    let p = ipc_path(cfg, "kodi_active_qr_file", "/tmp/linuxbox-kodi-ipc/active-qr.json");
    let Ok(raw) = fs::read_to_string(p) else { return Value::Null };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else { return Value::Null };
    if val.get("active").and_then(Value::as_bool) != Some(true) { return Value::Null; }
    let ts = val.get("ts").and_then(Value::as_f64).unwrap_or(0.0);
    if (unix_now_secs() - ts) > 300.0 { return Value::Null; }
    val
}

pub fn write_active_qr(cfg: &RuntimeConfig, home_dir: &Path, payload: Option<Value>) -> Result<(), String> {
    let target = ipc_path(cfg, "kodi_active_qr_file", "/tmp/linuxbox-kodi-ipc/active-qr.json");
    match payload {
        Some(mut val) if val.get("active").and_then(Value::as_bool) == Some(true) => {
            let _ = ensure_kodi_ipc_dir(cfg, home_dir);
            val["ts"] = json!(unix_now_secs());
            atomic_write_json_owned(&target, &val, 0o644, Some(home_dir))
        }
        _ => {
            if target.exists() {
                let _ = fs::remove_file(&target);
            }
            Ok(())
        }
    }
}

pub fn queue_kodi_action(cfg: &RuntimeConfig, home_dir: &Path, mut action: Value) -> Result<(), String> {
    let _ = ensure_kodi_ipc_dir(cfg, home_dir);
    action["ts"] = json!(unix_now_secs());
    atomic_write_json_owned(Path::new(&cfg.kodi_action_file), &action, 0o644, Some(home_dir))
}

pub fn ytfree_record_search(home_dir: &Path, query: &str) -> Result<(), String> {
    let q = query.trim();
    if q.is_empty() { return Ok(()); }
    let primary = home_dir.join(".config/linuxbox/ytfree.json");
    let legacy = home_dir.join(".config/btv/ytfree.json");
    let path = if !primary.exists() && legacy.exists() { legacy } else { primary };
    let mut st: Value = fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str(&s).ok()).filter(Value::is_object).unwrap_or_else(|| json!({"history": [], "favorites": []}));
    let mut hist: Vec<Value> = st.get("history").and_then(Value::as_array).cloned().unwrap_or_default()
        .into_iter().filter(|h| !h.as_str().unwrap_or("").eq_ignore_ascii_case(q)).take(19).collect();
    hist.insert(0, json!(q));
    st["history"] = Value::Array(hist);
    atomic_write_json_owned(&path, &st, 0o644, Some(home_dir))
}

pub fn detect_lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") && sock.connect("1.1.1.1:80").is_ok()
        && let Ok(addr) = sock.local_addr()
    {
        let ip = addr.ip().to_string();
        if !ip.starts_with("127.") { return ip; }
    }
    if let Ok(out) = Command::new("hostname").arg("-i").stdin(Stdio::null()).output() && out.status.success() {
        for tok in String::from_utf8_lossy(&out.stdout).split_whitespace() {
            if tok.contains('.') && !tok.starts_with("127.") { return tok.to_string(); }
        }
    }
    "127.0.0.1".into()
}
