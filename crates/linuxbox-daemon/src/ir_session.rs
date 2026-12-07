//! IR session side effects: HDMI/framebuffer standby, desktop volume, and Kodi JSON-RPC queue.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::common::{
    RuntimeConfig, atomic_write_file, find_in_path, is_linuxtv_mode, kodi_jsonrpc, read_trimmed,
    resolve_user_ids, spawn_as_user, spawn_detached, spawn_led_ctl, unix_now_secs,
};
use crate::ir_dispatch::IrState;

impl IrState {
    pub fn is_standby_active(&self) -> bool {
        if Path::new(&self.cfg.standby_hold_file).exists() {
            return true;
        }
        for p in [self.cfg.power_state_file.as_str(), "/run/btv_power_state"] {
            if let Some(txt) = read_trimmed(p) {
                return txt.eq_ignore_ascii_case("standby");
            }
        }
        self.in_standby.load(Ordering::SeqCst)
    }

    pub fn set_standby_hold(&self, active: bool) {
        if active {
            let _ = atomic_write_file(&self.cfg.standby_hold_file, b"standby\n", 0o644);
        } else if Path::new(&self.cfg.standby_hold_file).exists() {
            let _ = fs::remove_file(&self.cfg.standby_hold_file);
        }
    }

    pub fn set_hdmi_and_leds(&self, wake_up: bool) {
        self.in_standby.store(!wake_up, Ordering::SeqCst);
        self.set_standby_hold(!wake_up);
        if is_linuxtv_mode(&self.cfg.session_mode_file) {
            if wake_up {
                let _ = kodi_jsonrpc(
                    &self.cfg.kodi_rpc_host,
                    self.cfg.kodi_rpc_port,
                    "Application.SetMute",
                    Some(serde_json::json!({"mute": false})),
                    self.cfg.kodi_rpc_timeout_ms,
                );
            } else {
                if let Ok(Value::Array(players)) = kodi_jsonrpc(
                    &self.cfg.kodi_rpc_host,
                    self.cfg.kodi_rpc_port,
                    "Player.GetActivePlayers",
                    None,
                    self.cfg.kodi_rpc_timeout_ms,
                ) {
                    for p in players {
                        if let Some(pid) = p.get("playerid").and_then(Value::as_i64) {
                            let _ = kodi_jsonrpc(
                                &self.cfg.kodi_rpc_host,
                                self.cfg.kodi_rpc_port,
                                "Player.PlayPause",
                                Some(serde_json::json!({"playerid": pid, "play": false})),
                                self.cfg.kodi_rpc_timeout_ms,
                            );
                        }
                    }
                }
                let _ = kodi_jsonrpc(
                    &self.cfg.kodi_rpc_host,
                    self.cfg.kodi_rpc_port,
                    "Application.SetMute",
                    Some(serde_json::json!({"mute": true})),
                    self.cfg.kodi_rpc_timeout_ms,
                );
            }
        }

        let status_val = if wake_up { b"detect\n".as_slice() } else { b"off\n".as_slice() };
        let blank_val = if wake_up { b"0\n".as_slice() } else { b"1\n".as_slice() };
        let drm_nodes = glob_hdmi_nodes("status");
        for node in &drm_nodes {
            let _ = fs::write(node, status_val);
        }
        for fb in glob_fb_blank() {
            let _ = fs::write(fb, blank_val);
        }

        spawn_led_ctl(&self.cfg.led_ctl_bin, &[if wake_up { "--wake" } else { "--standby" }]);

        if !wake_up && !drm_nodes.is_empty() {
            let st_flag = std::sync::Arc::clone(&self.in_standby);
            let cfg_clone = self.cfg.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(1200));
                enforce_drm_hdmi_standby_if_still_active(&cfg_clone, &st_flag);
            });
        }
    }

    pub(crate) fn kodi_notify(&self, msg_key: &str, msg_fb: &str, display_ms: u32, timeout_ms: u64) {
        let _ = kodi_jsonrpc(
            &self.cfg.kodi_rpc_host,
            self.cfg.kodi_rpc_port,
            "GUI.ShowNotification",
            Some(serde_json::json!({
                "title": self.cfg.i18n_ir("title", "LinuxBox"),
                "message": self.cfg.i18n_ir(msg_key, msg_fb),
                "displaytime": display_ms
            })),
            timeout_ms,
        );
    }

    pub fn trigger_poweroff(&self) {
        self.in_standby.store(true, Ordering::SeqCst);
        self.set_standby_hold(false);
        if is_linuxtv_mode(&self.cfg.session_mode_file) {
            self.kodi_notify("shutting_down", "Shutting down...", 1500, 500);
            let _ = kodi_jsonrpc(&self.cfg.kodi_rpc_host, self.cfg.kodi_rpc_port, "Application.Quit", None, 1000);
        }
        spawn_led_ctl(&self.cfg.led_ctl_bin, &["--shutdown"]);
        spawn_detached("/sbin/poweroff", &[]);
    }
}

pub fn adjust_desktop_volume(username: &str, action: &str) {
    if find_in_path("pactl").is_some() {
        let args: &[&str] = match action {
            "up" => &["set-sink-volume", "@DEFAULT_SINK@", "+5%"],
            "down" => &["set-sink-volume", "@DEFAULT_SINK@", "-5%"],
            "mute" => &["set-sink-mute", "@DEFAULT_SINK@", "toggle"],
            _ => return,
        };
        spawn_as_user(username, "pactl", args);
    } else if find_in_path("amixer").is_some() {
        let args: &[&str] = match action {
            "up" => &["-c", "HDMI", "set", "Master", "5%+"],
            "down" => &["-c", "HDMI", "set", "Master", "5%-"],
            "mute" => &["-c", "HDMI", "sset", "Master", "toggle"],
            _ => return,
        };
        spawn_detached("amixer", args);
    }
}

pub fn queue_kodi_builtin(cfg: &RuntimeConfig, builtin: &str, label: &str) {
    let target = Path::new(&cfg.kodi_action_file);
    let payload = serde_json::json!({
        "builtins": [builtin],
        "label": label,
        "ts": unix_now_secs(),
    });
    let Ok(bytes) = serde_json::to_vec(&payload) else {
        return;
    };
    if let Some(parent) = target.parent() {
        let _ = fs::create_dir_all(parent);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o755));
            let (uid, gid, _) = resolve_user_ids(&cfg.user);
            // SAFETY: `libc::geteuid()` takes no pointers and always succeeds.
            let is_root = unsafe { libc::geteuid() } == 0;
            if is_root
                && let Ok(c_p) = std::ffi::CString::new(parent.to_string_lossy().as_bytes())
            {
                // SAFETY: `c_p` is a valid NUL-terminated directory path owned by target user.
                unsafe { libc::chown(c_p.as_ptr(), uid, gid) };
            }
        }
    }
    if atomic_write_file(target, &bytes, 0o644).is_ok() {
        #[cfg(target_os = "linux")]
        {
            let (uid, gid, _) = resolve_user_ids(&cfg.user);
            // SAFETY: `libc::geteuid()` takes no pointers and always succeeds.
            let is_root = unsafe { libc::geteuid() } == 0;
            if is_root
                && let Ok(c_f) = std::ffi::CString::new(cfg.kodi_action_file.as_bytes())
            {
                // SAFETY: `c_f` is a valid NUL-terminated path to the IPC action file.
                unsafe { libc::chown(c_f.as_ptr(), uid, gid) };
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = resolve_user_ids;
    }
}

pub fn is_learning_lock_active(lock_path: &str) -> bool {
    if lock_path.is_empty() || !Path::new(lock_path).exists() {
        return false;
    }
    if let Ok(meta) = fs::metadata(lock_path)
        && let Ok(mtime) = meta.modified()
        && let Ok(age) = mtime.elapsed()
        && age < Duration::from_secs(30)
    {
        return true;
    }
    let _ = fs::remove_file(lock_path);
    false
}

pub fn glob_hdmi_nodes(leaf: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("card") && name.contains("-HDMI-A-") {
            let p = entry.path().join(leaf);
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

pub fn glob_fb_blank() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/graphics") else {
        return out;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("fb") {
            let p = entry.path().join("blank");
            if p.exists() {
                out.push(p);
            }
        }
    }
    out
}

pub fn enforce_drm_hdmi_standby_if_still_active(cfg: &RuntimeConfig, in_standby: &AtomicBool) {
    if !in_standby.load(Ordering::SeqCst) && !Path::new(&cfg.standby_hold_file).exists() {
        return;
    }
    let drm_enabled = glob_hdmi_nodes("enabled")
        .into_iter()
        .any(|p| read_trimmed(p).is_some_and(|v| v.eq_ignore_ascii_case("enabled")));
    if drm_enabled && is_linuxtv_mode(&cfg.session_mode_file) {
        let _ = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Application.Quit",
            None,
            1000,
        );
        thread::sleep(Duration::from_millis(500));
    }
    for st in glob_hdmi_nodes("status") {
        let _ = fs::write(st, b"off\n");
    }
    for fb in glob_fb_blank() {
        let _ = fs::write(fb, b"1\n");
    }
}

pub fn signal_desktop_cursor(show: bool) {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = show;
    }
    #[cfg(target_os = "linux")]
    {
        for pid_file in ["/run/linuxbox-cursor.pid", "/tmp/linuxbox-cursor.pid"] {
            let Some(raw) = read_trimmed(pid_file) else { continue };
            let Ok(pid) = raw.parse::<libc::pid_t>() else { continue };
            if pid <= 1 {
                continue;
            }
            let comm_path = format!("/proc/{pid}/comm");
            if read_trimmed(&comm_path).is_some_and(|c| c.starts_with("linuxbox-cur")) {
                let sig = if show { libc::SIGUSR2 } else { libc::SIGUSR1 };
                // SAFETY: `pid > 1` is verified in `/proc/<pid>/comm` to belong to `linuxbox-cursor`.
                unsafe {
                    let _ = libc::kill(pid, sig);
                }
            }
        }
    }
}
