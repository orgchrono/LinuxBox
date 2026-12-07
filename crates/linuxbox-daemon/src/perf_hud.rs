//! Unified telemetry sampler, shared sysfs/`statvfs` readers, and HUD IPC controller.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::accounts_ipc::detect_lan_ip;
use crate::common::{atomic_write_file, read_trimmed};
use crate::common_cfg::json_str;
use crate::common_env::load_json_file;
use crate::perf_hud_core::{
    CoreCounters, NetCounters, PerfHudSnapshot, compute_cpu_avg_pct, compute_cpu_usage,
    compute_pct, compute_ram_pct, parse_meminfo_mb, parse_proc_net_dev, parse_proc_stat_cores,
};
use crate::perf_hud_fmt_core::{
    compute_net_rates, format_core_columns, format_cpu_meta, format_gpu_line, format_mem_line,
    format_net_line, format_perf_hud_json, format_uptime_load, format_vpu_line,
};
use crate::perf_hud_img_core::{HudHistory, HudImgFrame, render_perf_hud_png};
pub(crate) use crate::perf_hud_sysfs::{
    read_cpu_freq_khz, read_gpu_metrics, read_root_disk_bytes, read_soc_temp_mc,
};
use crate::perf_hud_sysfs::{read_vpu_active, read_zram_mm_stat_mb};
use crate::theme_core::{ThemePalette, resolve_theme};

const AUTO_FLAG_PATH: &str = "/run/linuxbox-perf-hud.pcbox-auto";
const MANUAL_OFF_PATH: &str = "/run/linuxbox-perf-hud.manual-off";

struct HudPaths {
    flag: String, json: String, img_prefix: String, theme_json: String, display_json: String,
    mode: String, #[cfg(target_os = "linux")] pid: String, session_mode: String, default_mode: String,
}

fn cached_constants() -> &'static serde_json::Value {
    static CONSTS: OnceLock<serde_json::Value> = OnceLock::new();
    CONSTS.get_or_init(|| load_json_file("/etc/linuxbox/constants.json"))
}

fn hud_paths() -> &'static HudPaths {
    static PATHS: OnceLock<HudPaths> = OnceLock::new();
    PATHS.get_or_init(|| {
        let p = &cached_constants()["paths"];
        HudPaths {
            flag: json_str(p, "perf_hud_flag", "/run/linuxbox-perf-hud.on"),
            json: json_str(p, "perf_hud_json", "/run/linuxbox-perf-hud.json"),
            img_prefix: json_str(p, "perf_hud_img_prefix", "/run/linuxbox-perf-hud"),
            theme_json: json_str(p, "theme_json", "/etc/linuxbox/theme.json"),
            display_json: json_str(p, "display_json", "/etc/linuxbox/display.json"),
            mode: json_str(p, "perf_hud_mode", "/run/linuxbox-perf-hud.mode"),
            #[cfg(target_os = "linux")]
            pid: json_str(p, "perf_hud_pid", "/run/linuxbox-perf-hud.pid"),
            session_mode: json_str(p, "session_mode_file", "/run/linuxbox-session-mode"),
            default_mode: json_str(p, "default_mode_file", "/etc/linuxbox/default-mode"),
        }
    })
}

#[derive(Default)]
struct HudSamplerState {
    cores: [Option<CoreCounters>; 4], vpu_irqs: Option<(String, u64)>, net: Option<NetCounters>,
    last_net_at: Option<Instant>, disk_ticks: u8, disk_used_mb: u64, disk_total_mb: u64,
    hist: HudHistory, frame_idx: u8,
}

fn active_hud_theme() -> ThemePalette {
    let p = hud_paths();
    let tid = load_json_file(&p.theme_json)["id"].as_str().map(str::to_string)
        .or_else(|| load_json_file(&p.display_json)["theme"].as_str().map(str::to_string))
        .unwrap_or_else(|| "cyberdark".into());
    resolve_theme(cached_constants(), &tid)
}

fn remove_hud_images() {
    let pref = &hud_paths().img_prefix;
    for i in 0..=1 {
        let _ = fs::remove_file(format!("{pref}-{i}.png"));
    }
}

pub fn is_perf_hud_enabled() -> bool {
    Path::new(&hud_paths().flag).is_file()
}

pub fn read_perf_hud_mode() -> &'static str {
    if read_trimmed(&hud_paths().mode).is_some_and(|m| m.eq_ignore_ascii_case("window")) {
        "window"
    } else {
        "desktop"
    }
}

pub fn notify_hud_overlay() {
    #[cfg(target_os = "linux")]
    for p in [hud_paths().pid.as_str(), "/tmp/linuxbox-perf-hud.pid"] {
        if let Some(raw) = read_trimmed(p)
            && let Ok(pid) = raw.parse::<libc::pid_t>()
            && pid > 1
        {
            // SAFETY: Sends `SIGUSR1` to a live PID recorded by `linuxbox-perf-hud`.
            unsafe {
                let _ = libc::kill(pid, libc::SIGUSR1);
            }
            return;
        }
    }
}

fn escalate_perf_hud(args: &[&str]) -> bool {
    let mut full = vec!["-n", "/usr/local/bin/linuxbox-daemon", "perf-hud"];
    full.extend_from_slice(args);
    Command::new("sudo").args(&full).status().is_ok_and(|s| s.success())
}

pub fn set_perf_hud_mode(mode: &str) -> &'static str {
    let norm = if mode.trim().eq_ignore_ascii_case("window") { "window" } else { "desktop" };
    let _ = fs::create_dir_all("/run");
    if atomic_write_file(&hud_paths().mode, format!("{norm}\n").as_bytes(), 0o644).is_err()
        && escalate_perf_hud(&["mode", norm])
    {
        return read_perf_hud_mode();
    }
    if !is_perf_hud_enabled() {
        let _ = set_perf_hud(true);
    }
    notify_hud_overlay();
    norm
}

pub fn toggle_perf_hud_mode() -> &'static str {
    set_perf_hud_mode(if read_perf_hud_mode() == "window" { "desktop" } else { "window" })
}

pub(crate) fn read_session_mode() -> String {
    let p = hud_paths();
    read_trimmed(&p.session_mode)
        .filter(|s| !s.is_empty())
        .or_else(|| read_trimmed(&p.default_mode).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "linuxtv".into())
        .to_ascii_lowercase()
}

fn build_snapshot(visible: bool, state: &mut HudSamplerState) -> String {
    let curr_cores = fs::read_to_string("/proc/stat").map_or([None; 4], |r| parse_proc_stat_cores(&r));
    let pcts = compute_cpu_usage(&state.cores, &curr_cores);
    state.cores = curr_cores;

    let gov = read_trimmed("/sys/devices/system/cpu/cpufreq/policy0/scaling_governor")
        .or_else(|| read_trimmed("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"));
    let khz = read_cpu_freq_khz();
    let temp_mc = read_soc_temp_mc();
    let mem = fs::read_to_string("/proc/meminfo").map_or_default(|r| parse_meminfo_mb(&r));
    let (gpu_hz, gpu_util, gpu_gov) = read_gpu_metrics();
    let (vpu_active, vpu_engine) = read_vpu_active(&mut state.vpu_irqs);

    if state.disk_ticks == 0 || state.disk_total_mb == 0 {
        let (used_b, total_b, _) = read_root_disk_bytes();
        let mib: u128 = 1024 * 1024;
        state.disk_used_mb = u64::try_from(used_b / mib).unwrap_or(0);
        state.disk_total_mb = u64::try_from(total_b / mib).unwrap_or(0);
    }
    state.disk_ticks = (state.disk_ticks + 1) % 10;

    let elapsed_ms = state.last_net_at.map_or(1000, |t| u64::try_from(t.elapsed().as_millis()).unwrap_or(1000));
    state.last_net_at = Some(Instant::now());
    let curr_net = fs::read_to_string("/proc/net/dev").ok().and_then(|r| parse_proc_net_dev(&r));
    let rates = compute_net_rates(state.net.as_ref(), curr_net.as_ref(), elapsed_ms);
    let lan_ip = detect_lan_ip();
    let net_line = format_net_line(state.net.as_ref(), curr_net.as_ref(), Some(&lan_ip));
    let net_iface = curr_net.as_ref().map_or("", |n| n.iface.as_str()).to_string();
    state.net = curr_net;

    let up_line = format_uptime_load(read_trimmed("/proc/uptime").as_deref(), read_trimmed("/proc/loadavg").as_deref());
    let mode = read_session_mode();
    let cpu_meta = format_cpu_meta(gov.as_deref(), khz, temp_mc);
    let cores = format_core_columns(pcts);
    let gpu = format_gpu_line(gpu_hz, gpu_util, gpu_gov.as_deref());
    let vpu = format_vpu_line(vpu_active, vpu_engine.as_deref(), &mem);
    let mem_line = format_mem_line(&mem);

    let (cpu_pct, ram_pct) = (compute_cpu_avg_pct(pcts), compute_ram_pct(&mem));
    let (cpu_mhz, gpu_clock_mhz, gpu_pct) = (khz.unwrap_or(0) / 1000, gpu_hz.unwrap_or(0) / 1_000_000, gpu_util.unwrap_or(0));
    let soc_deg_c = temp_mc.map(|mc| mc / 1000);
    let (_, zram_compr_mb) = read_zram_mm_stat_mb();
    let mut img_path = String::new();
    if visible && mode != "pcbox" {
        state.hist.push(cpu_pct, ram_pct, rates.rx_kbs, rates.tx_kbs);
        state.frame_idx ^= 1;
        let next_img = format!("{}-{}.png", hud_paths().img_prefix, state.frame_idx);
        let frame = HudImgFrame {
            uptime: &up_line, temp_c: soc_deg_c, cpu_pct, cpu_mhz, gpu_mhz: gpu_clock_mhz, gpu_pct, core_pcts: pcts,
            ram_pct, ram_used_mb: mem.used_mb, ram_total_mb: mem.total_mb,
            zram_pct: compute_pct(mem.swap_used_mb, mem.swap_total_mb),
            zram_used_mb: mem.swap_used_mb, zram_total_mb: mem.swap_total_mb, vpu_active,
            cma_free_mb: mem.cma_free_mb, cma_total_mb: mem.cma_total_mb,
            disk_pct: compute_pct(state.disk_used_mb, state.disk_total_mb),
            disk_used_mb: state.disk_used_mb, disk_total_mb: state.disk_total_mb,
            net_iface: &net_iface, net_ip: &lan_ip, net_rx_kbs: rates.rx_kbs, net_tx_kbs: rates.tx_kbs,
        };
        let png = render_perf_hud_png(&frame, &state.hist, &active_hud_theme());
        if atomic_write_file(&next_img, &png, 0o644).is_ok() {
            img_path = next_img;
        }
    }

    format_perf_hud_json(&PerfHudSnapshot {
        visible, mode: &mode, hud_mode: read_perf_hud_mode(), cpu_meta: &cpu_meta, cores: &cores, core_pcts: pcts,
        gpu: &gpu, vpu: &vpu, net: &net_line, mem: &mem_line, uptime: &up_line, cpu_pct, cpu_mhz, temp_c: soc_deg_c, ram_pct,
        ram_used_mb: mem.used_mb, ram_total_mb: mem.total_mb, zram_used_mb: mem.swap_used_mb, zram_compr_mb,
        zram_total_mb: mem.swap_total_mb, cma_free_mb: mem.cma_free_mb, cma_total_mb: mem.cma_total_mb,
        gpu_mhz: gpu_clock_mhz, gpu_pct, vpu_active, disk_used_mb: state.disk_used_mb, disk_total_mb: state.disk_total_mb,
        net_iface: &net_iface, net_ip: &lan_ip, net_rx_kbs: rates.rx_kbs, net_tx_kbs: rates.tx_kbs,
        img_path: &img_path,
    })
}

fn write_hud_off_json() {
    remove_hud_images();
    let empty = [String::new(), String::new(), String::new(), String::new()];
    let off = format_perf_hud_json(&PerfHudSnapshot {
        visible: false, mode: &read_session_mode(), hud_mode: read_perf_hud_mode(), cpu_meta: "", cores: &empty,
        core_pcts: [0; 4], gpu: "", vpu: "", net: "", mem: "", uptime: "", cpu_pct: 0, cpu_mhz: 0, temp_c: None,
        ram_pct: 0, ram_used_mb: 0, ram_total_mb: 0, zram_used_mb: 0, zram_compr_mb: 0, zram_total_mb: 0,
        cma_free_mb: 0, cma_total_mb: 0, gpu_mhz: 0, gpu_pct: 0, vpu_active: false, disk_used_mb: 0, disk_total_mb: 0,
        net_iface: "", net_ip: "", net_rx_kbs: 0, net_tx_kbs: 0, img_path: "",
    });
    let _ = atomic_write_file(&hud_paths().json, off.as_bytes(), 0o644);
}

pub(crate) fn read_or_sample_snapshot() -> String {
    if is_perf_hud_enabled()
        && let Ok(cached) = fs::read_to_string(&hud_paths().json)
        && !cached.trim().is_empty()
    {
        return cached;
    }
    let mut state = HudSamplerState::default();
    build_snapshot(is_perf_hud_enabled(), &mut state)
}

pub fn set_perf_hud_with_origin(enabled: bool, auto: bool) -> bool {
    let p = hud_paths();
    if auto {
        if enabled && Path::new(MANUAL_OFF_PATH).is_file() {
            return false;
        }
        if !enabled && !Path::new(AUTO_FLAG_PATH).is_file() {
            return is_perf_hud_enabled();
        }
    }
    let res = if enabled {
        let _ = fs::create_dir_all("/run");
        if auto {
            let _ = atomic_write_file(AUTO_FLAG_PATH, b"1\n", 0o644);
        } else {
            let _ = fs::remove_file(MANUAL_OFF_PATH);
            let _ = fs::remove_file(AUTO_FLAG_PATH);
        }
        if atomic_write_file(&p.flag, b"1\n", 0o644).is_err() {
            let _ = escalate_perf_hud(if auto { &["on", "--auto"] } else { &["on"] });
            is_perf_hud_enabled()
        } else {
            let mut state = HudSamplerState::default();
            let snap = build_snapshot(true, &mut state);
            let _ = atomic_write_file(&p.json, snap.as_bytes(), 0o644);
            true
        }
    } else if let Err(err) = fs::remove_file(&p.flag)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        if err.kind() == std::io::ErrorKind::PermissionDenied
            && escalate_perf_hud(if auto { &["off", "--auto"] } else { &["off"] })
        {
            notify_hud_overlay();
            return is_perf_hud_enabled();
        }
        eprintln!("ERR: failed removing {}: {err}", p.flag);
        is_perf_hud_enabled()
    } else {
        let _ = fs::remove_file(AUTO_FLAG_PATH);
        if !auto && read_session_mode() == "pcbox" {
            let _ = atomic_write_file(MANUAL_OFF_PATH, b"1\n", 0o644);
        }
        write_hud_off_json();
        false
    };
    notify_hud_overlay();
    res
}

pub fn set_perf_hud(enabled: bool) -> bool {
    set_perf_hud_with_origin(enabled, false)
}

pub fn toggle_perf_hud() -> bool {
    set_perf_hud(!is_perf_hud_enabled())
}

pub fn spawn_perf_hud_worker(stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let (mut state, mut was_enabled) = (HudSamplerState::default(), false);
        while !stop.load(Ordering::Relaxed) {
            if is_perf_hud_enabled() {
                let snap = build_snapshot(true, &mut state);
                let _ = atomic_write_file(&hud_paths().json, snap.as_bytes(), 0o644);
                notify_hud_overlay();
                was_enabled = true;
                for _ in 0..5 {
                    if stop.load(Ordering::Relaxed) || !is_perf_hud_enabled() { break; }
                    thread::sleep(Duration::from_millis(200));
                }
            } else {
                if was_enabled {
                    state = HudSamplerState::default();
                    write_hud_off_json();
                    notify_hud_overlay();
                    was_enabled = false;
                }
                thread::sleep(Duration::from_millis(500));
            }
        }
    })
}

pub fn run_cli(args: &[String]) {
    let sub = args.first().map_or("status", String::as_str);
    let is_auto = args.iter().any(|a| a == "--auto");
    match sub {
        "on" => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", set_perf_hud_with_origin(true, is_auto), read_perf_hud_mode()),
        "off" => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", set_perf_hud_with_origin(false, is_auto), read_perf_hud_mode()),
        "toggle" => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", toggle_perf_hud(), read_perf_hud_mode()),
        "mode" => {
            let next = match args.get(1).map(String::as_str) {
                Some("toggle") => toggle_perf_hud_mode(), Some(m) => set_perf_hud_mode(m), None => read_perf_hud_mode(),
            };
            println!("{{\"ok\":true,\"enabled\":{},\"mode\":\"{next}\"}}", is_perf_hud_enabled());
        }
        "snapshot" => { let mut st = HudSamplerState::default(); print!("{}", build_snapshot(is_perf_hud_enabled(), &mut st)); }
        _ => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", is_perf_hud_enabled(), read_perf_hud_mode()),
    }
}
