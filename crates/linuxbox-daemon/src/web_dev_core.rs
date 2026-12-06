//! Pure FCIS log redaction and /leds/apply HTML form parsing for Web Hub.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use serde_json::{Map, Value};

const SECRET_KEYS: &[&str] = &[
    "client_secret",
    "refresh_token",
    "access_token",
    "api_key",
    "password",
    "token",
];

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_val_stop(b: u8) -> bool {
    matches!(b, b'"' | b'\'' | b' ' | b'\t' | b'\r' | b'\n' | b'&' | b',' | b';' | b'}' | b']')
}

fn redact_bearer_line(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    let bytes = line.as_bytes();
    while i < bytes.len() {
        if lower[i..].starts_with("authorization")
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
        {
            let mut j = i + "authorization".len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b':' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if lower.get(j..).is_some_and(|s| s.starts_with("bearer")) {
                    let mut k = j + "bearer".len();
                    let ws_start = k;
                    while k < bytes.len() && (bytes[k] == b' ' || bytes[k] == b'\t') {
                        k += 1;
                    }
                    if k > ws_start && k < bytes.len() {
                        out.push_str(&line[i..k]);
                        out.push_str("[REDACTED]");
                        while k < bytes.len() && !matches!(bytes[k], b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'') {
                            k += 1;
                        }
                        i = k;
                        continue;
                    }
                }
            }
        }
        let ch = line[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn sanitize_log_text(text: &str) -> String {
    let bearer_cleaned: Vec<String> = text.lines().map(redact_bearer_line).collect();
    let joined = bearer_cleaned.join("\n") + if text.ends_with('\n') { "\n" } else { "" };
    let lower = joined.to_ascii_lowercase();
    let bytes = joined.as_bytes();
    let mut out = String::with_capacity(joined.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched = None;
        if i == 0 || !is_ident_byte(bytes[i - 1]) {
            for &key in SECRET_KEYS {
                if lower.get(i..).is_some_and(|s| s.starts_with(key)) {
                    let after_k = i + key.len();
                    let mut p = after_k;
                    if p < bytes.len() && (bytes[p] == b'"' || bytes[p] == b'\'') {
                        p += 1;
                    }
                    while p < bytes.len() && matches!(bytes[p], b' ' | b'\t') {
                        p += 1;
                    }
                    if p < bytes.len() && (bytes[p] == b':' || bytes[p] == b'=') {
                        p += 1;
                        while p < bytes.len() && matches!(bytes[p], b' ' | b'\t') {
                            p += 1;
                        }
                        if p < bytes.len() && (bytes[p] == b'"' || bytes[p] == b'\'') {
                            p += 1;
                        }
                        let val_start = p;
                        while p < bytes.len() && !is_val_stop(bytes[p]) {
                            p += 1;
                        }
                        if p > val_start {
                            matched = Some((val_start, p));
                            break;
                        }
                    }
                }
            }
        }
        if let Some((vs, ve)) = matched {
            out.push_str(&joined[i..vs]);
            out.push_str("[REDACTED]");
            i = ve;
        } else {
            let ch = joined[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub fn tail_sanitized_lines(raw: &str, max_lines: usize) -> String {
    let limit = max_lines.clamp(10, 250);
    let all: Vec<&str> = raw.lines().collect();
    let start = all.len().saturating_sub(limit);
    let mut joined = all[start..].join("\n");
    joined.push('\n');
    sanitize_log_text(&joined)
}

pub fn parse_leds_apply_form(form: &BTreeMap<String, String>) -> Value {
    let mut patch = Map::new();
    for key in ["preset", "effect", "effect_speed", "power_mode", "net_mode", "power_state"] {
        if let Some(v) = form.get(key).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            patch.insert(key.into(), Value::String(v.into()));
        }
    }
    if let Some(raw) = form.get("intensity_pct").map(|s| s.trim()).filter(|s| !s.is_empty())
        && let Ok(n) = raw.parse::<i64>()
    {
        patch.insert("intensity_pct".into(), Value::from(n));
    }
    if let Some(raw) = form.get("standby_intensity_pct").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if raw.eq_ignore_ascii_case("auto") || raw.eq_ignore_ascii_case("none") {
            patch.insert("standby_intensity_pct".into(), Value::Null);
        } else if let Ok(n) = raw.parse::<i64>() {
            patch.insert("standby_intensity_pct".into(), Value::from(n));
        }
    }
    Value::Object(patch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_preserves_other_fields_and_parses_leds_form() {
        let log = "Authorization: Bearer secretTok123\n{\"api_key\":\"AIzaHidden\",\"ok\":true}\n";
        let clean = sanitize_log_text(log);
        assert!(clean.contains("Authorization: Bearer [REDACTED]"));
        assert!(clean.contains("\"api_key\":\"[REDACTED]\""));
        assert!(clean.contains("\"ok\":true"));

        let mut form = BTreeMap::new();
        form.insert("preset".into(), "cinema".into());
        form.insert("intensity_pct".into(), "75".into());
        form.insert("standby_intensity_pct".into(), "auto".into());
        let p = parse_leds_apply_form(&form);
        assert_eq!(p["preset"], "cinema");
        assert_eq!(p["intensity_pct"], 75);
        assert_eq!(p["standby_intensity_pct"], Value::Null);
    }
}
