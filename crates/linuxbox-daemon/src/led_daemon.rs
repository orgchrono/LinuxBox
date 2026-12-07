//! LED daemon imperative runtime loop delegating pure policy to `led_*_core`.

use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use crate::common::{
    RELOAD_REQUESTED, STOP_REQUESTED, detect_board_soc, is_linuxtv_mode, read_trimmed,
    take_reload_flag, write_pid_file, RuntimeConfig,
};
use crate::led_config_core::{LedConfig, parse_led_config_str};
use crate::led_effects_core::{effective_effect, evaluate_net_health};
use crate::led_patterns_core::is_animated_effect;
use crate::led_gpio::GpioClient;
use crate::led_pwm::PwmEngine;
use crate::led_net::{
    apply_sysfs_fallback_if_any, gpio_only_targets, iface_sig, read_default_route_ifaces,
    read_ifaces_with_ipv4, read_net_ifaces, read_soc_temp_mc, release_kernel_gpio_leds,
    sysfs_led_exists,
};
use crate::led_state_core::{SnapshotFlags, build_snapshot_targets};
use crate::led_targets_core::IrPulse;

const CONF_FILE: &str = "/etc/linuxbox/leds.conf";
const PID_FILE: &str = "/run/linuxbox-led-ctl.pid";
const BOOT_DONE_FILE: &str = "/run/linuxbox_boot_done";
const OPENRC_LOCAL_STARTED: &str = "/run/openrc/started/local";
const LOADING_FLAG_FILE: &str = "/run/linuxbox-loading";
const IR_PULSE_FILE: &str = "/run/linuxbox-ir-pulse";
const SPLASH_PID_FILE: &str = "/tmp/linuxbox-splash.pid";
const OTA_LOCK_DIR: &str = "/run/linuxbox-ota.lock";
const BOOTING_FAILSAFE_SEC: f64 = 40.0;

pub fn load_led_config(conf_path: &str, soc_override: Option<&str>) -> LedConfig {
    let eff_soc = detect_board_soc(soc_override);
    let raw = fs::read_to_string(conf_path).unwrap_or_default();
    let mut cfg = parse_led_config_str(&raw, &eff_soc);
    if cfg.guardrails.is_empty()
        && let Ok(consts_raw) = fs::read_to_string("/etc/linuxbox/constants.json")
    {
        crate::led_preset_core::apply_constants_json_guardrails(&consts_raw, &eff_soc, &mut cfg);
    }
    cfg
}

pub fn run(cfg: &RuntimeConfig) -> i32 {
    write_pid_file(PID_FILE);

    let mut led_cfg = load_led_config(CONF_FILE, Some(&cfg.board_soc));
    let mut conf_sig = file_stat_sig(CONF_FILE);

    release_kernel_gpio_leds();

    let gpio = Arc::new(Mutex::new(GpioClient::new(&led_cfg)));
    if let Ok(mut g) = gpio.lock() {
        for role in ["net_link", "net_err"] {
            if let Some(nled) = led_cfg.leds.get(role) && !sysfs_led_exists(&nled.label) {
                let _ = g.set_state(&nled.chip, nled.line, nled.off_state);
            }
        }
    }

    let mut pwm = PwmEngine::start(Arc::clone(&gpio));

    let mut blink_phase = true;
    let start_instant = Instant::now();
    let mut last_blink = start_instant;
    let mut last_net_poll = start_instant;
    let mut net_poll_count = 0u64;
    let mut booting_since: Option<Instant> = None;
    let mut last_snap_sig: Option<String> = None;

    let mut ifaces = read_net_ifaces();
    let mut prev_iface_sig = iface_sig(&ifaces);
    let mut ipv4_ifaces = read_ifaces_with_ipv4();
    let mut route_ifaces = read_default_route_ifaces();
    let mut health = evaluate_net_health(&ifaces, ipv4_ifaces.as_ref(), route_ifaces.as_deref());
    let mut last_active_iface = health.active_iface.clone();
    let mut last_active_bytes = health.active_bytes;
    let mut txrx_active = false;
    let mut temp_mc = read_soc_temp_mc();
    let mut thermal_warn = temp_mc.is_some_and(|t| t >= cfg.thermal_warn_high_mc);

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        let reload_now = take_reload_flag();
        let cur_sig = file_stat_sig(CONF_FILE);
        if reload_now || cur_sig != conf_sig {
            conf_sig = cur_sig;
            led_cfg = load_led_config(CONF_FILE, Some(&cfg.board_soc));
            if let Ok(mut g) = gpio.lock() {
                g.update_policy(&led_cfg);
            }
            last_snap_sig = None;
        }

        if last_net_poll.elapsed() >= Duration::from_millis(450) {
            ifaces = read_net_ifaces();
            let cur_iface_sig = iface_sig(&ifaces);
            if cur_iface_sig != prev_iface_sig || net_poll_count.is_multiple_of(8) {
                ipv4_ifaces = read_ifaces_with_ipv4();
                route_ifaces = read_default_route_ifaces();
                prev_iface_sig = cur_iface_sig;
                temp_mc = read_soc_temp_mc();
                if let Some(t) = temp_mc {
                    if t >= cfg.thermal_warn_high_mc {
                        thermal_warn = true;
                    } else if t <= cfg.thermal_warn_clear_mc {
                        thermal_warn = false;
                    }
                }
            }
            net_poll_count += 1;
            health = evaluate_net_health(&ifaces, ipv4_ifaces.as_ref(), route_ifaces.as_deref());
            txrx_active = !health.active_iface.is_empty()
                && health.active_iface == last_active_iface
                && health.active_bytes.abs_diff(last_active_bytes) > 1024;
            last_active_iface.clone_from(&health.active_iface);
            last_active_bytes = health.active_bytes;
            last_net_poll = Instant::now();
        }

        let cur_mode = resolve_power_mode(cfg, &mut booting_since);
        let (wait_ms, txrx_eff) = apply_led_step(
            cfg, &led_cfg, &pwm, &cur_mode, &health, txrx_active, thermal_warn,
            conf_sig.as_ref(), blink_phase, start_instant.elapsed().as_secs_f64(), &mut last_snap_sig,
        );
        if last_blink.elapsed().as_secs_f64() >= if txrx_eff { 0.16 } else { 0.45 } {
            blink_phase = !blink_phase;
            last_blink = Instant::now();
        }
        sleep_interruptible(wait_ms);
    }

    pwm.stop();
    0
}

fn resolve_power_mode(cfg: &RuntimeConfig, booting_since: &mut Option<Instant>) -> String {
    let mut cur_mode = read_trimmed(&cfg.power_state_file)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wake".to_string())
        .to_ascii_lowercase();
    if cur_mode == "booting" {
        let elapsed = booting_since.get_or_insert_with(Instant::now).elapsed().as_secs_f64();
        if !Path::new(BOOT_DONE_FILE).exists()
            && (Path::new(OPENRC_LOCAL_STARTED).exists() || elapsed >= BOOTING_FAILSAFE_SEC)
        {
            let _ = fs::write(BOOT_DONE_FILE, b"1\n");
            let _ = fs::write(&cfg.power_state_file, b"wake\n");
            cur_mode = "wake".to_string();
            *booting_since = None;
        }
    } else {
        *booting_since = None;
    }
    cur_mode
}

#[allow(clippy::too_many_arguments)]
fn apply_led_step(
    cfg: &RuntimeConfig,
    led_cfg: &LedConfig,
    pwm: &PwmEngine,
    cur_mode: &str,
    health: &crate::led_effects_core::NetHealth,
    txrx_active: bool,
    thermal_warn: bool,
    conf_sig: Option<&(u128, u64)>,
    blink_phase: bool,
    phase_sec: f64,
    last_snap_sig: &mut Option<String>,
) -> (u64, bool) {
    let linuxtv_active = is_linuxtv_mode(&cfg.session_mode_file);
    let activity = read_current_activity(cfg, linuxtv_active);
    let eff = effective_effect(led_cfg);
    let loading_pulse = (cur_mode == "booting"
        || (matches!(cur_mode, "wake" | "online") && activity == "boot"))
        && !thermal_warn;
    let animated = (loading_pulse || (is_animated_effect(&eff) && matches!(cur_mode, "wake" | "online"))) && !thermal_warn;
    let ir_pulse = if !loading_pulse && !thermal_warn && matches!(cur_mode, "wake" | "online")
        && fresh_mtime(Path::new(IR_PULSE_FILE), Duration::from_millis(140)).is_some()
    { IrPulse::Active } else { IrPulse::Off };

    if animated {
        *last_snap_sig = None;
        let flags = SnapshotFlags { txrx_active: !linuxtv_active && txrx_active && !loading_pulse, power_warning: thermal_warn, linuxtv_active, ir_pulse };
        let targets = build_snapshot_targets(led_cfg, cur_mode, if loading_pulse { true } else { blink_phase }, health, flags, &activity, Some(phase_sec));
        apply_sysfs_fallback_if_any(led_cfg, &targets, health);
        pwm.set_targets(gpio_only_targets(led_cfg, targets));
        return (40, false);
    }

    let quiet_mode = matches!(cur_mode, "standby" | "shutdown" | "night" | "all_off") && !thermal_warn;
    let txrx_eff = !quiet_mode && !linuxtv_active && txrx_active;
    let act_sig = if quiet_mode { "" } else { activity.as_str() };
    let (hs, ht, hc, hi) = if quiet_mode {
        ("", "", false, false)
    } else {
        (health.status.as_str(), health.transport.as_str(), health.carrier, health.has_ipv4)
    };
    let needs_blink = cur_mode == "booting"
        || thermal_warn
        || txrx_eff
        || (!quiet_mode && led_cfg.net_mode == "activity_orange")
        || sem_is_blink(led_cfg, cur_mode)
        || (!quiet_mode && matches!(cur_mode, "wake" | "online") && linuxtv_active && sem_is_blink_linuxtv(led_cfg));

    let eff_blink = if needs_blink { blink_phase } else { true };
    let ir_pulse_on = ir_pulse == IrPulse::Active;
    let snap_sig = format!(
        "{conf_sig:?}|{cur_mode}|{hs}|{ht}|{hc}|{hi}|{txrx_eff}|{thermal_warn}|{linuxtv_active}|{act_sig}|{eff_blink}|{ir_pulse_on}",
    );
    if last_snap_sig.as_deref() != Some(&snap_sig) {
        let flags = SnapshotFlags {
            txrx_active: txrx_eff,
            power_warning: thermal_warn,
            linuxtv_active,
            ir_pulse,
        };
        let targets = build_snapshot_targets(led_cfg, cur_mode, eff_blink, health, flags, &activity, None);
        apply_sysfs_fallback_if_any(led_cfg, &targets, health);
        pwm.set_targets(gpio_only_targets(led_cfg, targets));
        *last_snap_sig = Some(snap_sig);
    }

    let wait_ms = if ir_pulse_on { 120 } else if txrx_eff { 180 } else if cur_mode == "booting" || needs_blink { 400 } else { 900 };
    (wait_ms, txrx_eff)
}

fn sleep_interruptible(total_ms: u64) {
    let mut rem = total_ms;
    while rem > 0 {
        if STOP_REQUESTED.load(Ordering::SeqCst) || RELOAD_REQUESTED.load(Ordering::SeqCst) {
            break;
        }
        let step = rem.min(50);
        thread::sleep(Duration::from_millis(step));
        rem -= step;
    }
}

fn file_stat_sig(path: &str) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    Some((mtime, meta.len()))
}

fn fresh_mtime(path: &Path, max_age: Duration) -> Option<std::time::SystemTime> {
    let mtime = fs::metadata(path).ok()?.modified().ok()?;
    mtime.elapsed().ok().filter(|d| *d < max_age).map(|_| mtime)
}

/// `boot` = real system transitions (OTA, splash, mode switch) -> gentle Power/Net crossfade.
/// `loading` = brief Kodi busy dialogs while browsing -> steady yellow, never animated.
fn read_current_activity(cfg: &RuntimeConfig, linuxtv_active: bool) -> String {
    if Path::new(OTA_LOCK_DIR).exists() || fresh_mtime(Path::new(SPLASH_PID_FILE), Duration::from_secs(25)).is_some() {
        return "boot".to_string();
    }
    let loading_mt = fresh_mtime(Path::new(LOADING_FLAG_FILE), Duration::from_secs(25));
    if !linuxtv_active {
        return if loading_mt.is_some() { "boot".to_string() } else { String::new() };
    }
    let act_path = Path::new(&cfg.kodi_action_file)
        .parent()
        .unwrap_or_else(|| Path::new("/tmp/linuxbox-kodi-ipc"))
        .join("activity");
    let act_mt = fs::metadata(&act_path).ok().and_then(|m| m.modified().ok());
    if let Some(l_mt) = loading_mt
        && act_mt.is_none_or(|a_mt| a_mt < l_mt)
    {
        return "boot".to_string();
    }
    match read_trimmed(&act_path)
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("playing") => "playing".to_string(),
        Some("paused") => "paused".to_string(),
        Some("loading") => "loading".to_string(),
        Some("idle") => "idle".to_string(),
        _ => "active".to_string(),
    }
}

fn sem_is_blink(cfg: &LedConfig, key: &str) -> bool {
    cfg.semantics
        .get(key)
        .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("blink:"))
}

fn sem_is_blink_linuxtv(cfg: &LedConfig) -> bool {
    cfg.semantics
        .get("linuxtv")
        .or_else(|| cfg.semantics.get("busy"))
        .is_some_and(|v| v.trim().to_ascii_lowercase().starts_with("blink:"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::led_config_core::DriveState;
    use crate::led_effects_core::{NetHealth, compute_effective_drive};

    #[test]
    fn loads_ini_and_respects_soc_guardrails_and_gamma() {
        let tmp = std::env::temp_dir().join("lb_daemon_leds_test.conf");
        let ini = "\
[global]
preset = night_dim
power_mode = green_pure
net_mode = activity
intensity_pct = 50
standby_intensity_pct = 80
effect = solid
effect_speed = normal

[protected]
pins = gpiochip1:3,gpiochip2:11

[soc_guardrails]
critical_bus_pins = gpiochip1:22|emmc_cmd (GPIO1_C6)
probe_blocked_pins = gpiochip2:0|emmc pad

[led.power_ok]
chip = gpiochip3
line = 21
active_low = false
default_duty = 40

[led.power_standby]
chip = gpiochip0
line = 1
active_low = false
standby_duty = 60

[state.green]
group = power
pins = gpiochip3:21=high@40,gpiochip0:1=low

[state.red_weak]
group = power
pins = gpiochip3:21=low,gpiochip0:1=high@60

[state.net_green]
group = net
pins = gpiochip2:8=high,gpiochip2:14=low
";
        fs::write(&tmp, ini).unwrap();
        let cfg_rk = load_led_config(tmp.to_str().unwrap(), Some("RK3229"));
        let _ = fs::remove_file(&tmp);

        assert_eq!(cfg_rk.intensity_pct, 50);
        assert!(cfg_rk.critical_pins.contains(&("gpiochip1".into(), 22)));
        let mut gpio_rk = GpioClient::new(&cfg_rk);
        assert!(gpio_rk.is_blocked(&("gpiochip1".into(), 22)));
        assert!(!gpio_rk.set_state("gpiochip1", 22, DriveState::High));

        assert_eq!(compute_effective_drive(DriveState::High, Some(40), 50), (DriveState::High, Some(10)));
        assert_eq!(compute_effective_drive(DriveState::High, Some(60), 80), (DriveState::High, Some(38)));
        let health = NetHealth {
            status: "ok".into(), transport: "wired".into(), active_iface: "eth0".into(),
            carrier: true, has_ipv4: true, active_bytes: 0,
        };
        let targets = build_snapshot_targets(
            &cfg_rk, "wake", true, &health, SnapshotFlags::default(), "", None,
        );
        assert_eq!(targets.get(&("gpiochip3".into(), 21)).copied(), Some((DriveState::High, Some(10))));
        assert_eq!(targets.get(&("gpiochip2".into(), 8)).copied(), Some((DriveState::High, Some(25))));
    }

    #[test]
    fn non_rk322x_allows_expanded_gpio_banks() {
        let tmp = std::env::temp_dir().join("lb_daemon_s905_test.conf");
        fs::write(&tmp, "[protected]\npins = gpiochip1:3\n").unwrap();
        let cfg_s905 = load_led_config(tmp.to_str().unwrap(), Some("S905X3"));
        let _ = fs::remove_file(&tmp);

        let g = GpioClient::new(&cfg_s905);
        assert!(!g.is_blocked(&("gpiochip1".into(), 22)));
        assert!(!g.is_blocked(&("gpiochip4".into(), 80)));
        assert!(g.is_blocked(&("gpiochip1".into(), 3)));
    }
}
