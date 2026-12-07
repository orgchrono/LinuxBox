#![forbid(unsafe_code)]
//! Schema-driven zero-hardcode LED pattern synthesizer delegating math to `led_math_core`.

use std::collections::{BTreeMap, BTreeSet};

use crate::led_config_core::{DriveState, DriveTarget, EffectDef, LedConfig, PinKey};
use crate::led_math_core::{
    candle_flame_sample, interpolate_phase_index, lerp_duty, step_cycle_index,
};

/// Returns `true` when the normalized effect needs a continuous animation tick.
#[must_use]
pub fn is_animated_effect(effect: &str) -> bool {
    !matches!(effect, "solid" | "mali_flag")
}

fn window_order(name: &str) -> (u8, &str) {
    match name {
        "power" => (0, name),
        "net" => (1, name),
        "ir" => (2, name),
        _ => (3, name),
    }
}

/// Discovers active LED window names and their non-protected GPIO pin sets strictly from `cfg`.
#[must_use]
pub fn collect_window_pins(cfg: &LedConfig) -> Vec<(String, Vec<PinKey>)> {
    let blocked: BTreeSet<PinKey> = cfg.protected.union(&cfg.critical_pins).cloned().collect();
    let mut map: BTreeMap<String, BTreeSet<PinKey>> = BTreeMap::new();
    for led in cfg.leds.values() {
        let key = (led.chip.clone(), led.line);
        if led.window != "all" && !blocked.contains(&key) {
            map.entry(led.window.clone()).or_default().insert(key);
        }
    }
    for (name, entries) in &cfg.states {
        let grp = cfg.state_meta.get(name).map_or("power", |m| m.group.as_str());
        if grp != "all" {
            for e in entries {
                let key = (e.chip.clone(), e.line);
                if !blocked.contains(&key) {
                    map.entry(grp.to_string()).or_default().insert(key);
                }
            }
        }
    }
    let mut out: Vec<(String, Vec<PinKey>)> =
        map.into_iter().map(|(w, s)| (w, s.into_iter().collect())).collect();
    out.sort_by(|a, b| window_order(&a.0).cmp(&window_order(&b.0)));
    out
}

/// Resolves a semantic color on `window` to per-pin duties `(0..=100)` from board `[[led_states]]` first,
/// falling back dynamically to the board's `[led.*]` descriptors when a window lacks explicit states.
#[must_use]
pub fn resolve_window_color_map(cfg: &LedConfig, window: &str, color: &str) -> BTreeMap<PinKey, i32> {
    let blocked: BTreeSet<PinKey> = cfg.protected.union(&cfg.critical_pins).cloned().collect();
    let pref = format!("{window}_{color}");
    let matched = cfg
        .states
        .iter()
        .find(|(name, _)| {
            cfg.state_meta
                .get(*name)
                .is_some_and(|m| m.group == window && (m.color == color || *name == color || *name == &pref))
        })
        .map(|(_, entries)| entries);

    let mut out = BTreeMap::new();
    if let Some(entries) = matched {
        for e in entries {
            let k = (e.chip.clone(), e.line);
            if !blocked.contains(&k) {
                let d = if e.state == DriveState::High {
                    i32::from(e.duty.unwrap_or(100))
                } else {
                    0
                };
                out.insert(k, d);
            }
        }
        return out;
    }

    for led in cfg.leds.values().filter(|l| l.window == window) {
        let k = (led.chip.clone(), led.line);
        if blocked.contains(&k) {
            continue;
        }
        let g_max = i32::from(led.default_duty.unwrap_or(100));
        let r_stdby = i32::from(led.standby_duty.unwrap_or(20));
        let d = match (led.channel.as_str(), color) {
            ("green", "green" | "lime") => g_max,
            ("green", "yellow") => (g_max * 60) / 100,
            ("green", "orange") => (g_max * 25) / 100,
            ("red", "lime") => 50,
            ("red", "yellow" | "orange" | "red_strong") => i32::from(led.default_duty.unwrap_or(100)),
            ("red", "red_weak") => r_stdby,
            _ => 0,
        };
        out.insert(k, d);
    }
    out
}

fn palette_for_window(cfg: &LedConfig, spec: &EffectDef, win: &str) -> Vec<BTreeMap<PinKey, i32>> {
    let has_green = cfg.leds.values().any(|l| l.window == win && l.channel == "green")
        || cfg
            .state_meta
            .values()
            .any(|m| m.group == win && m.color == "green");
    let list = if has_green || spec.single_channel_colors.is_empty() {
        &spec.colors
    } else {
        &spec.single_channel_colors
    };
    list.iter()
        .map(|c| resolve_window_color_map(cfg, win, c))
        .filter(|m| !m.is_empty())
        .collect()
}

fn to_drive_target(duty: i32, compute_fn: fn(DriveState, Option<u8>, i32) -> DriveTarget, pct: i32) -> DriveTarget {
    if duty <= 0 {
        (DriveState::Low, None)
    } else if duty >= 100 {
        compute_fn(DriveState::High, None, pct)
    } else {
        compute_fn(DriveState::High, Some(u8::try_from(duty.clamp(1, 99)).unwrap_or(99)), pct)
    }
}

fn apply_interpolated_states(
    out: &mut BTreeMap<PinKey, DriveTarget>,
    a: &BTreeMap<PinKey, i32>,
    b: &BTreeMap<PinKey, i32>,
    frac: f64,
    pct: i32,
    compute_fn: fn(DriveState, Option<u8>, i32) -> DriveTarget,
) {
    let keys: BTreeSet<PinKey> = a.keys().chain(b.keys()).cloned().collect();
    for k in keys {
        let va = *a.get(&k).unwrap_or(&0);
        let vb = *b.get(&k).unwrap_or(&0);
        out.insert(k, to_drive_target(lerp_duty(va, vb, frac), compute_fn, pct));
    }
}

/// Applies the matching declarative effect rule from `cfg.effects` across active LED windows.
pub fn apply_schema_effect(
    cfg: &LedConfig,
    eff_name: &str,
    active_windows: &[String],
    t: f64,
    out: &mut BTreeMap<PinKey, DriveTarget>,
    compute_fn: fn(DriveState, Option<u8>, i32) -> DriveTarget,
) {
    let Some(spec) = cfg.effects.get(eff_name) else { return };
    for (idx, win) in active_windows.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let win_off = (idx as f64) * spec.window_phase_offset;
        match spec.kind.as_str() {
            "static_windows" => {
                if let Some(color) = spec.window_colors.get(win) {
                    let st = resolve_window_color_map(cfg, win, color);
                    apply_interpolated_states(out, &st, &st, 0.0, cfg.intensity_pct, compute_fn);
                }
            }
            "interpolate" => {
                let pal = palette_for_window(cfg, spec, win);
                if !pal.is_empty() {
                    let (i0, i1, frac) = interpolate_phase_index(t * spec.rate + win_off, pal.len());
                    apply_interpolated_states(out, &pal[i0], &pal[i1], frac, cfg.intensity_pct, compute_fn);
                }
            }
            "candle_flicker" => {
                let pal = palette_for_window(cfg, spec, win);
                if !pal.is_empty() {
                    let f = candle_flame_sample(t * spec.rate + win_off);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
                    let pos = f * ((pal.len() - 1) as f64);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let i0 = (pos.floor() as usize).min(pal.len().saturating_sub(2));
                    let i1 = (i0 + 1).min(pal.len() - 1);
                    apply_interpolated_states(out, &pal[i0], &pal[i1], pos - pos.floor(), cfg.intensity_pct, compute_fn);
                }
            }
            "step_cycle" => {
                let pal = palette_for_window(cfg, spec, win);
                if !pal.is_empty() {
                    let i = step_cycle_index(t, spec.rate, idx, spec.window_phase_offset, pal.len());
                    apply_interpolated_states(out, &pal[i], &pal[i], 0.0, cfg.intensity_pct, compute_fn);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_config_core::parse_led_config_str;
    use crate::led_effects_core::compute_effective_drive;

    fn generic_3win_cfg() -> LedConfig {
        parse_led_config_str(
            "[led.power_ok]\nchip=gpiochip3\nline=1\nwindow=power\nchannel=green\ndefault_duty=40\n\
             [led.power_standby]\nchip=gpiochip0\nline=1\nwindow=power\nchannel=red\nstandby_duty=18\n\
             [led.net_link]\nchip=gpiochip2\nline=2\nwindow=net\nchannel=green\ndefault_duty=30\n\
             [led.net_err]\nchip=gpiochip2\nline=3\nwindow=net\nchannel=red\n\
             [led.ir_led]\nchip=gpiochip1\nline=4\nwindow=ir\nchannel=red\nstandby_duty=20\n\
             [state.green]\ngroup=power\ncolor=green\npins=gpiochip3:1=high@40,gpiochip0:1=low\n\
             [state.lime]\ngroup=power\ncolor=lime\npins=gpiochip3:1=high@40,gpiochip0:1=high@45\n\
             [state.yellow]\ngroup=power\ncolor=yellow\npins=gpiochip3:1=high@25,gpiochip0:1=high\n\
             [state.orange]\ngroup=power\ncolor=orange\npins=gpiochip3:1=high@12,gpiochip0:1=high\n\
             [state.red_strong]\ngroup=power\ncolor=red_strong\npins=gpiochip3:1=low,gpiochip0:1=high\n\
             [state.net_green]\ngroup=net\ncolor=green\npins=gpiochip2:2=high@30,gpiochip2:3=low\n\
             [state.net_lime]\ngroup=net\ncolor=lime\npins=gpiochip2:2=high@20,gpiochip2:3=high@55\n\
             [state.net_yellow]\ngroup=net\ncolor=yellow\npins=gpiochip2:2=high@11,gpiochip2:3=high@90\n\
             [state.net_orange]\ngroup=net\ncolor=orange\npins=gpiochip2:2=high@4,gpiochip2:3=high@60\n\
             [state.net_red_strong]\ngroup=net\ncolor=red_strong\npins=gpiochip2:2=low,gpiochip2:3=high\n\
             [state.ir_red_weak]\ngroup=ir\ncolor=red_weak\npins=gpiochip1:4=high@20\n\
             [state.ir_red_strong]\ngroup=ir\ncolor=red_strong\npins=gpiochip1:4=high\n",
            "TESTSOC",
        )
    }

    #[test]
    fn static_vs_animated_classification_matches_contract() {
        assert!(!is_animated_effect("solid"));
        assert!(!is_animated_effect("mali_flag"));
        assert!(is_animated_effect("semaphore"));
        assert!(is_animated_effect("candle"));
        assert!(is_animated_effect("xmas"));
    }

    #[test]
    fn mali_flag_candle_and_xmas_modulate_all_windows_without_hardcode() {
        let cfg = generic_3win_cfg();
        let wins = vec!["power".into(), "net".into(), "ir".into()];
        let mut mali = BTreeMap::new();
        apply_schema_effect(&cfg, "mali_flag", &wins, 0.0, &mut mali, compute_effective_drive);
        assert_eq!(mali.get(&("gpiochip3".into(), 1)), Some(&(DriveState::High, Some(40))));
        assert_eq!(mali.get(&("gpiochip2".into(), 2)), Some(&(DriveState::High, Some(11))));
        assert_eq!(mali.get(&("gpiochip2".into(), 3)), Some(&(DriveState::High, Some(90))));
        assert_eq!(mali.get(&("gpiochip1".into(), 4)), Some(&(DriveState::High, None)));

        for step in 0..24 {
            let mut candle = BTreeMap::new();
            apply_schema_effect(&cfg, "candle", &wins, f64::from(step) * 0.2, &mut candle, compute_effective_drive);
            assert_eq!(candle.get(&("gpiochip0".into(), 1)).map(|t| t.0), Some(DriveState::High));
            let net_r = candle.get(&("gpiochip2".into(), 3)).and_then(|t| if t.0 == DriveState::High { Some(t.1.unwrap_or(100)) } else { None }).unwrap_or(0);
            let net_g = candle.get(&("gpiochip2".into(), 2)).and_then(|t| if t.0 == DriveState::High { Some(t.1.unwrap_or(100)) } else { None }).unwrap_or(0);
            assert!(net_r >= 60 && net_g <= 11);
            assert_eq!(candle.get(&("gpiochip1".into(), 4)).map(|t| t.0), Some(DriveState::High));
        }

        let mut x0 = BTreeMap::new();
        let mut x1 = BTreeMap::new();
        apply_schema_effect(&cfg, "xmas", &wins, 0.1, &mut x0, compute_effective_drive);
        apply_schema_effect(&cfg, "xmas", &wins, 0.8, &mut x1, compute_effective_drive);
        assert_ne!(x0.get(&("gpiochip3".into(), 1)), x1.get(&("gpiochip3".into(), 1)));
        assert_ne!(x0.get(&("gpiochip2".into(), 2)), x1.get(&("gpiochip2".into(), 2)));
        assert_eq!(x0.get(&("gpiochip1".into(), 4)), Some(&(DriveState::High, None)));
        assert_eq!(x1.get(&("gpiochip1".into(), 4)), Some(&(DriveState::High, Some(20))));
    }
}
