#![forbid(unsafe_code)]
//! Pure FCIS `nmcli` parsers, validation, and `NetworkManager` keyfile rendering for Wi-Fi.

use std::collections::BTreeMap;

use serde_json::{Value, json};

/// Parsed Wi-Fi access point reported by `nmcli -t device wifi list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WifiNetwork {
    pub in_use: bool,
    pub ssid: String,
    pub bssid: String,
    pub signal: u8,
    pub security: String,
    pub open: bool,
    pub freq: String,
}

impl WifiNetwork {
    /// Serializes this access point into JSON without `serde` derive proc-macros.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "in_use": self.in_use,
            "ssid": self.ssid,
            "bssid": self.bssid,
            "signal": self.signal,
            "security": self.security,
            "open": self.open,
            "freq": self.freq,
        })
    }
}

/// Summary of active Ethernet and Wi-Fi devices reported by `nmcli device status`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WifiDeviceState {
    pub wifi_hw_present: bool,
    pub wifi_device: String,
    pub wifi_state: String,
    pub active_ssid: String,
    pub ethernet_connected: bool,
    pub ethernet_device: String,
}

/// Complete JSON status payload exposed by `wifi-ctl` and `/api/wifi`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct WifiStatus {
    pub radio_enabled: bool,
    pub wifi_hw_present: bool,
    pub wifi_device: String,
    pub wifi_state: String,
    pub active_ssid: String,
    pub wifi_ip: String,
    pub ethernet_connected: bool,
    pub ethernet_device: String,
    pub ethernet_ip: String,
    pub board_wifi_chip: String,
    pub driver_blacklisted: bool,
    pub hint_code: &'static str,
    pub saved_profiles: Vec<String>,
    pub networks: Vec<WifiNetwork>,
}

impl WifiStatus {
    /// Serializes the full Wi-Fi status payload into a JSON `Value`.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let nets: Vec<Value> = self.networks.iter().map(WifiNetwork::to_json).collect();
        json!({
            "radio_enabled": self.radio_enabled,
            "wifi_hw_present": self.wifi_hw_present,
            "wifi_device": self.wifi_device,
            "wifi_state": self.wifi_state,
            "active_ssid": self.active_ssid,
            "wifi_ip": self.wifi_ip,
            "ethernet_connected": self.ethernet_connected,
            "ethernet_device": self.ethernet_device,
            "ethernet_ip": self.ethernet_ip,
            "board_wifi_chip": self.board_wifi_chip,
            "driver_blacklisted": self.driver_blacklisted,
            "hint_code": self.hint_code,
            "saved_profiles": self.saved_profiles,
            "networks": nets,
        })
    }
}

/// Splits a colon-delimited `nmcli -t` line while unescaping `\:` and `\\`.
#[must_use]
pub fn split_nmcli_terse_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(esc) = chars.next() {
                cur.push(esc);
            }
            continue;
        }
        if ch == ':' {
            fields.push(std::mem::take(&mut cur));
            continue;
        }
        cur.push(ch);
    }
    fields.push(cur);
    fields
}

fn terse_rows(raw: &str, min_cols: usize) -> impl Iterator<Item = Vec<String>> + '_ {
    raw.lines()
        .map(|line| line.trim_end_matches(&['\r', '\n'][..]))
        .filter(|trimmed| !trimmed.is_empty())
        .map(split_nmcli_terse_line)
        .filter(move |parts| parts.len() >= min_cols)
}

/// Parses `nmcli -t -f IN-USE,SSID,BSSID,SIGNAL,SECURITY,FREQ device wifi list`.
#[must_use]
pub fn parse_nmcli_wifi_list(raw: &str) -> Vec<WifiNetwork> {
    let mut dedup: BTreeMap<String, WifiNetwork> = BTreeMap::new();
    for parts in terse_rows(raw, 5) {
        let in_use = parts[0].trim() == "*";
        let ssid = parts[1].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let bssid = parts[2].trim().to_string();
        let signal = parts[3].trim().parse::<u8>().unwrap_or(0).min(100);
        let security_raw = parts[4].trim();
        let open = security_raw.is_empty() || security_raw == "--";
        let security = if open { String::new() } else { security_raw.to_string() };
        let freq = parts.get(5).map_or("", String::as_str).trim().to_string();
        let candidate = WifiNetwork {
            in_use,
            ssid: ssid.clone(),
            bssid,
            signal,
            security,
            open,
            freq,
        };
        let replace = match dedup.get(&ssid) {
            None => true,
            Some(prev) => (candidate.in_use && !prev.in_use) || (candidate.in_use == prev.in_use && candidate.signal > prev.signal),
        };
        if replace {
            dedup.insert(ssid, candidate);
        }
    }
    let mut out: Vec<WifiNetwork> = dedup.into_values().collect();
    out.sort_by(|a, b| {
        b.in_use
            .cmp(&a.in_use)
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });
    out
}

/// Parses `nmcli -t -f DEVICE,TYPE,STATE,CONNECTION device status`.
#[must_use]
pub fn parse_nmcli_devices(raw: &str) -> WifiDeviceState {
    let mut st = WifiDeviceState::default();
    for parts in terse_rows(raw, 4) {
        let dev = parts[0].trim();
        let kind = parts[1].trim();
        let state = parts[2].trim();
        let conn = parts[3].trim();
        if kind == "wifi" && !st.wifi_hw_present {
            st.wifi_hw_present = true;
            st.wifi_device = dev.to_string();
            st.wifi_state = state.to_string();
            if state == "connected" && conn != "--" && !conn.is_empty() {
                st.active_ssid = conn.to_string();
            }
        } else if kind == "ethernet" && !st.ethernet_connected {
            if st.ethernet_device.is_empty() {
                st.ethernet_device = dev.to_string();
            }
            if state == "connected" {
                st.ethernet_connected = true;
                st.ethernet_device = dev.to_string();
            }
        }
    }
    st
}

/// Parses `nmcli -t -f NAME,TYPE connection show` keeping `802-11-wireless` profile names.
#[must_use]
pub fn parse_nmcli_saved_wifi(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for parts in terse_rows(raw, 2) {
        if parts[1].trim() == "802-11-wireless" {
            let name = parts[0].trim();
            if !name.is_empty() && !out.iter().any(|x| x == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// Validates an SSID and optional WPA/WPA2 passphrase before writing `NetworkManager` config.
pub fn validate_wifi_credentials(ssid: &str, password: &str, open: bool) -> Result<(), String> {
    if ssid.is_empty() || ssid.len() > 32 {
        return Err("SSID must be between 1 and 32 UTF-8 bytes".into());
    }
    if ssid.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
        return Err("SSID contains forbidden control characters".into());
    }
    if !open {
        let plen = password.chars().count();
        if !(8..=63).contains(&plen) {
            return Err("Wi-Fi passphrase must be 8 to 63 characters".into());
        }
        if password.bytes().any(|b| matches!(b, b'\r' | b'\n' | b'\0')) {
            return Err("Wi-Fi passphrase contains forbidden control characters".into());
        }
    }
    Ok(())
}

/// Builds a deterministic safe `linuxbox-wifi-<slug>` filename/ID from an SSID.
#[must_use]
pub fn slugify_connection_id(ssid: &str) -> String {
    let slug: String = ssid
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "linuxbox-wifi-net".to_string()
    } else {
        let cut: String = trimmed.chars().take(40).collect();
        format!("linuxbox-wifi-{}", cut.trim_end_matches('-'))
    }
}

/// Renders an INI `NetworkManager` keyfile cleanly without passing secrets on command argv.
#[must_use]
pub fn uuid_v5_like(conn_id: &str) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0xaf63_bd4c_8601_b7df;
    for &b in conn_id.as_bytes() {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0100_0000_01b3) ^ u64::from(b.wrapping_add(17));
    }
    let b1 = h1.to_be_bytes();
    let b2 = h2.to_be_bytes();
    let mut raw = [0u8; 16];
    raw[..8].copy_from_slice(&b1);
    raw[8..].copy_from_slice(&b2);
    raw[6] = (raw[6] & 0x0f) | 0x40;
    raw[8] = (raw[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        raw[8], raw[9], raw[10], raw[11], raw[12], raw[13], raw[14], raw[15],
    )
}

/// Returns existing saved Wi-Fi connection profile names that match `ssid` or `conn_id`.
#[must_use]
pub fn matching_wifi_profiles(raw_nmcli: &str, ssid: &str, conn_id: &str) -> Vec<String> {
    parse_nmcli_saved_wifi(raw_nmcli)
        .into_iter()
        .filter(|name| {
            name == conn_id
                || name == ssid
                || name
                    .strip_prefix(ssid)
                    .is_some_and(|rest| {
                        let t = rest.trim_start();
                        !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())
                    })
        })
        .collect()
}

/// Classifies `nmcli` Wi-Fi activation failures into clear English diagnostics.
#[must_use]
pub fn classify_nmcli_wifi_error(stdout: &str, stderr: &str) -> String {
    let combined = format!("{stderr}\n{stdout}").to_ascii_lowercase();
    if combined.contains("secrets were required")
        || combined.contains("no secrets")
        || combined.contains("802-11-wireless-security")
        || combined.contains("wrong password")
        || combined.contains("invalid key")
        || combined.contains("4-way handshake")
        || combined.contains("pre-shared key")
        || combined.contains("bad password")
    {
        return "Authentication failed: incorrect Wi-Fi password".into();
    }
    if combined.contains("no network with ssid") || combined.contains("network could not be found") {
        return "Wi-Fi network not found (out of range or 5 GHz only)".into();
    }
    if combined.contains("timed out") || combined.contains("timeout") {
        return "Wi-Fi connection timed out (check password or router signal)".into();
    }
    let msg = stderr.trim();
    if !msg.is_empty() {
        msg.to_string()
    } else if !stdout.trim().is_empty() {
        stdout.trim().to_string()
    } else {
        "Failed to connect to Wi-Fi network".into()
    }
}

/// Renders an INI `NetworkManager` keyfile cleanly without passing secrets on command argv.
#[must_use]
pub fn render_nmconnection_keyfile(conn_id: &str, ssid: &str, password: &str, open: bool) -> String {
    let uuid = uuid_v5_like(conn_id);
    let sec = if open {
        String::new()
    } else {
        format!("\n[wifi-security]\nauth-alg=open\nkey-mgmt=wpa-psk\npmf=1\npsk-flags=0\npsk={password}\n")
    };
    format!(
        "[connection]\nid={conn_id}\nuuid={uuid}\ntype=wifi\nautoconnect=true\nautoconnect-priority=10\n\n[wifi]\nmode=infrastructure\nssid={ssid}\ncloned-mac-address=permanent\npowersave=2\n{sec}\n[ipv4]\nmethod=auto\n\n[ipv6]\naddr-gen-mode=stable-privacy\nmethod=auto\n"
    )
}

/// Derives canonical diagnostic hint code from live adapter presence and board SSOT config.
#[must_use]
pub fn build_wifi_hint(wifi_hw_present: bool, _board_wifi_chip: &str, driver_blacklisted: bool) -> &'static str {
    if wifi_hw_present {
        "ready"
    } else if driver_blacklisted {
        "ssv6051_kernel_unsupported"
    } else {
        "no_adapter"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_terse_nmcli_wifi_devices_and_renders_keyfile() {
        let devs = "eth0:ethernet:connected:linuxbox-eth0\nwlan0:wifi:disconnected:--\nlo:loopback:connected (externally):lo\n";
        let st = parse_nmcli_devices(devs);
        assert!(st.wifi_hw_present);
        assert_eq!(st.wifi_device, "wlan0");
        assert!(st.ethernet_connected);

        let scan = "*:Home\\:5G:AA\\:BB\\:CC:82:WPA2:5180 MHz\n :Home\\:5G:AA\\:BB\\:DD:45:WPA2:2412 MHz\n :GuestNet:11\\:22:60:--:2437 MHz\n";
        let nets = parse_nmcli_wifi_list(scan);
        assert_eq!(nets.len(), 2);
        assert_eq!(nets[0].ssid, "Home:5G");
        assert!(nets[0].in_use);
        assert_eq!(nets[0].signal, 82);
        assert!(nets[1].open);

        assert_eq!(parse_nmcli_saved_wifi("Home\\:5G:802-11-wireless\nlinuxbox-eth0:802-3-ethernet\n"), vec!["Home:5G"]);
        assert!(validate_wifi_credentials("Casa", "1234567", false).is_err());
        assert!(validate_wifi_credentials("Casa", "12345678", false).is_ok());
        assert!(validate_wifi_credentials("Guest", "", true).is_ok());
        let id = slugify_connection_id("Home:5G");
        let kf = render_nmconnection_keyfile(&id, "Home:5G", "supersecret1", false);
        assert!(kf.contains("uuid=") && kf.contains("autoconnect-priority=10\n"));
        assert!(kf.contains("ssid=Home:5G\n") && kf.contains("cloned-mac-address=permanent\n"));
        assert!(kf.contains("powersave=2\n") && kf.contains("pmf=1\n"));
        assert!(kf.contains("psk-flags=0\n") && kf.contains("psk=supersecret1\n"));
        assert_eq!(
            matching_wifi_profiles("Home\\:5G:802-11-wireless\nHome\\:5G 1:802-11-wireless\nOther:802-11-wireless\n", "Home:5G", &id),
            vec!["Home:5G", "Home:5G 1"]
        );
        assert!(classify_nmcli_wifi_error("", "Error: Connection activation failed: Secrets were required, but not provided.").contains("incorrect Wi-Fi password"));
        assert!(classify_nmcli_wifi_error("", "Error: No network with SSID 'X' found.").contains("not found"));
        assert!(classify_nmcli_wifi_error("", "Error: Timeout 25 sec expired.").contains("timed out"));
        assert_eq!(build_wifi_hint(false, "ssv6051p", true), "ssv6051_kernel_unsupported");
        assert_eq!(build_wifi_hint(false, "ssv6051p", false), "no_adapter");
        assert_eq!(build_wifi_hint(true, "ssv6051p", true), "ready");
    }
}
