//! Pure FCIS LED animation effects and network health evaluator delegating math to `led_math_core`.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::led_config_core::{
    DriveState, DriveTarget, INTENSITY_MAX_PCT, INTENSITY_MIN_PCT, LedConfig, PinKey,
};
use crate::led_math_core::{
    breathe_wave_scale, dual_wave_weight, gamma_scale_duty, heartbeat_wave_scale, linear_scale_duty,
};
use crate::led_patterns_core::{apply_schema_effect, collect_window_pins, resolve_window_color_map};

const LED_GAMMA: f64 = 2.0;

pub fn compute_effective_drive(state: DriveState, base_duty: Option<u8>, intensity_pct: i32) -> DriveTarget {
    if state != DriveState::High {
        return (state, None);
    }
    let eff = gamma_scale_duty(
        i32::from(base_duty.unwrap_or(100)),
        intensity_pct,
        INTENSITY_MIN_PCT,
        INTENSITY_MAX_PCT,
        LED_GAMMA,
    );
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
    if cfg.power_mode == "breathe" { "breathe".into() } else { "solid".into() }
}

pub fn scale_pin_target(spec: DriveTarget, scale: f64) -> DriveTarget {
    let (st, duty) = spec;
    if st != DriveState::High {
        return (st, None);
    }
    let scaled = linear_scale_duty(i32::from(duty.unwrap_or(100)), scale);
    if scaled >= 100 {
        (DriveState::High, None)
    } else {
        (DriveState::High, Some(u8::try_from(scaled.clamp(1, 99)).unwrap_or(99)))
    }
}

pub fn parse_semantic_target(spec: &str) -> (&str, bool) {
    let s = spec.trim();
    if let Some(rest) = s.strip_prefix("blink:") { (rest.trim(), true) } else { (s, false) }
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

pub fn resolve_activity_power_candidates(activity: &str, linuxtv_active: bool) -> &'static [&'static str] {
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

fn active_window_map(cfg: &LedConfig) -> Vec<(String, Vec<PinKey>)> {
    collect_window_pins(cfg)
        .into_iter()
        .filter(|(win, _)| match win.as_str() {
            "power" => cfg.power_mode != "off",
            "net" => cfg.net_mode != "off",
            _ => true,
        })
        .collect()
}

fn floor_pwm_target(t: DriveTarget) -> DriveTarget {
    match t {
        (DriveState::High, Some(d)) if d < 3 => (DriveState::High, Some(3)),
        other => other,
    }
}

fn apply_dual_wave_windows(out: &mut BTreeMap<PinKey, DriveTarget>, windows: &[(String, Vec<PinKey>)], t: f64) {
    for (idx, (_, pins)) in windows.iter().enumerate() {
        let w = dual_wave_weight(t, idx);
        for k in pins {
            if let Some(&spec) = out.get(k) {
                out.insert(k.clone(), floor_pwm_target(scale_pin_target(spec, w)));
            }
        }
    }
}

fn scale_all_windows(out: &mut BTreeMap<PinKey, DriveTarget>, windows: &[(String, Vec<PinKey>)], scale: f64) {
    for (_, pins) in windows {
        for k in pins {
            if let Some(&spec) = out.get(k) {
                out.insert(k.clone(), scale_pin_target(spec, scale));
            }
        }
    }
}

pub fn apply_ir_ack_pulse(cfg: &LedConfig, mut out: BTreeMap<PinKey, DriveTarget>) -> BTreeMap<PinKey, DriveTarget> {
    let ir_pins = resolve_window_color_map(cfg, "ir", "red_strong");
    let source = if ir_pins.is_empty() {
        let y = resolve_window_color_map(cfg, "power", "yellow");
        if y.is_empty() { resolve_window_color_map(cfg, "power", "lime") } else { y }
    } else {
        ir_pins
    };
    for (k, d) in source {
        let drv = if d <= 0 {
            (DriveState::Low, None)
        } else if d >= 100 {
            compute_effective_drive(DriveState::High, None, cfg.intensity_pct)
        } else {
            compute_effective_drive(DriveState::High, Some(u8::try_from(d.clamp(1, 99)).unwrap_or(99)), cfg.intensity_pct)
        };
        out.insert(k, drv);
    }
    out
}

pub fn apply_loading_dual_pulse(cfg: &LedConfig, mut out: BTreeMap<PinKey, DriveTarget>, phase_sec: f64) -> BTreeMap<PinKey, DriveTarget> {
    let windows = active_window_map(cfg);
    apply_dual_wave_windows(&mut out, &windows, phase_sec);
    out
}

pub fn apply_effect_modulation(cfg: &LedConfig, mut out: BTreeMap<PinKey, DriveTarget>, phase_sec: f64) -> BTreeMap<PinKey, DriveTarget> {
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
    let windows = active_window_map(cfg);
    let win_names: Vec<String> = windows.iter().map(|(w, _)| w.clone()).collect();
    let norm = match eff.as_str() {
        "mali" | "tricolor_wave" | "semaphor" => "semaphore",
        "natal" | "christmas" => "xmas",
        other => other,
    };

    match norm {
        "breathe" => scale_all_windows(&mut out, &windows, breathe_wave_scale(t)),
        "heartbeat" => scale_all_windows(&mut out, &windows, heartbeat_wave_scale(t)),
        "dual_wave" => apply_dual_wave_windows(&mut out, &windows, t),
        _ => apply_schema_effect(cfg, norm, &win_names, t, &mut out, compute_effective_drive),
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
            healthy.push((route_pos.unwrap_or(0), kind_rank, name.clone(), info.bytes, info.kind.clone()));
        } else if info.carrier || info.operstate == "dormant" {
            degraded.push((kind_rank, u8::from(!info.carrier), name.clone(), info.bytes, ipv4_ifaces.is_some_and(|s| s.contains(name)), info.kind.clone()));
        }
    }
    if !healthy.is_empty() {
        healthy.sort();
        let (_, _, name, bytes, kind) = &healthy[0];
        return NetHealth { status: "ok".into(), transport: kind.clone(), active_iface: name.clone(), carrier: true, has_ipv4: true, active_bytes: *bytes };
    }
    if !degraded.is_empty() {
        degraded.sort();
        let (_, _, name, bytes, has_ip, kind) = &degraded[0];
        return NetHealth { status: "degraded".into(), transport: kind.clone(), active_iface: name.clone(), carrier: true, has_ipv4: *has_ip, active_bytes: *bytes };
    }
    NetHealth { status: "down".into(), transport: "none".into(), active_iface: String::new(), carrier: false, has_ipv4: false, active_bytes: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_config_core::parse_led_config_str;

    #[test]
    fn resolves_interactive_activity_power_spectrum() {
        assert_eq!(resolve_activity_power_candidates("playing", true)[0], "green");
        assert_eq!(resolve_activity_power_candidates("paused", true)[0], "yellow");
        assert_eq!(resolve_activity_power_candidates("idle", true)[0], "orange");
        assert_eq!(resolve_activity_power_candidates("active", true)[0], "lime");
        assert_eq!(resolve_activity_power_candidates("boot", false)[0], "green");
    }

    #[test]
    fn breathe_heartbeat_and_loading_modulate_both_power_and_net() {
        let mut cfg = parse_led_config_str(
            "[led.power_ok]\nchip=gpiochip3\nline=1\nwindow=power\nchannel=green\ndefault_duty=35\n\
             [led.power_standby]\nchip=gpiochip0\nline=1\nwindow=power\nchannel=red\n\
             [led.net_link]\nchip=gpiochip2\nline=2\nwindow=net\nchannel=green\ndefault_duty=25\n\
             [led.net_err]\nchip=gpiochip2\nline=3\nwindow=net\nchannel=red\n\
             [state.green]\ngroup=power\ncolor=green\npins=gpiochip3:1=high@35,gpiochip0:1=low\n\
             [state.yellow]\ngroup=power\ncolor=yellow\npins=gpiochip3:1=high@25,gpiochip0:1=high\n\
             [state.net_green]\ngroup=net\ncolor=green\npins=gpiochip2:2=high@25,gpiochip2:3=low\n\
             [state.net_yellow]\ngroup=net\ncolor=yellow\npins=gpiochip2:2=high@11,gpiochip2:3=high@90\n",
            "TESTSOC",
        );
        let mut base = BTreeMap::new();
        base.insert(("gpiochip3".into(), 1), (DriveState::High, Some(35)));
        base.insert(("gpiochip2".into(), 2), (DriveState::High, Some(25)));
        let pulsed = apply_loading_dual_pulse(&cfg, base.clone(), 0.0);
        assert_eq!(pulsed.get(&("gpiochip3".into(), 1)), Some(&(DriveState::High, Some(35))));
        assert_eq!(pulsed.get(&("gpiochip2".into(), 2)), Some(&(DriveState::High, Some(8))));

        cfg.effect = "breathe".into();
        let b_low = apply_effect_modulation(&cfg, base.clone(), 0.0);
        let b_peak = apply_effect_modulation(&cfg, base.clone(), std::f64::consts::PI / 1.8);
        assert!(b_low.get(&("gpiochip2".into(), 2)) < b_peak.get(&("gpiochip2".into(), 2)));

        cfg.effect = "heartbeat".into();
        let h_peak = apply_effect_modulation(&cfg, base.clone(), 0.16);
        let h_rest = apply_effect_modulation(&cfg, base, 0.90);
        assert!(h_rest.get(&("gpiochip2".into(), 2)) < h_peak.get(&("gpiochip2".into(), 2)));

        cfg.effect = "semaphore".into();
        let m0 = apply_effect_modulation(&cfg, BTreeMap::new(), 0.0);
        assert_eq!(m0.get(&("gpiochip3".into(), 1)), Some(&(DriveState::High, Some(35))));
        let ack = apply_ir_ack_pulse(&cfg, BTreeMap::new());
        assert_eq!(ack.get(&("gpiochip0".into(), 1)), Some(&(DriveState::High, None)));
    }
}
