//! Imperative screen mirroring (`uxplay` `AirPlay`, `scrcpy` ADB, `x11vnc`) & Avahi mDNS shell.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::accounts_store::{chown_home_owner, detect_lan_ip};
use crate::cast_core::{
    build_scrcpy_args, build_uxplay_args, build_x11vnc_args, parse_adb_devices_output,
    render_avahi_service_xml, validate_host_port, validate_six_digit_code,
};
use crate::common::{
    RuntimeConfig, atomic_write_file, find_in_path, random_hex_16_bytes, read_trimmed,
    resolve_user_ids, spawn_as_user,
};
use crate::hw_probe_cmd::load_dev_mode_value;
use crate::qr_core::render_qr_png;
use crate::web_qr_core::{build_companion_pair_uri, build_hub_lan_url};

const AVAHI_SERVICES_DIR: &str = "/etc/avahi/services";
const AVAHI_REMOTE_XML: &str = "/etc/avahi/services/linuxbox-remote.service";
const AVAHI_VNC_XML: &str = "/etc/avahi/services/linuxbox-vnc.service";
const VNC_PASS_FILE: &str = "/run/linuxbox-vnc.pass";
const VNC_PIN_FILE: &str = "/run/linuxbox-vnc.pin";

pub fn ensure_avahi_services(cfg: &RuntimeConfig, vnc_active: bool) {
    if !Path::new(AVAHI_SERVICES_DIR).is_dir() {
        return;
    }
    let remote_xml = render_avahi_service_xml(
        "%h LinuxBox",
        &[
            ("_http._tcp", cfg.web_hub_port, &[("path", "/")]),
            ("_xbmc-jsonrpc-h._tcp", cfg.kodi_rpc_port, &[("uuid", "linuxbox")]),
            ("_linuxbox-input._udp", cfg.input_udp_port, &[("proto", "1")]),
        ],
    );
    let _ = atomic_write_file(AVAHI_REMOTE_XML, remote_xml.as_bytes(), 0o644);
    if vnc_active {
        let vnc_xml = render_avahi_service_xml("%h PCBox Desktop", &[("_rfb._tcp", cfg.vnc_port, &[])]);
        let _ = atomic_write_file(AVAHI_VNC_XML, vnc_xml.as_bytes(), 0o644);
    } else if Path::new(AVAHI_VNC_XML).exists() {
        let _ = fs::remove_file(AVAHI_VNC_XML);
    }
}

fn process_running(comm: &str) -> bool {
    let Ok(rd) = fs::read_dir("/proc") else { return false };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if fs::read_to_string(entry.path().join("comm"))
            .is_ok_and(|c| c.trim() == comm)
        {
            return true;
        }
    }
    false
}

fn xorg_display_active() -> bool {
    Path::new("/tmp/.X11-unix/X0").exists() || process_running("Xorg") || process_running("X")
}

fn pulse_socket_active(username: &str) -> bool {
    let (uid, _, _) = resolve_user_ids(username);
    Path::new(&format!("/tmp/linuxbox-runtime-{uid}/pulse/native")).exists()
        || Path::new(&format!("/run/user/{uid}/pulse/native")).exists()
        || process_running("pulseaudio")
}

fn list_adb_devices(self_adb_port: u16) -> Vec<Value> {
    if !process_running("adb") || find_in_path("adb").is_none() {
        return Vec::new();
    }
    let Ok(out) = Command::new("adb").arg("devices").stdin(Stdio::null()).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_adb_devices_output(&String::from_utf8_lossy(&out.stdout), self_adb_port)
        .into_iter()
        .map(|(serial, state)| json!({"serial": serial, "state": state}))
        .collect()
}

pub fn build_cast_status(cfg: &RuntimeConfig, input_token: &str) -> Value {
    let lan_ip = detect_lan_ip();
    let vnc_running = process_running("x11vnc");
    let vnc_pin = if vnc_running { read_trimmed(VNC_PIN_FILE).unwrap_or_default() } else { String::new() };
    let session_mode = read_trimmed(&cfg.session_mode_file).unwrap_or_else(|| "linuxtv".to_string());
    let dev = load_dev_mode_value(cfg);
    let adb_lan_enabled = dev["enabled"].as_bool().unwrap_or(false) && dev["adb_enabled"].as_bool().unwrap_or(false);
    let vnc_host = if lan_ip.is_empty() { "linuxbox.local" } else { lan_ip.as_str() };
    let pair_uri = build_companion_pair_uri(
        vnc_host,
        cfg.web_hub_port,
        cfg.input_udp_port,
        cfg.adb_tcp_port,
        cfg.vnc_port,
        cfg.kodi_rpc_port,
        input_token,
    );
    json!({
        "session_mode": session_mode,
        "x11_active": xorg_display_active(),
        "lan_ip": lan_ip,
        "ports": {
            "http": cfg.web_hub_port,
            "input_udp": cfg.input_udp_port,
            "adb_tcp": cfg.adb_tcp_port,
            "vnc": cfg.vnc_port,
            "kodi_rpc": cfg.kodi_rpc_port,
            "kodi_event": cfg.kodi_eventserver_port,
        },
        "adb_lan_enabled": adb_lan_enabled,
        "has_uxplay": find_in_path("uxplay").is_some(),
        "has_scrcpy": find_in_path("scrcpy").is_some(),
        "has_adb": find_in_path("adb").is_some(),
        "has_x11vnc": find_in_path("x11vnc").is_some(),
        "has_avahi": find_in_path("avahi-daemon").is_some() || Path::new(AVAHI_SERVICES_DIR).is_dir(),
        "uinput_available": Path::new("/dev/uinput").exists(),
        "airplay_running": process_running("uxplay"),
        "scrcpy_running": process_running("scrcpy"),
        "vnc_running": vnc_running,
        "vnc_pin": vnc_pin,
        "vnc_uri": format!("vnc://{vnc_host}:{}", cfg.vnc_port),
        "pair_uri": pair_uri,
        "input_token": input_token,
        "adb_devices": list_adb_devices(cfg.adb_tcp_port),
    })
}

pub fn start_airplay(cfg: &RuntimeConfig) -> Result<(), String> {
    if find_in_path("uxplay").is_none() {
        return Err("uxplay package not installed".to_string());
    }
    if !xorg_display_active() {
        return Err("Switch to PCBox mode before starting AirPlay display receiver".to_string());
    }
    stop_process("uxplay");
    let host = read_trimmed("/etc/hostname").unwrap_or_else(|| "LinuxBox".to_string());
    let args = build_uxplay_args(&format!("{host} AirPlay"), pulse_socket_active(&cfg.user));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if spawn_as_user(&cfg.user, "uxplay", &refs) {
        Ok(())
    } else {
        Err("failed to launch uxplay".to_string())
    }
}

pub fn stop_airplay() {
    stop_process("uxplay");
}

pub fn start_vnc(cfg: &RuntimeConfig) -> Result<String, String> {
    if find_in_path("x11vnc").is_none() {
        return Err("x11vnc package not installed".to_string());
    }
    if !xorg_display_active() {
        return Err("Switch to PCBox mode before starting VNC desktop share".to_string());
    }
    stop_process("x11vnc");
    let pin = generate_six_digits();
    let _ = atomic_write_file(VNC_PIN_FILE, format!("{pin}\n").as_bytes(), 0o600);
    let ok_pw = Command::new("x11vnc")
        .args(["-storepasswd", &pin, VNC_PASS_FILE])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok_pw {
        return Err("failed to generate x11vnc password file".to_string());
    }
    chown_home_owner(Path::new(VNC_PASS_FILE), Path::new(&format!("/home/{}", cfg.user)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(VNC_PASS_FILE, fs::Permissions::from_mode(0o600));
    }
    let args = build_x11vnc_args(":0", cfg.vnc_port, VNC_PASS_FILE);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if !spawn_as_user(&cfg.user, "x11vnc", &refs) {
        return Err("failed to spawn x11vnc".to_string());
    }
    ensure_avahi_services(cfg, true);
    Ok(pin)
}

pub fn stop_vnc(cfg: &RuntimeConfig) {
    stop_process("x11vnc");
    let _ = fs::remove_file(VNC_PASS_FILE);
    let _ = fs::remove_file(VNC_PIN_FILE);
    ensure_avahi_services(cfg, false);
}

fn run_adb_cmd(args: &[&str], err_prefix: &str) -> Result<String, String> {
    if find_in_path("adb").is_none() {
        return Err("android-tools-adb not installed".to_string());
    }
    let out = Command::new("adb")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{err_prefix}: {e}"))?;
    let txt = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let clean = txt.trim().to_string();
    if out.status.success() && !clean.to_ascii_lowercase().contains("cannot connect") {
        Ok(clean)
    } else {
        Err(clean)
    }
}

pub fn adb_pair(addr_raw: &str, code_raw: &str) -> Result<String, String> {
    let (host, port) = validate_host_port(addr_raw).map_err(str::to_string)?;
    let code = validate_six_digit_code(code_raw).map_err(str::to_string)?;
    run_adb_cmd(&["pair", &format!("{host}:{port}"), &code], "adb pair failed")
}

pub fn adb_connect(addr_raw: &str) -> Result<String, String> {
    let (host, port) = validate_host_port(addr_raw).map_err(str::to_string)?;
    run_adb_cmd(&["connect", &format!("{host}:{port}")], "adb connect failed")
}

pub fn start_scrcpy(cfg: &RuntimeConfig, serial_raw: &str) -> Result<(), String> {
    if find_in_path("scrcpy").is_none() {
        return Err("scrcpy package not installed".to_string());
    }
    if !xorg_display_active() {
        return Err("Switch to PCBox mode before launching scrcpy mirroring".to_string());
    }
    let (host, port) = validate_host_port(serial_raw).map_err(str::to_string)?;
    stop_process("scrcpy");
    let args = build_scrcpy_args(&format!("{host}:{port}"));
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if spawn_as_user(&cfg.user, "scrcpy", &refs) {
        Ok(())
    } else {
        Err("failed to spawn scrcpy".to_string())
    }
}

pub fn stop_scrcpy() {
    stop_process("scrcpy");
}

fn stop_process(comm: &str) {
    let _ = Command::new("pkill").args(["-TERM", "-x", comm]).status();
}

fn generate_six_digits() -> String {
    let hex = random_hex_16_bytes();
    let num = u32::from_str_radix(&hex[..8], 16).unwrap_or(123_456);
    format!("{:06}", num % 1_000_000)
}

fn write_qr_png_cmd(cfg: &RuntimeConfig, token: &str, out_path: &str, use_pair: bool) -> i32 {
    let lan_ip = detect_lan_ip();
    let hub_url = build_hub_lan_url(&lan_ip, cfg.web_hub_port);
    let host = if lan_ip.is_empty() { "linuxbox.local" } else { lan_ip.as_str() };
    let pair_uri = build_companion_pair_uri(
        host, cfg.web_hub_port, cfg.input_udp_port, cfg.adb_tcp_port, cfg.vnc_port, cfg.kodi_rpc_port, token,
    );
    let payload = if use_pair { &pair_uri } else { &hub_url };
    match render_qr_png(payload, 6, 4).and_then(|bytes| atomic_write_file(out_path, &bytes, 0o644).map_err(|e| e.to_string())) {
        Ok(()) => { println!("{}", json!({"ok": true, "path": out_path, "url": hub_url, "pair_uri": pair_uri})); 0 }
        Err(e) => { println!("{}", json!({"ok": false, "error": e})); 1 }
    }
}

fn print_cmd_res(res: Result<String, String>) -> i32 {
    match res {
        Ok(msg) => { println!("{}", json!({"ok": true, "message": msg})); 0 }
        Err(e) => { println!("{}", json!({"ok": false, "error": e})); 1 }
    }
}

pub fn run_cli(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let sub = args.first().map_or("status", String::as_str);
    let rest = if args.len() > 1 { &args[1..] } else { &[] };
    let token = read_trimmed(&cfg.input_token_file).unwrap_or_default();
    match sub {
        "status" => { println!("{}", serde_json::to_string_pretty(&build_cast_status(cfg, &token)).unwrap_or_default()); 0 }
        "avahi-sync" => { ensure_avahi_services(cfg, process_running("x11vnc")); 0 }
        "airplay-start" => print_cmd_res(start_airplay(cfg).map(|()| "AirPlay receiver started".into())),
        "airplay-stop" => { stop_airplay(); println!("{}", json!({"ok": true})); 0 }
        "vnc-start" | "request-pin" => match start_vnc(cfg) {
            Ok(pin) => { println!("{}", json!({"ok": true, "pin": pin})); 0 }
            Err(e) => { println!("{}", json!({"ok": false, "error": e})); 1 }
        },
        "vnc-stop" => { stop_vnc(cfg); println!("{}", json!({"ok": true})); 0 }
        "adb-pair" => print_cmd_res(adb_pair(rest.first().map_or("", String::as_str), rest.get(1).map_or("", String::as_str))),
        "adb-connect" => print_cmd_res(adb_connect(rest.first().map_or("", String::as_str))),
        "scrcpy-start" => print_cmd_res(start_scrcpy(cfg, rest.first().map_or("", String::as_str)).map(|()| "scrcpy mirroring started".into())),
        "scrcpy-stop" => { stop_scrcpy(); println!("{}", json!({"ok": true})); 0 }
        "qr-png" => write_qr_png_cmd(cfg, &token, rest.first().filter(|s| !s.starts_with('-')).map_or("/tmp/linuxbox-ctrl-qr.png", String::as_str), rest.iter().any(|a| a == "--pair")),
        _ => {
            eprintln!("Usage: linuxbox-daemon cast-ctl <status|avahi-sync|airplay-start|airplay-stop|vnc-start|vnc-stop|request-pin|adb-pair|adb-connect|scrcpy-start|scrcpy-stop|qr-png>");
            2
        }
    }
}
