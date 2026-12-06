//! Pure FCIS parsers, generators, and constants for Web Hub `/settings` & `/api/settings`.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::web_core::parse_form_urlencoded;

pub const ALLOWED_LOCALES: [(&str, &str); 3] = [
    ("pt_BR.UTF-8", "Portugues (Brasil)"),
    ("en_US.UTF-8", "English (US)"),
    ("es_ES.UTF-8", "Espanol"),
];

pub const ALLOWED_KEYMAPS: [(&str, &str, &str); 3] = [
    ("br", "br-abnt2", "Portugues ABNT2"),
    ("us", "us", "Ingles (US)"),
    ("es", "es", "Espanhol"),
];

pub const ALLOWED_TIMEZONES: [&str; 6] = [
    "America/Sao_Paulo",
    "America/Manaus",
    "America/Fortaleza",
    "UTC",
    "Europe/Lisbon",
    "America/New_York",
];

#[must_use]
pub fn find_keymap(id: &str) -> Option<(&'static str, &'static str, &'static str)> {
    ALLOWED_KEYMAPS.iter().copied().find(|&(k, _, _)| k == id)
}

#[must_use]
pub fn render_xorg_keyboard_conf(km: &str) -> String {
    format!(
        "Section \"InputClass\"\n    Identifier \"system-keyboard\"\n    MatchIsKeyboard \"on\"\n\
             Option \"XkbLayout\" \"{km}\"\n    Option \"XkbOptions\" \"keypad:pointerkeys\"\nEndSection\n"
    )
}

#[must_use]
pub fn update_env_lines(existing: &str, updates: &[(&str, &str)]) -> String {
    let mut pending: BTreeMap<&str, String> = updates
        .iter()
        .map(|&(k, v)| (k, v.replace('"', "")))
        .collect();
    let mut out = Vec::new();
    for ln in existing.lines() {
        let s = ln.trim();
        if !s.is_empty()
            && !s.starts_with('#')
            && let Some((k, _)) = s.split_once('=')
        {
            let kt = k.trim();
            if let Some(val) = pending.remove(kt) {
                out.push(format!("{kt}=\"{val}\""));
                continue;
            }
        }
        out.push(ln.to_string());
    }
    for (k, v) in pending {
        out.push(format!("{k}=\"{v}\""));
    }
    if out.is_empty() {
        String::new()
    } else {
        out.join("\n") + "\n"
    }
}

#[must_use]
pub fn parse_settings_form(raw_body: &str) -> Map<String, Value> {
    let form = parse_form_urlencoded(raw_body);
    let mut patch = Map::new();
    let mut loc = Map::new();
    for k in ["locale", "keymap", "timezone"] {
        if let Some(v) = form.get(k).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            loc.insert(k.into(), json!(v));
        }
    }
    if !loc.is_empty() {
        patch.insert("locale".into(), Value::Object(loc));
    }
    patch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_locale_keymap_form_and_updates_env_and_xorg() {
        let env = update_env_lines(
            "# hdr\nLINUXBOX_LOCALE=\"en_US.UTF-8\"\n",
            &[("LINUXBOX_LOCALE", "pt_BR.UTF-8"), ("LINUXBOX_KEYMAP_X11", "br")],
        );
        assert!(env.contains("LINUXBOX_LOCALE=\"pt_BR.UTF-8\""));
        assert!(env.contains("LINUXBOX_KEYMAP_X11=\"br\""));
        let xorg = render_xorg_keyboard_conf("br");
        assert!(xorg.contains("Option \"XkbLayout\" \"br\""));
        let form = parse_settings_form("locale=pt_BR.UTF-8&keymap=br&timezone=America%2FSao_Paulo");
        assert_eq!(form["locale"]["locale"], "pt_BR.UTF-8");
        assert_eq!(form["locale"]["keymap"], "br");
        assert_eq!(form["locale"]["timezone"], "America/Sao_Paulo");
    }
}
