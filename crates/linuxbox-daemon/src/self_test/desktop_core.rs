#![forbid(unsafe_code)]
//! Pure parsers and validators for Nura OS `PCBox` desktop E2E self-tests.

use std::collections::BTreeSet;

use serde_json::Value;

/// Curated Nura OS desktop shortcuts that must exist after OTA staging.
pub const CURATED_DESKTOP_FILES: &[&str] = &[
    "01-linuxbox-linuxtv.desktop",
    "02-linuxbox-browser.desktop",
    "03-linuxbox-files.desktop",
    "04-linuxbox-media.desktop",
    "05-linuxbox-terminal.desktop",
    "06-linuxbox-leds.desktop",
    "07-linuxbox-cast.desktop",
];

/// Legacy cluttered shortcuts purged by OTA cleanup.
pub const FORBIDDEN_LEGACY_DESKTOP_FILES: &[&str] = &[
    "01-linuxbox-hub.desktop",
    "03-linuxbox-media.desktop",
    "04-linuxbox-jukebox.desktop",
    "05-linuxbox-cloud.desktop",
    "06-linuxbox-adblock.desktop",
    "07-linuxbox-clock.desktop",
    "08-linuxbox-leds.desktop",
    "09-linuxbox-files.desktop",
    "10-linuxbox-loader.desktop",
    "11-linuxbox-settings.desktop",
    "12-linuxbox-linuxtv.desktop",
];

const BANNED_LEGACY_SUBSTRINGS: &[&str] = &[
    "settings-gui",
    "app-menu",
    "localhost:8080/settings",
    "localhost:8080/clock",
];

const REQUIRED_MENU_CATEGORIES: &[&str] = &[
    "internet",
    "media_tv",
    "accessories",
    "system_settings",
    "hardware_appliance",
];

/// Parsed fields from the `[Desktop Entry]` section of an XDG `.desktop` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedDesktopEntry {
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub no_display: bool,
    pub has_banned_legacy: bool,
}

/// Parses `[Desktop Entry]` fields and detects legacy Web Hub/settings references.
#[must_use]
pub fn parse_desktop_entry(raw: &str) -> ParsedDesktopEntry {
    let mut name = String::new();
    let mut exec = String::new();
    let mut icon = String::new();
    let mut no_display = false;
    let mut in_main = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_main = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let v = val.trim();
        match key.trim() {
            "Name" if name.is_empty() => name = v.to_string(),
            "Exec" if exec.is_empty() => exec = v.to_string(),
            "Icon" if icon.is_empty() => icon = v.to_string(),
            "NoDisplay" => no_display = v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    let has_banned_legacy = BANNED_LEGACY_SUBSTRINGS
        .iter()
        .any(|pat| raw.contains(pat));

    ParsedDesktopEntry {
        name,
        exec,
        icon,
        no_display,
        has_banned_legacy,
    }
}

fn parse_e16_menu_quoted(raw: &str, verb: &str) -> Vec<String> {
    let mut out = Vec::new();
    let markers = [
        format!(" {verb} \""),
        format!("\t{verb} \""),
        format!(" {verb}\t\""),
        format!("\t{verb}\t\""),
    ];
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        for marker in &markers {
            if let Some(idx) = trimmed.find(marker.as_str()) {
                let rest = &trimmed[idx + marker.len()..];
                if let Some(end) = rest.find('"') {
                    let val = rest[..end].trim();
                    if !val.is_empty() {
                        out.push(val.to_string());
                    }
                }
                break;
            }
        }
    }
    out
}

/// Extracts all double-quoted `exec "..."` commands from an E16 `.menu` file.
#[must_use]
pub fn parse_e16_menu_execs(raw: &str) -> Vec<String> {
    parse_e16_menu_quoted(raw, "exec")
}

/// Extracts all referenced `menu "..."` submenus from an E16 `file.menu`.
#[must_use]
pub fn parse_e16_menu_submenus(raw: &str) -> Vec<String> {
    parse_e16_menu_quoted(raw, "menu")
}

/// Resolves the primary executable token from a command line, skipping `env`, `KEY=VAL`, and `sudo`.
#[must_use]
pub fn extract_exec_binary(exec_cmd: &str) -> Option<&str> {
    let mut iter = exec_cmd.split_whitespace().peekable();
    while let Some(tok) = iter.next() {
        let clean = tok.trim_matches(|c| c == '"' || c == '\'');
        if clean.is_empty() || matches!(clean, "env" | "/usr/bin/env" | "/bin/env") {
            continue;
        }
        if matches!(clean, "sudo" | "/usr/bin/sudo") {
            while iter.peek().is_some_and(|next| next.starts_with('-')) {
                let _ = iter.next();
            }
            continue;
        }
        if !clean.starts_with('/') && clean.contains('=') {
            continue;
        }
        return Some(clean);
    }
    None
}

/// Validates that curated `.desktop` files are present and legacy cluttered ones are absent.
#[must_use]
pub fn validate_desktop_filename_set(filenames: &[String]) -> Vec<String> {
    let present: BTreeSet<&str> = filenames.iter().map(String::as_str).collect();
    let mut errors = Vec::new();
    for stale in FORBIDDEN_LEGACY_DESKTOP_FILES {
        if present.contains(stale) {
            errors.push(format!("stale desktop entry still present: {stale}"));
        }
    }
    for curated in CURATED_DESKTOP_FILES {
        if !present.contains(curated) {
            errors.push(format!("missing curated desktop entry: {curated}"));
        }
    }
    errors
}

fn collect_menu_items(
    group_id: &str,
    items: &[Value],
    out: &mut Vec<(String, String)>,
) -> Result<(), String> {
    for (idx, item) in items.iter().enumerate() {
        let item_id = item
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("menu group '{group_id}' item[{idx}] missing id"))?;
        let cmd_arr = item
            .get("cmd")
            .and_then(Value::as_array)
            .filter(|arr| !arr.is_empty())
            .ok_or_else(|| format!("menu item '{group_id}:{item_id}' missing non-empty cmd array"))?;
        let mut parts = Vec::with_capacity(cmd_arr.len());
        for arg in cmd_arr {
            let s = arg
                .as_str()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| format!("menu item '{group_id}:{item_id}' has non-string cmd token"))?;
            parts.push(s);
        }
        out.push((format!("{group_id}:{item_id}"), parts.join(" ")));
    }
    Ok(())
}

/// Validates `desktop-ctl --dump-menu` JSON structure and returns `(id, full_cmd)` pairs.
///
/// # Errors
/// Returns a descriptive English error if required categories, power actions, or command arrays
/// are missing or malformed.
pub fn extract_menu_catalog_commands(raw_json: &str) -> Result<Vec<(String, String)>, String> {
    let val: Value = serde_json::from_str(raw_json)
        .map_err(|e| format!("invalid desktop-ctl menu JSON: {e}"))?;
    let categories = val
        .get("categories")
        .and_then(Value::as_array)
        .ok_or_else(|| "menu catalog missing 'categories' array".to_string())?;

    let mut seen_cats = BTreeSet::new();
    let mut cmds = Vec::new();
    for (idx, cat) in categories.iter().enumerate() {
        let cat_id = cat
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("categories[{idx}] missing id"))?;
        seen_cats.insert(cat_id);
        let items = cat
            .get("items")
            .and_then(Value::as_array)
            .filter(|arr| !arr.is_empty())
            .ok_or_else(|| format!("category '{cat_id}' missing non-empty items array"))?;
        collect_menu_items(cat_id, items, &mut cmds)?;
    }

    for req in REQUIRED_MENU_CATEGORIES {
        if !seen_cats.contains(req) {
            return Err(format!("menu catalog missing required category '{req}'"));
        }
    }

    let power = val
        .get("power")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| "menu catalog missing non-empty 'power' array".to_string())?;
    collect_menu_items("power", power, &mut cmds)?;
    Ok(cmds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_desktop_entry_extracts_fields_and_ignores_sub_sections() {
        let raw = "\
[Desktop Entry]
Type=Application
Name=Terminal
Name[pt_BR]=Terminal
Exec=/usr/local/bin/linuxbox-daemon desktop-ctl --open-terminal
Icon=/usr/share/pixmaps/linuxbox_terminal.svg
NoDisplay=false

[Desktop Action Root]
Name=Ignored Action
Exec=/usr/bin/xterm
";
        let parsed = parse_desktop_entry(raw);
        assert_eq!(parsed.name, "Terminal");
        assert_eq!(parsed.exec, "/usr/local/bin/linuxbox-daemon desktop-ctl --open-terminal");
        assert_eq!(parsed.icon, "/usr/share/pixmaps/linuxbox_terminal.svg");
        assert!(!parsed.no_display);
        assert!(!parsed.has_banned_legacy);
    }

    #[test]
    fn parse_desktop_entry_flags_legacy_urls_and_binaries() {
        let raw = "[Desktop Entry]\nName=Old\nExec=/usr/local/bin/open-url http://localhost:8080/clock\nIcon=x\n";
        assert!(parse_desktop_entry(raw).has_banned_legacy);
        let raw2 = "[Desktop Entry]\nName=Old2\nExec=/usr/local/bin/settings-gui\nIcon=x\n";
        assert!(parse_desktop_entry(raw2).has_banned_legacy);
    }

    #[test]
    fn parse_e16_menu_execs_extracts_all_commands() {
        let menu = r#"
"Nura OS"
"LinuxTV (Kodi)" NULL exec "/usr/local/bin/mode-switch linuxtv"
"Web Hub"	/usr/share/pixmaps/icon.svg	exec "/usr/local/bin/linuxbox-daemon desktop-ctl --open-hub"
"Reboot" NULL exec "sudo /sbin/reboot"
"#;
        let execs = parse_e16_menu_execs(menu);
        assert_eq!(
            execs,
            vec![
                "/usr/local/bin/mode-switch linuxtv",
                "/usr/local/bin/linuxbox-daemon desktop-ctl --open-hub",
                "sudo /sbin/reboot",
            ]
        );
        let subs = parse_e16_menu_submenus("\"LEDs\" NULL menu \"linuxbox-leds.menu\"\n\"Cast\"\tNULL\tmenu\t\"linuxbox-cast.menu\"\n");
        assert_eq!(subs, vec!["linuxbox-leds.menu", "linuxbox-cast.menu"]);
    }

    #[test]
    fn extract_exec_binary_handles_env_and_sudo_prefixes() {
        assert_eq!(extract_exec_binary("/usr/local/bin/mode-switch linuxtv"), Some("/usr/local/bin/mode-switch"));
        assert_eq!(extract_exec_binary("env FOO=bar /usr/bin/mpv --fs %u"), Some("/usr/bin/mpv"));
        assert_eq!(extract_exec_binary("sudo -n /sbin/poweroff"), Some("/sbin/poweroff"));
        assert_eq!(extract_exec_binary("   "), None);
    }

    #[test]
    fn validate_desktop_filename_set_checks_curated_and_stale() {
        let good: Vec<String> = CURATED_DESKTOP_FILES.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(validate_desktop_filename_set(&good), Vec::<String>::new());

        let mut bad = good;
        bad.pop();
        bad.push("11-linuxbox-settings.desktop".to_string());
        let errs = validate_desktop_filename_set(&bad);
        assert_eq!(errs.len(), 2);
        assert!(errs.iter().any(|e| e.contains("11-linuxbox-settings.desktop")));
        assert!(errs.iter().any(|e| e.contains("07-linuxbox-cast.desktop")));
    }

    #[test]
    fn extract_menu_catalog_commands_requires_expected_structure() {
        let valid = r#"{
            "categories": [
                {"id": "internet", "items": [{"id": "browser", "cmd": ["/usr/local/bin/open-url", "https://duckduckgo.com"]}]},
                {"id": "media_tv", "items": [{"id": "linuxtv", "cmd": ["/usr/local/bin/mode-switch", "linuxtv"]}]},
                {"id": "accessories", "items": [{"id": "files", "cmd": ["/usr/local/bin/linuxbox-daemon", "desktop-ctl", "--open-files"]}]},
                {"id": "system_settings", "items": [{"id": "audio", "cmd": ["/usr/local/bin/linuxbox-daemon", "desktop-ctl", "--open-audio"]}]},
                {"id": "hardware_appliance", "items": [{"id": "leds", "cmd": ["/usr/local/bin/linuxbox-daemon", "desktop-ctl", "--open-leds"]}]}
            ],
            "power": [{"id": "reboot", "cmd": ["sudo", "/sbin/reboot"]}]
        }"#;
        let cmds = extract_menu_catalog_commands(valid).expect("valid catalog");
        assert_eq!(cmds.len(), 6);
        assert_eq!(extract_exec_binary(&cmds[5].1), Some("/sbin/reboot"));

        assert!(extract_menu_catalog_commands(r#"{"categories": []}"#).is_err());
    }
}
