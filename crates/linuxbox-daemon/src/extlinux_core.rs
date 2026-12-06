//! Pure FCIS parser and synchronizer for extlinux.conf LinuxTV/PCBox/Recovery boot menus.
#![forbid(unsafe_code)]

#[derive(Default)]
struct LegacyEntry {
    kernel: String,
    fdt: String,
    initrd: String,
    append: String,
}

fn split_append_prefix(line: &str) -> Option<(&str, &str)> {
    let trimmed_start = line.trim_start();
    let lead_len = line.len() - trimmed_start.len();
    let mut chars = trimmed_start.char_indices();
    let mut end_kw = 0usize;
    for (idx, ch) in &mut chars {
        if ch.is_ascii_whitespace() {
            end_kw = idx;
            break;
        }
        end_kw = idx + ch.len_utf8();
    }
    let kw = &trimmed_start[..end_kw];
    if !kw.eq_ignore_ascii_case("append") {
        return None;
    }
    let after_kw = &trimmed_start[end_kw..];
    let ws_len = after_kw.len() - after_kw.trim_start().len();
    if ws_len == 0 {
        return None;
    }
    let prefix_end = lead_len + end_kw + ws_len;
    Some((&line[..prefix_end], line[prefix_end..].trim()))
}

fn is_cma_token(tok: &str) -> bool {
    let Some(rest) = tok.strip_prefix("cma=") else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    let core = rest.strip_suffix(['M', 'G', 'm', 'g']).unwrap_or(rest);
    !core.is_empty() && core.bytes().all(|b| b.is_ascii_digit())
}

pub fn set_cma_in_append(line: &str, cma_mb: u32) -> String {
    let Some((prefix, rest)) = split_append_prefix(line) else {
        return line.to_string();
    };
    let cma_tok = format!("cma={cma_mb}M");
    let mut replaced = false;
    let mut out_tokens = Vec::new();
    for tok in rest.split_whitespace() {
        if is_cma_token(tok) {
            if !replaced {
                out_tokens.push(cma_tok.clone());
                replaced = true;
            }
        } else {
            out_tokens.push(tok.to_string());
        }
    }
    if !replaced {
        let insert_idx = out_tokens
            .iter()
            .position(|t| t.starts_with("fbcon=") || t.starts_with("btv.mode=") || t.starts_with("linuxbox.mode="));
        if let Some(idx) = insert_idx {
            out_tokens.insert(idx, cma_tok);
        } else {
            out_tokens.push(cma_tok);
        }
    }
    format!("{prefix}{}", out_tokens.join(" "))
}

fn map_append_tokens<'a, F>(line: &'a str, map_tok: F) -> String
where
    F: FnMut(&'a str) -> Option<&'a str>,
{
    let Some((prefix, rest)) = split_append_prefix(line) else {
        return line.to_string();
    };
    let tokens: Vec<&str> = rest.split_whitespace().filter_map(map_tok).collect();
    format!("{prefix}{}", tokens.join(" "))
}

pub fn strip_boot_mode_in_append(line: &str) -> String {
    map_append_tokens(line, |tok| {
        (!tok.starts_with("btv.mode=") && !tok.starts_with("linuxbox.mode=")).then_some(tok)
    })
}

fn is_legacy_hdmi_720_token(tok: &str) -> bool {
    let lower = tok.to_ascii_lowercase();
    let Some(val) = lower.strip_prefix("video=hdmi-a-1:") else {
        return false;
    };
    if val == "e" {
        return true;
    }
    let Some(rest) = val.strip_prefix("1280x720") else {
        return false;
    };
    let rest = rest.strip_suffix('e').unwrap_or(rest);
    if rest.is_empty() {
        return true;
    }
    rest.strip_prefix('@')
        .is_some_and(|hz| !hz.is_empty() && hz.bytes().all(|b| b.is_ascii_digit()))
}

pub fn normalize_hdmi_mode_in_append(line: &str) -> String {
    map_append_tokens(line, |tok| {
        Some(if is_legacy_hdmi_720_token(tok) { "video=HDMI-A-1:1280x720@60e" } else { tok })
    })
}

pub fn normalize_timeout_line(line: &str, timeout_ds: u32) -> String {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() == 2 && parts[0].eq_ignore_ascii_case("timeout") && parts[1] == "50" {
        format!("TIMEOUT {timeout_ds}")
    } else {
        line.to_string()
    }
}

fn parse_legacy_extlinux_entries(lines: &[&str]) -> Vec<LegacyEntry> {
    let mut entries: Vec<LegacyEntry> = Vec::new();
    let mut cur: Option<LegacyEntry> = None;
    for ln in lines {
        let trimmed = ln.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut split = trimmed.splitn(2, char::is_whitespace);
        let kw = split.next().unwrap_or("");
        let val = split.next().unwrap_or("").trim();
        if kw.eq_ignore_ascii_case("label") && !val.is_empty() {
            if let Some(prev) = cur.take() {
                entries.push(prev);
            }
            cur = Some(LegacyEntry::default());
        } else if !val.is_empty() {
            let target = match kw.to_ascii_lowercase().as_str() {
                "kernel" | "fdt" | "initrd" | "append" => Some(kw.to_ascii_lowercase()),
                _ => None,
            };
            if let Some(k) = target {
                if cur.is_none() && entries.is_empty() {
                    cur = Some(LegacyEntry::default());
                }
                if let Some(ref mut e) = cur {
                    match k.as_str() {
                        "kernel" => e.kernel = val.to_string(),
                        "fdt" => e.fdt = val.to_string(),
                        "initrd" => e.initrd = val.to_string(),
                        "append" => e.append = val.to_string(),
                        _ => {}
                    }
                }
            }
        }
    }
    if let Some(prev) = cur {
        entries.push(prev);
    }
    entries
}

pub fn sync_extlinux_text(
    raw_orig: &str,
    cma_mb: u32,
    include_linuxtv: bool,
    default_mode: &str,
    timeout_ds: u32,
) -> Result<Option<String>, &'static str> {
    let raw = raw_orig.replace("\r\n", "\n");
    let lines: Vec<&str> = raw.lines().collect();
    let has_kw = |kw: &str| {
        lines.iter().any(|ln| {
            let mut it = ln.split_whitespace();
            it.next().is_some_and(|t| t.eq_ignore_ascii_case(kw)) && it.next().is_some()
        })
    };
    if !has_kw("kernel") || !has_kw("append") {
        return Err("skipped_unparseable");
    }

    let has_linuxtv_label = lines.iter().any(|ln| {
        let mut it = ln.split_whitespace();
        it.next().is_some_and(|a| a.eq_ignore_ascii_case("label"))
            && it.next().is_some_and(|b| b == "LinuxTV_Kodi")
    });
    let has_linuxbox_menu = raw.contains("LinuxBox / LinuxTV Boot Menu")
        && raw.contains("LABEL PCBox_Desktop")
        && raw.contains("linuxbox.mode=");

    let new_raw = if (has_linuxtv_label && has_linuxbox_menu) || !include_linuxtv {
        let updated: Vec<String> = lines
            .iter()
            .map(|ln| {
                if split_append_prefix(ln).is_some() {
                    normalize_hdmi_mode_in_append(&set_cma_in_append(ln, cma_mb))
                } else {
                    normalize_timeout_line(ln, timeout_ds)
                }
            })
            .collect();
        let mut out = updated.join("\n");
        if raw.ends_with('\n') || !updated.is_empty() {
            out.push('\n');
        }
        out
    } else {
        let entries = parse_legacy_extlinux_entries(&lines);

        let primary = entries.iter().find(|e| !e.kernel.is_empty() && !e.append.is_empty()).or_else(|| entries.first());
        let kernel_val = primary.map(|e| e.kernel.as_str()).filter(|s| !s.is_empty()).unwrap_or("/vmlinuz");
        let primary_fdt = primary.map_or("", |e| e.fdt.as_str());
        let fallback_fdt = entries.iter().skip(1).find_map(|e| if e.fdt.is_empty() { None } else { Some(e.fdt.as_str()) }).unwrap_or(primary_fdt);
        let initrd_val = primary.map(|e| e.initrd.as_str()).filter(|s| !s.is_empty()).unwrap_or("/initramfs");
        let primary_append = primary.map_or("", |e| e.append.as_str());
        let stripped = strip_boot_mode_in_append(&format!("append {primary_append}"));
        let base_full = normalize_hdmi_mode_in_append(&set_cma_in_append(&stripped, cma_mb));
        let base_append = base_full.strip_prefix("append ").unwrap_or(&base_full);

        let mode_low = default_mode.trim().to_ascii_lowercase();
        let default_label = if mode_low == "pcbox" || mode_low == "desktop" { "PCBox_Desktop" } else { "LinuxTV_Kodi" };

        let fmt_entry = |label: &str, menu: &str, fdt: &str, mode: &str| -> String {
            use std::fmt::Write;
            let mut blk = format!("LABEL {label}\n\tMENU LABEL {menu}\n\tkernel {kernel_val}\n");
            if !fdt.is_empty() {
                let _ = writeln!(blk, "\tfdt {fdt}");
            }
            if !initrd_val.is_empty() {
                let _ = writeln!(blk, "\tinitrd {initrd_val}");
            }
            let _ = write!(blk, "\tappend {base_append} linuxbox.mode={mode}");
            blk
        };

        format!(
            "MENU TITLE LinuxBox / LinuxTV Boot Menu\nPROMPT 1\nTIMEOUT {timeout_ds}\nDEFAULT {default_label}\n\n{}\n\n{}\n\n{}\n",
            fmt_entry("LinuxTV_Kodi", "LinuxTV (Kodi GBM + HW GPU/VPU)", primary_fdt, "linuxtv"),
            fmt_entry("PCBox_Desktop", "PCBox Desktop (E16 + Hub)", primary_fdt, "pcbox"),
            fmt_entry("LinuxBox_Recovery", "LinuxBox Recovery (Fallback DTB)", fallback_fdt, "linuxtv"),
        )
    };

    if new_raw == raw_orig {
        Ok(None)
    } else {
        Ok(Some(new_raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_legacy_normalizes_modern_and_skips_unparseable() {
        assert_eq!(sync_extlinux_text("DEFAULT armbian\n", 128, true, "linuxtv", 10), Err("skipped_unparseable"));
        let legacy = "LABEL Armbian\n  kernel /zImage\n  initrd /uInitrd\n  fdt /dtb/rk322x-box.dtb\n  append root=UUID=1234 console=ttyS2,115200n8 video=HDMI-A-1:e btv.mode=pcbox\n";
        let synced = sync_extlinux_text(legacy, 128, true, "pcbox", 10).unwrap().unwrap();
        assert!(synced.contains("DEFAULT PCBox_Desktop"));
        assert!(synced.contains("LABEL LinuxTV_Kodi"));
        assert!(synced.contains("cma=128M"));
        assert!(synced.contains("video=HDMI-A-1:1280x720@60e"));
        assert!(!synced.contains("btv.mode=pcbox"));
        assert_eq!(sync_extlinux_text(&synced, 128, true, "pcbox", 10).unwrap(), None);
        let bumped = sync_extlinux_text(&synced.replacen("TIMEOUT 10", "TIMEOUT 50", 1), 160, true, "linuxtv", 12).unwrap().unwrap();
        assert!(bumped.contains("TIMEOUT 12"));
        assert!(bumped.contains("cma=160M"));
    }
}
