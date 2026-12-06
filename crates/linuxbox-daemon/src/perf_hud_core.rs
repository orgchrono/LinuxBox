#![forbid(unsafe_code)]
//! Pure unified telemetry parser and formatter shared by `LinuxTV`, `PCBox`, and Web Hub.

/// Aggregate `/proc/stat` jiffy counters for a single CPU core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CoreCounters {
    pub busy: u64,
    pub total: u64,
}

/// Active network interface byte counters parsed from `/proc/net/dev`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetCounters {
    pub iface: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

/// Standardized MiB memory breakdown parsed from `/proc/meminfo`.
#[allow(clippy::struct_field_names)] // Deliberate uniform `_mb` MiB unit suffix on memory metrics
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MemMb {
    pub used_mb: u64,
    pub total_mb: u64,
    pub swap_used_mb: u64,
    pub swap_total_mb: u64,
    pub cma_free_mb: u64,
    pub cma_total_mb: u64,
}

/// Borrowed snapshot fields serialized to `/run/linuxbox-perf-hud.json` and `/api/perf-hud`.
pub struct PerfHudSnapshot<'a> {
    pub visible: bool,
    pub mode: &'a str,
    pub cpu_meta: &'a str,
    pub cores: &'a [String; 4],
    pub gpu: &'a str,
    pub vpu: &'a str,
    pub net: &'a str,
    pub mem: &'a str,
    pub uptime: &'a str,
    pub cpu_pct: u8,
    pub temp_c: Option<i64>,
    pub ram_pct: u8,
}

/// Parses `cpu0`..`cpu3` jiffy totals from `/proc/stat`.
pub fn parse_proc_stat_cores(stat_raw: &str) -> [Option<CoreCounters>; 4] {
    let mut out = [None; 4];
    for line in stat_raw.lines() {
        let mut parts = line.split_whitespace();
        let Some(tag) = parts.next() else {
            continue;
        };
        let Some(idx) = tag.strip_prefix("cpu").and_then(|s| s.parse::<usize>().ok()) else {
            continue;
        };
        if idx >= 4 {
            continue;
        }
        let vals: Vec<u64> = parts.take(8).filter_map(|s| s.parse::<u64>().ok()).collect();
        if vals.len() < 4 {
            continue;
        }
        let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
        let busy = vals[0]
            .saturating_add(vals[1])
            .saturating_add(vals[2])
            .saturating_add(*vals.get(5).unwrap_or(&0))
            .saturating_add(*vals.get(6).unwrap_or(&0))
            .saturating_add(*vals.get(7).unwrap_or(&0));
        out[idx] = Some(CoreCounters { busy, total: busy.saturating_add(idle) });
    }
    out
}

/// Computes integer utilization percentage (`0..=100`) per core from two samples.
pub fn compute_cpu_usage(prev: &[Option<CoreCounters>; 4], curr: &[Option<CoreCounters>; 4]) -> [u8; 4] {
    let mut pcts = [0u8; 4];
    for i in 0..4 {
        if let (Some(p), Some(c)) = (prev[i], curr[i]) {
            let dt = c.total.saturating_sub(p.total);
            if dt > 0 {
                let db = c.busy.saturating_sub(p.busy).min(dt);
                pcts[i] = u8::try_from(((db * 100) + (dt / 2)) / dt).unwrap_or(100).min(100);
            }
        }
    }
    pcts
}

/// Computes average 4-core CPU usage percentage (`0..=100`).
pub fn compute_cpu_avg_pct(pcts: [u8; 4]) -> u8 {
    let sum = u16::from(pcts[0]) + u16::from(pcts[1]) + u16::from(pcts[2]) + u16::from(pcts[3]);
    u8::try_from((sum + 2) / 4).unwrap_or(100).min(100)
}

/// Computes RAM utilization percentage (`0..=100`).
pub fn compute_ram_pct(mem: &MemMb) -> u8 {
    if mem.total_mb == 0 {
        return 0;
    }
    let num = mem.used_mb.saturating_mul(100).saturating_add(mem.total_mb / 2);
    u8::try_from(num / mem.total_mb).unwrap_or(100).min(100)
}

/// Parses memory, zRAM/swap, and CMA values from `/proc/meminfo` into MB (`kB / 1024`).
pub fn parse_meminfo_mb(raw: &str) -> MemMb {
    let (mut total_kb, mut avail_kb, mut free_kb) = (0u64, None, 0u64);
    let (mut buffers_kb, mut cached_kb) = (0u64, 0u64);
    let (mut swap_total_kb, mut swap_free_kb) = (0u64, 0u64);
    let (mut cma_total_kb, mut cma_free_kb) = (0u64, 0u64);
    for line in raw.lines() {
        let Some((k, rest)) = line.split_once(':') else {
            continue;
        };
        let Some(val) = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match k.trim() {
            "MemTotal" => total_kb = val,
            "MemAvailable" => avail_kb = Some(val),
            "MemFree" => free_kb = val,
            "Buffers" => buffers_kb = val,
            "Cached" => cached_kb = val,
            "SwapTotal" => swap_total_kb = val,
            "SwapFree" => swap_free_kb = val,
            "CmaTotal" => cma_total_kb = val,
            "CmaFree" => cma_free_kb = val,
            _ => {}
        }
    }
    let avail = avail_kb.unwrap_or_else(|| free_kb.saturating_add(buffers_kb).saturating_add(cached_kb).min(total_kb));
    MemMb {
        used_mb: total_kb.saturating_sub(avail) / 1024,
        total_mb: total_kb / 1024,
        swap_used_mb: swap_total_kb.saturating_sub(swap_free_kb) / 1024,
        swap_total_mb: swap_total_kb / 1024,
        cma_free_mb: cma_free_kb / 1024,
        cma_total_mb: cma_total_kb / 1024,
    }
}

/// Parses `/proc/net/dev` selecting the primary active non-loopback interface.
pub fn parse_proc_net_dev(raw: &str) -> Option<NetCounters> {
    let mut best: Option<(u8, u64, NetCounters)> = None;
    for line in raw.lines() {
        let Some((raw_if, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = raw_if.trim();
        let is_virt = matches!(iface, "lo")
            || ["veth", "docker", "br-", "virbr", "tun", "tap", "dummy", "sit"]
                .iter()
                .any(|p| iface.starts_with(p));
        if iface.is_empty() || is_virt {
            continue;
        }
        let cols: Vec<u64> = rest.split_whitespace().take(10).filter_map(|s| s.parse::<u64>().ok()).collect();
        let (Some(&rx), Some(&tx)) = (cols.first(), cols.get(8)) else {
            continue;
        };
        let tier = if iface.starts_with("eth") || iface.starts_with("en") {
            3
        } else if iface.starts_with("wlan") || iface.starts_with("wl") || iface.starts_with("usb") {
            2
        } else {
            1
        };
        let traffic = rx.saturating_add(tx);
        let rank = (u8::from(traffic > 0) * 10) + tier;
        let replace = best
            .as_ref()
            .is_none_or(|(b_rank, b_tot, _)| (rank, traffic) > (*b_rank, *b_tot));
        if replace {
            best = Some((rank, traffic, NetCounters { iface: iface.to_string(), rx_bytes: rx, tx_bytes: tx }));
        }
    }
    best.map(|(_, _, c)| c)
}

fn format_bytes_rate(bytes_per_sec: u64) -> String {
    if bytes_per_sec < 1024 {
        format!("{bytes_per_sec} B/s")
    } else if bytes_per_sec < 1024 * 1024 {
        format!("{} KB/s", bytes_per_sec / 1024)
    } else {
        let tenths = (bytes_per_sec.saturating_mul(10)) / (1024 * 1024);
        format!("{}.{} MB/s", tenths / 10, tenths % 10)
    }
}

/// Formats active network interface, IPv4 address, and per-second RX/TX throughput.
pub fn format_net_line(prev: Option<&NetCounters>, curr: Option<&NetCounters>, ip: Option<&str>) -> String {
    let Some(c) = curr else {
        return "NET  offline".to_string();
    };
    let (rx_rate, tx_rate) = match prev {
        Some(p) if p.iface == c.iface => (c.rx_bytes.saturating_sub(p.rx_bytes), c.tx_bytes.saturating_sub(p.tx_bytes)),
        _ => (0, 0),
    };
    let ip_tag = ip.map(str::trim).filter(|s| !s.is_empty()).map_or_else(String::new, |s| format!(" {s}"));
    format!("NET  {}{}  ↓{} ↑{}", c.iface, ip_tag, format_bytes_rate(rx_rate), format_bytes_rate(tx_rate))
}

/// Formats compact uptime (`HH:MM`) and 1-minute load average from procfs.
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
pub fn short_governor(raw: Option<&str>) -> &str {
    match raw.map_or("", str::trim) {
        "simple_ondemand" => "ondemand",
        "" => "--",
        other => other,
    }
}

/// Formats fixed-width CPU metadata line (`CPU  schedutil  1200 MHz  54 C`).
pub fn format_cpu_meta(gov: Option<&str>, khz: Option<u64>, temp_mc: Option<i64>) -> String {
    let mhz = khz.map_or_else(|| "-- MHz".into(), |v| format!("{} MHz", v / 1000));
    let temp = temp_mc.map_or_else(|| "-- C".into(), |v| format!("{} C", v / 1000));
    format!("CPU  {}  {}  {}", short_governor(gov), mhz, temp)
}

/// Formats the four fixed-width core percentages (`C0:  12%`).
pub fn format_core_columns(pcts: [u8; 4]) -> [String; 4] {
    [
        format!("C0: {:>3}%", pcts[0]),
        format!("C1: {:>3}%", pcts[1]),
        format!("C2: {:>3}%", pcts[2]),
        format!("C3: {:>3}%", pcts[3]),
    ]
}

/// Formats Mali/DRM GPU frequency, governor, and optional utilization.
pub fn format_gpu_line(freq_hz: Option<u64>, util_pct: Option<u8>, gov: Option<&str>) -> String {
    let mhz = freq_hz.map_or_else(|| " -- MHz".into(), |v| format!("{:>3} MHz", v / 1_000_000));
    match util_pct {
        Some(pct) => format!("GPU  {}  {:>3}%  ({})", mhz, pct.min(100), short_governor(gov)),
        None => format!("GPU  {}  ({})", mhz, short_governor(gov)),
    }
}

/// Formats hardware VPU state plus CMA allocation strictly in MB.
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
pub fn format_mem_line(mem: &MemMb) -> String {
    if mem.swap_total_mb > 0 {
        format!("RAM  {}/{} MB  |  zRAM {}/{} MB", mem.used_mb, mem.total_mb, mem.swap_used_mb, mem.swap_total_mb)
    } else {
        format!("RAM  {}/{} MB", mem.used_mb, mem.total_mb)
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

/// Serializes the unified HUD snapshot consumed by Kodi, X11 `PCBox` overlay, and Web Hub.
pub fn format_perf_hud_json(snap: &PerfHudSnapshot<'_>) -> String {
    let temp_lit = snap.temp_c.map_or_else(|| "null".to_string(), |v| v.to_string());
    format!(
        "{{\"visible\":{},\"mode\":{},\"cpu_meta\":{},\"cores\":[{},{},{},{}],\"gpu\":{},\"vpu\":{},\"net\":{},\"mem\":{},\"uptime\":{},\"cpu_pct\":{},\"temp_c\":{},\"ram_pct\":{}}}\n",
        if snap.visible { "true" } else { "false" },
        json_escape(snap.mode),
        json_escape(snap.cpu_meta),
        json_escape(&snap.cores[0]),
        json_escape(&snap.cores[1]),
        json_escape(&snap.cores[2]),
        json_escape(&snap.cores[3]),
        json_escape(snap.gpu),
        json_escape(snap.vpu),
        json_escape(snap.net),
        json_escape(snap.mem),
        json_escape(snap.uptime),
        snap.cpu_pct,
        temp_lit,
        snap.ram_pct,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat_and_computes_per_core_pct() {
        let s1 = "cpu  100 0 50 850 0 0 0 0\ncpu0 100 0 50 850 0 0 0 0\ncpu1 0 0 0 1000 0 0 0 0\ncpu2 250 50 100 600 0 0 0 0\ncpu3 500 0 0 500 0 0 0 0\n";
        let s2 = "cpu  200 0 100 1700 0 0 0 0\ncpu0 150 0 100 1600 0 0 0 0\ncpu1 0 0 0 2000 0 0 0 0\ncpu2 550 50 200 800 0 0 0 0\ncpu3 1500 0 0 500 0 0 0 0\n";
        let pcts = compute_cpu_usage(&parse_proc_stat_cores(s1), &parse_proc_stat_cores(s2));
        assert_eq!(pcts, [12, 0, 67, 100]);
        assert_eq!(compute_cpu_avg_pct(pcts), 45);
    }

    #[test]
    fn converts_meminfo_and_net_and_uptime_and_json() {
        let raw_mem = "MemTotal: 1024000 kB\nMemAvailable: 768000 kB\nSwapTotal: 512000 kB\nSwapFree: 460800 kB\nCmaTotal: 131072 kB\nCmaFree: 98304 kB\n";
        let mem = parse_meminfo_mb(raw_mem);
        assert_eq!(mem.used_mb, 250);
        assert_eq!(compute_ram_pct(&mem), 25);
        assert_eq!(format_mem_line(&mem), "RAM  250/1000 MB  |  zRAM 50/500 MB");

        let net1 = parse_proc_net_dev("  lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n  eth0: 10000 5 0 0 0 0 0 0 2000 3 0 0 0 0 0 0\n").unwrap();
        let net2 = parse_proc_net_dev("  eth0: 22288 9 0 0 0 0 0 0 5072 5 0 0 0 0 0 0\n").unwrap();
        let net_line = format_net_line(Some(&net1), Some(&net2), Some("192.168.100.21"));
        assert_eq!(net_line, "NET  eth0 192.168.100.21  ↓12 KB/s ↑3 KB/s");
        assert_eq!(format_uptime_load(Some("8045.12 100.0"), Some("0.42 0.35 0.21")), "UP 02:14  LD 0.42");

        let cores = format_core_columns([5, 18, 92, 100]);
        let gpu = format_gpu_line(Some(400_000_000), Some(42), Some("simple_ondemand"));
        let vpu = format_vpu_line(true, Some("rkvdec"), &mem);
        let mem_s = format_mem_line(&mem);
        let json = format_perf_hud_json(&PerfHudSnapshot {
            visible: true, mode: "pcbox", cpu_meta: "CPU  schedutil  1200 MHz  56 C", cores: &cores,
            gpu: &gpu, vpu: &vpu, net: &net_line, mem: &mem_s, uptime: "UP 02:14  LD 0.42",
            cpu_pct: 54, temp_c: Some(56), ram_pct: 25,
        });
        assert!(json.contains("\"visible\":true") && json.contains("\"mode\":\"pcbox\"") && json.contains("\"cpu_pct\":54") && json.contains("\"temp_c\":56") && json.contains("\"ram_pct\":25"));
    }
}
