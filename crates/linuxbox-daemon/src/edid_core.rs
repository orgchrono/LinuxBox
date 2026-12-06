//! Pure FCIS EDID sink classification, Kodi screenmode/whitelist selection, and guisettings XML patching.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

pub const NATIVE_720P_SCREENMODE: &str = "0128000720060.00000pstd";
pub const NATIVE_1080P30_SCREENMODE: &str = "0192001080030.00000pstd";
pub const NATIVE_1080P_SCREENMODE: &str = "0192001080060.00000pstd";
pub const ALSA_HDMI_FALLBACK: &str = "ALSA:default|Default (HDMI 100c0000.i2s0-i2s-hifi i2s-hifi-0)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdidSinkInfo {
    pub mfg: String,
    pub monitor_name: String,
    pub max_dtd_pclk_khz: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrmConnector {
    pub connected: bool,
    pub modes: Vec<String>,
    pub edid: Vec<u8>,
}

pub fn parse_edid_sink(edid: &[u8]) -> EdidSinkInfo {
    let mut info = EdidSinkInfo {
        mfg: String::new(),
        monitor_name: String::new(),
        max_dtd_pclk_khz: 0,
    };
    if edid.len() < 128 {
        return info;
    }

    let mfg_raw = (u16::from(edid[8]) << 8) | u16::from(edid[9]);
    for shift in [10u8, 5, 0] {
        let code = ((mfg_raw >> shift) & 0x1F) as u8;
        if (1..=26).contains(&code) {
            info.mfg.push((code + 64) as char);
        } else {
            info.mfg.push('?');
        }
    }

    let mut max_pclk = 0u32;
    for off in [54usize, 72, 90, 108] {
        let blk = &edid[off..off + 18];
        if blk[0..3] == [0, 0, 0] && blk[3] == 0xFC {
            let raw_name = &blk[5..18];
            let end = raw_name.iter().position(|&b| b == b'\n').unwrap_or(raw_name.len());
            let name = String::from_utf8_lossy(&raw_name[..end])
                .trim_matches(|c: char| c == '\0' || c == ' ')
                .to_string();
            if !name.is_empty() {
                info.monitor_name = name;
            }
        } else if blk[0] != 0 || blk[1] != 0 {
            let pclk = (u32::from(blk[0]) | (u32::from(blk[1]) << 8)) * 10;
            max_pclk = max_pclk.max(pclk);
        }
    }

    if edid.len() >= 256 && edid[128] == 0x02 {
        let dtd_off = edid[130] as usize;
        if (4..=127).contains(&dtd_off) {
            let mut off = 128 + dtd_off;
            while off + 18 <= 256 {
                let blk = &edid[off..off + 18];
                if blk[0] == 0 && blk[1] == 0 {
                    break;
                }
                let pclk = (u32::from(blk[0]) | (u32::from(blk[1]) << 8)) * 10;
                max_pclk = max_pclk.max(pclk);
                off += 18;
            }
        }
    }

    info.max_dtd_pclk_khz = max_pclk;
    info
}

pub fn is_legacy_capture_sink(info: &EdidSinkInfo, max_pclk_khz: u32) -> bool {
    let mfg = info.mfg.to_ascii_uppercase();
    let name = info.monitor_name.to_ascii_uppercase();
    mfg == "HXA"
        || name.contains("BMD")
        || name.contains("BLACKMAGIC")
        || (max_pclk_khz > 0 && info.max_dtd_pclk_khz > 0 && info.max_dtd_pclk_khz <= max_pclk_khz)
}

fn prioritized_connectors(connectors: &[DrmConnector]) -> Vec<&DrmConnector> {
    let connected: Vec<&DrmConnector> = connectors.iter().filter(|c| c.connected).collect();
    if connected.is_empty() {
        connectors.iter().collect()
    } else {
        connected
    }
}

pub fn select_kodi_screenmode(
    connectors: &[DrmConnector],
    mode_override: &str,
    max_pclk_khz: u32,
) -> Option<&'static str> {
    match mode_override.trim().to_ascii_lowercase().as_str() {
        "720p" | "720p60" | "obs" | "obs720p" => return Some(NATIVE_720P_SCREENMODE),
        "1080p30" | "obs1080p30" => return Some(NATIVE_1080P30_SCREENMODE),
        "1080p" | "1080p60" | "tv" | "tv1080p" | "4k" | "tv4k" | "2160p" => {
            return Some(NATIVE_1080P_SCREENMODE);
        }
        _ => {}
    }

    for conn in prioritized_connectors(connectors) {
        if !conn.edid.is_empty() && is_legacy_capture_sink(&parse_edid_sink(&conn.edid), max_pclk_khz)
            && (conn.modes.is_empty() || conn.modes.iter().any(|m| m == "1280x720"))
        {
            return Some(NATIVE_720P_SCREENMODE);
        }
        if conn.modes.iter().any(|m| m == "1920x1080") {
            return Some(NATIVE_1080P_SCREENMODE);
        }
    }
    None
}

pub fn select_kodi_whitelist_and_refresh(
    connectors: &[DrmConnector],
    mode_override: &str,
    max_pclk_khz: u32,
) -> Option<(&'static str, String)> {
    let low = mode_override.trim().to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "720p" | "720p60" | "obs" | "obs720p" | "1080p30" | "obs1080p30"
    ) {
        return Some(("0", String::new()));
    }
    if matches!(low.as_str(), "4k" | "tv4k" | "2160p") {
        return Some((
            "2",
            "0384002160060.00000pstd,0384002160030.00000pstd,0384002160024.00000pstd,0192001080060.00000pstd,0192001080024.00000pstd,0128000720060.00000pstd".to_string(),
        ));
    }

    for conn in prioritized_connectors(connectors) {
        if !conn.edid.is_empty() && is_legacy_capture_sink(&parse_edid_sink(&conn.edid), max_pclk_khz) {
            return Some(("0", String::new()));
        }
        if !conn.modes.is_empty() {
            let mut wl: Vec<&str> = Vec::new();
            if conn.modes.iter().any(|m| m == "3840x2160") {
                wl.extend([
                    "0384002160060.00000pstd",
                    "0384002160030.00000pstd",
                    "0384002160024.00000pstd",
                ]);
            }
            if conn.modes.iter().any(|m| m == "1920x1080") {
                wl.extend(["0192001080060.00000pstd", "0192001080024.00000pstd"]);
            }
            if conn.modes.iter().any(|m| m == "1280x720") {
                wl.push("0128000720060.00000pstd");
            }
            if !wl.is_empty() {
                return Some(("2", wl.join(",")));
            }
        }
    }
    None
}

pub fn kodi_filecache_memory_step(cache_mb: u32) -> u32 {
    let steps = [16u32, 20, 24, 32, 48, 64, 96, 128];
    let clamped = cache_mb.clamp(16, 128);
    steps.into_iter().find(|&s| clamped <= s).unwrap_or(128)
}

fn extract_setting_id(open_tag: &str) -> Option<&str> {
    let idx = open_tag.find("id=\"")?;
    let rest = &open_tag[idx + 4..];
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn xml_escape(val: &str) -> String {
    val.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn patch_guisettings_xml(
    xml: &str,
    desired: &BTreeMap<String, String>,
    ensure_present: &[&str],
    target_screenmode: Option<&str>,
    alsa_default_prefix: &str,
) -> (String, bool) {
    let mut out = String::with_capacity(xml.len() + 256);
    let mut seen = BTreeSet::new();
    let mut changed = false;

    for raw_line in xml.lines() {
        let trimmed = raw_line.trim();
        let mut new_line: Option<String> = None;

        if trimmed.starts_with("<setting ")
            && let Some(sid) = extract_setting_id(trimmed)
        {
            seen.insert(sid.to_string());
            let indent = &raw_line[..raw_line.len() - raw_line.trim_start().len()];
            let is_default_true = trimmed.contains("default=\"true\"");

            if sid == "audiooutput.audiodevice"
                && let Some(want) = desired.get(sid)
            {
                let cur = extract_inner_text(trimmed);
                let already = (want == alsa_default_prefix
                    && cur.starts_with("ALSA:default|Default (HDMI"))
                    || cur == want;
                if !already || is_default_true {
                    let keep = if already { cur.to_string() } else { want.clone() };
                    new_line = Some(format!(
                        "{indent}<setting id=\"{sid}\" default=\"false\">{}</setting>",
                        xml_escape(&keep)
                    ));
                    changed = true;
                }
            } else if sid == "videoscreen.screenmode" {
                let cur = extract_inner_text(trimmed);
                let auto_managed = cur == "DESKTOP"
                    || cur.starts_with("0128000720")
                    || cur.starts_with("0192001080");
                if let Some(target) = target_screenmode
                    && auto_managed
                    && (cur != target || is_default_true)
                {
                    new_line = Some(format!(
                        "{indent}<setting id=\"{sid}\" default=\"false\">{target}</setting>"
                    ));
                    changed = true;
                }
            } else if let Some(want) = desired.get(sid) {
                let cur = extract_inner_text(trimmed);
                if cur != want || is_default_true {
                    new_line = Some(format!(
                        "{indent}<setting id=\"{sid}\" default=\"false\">{}</setting>",
                        xml_escape(want)
                    ));
                    changed = true;
                }
            } else if sid == "videoscreen.limitguisize" && extract_inner_text(trimmed) == "720" {
                new_line = Some(format!(
                    "{indent}<setting id=\"{sid}\" default=\"true\">0</setting>"
                ));
                changed = true;
            }
        }

        if trimmed == "</settings>" && seen.len() >= 5 {
            for &sid in ensure_present {
                if !seen.contains(sid)
                    && let Some(want) = desired.get(sid)
                {
                    use std::fmt::Write;
                    let _ = writeln!(
                        out,
                        "    <setting id=\"{sid}\" default=\"false\">{}</setting>",
                        xml_escape(want)
                    );
                    changed = true;
                }
            }
        }

        out.push_str(new_line.as_deref().unwrap_or(raw_line));
        out.push('\n');
    }

    (out, changed)
}

fn extract_inner_text(tag_line: &str) -> &str {
    if tag_line.ends_with("/>") {
        return "";
    }
    let Some(gt) = tag_line.find('>') else {
        return "";
    };
    let rest = &tag_line[gt + 1..];
    let Some(end) = rest.find("</setting>") else {
        return "";
    };
    &rest[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_edid(mfg_letters: [u8; 3], name: &str, pclk_khz: u32) -> Vec<u8> {
        let mut edid = vec![0u8; 128];
        let c1 = u16::from(mfg_letters[0] - b'A' + 1) & 0x1F;
        let c2 = u16::from(mfg_letters[1] - b'A' + 1) & 0x1F;
        let c3 = u16::from(mfg_letters[2] - b'A' + 1) & 0x1F;
        let mfg = (c1 << 10) | (c2 << 5) | c3;
        edid[8] = (mfg >> 8) as u8;
        edid[9] = (mfg & 0xFF) as u8;

        let raw_clk = u16::try_from(pclk_khz / 10).unwrap_or(u16::MAX);
        edid[54] = (raw_clk & 0xFF) as u8;
        edid[55] = (raw_clk >> 8) as u8;

        edid[72..76].copy_from_slice(&[0, 0, 0, 0xFC]);
        let bytes = name.as_bytes();
        let take = bytes.len().min(13);
        edid[77..77 + take].copy_from_slice(&bytes[..take]);
        edid
    }

    #[test]
    fn bmd_capture_card_locks_720p60_and_clears_whitelist() {
        let conn = DrmConnector {
            connected: true,
            modes: vec!["1920x1080".into(), "1280x720".into()],
            edid: synthetic_edid(*b"HXA", "BMD HDMI", 74250),
        };
        let info = parse_edid_sink(&conn.edid);
        assert_eq!(info.mfg, "HXA");
        assert!(is_legacy_capture_sink(&info, 75000));
        assert_eq!(
            select_kodi_screenmode(std::slice::from_ref(&conn), "auto", 75000),
            Some(NATIVE_720P_SCREENMODE)
        );
        assert_eq!(
            select_kodi_whitelist_and_refresh(&[conn], "auto", 75000),
            Some(("0", String::new()))
        );
    }

    #[test]
    fn tv_4k_enables_1080p60_ui_and_4k_whitelist() {
        let conn = DrmConnector {
            connected: true,
            modes: vec!["3840x2160".into(), "1920x1080".into(), "1280x720".into()],
            edid: synthetic_edid(*b"SAM", "SAMSUNG", 594_000),
        };
        assert_eq!(
            select_kodi_screenmode(std::slice::from_ref(&conn), "auto", 75000),
            Some(NATIVE_1080P_SCREENMODE)
        );
        let wl = select_kodi_whitelist_and_refresh(&[conn], "auto", 75000).unwrap();
        assert_eq!(wl.0, "2");
        assert!(wl.1.contains("0384002160060.00000pstd"));
        assert_eq!(select_kodi_screenmode(&[], "4k", 75000), Some(NATIVE_1080P_SCREENMODE));
        assert!(select_kodi_whitelist_and_refresh(&[], "4k", 75000).unwrap().1.contains("0384002160060.00000pstd"));
    }

    #[test]
    fn patch_guisettings_centers_subtitles_and_updates_screenmode() {
        let sample = "\
<settings version=\"2\">
    <setting id=\"a\" default=\"true\">1</setting>
    <setting id=\"b\" default=\"true\">1</setting>
    <setting id=\"c\" default=\"true\">1</setting>
    <setting id=\"d\" default=\"true\">1</setting>
    <setting id=\"e\" default=\"true\">1</setting>
    <setting id=\"videoscreen.screenmode\" default=\"true\">DESKTOP</setting>
    <setting id=\"subtitles.captionsalign\" default=\"true\">0</setting>
</settings>\n";
        let mut desired = BTreeMap::new();
        desired.insert("subtitles.captionsalign".into(), "1".into());
        desired.insert("subtitles.overridestyles".into(), "1".into());
        let (patched, changed) = patch_guisettings_xml(
            sample,
            &desired,
            &["subtitles.captionsalign", "subtitles.overridestyles"],
            Some(NATIVE_1080P_SCREENMODE),
            ALSA_HDMI_FALLBACK,
        );
        assert!(changed);
        assert!(patched.contains(NATIVE_1080P_SCREENMODE));
        assert!(patched.contains("<setting id=\"subtitles.captionsalign\" default=\"false\">1</setting>"));
        assert!(patched.contains("<setting id=\"subtitles.overridestyles\" default=\"false\">1</setting>"));
    }
}
