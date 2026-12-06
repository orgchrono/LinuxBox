#![forbid(unsafe_code)]
//! Pure FCIS locale normalization, JSON scalar parsing, scancode parsing, and `SoC` profile lookup.

use serde_json::Value;

#[must_use]
pub fn normalize_lang(raw: &str) -> Option<&'static str> {
    let head = raw.trim().split('.').next()?.replace('_', "-").to_ascii_lowercase();
    if head == "pt" || head.starts_with("pt-") {
        Some("pt-BR")
    } else if head == "es" || head.starts_with("es-") {
        Some("es-ES")
    } else if head == "en" || head.starts_with("en-") {
        Some("en-US")
    } else {
        None
    }
}

#[must_use]
pub fn json_str(obj: &Value, key: &str, default_val: &str) -> String {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_val)
        .to_string()
}

#[must_use]
pub fn json_u64(obj: &Value, key: &str, default_val: u64) -> u64 {
    obj.get(key).and_then(Value::as_u64).unwrap_or(default_val)
}

#[must_use]
pub fn json_i64(obj: &Value, key: &str, default_val: i64) -> i64 {
    obj.get(key).and_then(Value::as_i64).unwrap_or(default_val)
}

#[must_use]
pub fn parse_int_auto(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

#[must_use]
pub fn parse_scancode_csv(csv: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for tok in csv.split(',') {
        if let Some(val) = parse_int_auto(tok) && !out.contains(&val) {
            out.push(val);
        }
    }
    out
}

#[must_use]
pub fn find_soc_family<'a>(constants: &'a Value, soc_or_compat: &str) -> Option<&'a str> {
    let low = soc_or_compat.trim().to_ascii_lowercase();
    if low.is_empty() {
        return None;
    }
    let arr = constants.get("soc_profiles")?.as_array()?;
    for item in arr {
        let fam = item.get("family").and_then(Value::as_str)?;
        if fam.eq_ignore_ascii_case(&low) {
            return Some(fam);
        }
        if let Some(hints) = item.get("compatible_hints").and_then(Value::as_array)
            && hints
                .iter()
                .filter_map(Value::as_str)
                .any(|h| low.contains(&h.to_ascii_lowercase()))
        {
            return Some(fam);
        }
    }
    None
}

#[must_use]
pub fn is_rk322x_family_str(soc_or_compat: &str, constants: Option<&Value>) -> bool {
    let trimmed = soc_or_compat.trim();
    if trimmed.is_empty() {
        return true;
    }
    if let Some(c) = constants
        && let Some(fam) = find_soc_family(c, trimmed)
    {
        return fam == "rk322x";
    }
    let low = trimmed.to_ascii_lowercase();
    low.starts_with("rk322") || low.contains("rockchip,rk322")
}
