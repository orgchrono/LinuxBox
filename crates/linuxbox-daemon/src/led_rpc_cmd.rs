//! GPIO test-cycle and JSON-line RPC (`--gpio-rpc`) handler for LED calibration.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, BufRead, Write};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, is_rk322x_soc, read_trimmed};
use crate::led_config_core::{DriveState, LedConfig, PinKey, parse_chip_line};
use crate::led_gpio::GpioClient;
use crate::led_hw_cmd::{
    DEBUG_GPIO_FILE, collect_live_classification, hiz_and_close_all, probe_candidates,
    release_kernel_gpio_leds, restart_led_daemon_if, stop_led_daemon,
};
use crate::led_inspect_core::{is_rk322x_probe_blocked, parse_debug_gpio};
use crate::led_state_core::state_group;

pub fn run_test_cycle(cfg: &RuntimeConfig, led_cfg: &LedConfig, delay_sec: f64, group_filter: &str) -> i32 {
    let gf = group_filter.trim().to_ascii_lowercase();
    let selected: Vec<_> = led_cfg
        .states
        .iter()
        .filter(|(n, _)| gf == "all" || state_group(led_cfg, n) == gf)
        .collect();
    if selected.is_empty() {
        println!("No [state.*] entries matching group '{gf}'.");
        return 1;
    }
    release_kernel_gpio_leds();
    let was_daemon = stop_led_daemon();
    let prev_state = read_trimmed(&cfg.power_state_file)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wake".into());
    let mut gpio = GpioClient::new(led_cfg);
    println!("=== LINUXBOX LED TEST-CYCLE (group={gf}, delay={delay_sec:.1}s) ===");
    for (sname, pins) in selected {
        for p in pins {
            let _ = gpio.set_state(&p.chip, p.line, p.state);
        }
        thread::sleep(Duration::from_millis(50));
        let cur = parse_debug_gpio(&fs::read_to_string(DEBUG_GPIO_FILE).unwrap_or_default());
        let summary: Vec<String> = pins
            .iter()
            .map(|p| {
                let obs = cur
                    .get(&(p.chip.clone(), p.line))
                    .map_or_else(|| "?:?".into(), |d| format!("{}:{}", d.direction, d.level));
                format!("{}:{}={:?}({obs})", p.chip, p.line, p.state)
            })
            .collect();
        println!(
            "  [{:5}] [{:12}] {}",
            state_group(led_cfg, sname),
            sname,
            summary.join(", ")
        );
        thread::sleep(Duration::from_secs_f64(delay_sec.max(0.2)));
    }
    hiz_and_close_all(&mut gpio);
    let _ = atomic_write_file(&cfg.power_state_file, format!("{prev_state}\n").as_bytes(), 0o644);
    restart_led_daemon_if(was_daemon);
    0
}

pub fn run_gpio_rpc(cfg: &RuntimeConfig, led_cfg: &LedConfig, version: &str) -> i32 {
    let was_daemon = stop_led_daemon();
    let prev_state = read_trimmed(&cfg.power_state_file)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wake".into());
    release_kernel_gpio_leds();
    let mut gpio = GpioClient::new(led_cfg);
    let rk322x = is_rk322x_soc(Some(&cfg.board_soc));
    println!("{}", json!({"ready": true, "version": version}));
    let _ = io::stdout().flush();

    for line_res in io::stdin().lock().lines() {
        let Ok(raw) = line_res else { break };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(Value::Object(req)) = serde_json::from_str::<Value>(trimmed) else {
            println!("{}", json!({"ok": false, "error": "Invalid JSON"}));
            let _ = io::stdout().flush();
            continue;
        };
        let op = req
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let resp = match op.as_str() {
            "inspect" => json!({"ok": true, "classification": collect_live_classification(cfg, led_cfg)}),
            "probe_electrical" => {
                let cls = collect_live_classification(cfg, led_cfg);
                let all_free = req.get("all_free").and_then(Value::as_bool).unwrap_or(false);
                json!({"ok": true, "probed": probe_candidates(cfg, led_cfg, &cls, all_free, &mut gpio)})
            }
            "set" => handle_rpc_set(&req, led_cfg, &mut gpio, rk322x),
            "release_all" => {
                hiz_and_close_all(&mut gpio);
                json!({"ok": true})
            }
            "quit" => {
                println!("{}", json!({"ok": true, "bye": true}));
                let _ = io::stdout().flush();
                break;
            }
            _ => json!({"ok": false, "error": format!("Unknown RPC op '{op}'")}),
        };
        println!("{resp}");
        let _ = io::stdout().flush();
    }

    hiz_and_close_all(&mut gpio);
    let _ = atomic_write_file(&cfg.power_state_file, format!("{prev_state}\n").as_bytes(), 0o644);
    restart_led_daemon_if(was_daemon);
    0
}

fn handle_rpc_set(
    req: &serde_json::Map<String, Value>,
    led_cfg: &LedConfig,
    gpio: &mut GpioClient,
    rk322x: bool,
) -> Value {
    let Some(raw_pins) = req.get("pins").and_then(Value::as_array) else {
        return json!({"ok": false, "error": "Field 'pins' is required"});
    };
    let mut validated: Vec<(String, u32, DriveState)> = Vec::new();
    let mut targets: BTreeSet<PinKey> = BTreeSet::new();
    for item in raw_pins {
        let chip = item.get("chip").and_then(Value::as_str).unwrap_or("").trim();
        let line = item.get("line").and_then(Value::as_u64);
        let state_s = item.get("state").and_then(Value::as_str).unwrap_or("");
        let (Some(ln), Some(st)) = (line, DriveState::parse(state_s)) else {
            return json!({"ok": false, "error": format!("Invalid pin/state entry: {item}")});
        };
        let Some(key) = parse_chip_line(&format!("{chip}:{ln}"), &led_cfg.valid_chips, led_cfg.max_lines) else {
            return json!({"ok": false, "error": format!("Invalid chip:line '{chip}:{ln}'")});
        };
        if (rk322x && is_rk322x_probe_blocked(&key)) || gpio.is_blocked(&key) {
            return json!({"ok": false, "error": format!("Protected/critical pin blocked: {}:{}", key.0, key.1)});
        }
        if targets.insert(key.clone()) {
            validated.push((key.0, key.1, st));
        }
    }
    let hiz_others = req.get("hiz_others").and_then(Value::as_bool).unwrap_or(false);
    let release_others = req.get("release_others").and_then(Value::as_bool).unwrap_or(true);
    if hiz_others || release_others {
        for held in gpio.held_keys() {
            if !targets.contains(&held) {
                if hiz_others {
                    let _ = gpio.set_state(&held.0, held.1, DriveState::Hiz);
                }
                gpio.release_pin(&held.0, held.1);
            }
        }
    }
    let mut applied = Vec::new();
    for (chip, line, st) in validated {
        if !gpio.set_state(&chip, line, st) {
            return json!({"ok": false, "error": format!("ioctl failed on {chip}:{line}={st:?}")});
        }
        let s = match st {
            DriveState::High => "high",
            DriveState::Low => "low",
            DriveState::Hiz => "hiz",
        };
        applied.push(json!({"chip": chip, "line": line, "state": s}));
    }
    json!({"ok": true, "applied": applied})
}
