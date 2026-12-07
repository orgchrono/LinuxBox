//! Pure FCIS LED INI config parser, `SoC` pin guardrails, and gamma dimmer math.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::common::is_rk322x_soc;
use crate::led_preset_core::{parse_effect_defs, parse_led_defs, parse_led_states, parse_semantics};

/// Software PWM carrier. 125 Hz prevents flicker while giving wider low-duty windows and lower CPU load.
pub const PWM_HZ: f64 = 125.0;
/// `SCHED_FIFO` priority for the PWM worker (low RT band, below IRQ threads).
pub const PWM_RT_PRIORITY: i32 = 20;
pub const INTENSITY_MIN_PCT: i32 = 5;
pub const INTENSITY_MAX_PCT: i32 = 100;

pub const SEMANTIC_ROLE_ORDER: &[&str] = &[
    "booting",
    "online",
    "busy",
    "warning",
    "standby",
    "shutdown",
    "night",
    "net_eth_idle",
    "net_eth_txrx",
    "net_wifi_idle",
    "net_wifi_txrx",
    "net_degraded",
    "net_down",
    "net_off",
];

pub const VALID_EFFECTS: &[&str] = &[
    "solid", "breathe", "heartbeat", "dual_wave", "warm_shift", "candle", "semaphore", "mali_flag", "xmas",
];
pub const VALID_EFFECT_SPEEDS: &[&str] = &["slow", "normal", "fast"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DriveState {
    High,
    Low,
    Hiz,
}

impl DriveState {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "high" => Some(Self::High),
            "low" => Some(Self::Low),
            "hiz" => Some(Self::Hiz),
            _ => None,
        }
    }
}

pub type PinKey = (String, u32);
pub type DriveTarget = (DriveState, Option<u8>);

#[derive(Debug, Clone)]
pub struct LedDef {
    pub label: String,
    pub chip: String,
    pub line: u32,
    pub active_low: bool,
    pub window: String,
    pub channel: String,
    pub off_state: DriveState,
    pub default_duty: Option<u8>,
    pub standby_duty: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct StatePinEntry {
    pub chip: String,
    pub line: u32,
    pub state: DriveState,
    pub duty: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct StateMeta {
    pub group: String,
    pub color: String,
}

#[derive(Debug, Clone)]
pub struct EffectDef {
    pub kind: String,
    pub colors: Vec<String>,
    pub single_channel_colors: Vec<String>,
    pub window_colors: BTreeMap<String, String>,
    pub rate: f64,
    pub window_phase_offset: f64,
}

#[derive(Debug, Clone, Default)]
pub struct SocGuardrails {
    pub critical_bus_reasons: BTreeMap<PinKey, String>,
    pub probe_blocked: BTreeMap<PinKey, String>,
    pub known_led_candidates: Vec<PinKey>,
}

impl SocGuardrails {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.critical_bus_reasons.is_empty()
            && self.probe_blocked.is_empty()
            && self.known_led_candidates.is_empty()
    }

    #[must_use]
    pub fn is_probe_blocked(&self, pin: &PinKey) -> bool {
        self.critical_bus_reasons.contains_key(pin) || self.probe_blocked.contains_key(pin)
    }
}

#[derive(Debug, Clone)]
pub struct LedConfig {
    pub power_mode: String,
    pub net_mode: String,
    pub intensity_pct: i32,
    pub standby_intensity_pct: Option<i32>,
    pub effect: String,
    pub effect_speed: String,
    pub protected: BTreeSet<PinKey>,
    pub critical_pins: BTreeSet<PinKey>,
    pub guardrails: SocGuardrails,
    pub valid_chips: BTreeSet<String>,
    pub max_lines: u32,
    pub leds: BTreeMap<String, LedDef>,
    pub states: BTreeMap<String, Vec<StatePinEntry>>,
    pub state_meta: BTreeMap<String, StateMeta>,
    pub semantics: BTreeMap<String, String>,
    pub effects: BTreeMap<String, EffectDef>,
}

pub const DEFAULT_SEMANTICS: &[(&str, &str)] = &[
    ("booting", "blink:green"),
    ("online", "green"),
    ("busy", "lime"),
    ("warning", "orange"),
    ("standby", "red_weak"),
    ("shutdown", "red_strong"),
    ("night", "off"),
    ("net_eth_idle", "net_green"),
    ("net_eth_txrx", "blink:net_green"),
    ("net_wifi_idle", "net_lime"),
    ("net_wifi_txrx", "blink:net_lime"),
    ("net_degraded", "net_orange"),
    ("net_down", "net_red_strong"),
    ("net_off", "net_off"),
];

pub fn default_semantics() -> BTreeMap<String, String> {
    DEFAULT_SEMANTICS
        .iter()
        .map(|&(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

pub fn valid_chips_for_soc(is_rk322x: bool) -> BTreeSet<String> {
    let count = if is_rk322x { 4 } else { 8 };
    (0..count).map(|i| format!("gpiochip{i}")).collect()
}

pub fn parse_chip_line(spec: &str, valid_chips: &BTreeSet<String>, max_lines: u32) -> Option<PinKey> {
    let (chip_s, line_s) = spec.split_once(':')?;
    let chip = chip_s.trim();
    if !valid_chips.contains(chip) {
        return None;
    }
    let line = line_s.trim().parse::<u32>().ok()?;
    if line >= max_lines {
        return None;
    }
    Some((chip.to_string(), line))
}

pub fn parse_ini_sections_ordered(
    raw: &str,
) -> (Vec<String>, BTreeMap<String, BTreeMap<String, String>>) {
    let mut order = Vec::new();
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut cur = String::new();
    for line_raw in raw.lines() {
        let trimmed = line_raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            cur = trimmed[1..trimmed.len() - 1].trim().to_string();
            if !out.contains_key(&cur) {
                order.push(cur.clone());
                out.insert(cur.clone(), BTreeMap::new());
            }
            continue;
        }
        if !cur.is_empty()
            && let Some((k, v)) = trimmed.split_once('=')
        {
            out.entry(cur.clone())
                .or_default()
                .insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    (order, out)
}

pub fn parse_ini_sections(raw: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    parse_ini_sections_ordered(raw).1
}

pub fn parse_bool(s: Option<&String>) -> bool {
    s.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
}

pub fn parse_led_config_str(raw: &str, eff_soc: &str) -> LedConfig {
    let rk322x = is_rk322x_soc(Some(eff_soc));
    let valid_chips = valid_chips_for_soc(rk322x);
    let max_lines = if rk322x { 32 } else { 256 };

    let secs = parse_ini_sections(raw);
    let empty_map = BTreeMap::new();
    let global = secs.get("global").unwrap_or(&empty_map);
    let guardrails = crate::led_preset_core::parse_soc_guardrails(&secs, &valid_chips, max_lines);
    let critical_pins: BTreeSet<PinKey> = guardrails.critical_bus_reasons.keys().cloned().collect();

    let mut protected = BTreeSet::new();
    if let Some(raw_pins) = secs.get("protected").and_then(|m| m.get("pins")) {
        for tok in raw_pins.split(',') {
            if let Some(pin) = parse_chip_line(tok.trim(), &valid_chips, max_lines) {
                protected.insert(pin);
            }
        }
    }
    let blocked_all: BTreeSet<PinKey> = protected.union(&critical_pins).cloned().collect();

    let leds = parse_led_defs(&secs, &valid_chips, max_lines, &blocked_all);
    let (states, state_meta) = parse_led_states(&secs, &valid_chips, max_lines, &blocked_all);
    let semantics = parse_semantics(&secs);
    let effects = parse_effect_defs(&secs);

    let intensity_pct = global
        .get("intensity_pct")
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(100)
        .clamp(INTENSITY_MIN_PCT, INTENSITY_MAX_PCT);
    let standby_intensity_pct = global
        .get("standby_intensity_pct")
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map(|v| v.clamp(INTENSITY_MIN_PCT, INTENSITY_MAX_PCT));
    let effect = global
        .get("effect")
        .map(|s| match s.trim().to_ascii_lowercase().as_str() {
            "mali" | "tricolor_wave" | "semaphor" => "semaphore".to_string(),
            "natal" | "christmas" => "xmas".to_string(),
            other => other.to_string(),
        })
        .filter(|e| VALID_EFFECTS.contains(&e.as_str()))
        .unwrap_or_else(|| "solid".to_string());
    let effect_speed = global
        .get("effect_speed")
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| VALID_EFFECT_SPEEDS.contains(&s.as_str()))
        .unwrap_or_else(|| "normal".to_string());

    LedConfig {
        power_mode: global
            .get("power_mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "green_pure".to_string()),
        net_mode: global
            .get("net_mode")
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "activity".to_string()),
        intensity_pct,
        standby_intensity_pct,
        effect,
        effect_speed,
        protected,
        critical_pins,
        guardrails,
        valid_chips,
        max_lines,
        leds,
        states,
        state_meta,
        semantics,
        effects,
    }
}
