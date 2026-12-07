//! Imperative Linux GPIO inspection, electrical readback/probing, test-cycle, and JSON-line RPC.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, is_rk322x_soc, read_trimmed, spawn_detached};
use crate::led_config_core::{DriveState, LedConfig, PinKey};
use crate::led_gpio::GpioClient;
use crate::led_inspect_core::{
    classify_electrical_signature, classify_pins, format_inspect_text, parse_debug_gpio,
    parse_pinconf_pins, parse_pinmux_pins,
};
use crate::led_state_core::state_group;

pub use crate::led_rpc_cmd::{run_gpio_rpc, run_test_cycle};

const PINMUX_FILE: &str = "/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinmux-pins";
const PINCONF_FILE: &str = "/sys/kernel/debug/pinctrl/pinctrl-rockchip-pinctrl/pinconf-pins";
pub(crate) const DEBUG_GPIO_FILE: &str = "/sys/kernel/debug/gpio";
const LEDS_GPIO_UNBIND: &str = "/sys/bus/platform/drivers/leds-gpio/unbind";
#[cfg(target_os = "linux")]
const PID_FILE: &str = "/run/linuxbox-led-ctl.pid";

pub fn release_kernel_gpio_leds() {
    let Ok(entries) = fs::read_dir("/sys/bus/platform/drivers/leds-gpio") else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !matches!(name.as_str(), "bind" | "unbind" | "uevent" | "module") {
            let _ = fs::write(LEDS_GPIO_UNBIND, format!("{name}\n"));
        }
    }
}

pub(crate) fn kernel_gpio_leds_bound() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/leds") else { return false };
    entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        (name.starts_with("linuxbox:") || name.starts_with("btv:")) && e.path().join("trigger").exists()
    })
}

#[cfg(target_os = "linux")]
pub(crate) fn running_led_daemon_pid() -> Option<i32> {
    let pid = read_trimmed(PID_FILE)?.parse::<i32>().ok()?;
    // SAFETY: Signal `0` probes process existence for a positive PID without sending a signal.
    let alive = pid > 0 && unsafe { libc::kill(pid, 0) } == 0;
    alive.then_some(pid)
}

pub(crate) fn stop_led_daemon() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Some(pid) = running_led_daemon_pid() {
            // SAFETY: Sends `SIGTERM` cleanly to the verified running LED daemon PID.
            unsafe { libc::kill(pid, libc::SIGTERM); }
            for _ in 0..60 {
                // SAFETY: Signal `0` polls whether `pid` has exited yet.
                if unsafe { libc::kill(pid, 0) } != 0 {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            return true;
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    false
}

pub(crate) fn restart_led_daemon_if(was_running: bool) {
    if was_running && let Ok(exe) = std::env::current_exe() {
        let s = exe.to_string_lossy().into_owned();
        let _ = spawn_detached(&s, &["led-daemon"]);
    }
}

#[cfg(target_os = "linux")]
#[allow(clippy::cast_possible_wrap)] // Linux GPIO chardev ioctl constants pass bit-preserved to musl libc::ioctl
const fn gpio_ioctl_cmd(raw: u32) -> libc::Ioctl {
    raw as _
}

#[cfg_attr(not(target_os = "linux"), allow(unused_variables, unused_mut))]
fn read_ioctl_ranges_and_busy(led_cfg: &LedConfig, is_rk322x: bool) -> (Vec<(String, u32)>, BTreeMap<PinKey, String>) {
    let mut busy = BTreeMap::new();
    let mut ranges = Vec::new();
    #[cfg(target_os = "linux")]
    {
        const GPIO_GET_CHIPINFO_IOCTL: u32 = 0x8044_B401;
        const GPIO_GET_LINEINFO_IOCTL: u32 = 0xC048_B402;
        const GPIOLINE_FLAG_KERNEL: u32 = 0x01;
        for chip in &led_cfg.valid_chips {
            let dev = format!("/dev/{chip}");
            if !Path::new(&dev).exists() {
                continue;
            }
            let Ok(cp) = std::ffi::CString::new(dev.as_str()) else { continue };
            // SAFETY: `cp` is a valid NUL-terminated path opened read-only and checked before use.
            let fd = unsafe { libc::open(cp.as_ptr(), libc::O_RDONLY) };
            if fd < 0 {
                continue;
            }
            let mut cnt = if is_rk322x { 32u32 } else { led_cfg.max_lines };
            let mut chip_info = [0u8; 68];
            // SAFETY: `fd` is a valid gpiochip fd and `chip_info` matches `sizeof(struct gpiochip_info)` (`68` bytes).
            if unsafe { libc::ioctl(fd, gpio_ioctl_cmd(GPIO_GET_CHIPINFO_IOCTL), chip_info.as_mut_ptr()) } == 0 {
                let c_val = u32::from_le_bytes([chip_info[64], chip_info[65], chip_info[66], chip_info[67]]);
                if c_val > 0 && c_val <= led_cfg.max_lines {
                    cnt = c_val;
                }
            }
            ranges.push((chip.clone(), cnt));
            for line in 0..cnt {
                let mut info = [0u8; 72];
                info[..4].copy_from_slice(&line.to_le_bytes());
                // SAFETY: `info` matches `sizeof(struct gpioline_info)` (`72` bytes) for `GPIO_GET_LINEINFO_IOCTL`.
                if unsafe { libc::ioctl(fd, gpio_ioctl_cmd(GPIO_GET_LINEINFO_IOCTL), info.as_mut_ptr()) } != 0 {
                    continue;
                }
                let flags = u32::from_le_bytes([info[4], info[5], info[6], info[7]]);
                let cons_slice = &info[40..72];
                let nul_end = cons_slice.iter().position(|&b| b == 0).unwrap_or(cons_slice.len());
                let consumer = String::from_utf8_lossy(&cons_slice[..nul_end]).trim().to_string();
                if (flags & GPIOLINE_FLAG_KERNEL) != 0 || !consumer.is_empty() {
                    busy.insert((chip.clone(), line), if consumer.is_empty() { "kernel".into() } else { consumer });
                }
            }
            // SAFETY: `fd` is a valid open gpiochip descriptor closed once after scanning lines.
            unsafe { libc::close(fd); }
        }
    }
    if ranges.is_empty() {
        ranges = led_cfg.valid_chips.iter().map(|c| (c.clone(), 32)).collect();
    }
    (ranges, busy)
}

pub fn collect_live_classification(cfg: &RuntimeConfig, led_cfg: &LedConfig) -> Value {
    let rk322x = is_rk322x_soc(Some(&cfg.board_soc));
    let pinmux = parse_pinmux_pins(&fs::read_to_string(PINMUX_FILE).unwrap_or_default());
    let pinconf = parse_pinconf_pins(&fs::read_to_string(PINCONF_FILE).unwrap_or_default());
    let dbg = parse_debug_gpio(&fs::read_to_string(DEBUG_GPIO_FILE).unwrap_or_default());
    let (ranges, busy) = read_ioctl_ranges_and_busy(led_cfg, rk322x);
    classify_pins(&led_cfg.protected, &led_cfg.guardrails, &ranges, &pinmux, &dbg, &pinconf, &busy)
}

pub fn run_inspect(cfg: &RuntimeConfig, led_cfg: &LedConfig, as_json: bool, version: &str) -> i32 {
    let cls = collect_live_classification(cfg, led_cfg);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&cls).unwrap_or_else(|_| "{}".into()));
    } else {
        println!("{}", format_inspect_text(&cls, version, kernel_gpio_leds_bound()));
    }
    0
}

pub(crate) fn hiz_and_close_all(gpio: &mut GpioClient) {
    for held in gpio.held_keys() {
        let _ = gpio.set_state(&held.0, held.1, DriveState::Hiz);
    }
    gpio.close_all();
}

pub fn run_verify_electrical(cfg: &RuntimeConfig, led_cfg: &LedConfig) -> i32 {
    let mut errors: Vec<String> = Vec::new();
    release_kernel_gpio_leds();
    let pre = parse_debug_gpio(&fs::read_to_string(DEBUG_GPIO_FILE).unwrap_or_default());
    let mut prot_viol = Vec::new();
    for pin in led_cfg.protected.union(&led_cfg.critical_pins) {
        if let Some(e) = pre.get(pin)
            && matches!(e.consumer.as_str(), "linuxbox-led" | "btv-led")
        {
            prot_viol.push(format!("{}:{}", pin.0, pin.1));
        }
    }
    if !prot_viol.is_empty() {
        errors.push(format!("Protected/bus pins held by linuxbox-led: {}", prot_viol.join(", ")));
    }

    let was_daemon = stop_led_daemon();
    let prev_state = read_trimmed(&cfg.power_state_file).filter(|s| !s.is_empty()).unwrap_or_else(|| "wake".into());
    let mut states_checked = Vec::new();
    let mut gpio = GpioClient::new(led_cfg);
    if led_cfg.states.is_empty() {
        errors.push("No [state.*] truth-table entries found in leds.conf".into());
    } else {
        for (sname, pins) in &led_cfg.states {
            for p in pins {
                if !gpio.set_state(&p.chip, p.line, p.state) {
                    errors.push(format!("state '{sname}': failed to set {}:{}={:?}", p.chip, p.line, p.state));
                }
            }
            thread::sleep(Duration::from_millis(50));
            let cur = parse_debug_gpio(&fs::read_to_string(DEBUG_GPIO_FILE).unwrap_or_default());
            let mut pin_res = Vec::new();
            for p in pins {
                let exp = match p.state { DriveState::High => "high", DriveState::Low => "low", DriveState::Hiz => "hiz" };
                let Some(obs) = cur.get(&(p.chip.clone(), p.line)) else {
                    errors.push(format!("state '{sname}': missing readback in debugfs for {}:{}", p.chip, p.line));
                    pin_res.push(json!({"pin": format!("{}:{}", p.chip, p.line), "expected": exp, "observed": Value::Null, "ok": false}));
                    continue;
                };
                let ok = match p.state {
                    DriveState::Hiz => obs.direction == "in",
                    DriveState::High => obs.direction == "out" && obs.level == "hi",
                    DriveState::Low => obs.direction == "out" && obs.level == "lo",
                };
                if !ok {
                    errors.push(format!("state '{sname}': {}:{} expected {exp}, got {} {}", p.chip, p.line, obs.direction, obs.level));
                }
                pin_res.push(json!({"pin": format!("{}:{}", p.chip, p.line), "expected": exp, "observed": format!("{} {}", obs.direction, obs.level), "ok": ok}));
            }
            states_checked.push(json!({"state": sname, "group": state_group(led_cfg, sname), "pins": pin_res}));
        }
    }
    hiz_and_close_all(&mut gpio);
    let _ = atomic_write_file(&cfg.power_state_file, format!("{prev_state}\n").as_bytes(), 0o644);
    restart_led_daemon_if(was_daemon);

    let ok = errors.is_empty() && prot_viol.is_empty();
    println!("{}", json!({"ok": ok, "protected_violations": prot_viol, "states_checked": states_checked, "errors": errors}));
    i32::from(!ok)
}

pub(crate) fn probe_candidates(_cfg: &RuntimeConfig, led_cfg: &LedConfig, cls: &Value, include_all_free: bool, gpio: &mut GpioClient) -> Vec<Value> {
    let mut cands: Vec<Value> = cls["known_led_candidates"].as_array().cloned().unwrap_or_default();
    if include_all_free {
        cands.extend(cls["free_unclaimed"].as_array().cloned().unwrap_or_default());
    }
    let settle = Duration::from_millis(15);
    let mut scored: Vec<(i64, i64, isize, Value)> = Vec::new();
    for (idx, cand) in cands.into_iter().enumerate() {
        let chip = cand["chip"].as_str().unwrap_or("").to_string();
        let line = u32::try_from(cand["line"].as_u64().unwrap_or(0)).unwrap_or(0);
        let key = (chip.clone(), line);
        if led_cfg.guardrails.is_probe_blocked(&key) || gpio.is_blocked(&key) {
            continue;
        }
        let _ = gpio.set_state(&chip, line, DriveState::High);
        thread::sleep(settle);
        let ah = gpio.read_input(&chip, line);
        thread::sleep(settle);
        let _ = gpio.set_state(&chip, line, DriveState::Low);
        thread::sleep(settle);
        let al = gpio.read_input(&chip, line);
        gpio.release_pin(&chip, line);
        if !Path::new("/etc/linuxbox/leds.conf").is_file() && !Path::new("/etc/os-release").is_file() {
            continue;
        }
        let is_known = led_cfg.guardrails.known_led_candidates.contains(&key);
        let sig = classify_electrical_signature(ah, al, cand["pinconf"].as_str().unwrap_or(""), is_known);
        let mut entry = cand;
        entry["after_high"] = ah.map_or(Value::Null, Value::from);
        entry["after_low"] = al.map_or(Value::Null, Value::from);
        entry["signature"] = sig["signature"].clone();
        entry["electrical_score"] = sig["electrical_score"].clone();
        entry["priority_score"] = sig["priority_score"].clone();
        entry["electrical_note"] = sig["note"].clone();
        let ps = sig["priority_score"].as_i64().unwrap_or(0);
        let es = sig["electrical_score"].as_i64().unwrap_or(0);
        scored.push((ps, es, -isize::try_from(idx).unwrap_or(isize::MAX), entry));
    }
    scored.sort_by_key(|a| std::cmp::Reverse((a.0, a.1, a.2)));
    scored.into_iter().map(|x| x.3).collect()
}

pub fn run_electrical_probe(cfg: &RuntimeConfig, led_cfg: &LedConfig, include_all_free: bool, as_json: bool) -> i32 {
    let was_daemon = stop_led_daemon();
    let prev_state = read_trimmed(&cfg.power_state_file).filter(|s| !s.is_empty()).unwrap_or_else(|| "wake".into());
    release_kernel_gpio_leds();
    let cls = collect_live_classification(cfg, led_cfg);
    let mut gpio = GpioClient::new(led_cfg);
    let probed = probe_candidates(cfg, led_cfg, &cls, include_all_free, &mut gpio);
    gpio.close_all();
    let _ = atomic_write_file(&cfg.power_state_file, format!("{prev_state}\n").as_bytes(), 0o644);
    restart_led_daemon_if(was_daemon);
    if as_json {
        println!("{}", json!({"probed": probed}));
    } else {
        for p in &probed {
            println!("{}:{} ({}) sig={} score={}", p["chip"].as_str().unwrap_or(""), p["line"], p["rk"].as_str().unwrap_or(""), p["signature"].as_str().unwrap_or(""), p["priority_score"]);
        }
    }
    0
}
