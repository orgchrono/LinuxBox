#![forbid(unsafe_code)]
//! Pure FCIS validators, CLI arg builders, and Avahi mDNS XML helpers for screen mirroring.

use crate::linuxtv_xml_core::xml_escape;

pub fn validate_host_port(raw: &str) -> Result<(String, u16), &'static str> {
    let trimmed = raw.trim();
    let (host, port_str) = trimmed.rsplit_once(':').ok_or("expected host:port")?;
    let host_clean = host.trim();
    if host_clean.is_empty()
        || host_clean.len() > 128
        || !host_clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    {
        return Err("invalid host");
    }
    let port = port_str
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&p| p > 0)
        .ok_or("invalid port")?;
    Ok((host_clean.to_string(), port))
}

pub fn validate_six_digit_code(raw: &str) -> Result<String, &'static str> {
    let clean: String = raw.chars().filter(|c| !c.is_ascii_whitespace() && *c != '-').collect();
    if clean.len() == 6 && clean.bytes().all(|b| b.is_ascii_digit()) {
        Ok(clean)
    } else {
        Err("expected 6-digit pairing code")
    }
}

#[must_use]
pub fn build_uxplay_args(display_name: &str, use_pulse: bool) -> Vec<String> {
    let name = if display_name.trim().is_empty() { "LinuxBox" } else { display_name.trim() };
    vec![
        "-n".to_string(),
        name.to_string(),
        "-nh".to_string(),
        "-avdec".to_string(),
        "-fps".to_string(),
        "30".to_string(),
        "-s".to_string(),
        "1280x720".to_string(),
        "-as".to_string(),
        if use_pulse { "pulsesink" } else { "alsasink" }.to_string(),
        "-vs".to_string(),
        "autovideosink".to_string(),
    ]
}

#[must_use]
pub fn build_x11vnc_args(display: &str, port: u16, passwd_file: &str) -> Vec<String> {
    vec![
        "-display".to_string(),
        display.to_string(),
        "-rfbport".to_string(),
        port.to_string(),
        "-rfbauth".to_string(),
        passwd_file.to_string(),
        "-forever".to_string(),
        "-shared".to_string(),
        "-noxdamage".to_string(),
        "-ncache".to_string(),
        "0".to_string(),
        "-defer".to_string(),
        "20".to_string(),
        "-bg".to_string(),
        "-o".to_string(),
        "/tmp/linuxbox-x11vnc.log".to_string(),
    ]
}

#[must_use]
pub fn build_scrcpy_args(serial: &str) -> Vec<String> {
    vec![
        "-s".to_string(),
        serial.trim().to_string(),
        "-f".to_string(),
        "--max-size=1280".to_string(),
        "--max-fps=30".to_string(),
        "--video-bit-rate=4M".to_string(),
        "--no-audio".to_string(),
    ]
}

pub type AvahiServiceEntry<'a> = (&'a str, u16, &'a [(&'a str, &'a str)]);

#[must_use]
pub fn render_avahi_service_xml(
    group_name: &str,
    services: &[AvahiServiceEntry<'_>],
) -> String {
    use std::fmt::Write;
    let mut out = format!(
        "<?xml version=\"1.0\" standalone='no'?>\n\
         <!DOCTYPE service-group SYSTEM \"avahi-service.dtd\">\n\
         <service-group>\n\
         \x20\x20<name replace-wildcards=\"yes\">{}</name>\n",
        xml_escape(group_name)
    );
    for &(svc_type, port, txt_records) in services {
        let _ = writeln!(out, "  <service>");
        let _ = writeln!(out, "    <type>{}</type>", xml_escape(svc_type));
        let _ = writeln!(out, "    <port>{port}</port>");
        for &(k, v) in txt_records {
            let _ = writeln!(out, "    <txt-record>{}={}</txt-record>", xml_escape(k), xml_escape(v));
        }
        let _ = writeln!(out, "  </service>");
    }
    out.push_str("</service-group>\n");
    out
}

#[must_use]
pub fn parse_adb_devices_output(raw: &str, self_adb_port: u16) -> Vec<(String, String)> {
    let self_emu = format!("emulator-{}", self_adb_port.saturating_sub(1));
    let self_v4 = format!("127.0.0.1:{self_adb_port}");
    let self_host = format!("localhost:{self_adb_port}");
    let self_v6 = format!("[::1]:{self_adb_port}");
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("List of devices") && !l.starts_with('*'))
        .filter_map(|line| {
            let mut it = line.split_whitespace();
            let serial = it.next()?;
            let state = it.next()?;
            if serial == self_emu || serial == self_v4 || serial == self_host || serial == self_v6 {
                return None;
            }
            Some((serial.to_string(), state.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_hosts_codes_builds_args_and_renders_avahi_xml() {
        assert_eq!(validate_host_port("192.168.100.55:37421"), Ok(("192.168.100.55".into(), 37421)));
        assert!(validate_host_port("bad host;rm:5555").is_err());
        assert_eq!(validate_six_digit_code("123-456"), Ok("123456".into()));
        assert!(validate_six_digit_code("12ab").is_err());

        let ux = build_uxplay_args("LivingRoom", true);
        assert!(ux.contains(&"pulsesink".to_string()));
        let vnc = build_x11vnc_args(":0", 5900, "/run/linuxbox-vnc.pass");
        assert!(vnc.contains(&"-rfbport".to_string()) && vnc.contains(&"5900".to_string()));
        assert!(build_scrcpy_args("192.168.1.9:5555").contains(&"--no-audio".to_string()));

        let xml = render_avahi_service_xml("%h", &[("_http._tcp", 8080, &[("path", "/")])]);
        assert!(xml.contains("<type>_http._tcp</type>") && xml.contains("<txt-record>path=/</txt-record>"));
        let devs = parse_adb_devices_output(
            "List of devices attached\nemulator-6000\tdevice\n127.0.0.1:6001\tdevice\n10.0.0.8:5555\tdevice\n",
            6001,
        );
        assert_eq!(devs, vec![("10.0.0.8:5555".into(), "device".into())]);
    }
}
