//! Kernel LIRC/evdev input opening, RC keymap loading, and SARADC physical button monitor.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::common::{RuntimeConfig, STOP_REQUESTED, is_linuxtv_mode, read_trimmed, spawn_as_user, spawn_detached, spawn_led_ctl};

#[cfg(target_os = "linux")]
use std::collections::BTreeSet;
#[cfg(target_os = "linux")]
use std::time::UNIX_EPOCH;
#[cfg(target_os = "linux")]
use crate::common::atomic_write_file;
#[cfg(target_os = "linux")]
use crate::ir_bindings::parse_rc_keymap_toml;

#[cfg(target_os = "linux")]
const LIRC_SET_REC_MODE: u32 = 0x4004_6912;
#[cfg(target_os = "linux")]
const LIRC_MODE_SCANCODE: u32 = 8;
#[cfg(target_os = "linux")]
const EVIOCSKEYCODE_V2: u32 = 0x4028_4504;
#[cfg(target_os = "linux")]
const EVIOCGRAB: u32 = 0x4004_4590;

#[cfg(target_os = "linux")]
#[repr(C)]
struct InputKeymapEntry {
    flags: u8,
    len: u8,
    index: u16,
    keycode: u32,
    scancode: [u8; 32],
}

#[cfg(target_os = "linux")]
const _: () = assert!(std::mem::size_of::<InputKeymapEntry>() == 40);

pub fn load_ir_keymap_to_kernel(keymap_path: &str) -> usize {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = keymap_path;
        0
    }

    #[cfg(target_os = "linux")]
    {
        let entries = parse_rc_keymap_toml(keymap_path);
        if entries.is_empty() {
            return 0;
        }
        let mut total_applied = 0usize;
        for ev_path in find_rc_event_devices() {
            let Ok(c_path) = std::ffi::CString::new(ev_path.as_str()) else { continue };
            // SAFETY: `c_path` is a valid NUL-terminated evdev device path opened for keymap ioctl.
            let mut fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR) };
            if fd < 0 {
                // SAFETY: Fallback read-only open when write permission is unavailable.
                fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY) };
            }
            if fd < 0 {
                continue;
            }
            for &(sc, code) in &entries {
                let mut ok = false;
                for sc_len in [8u8, 4u8] {
                    let mut entry = InputKeymapEntry {
                        flags: 0,
                        len: sc_len,
                        index: 0,
                        keycode: u32::from(code),
                        scancode: [0u8; 32],
                    };
                    if sc_len == 4 {
                        entry.scancode[..4].copy_from_slice(&sc.to_le_bytes()[..4]);
                    } else {
                        entry.scancode[..8].copy_from_slice(&sc.to_le_bytes());
                    }
                    #[allow(clippy::cast_possible_wrap)] // Linux uapi ioctl constants pass bit-preserved to libc::ioctl
                    let req = EVIOCSKEYCODE_V2 as libc::Ioctl;
                    // SAFETY: `fd` is an open evdev descriptor and `&mut entry` points to initialized `InputKeymapEntry`.
                    if unsafe { libc::ioctl(fd, req, &mut entry) } == 0 {
                        ok = true;
                        break;
                    }
                }
                if ok {
                    total_applied += 1;
                }
            }
            // SAFETY: `fd` is owned locally and closed immediately after applying keymap entries.
            unsafe { libc::close(fd) };
        }
        if total_applied > 0 {
            let mtime = fs::metadata(keymap_path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            let stamp = format!("{keymap_path}:{mtime}\n");
            let _ = atomic_write_file("/run/linuxbox-ir-keymap.loaded", stamp.as_bytes(), 0o644);
        }
        total_applied
    }
}

#[cfg(target_os = "linux")]
fn sorted_dev_paths(dir: &str, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix)))
        .collect();
    paths.sort();
    paths
}

#[cfg(target_os = "linux")]
pub fn open_lirc_devices() -> Vec<i32> {
    let mut fds = Vec::new();
    for path in sorted_dev_paths("/dev", "lirc") {
        let Ok(c_path) = std::ffi::CString::new(path.to_string_lossy().as_bytes()) else { continue };
        // SAFETY: `c_path` is a valid NUL-terminated `/dev/lirc*` path opened nonblocking read-only.
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd < 0 {
            continue;
        }
        let mut mode: u32 = LIRC_MODE_SCANCODE;
        #[allow(clippy::cast_possible_wrap)] // Linux uapi ioctl constants pass bit-preserved to libc::ioctl
        let req = LIRC_SET_REC_MODE as libc::Ioctl;
        // SAFETY: `fd` is a valid LIRC device fd and `&mut mode` points to an initialized `u32`.
        if unsafe { libc::ioctl(fd, req, &mut mode) } == 0 {
            fds.push(fd);
        } else {
            // SAFETY: Close unused descriptor cleanly when ioctl rejects scancode mode.
            unsafe { libc::close(fd) };
        }
    }
    fds
}

#[cfg(target_os = "linux")]
pub fn open_input_devices(skip_rc: bool) -> Vec<i32> {
    let mut fds = Vec::new();
    let rc_devs: BTreeSet<String> = if skip_rc {
        find_rc_event_devices().into_iter().collect()
    } else {
        BTreeSet::new()
    };
    for path in sorted_dev_paths("/dev/input", "event") {
        let p_str = path.to_string_lossy().into_owned();
        if rc_devs.contains(&p_str) || !is_ir_or_board_key_device(&path) {
            continue;
        }
        let Ok(c_path) = std::ffi::CString::new(p_str.as_bytes()) else { continue };
        // SAFETY: `c_path` is a valid NUL-terminated `/dev/input/event*` path opened nonblocking.
        let fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
        if fd >= 0 {
            fds.push(fd);
        }
    }
    fds
}

#[cfg(target_os = "linux")]
pub fn find_rc_event_devices() -> Vec<String> {
    let mut devs = Vec::new();
    for ev in sorted_dev_paths("/dev/input", "event") {
        if let Some(ev_name) = ev.file_name().and_then(|n| n.to_str()) {
            let sys_dev = PathBuf::from(format!("/sys/class/input/{ev_name}/device"));
            if has_rc_parent(&sys_dev) {
                devs.push(ev.to_string_lossy().into_owned());
            }
        }
    }
    devs
}

fn has_rc_parent(sys_dev: &Path) -> bool {
    let Ok(real) = fs::canonicalize(sys_dev) else {
        return false;
    };
    let real_low = real.to_string_lossy().to_ascii_lowercase();
    if real_low.contains("/virtual/") {
        return false;
    }
    if real_low.contains("/rc/") {
        return true;
    }
    fs::read_dir(sys_dev).is_ok_and(|entries| {
        entries.flatten().any(|e| e.file_name().to_str().is_some_and(|n| n.starts_with("rc")))
    })
}

fn is_ir_or_board_key_device(ev_path: &Path) -> bool {
    let Some(ev_name) = ev_path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let sys_dev = PathBuf::from(format!("/sys/class/input/{ev_name}/device"));
    let rc_parent = has_rc_parent(&sys_dev);
    let real = fs::canonicalize(&sys_dev).map_or_else(|_| String::new(), |p| p.to_string_lossy().into_owned());
    let dev_name = read_trimmed(sys_dev.join("name")).unwrap_or_default();
    crate::ir_core::is_board_ir_input_device(&real, &dev_name, rc_parent)
}

pub fn monitor_physical_button(cfg: &RuntimeConfig, stop: &AtomicBool) {
    let mut press_start: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) && !STOP_REQUESTED.load(Ordering::SeqCst) {
        let mut pressed = false;
        if let Ok(entries) = fs::read_dir("/sys/bus/iio/devices") {
            'outer: for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("iio:device") {
                    continue;
                }
                for ch in ["in_voltage0_raw", "in_voltage1_raw"] {
                    if let Some(raw) = read_trimmed(entry.path().join(ch))
                        && let Ok(val) = raw.parse::<i32>()
                        && (0..cfg.saradc_threshold).contains(&val)
                    {
                        pressed = true;
                        break 'outer;
                    }
                }
            }
        }

        if pressed {
            let since = *press_start.get_or_insert_with(Instant::now);
            if since.elapsed().as_secs_f64() >= cfg.maskrom_hold_sec {
                enter_usb_loader_mode(cfg);
                for _ in 0..40 {
                    if stop.load(Ordering::SeqCst) || STOP_REQUESTED.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(250));
                }
            }
        } else if let Some(since) = press_start.take() {
            let held = since.elapsed().as_secs_f64();
            if held >= 0.4 && held < cfg.maskrom_hold_sec {
                restart_desktop_session(cfg);
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
}

fn enter_usb_loader_mode(cfg: &RuntimeConfig) {
    if !cfg.allow_destructive_maskrom {
        restart_desktop_session(cfg);
        return;
    }
    spawn_led_ctl(&cfg.led_ctl_bin, &["--standby"]);
    if let Ok(entries) = fs::read_dir("/sys/block") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("mmcblk") {
                continue;
            }
            if read_trimmed(entry.path().join("device/type")).as_deref() == Some("MMC") {
                let dev_node = format!("/dev/{name}");
                if Path::new(&dev_node).exists() {
                    let _ = std::process::Command::new("dd")
                        .args(["if=/dev/zero", &format!("of={dev_node}"), "bs=512", "seek=64", "count=64", "conv=fsync"])
                        .status();
                }
            }
        }
    }
    let _ = std::process::Command::new("sync").status();
    spawn_detached("/sbin/reboot", &["-f"]);
}

fn restart_desktop_session(cfg: &RuntimeConfig) {
    spawn_led_ctl(&cfg.led_ctl_bin, &["--wake"]);
    let _ = std::process::Command::new("/usr/local/bin/hdmi-init").status();
    if is_linuxtv_mode(&cfg.session_mode_file) {
        spawn_detached(&cfg.mode_switch_bin, &["pcbox"]);
        return;
    }
    let _ = std::process::Command::new("killall").arg("tint2").status();
    spawn_as_user(&cfg.user, "tint2", &[]);
}

#[cfg(not(target_os = "linux"))]
pub fn set_fd_grab(_fd: i32, _enable: bool) -> bool {
    false
}

#[cfg(target_os = "linux")]
pub fn set_fd_grab(fd: i32, enable: bool) -> bool {
    #[allow(clippy::cast_possible_wrap)] // Linux uapi EVIOCGRAB constant passes bit-preserved to libc::ioctl
    let req = EVIOCGRAB as libc::Ioctl;
    // SAFETY: Caller passes an active evdev fd with scalar integer `enable` for `EVIOCGRAB`.
    unsafe { libc::ioctl(fd, req, libc::c_int::from(enable)) == 0 }
}
