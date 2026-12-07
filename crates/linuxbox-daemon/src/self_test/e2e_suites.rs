//! Imperative E2E suites (`dev`, `cast`, `adb`, `ssh`) for `linuxbox-daemon self-test`.

use std::fs;
use std::path::Path;

use super::e2e_core::{
    validate_adb_help_text, validate_cast_status_json, validate_dev_status_json,
    validate_perf_hud_snapshot_json, validate_settings_status_json, validate_sshd_config_text,
    validate_sudoers_appliance_text, validate_wifi_status_json,
};
use super::helpers::{CheckResult, SelfTestSpec, cmd_basename, get_ps_lines, is_executable, read_text, run_cmd, which_bin};

const DAEMON_BIN: &str = "/usr/local/bin/linuxbox-daemon";
const CONTROL_BIN: &str = "/usr/local/bin/linuxbox-control";
const TMP_QR_PNG: &str = "/tmp/linuxbox-selftest-qr.png";

fn run_daemon_json<F>(args: &[&str], validator: F) -> CheckResult
where
    F: FnOnce(&str) -> Result<String, String>,
{
    let (rc, out, err) = run_cmd(DAEMON_BIN, args);
    if rc != 0 {
        return (false, format!("{} {:?} rc={rc} err={}", DAEMON_BIN, args, err.trim()));
    }
    match validator(&out) {
        Ok(msg) => (true, msg),
        Err(e) => (false, e),
    }
}

pub fn check_dev_status_probe(_spec: &SelfTestSpec) -> CheckResult {
    run_daemon_json(&["hw-probe", "--dev-status"], validate_dev_status_json)
}

pub fn check_settings_mouse_api(_spec: &SelfTestSpec) -> CheckResult {
    run_daemon_json(&["settings-ctl", "status"], validate_settings_status_json)
}

pub fn check_perf_hud_snapshot(_spec: &SelfTestSpec) -> CheckResult {
    run_daemon_json(&["perf-hud", "snapshot"], validate_perf_hud_snapshot_json)
}

pub fn check_wifi_status_api(_spec: &SelfTestSpec) -> CheckResult {
    run_daemon_json(&["wifi-ctl", "status"], validate_wifi_status_json)
}

pub fn check_cast_status_api(_spec: &SelfTestSpec) -> CheckResult {
    run_daemon_json(&["cast-ctl", "status"], validate_cast_status_json)
}

pub fn check_native_control_binary(_spec: &SelfTestSpec) -> CheckResult {
    let path = Path::new(CONTROL_BIN);
    if !is_executable(path) {
        return (false, format!("missing or non-executable {CONTROL_BIN}"));
    }
    let Ok(bytes) = fs::read(path) else {
        return (false, format!("failed reading {CONTROL_BIN}"));
    };
    if !bytes.starts_with(b"\x7fELF") {
        return (false, format!("{CONTROL_BIN} is not a native ELF binary"));
    }
    (true, format!("{CONTROL_BIN} ELF binary ready ({} bytes)", bytes.len()))
}

pub fn check_qr_png_generation(_spec: &SelfTestSpec) -> CheckResult {
    let _ = fs::remove_file(TMP_QR_PNG);
    let (rc, _out, err) = run_cmd(DAEMON_BIN, &["cast-ctl", "qr-png", TMP_QR_PNG]);
    if rc != 0 {
        let _ = fs::remove_file(TMP_QR_PNG);
        return (false, format!("cast-ctl qr-png rc={rc} err={}", err.trim()));
    }
    let bytes = fs::read(TMP_QR_PNG).unwrap_or_default();
    let _ = fs::remove_file(TMP_QR_PNG);
    if bytes.len() > 64 && bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        (true, format!("rendered valid QR PNG ({} bytes)", bytes.len()))
    } else {
        (false, format!("invalid QR PNG header/size ({} bytes)", bytes.len()))
    }
}

pub fn check_adb_daemon_cli(_spec: &SelfTestSpec) -> CheckResult {
    run_daemon_json(&["adb-daemon", "--help"], validate_adb_help_text)
}

pub fn check_adb_client_ready(_spec: &SelfTestSpec) -> CheckResult {
    let has_bin = which_bin("adb").is_some();
    let (rc, out, _) = run_cmd(DAEMON_BIN, &["cast-ctl", "status"]);
    let status_has_adb = rc == 0
        && serde_json::from_str::<serde_json::Value>(&out)
            .is_ok_and(|v| v["has_adb"].as_bool().unwrap_or(false));
    (has_bin && status_has_adb, format!("adb_in_path={has_bin} cast_status_has_adb={status_has_adb}"))
}

pub fn check_scrcpy_ready(_spec: &SelfTestSpec) -> CheckResult {
    let path = which_bin("scrcpy");
    let ok = path.is_some();
    (ok, path.map_or_else(|| "scrcpy binary missing".into(), |p| format!("scrcpy at {}", p.display())))
}

pub fn check_sshd_running(_spec: &SelfTestSpec) -> CheckResult {
    let pids: Vec<String> = get_ps_lines()
        .into_iter()
        .filter_map(|(pid, _, cmd)| {
            let base = cmd_basename(&cmd).trim_end_matches(':');
            (base == "sshd" || base == "dropbear" || cmd.contains("/sshd")).then_some(pid)
        })
        .collect();
    (!pids.is_empty(), format!("sshd pids={pids:?}"))
}

pub fn check_sshd_config_valid(_spec: &SelfTestSpec) -> CheckResult {
    let raw = read_text("/etc/ssh/sshd_config");
    match validate_sshd_config_text(&raw) {
        Ok(msg) => (true, msg),
        Err(e) => (false, e),
    }
}

pub fn check_sudoers_nopasswd_scoped(_spec: &SelfTestSpec) -> CheckResult {
    let raw = read_text("/etc/sudoers.d/linuxbox-appliance");
    match validate_sudoers_appliance_text(&raw) {
        Ok(msg) => (true, msg),
        Err(e) => (false, e),
    }
}
