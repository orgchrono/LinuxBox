//! Pure FCIS LED INI definition, state truth-table, and semantics parsers.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::led_config_core::{
    DriveState, LedDef, PinKey, ROLES, SEMANTIC_ROLE_ORDER, StateMeta, StatePinEntry,
    default_semantics, parse_bool, parse_chip_line,
};

pub(crate) fn parse_led_defs(
    secs: &BTreeMap<String, BTreeMap<String, String>>,
    valid_chips: &BTreeSet<String>,
    max_lines: u32,
    blocked_all: &BTreeSet<PinKey>,
) -> BTreeMap<String, LedDef> {
    let mut leds = BTreeMap::new();
    for &role in ROLES {
        let Some(m) = secs.get(&format!("led.{role}")) else {
            continue;
        };
        let chip = m.get("chip").map_or("", String::as_str).trim();
        let line = m.get("line").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(u32::MAX);
        let key = (chip.to_string(), line);
        if valid_chips.contains(chip) && line < max_lines && !blocked_all.contains(&key) {
            let active_low = parse_bool(m.get("active_low"));
            let default_off = if active_low { DriveState::High } else { DriveState::Low };
            leds.insert(
                role.to_string(),
                LedDef {
                    label: m.get("label").cloned().unwrap_or_else(|| format!("linuxbox:{role}")),
                    chip: chip.to_string(),
                    line,
                    active_low,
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
        } else {
            "power"
        };
        let group = m
            .get("group")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|g| matches!(g.as_str(), "power" | "net" | "all"))
            .unwrap_or_else(|| def_group.to_string());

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
            state_meta.insert(state_name.to_string(), StateMeta { group });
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
