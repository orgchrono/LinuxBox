//! Imperative sysfs, procfs, statvfs, and Kodi JSON-RPC telemetry reader for Web Hub.

use std::fs;
use serde_json::Value;

use crate::common::{RuntimeConfig, kodi_jsonrpc, port_open, read_trimmed};
use crate::perf_hud::{read_cpu_freq_khz, read_gpu_metrics, read_session_mode, read_soc_temp_mc};
use crate::perf_hud_core::parse_meminfo_mb;

pub fn collect_telemetry(cfg: &RuntimeConfig) -> Value {
    let mem = fs::read_to_string("/proc/meminfo").map_or_else(
        |_| crate::perf_hud_core::MemMb {
            used_mb: 512,
            total_mb: 1024,
            swap_used_mb: 0,
            swap_total_mb: 512,
            cma_free_mb: 0,
            cma_total_mb: 0,
        },
        |txt| parse_meminfo_mb(&txt),
    );
    let mem_total = mem.total_mb;
    let mem_used = mem.used_mb;
    let mem_avail = mem_total.saturating_sub(mem_used);
    let swap_total = mem.swap_total_mb;
    let swap_used = mem.swap_used_mb;
    let cma_total_mb = mem.cma_total_mb;
    let cma_free_mb = mem.cma_free_mb;

    let mut zram_algo = "lz4".to_string();
    if let Some(raw_zram) = read_trimmed("/sys/block/zram0/comp_algorithm") {
        for tok in raw_zram.split_whitespace() {
            if let Some(inner) = tok.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                zram_algo = inner.to_string();
                break;
            }
        }
    }

    let swappiness = read_trimmed("/proc/sys/vm/swappiness").filter(|s| !s.is_empty()).unwrap_or_else(|| "80".into());
    let uptime = read_trimmed("/proc/uptime")
        .and_then(|raw| raw.split_whitespace().next()?.split('.').next()?.parse::<u64>().ok())
        .map_or_else(|| "Active".into(), |s| format!("{}h {}m", s / 3600, (s % 3600) / 60));

    let soc_temp = read_soc_temp_mc().map_or_else(
        || "--".into(),
        |mc| format!("{}.{} C", mc / 1000, (mc.unsigned_abs() % 1000) / 100),
    );
    let cpu_freq_mhz = read_cpu_freq_khz().map(|khz| khz / 1000);
    let (gpu_hz, _, gpu_gov_opt) = read_gpu_metrics();
    let gpu_freq_mhz = gpu_hz.map(|hz| hz / 1_000_000);
    let gpu_gov = gpu_gov_opt.unwrap_or_else(|| "--".into());
    let (disk_used_gb, disk_total_gb, disk_pct) = read_root_disk_usage();
    let load_avg = read_trimmed("/proc/loadavg").map_or_else(|| "--".into(), |raw| {
            let parts: Vec<&str> = raw.split_whitespace().take(3).collect();
            if parts.is_empty() { "--".into() } else { parts.join(" ") }
        });

    let session_mode = read_trimmed(&cfg.session_mode_file)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(read_session_mode);

    let kodi_alive = port_open(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, 50);
    let mut now_playing = String::new();
    if kodi_alive
        && let Ok(Value::Array(players)) = kodi_jsonrpc(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, "Player.GetActivePlayers", None, 350)
        && let Some(pid) = players.first().and_then(|p| p.get("playerid")).and_then(Value::as_i64)
        && let Ok(Value::Object(item_res)) = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Player.GetItem",
            Some(serde_json::json!({"playerid": pid, "properties": ["title", "showtitle"]})),
            350,
        )
        && let Some(item) = item_res.get("item").and_then(Value::as_object)
    {
        let title = item.get("title").or_else(|| item.get("label")).and_then(Value::as_str).unwrap_or("").trim();
        let show = item.get("showtitle").and_then(Value::as_str).unwrap_or("").trim();
        now_playing = if !show.is_empty() && !title.is_empty() && !title.contains(show) {
            format!("{show} - {title}")
        } else if !title.is_empty() {
            title.to_string()
        } else {
            show.to_string()
        };
    }

    serde_json::json!({
        "mem_total": mem_total, "mem_used": mem_used, "mem_avail": mem_avail,
        "swap_total": swap_total, "swap_used": swap_used, "zram_algo": zram_algo,
        "swappiness": swappiness, "uptime": uptime, "soc_temp": soc_temp,
        "cma_total_mb": cma_total_mb, "cma_free_mb": cma_free_mb,
        "cpu_freq_mhz": cpu_freq_mhz, "gpu_freq_mhz": gpu_freq_mhz, "gpu_gov": gpu_gov,
        "disk_used_gb": disk_used_gb, "disk_total_gb": disk_total_gb, "disk_pct": disk_pct,
        "load_avg": load_avg, "session_mode": session_mode,
        "kodi_alive": kodi_alive, "now_playing": now_playing,
    })
}

fn read_root_disk_usage() -> (f64, f64, i64) {
    #[cfg(target_os = "linux")]
    // SAFETY: Stack-zeroed `statvfs` struct passed to POSIX `statvfs("/")`.
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c"/".as_ptr(), &raw mut st) == 0 && st.f_blocks > 0 {
            let frsize = if st.f_frsize > 0 { u128::from(st.f_frsize) } else { u128::from(st.f_bsize) };
            let blocks = u128::from(st.f_blocks);
            let used_blocks = blocks.saturating_sub(u128::from(st.f_bfree));
            let total_bytes = blocks.saturating_mul(frsize);
            let used_bytes = used_blocks.saturating_mul(frsize);
            let gib_bytes: u128 = 1024 * 1024 * 1024;
            let total_cents = u32::try_from((total_bytes.saturating_mul(100) + gib_bytes / 2) / gib_bytes).unwrap_or(0);
            let used_cents = u32::try_from((used_bytes.saturating_mul(100) + gib_bytes / 2) / gib_bytes).unwrap_or(0);
            let pct = i64::try_from((used_blocks.saturating_mul(100) + blocks / 2) / blocks).unwrap_or(0);
            return (f64::from(used_cents) / 100.0, f64::from(total_cents) / 100.0, pct);
        }
    }
    (0.0, 0.0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_contains_expected_keys() {
        let tele = collect_telemetry(&RuntimeConfig::load());
        let obj = tele.as_object().unwrap();
        for key in [
            "mem_total", "mem_used", "mem_avail", "swap_total", "swap_used", "zram_algo",
            "swappiness", "uptime", "soc_temp", "cma_total_mb", "cma_free_mb", "cpu_freq_mhz",
            "gpu_freq_mhz", "gpu_gov", "disk_used_gb", "disk_total_gb", "disk_pct",
            "load_avg", "session_mode", "kodi_alive", "now_playing",
        ] {
            assert!(obj.contains_key(key), "Missing telemetry key '{key}'");
        }
    }
}
