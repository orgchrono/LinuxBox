//! Pure FCIS LED pin target snapshot builder and net state resolver.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::led_config_core::{DriveState, DriveTarget, LedConfig, LedDef, PinKey, StatePinEntry};
use crate::led_effects_core::{
    NetHealth, apply_effect_modulation, apply_ir_ack_pulse, apply_loading_dual_pulse,
    compute_effective_drive, effective_effect, parse_semantic_target,
};
use crate::led_state_core::{resolve_net_state, resolve_power_state, state_group};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IrPulse {
    #[default]
    Off,
    Active,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SnapshotFlags {
    pub txrx_active: bool,
    pub power_warning: bool,
    pub linuxtv_active: bool,
    pub ir_pulse: IrPulse,
}

fn apply_undriven_entries(
    entries: &[StatePinEntry],
    targets: &mut BTreeMap<PinKey, DriveTarget>,
    driven: &mut BTreeSet<PinKey>,
    pct: i32,
) {
    for e in entries {
        let k = (e.chip.clone(), e.line);
        if !driven.contains(&k) {
            targets.insert(k.clone(), compute_effective_drive(e.state, e.duty, pct));
            driven.insert(k);
        }
    }
}

fn emit_role(
    targets: &mut BTreeMap<PinKey, DriveTarget>,
    led: Option<&LedDef>,
    active: bool,
    duty_ovr: Option<u8>,
    pct: i32,
) {
    let Some(l) = led else { return };
    let st = if active {
        if l.active_low { DriveState::Low } else { DriveState::High }
    } else {
        l.off_state
    };
    let duty = if active { duty_ovr.or(l.default_duty) } else { None };
    targets.insert((l.chip.clone(), l.line), compute_effective_drive(st, duty, pct));
}

pub fn build_snapshot_targets(
    cfg: &LedConfig,
    mode: &str,
    blink_phase: bool,
    health: &NetHealth,
    flags: SnapshotFlags,
    activity: &str,
    effect_phase: Option<f64>,
) -> BTreeMap<PinKey, DriveTarget> {
    let pct = if mode == "standby" {
        cfg.standby_intensity_pct.unwrap_or(cfg.intensity_pct)
    } else {
        cfg.intensity_pct
    };

    let state_name = resolve_power_state(
        cfg,
        mode,
        blink_phase,
        flags.power_warning,
        flags.linuxtv_active,
        activity,
    );
    let mut driven = BTreeSet::new();
    let mut targets = BTreeMap::new();

    let early_return = if let Some(ref sname) = state_name
        && let Some(entries) = cfg.states.get(sname)
    {
        for e in entries {
            targets.insert((e.chip.clone(), e.line), compute_effective_drive(e.state, e.duty, pct));
            driven.insert((e.chip.clone(), e.line));
        }
        false
    } else if matches!(mode, "standby" | "shutdown")
        || matches!(cfg.power_mode.as_str(), "red_standby" | "red_intense")
    {
        let p_st = cfg.leds.get("power_standby");
        let st_duty = p_st.filter(|_| mode == "standby").and_then(|l| l.standby_duty);
        emit_role(&mut targets, cfg.leds.get("power_ok"), false, None, pct);
        emit_role(&mut targets, p_st, true, st_duty, pct);
        for led in cfg.leds.values().filter(|l| l.window != "power") {
            emit_role(&mut targets, Some(led), false, None, pct);
        }
        true
    } else if matches!(mode, "night" | "all_off") {
        for led in cfg.leds.values() {
            emit_role(&mut targets, Some(led), false, None, pct);
        }
        true
    } else if matches!(cfg.power_mode.as_str(), "light_green_mix" | "lime_mix")
        || matches!(mode, "busy" | "warning")
        || (flags.linuxtv_active
            && matches!(mode, "wake" | "online")
            && matches!(cfg.power_mode.as_str(), "green_pure" | "online" | ""))
        || flags.power_warning
    {
        emit_role(&mut targets, cfg.leds.get("power_ok"), true, None, pct);
        emit_role(&mut targets, cfg.leds.get("power_standby"), true, None, pct);
        false
    } else {
        emit_role(
            &mut targets,
            cfg.leds.get("power_ok"),
            if mode == "booting" { blink_phase } else { true },
            None,
            pct,
        );
        emit_role(&mut targets, cfg.leds.get("power_standby"), false, None, pct);
        false
    };

    if !early_return {
        populate_net_targets(
            cfg,
            mode,
            blink_phase,
            health,
            flags.txrx_active,
            pct,
            state_name.as_deref(),
            &mut driven,
            &mut targets,
        );
    }

    if let Some(phase_sec) = effect_phase && !flags.power_warning {
        if mode == "booting" || (matches!(mode, "wake" | "online") && activity == "boot") {
            return apply_loading_dual_pulse(cfg, targets, phase_sec);
        }
        if matches!(mode, "wake" | "online") {
            let modulated = apply_effect_modulation(cfg, targets, phase_sec);
            return if flags.ir_pulse == IrPulse::Active { apply_ir_ack_pulse(cfg, modulated) } else { modulated };
        }
    } else if !flags.power_warning && matches!(mode, "wake" | "online") && effective_effect(cfg) == "mali_flag" {
        let modulated = apply_effect_modulation(cfg, targets, 0.0);
        return if flags.ir_pulse == IrPulse::Active { apply_ir_ack_pulse(cfg, modulated) } else { modulated };
    }
    if flags.ir_pulse == IrPulse::Active && !flags.power_warning && matches!(mode, "wake" | "online") {
        return apply_ir_ack_pulse(cfg, targets);
    }
    targets
}

#[allow(clippy::too_many_arguments)]
fn populate_net_targets(
    cfg: &LedConfig,
    mode: &str,
    blink_phase: bool,
    health: &NetHealth,
    txrx_active: bool,
    pct: i32,
    state_name: Option<&str>,
    driven: &mut BTreeSet<PinKey>,
    targets: &mut BTreeMap<PinKey, DriveTarget>,
) {
    let is_global_all = state_name.is_some_and(|s| state_group(cfg, s) == "all");
    if matches!(mode, "standby" | "shutdown" | "night" | "all_off")
        || is_global_all
        || matches!(cfg.power_mode.as_str(), "red_standby" | "red_intense")
    {
        let net_off_cfg = cfg.semantics.get("net_off").map_or("net_off", String::as_str);
        let (net_off_t, _) = parse_semantic_target(net_off_cfg);
        let off_name = if cfg.states.contains_key(net_off_t) {
            Some(net_off_t)
        } else if cfg.states.contains_key("net_off") {
            Some("net_off")
        } else {
            None
        };
        if let Some(oname) = off_name {
            apply_undriven_entries(&cfg.states[oname], targets, driven, pct);
        } else if !is_global_all {
            for r in ["net_link", "net_err"] {
                if let Some(l) = cfg.leds.get(r) && !driven.contains(&(l.chip.clone(), l.line)) {
                    emit_role(targets, Some(l), false, None, pct);
                }
            }
        }
        return;
    }

    if let Some(nname) = resolve_net_state(cfg, blink_phase, health, txrx_active)
        && let Some(entries) = cfg.states.get(&nname)
    {
        apply_undriven_entries(entries, targets, driven, pct);
        return;
    }

    let link_led = cfg.leds.get("net_link").filter(|l| !driven.contains(&(l.chip.clone(), l.line)));
    let err_led = cfg.leds.get("net_err").filter(|l| !driven.contains(&(l.chip.clone(), l.line)));
    match cfg.net_mode.as_str() {
        "off" => {
            emit_role(targets, link_led, false, None, pct);
            emit_role(targets, err_led, false, None, pct);
        }
        "solid_red" | "solid_red_strong" | "solid_red_weak" => {
            emit_role(targets, link_led, false, None, pct);
            emit_role(targets, err_led, true, None, pct);
        }
        "solid_orange" | "solid_yellow" => {
            emit_role(targets, link_led, true, None, pct);
            emit_role(targets, err_led, true, None, pct);
        }
        "solid_green" | "solid" | "solid_lime" => {
            emit_role(targets, link_led, health.carrier, None, pct);
            emit_role(targets, err_led, false, None, pct);
        }
        _ if health.carrier => {
            if health.status == "degraded" || !health.has_ipv4 || cfg.net_mode == "activity_orange" {
                emit_role(targets, link_led, true, None, pct);
                emit_role(
                    targets,
                    err_led,
                    if health.status == "degraded" || !health.has_ipv4 {
                        true
                    } else {
                        blink_phase
                    },
                    None,
                    pct,
                );
            } else {
                emit_role(targets, link_led, if txrx_active { blink_phase } else { true }, None, pct);
                emit_role(targets, err_led, false, None, pct);
            }
        }
        _ => {
            emit_role(targets, link_led, false, None, pct);
            emit_role(targets, err_led, true, None, pct);
        }
    }
}
