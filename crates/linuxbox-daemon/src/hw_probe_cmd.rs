//! Imperative Multi-ARM sysfs/procfs hardware probe and Dev Mode CLI handler.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, kodi_jsonrpc, load_json_file, read_trimmed, unix_now_secs};
use crate::hw_probe_core::{classify_arm_platform, format_probe_summary, merge_dev_mode};
use crate::hw_probe_export_core::{export_merged_remote_toml, render_board_scaffold_toml};
use crate::hw_probe_sysfs::{
    collect_rc_devices, detect_blocks, detect_wifi_and_ouis, read_dt_strings, sorted_dir_names,
};
use crate::web_leds::run_led_ctl;

const ELOGIND_POWER_GUARD_FILE: &str = "/etc/elogind/logind.conf.d/10-linuxbox-power.conf";

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let val_after = |flag: &str| -> Option<&str> {
        args.windows(2).find_map(|w| if w[0] == flag { Some(w[1].as_str()) } else { None })
    };

    if let Some(out_spec) = val_after("--export-remote") {
        let rid = val_after("--remote-id").unwrap_or("custom-captured");
        let toml_txt = export_remote_toml_str(cfg, rid);
        if out_spec == "-" {
            print!("{toml_txt}");
            return 0;
        }
        if atomic_write_file(out_spec, toml_txt.as_bytes(), 0o644).is_err() {
            return 1;
        }
        println!("{}", json!({"ok": true, "path": out_spec}));
        return 0;
    }

    if let Some(out_path) = val_after("--export-board") {
        let toml_txt = export_board_toml_str(cfg, true);
        if atomic_write_file(out_path, toml_txt.as_bytes(), 0o644).is_err() {
            return 1;
        }
        println!("{}", json!({"ok": true, "path": out_path}));
        return 0;
    }

    if has("--scaffold-toml") {
        print!("{}", export_board_toml_str(cfg, true));
        return 0;
    }

    if has("--dev-enable") || has("--dev-disable") || val_after("--dev-set").is_some() {
        let mut patch = serde_json::Map::new();
        if has("--dev-enable") {
            patch.insert("enabled".into(), Value::Bool(true));
        }
        if has("--dev-disable") {
            patch.insert("enabled".into(), Value::Bool(false));
            patch.insert("kodi_debug_osd".into(), Value::Bool(false));
            patch.insert("adb_enabled".into(), Value::Bool(false));
        }
        if let Some(raw_patch) = val_after("--dev-set") {
            if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw_patch) {
                for (k, v) in obj {
                    patch.insert(k, v);
                }
            } else {
                eprintln!("[err] Invalid --dev-set JSON");
                return 1;
            }
        }
        let Ok(next) = apply_dev_patch(cfg, &patch) else {
            return 1;
        };
        println!("{}", json!({"ok": true, "dev_mode": next}));
        return 0;
    }

    if has("--dev-status") {
        println!("{}", load_dev_mode_value(cfg));
        return 0;
    }

    let probe = collect_probe_value(cfg, true);
    if has("--summary") {
        println!("{}", format_probe_summary(&probe));
    } else {
        println!("{probe}");
    }
    0
}

pub(crate) fn load_dev_mode_value(cfg: &RuntimeConfig) -> Value {
    let existing = fs::read_to_string(&cfg.dev_mode_file).ok();
    merge_dev_mode(existing.as_deref(), None, None)
}

pub(crate) fn apply_dev_patch(
    cfg: &RuntimeConfig,
    patch: &serde_json::Map<String, Value>,
) -> Result<Value, String> {
    let existing = fs::read_to_string(&cfg.dev_mode_file).ok();
    let next = merge_dev_mode(existing.as_deref(), Some(&Value::Object(patch.clone())), Some(unix_now_secs()));
    let text = format!("{}\n", serde_json::to_string_pretty(&next).unwrap_or_else(|_| "{}".into()));
    atomic_write_file(&cfg.dev_mode_file, text.as_bytes(), 0o644)
        .map_err(|e| format!("Failed writing {}: {e}", cfg.dev_mode_file))?;
    crate::adb_daemon::notify_config_changed();
    if patch.contains_key("kodi_debug_osd") {
        let on = next["kodi_debug_osd"].as_bool().unwrap_or(false);
        let _ = crate::perf_hud::set_perf_hud(on);
        let _ = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Settings.SetSettingValue",
            Some(json!({"setting": "debug.showloginfo", "value": false})),
            800,
        );
    }
    Ok(next)
}

fn probe_ram_mb() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|txt| {
            txt.lines()
                .find(|ln| ln.starts_with("MemTotal:"))
                .and_then(|ln| ln.split_whitespace().nth(1)?.parse::<u64>().ok())
                .map(|kb| kb.saturating_add(512).saturating_div(1024).max(1))
        })
        .unwrap_or(0)
}

fn probe_thermal_c() -> Option<f64> {
    sorted_dir_names("/sys/class/thermal", "thermal_zone")
        .into_iter()
        .find_map(|tz| {
            read_trimmed(format!("/sys/class/thermal/{tz}/temp"))?
                .parse::<i32>()
                .ok()
                .map(|raw| {
                    let c = if raw > 200 { f64::from(raw) / 1000.0 } else { f64::from(raw) };
                    (c * 10.0).round() / 10.0
                })
        })
}

pub(crate) fn collect_probe_value(cfg: &RuntimeConfig, include_led_inspect: bool) -> Value {
    let models = read_dt_strings("/proc/device-tree/model");
    let model = models.first().cloned().unwrap_or_else(|| "unknown".into());
    let compat = read_dt_strings("/proc/device-tree/compatible");
    let uname_arch = read_trimmed("/proc/sys/kernel/osrelease").map_or_else(|| std::env::consts::ARCH.to_string(), |_| std::env::consts::ARCH.to_string());
    let kernel = read_trimmed("/proc/sys/kernel/osrelease").unwrap_or_default();
    let plat = classify_arm_platform(&compat, &uname_arch, &model);

    let ram_mb = probe_ram_mb();

    let (blocks_detail, blocks, storage_kind) = detect_blocks();
    let (net_ifaces, mac_ouis, wifi_hints) = detect_wifi_and_ouis();
    let bt_adapters = sorted_dir_names("/sys/class/bluetooth", "hci");
    let rc_devices = collect_rc_devices();
    let alsa_cards = Command::new("aplay")
        .arg("-l")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_default(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|ln| ln.starts_with("card "))
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        });

    let input_devices: Vec<String> = sorted_dir_names("/dev/input", "event")
        .into_iter()
        .map(|ev| {
            let nm = read_trimmed(format!("/sys/class/input/{ev}/device/name")).unwrap_or_default();
            format!("{ev}:{nm}")
        })
        .collect();

    let drm_outputs: Vec<String> = sorted_dir_names("/sys/class/drm", "card")
        .into_iter()
        .filter(|nm| nm.contains('-'))
        .filter_map(|nm| {
            let p = Path::new("/sys/class/drm").join(&nm);
            if p.join("status").is_file() || p.join("enabled").is_file() {
                let st = read_trimmed(p.join("status")).unwrap_or_else(|| "?".into());
                Some(format!("{nm}={st}"))
            } else {
                None
            }
        })
        .collect();

    let vpu_nodes: Vec<String> = sorted_dir_names("/sys/class/video4linux", "video")
        .into_iter()
        .filter_map(|v| read_trimmed(format!("/sys/class/video4linux/{v}/name")))
        .collect();

    let thermal_c = probe_thermal_c();

    let cpu_governor = sorted_dir_names("/sys/devices/system/cpu/cpufreq", "policy")
        .into_iter()
        .find_map(|p| read_trimmed(format!("/sys/devices/system/cpu/cpufreq/{p}/scaling_governor")))
        .unwrap_or_default();

    let gpu_governor = fs::read_dir("/sys/class/devfreq")
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| e.file_name().to_string_lossy().contains("gpu"))
        .and_then(|e| read_trimmed(e.path().join("governor")))
        .unwrap_or_default();

    let led_inspect = if include_led_inspect {
        run_led_ctl(&cfg.led_ctl_bin, &["--inspect-json"])
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    } else {
        None
    };

    let elogind_power_guard = fs::read_to_string(ELOGIND_POWER_GUARD_FILE)
        .is_ok_and(|t| t.contains("HandlePowerKey=ignore"));
    let dev_mode = merge_dev_mode(fs::read_to_string(&cfg.dev_mode_file).ok().as_deref(), None, None);
    let cpu_cores = std::thread::available_parallelism().map_or(1, usize::from);

    json!({
        "model": model, "compatible": compat, "uname_arch": uname_arch, "kernel": kernel,
        "cpu_cores": cpu_cores, "soc_family": plat.soc_family, "soc": plat.soc, "arch": plat.arch,
        "gpu_driver": plat.gpu_driver, "vpu_driver": plat.vpu_driver, "boot_mode": plat.boot_mode,
        "uart_console": plat.uart_console, "uart_earlycon": plat.uart_earlycon,
        "dtb_guess": plat.dtb_guess, "fallback_dtb": plat.fallback_dtb,
        "lba_idbloader": plat.lba_idbloader, "lba_uboot_fit": plat.lba_uboot_fit,
        "lba_trust": plat.lba_trust, "lba_boot_part": plat.lba_boot_part,
        "ram_mb": ram_mb, "storage_kind": storage_kind, "blocks": blocks,
        "blocks_detail": blocks_detail, "drm_outputs": drm_outputs, "vpu_nodes": vpu_nodes,
        "alsa_cards": alsa_cards, "net_ifaces": net_ifaces, "mac_ouis": mac_ouis,
        "wifi_hints": wifi_hints, "bt_adapters": bt_adapters, "rc_devices": rc_devices,
        "input_devices": input_devices, "thermal_c": thermal_c, "cpu_governor": cpu_governor,
        "gpu_governor": gpu_governor, "elogind_power_guard": elogind_power_guard,
        "dev_mode": dev_mode, "led_inspect": led_inspect,
    })
}

pub(crate) fn export_board_toml_str(cfg: &RuntimeConfig, refresh: bool) -> String {
    let probe = collect_probe_value(cfg, refresh);
    render_board_scaffold_toml(&probe, &cfg.constants, None)
}

pub(crate) fn export_remote_toml_str(cfg: &RuntimeConfig, remote_id: &str) -> String {
    let rj_path = cfg
        .constants
        .get("paths")
        .and_then(|p| p.get("remote_json"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("/etc/linuxbox/remote.json");
    let remote_doc = load_json_file(rj_path);
    let actions_doc = load_json_file(&cfg.ir_actions_path);
    let overrides_doc = load_json_file(&cfg.ir_overrides_path);
    export_merged_remote_toml(
        remote_id,
        &remote_doc,
        &actions_doc,
        &overrides_doc,
        &cfg.constants,
    )
}
