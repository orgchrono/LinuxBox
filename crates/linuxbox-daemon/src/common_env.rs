//! Environment, JSON constants, and board `SoC` detection helpers for `linuxbox-daemon`.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use crate::common_soc_core::{is_rk322x_family_str, json_str, json_u64};

pub const DEFAULT_WEB_HUB_PORT: u16 = 8080;
pub const DEFAULT_KODI_RPC_PORT: u16 = 8085;
pub const DEFAULT_ADB_TCP_PORT: u16 = 5555;
pub const DEFAULT_INPUT_UDP_PORT: u16 = 8086;
pub const DEFAULT_VNC_PORT: u16 = 5900;
pub const DEFAULT_KODI_EVENTSERVER_PORT: u16 = 9777;

pub(crate) struct ParsedNetCfg {
    pub(crate) web_hub_port: u16,
    pub(crate) kodi_rpc_host: String,
    pub(crate) kodi_rpc_port: u16,
    pub(crate) kodi_rpc_timeout_ms: u64,
    pub(crate) adb_tcp_port: u16,
    pub(crate) input_udp_port: u16,
    pub(crate) vnc_port: u16,
    pub(crate) kodi_eventserver_port: u16,
}

fn parse_u16_port(net: &Value, key: &str, def: u16) -> u16 {
    u16::try_from(json_u64(net, key, u64::from(def)))
        .ok()
        .filter(|&p| p > 0)
        .unwrap_or(def)
}

pub(crate) fn parse_network_cfg(
    env_map: &BTreeMap<String, String>,
    net: &Value,
    ir: &Value,
) -> ParsedNetCfg {
    let def_hub_port = parse_u16_port(net, "web_hub_port", DEFAULT_WEB_HUB_PORT);
    let web_hub_port = env_get(env_map, "LINUXBOX_WEB_HUB_PORT", "BTV_WEB_HUB_PORT")
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(def_hub_port);

    let kodi_rpc_host = json_str(net, "kodi_jsonrpc_host", "127.0.0.1");
    let kodi_rpc_port = parse_u16_port(net, "kodi_jsonrpc_port", DEFAULT_KODI_RPC_PORT);
    let kodi_rpc_timeout_ms = json_u64(ir, "kodi_jsonrpc_timeout_ms", 1500).max(300);
    let def_adb_port = parse_u16_port(net, "adb_tcp_port", DEFAULT_ADB_TCP_PORT);
    let adb_tcp_port = env_get(env_map, "LINUXBOX_ADB_TCP_PORT", "BTV_ADB_TCP_PORT")
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(def_adb_port);
    let input_udp_port = env_get(env_map, "LINUXBOX_INPUT_UDP_PORT", "BTV_INPUT_UDP_PORT")
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or_else(|| parse_u16_port(net, "input_udp_port", DEFAULT_INPUT_UDP_PORT));
    let vnc_port = parse_u16_port(net, "vnc_port", DEFAULT_VNC_PORT);
    let kodi_eventserver_port =
        parse_u16_port(net, "kodi_eventserver_port", DEFAULT_KODI_EVENTSERVER_PORT);
    ParsedNetCfg {
        web_hub_port,
        kodi_rpc_host,
        kodi_rpc_port,
        kodi_rpc_timeout_ms,
        adb_tcp_port,
        input_udp_port,
        vnc_port,
        kodi_eventserver_port,
    }
}

pub fn load_json_file(path: &str) -> Value {
    let Ok(txt) = fs::read_to_string(path) else {
        return Value::Null;
    };
    serde_json::from_str(&txt).unwrap_or(Value::Null)
}

pub fn parse_env_file(path: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Ok(txt) = fs::read_to_string(path) else {
        return map;
    };
    for raw in txt.lines() {
        let ln = raw.trim();
        if ln.is_empty() || ln.starts_with('#') {
            continue;
        }
        let Some((k, v)) = ln.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if !key.is_empty() {
            map.insert(key.to_string(), val.clone());
            if let Some(rest) = key.strip_prefix("BTV_") {
                map.entry(format!("LINUXBOX_{rest}")).or_insert(val);
            }
        }
    }
    map
}

pub(crate) fn env_get(map: &BTreeMap<String, String>, primary: &str, legacy: &str) -> Option<String> {
    std::env::var(primary)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| std::env::var(legacy).ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| map.get(primary).cloned().filter(|s| !s.is_empty()))
        .or_else(|| map.get(legacy).cloned().filter(|s| !s.is_empty()))
}

pub fn detect_board_soc(explicit: Option<&str>) -> String {
    if let Some(s) = explicit && !s.trim().is_empty() {
        return s.trim().to_string();
    }
    if let Ok(env_soc) = std::env::var("LINUXBOX_BOARD_SOC") && !env_soc.trim().is_empty() {
        return env_soc.trim().to_string();
    }
    for rt in ["/etc/linuxbox/runtime.env", "/etc/btv/runtime.env"] {
        let map = parse_env_file(rt);
        if let Some(v) = map.get("LINUXBOX_BOARD_SOC") && !v.trim().is_empty() {
            return v.trim().to_string();
        }
    }
    if let Ok(bytes) = fs::read("/proc/device-tree/compatible") {
        let joined: String = bytes
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        if !joined.trim().is_empty() {
            return joined;
        }
    }
    String::new()
}

pub fn is_rk322x_soc(explicit: Option<&str>) -> bool {
    let val = detect_board_soc(explicit);
    let constants = load_json_file("/etc/linuxbox/constants.json");
    is_rk322x_family_str(&val, Some(&constants))
}
