//! Imperative `NetworkManager` (`nmcli`) Wi-Fi scanner, credential writer, and CLI/API backend.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::fs;
use std::io::Read;

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, parse_env_file};
use crate::web_settings::{run_cmd, runtime_env_path};
use crate::wifi_core::{
    WifiDeviceState, WifiStatus, build_wifi_hint, classify_nmcli_wifi_error,
    matching_wifi_profiles, parse_nmcli_devices, parse_nmcli_saved_wifi, parse_nmcli_wifi_list,
    render_nmconnection_keyfile, slugify_connection_id, validate_wifi_credentials,
};

const NM_SYSTEM_CONNS_DIR: &str = "/etc/NetworkManager/system-connections";
const MODPROBE_CONF_PATH: &str = "/etc/modprobe.d/linuxbox.conf";

fn iface_ipv4(iface: &str) -> String {
    if iface.trim().is_empty() {
        return String::new();
    }
    let (rc, out, _) = run_cmd(&["ip", "-4", "-o", "addr", "show", "dev", iface.trim()], None);
    if rc != 0 {
        return String::new();
    }
    if let Some(tok) = out.split_whitespace().skip_while(|&t| t != "inet").nth(1) {
        return tok.split('/').next().unwrap_or("").to_string();
    }
    String::new()
}

fn read_wifi_chip_and_blacklist(cfg: &RuntimeConfig) -> (String, bool) {
    let env_map = parse_env_file(runtime_env_path(cfg));
    let chip = env_map
        .get("LINUXBOX_WIFI_CHIP")
        .or_else(|| env_map.get("BTV_WIFI_CHIP"))
        .map_or("", String::as_str)
        .trim()
        .to_string();
    let modprobe_txt = fs::read_to_string(MODPROBE_CONF_PATH).unwrap_or_default();
    let blacklisted = modprobe_txt
        .lines()
        .any(|ln| {
            let s = ln.trim();
            s.starts_with("blacklist ") && (s.contains("ssv6051") || (!chip.is_empty() && s.contains(chip.trim_end_matches('p'))))
        });
    (chip, blacklisted)
}

/// Collects live `NetworkManager` Wi-Fi + Ethernet state as serialized JSON.
#[must_use]
pub fn collect_wifi_status(cfg: &RuntimeConfig, rescan: bool) -> Value {
    let (rc_dev, out_dev, _) = run_cmd(
        &["nmcli", "-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device", "status"],
        None,
    );
    let (dev, radio_enabled, saved_profiles) = if rc_dev == 0 {
        let parsed_dev = parse_nmcli_devices(&out_dev);
        let (rc_rad, out_rad, _) = run_cmd(&["nmcli", "radio", "wifi"], None);
        let rad_on = rc_rad == 0 && out_rad.trim().eq_ignore_ascii_case("enabled");
        let (rc_con, out_con, _) =
            run_cmd(&["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show"], None);
        let profiles = if rc_con == 0 {
            parse_nmcli_saved_wifi(&out_con)
        } else {
            Vec::new()
        };
        (parsed_dev, rad_on, profiles)
    } else {
        (WifiDeviceState::default(), false, Vec::new())
    };
    let networks = if dev.wifi_hw_present && radio_enabled {
        let mut args = vec![
            "nmcli",
            "-t",
            "-f",
            "IN-USE,SSID,BSSID,SIGNAL,SECURITY,FREQ",
            "device",
            "wifi",
            "list",
        ];
        if rescan {
            args.extend_from_slice(&["--rescan", "yes"]);
        }
        let (rc_scan, out_scan, _) = run_cmd(&args, None);
        if rc_scan == 0 {
            parse_nmcli_wifi_list(&out_scan)
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let (board_wifi_chip, driver_blacklisted) = read_wifi_chip_and_blacklist(cfg);
    let hint_code = build_wifi_hint(dev.wifi_hw_present, &board_wifi_chip, driver_blacklisted);
    let ethernet_ip = if dev.ethernet_connected {
        iface_ipv4(&dev.ethernet_device)
    } else {
        String::new()
    };
    let wifi_ip = if dev.wifi_state == "connected" {
        iface_ipv4(&dev.wifi_device)
    } else {
        String::new()
    };
    WifiStatus {
        radio_enabled,
        wifi_hw_present: dev.wifi_hw_present,
        wifi_device: dev.wifi_device,
        wifi_state: dev.wifi_state,
        active_ssid: dev.active_ssid,
        wifi_ip,
        ethernet_connected: dev.ethernet_connected,
        ethernet_device: dev.ethernet_device,
        ethernet_ip,
        board_wifi_chip,
        driver_blacklisted,
        hint_code,
        saved_profiles,
        networks,
    }
    .to_json()
}

/// Validates and connects to a Wi-Fi SSID via an atomic `0600` `NetworkManager` keyfile.
pub fn connect_wifi(cfg: &RuntimeConfig, ssid: &str, password: &str, open: bool) -> Result<Value, String> {
    let clean_ssid = ssid.trim();
    validate_wifi_credentials(clean_ssid, password, open)?;
    let _ = run_cmd(&["nmcli", "radio", "wifi", "on"], None);
    let conn_id = slugify_connection_id(clean_ssid);
    let (_, out_con, _) = run_cmd(&["nmcli", "-t", "-f", "NAME,TYPE", "connection", "show"], None);
    for stale in matching_wifi_profiles(&out_con, clean_ssid, &conn_id) {
        let _ = run_cmd(&["nmcli", "connection", "delete", "id", &stale], None);
    }
    let keyfile_path = format!("{NM_SYSTEM_CONNS_DIR}/{conn_id}.nmconnection");
    let payload = render_nmconnection_keyfile(&conn_id, clean_ssid, password, open);
    atomic_write_file(&keyfile_path, payload.as_bytes(), 0o600)
        .map_err(|e| format!("Failed writing NetworkManager profile: {e}"))?;
    let _ = run_cmd(&["nmcli", "connection", "reload"], None);
    let (rc, out, err) = run_cmd(&["nmcli", "--wait", "25", "connection", "up", "id", &conn_id], None);
    if rc != 0 {
        let _ = run_cmd(&["nmcli", "connection", "delete", "id", &conn_id], None);
        let _ = fs::remove_file(&keyfile_path);
        let _ = run_cmd(&["nmcli", "connection", "reload"], None);
        return Err(classify_nmcli_wifi_error(&out, &err));
    }
    Ok(collect_wifi_status(cfg, false))
}

fn run_nmcli_checked(args: &[&str], cfg: &RuntimeConfig, rescan: bool) -> Result<Value, String> {
    let (rc, out, err) = run_cmd(args, None);
    if rc != 0 {
        let msg = err.trim();
        return Err(if msg.is_empty() { out.trim().to_string() } else { msg.to_string() });
    }
    Ok(collect_wifi_status(cfg, rescan))
}

/// Disconnects the active `NetworkManager` Wi-Fi interface cleanly.
pub fn disconnect_wifi(cfg: &RuntimeConfig) -> Result<Value, String> {
    let (_, out_dev, _) = run_cmd(
        &["nmcli", "-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device", "status"],
        None,
    );
    let st = parse_nmcli_devices(&out_dev);
    if !st.wifi_hw_present || st.wifi_device.is_empty() {
        return Err("No Wi-Fi adapter detected".into());
    }
    run_nmcli_checked(&["nmcli", "device", "disconnect", &st.wifi_device], cfg, false)
}

/// Deletes saved Wi-Fi connection profiles matching the supplied SSID.
pub fn forget_wifi(cfg: &RuntimeConfig, ssid: &str) -> Result<Value, String> {
    let clean = ssid.trim();
    if clean.is_empty() {
        return Err("Missing SSID or profile name".into());
    }
    let conn_id = slugify_connection_id(clean);
    let _ = run_cmd(&["nmcli", "connection", "delete", "id", &conn_id], None);
    let _ = run_cmd(&["nmcli", "connection", "delete", "id", clean], None);
    let kf = format!("{NM_SYSTEM_CONNS_DIR}/{conn_id}.nmconnection");
    let _ = fs::remove_file(&kf);
    let _ = run_cmd(&["nmcli", "connection", "reload"], None);
    Ok(collect_wifi_status(cfg, false))
}

/// Enables or disables the `NetworkManager` Wi-Fi software radio switch.
pub fn set_wifi_radio(cfg: &RuntimeConfig, enabled: bool) -> Result<Value, String> {
    let state = if enabled { "on" } else { "off" };
    run_nmcli_checked(&["nmcli", "radio", "wifi", state], cfg, enabled)
}

fn flag_val<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find_map(|w| if w[0] == flag { Some(w[1].as_str()) } else { None })
}

fn print_wifi_result(res: Result<Value, String>) -> i32 {
    match res {
        Ok(mut v) => {
            if let Some(m) = v.as_object_mut() {
                m.insert("ok".into(), json!(true));
            }
            println!("{v}");
            0
        }
        Err(e) => {
            println!("{}", json!({"ok": false, "error": e}));
            1
        }
    }
}

/// CLI entrypoint for `linuxbox-daemon wifi-ctl`.
pub fn run_cli(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let sub = args.first().map_or("status", String::as_str);
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    match sub {
        "status" => {
            println!("{}", collect_wifi_status(cfg, false));
            0
        }
        "scan" => {
            println!("{}", collect_wifi_status(cfg, true));
            0
        }
        "connect" => {
            let ssid = flag_val(rest, "--ssid").unwrap_or("");
            let open = rest.iter().any(|a| a == "--open");
            let mut pw = String::new();
            if !open && rest.iter().any(|a| a == "--password-stdin") {
                let _ = std::io::stdin().read_to_string(&mut pw);
                while matches!(pw.chars().next_back(), Some('\n' | '\r')) {
                    pw.pop();
                }
            }
            print_wifi_result(connect_wifi(cfg, ssid, &pw, open))
        }
        "disconnect" => print_wifi_result(disconnect_wifi(cfg)),
        "forget" => print_wifi_result(forget_wifi(cfg, flag_val(rest, "--ssid").unwrap_or(""))),
        "radio" => {
            let on = rest.first().is_some_and(|v| v.eq_ignore_ascii_case("on"));
            print_wifi_result(set_wifi_radio(cfg, on))
        }
        _ => {
            eprintln!("Usage: linuxbox-daemon wifi-ctl <status|scan|connect --ssid <SSID> [--open|--password-stdin]|disconnect|forget --ssid <SSID>|radio <on|off>>");
            2
        }
    }
}
