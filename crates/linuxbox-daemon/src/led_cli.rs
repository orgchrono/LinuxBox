//! Native Rust `linuxbox-daemon led-ctl` CLI handler for instant runtime LED transitions and Web Hub JSON API.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, read_trimmed, spawn_detached};
use crate::led_config_core::{LedConfig, parse_ini_sections, parse_led_config_str};
use crate::led_effects_core::{NetHealth, evaluate_net_health};
use crate::led_ini_core::{
    VALID_EFFECTS, VALID_EFFECT_SPEEDS, apply_patch_to_ini_str, default_presets,
    serialize_presets_json, validate_leds_patch,
};
use crate::led_net::{
    read_default_route_ifaces, read_ifaces_with_ipv4, read_net_ifaces, read_soc_temp_mc,
};
use crate::led_state_core::{SnapshotFlags, build_snapshot_targets, state_group};

const CONF_FILE: &str = "/etc/linuxbox/leds.conf";
const PID_FILE: &str = "/run/linuxbox-led-ctl.pid";
const LED_CTL_VERSION: &str = "0.9.5";

fn extract_preset_from_ini(raw_ini: &str) -> String {
    parse_ini_sections(raw_ini)
        .get("global")
        .and_then(|g| g.get("preset"))
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "standard".into())
}

fn load_led_cfg_and_preset(cfg: &RuntimeConfig) -> (String, LedConfig, String) {
    let raw_ini = fs::read_to_string(CONF_FILE).unwrap_or_default();
    let mut led_cfg = parse_led_config_str(&raw_ini, &cfg.board_soc);
    if led_cfg.guardrails.is_empty()
        && let Ok(consts_raw) = fs::read_to_string("/etc/linuxbox/constants.json")
    {
        crate::led_preset_core::apply_constants_json_guardrails(&consts_raw, &cfg.board_soc, &mut led_cfg);
    }
    let preset = extract_preset_from_ini(&raw_ini);
    (raw_ini, led_cfg, preset)
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let raw_arg = args.first().map_or("--status", String::as_str);
    let (raw_ini, led_cfg, preset) = load_led_cfg_and_preset(cfg);

    match raw_arg {
        "--version" => {
            println!("{LED_CTL_VERSION}");
            0
        }
        "--status" | "--report" => {
            let payload = build_status_json(cfg, &led_cfg, &preset);
            println!("led-ctl v{LED_CTL_VERSION}");
            println!(
                "state={} preset={} power_mode={} net_mode={} intensity={}% effect={} speed={}",
                payload["state"].as_str().unwrap_or("wake"),
                preset,
                led_cfg.power_mode,
                led_cfg.net_mode,
                led_cfg.intensity_pct,
                led_cfg.effect,
                led_cfg.effect_speed
            );
            0
        }
        "--status-json" => {
            println!("{}", build_status_json(cfg, &led_cfg, &preset));
            0
        }
        "--list-presets" => {
            println!("Available presets (active: {preset}):");
            for (name, meta) in default_presets() {
                let mark = if name == preset { "*" } else { " " };
                println!(" {mark} {name:12} - {}", meta.description);
            }
            0
        }
        "--apply-json" => {
            let Some(json_str) = args.get(1) else {
                eprintln!("[err] Missing JSON payload for --apply-json");
                return 1;
            };
            let Ok(patch_val) = serde_json::from_str::<Value>(json_str) else {
                eprintln!("[err] Invalid JSON payload");
                return 1;
            };
            apply_patch_and_print(cfg, &led_cfg, &raw_ini, &patch_val)
        }
        "--preset" => {
            let Some(pname) = args.get(1) else {
                eprintln!("[err] Missing preset name");
                return 1;
            };
            apply_patch_and_print(cfg, &led_cfg, &raw_ini, &json!({"preset": pname.trim()}))
        }
        "--effect" => {
            let Some(ef) = args.get(1) else {
                eprintln!("[err] Missing effect name");
                return 1;
            };
            let mut obj = serde_json::Map::new();
            obj.insert("effect".into(), json!(ef.trim()));
            if let Some(sp) = args.get(2) {
                obj.insert("effect_speed".into(), json!(sp.trim()));
            }
            apply_patch_and_print(cfg, &led_cfg, &raw_ini, &Value::Object(obj))
        }
        "--intensity" => {
            let Some(pct) = args.get(1) else {
                eprintln!("[err] Missing intensity percentage");
                return 1;
            };
            let mut obj = serde_json::Map::new();
            obj.insert("intensity_pct".into(), json!(pct.trim()));
            if let Some(si) = args.get(2) {
                obj.insert("standby_intensity_pct".into(), json!(si.trim()));
            }
            apply_patch_and_print(cfg, &led_cfg, &raw_ini, &Value::Object(obj))
        }
        "--mode" | "--color" => apply_mode_or_color_cmd(cfg, &led_cfg, &raw_ini, args),
        "--state" => apply_state_cmd(cfg, &led_cfg, &raw_ini, args),
        "--booting" | "--wake" | "--online" | "--busy" | "--warning" | "--standby" | "--shutdown"
        | "--night" | "--all-off" => apply_power_flag_cmd(cfg, &led_cfg, raw_arg),
        "--inspect" | "--inspect-json" => {
            crate::led_hw_cmd::run_inspect(cfg, &led_cfg, raw_arg == "--inspect-json", LED_CTL_VERSION)
        }
        "--verify-electrical" => crate::led_hw_cmd::run_verify_electrical(cfg, &led_cfg),
        "--probe" => crate::led_hw_cmd::run_electrical_probe(cfg, &led_cfg, false, false),
        "--electrical-probe" | "--electrical-probe-json" => {
            let all_free = args.iter().any(|a| a == "--all-free");
            crate::led_hw_cmd::run_electrical_probe(cfg, &led_cfg, all_free, raw_arg == "--electrical-probe-json")
        }
        "--gpio-rpc" => crate::led_hw_cmd::run_gpio_rpc(cfg, &led_cfg, LED_CTL_VERSION),
        "--test-cycle" => {
            let delay = args.get(1).and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.5).clamp(0.2, 10.0);
            let group = args.get(2).map_or("all", String::as_str);
            crate::led_hw_cmd::run_test_cycle(cfg, &led_cfg, delay, group)
        }
        other => {
            eprintln!("[err] Unsupported native led-ctl flag '{other}'; falling back");
            2
        }
    }
}

fn apply_mode_or_color_cmd(
    cfg: &RuntimeConfig,
    led_cfg: &LedConfig,
    raw_ini: &str,
    args: &[String],
) -> i32 {
    let Some(pm) = args.get(1) else {
        eprintln!("[err] Missing power mode");
        return 1;
    };
    let p_low = pm.trim().to_ascii_lowercase();
    let mut obj = serde_json::Map::new();
    obj.insert("power_mode".into(), json!(p_low));
    if let Some(pct) = args.get(2) {
        obj.insert("intensity_pct".into(), json!(pct.trim()));
    }
    if let Some(nm) = args.get(3) {
        obj.insert("net_mode".into(), json!(nm.trim()));
    }
    let st = match p_low.as_str() {
        "red_standby" => "standby",
        "off" => "night",
        _ => "wake",
    };
    obj.insert("power_state".into(), json!(st));
    apply_patch_and_print(cfg, led_cfg, raw_ini, &Value::Object(obj))
}

fn apply_state_cmd(
    cfg: &RuntimeConfig,
    led_cfg: &LedConfig,
    raw_ini: &str,
    args: &[String],
) -> i32 {
    let Some(sname) = args.get(1) else {
        eprintln!("[err] Missing state name");
        return 1;
    };
    let low = sname.trim().to_ascii_lowercase();
    let grp = state_group(led_cfg, &low);
    let mut obj = serde_json::Map::new();
    if grp == "net" {
        obj.insert("net_mode".into(), json!(low));
    } else {
        obj.insert("power_mode".into(), json!(low));
        obj.insert("power_state".into(), json!(if low == "off" || low == "all_off" { "night" } else { "wake" }));
    }
    apply_patch_and_print(cfg, led_cfg, raw_ini, &Value::Object(obj))
}

fn apply_power_flag_cmd(cfg: &RuntimeConfig, led_cfg: &LedConfig, raw_arg: &str) -> i32 {
    let sem = match raw_arg {
        "--booting" => "booting",
        "--busy" => "busy",
        "--warning" => "warning",
        "--standby" => "standby",
        "--shutdown" => "shutdown",
        "--night" | "--all-off" => "night",
        _ => "wake",
    };
    if atomic_write_file(&cfg.power_state_file, format!("{sem}\n").as_bytes(), 0o644).is_err() {
        return 1;
    }
    if raw_arg == "--online" {
        let _ = atomic_write_file("/run/linuxbox_boot_done", b"1\n", 0o644);
    }
    notify_or_spawn_daemon(led_cfg, sem);
    0
}

pub(crate) fn build_live_status_json(cfg: &RuntimeConfig) -> Value {
    let (_raw_ini, led_cfg, preset) = load_led_cfg_and_preset(cfg);
    build_status_json(cfg, &led_cfg, &preset)
}

fn apply_patch_and_print(
    cfg: &RuntimeConfig,
    led_cfg: &LedConfig,
    raw_ini: &str,
    patch_val: &Value,
) -> i32 {
    let validated = match validate_leds_patch(led_cfg, patch_val) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("[err] {err}");
            return 1;
        }
    };
    let next_ini = apply_patch_to_ini_str(raw_ini, &validated);
    if let Err(err) = atomic_write_file(CONF_FILE, next_ini.as_bytes(), 0o644) {
        eprintln!("[err] Failed writing {CONF_FILE}: {err}");
        return 1;
    }
    let next_state = validated.power_state.as_deref().unwrap_or("wake");
    if let Some(ref ps) = validated.power_state {
        let _ = atomic_write_file(&cfg.power_state_file, format!("{ps}\n").as_bytes(), 0o644);
    }
    let next_cfg = parse_led_config_str(&next_ini, &cfg.board_soc);
    let next_preset = validated
        .preset
        .unwrap_or_else(|| extract_preset_from_ini(&next_ini));
    notify_or_spawn_daemon(&next_cfg, next_state);
    println!("{}", build_status_json(cfg, &next_cfg, &next_preset));
    0
}

fn notify_or_spawn_daemon(led_cfg: &LedConfig, state: &str) {
    #[cfg(target_os = "linux")]
    if let Some(pid) = crate::led_hw_cmd::running_led_daemon_pid() {
        unsafe {
            libc::kill(pid, libc::SIGHUP);
        }
        return;
    }

    if let Ok(exe) = std::env::current_exe() {
        let exe_str = exe.to_string_lossy().into_owned();
        if spawn_detached(&exe_str, &["led-daemon"]) {
            return;
        }
    }
    let health = evaluate_net_health(&read_net_ifaces(), read_ifaces_with_ipv4().as_ref(), read_default_route_ifaces().as_deref());
    let targets =
        build_snapshot_targets(led_cfg, state, true, &health, SnapshotFlags::default(), "", None);
    crate::led_net::apply_sysfs_fallback_if_any(led_cfg, &targets, &health);
}

fn build_status_json(cfg: &RuntimeConfig, led_cfg: &LedConfig, preset: &str) -> Value {
    let cur_state = read_trimmed(&cfg.power_state_file)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wake".into());
    let ifaces = read_net_ifaces();
    let health: NetHealth = evaluate_net_health(
        &ifaces,
        read_ifaces_with_ipv4().as_ref(),
        read_default_route_ifaces().as_deref(),
    );
    let temp_c = read_soc_temp_mc().map(|mc| (f64::from(mc) / 100.0).round() / 10.0);

    let mut states_out = serde_json::Map::new();
    for sname in led_cfg.states.keys() {
        states_out.insert(
            sname.clone(),
            json!({
                "group": state_group(led_cfg, sname),
                "color": sname,
            }),
        );
    }

    let sem_out: serde_json::Map<String, Value> = led_cfg
        .semantics
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();

    let has_route = health.status == "ok";
    json!({
        "version": LED_CTL_VERSION,
        "state": cur_state,
        "preset": preset,
        "power_mode": led_cfg.power_mode,
        "net_mode": led_cfg.net_mode,
        "intensity_pct": led_cfg.intensity_pct,
        "standby_intensity_pct": led_cfg.standby_intensity_pct,
        "effect": led_cfg.effect,
        "effect_speed": led_cfg.effect_speed,
        "kernel_gpio_leds": if crate::led_hw_cmd::kernel_gpio_leds_bound() && !Path::new(PID_FILE).exists() { "BOUND(working)" } else { "unbound" },
        "net_live": {
            "status": health.status,
            "transport": health.transport,
            "active_iface": health.active_iface,
            "carrier": health.carrier,
            "has_ipv4": health.has_ipv4,
            "has_route": has_route,
            "active_bytes": health.active_bytes,
        },
        "thermal_c": temp_c,
        "semantics": sem_out,
        "presets": serialize_presets_json(),
        "states": states_out,
        "effects": VALID_EFFECTS,
        "effect_speeds": VALID_EFFECT_SPEEDS,
    })
}
