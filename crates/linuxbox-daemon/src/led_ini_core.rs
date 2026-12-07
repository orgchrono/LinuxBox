//! Pure FCIS LED INI config patch validation, preset catalog, and INI serializer.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

pub use crate::led_config_core::{VALID_EFFECTS, VALID_EFFECT_SPEEDS};
use crate::led_config_core::{
    DEFAULT_SEMANTICS, LedConfig, SEMANTIC_ROLE_ORDER, parse_ini_sections_ordered,
};
use crate::led_effects_core::parse_semantic_target;
use crate::led_state_core::state_group;

pub const VALID_POWER_MODES: &[&str] = &[
    "green_pure", "light_green_mix", "lime_mix", "lime", "yellow", "orange", "red_weak", "red_strong",
    "breathe", "red_standby", "power_off", "off",
];
pub const VALID_NET_MODES: &[&str] = &[
    "activity", "activity_orange", "solid_green", "solid", "solid_lime", "solid_yellow", "solid_orange",
    "solid_red_weak", "solid_red_strong", "solid_red", "net_green", "net_lime", "net_yellow", "net_orange",
    "net_red_weak", "net_red_strong", "net_off", "off",
];

#[derive(Debug, Clone)]
pub struct LedPresetMeta {
    pub description: &'static str,
    pub intensity_pct: Option<i32>,
    pub standby_intensity_pct: Option<i32>,
    pub semantics: Vec<(&'static str, &'static str)>,
}

pub fn default_presets() -> BTreeMap<&'static str, LedPresetMeta> {
    let with_overrides = |ov: &[(&'static str, &'static str)]| -> Vec<(&'static str, &'static str)> {
        let mut map: BTreeMap<&'static str, &'static str> = DEFAULT_SEMANTICS.iter().copied().collect();
        for &(k, v) in ov {
            map.insert(k, v);
        }
        map.into_iter().collect()
    };

    BTreeMap::from([
        ("standard", LedPresetMeta {
            description: "Balanced default: green/lime/orange Power, subtle red_weak standby; Ethernet (green) vs Wi-Fi (lime) with TX/RX blink.",
            intensity_pct: None,
            standby_intensity_pct: None,
            semantics: DEFAULT_SEMANTICS.to_vec(),
        }),
        ("cinema", LedPresetMeta {
            description: "Living room / TV: disables TX/RX blinking while keeping solid status colors and red_weak standby.",
            intensity_pct: None,
            standby_intensity_pct: None,
            semantics: with_overrides(&[("booting", "green"), ("net_eth_txrx", "net_green"), ("net_wifi_txrx", "net_lime")]),
        }),
        ("stealth", LedPresetMeta {
            description: "Discreet / Bedroom: turns off Power (online & standby) and Net in normal use; illuminates only on busy, warning, link error, or shutdown.",
            intensity_pct: None,
            standby_intensity_pct: None,
            semantics: with_overrides(&[
                ("booting", "green"), ("online", "off"), ("standby", "off"),
                ("net_eth_idle", "net_off"), ("net_eth_txrx", "net_off"),
                ("net_wifi_idle", "net_off"), ("net_wifi_txrx", "net_off"),
            ]),
        }),
        ("night_dim", LedPresetMeta {
            description: "Soft night mode: no blinking and 35% global intensity while keeping standby red_weak readable.",
            intensity_pct: Some(35),
            standby_intensity_pct: Some(100),
            semantics: with_overrides(&[("booting", "green"), ("net_eth_txrx", "net_green"), ("net_wifi_txrx", "net_lime"), ("standby", "red_weak")]),
        }),
        ("diagnostic", LedPresetMeta {
            description: "Diagnostic: highlights busy, warning, net_degraded, and net_down with blinking.",
            intensity_pct: None,
            standby_intensity_pct: None,
            semantics: with_overrides(&[
                ("busy", "blink:lime"), ("warning", "blink:orange"),
                ("net_degraded", "blink:net_orange"), ("net_down", "blink:net_red_strong"),
            ]),
        }),
    ])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandbyIntensityPatch {
    Clear,
    Set(i32),
}

#[derive(Debug, Default)]
pub struct ValidatedLedPatch {
    pub preset: Option<String>,
    pub power_mode: Option<String>,
    pub net_mode: Option<String>,
    pub intensity_pct: Option<i32>,
    pub standby_intensity_pct: Option<StandbyIntensityPatch>,
    pub effect: Option<String>,
    pub effect_speed: Option<String>,
    pub semantics: BTreeMap<String, String>,
    pub power_state: Option<String>,
}

fn parse_pct(val: &Value, label: &str) -> Result<i32, String> {
    if val.is_boolean() {
        return Err(format!("Invalid boolean for {label}"));
    }
    let num = match val {
        Value::Number(n) => n.as_i64().ok_or_else(|| format!("Invalid {label}"))?,
        Value::String(s) => s.trim().parse::<i64>().map_err(|_| format!("Invalid {label}: {s}"))?,
        _ => return Err(format!("Invalid {label}")),
    };
    if !(5..=100).contains(&num) {
        return Err(format!("{label} out of range 5..100: {num}"));
    }
    Ok(i32::try_from(num).unwrap_or(100))
}

fn parse_semantics_patch(cfg: &LedConfig, sem_val: &Value, out: &mut ValidatedLedPatch) -> Result<(), String> {
    let sem_obj = sem_val.as_object().ok_or("semantics must be a JSON object.")?;
    for (rk, rv) in sem_obj {
        if !SEMANTIC_ROLE_ORDER.contains(&rk.as_str()) {
            return Err(format!("Unknown semantic role: {rk}"));
        }
        let tv = rv.as_str().unwrap_or("").trim().to_ascii_lowercase();
        if tv.is_empty() {
            return Err(format!("Empty target for {rk}"));
        }
        let (base, _) = parse_semantic_target(&tv);
        if !cfg.states.is_empty() {
            if !cfg.states.contains_key(base) {
                return Err(format!("State '{base}' missing in [state.*] for {rk}"));
            }
            let grp = state_group(cfg, base);
            if (rk.starts_with("net_") && !matches!(grp, "net" | "all"))
                || (!rk.starts_with("net_") && !matches!(grp, "power" | "all"))
            {
                return Err(format!("State '{base}' ({grp}) incompatible with role {rk}"));
            }
        }
        out.semantics.insert(rk.clone(), tv);
    }
    Ok(())
}

pub fn validate_leds_patch(cfg: &LedConfig, patch: &Value) -> Result<ValidatedLedPatch, String> {
    let obj = patch.as_object().ok_or_else(|| "Payload must be a JSON object.".to_string())?;
    let allowed: BTreeSet<&str> = [
        "preset", "power_mode", "net_mode", "intensity_pct", "standby_intensity_pct",
        "effect", "effect_speed", "semantics", "power_state",
    ].into_iter().collect();
    for k in obj.keys() {
        if !allowed.contains(k.as_str()) {
            return Err(format!("Disallowed field: {k}"));
        }
    }

    let presets = default_presets();
    let mut out = ValidatedLedPatch::default();

    if let Some(v) = obj.get("preset").filter(|v| !v.is_null()) {
        let pval = v.as_str().ok_or("preset must be string")?.trim().to_ascii_lowercase();
        if !presets.contains_key(pval.as_str()) {
            return Err(format!("Unknown preset: {pval}"));
        }
        out.preset = Some(pval);
    }
    if let Some(v) = obj.get("power_mode").filter(|v| !v.is_null()) {
        let pm = v.as_str().ok_or("power_mode must be string")?.trim().to_ascii_lowercase();
        let valid_state = cfg.states.contains_key(&pm) && matches!(state_group(cfg, &pm), "power" | "all");
        if !VALID_POWER_MODES.contains(&pm.as_str()) && !valid_state {
            return Err(format!("Invalid power_mode: {pm}"));
        }
        out.power_mode = Some(pm);
    }
    if let Some(v) = obj.get("net_mode").filter(|v| !v.is_null()) {
        let nm = v.as_str().ok_or("net_mode must be string")?.trim().to_ascii_lowercase();
        let valid_state = cfg.states.contains_key(&nm) && matches!(state_group(cfg, &nm), "net" | "all");
        if !VALID_NET_MODES.contains(&nm.as_str()) && !valid_state {
            return Err(format!("Invalid net_mode: {nm}"));
        }
        out.net_mode = Some(nm);
    }
    if let Some(v) = obj.get("intensity_pct").filter(|v| !v.is_null()) {
        out.intensity_pct = Some(parse_pct(v, "intensity_pct")?);
    }
    if let Some(v) = obj.get("standby_intensity_pct") {
        let is_clear = v.is_null()
            || v.as_str().is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "" | "auto" | "none"));
        out.standby_intensity_pct = Some(if is_clear {
            StandbyIntensityPatch::Clear
        } else {
            StandbyIntensityPatch::Set(parse_pct(v, "standby_intensity_pct")?)
        });
    }
    if let Some(v) = obj.get("effect").filter(|v| !v.is_null()) {
        let raw_ef = v.as_str().ok_or("effect must be string")?.trim().to_ascii_lowercase();
        let ef = match raw_ef.as_str() {
            "mali" | "tricolor_wave" | "semaphor" => "semaphore".to_string(),
            "natal" | "christmas" => "xmas".to_string(),
            _ => raw_ef,
        };
        if !VALID_EFFECTS.contains(&ef.as_str()) {
            return Err(format!("Unknown effect: {ef}"));
        }
        out.effect = Some(ef);
    }
    if let Some(v) = obj.get("effect_speed").filter(|v| !v.is_null()) {
        let es = v.as_str().ok_or("effect_speed must be string")?.trim().to_ascii_lowercase();
        if !VALID_EFFECT_SPEEDS.contains(&es.as_str()) {
            return Err(format!("Invalid speed: {es}"));
        }
        out.effect_speed = Some(es);
    }
    if let Some(v) = obj.get("semantics").filter(|v| !v.is_null()) {
        parse_semantics_patch(cfg, v, &mut out)?;
    }
    if let Some(v) = obj.get("power_state").filter(|v| !v.is_null()) {
        let ps = v.as_str().ok_or("power_state must be string")?.trim().to_ascii_lowercase();
        let ps_norm = match ps.as_str() {
            "online" => "wake",
            "all_off" => "night",
            other => other,
        };
        if !matches!(ps_norm, "booting" | "wake" | "busy" | "warning" | "standby" | "shutdown" | "night") {
            return Err(format!("Invalid power_state: {ps}"));
        }
        out.power_state = Some(ps_norm.to_string());
    }
    Ok(out)
}

pub fn apply_patch_to_ini_str(raw_ini: &str, patch: &ValidatedLedPatch) -> String {
    let (mut order, mut sections) = parse_ini_sections_ordered(raw_ini);
    for req in ["global", "semantics"] {
        if !sections.contains_key(req) {
            order.push(req.to_string());
            sections.insert(req.to_string(), BTreeMap::new());
        }
    }

    let presets = default_presets();
    if let Some(ref pkey) = patch.preset && let Some(meta) = presets.get(pkey.as_str()) {
        let glob = sections.get_mut("global").unwrap();
        let prev = glob.get("preset").map_or_else(|| "standard".into(), |s| s.trim().to_ascii_lowercase());
        glob.insert("preset".into(), pkey.clone());
        if patch.intensity_pct.is_none() {
            if let Some(ip) = meta.intensity_pct {
                glob.insert("intensity_pct".into(), ip.to_string());
            } else if prev == "night_dim" && glob.get("intensity_pct").is_some_and(|s| s.trim() == "35") {
                glob.insert("intensity_pct".into(), "100".into());
            }
        }
        if patch.standby_intensity_pct.is_none() {
            if let Some(sip) = meta.standby_intensity_pct {
                glob.insert("standby_intensity_pct".into(), sip.to_string());
            } else if prev == "night_dim" && glob.get("standby_intensity_pct").is_some_and(|s| s.trim() == "100") {
                glob.remove("standby_intensity_pct");
            }
        }
        let sem = sections.get_mut("semantics").unwrap();
        for &(rk, tv) in &meta.semantics {
            sem.insert(rk.to_string(), tv.to_string());
        }
    }

    let glob = sections.get_mut("global").unwrap();
    if let Some(ref pm) = patch.power_mode { glob.insert("power_mode".into(), pm.clone()); }
    if let Some(ref nm) = patch.net_mode { glob.insert("net_mode".into(), nm.clone()); }
    if let Some(ip) = patch.intensity_pct { glob.insert("intensity_pct".into(), ip.to_string()); }
    if let Some(sip) = patch.standby_intensity_pct {
        match sip {
            StandbyIntensityPatch::Set(v) => { glob.insert("standby_intensity_pct".into(), v.to_string()); }
            StandbyIntensityPatch::Clear => { glob.remove("standby_intensity_pct"); }
        }
    }
    if let Some(ref ef) = patch.effect {
        glob.insert("effect".into(), ef.clone());
        if ef == "solid" && patch.power_mode.is_none() && glob.get("power_mode").is_some_and(|s| s.trim().eq_ignore_ascii_case("breathe")) {
            glob.insert("power_mode".into(), "green_pure".into());
        }
    }
    if let Some(ref es) = patch.effect_speed { glob.insert("effect_speed".into(), es.clone()); }

    let sem = sections.get_mut("semantics").unwrap();
    for (rk, tv) in &patch.semantics {
        sem.insert(rk.clone(), tv.clone());
    }

    let mut out = String::new();
    for sec_name in order {
        out.push('[');
        out.push_str(&sec_name);
        out.push_str("]\n");
        if let Some(kvs) = sections.get(&sec_name) {
            for (k, v) in kvs {
                out.push_str(k);
                out.push_str(" = ");
                out.push_str(v);
                out.push('\n');
            }
        }
        out.push('\n');
    }
    out
}

pub fn serialize_presets_json() -> Value {
    let mut map = serde_json::Map::new();
    for (name, meta) in default_presets() {
        let mut sem_obj = serde_json::Map::new();
        for &(k, v) in &meta.semantics {
            sem_obj.insert(k.to_string(), json!(v));
        }
        map.insert(name.to_string(), json!({
            "description": meta.description,
            "intensity_pct": meta.intensity_pct,
            "standby_intensity_pct": meta.standby_intensity_pct,
            "semantics": sem_obj,
        }));
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_config_core::parse_led_config_str;

    #[test]
    fn validates_and_roundtrips_ini_preserving_hardware_sections() {
        let raw = "[global]\npreset = standard\npower_mode = green_pure\nnet_mode = activity\nintensity_pct = 100\n\n[state.green]\ngroup = power\npins = gpiochip3:21=high@40\n";
        let cfg = parse_led_config_str(raw, "RK3229");
        let patch = validate_leds_patch(&cfg, &json!({"preset": "night_dim", "effect": "breathe"})).unwrap();
        let next = apply_patch_to_ini_str(raw, &patch);
        assert!(next.contains("preset = night_dim"));
        assert!(next.contains("intensity_pct = 35"));
        assert!(next.contains("effect = breathe"));
        assert!(next.contains("[state.green]"));
        assert!(next.contains("pins = gpiochip3:21=high@40"));

        let night_ruby = validate_leds_patch(
            &cfg,
            &json!({
                "preset": "night_dim",
                "power_mode": "red_weak",
                "net_mode": "off",
                "intensity_pct": 35,
                "standby_intensity_pct": 100,
                "effect": "solid",
                "power_state": "wake"
            }),
        )
        .unwrap();
        let applied = apply_patch_to_ini_str(raw, &night_ruby);
        assert!(applied.contains("net_mode = off"));
        assert!(applied.contains("power_mode = red_weak"));
        assert!(applied.contains("standby_intensity_pct = 100"));

        let wave_patch = validate_leds_patch(&cfg, &json!({"effect": "mali"})).unwrap();
        let wave_ini = apply_patch_to_ini_str(raw, &wave_patch);
        assert_eq!(parse_led_config_str(&wave_ini, "RK3229").effect, "semaphore");

        let flag_patch = validate_leds_patch(&cfg, &json!({"effect": "mali_flag"})).unwrap();
        let flag_ini = apply_patch_to_ini_str(raw, &flag_patch);
        assert_eq!(parse_led_config_str(&flag_ini, "RK3229").effect, "mali_flag");

        let xmas_patch = validate_leds_patch(&cfg, &json!({"effect": "natal"})).unwrap();
        let xmas_ini = apply_patch_to_ini_str(raw, &xmas_patch);
        assert_eq!(parse_led_config_str(&xmas_ini, "RK3229").effect, "xmas");
    }
}
