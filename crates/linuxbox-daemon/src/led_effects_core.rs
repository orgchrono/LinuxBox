//! Pure FCIS LED animation effects and network health evaluator.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::led_config_core::{
    DriveState, DriveTarget, INTENSITY_MAX_PCT, INTENSITY_MIN_PCT, LedConfig, PinKey,
};

const LED_GAMMA: f64 = 2.0;

#[allow(clippy::cast_possible_truncation)] // Scaled duty percentages are strictly clamped inside 0..=100
fn round_duty_i32(v: f64) -> i32 {
    v.round().clamp(0.0, 100.0) as i32
}

pub fn compute_effective_drive(state: DriveState, base_duty: Option<u8>, intensity_pct: i32) -> DriveTarget {
    if state != DriveState::High {
        return (state, None);
    }
    let pct = intensity_pct.clamp(INTENSITY_MIN_PCT, INTENSITY_MAX_PCT);
    let base = i32::from(base_duty.unwrap_or(100).clamp(1, 100));
    let scale = if pct < INTENSITY_MAX_PCT {
        (f64::from(pct) / 100.0).powf(LED_GAMMA)
    } else {
        1.0
    };
    let eff = round_duty_i32(f64::from(base) * scale);
    if eff >= 100 {
        (DriveState::High, None)
    } else {
        (DriveState::High, Some(u8::try_from(eff.clamp(1, 99)).unwrap_or(99)))
    }
}

pub fn effective_effect(cfg: &LedConfig) -> String {
    if cfg.effect != "solid" {
        return cfg.effect.clone();
    }
    if cfg.power_mode == "breathe" {
        return "breathe".to_string();
    }
    "solid".to_string()
}

pub fn scale_pin_target(spec: DriveTarget, scale: f64) -> DriveTarget {
    let (st, duty) = spec;
    if st != DriveState::High {
        return (st, None);
    }
    let base = i32::from(duty.unwrap_or(100));
    let scaled = round_duty_i32(f64::from(base) * scale.max(0.0));
    if scaled >= 100 {
        (DriveState::High, None)
    } else {
        (DriveState::High, Some(u8::try_from(scaled.clamp(1, 99)).unwrap_or(99)))
    }
}

pub fn parse_semantic_target(spec: &str) -> (&str, bool) {
    let s = spec.trim();
    if let Some(rest) = s.strip_prefix("blink:") {
        (rest.trim(), true)
    } else {
        (s, false)
    }
}

#[derive(Debug, Clone)]
pub struct NetIfaceInfo {
    pub kind: String,
    pub carrier: bool,
    pub operstate: String,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct NetHealth {
    pub status: String,
    pub transport: String,
    pub active_iface: String,
    pub carrier: bool,
    pub has_ipv4: bool,
    pub active_bytes: u64,
}

pub fn resolve_activity_power_candidates(
    activity: &str,
    linuxtv_active: bool,
) -> &'static [&'static str] {
    match (linuxtv_active, activity) {
        (_, "boot") | (true, "playing") => &["green", "lime"],
        (true, "paused") => &["yellow", "lime", "orange"],
        (true, "loading") => &["yellow", "lime", "green"],
        (true, "idle") => &["orange", "yellow", "lime"],
        (false, "loading") => &["lime", "yellow", "green"],
        (false, "idle") => &["orange", "lime", "green"],
        _ => &["lime", "green"],
    }
}

fn collect_effect_pins(cfg: &LedConfig) -> (Option<PinKey>, Option<PinKey>, Vec<PinKey>, Vec<PinKey>) {
    let blocked: BTreeSet<PinKey> = cfg.protected.union(&cfg.critical_pins).cloned().collect();
    let led_key = |role: &str| -> Option<PinKey> {
        let l = cfg.leds.get(role)?;
        let k = (l.chip.clone(), l.line);
        (!blocked.contains(&k)).then_some(k)
    };
    let p_ok = led_key("power_ok");
    let p_st = led_key("power_standby");
    let n_lk = led_key("net_link");
    let n_er = led_key("net_err");
    let power_pins: Vec<PinKey> = [p_ok.clone(), p_st.clone()].into_iter().flatten().collect();
    let net_pins: Vec<PinKey> = [n_lk, n_er].into_iter().flatten().collect();
    (p_ok, p_st, power_pins, net_pins)
}

fn floor_pwm_target(t: DriveTarget) -> DriveTarget {
    match t {
        (DriveState::High, Some(d)) if d < 3 => (DriveState::High, Some(3)),
        other => other,
    }
}

fn apply_dual_wave_pins(
    out: &mut BTreeMap<PinKey, DriveTarget>,
    power_pins: &[PinKey],
    net_pins: &[PinKey],
    t: f64,
) {
    // Slow complementary crossfade (~3.3 s period): neither window drops below 30%, so nothing flashes.
    let c = (t * 1.9).cos();
    let wp = 0.30 + 0.70 * (0.5 + 0.5 * c);
    let wn = 0.30 + 0.70 * (0.5 - 0.5 * c);
    for k in power_pins {
        if let Some(&spec) = out.get(k) {
            out.insert(k.clone(), floor_pwm_target(scale_pin_target(spec, wp)));
        }
    }
    for k in net_pins {
        if let Some(&spec) = out.get(k) {
            out.insert(k.clone(), floor_pwm_target(scale_pin_target(spec, wn)));
        }
    }
}

fn set_pin_duty(
    out: &mut BTreeMap<PinKey, DriveTarget>,
    pin: Option<PinKey>,
    duty: i32,
    cap_at_99: bool,
    intensity_pct: i32,
) {
    let Some(k) = pin else { return };
    let target = if duty <= 0 {
        (DriveState::Low, None)
    } else if duty >= 100 && !cap_at_99 {
        compute_effective_drive(DriveState::High, None, intensity_pct)
    } else {
        compute_effective_drive(
            DriveState::High,
            Some(u8::try_from(duty.clamp(1, 99)).unwrap_or(99)),
            intensity_pct,
        )
    };
    out.insert(k, target);
}

fn interpolate_rg_track(
    out: &mut BTreeMap<PinKey, DriveTarget>,
    green_pin: Option<PinKey>,
    red_pin: Option<PinKey>,
    anchors: &[(f64, f64); 4],
    phase: f64,
    intensity_pct: i32,
) {
    let pos = phase.rem_euclid(4.0);
    let idx = if pos < 1.0 { 0 } else if pos < 2.0 { 1 } else if pos < 3.0 { 2 } else { 3 };
    let frac = pos - pos.floor();
    let (g0, r0) = anchors[idx];
    let (g1, r1) = anchors[(idx + 1) % 4];
    set_pin_duty(out, green_pin, round_duty_i32(g0 + (g1 - g0) * frac), true, intensity_pct);
    set_pin_duty(out, red_pin, round_duty_i32(r0 + (r1 - r0) * frac), false, intensity_pct);
}

pub fn apply_ir_ack_pulse(cfg: &LedConfig, mut out: BTreeMap<PinKey, DriveTarget>) -> BTreeMap<PinKey, DriveTarget> {
    let (p_ok, p_st, _, _) = collect_effect_pins(cfg);
    let max_g = i32::from(cfg.leds.get("power_ok").and_then(|l| l.default_duty).unwrap_or(35)).clamp(15, 99);
    set_pin_duty(&mut out, p_ok, max_g, true, cfg.intensity_pct);
    set_pin_duty(&mut out, p_st, 28, false, cfg.intensity_pct);
    out
}

pub fn apply_loading_dual_pulse(
    cfg: &LedConfig,
    mut out: BTreeMap<PinKey, DriveTarget>,
    phase_sec: f64,
) -> BTreeMap<PinKey, DriveTarget> {
    let (_, _, power_pins, net_pins) = collect_effect_pins(cfg);
    apply_dual_wave_pins(&mut out, &power_pins, &net_pins, phase_sec.max(0.0));
    out
}

pub fn apply_effect_modulation(
    cfg: &LedConfig,
    mut out: BTreeMap<PinKey, DriveTarget>,
    phase_sec: f64,
) -> BTreeMap<PinKey, DriveTarget> {
    let eff = effective_effect(cfg);
    if eff == "solid" {
        return out;
    }
    let spd_mult = match cfg.effect_speed.as_str() {
        "slow" => 0.6,
        "fast" => 1.65,
        _ => 1.0,
    };
    let t = phase_sec.max(0.0) * spd_mult;
    let (p_ok, p_st, power_pins, net_pins) = collect_effect_pins(cfg);

    match eff.as_str() {
        "breathe" => {
            let scale = 0.12 + 0.88 * 0.5 * (1.0 - (t * 1.8).cos());
            for k in &power_pins {
                if let Some(&spec) = out.get(k) {
                    out.insert(k.clone(), scale_pin_target(spec, scale));
                }
            }
        }
        "heartbeat" => {
            let u = (t % 1.35) / 1.35;
            let e1 = (-((u - 0.12) / 0.045).powi(2)).exp();
            let e2 = 0.78 * (-((u - 0.30) / 0.055).powi(2)).exp();
            let scale = 0.10 + 0.90 * e1.max(e2);
            for k in &power_pins {
                if let Some(&spec) = out.get(k) {
                    out.insert(k.clone(), scale_pin_target(spec, scale));
                }
            }
        }
        "dual_wave" => apply_dual_wave_pins(&mut out, &power_pins, &net_pins, t),
        "warm_shift" => {
            let max_g = f64::from(cfg.leds.get("power_ok").and_then(|l| l.default_duty).unwrap_or(35));
            let anchors = [(max_g, 0.0), (max_g, 100.0), (12.0, 100.0), (0.0, 100.0)];
            interpolate_rg_track(&mut out, p_ok, p_st, &anchors, t * 0.65, cfg.intensity_pct);
        }
        "mali" => {
            let p_g = f64::from(cfg.leds.get("power_ok").and_then(|l| l.default_duty).unwrap_or(35));
            let n_g = f64::from(cfg.leds.get("net_link").and_then(|l| l.default_duty).unwrap_or(25));
            let p_anc = [(p_g, 0.0), (p_g * 0.72, 100.0), (0.0, 100.0), (p_g * 0.72, 100.0)];
            let n_anc = [(n_g, 0.0), (n_g * 0.72, 90.0), (0.0, 100.0), (n_g * 0.72, 90.0)];
            interpolate_rg_track(&mut out, p_ok, p_st, &p_anc, t * 0.75, cfg.intensity_pct);
            let n_lk = cfg.leds.get("net_link").map(|l| (l.chip.clone(), l.line)).filter(|k| net_pins.contains(k));
            let n_er = cfg.leds.get("net_err").map(|l| (l.chip.clone(), l.line)).filter(|k| net_pins.contains(k));
            interpolate_rg_track(&mut out, n_lk, n_er, &n_anc, t * 0.75 + 1.33, cfg.intensity_pct);
        }
        "candle" => {
            let f = (0.5
                + 0.28 * (t * 3.7).sin()
                + 0.14 * (t * 7.9 + 1.1).sin()
                + 0.08 * (t * 13.3 + 2.4).sin())
            .clamp(0.0, 1.0);
            let r_duty = round_duty_i32(52.0 + 48.0 * f);
            let g_duty = round_duty_i32(2.0 + 12.0 * f.powf(1.4));
            set_pin_duty(&mut out, p_st, r_duty, false, cfg.intensity_pct);
            set_pin_duty(&mut out, p_ok, g_duty, true, cfg.intensity_pct);
        }
        _ => {}
    }
    out
}

pub fn evaluate_net_health(
    ifaces: &BTreeMap<String, NetIfaceInfo>,
    ipv4_ifaces: Option<&BTreeSet<String>>,
    routes: Option<&[String]>,
) -> NetHealth {
    let mut healthy: Vec<(usize, u8, String, u64, String)> = Vec::new();
    let mut degraded: Vec<(u8, u8, String, u64, bool, String)> = Vec::new();

    for (name, info) in ifaces {
        let has_ip = ipv4_ifaces.is_none_or(|s| s.contains(name));
        let route_pos = routes.and_then(|rt| rt.iter().position(|r| r == name));
        let has_rt = routes.is_none_or(|rt| !rt.is_empty() && route_pos.is_some());
        let kind_rank = u8::from(info.kind != "wired");
        if info.carrier && has_ip && has_rt {
            healthy.push((
                route_pos.unwrap_or(0),
                kind_rank,
                name.clone(),
                info.bytes,
                info.kind.clone(),
            ));
        } else if info.carrier || info.operstate == "dormant" {
            degraded.push((
                kind_rank,
                u8::from(!info.carrier),
                name.clone(),
                info.bytes,
                ipv4_ifaces.is_some_and(|s| s.contains(name)),
                info.kind.clone(),
            ));
        }
    }

    if !healthy.is_empty() {
        healthy.sort();
        let (_, _, name, bytes, kind) = &healthy[0];
        return NetHealth {
            status: "ok".to_string(),
            transport: kind.clone(),
            active_iface: name.clone(),
            carrier: true,
            has_ipv4: true,
            active_bytes: *bytes,
        };
    }

    if !degraded.is_empty() {
        degraded.sort();
        let (_, _, name, bytes, has_ip, kind) = &degraded[0];
        return NetHealth {
            status: "degraded".to_string(),
            transport: kind.clone(),
            active_iface: name.clone(),
            carrier: true,
            has_ipv4: *has_ip,
            active_bytes: *bytes,
        };
    }

    NetHealth {
        status: "down".to_string(),
        transport: "none".to_string(),
        active_iface: String::new(),
        carrier: false,
        has_ipv4: false,
        active_bytes: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_config_core::parse_led_config_str;

    #[test]
    fn resolves_interactive_activity_power_spectrum() {
        assert_eq!(resolve_activity_power_candidates("playing", true)[0], "green");
        assert_eq!(resolve_activity_power_candidates("paused", true)[0], "yellow");
        assert_eq!(resolve_activity_power_candidates("loading", true)[0], "yellow");
        assert_eq!(resolve_activity_power_candidates("idle", true)[0], "orange");
        assert_eq!(resolve_activity_power_candidates("active", true)[0], "lime");
        assert_eq!(resolve_activity_power_candidates("", true)[0], "lime");
        assert_eq!(resolve_activity_power_candidates("", false)[0], "lime");
        assert_eq!(resolve_activity_power_candidates("idle", false)[0], "orange");
        assert_eq!(resolve_activity_power_candidates("loading", false)[0], "lime");
        assert_eq!(resolve_activity_power_candidates("boot", true)[0], "green");
        assert_eq!(resolve_activity_power_candidates("boot", false)[0], "green");
    }

    #[test]
    fn loading_dual_pulse_modulates_power_and_net_without_zeroing() {
        let cfg = parse_led_config_str(
            "[led.power_ok]\nchip = gpiochip3\nline = 21\ndefault_duty = 35\n[led.net_link]\nchip = gpiochip2\nline = 8\ndefault_duty = 25\n",
            "RK3229",
        );
        let mut base = BTreeMap::new();
        base.insert(("gpiochip3".into(), 21), (DriveState::High, Some(35)));
        base.insert(("gpiochip2".into(), 8), (DriveState::High, Some(25)));
        let pulsed = apply_loading_dual_pulse(&cfg, base, 0.0);
        assert_eq!(pulsed.get(&("gpiochip3".into(), 21)), Some(&(DriveState::High, Some(35))));
        assert_eq!(pulsed.get(&("gpiochip2".into(), 8)), Some(&(DriveState::High, Some(8))));
    }

    #[test]
    fn mali_effect_and_ir_pulse_modulate_power_and_net_cleanly() {
        let mut cfg = parse_led_config_str(
            "[led.power_ok]\nchip = gpiochip3\nline = 21\ndefault_duty = 35\n[led.power_standby]\nchip = gpiochip0\nline = 1\n[led.net_link]\nchip = gpiochip2\nline = 8\ndefault_duty = 25\n[led.net_err]\nchip = gpiochip2\nline = 14\n",
            "RK3229",
        );
        cfg.effect = "mali".into();
        let m0 = apply_effect_modulation(&cfg, BTreeMap::new(), 0.0);
        assert_eq!(m0.get(&("gpiochip3".into(), 21)), Some(&(DriveState::High, Some(35))));
        assert_eq!(m0.get(&("gpiochip0".into(), 1)), Some(&(DriveState::Low, None)));
        let ack = apply_ir_ack_pulse(&cfg, BTreeMap::new());
        assert_eq!(ack.get(&("gpiochip0".into(), 1)), Some(&(DriveState::High, Some(28))));
    }
}
