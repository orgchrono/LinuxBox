#![forbid(unsafe_code)]
//! Pure telemetry formatters and JSON serializer shared by `LinuxTV` Kodi HUD, `PCBox` C11 HUD, and API.

use crate::perf_hud_core::{MemMb, NetCounters, NetRate, PerfHudSnapshot, compute_pct};

fn format_bytes_rate(bytes_per_sec: u64) -> String {
    if bytes_per_sec < 1024 {
        format!("{bytes_per_sec:>4} B/s")
    } else if bytes_per_sec < 1024 * 1024 {
        format!("{:>4} KB/s", bytes_per_sec / 1024)
    } else {
        let tenths = (bytes_per_sec.saturating_mul(10)) / (1024 * 1024);
        format!("{:>2}.{} MB/s", tenths / 10, tenths % 10)
    }
}

/// Computes per-second `(rx_bytes_per_sec, tx_bytes_per_sec)` between two network samples.
#[must_use]
pub fn compute_net_rates(
    prev: Option<&NetCounters>,
    curr: Option<&NetCounters>,
    elapsed_ms: u64,
) -> NetRate {
    let Some(c) = curr else {
        return NetRate::default();
    };
    let (drx, dtx) = match prev {
        Some(p) if p.iface == c.iface => (
            c.rx_bytes.saturating_sub(p.rx_bytes),
            c.tx_bytes.saturating_sub(p.tx_bytes),
        ),
        _ => return NetRate::default(),
    };
    let dt_ms = elapsed_ms.max(100);
    let rx_bps = u64::try_from(u128::from(drx).saturating_mul(1000) / u128::from(dt_ms)).unwrap_or(u64::MAX);
    let tx_bps = u64::try_from(u128::from(dtx).saturating_mul(1000) / u128::from(dt_ms)).unwrap_or(u64::MAX);
    NetRate {
        rx_bps,
        tx_bps,
        rx_kbs: rx_bps / 1024,
        tx_kbs: tx_bps / 1024,
    }
}

/// Formats active network interface, IPv4 address, and per-second RX/TX throughput.
#[must_use]
pub fn format_net_line(
    prev: Option<&NetCounters>,
    curr: Option<&NetCounters>,
    ip: Option<&str>,
) -> String {
    let Some(c) = curr else {
        return "NET  offline".to_string();
    };
    let rates = compute_net_rates(prev, Some(c), 1000);
    let ip_tag = ip
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(String::new, |s| format!(" {s}"));
    format!(
        "NET  {}{}  ↓{} ↑{}",
        c.iface,
        ip_tag,
        format_bytes_rate(rates.rx_bps),
        format_bytes_rate(rates.tx_bps)
    )
}

/// Formats compact uptime (`HH:MM`) and 1-minute load average from procfs.
#[must_use]
pub fn format_uptime_load(uptime_raw: Option<&str>, loadavg_raw: Option<&str>) -> String {
    let up = uptime_raw
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.split('.').next())
        .and_then(|s| s.parse::<u64>().ok())
        .map_or_else(|| "--:--".to_string(), |s| format!("{:02}:{:02}", s / 3600, (s % 3600) / 60));
    let ld = loadavg_raw.and_then(|s| s.split_whitespace().next()).unwrap_or("--");
    format!("UP {up}  LD {ld}")
}

/// Shortens kernel governor names for compact single-line HUD layout.
#[must_use]
pub fn short_governor(raw: Option<&str>) -> &str {
    match raw.map_or("", str::trim) {
        "simple_ondemand" => "ondemand",
        "" => "--",
        other => other,
    }
}

/// Formats fixed-width CPU metadata line (`CPU  schedutil  1200 MHz  54 C`).
#[must_use]
pub fn format_cpu_meta(gov: Option<&str>, khz: Option<u64>, temp_mc: Option<i64>) -> String {
    let mhz = khz.map_or_else(|| "  -- MHz".into(), |v| format!("{:>4} MHz", v / 1000));
    let temp = temp_mc.map_or_else(|| " -- C".into(), |v| format!("{:>3} C", v / 1000));
    format!("CPU  {}  {}  {}", short_governor(gov), mhz, temp)
}

/// Formats the four fixed-width core percentages (`C0:  12%`).
#[must_use]
pub fn format_core_columns(pcts: [u8; 4]) -> [String; 4] {
    [
        format!("C0: {:>3}%", pcts[0]),
        format!("C1: {:>3}%", pcts[1]),
        format!("C2: {:>3}%", pcts[2]),
        format!("C3: {:>3}%", pcts[3]),
    ]
}

/// Formats Mali/DRM GPU frequency, governor, and optional utilization.
#[must_use]
pub fn format_gpu_line(freq_hz: Option<u64>, util_pct: Option<u8>, gov: Option<&str>) -> String {
    let mhz = freq_hz.map_or_else(|| " -- MHz".into(), |v| format!("{:>3} MHz", v / 1_000_000));
    match util_pct {
        Some(pct) => format!("GPU  {}  {:>3}%  ({})", mhz, pct.min(100), short_governor(gov)),
        None => format!("GPU  {}  ({})", mhz, short_governor(gov)),
    }
}

/// Formats hardware VPU state plus CMA allocation strictly in MB.
#[must_use]
pub fn format_vpu_line(active: bool, engine: Option<&str>, mem: &MemMb) -> String {
    let state = match (active, engine.map(str::trim).filter(|s| !s.is_empty())) {
        (true, Some(name)) => format!("HW ACTIVE ({name})"),
        (true, None) => "HW ACTIVE".into(),
        (false, _) => "IDLE".into(),
    };
    if mem.cma_total_mb > 0 {
        format!("VPU  {}  |  CMA {}/{} MB free", state, mem.cma_free_mb, mem.cma_total_mb)
    } else {
        format!("VPU  {state}")
    }
}

/// Formats standardized RAM and zRAM/swap usage strictly in MB.
#[must_use]
pub fn format_mem_line(mem: &MemMb) -> String {
    if mem.swap_total_mb > 0 {
        format!(
            "RAM  {:>3}/{} MB  |  zRAM {:>3}/{} MB",
            mem.used_mb, mem.total_mb, mem.swap_used_mb, mem.swap_total_mb
        )
    } else {
        format!("RAM  {:>3}/{} MB", mem.used_mb, mem.total_mb)
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Serializes the unified HUD snapshot consumed by Kodi, X11 `linuxbox-perf-hud`, and headless API.
#[must_use]
pub fn format_perf_hud_json(snap: &PerfHudSnapshot<'_>) -> String {
    let temp_lit = snap.temp_c.map_or_else(|| "null".to_string(), |v| v.to_string());
    let zram_pct = compute_pct(snap.zram_used_mb, snap.zram_total_mb);
    let disk_pct = compute_pct(snap.disk_used_mb, snap.disk_total_mb);
    format!(
        "{{\"visible\":{},\"mode\":{},\"hud_mode\":{},\"cpu_meta\":{},\"cores\":[{},{},{},{}],\"core_pcts\":[{},{},{},{}],\"gpu\":{},\"vpu\":{},\"net\":{},\"mem\":{},\"uptime\":{},\"cpu_pct\":{},\"cpu_mhz\":{},\"temp_c\":{},\"ram_pct\":{},\"ram_used_mb\":{},\"ram_total_mb\":{},\"zram_pct\":{},\"zram_used_mb\":{},\"zram_compr_mb\":{},\"zram_total_mb\":{},\"cma_free_mb\":{},\"cma_total_mb\":{},\"gpu_mhz\":{},\"gpu_pct\":{},\"vpu_active\":{},\"disk_pct\":{},\"disk_used_mb\":{},\"disk_total_mb\":{},\"net_iface\":{},\"net_ip\":{},\"net_rx_kbs\":{},\"net_tx_kbs\":{},\"img_path\":{}}}\n",
        snap.visible,
        json_escape(snap.mode),
        json_escape(snap.hud_mode),
        json_escape(snap.cpu_meta),
        json_escape(&snap.cores[0]),
        json_escape(&snap.cores[1]),
        json_escape(&snap.cores[2]),
        json_escape(&snap.cores[3]),
        snap.core_pcts[0],
        snap.core_pcts[1],
        snap.core_pcts[2],
        snap.core_pcts[3],
        json_escape(snap.gpu),
        json_escape(snap.vpu),
        json_escape(snap.net),
        json_escape(snap.mem),
        json_escape(snap.uptime),
        snap.cpu_pct,
        snap.cpu_mhz,
        temp_lit,
        snap.ram_pct,
        snap.ram_used_mb,
        snap.ram_total_mb,
        zram_pct,
        snap.zram_used_mb,
        snap.zram_compr_mb,
        snap.zram_total_mb,
        snap.cma_free_mb,
        snap.cma_total_mb,
        snap.gpu_mhz,
        snap.gpu_pct,
        snap.vpu_active,
        disk_pct,
        snap.disk_used_mb,
        snap.disk_total_mb,
        json_escape(snap.net_iface),
        json_escape(snap.net_ip),
        snap.net_rx_kbs,
        snap.net_tx_kbs,
        json_escape(snap.img_path),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_fixed_width_columns_regardless_of_digit_count() {
        for pct in [0u8, 1, 9, 10, 99, 100] {
            let cols = format_core_columns([pct, pct, pct, pct]);
            for col in &cols {
                assert_eq!(col.len(), 8, "core label '{col}' must keep fixed 8-char width");
            }
        }
        let s1 = format_cpu_meta(Some("schedutil"), Some(600_000), Some(9_000));
        let s2 = format_cpu_meta(Some("schedutil"), Some(1_200_000), Some(65_000));
        assert_eq!(s1.len(), s2.len(), "CPU meta must keep stable width across 1/2/3/4 digits");
    }

    #[test]
    fn json_snapshot_escapes_and_emits_all_structured_metrics() {
        let cores = format_core_columns([5, 18, 92, 100]);
        let mem = MemMb {
            used_mb: 250,
            total_mb: 1000,
            swap_used_mb: 128,
            swap_total_mb: 512,
            cma_free_mb: 96,
            cma_total_mb: 128,
        };
        let raw = format_perf_hud_json(&PerfHudSnapshot {
            visible: true,
            mode: "pcbox",
            hud_mode: "desktop",
            cpu_meta: "CPU  schedutil  1200 MHz   56 C",
            cores: &cores,
            core_pcts: [5, 18, 92, 100],
            gpu: "GPU  400 MHz   42%  (ondemand)",
            vpu: "VPU  IDLE  |  CMA 96/128 MB free",
            net: "NET  wlan0 192.168.1.10  ↓  12 KB/s ↑   3 KB/s",
            mem: &format_mem_line(&mem),
            uptime: "UP 02:14  LD 0.42",
            cpu_pct: 54,
            cpu_mhz: 1200,
            temp_c: Some(56),
            ram_pct: 25,
            ram_used_mb: 250,
            ram_total_mb: 1000,
            zram_used_mb: 128,
            zram_compr_mb: 42,
            zram_total_mb: 512,
            cma_free_mb: 96,
            cma_total_mb: 128,
            gpu_mhz: 400,
            gpu_pct: 42,
            vpu_active: false,
            disk_used_mb: 3200,
            disk_total_mb: 6400,
            net_iface: "wlan0",
            net_ip: "192.168.1.10",
            net_rx_kbs: 12,
            net_tx_kbs: 3,
            img_path: "/run/linuxbox-perf-hud-0.png",
        });
        assert!(raw.contains("\"zram_compr_mb\":42"));
        assert!(raw.contains("\"img_path\":\"/run/linuxbox-perf-hud-0.png\""));
        assert!(raw.contains("\"hud_mode\":\"desktop\""));
        assert!(raw.contains("\"core_pcts\":[5,18,92,100]"));
        assert!(raw.contains("\"zram_pct\":25"));
        assert!(raw.contains("\"disk_pct\":50"));
        assert!(raw.contains("\"net_rx_kbs\":12"));
    }
}
