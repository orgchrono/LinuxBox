//! Pure FCIS SSOT theme palette resolver and cross-session theme renderers (`Kodi`, `PCBox`, `HUD`).
#![forbid(unsafe_code)]

use std::fmt::Write as _;

use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeSurfaces {
    pub bg: String,
    pub panel: String,
    pub surface: String,
    pub surface_focus: String,
    pub track: String,
    pub border: String,
}

impl Default for ThemeSurfaces {
    fn default() -> Self {
        Self {
            bg: "#070A10".into(),
            panel: "#0D1320".into(),
            surface: "#121828".into(),
            surface_focus: "#1A243C".into(),
            track: "#111A2C".into(),
            border: "#1E293B".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeTokens {
    pub accent: String,
    pub secondary: String,
    pub fg: String,
    pub muted: String,
    pub amber: String,
    pub red: String,
}

impl Default for ThemeTokens {
    fn default() -> Self {
        Self {
            accent: "#38BDF8".into(),
            secondary: "#38D399".into(),
            fg: "#F4F7FB".into(),
            muted: "#9AA7B8".into(),
            amber: "#FBBF24".into(),
            red: "#EF4444".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemePalette {
    pub id: String,
    pub name: String,
    pub e16_theme: String,
    pub kodi_colors: String,
    pub surfaces: ThemeSurfaces,
    pub tokens: ThemeTokens,
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self {
            id: "cyberdark".into(),
            name: "Nura CyberDark".into(),
            e16_theme: "Nura-CyberDark".into(),
            kodi_colors: "SKINDEFAULT".into(),
            surfaces: ThemeSurfaces::default(),
            tokens: ThemeTokens::default(),
        }
    }
}

fn hex_or(obj: &serde_json::Map<String, Value>, key: &str, def: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or_else(|| def.to_string(), str::to_ascii_uppercase)
}

fn str_or(obj: &serde_json::Map<String, Value>, key: &str, def: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| def.to_string(), ToString::to_string)
}

fn parse_theme_entry(v: &Value) -> Option<ThemePalette> {
    let o = v.as_object()?;
    let def = ThemePalette::default();
    let s = &def.surfaces;
    let tok = &def.tokens;
    Some(ThemePalette {
        id: str_or(o, "id", &def.id).to_ascii_lowercase(),
        name: str_or(o, "name", &def.name),
        e16_theme: str_or(o, "e16_theme", &def.e16_theme),
        kodi_colors: str_or(o, "kodi_colors", &def.kodi_colors),
        surfaces: ThemeSurfaces {
            bg: hex_or(o, "bg", &s.bg),
            panel: hex_or(o, "panel", &s.panel),
            surface: hex_or(o, "surface", &s.surface),
            surface_focus: hex_or(o, "surface_focus", &s.surface_focus),
            track: hex_or(o, "track", &s.track),
            border: hex_or(o, "border", &s.border),
        },
        tokens: ThemeTokens {
            accent: hex_or(o, "accent", &tok.accent),
            secondary: hex_or(o, "secondary", &tok.secondary),
            fg: hex_or(o, "fg", &tok.fg),
            muted: hex_or(o, "muted", &tok.muted),
            amber: hex_or(o, "amber", &tok.amber),
            red: hex_or(o, "red", &tok.red),
        },
    })
}

/// Lists all declarative SSOT dark themes from `/etc/linuxbox/constants.json` with safe fallback.
#[must_use]
pub fn list_themes(constants: &Value) -> Vec<ThemePalette> {
    let parsed: Vec<ThemePalette> = constants
        .get("themes")
        .and_then(Value::as_array)
        .map_or_default(|arr| arr.iter().filter_map(parse_theme_entry).collect());
    if parsed.is_empty() { vec![ThemePalette::default()] } else { parsed }
}

/// Resolves a theme by `id` or `e16_theme` from `constants.json`, falling back to `CyberDark`.
#[must_use]
pub fn resolve_theme(constants: &Value, id: &str) -> ThemePalette {
    let themes = list_themes(constants);
    let q = id.trim();
    themes
        .iter()
        .find(|t| t.id.eq_ignore_ascii_case(q) || t.e16_theme.eq_ignore_ascii_case(q))
        .cloned()
        .unwrap_or_else(|| themes.into_iter().next().unwrap_or_default())
}

/// Parses `#RRGGBB` into `[r, g, b]`.
#[must_use]
pub fn parse_hex_rgb(hex: &str) -> [u8; 3] {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return [0, 0, 0];
    }
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(0);
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(0);
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(0);
    [r, g, b]
}

fn kodi_argb(alpha: &str, hex_rgb: &str) -> String {
    format!("{alpha}{}", hex_rgb.trim_start_matches('#'))
}

/// Renders Kodi `skin.linuxbox/colors/<name>.xml` from a unified SSOT `ThemePalette`.
#[must_use]
pub fn render_kodi_colors_xml(t: &ThemePalette) -> String {
    let (s, tok) = (&t.surfaces, &t.tokens);
    let rows = [
        ("primary_background", kodi_argb("FF", &s.bg)),
        ("secondary_background", kodi_argb("33", &s.surface)),
        ("dialog_tint", kodi_argb("FF", &s.panel)),
        ("background", kodi_argb("FF", &s.bg)),
        ("bg_image", "FF5A657A".to_string()),
        ("bg_overlay", "38FFFFFF".to_string()),
        ("black", "FF000000".to_string()),
        ("white", kodi_argb("FF", &tok.fg)),
        ("grey", kodi_argb("FF", &tok.muted)),
        ("blue", kodi_argb("FF", &tok.accent)),
        ("red", "FFCE4421".to_string()),
        ("button_focus", kodi_argb("FF", &tok.accent)),
        ("button_alt_focus", kodi_argb("80", &tok.accent)),
        ("disney_accent", "FF00A8E8".to_string()),
        ("netflix_accent", "FFE50914".to_string()),
        ("youtube_accent", "FFFF2626".to_string()),
        ("card_surface", kodi_argb("F2", &s.surface)),
        ("card_surface_focus", kodi_argb("FF", &s.surface_focus)),
        ("card_border", "24FFFFFF".to_string()),
        ("hero_glass", kodi_argb("E0", &s.panel)),
        ("topbar_glass", kodi_argb("EB", &s.bg)),
        ("text_shadow", "33000000".to_string()),
        ("border_alpha", "60FFFFFF".to_string()),
        ("disabled", "40FFFFFF".to_string()),
        ("selected", kodi_argb("FF", &tok.amber)),
        ("invalid", "FFFF0000".to_string()),
    ];
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<colors>\n");
    for (k, v) in rows {
        let _ = writeln!(out, "\t<color name=\"{k}\">{v}</color>");
    }
    out.push_str("</colors>\n");
    out
}

/// Renders `/etc/linuxbox/theme.json` consumed by `linuxbox-perf-hud` and `linuxbox-control`.
#[must_use]
pub fn render_theme_json(t: &ThemePalette) -> String {
    let (s, tok) = (&t.surfaces, &t.tokens);
    let val = json!({
        "id": t.id, "name": t.name, "e16_theme": t.e16_theme, "kodi_colors": t.kodi_colors,
        "bg": s.bg, "panel": s.panel, "surface": s.surface, "surface_focus": s.surface_focus,
        "track": s.track, "border": s.border, "accent": tok.accent, "secondary": tok.secondary,
        "fg": tok.fg, "muted": tok.muted, "amber": tok.amber, "red": tok.red,
    });
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| "{}".into()) + "\n"
}

/// Updates `tint2rc` panel/button/task colors using the active SSOT `ThemePalette`.
#[must_use]
pub fn render_tint2_theme_colors(base: &str, t: &ThemePalette) -> String {
    let (s, tok) = (&t.surfaces, &t.tokens);
    let mut bg_slot = 0usize;
    let mut out = Vec::new();
    for line in base.lines() {
        let tr = line.trim();
        let next = if tr.starts_with("background_color = ") {
            bg_slot += 1;
            match bg_slot {
                1 => format!("background_color = {} 94", s.panel),
                2 => format!("background_color = {} 92", s.surface_focus),
                _ => format!("background_color = {} 86", s.surface),
            }
        } else if tr.starts_with("border_color = ") {
            match bg_slot {
                1 => format!("border_color = {} 70", tok.accent),
                2 => format!("border_color = {} 75", tok.secondary),
                _ => format!("border_color = {} 70", s.border),
            }
        } else if tr.starts_with("task_active_font_color = ") {
            format!("task_active_font_color = {} 100", tok.accent)
        } else if tr.starts_with("clock_font_color = ") {
            format!("clock_font_color = {} 100", tok.secondary)
        } else {
            line.to_string()
        };
        out.push(next);
    }
    let mut joined = out.join("\n");
    if base.ends_with('\n') { joined.push('\n'); }
    joined
}

/// Updates `dunstrc` frame/background colors from the active SSOT `ThemePalette`.
#[must_use]
pub fn render_dunst_theme_colors(base: &str, t: &ThemePalette) -> String {
    let (s, tok) = (&t.surfaces, &t.tokens);
    let mut in_critical = false;
    let mut out = Vec::new();
    for line in base.lines() {
        let tr = line.trim();
        if tr.starts_with('[') { in_critical = tr == "[urgency_critical]"; }
        let ind = &line[..line.len() - line.trim_start().len()];
        let next = if tr.starts_with("frame_color =") && !in_critical {
            format!("{ind}frame_color = \"{}\"", tok.accent)
        } else if tr.starts_with("background =") && !in_critical {
            format!("{ind}background = \"{}\"", s.panel)
        } else if tr.starts_with("foreground =") && !in_critical {
            format!("{ind}foreground = \"{}\"", tok.fg)
        } else {
            line.to_string()
        };
        out.push(next);
    }
    let mut joined = out.join("\n");
    if base.ends_with('\n') { joined.push('\n'); }
    joined
}

/// Updates `rofi.rasi` dark palette colors from the active SSOT `ThemePalette`.
#[must_use]
pub fn render_rofi_theme_colors(base: &str, t: &ThemePalette) -> String {
    let (s, tok) = (&t.surfaces, &t.tokens);
    base.lines()
        .map(|line| {
            let tr = line.trim();
            let ind = &line[..line.len() - line.trim_start().len()];
            if tr.starts_with("background-color:") {
                format!("{ind}background-color: {};", s.panel)
            } else if tr.starts_with("border-color:") || tr.starts_with("text-color:") && tr.contains("#38") {
                if tr.starts_with("border-color:") {
                    format!("{ind}border-color: {};", tok.accent)
                } else {
                    format!("{ind}text-color: {};", tok.accent)
                }
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + if base.ends_with('\n') { "\n" } else { "" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_ssot_themes_and_renders_kodi_and_desktop_configs() {
        let json_val = json!({
            "themes": [
                {
                    "id": "cyberdark", "name": "Nura CyberDark",
                    "e16_theme": "Nura-CyberDark", "kodi_colors": "SKINDEFAULT",
                    "bg": "#070A10", "accent": "#38BDF8"
                },
                {
                    "id": "oled-obsidian", "name": "OLED Obsidian",
                    "e16_theme": "Nura-OLED-Obsidian", "kodi_colors": "oled-obsidian",
                    "bg": "#000000", "panel": "#080B10", "accent": "#00D4FF"
                }
            ]
        });
        let themes = list_themes(&json_val);
        assert_eq!(themes.len(), 2);

        let oled = resolve_theme(&json_val, "oled-obsidian");
        assert_eq!(oled.surfaces.bg, "#000000");
        assert_eq!(parse_hex_rgb(&oled.tokens.accent), [0, 212, 255]);

        let xml = render_kodi_colors_xml(&oled);
        assert!(xml.contains("<color name=\"background\">FF000000</color>"));
        assert!(xml.contains("<color name=\"button_focus\">FF00D4FF</color>"));
        assert!(render_theme_json(&oled).contains("\"id\": \"oled-obsidian\""));

        let t2 = render_tint2_theme_colors("background_color = #0b1120 94\nborder_color = #38bdf8 70\n", &oled);
        assert!(t2.contains("#080B10 94") && t2.contains("#00D4FF 70"));
    }
}
