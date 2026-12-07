//! Pure FCIS LED semantic state resolution and pin target snapshot builder.
#![forbid(unsafe_code)]

use crate::led_config_core::LedConfig;
use crate::led_effects_core::{
    NetHealth, parse_semantic_target, resolve_activity_power_candidates,
};

pub use crate::led_targets_core::{SnapshotFlags, build_snapshot_targets};

pub fn state_group<'a>(cfg: &'a LedConfig, state_name: &str) -> &'a str {
    if let Some(meta) = cfg.state_meta.get(state_name) {
        return &meta.group;
    }
    if state_name == "off" || state_name == "all_off" {
        "all"
    } else if state_name.starts_with("net_") {
        "net"
    } else {
        "power"
    }
}

pub fn find_state_in(cfg: &LedConfig, groups: &[&str], cands: &[&str]) -> Option<String> {
    for &name in cands {
        if !name.is_empty()
            && cfg.states.contains_key(name)
            && groups.contains(&state_group(cfg, name))
        {
            return Some(name.to_string());
        }
    }
    None
}

pub fn resolve_power_state(
    cfg: &LedConfig,
    mode: &str,
    blink_phase: bool,
    power_warning: bool,
    linuxtv_active: bool,
    activity: &str,
) -> Option<String> {
    let groups = ["power", "all"];
    let resolve_target = |target_spec: &str, fallbacks: &[&str]| -> Option<String> {
        let (target, is_blink) = parse_semantic_target(target_spec);
        if is_blink && !blink_phase {
            return find_state_in(cfg, &groups, &["power_off", "off"]);
        }
        let mut cands = Vec::with_capacity(1 + fallbacks.len());
        cands.push(target);
        cands.extend_from_slice(fallbacks);
        find_state_in(cfg, &groups, &cands)
    };

    match mode {
        "booting" => {
            return resolve_target(
                cfg.semantics.get("booting").map_or("blink:green", String::as_str),
                &["green"],
            );
        }
        "busy" => {
            return resolve_target(
                cfg.semantics.get("busy").map_or("lime", String::as_str),
                &["lime", "green"],
            );
        }
        "warning" => {
            return resolve_target(
                cfg.semantics.get("warning").map_or("orange", String::as_str),
                &["orange", "lime", "green"],
            );
        }
        "standby" => {
            return resolve_target(
                cfg.semantics.get("standby").map_or("red_weak", String::as_str),
                &["red_weak", "orange", "red_standby", "red_strong", "off"],
            );
        }
        "shutdown" => {
            return resolve_target(
                cfg.semantics.get("shutdown").map_or("red_strong", String::as_str),
                &["red_weak", "power_off", "off"],
            );
        }
        "night" | "all_off" => {
            return resolve_target(
                cfg.semantics.get("night").map_or("off", String::as_str),
                &["off", "power_off"],
            );
        }
        _ => {}
    }

    if matches!(cfg.power_mode.as_str(), "green_pure" | "online" | "") {
        if power_warning {
            return resolve_target("blink:red_strong", &["red_strong", "orange", "lime", "green"]);
        }
        let online_t = cfg.semantics.get("online").map_or("green", String::as_str);
        if parse_semantic_target(online_t).0 == "off" {
            return find_state_in(cfg, &groups, &["power_off", "off"]);
        }
        if let Some(st) = find_state_in(cfg, &groups, resolve_activity_power_candidates(activity, linuxtv_active)) {
            return Some(st);
        }
        return resolve_target(online_t, &["green"]);
    }

    if let Some(direct) = find_state_in(cfg, &groups, &[&cfg.power_mode]) {
        return Some(direct);
    }
    match cfg.power_mode.as_str() {
        "light_green_mix" | "lime_mix" => find_state_in(cfg, &groups, &["lime"]),
        "red_standby" | "red_intense" => find_state_in(cfg, &groups, &["red_strong"]),
        "off" => find_state_in(cfg, &groups, &["off", "power_off"]),
        _ => None,
    }
}

pub fn resolve_net_state(
    cfg: &LedConfig,
    blink_phase: bool,
    health: &NetHealth,
    txrx_active: bool,
) -> Option<String> {
    let groups = ["net"];
    if let Some(direct) = find_state_in(cfg, &groups, &[&cfg.net_mode]) {
        return Some(direct);
    }

    match cfg.net_mode.as_str() {
        "off" => {
            let off_t = cfg.semantics.get("net_off").map_or("net_off", String::as_str);
            return find_state_in(cfg, &groups, &[off_t, "net_off"]);
        }
        "solid_green" | "solid" => {
            return find_state_in(
                cfg,
                &groups,
                &[if health.carrier { "net_green" } else { "net_off" }, "net_off"],
            );
        }
        "solid_lime" => return find_state_in(cfg, &groups, &["net_lime", "net_green"]),
        "solid_yellow" => return find_state_in(cfg, &groups, &["net_yellow", "net_orange", "net_green"]),
        "solid_orange" => return find_state_in(cfg, &groups, &["net_orange"]),
        "solid_red_weak" => return find_state_in(cfg, &groups, &["net_red_weak", "net_red_strong"]),
        "solid_red_strong" | "solid_red" => return find_state_in(cfg, &groups, &["net_red_strong", "net_red"]),
        "activity_orange" => {
            if health.carrier {
                return find_state_in(
                    cfg,
                    &groups,
                    &[if blink_phase { "net_orange" } else { "net_off" }, "net_orange"],
                );
            }
            let down_t = cfg.semantics.get("net_down").map_or("net_red_strong", String::as_str);
            return find_state_in(cfg, &groups, &[down_t, "net_red_strong", "net_orange"]);
        }
        _ => {}
    }

    if health.status == "down" {
        let (t, _) = parse_semantic_target(
            cfg.semantics.get("net_down").map_or("net_red_strong", String::as_str),
        );
        return find_state_in(cfg, &groups, &[t, "net_red_strong", "net_red", "net_orange", "net_off"]);
    }
    if health.status == "degraded" {
        let (t, _) = parse_semantic_target(
            cfg.semantics.get("net_degraded").map_or("net_orange", String::as_str),
        );
        return find_state_in(cfg, &groups, &[t, "net_orange", "net_green", "net_off"]);
    }
    let net_off = cfg.semantics.get("net_off").map_or("net_off", String::as_str);
    if health.transport == "wifi" {
        let (key, fallback) = if txrx_active {
            ("net_wifi_txrx", "blink:net_lime")
        } else {
            ("net_wifi_idle", "net_lime")
        };
        let (t, is_blink) = parse_semantic_target(cfg.semantics.get(key).map_or(fallback, String::as_str));
        if is_blink && !blink_phase {
            return find_state_in(cfg, &groups, &[net_off, "net_off"]);
        }
        return find_state_in(cfg, &groups, &[t, "net_lime", "net_green"]);
    }

    let (spec_key, legacy_key, fallback) = if txrx_active {
        ("net_eth_txrx", "net_txrx", "blink:net_green")
    } else {
        ("net_eth_idle", "net_idle", "net_green")
    };
    let spec = cfg
        .semantics
        .get(spec_key)
        .or_else(|| cfg.semantics.get(legacy_key))
        .map_or(fallback, String::as_str);
    let (t, is_blink) = parse_semantic_target(spec);
    if is_blink && !blink_phase {
        return find_state_in(cfg, &groups, &[net_off, "net_off"]);
    }
    find_state_in(cfg, &groups, &[t, "net_green"])
}
