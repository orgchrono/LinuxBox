//! Least-privilege session control helpers executed cleanly via `sudo -n linuxbox-daemon session-ctl`.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::auth_ctl::is_valid_username;
use crate::common::{RuntimeConfig, atomic_write_file};
#[cfg(unix)]
use crate::common::find_in_path;

fn write_state_file(path: &str, content: &[u8]) -> i32 {
    i32::from(atomic_write_file(path, content, 0o644).is_err())
}

fn set_loading_flag(enable: bool) -> i32 {
    const FLAG: &str = "/run/linuxbox-loading";
    let res = if enable { fs::write(FLAG, b"") } else { fs::remove_file(FLAG) };
    match res {
        Ok(()) => 0,
        Err(err) if !enable && err.kind() == std::io::ErrorKind::NotFound => 0,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            let op = if enable { "loading-on" } else { "loading-off" };
            let ok = std::process::Command::new("sudo")
                .args(["-n", "/usr/local/bin/linuxbox-daemon", "session-ctl", op])
                .status()
                .is_ok_and(|st| st.success());
            i32::from(!ok)
        }
        Err(_) => 1,
    }
}

fn remove_files(paths: &[&str]) -> i32 {
    for p in paths {
        let _ = fs::remove_file(p);
    }
    0
}

fn cleanup_ipc_files() -> i32 {
    let _ = fs::remove_file("/tmp/linuxbox-kodi-ipc/activity");
    if let Ok(rd) = fs::read_dir("/tmp") {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            let match_prefix = s.starts_with("linuxbox-kodi-action")
                || s.starts_with("linuxbox-active-qr")
                || s.starts_with("linuxbox-account-autofill");
            if match_prefix && s.ends_with(".json") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    0
}

fn prep_ipc_dir(user: &str) -> i32 {
    let _ = fs::create_dir_all("/run");
    let _ = atomic_write_file("/run/linuxbox-loading", b"", 0o644);
    if fs::create_dir_all("/tmp/linuxbox-kodi-ipc").is_err() {
        return 1;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions("/tmp/linuxbox-kodi-ipc", fs::Permissions::from_mode(0o755));
    }
    if is_valid_username(user) {
        let _ = Command::new("chown")
            .args([&format!("{user}:"), "/tmp/linuxbox-kodi-ipc"])
            .status();
    }
    0
}

fn fix_user_dirs(user: &str) -> i32 {
    if !is_valid_username(user) {
        return 2;
    }
    let home = Path::new("/home").join(user);
    if !home.is_dir() {
        return 0;
    }
    let owner = format!("{user}:{user}");
    for sub in [".mozilla", ".cache", ".config"] {
        let target = home.join(sub);
        if target.exists() {
            let _ = Command::new("chown")
                .arg("-R")
                .arg(&owner)
                .arg(&target)
                .status();
        }
    }
    0
}

fn write_matching_sysfs_files(dir: &Path, sub_file: &str, value: &str) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let target = entry.path().join(sub_file);
        if target.exists() {
            let _ = fs::write(target, value);
        }
    }
}

fn write_gpu_devfreq(prop: &str, value: &str) {
    let Ok(rd) = fs::read_dir("/sys/class/devfreq") else {
        return;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().contains("gpu") {
            let target = entry.path().join(prop);
            if target.exists() {
                let _ = fs::write(target, value);
            }
        }
    }
}

fn set_cpufreq_governor(cpufreq_dir: &Path, primary: &str, fallback: &str) {
    if let Ok(rd) = fs::read_dir(cpufreq_dir) {
        for entry in rd.flatten() {
            if entry.file_name().to_string_lossy().starts_with("policy") {
                let target = entry.path().join("scaling_governor");
                if fs::write(&target, primary).is_err() {
                    let _ = fs::write(&target, fallback);
                }
            }
        }
    }
}

fn kodi_boost(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let _ = Command::new("modprobe").arg("cpufreq-dt").status();
    let cpu_gov = args.first().map_or("schedutil", String::as_str);
    let gpu_gov = args.get(1).map_or("simple_ondemand", String::as_str);
    let gpu_poll = args.get(2).map_or("25", String::as_str);

    let cpufreq_dir = Path::new("/sys/devices/system/cpu/cpufreq");
    set_cpufreq_governor(cpufreq_dir, "performance", cpu_gov);
    let rate_limit = cpufreq_dir.join("schedutil/rate_limit_us");
    if rate_limit.exists() {
        let _ = fs::write(rate_limit, "2000");
    }
    write_gpu_devfreq("governor", gpu_gov);
    if !gpu_poll.trim().is_empty() {
        write_gpu_devfreq("polling_interval", gpu_poll.trim());
    }
    let _ = cfg;
    0
}

fn kodi_boost_settle(args: &[String]) -> i32 {
    let cpu_gov = args.first().map_or("schedutil", String::as_str);
    let cpufreq_dir = Path::new("/sys/devices/system/cpu/cpufreq");
    set_cpufreq_governor(cpufreq_dir, cpu_gov, "ondemand");
    write_matching_sysfs_files(&cpufreq_dir.join("schedutil"), "rate_limit_us", "2000");
    let rate = cpufreq_dir.join("schedutil/rate_limit_us");
    if rate.exists() {
        let _ = fs::write(rate, "2000");
    }
    let up = cpufreq_dir.join("ondemand/up_threshold");
    if up.exists() {
        let _ = fs::write(up, "55");
    }
    let down = cpufreq_dir.join("ondemand/sampling_down_factor");
    if down.exists() {
        let _ = fs::write(down, "2");
    }
    0
}

fn kodi_restore(args: &[String]) -> i32 {
    write_gpu_devfreq("governor", "simple_ondemand");
    let gpu_poll = args.first().map_or("50", String::as_str).trim();
    if !gpu_poll.is_empty() {
        write_gpu_devfreq("polling_interval", gpu_poll);
    }
    0
}

#[cfg(unix)]
fn parse_ppid_from_stat(stat_text: &str) -> Option<u32> {
    let rparen = stat_text.rfind(')')?;
    let after = stat_text.get(rparen + 2..)?;
    let mut fields = after.split_whitespace();
    let _state = fields.next()?;
    fields.next()?.parse::<u32>().ok()
}

#[cfg(unix)]
fn target_caller_pid() -> u32 {
    let ppid = std::os::unix::process::parent_id();
    if std::env::var_os("SUDO_UID").is_some()
        && let Ok(stat) = fs::read_to_string(format!("/proc/{ppid}/stat"))
        && let Some(grandparent) = parse_ppid_from_stat(&stat)
        && grandparent > 1
    {
        return grandparent;
    }
    ppid
}

fn set_parent_priority(level: &str) -> i32 {
    #[cfg(unix)]
    {
        let pid_str = target_caller_pid().to_string();
        match level {
            "high" => {
                if find_in_path("ionice").is_some() {
                    let _ = Command::new("ionice").args(["-c", "2", "-n", "0", "-p", &pid_str]).status();
                }
                if find_in_path("renice").is_some() {
                    let _ = Command::new("renice").args(["-n", "-5", "-p", &pid_str]).status();
                }
                0
            }
            "normal" => {
                if find_in_path("renice").is_some() {
                    let _ = Command::new("renice").args(["-n", "0", "-p", &pid_str]).status();
                }
                0
            }
            _ => 2,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = level;
        0
    }
}

fn cleanup_x_files() -> i32 {
    remove_files(&[
        "/tmp/.X0-lock",
        "/tmp/.X11-unix/X0",
        "/tmp/linuxbox-volumeicon.log",
        "/tmp/linuxbox-nm-applet.log",
        "/tmp/linuxbox-pcmanfm.log",
    ])
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let op = args.first().map_or("", String::as_str);
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    match op {
        "set-mode" => {
            let mode = rest.first().map_or("", String::as_str).trim();
            if mode == "linuxtv" || mode == "pcbox" {
                write_state_file(&cfg.session_mode_file, format!("{mode}\n").as_bytes())
            } else {
                2
            }
        }
        "loading-on" => set_loading_flag(true),
        "loading-off" => {
            if let Ok(raw) = fs::read_to_string("/tmp/linuxbox-splash.pid")
                && let Ok(pid) = raw.trim().parse::<i32>()
                && pid > 1
            {
                #[cfg(unix)]
                // SAFETY: `pid > 1` is read from the splash PID file and SIGTERM asks only that
                // splash helper process to terminate cleanly.
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
            }
            set_loading_flag(false)
        }
        "cleanup-x" => cleanup_x_files(),
        "cleanup-ipc" => cleanup_ipc_files(),
        "prep-ipc" => prep_ipc_dir(rest.first().map_or(&cfg.user, String::as_str)),
        "fix-user-dirs" => fix_user_dirs(rest.first().map_or(&cfg.user, String::as_str)),
        "quiet-dmesg" => {
            let _ = Command::new("dmesg").args(["-n", "1"]).status();
            0
        }
        "kodi-boost" => kodi_boost(cfg, rest),
        "kodi-boost-settle" => kodi_boost_settle(rest),
        "kodi-restore" => kodi_restore(rest),
        "kodi-prio" => set_parent_priority(rest.first().map_or("", String::as_str)),
        "prepare-session" => {
            let mode = rest.first().map_or("", String::as_str).trim();
            if mode != "linuxtv" && mode != "pcbox" {
                return 2;
            }
            let user = rest.get(1).map_or(cfg.user.as_str(), String::as_str);
            let _ = Command::new("dmesg").args(["-n", "1"]).status();
            let _ = fs::write("/sys/class/graphics/fbcon/cursor_blink", b"0\n");
            if mode == "pcbox" {
                let _ = cleanup_x_files();
            } else {
                let _ = cleanup_ipc_files();
            }
            let _ = prep_ipc_dir(user);
            write_state_file(&cfg.session_mode_file, format!("{mode}\n").as_bytes())
        }
        _ => {
            eprintln!("Usage: linuxbox-daemon session-ctl <set-mode|loading-on|loading-off|cleanup-x|cleanup-ipc|prep-ipc|prepare-session|fix-user-dirs|quiet-dmesg|kodi-boost|kodi-boost-settle|kodi-restore|kodi-prio>");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_valid_username;

    #[test]
    fn username_validator_blocks_shell_metacharacters() {
        assert!(is_valid_username("box"));
        assert!(is_valid_username("_linux-box1"));
        assert!(!is_valid_username(""));
        assert!(!is_valid_username("box;rm"));
        assert!(!is_valid_username("../root"));
    }
}
