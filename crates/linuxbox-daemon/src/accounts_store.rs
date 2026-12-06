//! Imperative disk and Kodi IPC store for native Streaming Accounts detection.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::accounts_core::{STREAMING_SERVICES, find_service};
pub use crate::accounts_detect::{
    detect_streaming_services_with_cfg, has_netflix_authkey, youtube_auth_state_with_cfg,
};
pub use crate::accounts_ipc::*;
#[cfg(target_os = "linux")]
use crate::common::resolve_user_ids;
use crate::common::RuntimeConfig;

pub fn resolve_accounts_home(cfg: &RuntimeConfig, cli_home: Option<&str>) -> PathBuf {
    if let Some(h) = cli_home.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(h);
    }
    for key in ["LINUXBOX_ACCOUNTS_HOME", "BTV_ACCOUNTS_HOME"] {
        if let Ok(v) = std::env::var(key) && !v.trim().is_empty() {
            return PathBuf::from(v.trim());
        }
    }
    let user_home = PathBuf::from(format!("/home/{}", cfg.user));
    if user_home.is_dir() {
        return user_home;
    }
    if let Ok(h) = std::env::var("HOME") && !h.trim().is_empty() {
        return PathBuf::from(h.trim());
    }
    user_home
}

#[cfg_attr(not(target_os = "linux"), allow(unused_variables, dead_code))]
pub fn chown_home_owner(path: &Path, home_dir: &Path) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: `libc::geteuid()` is side-effect free and takes no pointers.
        if unsafe { libc::geteuid() } != 0 {
            return;
        }
        let (uid, gid) = if let Ok(meta) = fs::metadata(home_dir) {
            (meta.uid(), meta.gid())
        } else {
            let uname = home_dir.file_name().and_then(|s| s.to_str()).unwrap_or("box");
            let (u, g, _) = resolve_user_ids(uname);
            (u, g)
        };
        if let Ok(c_path) = std::ffi::CString::new(path.to_string_lossy().as_bytes()) {
            // SAFETY: Valid NUL-terminated path passed with non-negative uid/gid.
            unsafe { libc::chown(c_path.as_ptr(), uid as libc::uid_t, gid as libc::gid_t); }
        }
    }
}

pub fn atomic_write_bytes_owned(target: &Path, bytes: &[u8], mode: u32, home_dir: Option<&Path>) -> Result<(), String> {
    if let Some(parent) = target.parent() && !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating parent dir: {e}"))?;
        if let Some(hd) = home_dir { chown_home_owner(parent, hd); }
    }
    let fname = target.file_name().and_then(|s| s.to_str()).unwrap_or("tmp");
    let tmp = target.with_file_name(format!(".{fname}.tmp.{}", std::process::id()));
    {
        let mut f = OpenOptions::new().create(true).write(true).truncate(true).open(&tmp)
            .map_err(|e| format!("Failed opening {}: {e}", tmp.display()))?;
        f.write_all(bytes).map_err(|e| format!("Failed writing {}: {e}", tmp.display()))?;
        f.flush().map_err(|e| format!("Failed flushing {}: {e}", tmp.display()))?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = mode;
    if let Some(hd) = home_dir { chown_home_owner(&tmp, hd); }
    fs::rename(&tmp, target).map_err(|e| format!("Failed replacing {}: {e}", target.display()))
}

pub fn atomic_write_json_owned(target: &Path, payload: &Value, mode: u32, home_dir: Option<&Path>) -> Result<(), String> {
    let mut text = serde_json::to_string_pretty(payload).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    atomic_write_bytes_owned(target, text.as_bytes(), mode, home_dir)
}

pub fn find_service_spec(id: &str) -> Option<&'static crate::accounts_core::ServiceSpec> {
    let _ = STREAMING_SERVICES.len();
    find_service(id)
}
