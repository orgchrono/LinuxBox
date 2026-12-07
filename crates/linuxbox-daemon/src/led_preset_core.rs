//! Pure FCIS LED INI definition, state truth-table, semantics, and schema effect parsers.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::led_config_core::{
    DriveState, EffectDef, LedConfig, LedDef, PinKey, SEMANTIC_ROLE_ORDER, SocGuardrails, StateMeta,
    StatePinEntry, default_semantics, parse_bool, parse_chip_line,
};

fn infer_window_for_role(role: &str) -> &str {
    if role.starts_with("power") {
        "power"
    } else if role.starts_with("net") {
        "net"
    } else if role.starts_with("ir") {
        "ir"
    } else {
        role
    }
}

fn infer_channel_for_role(role: &str) -> &str {
    if role.contains("ok") || role.contains("link") || role.contains("green") {
        "green"
    } else {
        "red"
    }
}

pub(crate) fn parse_led_defs(
    secs: &BTreeMap<String, BTreeMap<String, String>>,
    valid_chips: &BTreeSet<String>,
    max_lines: u32,
    blocked_all: &BTreeSet<PinKey>,
) -> BTreeMap<String, LedDef> {
    let mut leds = BTreeMap::new();
    for (sec_name, m) in secs {
        let Some(role) = sec_name.strip_prefix("led.").map(str::trim).filter(|r| !r.is_empty()) else {
            continue;
        };
        let chip = m.get("chip").map_or("", String::as_str).trim();
        let line = m.get("line").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(u32::MAX);
        let key = (chip.to_string(), line);
        if valid_chips.contains(chip) && line < max_lines && !blocked_all.contains(&key) {
            let active_low = parse_bool(m.get("active_low"));
            let default_off = if active_low { DriveState::High } else { DriveState::Low };
            let window = m
                .get("window")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| infer_window_for_role(role).to_string());
            let channel = m
                .get("channel")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| infer_channel_for_role(role).to_string());
            leds.insert(
                role.to_string(),
                LedDef {
                    label: m.get("label").cloned().unwrap_or_else(|| format!("linuxbox:{role}")),
                    chip: chip.to_string(),
                    line,
                    active_low,
                    window,
                    channel,
                    off_state: m.get("off_state").and_then(|v| DriveState::parse(v)).unwrap_or(default_off),
                    default_duty: m.get("default_duty").and_then(|v| v.parse::<u8>().ok()).filter(|&d| (1..=99).contains(&d)),
                    standby_duty: m.get("standby_duty").and_then(|v| v.parse::<u8>().ok()).filter(|&d| (1..=99).contains(&d)),
                },
            );
        }
    }
    leds
}

pub(crate) fn parse_led_states(
    secs: &BTreeMap<String, BTreeMap<String, String>>,
    valid_chips: &BTreeSet<String>,
    max_lines: u32,
    blocked_all: &BTreeSet<PinKey>,
) -> (BTreeMap<String, Vec<StatePinEntry>>, BTreeMap<String, StateMeta>) {
    let mut states = BTreeMap::new();
    let mut state_meta = BTreeMap::new();
    for (sec_name, m) in secs {
        let Some(state_name) = sec_name.strip_prefix("state.").map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        let def_group = if state_name == "off" || state_name == "all_off" {
            "all"
        } else if state_name.starts_with("net_") {
            "net"
        } else if state_name.starts_with("ir_") {
            "ir"
        } else {
            "power"
        };
        let group = m
            .get("group")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|g| !g.is_empty() && g.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or_else(|| def_group.to_string());
        let color = m
            .get("color")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| state_name.to_string());

        let mut entries = Vec::new();
        let mut seen = BTreeSet::new();
        for item in m.get("pins").map_or("", String::as_str).split(',') {
            let Some((pin_part, st_part)) = item.trim().split_once('=') else { continue };
            let Some(pin) = parse_chip_line(pin_part, valid_chips, max_lines) else { continue };
            let st_raw = st_part.trim().to_ascii_lowercase();
            let (st_tok, duty_val) = if let Some((s_str, d_str)) = st_raw.split_once('@') {
                let st = DriveState::parse(s_str);
                let d_num = d_str
                    .trim()
                    .parse::<u8>()
                    .ok()
                    .filter(|&d| (1..=99).contains(&d) && st == Some(DriveState::High));
                (st, d_num)
            } else {
                (DriveState::parse(&st_raw), None)
            };
            if let Some(st) = st_tok && !blocked_all.contains(&pin) && seen.insert(pin.clone()) {
                entries.push(StatePinEntry { chip: pin.0, line: pin.1, state: st, duty: duty_val });
            }
        }
        if !entries.is_empty() {
            states.insert(state_name.to_string(), entries);
            state_meta.insert(state_name.to_string(), StateMeta { group, color });
        }
    }
    (states, state_meta)
}

pub(crate) fn parse_semantics(secs: &BTreeMap<String, BTreeMap<String, String>>) -> BTreeMap<String, String> {
    let mut semantics = default_semantics();
    if let Some(sem_sec) = secs.get("semantics") {
        for &role_key in SEMANTIC_ROLE_ORDER {
            let mut val = sem_sec.get(role_key).map_or_default(|s| s.trim().to_ascii_lowercase());
            if val.is_empty() && role_key == "net_eth_idle" {
                val = sem_sec.get("net_idle").map_or_default(|s| s.trim().to_ascii_lowercase());
            } else if val.is_empty() && role_key == "net_eth_txrx" {
                val = sem_sec.get("net_txrx").map_or_default(|s| s.trim().to_ascii_lowercase());
            }
            if !val.is_empty() {
                semantics.insert(role_key.to_string(), val);
            }
        }
        if let Some(ltv) = sem_sec.get("linuxtv") && !ltv.trim().is_empty() {
            semantics.insert("linuxtv".to_string(), ltv.trim().to_ascii_lowercase());
        }
    }
    semantics
}

fn split_csv(raw: Option<&String>) -> Vec<String> {
    raw.map_or_else(Vec::new, |s| {
        s.split(',').map(|t| t.trim().to_ascii_lowercase()).filter(|t| !t.is_empty()).collect()
    })
}

struct LegacyEffectSeed<'a> {
    name: &'a str,
    kind: &'a str,
    colors: &'a [&'a str],
    sc: &'a [&'a str],
    wc: &'a [(&'a str, &'a str)],
    rate: f64,
    off: f64,
}

fn default_effect_catalog() -> BTreeMap<String, EffectDef> {
    let list = [
        LegacyEffectSeed { name: "warm_shift", kind: "interpolate", colors: &["green", "lime", "orange", "red_strong"], sc: &["red_weak", "red_strong"], wc: &[], rate: 0.65, off: 0.35 },
        LegacyEffectSeed { name: "semaphore", kind: "interpolate", colors: &["green", "yellow", "red_strong", "yellow"], sc: &["red_weak", "red_strong"], wc: &[], rate: 0.75, off: 1.33 },
        LegacyEffectSeed { name: "mali_flag", kind: "static_windows", colors: &[], sc: &[], wc: &[("power", "green"), ("net", "yellow"), ("ir", "red_strong")], rate: 1.0, off: 0.0 },
        LegacyEffectSeed { name: "candle", kind: "candle_flicker", colors: &["red_strong", "orange", "yellow"], sc: &["red_weak", "red_strong"], wc: &[], rate: 1.0, off: 1.4 },
        LegacyEffectSeed { name: "xmas", kind: "step_cycle", colors: &["green", "red_strong", "yellow", "orange", "lime"], sc: &["red_strong", "red_weak"], wc: &[], rate: 1.6, off: 2.0 },
    ];
    list.into_iter()
        .map(|s| {
            let def = EffectDef {
                kind: s.kind.into(),
                colors: s.colors.iter().map(|c| (*c).to_string()).collect(),
                single_channel_colors: s.sc.iter().map(|c| (*c).to_string()).collect(),
                window_colors: s.wc.iter().map(|&(k, v)| (k.to_string(), v.to_string())).collect(),
                rate: s.rate,
                window_phase_offset: s.off,
            };
            (s.name.to_string(), def)
        })
        .collect()
}

pub(crate) fn parse_effect_defs(secs: &BTreeMap<String, BTreeMap<String, String>>) -> BTreeMap<String, EffectDef> {
    let mut out = default_effect_catalog();
    for (sec_name, m) in secs {
        let Some(name) = sec_name.strip_prefix("effect.").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()) else {
            continue;
        };
        let kind = m.get("kind").map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).unwrap_or_else(|| "interpolate".into());
        let mut window_colors = BTreeMap::new();
        for (k, v) in m {
            if let Some(win) = k.strip_prefix("win_").filter(|w| !w.is_empty()) && !v.trim().is_empty() {
                window_colors.insert(win.to_string(), v.trim().to_ascii_lowercase());
            }
        }
        let rate = m.get("rate").and_then(|s| s.parse::<f64>().ok()).filter(|&v| v.is_finite() && v > 0.0).unwrap_or(1.0);
        let window_phase_offset = m.get("window_phase_offset").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
        out.insert(
            name,
            EffectDef {
                kind,
                colors: split_csv(m.get("colors")),
                single_channel_colors: split_csv(m.get("single_channel_colors")),
                window_colors,
                rate,
                window_phase_offset,
            },
        );
    }
    out
}

fn parse_pin_reasons(
    raw: Option<&String>,
    valid_chips: &BTreeSet<String>,
    max_lines: u32,
) -> BTreeMap<PinKey, String> {
    let mut out = BTreeMap::new();
    if let Some(txt) = raw {
        for tok in txt.split(',') {
            let trimmed = tok.trim();
            if trimmed.is_empty() {
                continue;
            }
            let (pin_s, reason) = trimmed.split_once('|').unwrap_or((trimmed, ""));
            if let Some(pin) = parse_chip_line(pin_s, valid_chips, max_lines) {
                out.insert(pin, reason.trim().to_string());
            }
        }
    }
    out
}

pub(crate) fn parse_soc_guardrails(
    secs: &BTreeMap<String, BTreeMap<String, String>>,
    valid_chips: &BTreeSet<String>,
    max_lines: u32,
) -> SocGuardrails {
    let Some(m) = secs.get("soc_guardrails") else {
        return SocGuardrails::default();
    };
    let critical_bus_reasons = parse_pin_reasons(m.get("critical_bus_pins"), valid_chips, max_lines);
    let probe_blocked = parse_pin_reasons(m.get("probe_blocked_pins"), valid_chips, max_lines);
    let mut known_led_candidates = Vec::new();
    if let Some(raw_k) = m.get("known_led_candidates") {
        for tok in raw_k.split(',') {
            if let Some(pin) = parse_chip_line(tok.trim(), valid_chips, max_lines)
                && !known_led_candidates.contains(&pin)
            {
                known_led_candidates.push(pin);
            }
        }
    }
    SocGuardrails { critical_bus_reasons, probe_blocked, known_led_candidates }
}

/// Populates `guardrails` & `critical_pins` from `/etc/linuxbox/constants.json` `soc_profiles`
/// when `leds.conf` omitted `[soc_guardrails]`.
pub fn apply_constants_json_guardrails(raw_json: &str, soc: &str, cfg: &mut LedConfig) {
    if !cfg.guardrails.is_empty() {
        return;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_json) else { return };
    let low = soc.trim().to_ascii_lowercase();
    let Some(profs) = val.get("soc_profiles").and_then(serde_json::Value::as_array) else { return };
    let Some(prof) = profs.iter().find(|p| {
        p.get("family").and_then(serde_json::Value::as_str).is_some_and(|f| f.eq_ignore_ascii_case(&low))
            || p.get("compatible_hints").and_then(serde_json::Value::as_array).is_some_and(|hs| {
                hs.iter().filter_map(serde_json::Value::as_str).any(|h| low.contains(&h.to_ascii_lowercase()))
            })
    }) else {
        return;
    };
    let read_spec = |arr_key: &str| -> Vec<(PinKey, String)> {
        let mut items = Vec::new();
        if let Some(arr) = prof.get(arr_key).and_then(serde_json::Value::as_array) {
            for item in arr {
                let chip = item.get("chip").and_then(serde_json::Value::as_str).unwrap_or("");
                let line = item.get("line").and_then(serde_json::Value::as_u64).and_then(|v| u32::try_from(v).ok());
                if let Some(ln) = line && cfg.valid_chips.contains(chip) && ln < cfg.max_lines {
                    let reason = item.get("reason").and_then(serde_json::Value::as_str).unwrap_or("").to_string();
                    items.push(((chip.to_string(), ln), reason));
                }
            }
        }
        items
    };
    cfg.guardrails.critical_bus_reasons = read_spec("critical_bus_pins").into_iter().collect();
    cfg.guardrails.probe_blocked = read_spec("probe_blocked_pins").into_iter().collect();
    cfg.guardrails.known_led_candidates = read_spec("known_led_candidates").into_iter().map(|(pin, _)| pin).collect();
    cfg.critical_pins = cfg.guardrails.critical_bus_reasons.keys().cloned().collect();
}
