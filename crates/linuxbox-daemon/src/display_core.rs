#![forbid(unsafe_code)]
//! Pure FCIS core for display brightness, contrast, blue-light night filter, and dimmer state.

use serde_json::{Map, Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayConfig {
    pub brightness: u8,
    pub contrast: u8,
    pub night_mode: String,
    pub dim_pct: u8,
    pub theme: String,
}

impl DisplayConfig {
    pub fn from_value(val: &Value) -> Self {
        let def = Self::default();
        let Some(obj) = val.as_object() else { return def };
        let mut next = validate_and_merge_display(&def, obj).unwrap_or(def);
        if next.night_mode.is_empty() {
            next.night_mode = "off".to_string();
        }
        if next.theme.is_empty() {
            next.theme = "cyberdark".to_string();
        }
        next
    }
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            brightness: 50,
            contrast: 50,
            night_mode: "off".to_string(),
            dim_pct: 0,
            theme: "cyberdark".to_string(),
        }
    }
}

/// Normalizes declarative dark-theme aliases to canonical SSOT theme IDs.
#[must_use]
pub fn normalize_theme_id(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "cyberdark" | "nura-cyberdark" | "skindefault" | "defaults" => Some("cyberdark"),
        "oled-obsidian" | "oled" | "obsidian" | "nura-oled-obsidian" => Some("oled-obsidian"),
        "midnight-amber" | "cinema-amber" | "amber" | "nura-cinema-amber" => Some("midnight-amber"),
        "nord-slate" | "nord" | "slate" | "nura-nord-slate" => Some("nord-slate"),
        _ => None,
    }
}

pub fn night_tint_argb(night_mode: &str) -> &'static str {
    match night_mode {
        "warm" => "24FF9830",
        "night" => "3EFF7818",
        _ => "",
    }
}

pub fn dim_overlay_argb(dim_pct: u8) -> String {
    let clamped = dim_pct.min(55);
    if clamped == 0 {
        return String::new();
    }
    let alpha = ((u32::from(clamped) * 165) / 100).clamp(1, 180);
    format!("{alpha:02X}000000")
}

pub fn validate_and_merge_display(
    cur: &DisplayConfig,
    patch: &Map<String, Value>,
) -> Result<DisplayConfig, String> {
    if patch.get("reset").and_then(Value::as_bool) == Some(true) {
        return Ok(DisplayConfig::default());
    }
    let mut next = cur.clone();
    if let Some(b) = patch.get("brightness").and_then(Value::as_i64) {
        next.brightness = u8::try_from(b.clamp(10, 100)).unwrap_or(50);
    }
    if let Some(c) = patch.get("contrast").and_then(Value::as_i64) {
        next.contrast = u8::try_from(c.clamp(10, 100)).unwrap_or(50);
    }
    if let Some(d) = patch.get("dim_pct").and_then(Value::as_i64) {
        next.dim_pct = u8::try_from(d.clamp(0, 55)).unwrap_or(0);
    }
    if let Some(nm) = patch.get("night_mode").and_then(Value::as_str) {
        let low = nm.trim().to_ascii_lowercase();
        if !matches!(low.as_str(), "off" | "warm" | "night") {
            return Err(format!("Unsupported night_mode '{nm}' (use off|warm|night)"));
        }
        next.night_mode = low;
    }
    if let Some(th) = patch.get("theme").and_then(Value::as_str) {
        let Some(norm) = normalize_theme_id(th) else {
            return Err(format!("Unsupported theme '{th}'"));
        };
        next.theme = norm.to_string();
    }
    Ok(next)
}

pub fn display_status_json(cfg: &DisplayConfig) -> Value {
    json!({
        "brightness": cfg.brightness,
        "contrast": cfg.contrast,
        "night_mode": cfg.night_mode,
        "dim_pct": cfg.dim_pct,
        "theme": cfg.theme,
        "tint_argb": night_tint_argb(&cfg.night_mode),
        "dim_argb": dim_overlay_argb(cfg.dim_pct),
    })
}

fn replace_tag_float_in_block(block: &str, tag: &str, new_val: u8) -> (String, bool) {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let Some(s) = block.find(&open) else {
        return (block.to_string(), false);
    };
    let v_start = s + open.len();
    let Some(rel_e) = block[v_start..].find(&close) else {
        return (block.to_string(), false);
    };
    let v_end = v_start + rel_e;
    let formatted = format!("{new_val}.000000");
    if block[v_start..v_end].trim() == formatted {
        return (block.to_string(), false);
    }
    let mut out = String::with_capacity(block.len() + 8);
    out.push_str(&block[..v_start]);
    out.push_str(&formatted);
    out.push_str(&block[v_end..]);
    (out, true)
}

pub fn patch_guisettings_display_values(xml: &str, brightness: u8, contrast: u8) -> (String, bool) {
    let open = "<defaultvideosettings>";
    let close = "</defaultvideosettings>";
    let Some(s) = xml.find(open) else {
        return (xml.to_string(), false);
    };
    let Some(rel_e) = xml[s..].find(close) else {
        return (xml.to_string(), false);
    };
    let e = s + rel_e + close.len();
    let (blk1, ch1) = replace_tag_float_in_block(&xml[s..e], "brightness", brightness.clamp(10, 100));
    let (blk2, ch2) = replace_tag_float_in_block(&blk1, "contrast", contrast.clamp(10, 100));
    if !ch1 && !ch2 {
        return (xml.to_string(), false);
    }
    let mut out = String::with_capacity(xml.len() + 16);
    out.push_str(&xml[..s]);
    out.push_str(&blk2);
    out.push_str(&xml[e..]);
    (out, true)
}

/// Updates `<setting id="lookandfeel.skincolors" ...>` in Kodi `guisettings.xml` cleanly.
pub fn patch_guisettings_skin_colors(xml: &str, kodi_colors_val: &str) -> (String, bool) {
    let needle = "id=\"lookandfeel.skincolors\"";
    let Some(pos) = xml.find(needle) else { return (xml.to_string(), false) };
    let Some(rel_gt) = xml[pos..].find('>') else { return (xml.to_string(), false) };
    let tag_start = xml[..pos].rfind("<setting").unwrap_or(pos);
    let inner_start = pos + rel_gt + 1;
    let Some(rel_close) = xml[inner_start..].find("</setting>") else { return (xml.to_string(), false) };
    let close_end = inner_start + rel_close + "</setting>".len();
    let replacement = format!("<setting id=\"lookandfeel.skincolors\" default=\"false\">{kodi_colors_val}</setting>");
    if xml[tag_start..close_end] == replacement {
        return (xml.to_string(), false);
    }
    let mut out = String::with_capacity(xml.len() + 32);
    out.push_str(&xml[..tag_start]);
    out.push_str(&replacement);
    out.push_str(&xml[close_end..]);
    (out, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_validates_and_patches_guisettings_display() {
        let cur = DisplayConfig::default();
        let patch: Map<String, Value> = serde_json::from_value(json!({
            "brightness": 65,
            "contrast": 55,
            "night_mode": "warm",
            "dim_pct": 25
        }))
        .unwrap();
        let next = validate_and_merge_display(&cur, &patch).unwrap();
        assert_eq!(next.brightness, 65);
        assert_eq!(next.contrast, 55);
        assert_eq!(night_tint_argb(&next.night_mode), "24FF9830");
        assert_ne!(dim_overlay_argb(next.dim_pct), "");

        let xml = "<settings><defaultvideosettings><brightness>50.000000</brightness><contrast>50.000000</contrast></defaultvideosettings></settings>";
        let (out, ch) = patch_guisettings_display_values(xml, next.brightness, next.contrast);
        assert!(ch);
        assert!(out.contains("<brightness>65.000000</brightness>"));
        assert!(out.contains("<contrast>55.000000</contrast>"));
        assert!(!patch_guisettings_display_values(&out, next.brightness, next.contrast).1);
        let (gs, gch) = patch_guisettings_skin_colors("<settings><setting id=\"lookandfeel.skincolors\" default=\"true\">SKINDEFAULT</setting></settings>", "oled-obsidian.xml");
        assert!(gch && gs.contains(">oled-obsidian.xml</setting>"));
        assert!(!patch_guisettings_skin_colors(&gs, "oled-obsidian.xml").1);
    }
}
