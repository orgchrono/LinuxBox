#![forbid(unsafe_code)]
//! Pure FP validators for `dev`, `cast`, `adb`, and `ssh` E2E self-test suites.

use serde_json::{Map, Value};

fn parse_object(raw: &str, label: &str) -> Result<Map<String, Value>, String> {
    let val: Value = serde_json::from_str(raw.trim()).map_err(|e| format!("{label} invalid JSON: {e}"))?;
    val.as_object().cloned().ok_or_else(|| format!("{label} expected JSON object"))
}

fn require_bool(obj: &Map<String, Value>, key: &str, label: &str) -> Result<bool, String> {
    obj.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{label} missing boolean '{key}'"))
}

fn require_str<'a>(obj: &'a Map<String, Value>, key: &str, label: &str) -> Result<&'a str, String> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{label} missing string '{key}'"))
}

/// Validates `hw-probe --dev-status` JSON structure and types.
///
/// # Errors
/// Returns an error if the JSON is malformed or missing Dev Mode fields.
pub fn validate_dev_status_json(raw: &str) -> Result<String, String> {
    let obj = parse_object(raw, "dev-status")?;
    for k in ["enabled", "kodi_debug_osd", "ssh_verbose", "auto_capture_ir", "adb_enabled"] {
        let _ = require_bool(&obj, k, "dev-status")?;
    }
    let enabled = obj["enabled"].as_bool().unwrap_or(false);
    let adb = obj["adb_enabled"].as_bool().unwrap_or(false);
    Ok(format!("dev_status valid (enabled={enabled} adb={adb})"))
}

/// Validates `cast-ctl status` JSON structure and required mirroring fields.
///
/// # Errors
/// Returns an error if required keys or port mappings are missing.
pub fn validate_cast_status_json(raw: &str) -> Result<String, String> {
    let obj = parse_object(raw, "cast-status")?;
    for k in [
        "x11_active", "adb_lan_enabled", "has_uxplay", "has_scrcpy",
        "has_adb", "has_x11vnc", "airplay_running", "scrcpy_running", "vnc_running",
    ] {
        let _ = require_bool(&obj, k, "cast-status")?;
    }
    let mode = require_str(&obj, "session_mode", "cast-status")?;
    let vnc_uri = require_str(&obj, "vnc_uri", "cast-status")?;
    let pair_uri = require_str(&obj, "pair_uri", "cast-status")?;
    if !vnc_uri.starts_with("vnc://") || !pair_uri.starts_with("linuxbox://") {
        return Err(format!("cast-status unexpected URIs vnc='{vnc_uri}' pair='{pair_uri}'"));
    }
    let ports = obj.get("ports").and_then(Value::as_object)
        .ok_or_else(|| "cast-status missing 'ports' object".to_string())?;
    for pkey in ["http", "input_udp", "adb_tcp", "vnc", "kodi_rpc"] {
        if ports.get(pkey).and_then(Value::as_u64).unwrap_or(0) == 0 {
            return Err(format!("cast-status missing nonzero port '{pkey}'"));
        }
    }
    Ok(format!("cast-status valid (mode={mode} has_adb={} has_scrcpy={})", obj["has_adb"], obj["has_scrcpy"]))
}

/// Validates `wifi-ctl status` JSON structure.
///
/// # Errors
/// Returns an error if the JSON payload omits required Wi-Fi state fields.
pub fn validate_wifi_status_json(raw: &str) -> Result<String, String> {
    let obj = parse_object(raw, "wifi-status")?;
    for k in ["radio_enabled", "wifi_hw_present", "ethernet_connected", "driver_blacklisted"] {
        let _ = require_bool(&obj, k, "wifi-status")?;
    }
    let wstate = require_str(&obj, "wifi_state", "wifi-status")?;
    let _ = require_str(&obj, "board_wifi_chip", "wifi-status")?;
    if !obj.get("saved_profiles").is_some_and(Value::is_array)
        || !obj.get("networks").is_some_and(Value::is_array)
    {
        return Err("wifi-status missing 'saved_profiles' or 'networks' array".into());
    }
    Ok(format!("wifi-status valid (hw={} state={wstate})", obj["wifi_hw_present"]))
}

/// Validates `settings-ctl status` JSON structure including IR mouse preset settings.
///
/// # Errors
/// Returns an error if `locale`, `display`, or `mouse` blocks are invalid.
pub fn validate_settings_status_json(raw: &str) -> Result<String, String> {
    let obj = parse_object(raw, "settings-status")?;
    let loc = obj.get("locale").and_then(Value::as_object)
        .ok_or_else(|| "settings-status missing 'locale'".to_string())?;
    let cur_loc = require_str(loc, "locale", "settings.locale")?;
    let _ = require_str(loc, "keymap", "settings.locale")?;
    if !obj.get("display").is_some_and(Value::is_object) {
        return Err("settings-status missing 'display' object".into());
    }
    let mouse = obj.get("mouse").and_then(Value::as_object)
        .ok_or_else(|| "settings-status missing 'mouse'".to_string())?;
    let sens = require_str(mouse, "sensitivity", "settings.mouse")?;
    if !matches!(sens, "slow" | "normal" | "fast" | "turbo") {
        return Err(format!("settings.mouse invalid sensitivity '{sens}'"));
    }
    let hold_rc = require_bool(mouse, "ok_hold_right_click", "settings.mouse")?;
    Ok(format!("settings valid (locale={cur_loc} sensitivity={sens} hold_rc={hold_rc})"))
}

/// Validates `perf-hud snapshot` JSON structure and bounds.
///
/// # Errors
/// Returns an error if telemetry fields are missing or out of bounds.
pub fn validate_perf_hud_snapshot_json(raw: &str) -> Result<String, String> {
    let obj = parse_object(raw, "perf-hud")?;
    let vis = require_bool(&obj, "visible", "perf-hud")?;
    let cpu = obj.get("cpu_pct").and_then(Value::as_u64).unwrap_or(101);
    let ram = obj.get("ram_pct").and_then(Value::as_u64).unwrap_or(101);
    if cpu > 100 || ram > 100 {
        return Err(format!("perf-hud out-of-range pct cpu={cpu} ram={ram}"));
    }
    let cores_ok = obj.get("cores").and_then(Value::as_array).is_some_and(|a| a.len() == 4);
    if !cores_ok {
        return Err("perf-hud missing 4-core array".into());
    }
    for k in ["mem", "uptime", "net", "mode"] {
        let _ = require_str(&obj, k, "perf-hud")?;
    }
    Ok(format!("perf-hud snapshot valid (visible={vis} cpu={cpu}% ram={ram}%)"))
}

/// Validates `adb-daemon --help` usage output.
///
/// # Errors
/// Returns an error if expected flags are absent.
pub fn validate_adb_help_text(raw: &str) -> Result<String, String> {
    if raw.contains("adb-daemon") && raw.contains("--port") && raw.contains("--bind") {
        Ok("adb-daemon usage advertises --port and --bind".into())
    } else {
        Err(format!("unexpected adb-daemon help output: '{}'", raw.trim()))
    }
}

/// Validates `/etc/ssh/sshd_config` against unsafe directives.
///
/// # Errors
/// Returns an error if empty or unsafe authentication directives are enabled.
pub fn validate_sshd_config_text(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("empty /etc/ssh/sshd_config".into());
    }
    for line in raw.lines() {
        let clean = line.split('#').next().unwrap_or("").trim();
        let parts: Vec<&str> = clean.split_whitespace().collect();
        if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("PermitEmptyPasswords") && parts[1].eq_ignore_ascii_case("yes") {
            return Err("sshd enables PermitEmptyPasswords yes".into());
        }
        if parts.len() >= 2 && parts[0].eq_ignore_ascii_case("Protocol") && parts[1] == "1" {
            return Err("sshd enables insecure Protocol 1".into());
        }
    }
    Ok("sshd_config passes baseline checks".into())
}

/// Validates `/etc/sudoers.d/linuxbox-appliance` uses scoped allowlists without `NOPASSWD: ALL`.
///
/// # Errors
/// Returns an error if missing, overly broad, or missing expected daemon allowlists.
pub fn validate_sudoers_appliance_text(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("missing or empty /etc/sudoers.d/linuxbox-appliance".into());
    }
    if raw.contains("NOPASSWD: ALL") || raw.contains("NOPASSWD:ALL") {
        return Err("sudoers allowlist contains forbidden NOPASSWD: ALL".into());
    }
    for required in ["linuxbox-daemon", "cast-ctl *", "settings-ctl *"] {
        if !raw.contains(required) {
            return Err(format!("sudoers allowlist missing '{required}'"));
        }
    }
    Ok("scoped NOPASSWD allowlist verified".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_dev_cast_wifi_settings_and_perf_payloads() {
        let dev = r#"{"enabled":true,"kodi_debug_osd":false,"ssh_verbose":false,"auto_capture_ir":true,"adb_enabled":true}"#;
        assert!(validate_dev_status_json(dev).unwrap().contains("enabled=true"));
        assert!(validate_dev_status_json(r#"{"enabled":true}"#).is_err());

        let cast = r#"{"session_mode":"pcbox","x11_active":true,"ports":{"http":8080,"input_udp":19777,"adb_tcp":5555,"vnc":5900,"kodi_rpc":8085},"adb_lan_enabled":false,"has_uxplay":true,"has_scrcpy":true,"has_adb":true,"has_x11vnc":true,"airplay_running":false,"scrcpy_running":false,"vnc_running":false,"vnc_uri":"vnc://192.168.100.21:5900","pair_uri":"linuxbox://pair?host=192.168.100.21"}"#;
        assert!(validate_cast_status_json(cast).unwrap().contains("mode=pcbox"));
        assert!(validate_cast_status_json(r#"{"x11_active":true}"#).is_err());

        let wifi = r#"{"radio_enabled":true,"wifi_hw_present":true,"wifi_state":"disconnected","ethernet_connected":true,"board_wifi_chip":"ssv6051p","driver_blacklisted":false,"saved_profiles":[],"networks":[]}"#;
        assert!(validate_wifi_status_json(wifi).unwrap().contains("hw=true"));

        let st = r#"{"locale":{"locale":"pt_BR.UTF-8","keymap":"br"},"display":{},"mouse":{"sensitivity":"fast","ok_hold_right_click":true}}"#;
        assert!(validate_settings_status_json(st).unwrap().contains("sensitivity=fast"));
        let bad_st = r#"{"locale":{"locale":"pt_BR.UTF-8","keymap":"br"},"display":{},"mouse":{"sensitivity":"ludicrous","ok_hold_right_click":true}}"#;
        assert!(validate_settings_status_json(bad_st).is_err());

        let hud = r#"{"visible":false,"mode":"window","cpu_pct":12,"ram_pct":42,"cores":["0%","0%","0%","0%"],"mem":"RAM 1/2","uptime":"UP 00:01","net":"eth0"}"#;
        assert!(validate_perf_hud_snapshot_json(hud).unwrap().contains("cpu=12%"));
    }

    #[test]
    fn validates_adb_help_sshd_and_sudoers_policies() {
        assert!(validate_adb_help_text("Usage: linuxbox-daemon adb-daemon [--port <port>] [--bind <addr:port>]").is_ok());
        assert!(validate_adb_help_text("oops").is_err());
        assert!(validate_sshd_config_text("Include /etc/ssh/sshd_config.d/*.conf\nPermitRootLogin no\n").is_ok());
        assert!(validate_sshd_config_text("PermitEmptyPasswords yes\n").is_err());
        assert!(validate_sudoers_appliance_text("box ALL=(ALL) NOPASSWD: /usr/local/bin/linuxbox-daemon cast-ctl *, /usr/local/bin/linuxbox-daemon settings-ctl *\n").is_ok());
        assert!(validate_sudoers_appliance_text("box ALL=(ALL) NOPASSWD: ALL\n").is_err());
    }
}
