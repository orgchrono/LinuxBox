//! Unified telemetry sampler, shared sysfs readers, and HUD IPC controller.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use crate::accounts_ipc::detect_lan_ip;
use crate::common::{atomic_write_file, read_trimmed};
use crate::common_cfg::json_str;
use crate::common_env::load_json_file;
use crate::perf_hud_core::{
    CoreCounters, NetCounters, PerfHudSnapshot, compute_cpu_avg_pct, compute_cpu_usage,
    compute_ram_pct, format_core_columns, format_cpu_meta, format_gpu_line, format_mem_line,
    format_net_line, format_perf_hud_json, format_uptime_load, format_vpu_line, parse_meminfo_mb,
    parse_proc_net_dev, parse_proc_stat_cores,
};

struct HudPaths {
    flag: String,
    json: String,
    mode: String,
    #[cfg(target_os = "linux")]
    pid: String,
    session_mode: String,
    default_mode: String,
}

fn hud_paths() -> &'static HudPaths {
    static PATHS: OnceLock<HudPaths> = OnceLock::new();
    PATHS.get_or_init(|| {
        let constants = load_json_file("/etc/linuxbox/constants.json");
        let paths = &constants["paths"];
        HudPaths {
            flag: json_str(paths, "perf_hud_flag", "/run/linuxbox-perf-hud.on"),
            json: json_str(paths, "perf_hud_json", "/run/linuxbox-perf-hud.json"),
            mode: json_str(paths, "perf_hud_mode", "/run/linuxbox-perf-hud.mode"),
            #[cfg(target_os = "linux")]
            pid: json_str(paths, "perf_hud_pid", "/run/linuxbox-perf-hud.pid"),
            session_mode: json_str(paths, "session_mode_file", "/run/linuxbox-session-mode"),
            default_mode: json_str(paths, "default_mode_file", "/etc/linuxbox/default-mode"),
        }
    })
}

#[derive(Default)]
struct HudSamplerState {
    cores: [Option<CoreCounters>; 4],
    vpu_irqs: Option<(String, u64)>,
    net: Option<NetCounters>,
}

pub fn is_perf_hud_enabled() -> bool {
    Path::new(&hud_paths().flag).is_file()
}

pub fn read_perf_hud_mode() -> &'static str {
    if read_trimmed(&hud_paths().mode).is_some_and(|m| m.eq_ignore_ascii_case("window")) { "window" } else { "dock" }
}

pub fn notify_hud_overlay() {
    #[cfg(target_os = "linux")]
    for p in [hud_paths().pid.as_str(), "/tmp/linuxbox-perf-hud.pid"] {
        if let Some(raw) = read_trimmed(p)
            && let Ok(pid) = raw.parse::<libc::pid_t>()
            && pid > 1
        {
            // SAFETY: Sends SIGUSR1 to live PID recorded by linuxbox-perf-hud.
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
    let norm = if mode.trim().eq_ignore_ascii_case("window") { "window" } else { "dock" };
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
    set_perf_hud_mode(if read_perf_hud_mode() == "window" { "dock" } else { "window" })
}

fn read_u64_sysfs(path: &str) -> Option<u64> {
    read_trimmed(path).and_then(|s| s.parse::<u64>().ok())
}

fn read_i64_sysfs(path: &str) -> Option<i64> {
    read_trimmed(path).and_then(|s| s.parse::<i64>().ok())
}

pub(crate) fn read_cpu_freq_khz() -> Option<u64> {
    read_u64_sysfs("/sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq")
        .or_else(|| read_u64_sysfs("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq"))
}

pub(crate) fn read_soc_temp_mc() -> Option<i64> {
    read_i64_sysfs("/sys/class/thermal/thermal_zone0/temp")
}

pub(crate) fn read_session_mode() -> String {
    let p = hud_paths();
    read_trimmed(&p.session_mode)
        .filter(|s| !s.is_empty())
        .or_else(|| read_trimmed(&p.default_mode).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "linuxtv".into())
        .to_ascii_lowercase()
}

fn find_devfreq_matching(keywords: &[&str]) -> Option<(PathBuf, String)> {
    let mut dirs: Vec<_> = fs::read_dir("/sys/class/devfreq").ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        if keywords.iter().any(|kw| name.contains(kw)) { return Some((dir, name)); }
    }
    None
}

pub(crate) fn read_gpu_metrics() -> (Option<u64>, Option<u8>, Option<String>) {
    let Some((dir, _)) = find_devfreq_matching(&["gpu", "mali", "panfrost", "v3d", "kgsl"]) else { return (None, None, None); };
    let freq = dir.join("cur_freq").to_str().and_then(read_u64_sysfs);
    let gov = dir.join("governor").to_str().and_then(read_trimmed);
    let util = dir.join("load").to_str().and_then(read_trimmed).and_then(|raw| raw.split('@').next()?.trim().parse::<u8>().ok());
    (freq, util, gov)
}

fn parse_vpu_irq_total(interrupts: &str) -> Option<(String, u64)> {
    let (mut total, mut engine) = (0u64, String::new());
    for line in interrupts.lines() {
        let lower = line.to_ascii_lowercase();
        let tag = if lower.contains("rkvdec") || lower.contains("video-codec") { "rkvdec" } else if lower.contains("vdpu") { "vdpu" }
            else if lower.contains("hantro") { "hantro" } else if lower.contains("vpu") || lower.contains("hevc") { "vpu" } else { continue };
        let Some((_irq, rest)) = line.split_once(':') else { continue; };
        let sum: u64 = rest.split_whitespace().take_while(|t| t.bytes().all(|b| b.is_ascii_digit())).filter_map(|t| t.parse::<u64>().ok()).sum();
        total = total.saturating_add(sum);
        if engine.is_empty() && sum > 0 { engine = tag.to_string(); }
    }
    (!engine.is_empty() || total > 0).then_some((engine, total))
}

fn read_vpu_active(state: &mut HudSamplerState) -> (bool, Option<String>) {
    if let Some((dir, name)) = find_devfreq_matching(&["vdec", "vpu", "hevc"]) {
        let util = dir.join("load").to_str().and_then(read_trimmed).and_then(|r| r.split('@').next()?.trim().parse::<u8>().ok()).unwrap_or(0);
        if util > 0 {
            return (true, Some(name));
        }
    }
    if let Ok(irqs) = fs::read_to_string("/proc/interrupts")
        && let Some((engine, count)) = parse_vpu_irq_total(&irqs)
    {
        let active = state.vpu_irqs.as_ref().is_some_and(|(_, prev)| count > *prev);
        let label = (!engine.is_empty()).then_some(engine);
        state.vpu_irqs = Some((label.clone().unwrap_or_default(), count));
        if active {
            return (true, label);
        }
    }
    (false, None)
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
    let (vpu_active, vpu_engine) = read_vpu_active(state);

    let curr_net = fs::read_to_string("/proc/net/dev").ok().and_then(|r| parse_proc_net_dev(&r));
    let lan_ip = detect_lan_ip();
    let net_line = format_net_line(state.net.as_ref(), curr_net.as_ref(), Some(&lan_ip));
    state.net = curr_net;

    let up_line = format_uptime_load(read_trimmed("/proc/uptime").as_deref(), read_trimmed("/proc/loadavg").as_deref());
    let mode = read_session_mode();
    let cpu_meta = format_cpu_meta(gov.as_deref(), khz, temp_mc);
    let cores = format_core_columns(pcts);
    let gpu = format_gpu_line(gpu_hz, gpu_util, gpu_gov.as_deref());
    let vpu = format_vpu_line(vpu_active, vpu_engine.as_deref(), &mem);
    let mem_line = format_mem_line(&mem);

    format_perf_hud_json(&PerfHudSnapshot {
        visible, mode: &mode, cpu_meta: &cpu_meta, cores: &cores, gpu: &gpu, vpu: &vpu, net: &net_line,
        mem: &mem_line, uptime: &up_line, cpu_pct: compute_cpu_avg_pct(pcts), temp_c: temp_mc.map(|mc| mc / 1000),
        ram_pct: compute_ram_pct(&mem),
    })
}

fn write_hud_off_json() {
    let empty = [String::new(), String::new(), String::new(), String::new()];
    let off = format_perf_hud_json(&PerfHudSnapshot {
        visible: false, mode: &read_session_mode(), cpu_meta: "", cores: &empty, gpu: "", vpu: "", net: "",
        mem: "", uptime: "", cpu_pct: 0, temp_c: None, ram_pct: 0,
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

pub fn set_perf_hud(enabled: bool) -> bool {
    let p = hud_paths();
    let res = if enabled {
        let _ = fs::create_dir_all("/run");
        if atomic_write_file(&p.flag, b"1\n", 0o644).is_err() {
            let _ = escalate_perf_hud(&["on"]);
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
        if err.kind() == std::io::ErrorKind::PermissionDenied && escalate_perf_hud(&["off"]) {
            notify_hud_overlay();
            return is_perf_hud_enabled();
        }
        eprintln!("ERR: failed removing {}: {err}", p.flag);
        is_perf_hud_enabled()
    } else {
        write_hud_off_json();
        false
    };
    notify_hud_overlay();
    res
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
                    if stop.load(Ordering::Relaxed) || !is_perf_hud_enabled() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
            } else {
                if was_enabled {
                    state = HudSamplerState::default();
                    write_hud_off_json();
                    notify_hud_overlay();
                    was_enabled = false;
                }
                thread::sleep(Duration::from_millis(400));
            }
        }
    })
}

pub fn run_cli(args: &[String]) {
    let sub = args.first().map_or("status", String::as_str);
    match sub {
        "on" => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", set_perf_hud(true), read_perf_hud_mode()),
        "off" => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", set_perf_hud(false), read_perf_hud_mode()),
        "toggle" => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", toggle_perf_hud(), read_perf_hud_mode()),
        "mode" => {
            let next = match args.get(1).map(String::as_str) {
                Some("toggle") => toggle_perf_hud_mode(),
                Some(m) => set_perf_hud_mode(m),
                None => read_perf_hud_mode(),
            };
            println!("{{\"ok\":true,\"enabled\":{},\"mode\":\"{next}\"}}", is_perf_hud_enabled());
        }
        "snapshot" => {
            let mut st = HudSamplerState::default();
            print!("{}", build_snapshot(is_perf_hud_enabled(), &mut st));
        }
        _ => println!("{{\"enabled\":{},\"mode\":\"{}\"}}", is_perf_hud_enabled(), read_perf_hud_mode()),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_vpu_irq_total;

    #[test]
    fn detects_rk3229_video_codec_irqs_as_decoder_activity() {
        let irqs = "  65:          0          0          0          0 GIC-0  65 Level     20060000.rga\n  66:          0          0          0       6689 GIC-0  39 Level     20030000.video-codec\n";
        let (engine, total) = parse_vpu_irq_total(irqs).expect("video-codec IRQs must be recognized");
        assert_eq!(engine, "rkvdec");
        assert_eq!(total, 6689);
    }
}
