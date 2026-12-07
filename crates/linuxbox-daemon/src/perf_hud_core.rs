#![forbid(unsafe_code)]
//! Pure unified procfs/meminfo telemetry parser and math core shared by `LinuxTV` and `PCBox` HUDs.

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

/// Computed network RX/TX rates in bytes/s and KiB/s.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetRate {
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub rx_kbs: u64,
    pub tx_kbs: u64,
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
    pub hud_mode: &'a str,
    pub cpu_meta: &'a str,
    pub cores: &'a [String; 4],
    pub core_pcts: [u8; 4],
    pub gpu: &'a str,
    pub vpu: &'a str,
    pub net: &'a str,
    pub mem: &'a str,
    pub uptime: &'a str,
    pub cpu_pct: u8,
    pub cpu_mhz: u64,
    pub temp_c: Option<i64>,
    pub ram_pct: u8,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub zram_used_mb: u64,
    pub zram_compr_mb: u64,
    pub zram_total_mb: u64,
    pub cma_free_mb: u64,
    pub cma_total_mb: u64,
    pub gpu_mhz: u64,
    pub gpu_pct: u8,
    pub vpu_active: bool,
    pub disk_used_mb: u64,
    pub disk_total_mb: u64,
    pub net_iface: &'a str,
    pub net_ip: &'a str,
    pub net_rx_kbs: u64,
    pub net_tx_kbs: u64,
    pub img_path: &'a str,
}

/// Parses `cpu0`..`cpu3` jiffy totals from `/proc/stat`.
#[must_use]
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
#[must_use]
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
#[must_use]
pub fn compute_cpu_avg_pct(pcts: [u8; 4]) -> u8 {
    let sum = u16::from(pcts[0]) + u16::from(pcts[1]) + u16::from(pcts[2]) + u16::from(pcts[3]);
    u8::try_from((sum + 2) / 4).unwrap_or(100).min(100)
}

/// Computes rounded integer utilization percentage (`0..=100`) for `used / total`.
#[must_use]
pub fn compute_pct(used: u64, total: u64) -> u8 {
    if total == 0 {
        return 0;
    }
    let clamped = used.min(total);
    let num = u128::from(clamped) * 100 + u128::from(total / 2);
    u8::try_from(num / u128::from(total)).unwrap_or(100).min(100)
}

/// Computes RAM utilization percentage (`0..=100`).
#[must_use]
pub fn compute_ram_pct(mem: &MemMb) -> u8 {
    compute_pct(mem.used_mb, mem.total_mb)
}

/// Parses memory, zRAM/swap, and CMA values from `/proc/meminfo` into MB (`kB / 1024`).
#[must_use]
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
#[must_use]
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf_hud_fmt_core::*;

    #[test]
    fn parses_proc_stat_meminfo_and_net_cleanly() {
        let s1 = "cpu  100 0 50 850 0 0 0 0\ncpu0 100 0 50 850 0 0 0 0\ncpu1 0 0 0 1000 0 0 0 0\ncpu2 250 50 100 600 0 0 0 0\ncpu3 500 0 0 500 0 0 0 0\n";
        let s2 = "cpu  200 0 100 1700 0 0 0 0\ncpu0 150 0 100 1600 0 0 0 0\ncpu1 0 0 0 2000 0 0 0 0\ncpu2 550 50 200 800 0 0 0 0\ncpu3 1500 0 0 500 0 0 0 0\n";
        let pcts = compute_cpu_usage(&parse_proc_stat_cores(s1), &parse_proc_stat_cores(s2));
        assert_eq!(pcts, [12, 0, 67, 100]);
        assert_eq!(compute_cpu_avg_pct(pcts), 45);

        let raw_mem = "MemTotal: 1024000 kB\nMemAvailable: 768000 kB\nSwapTotal: 524288 kB\nSwapFree: 393216 kB\nCmaTotal: 131072 kB\nCmaFree: 98304 kB\n";
        let mem = parse_meminfo_mb(raw_mem);
        assert_eq!(mem.used_mb, 250);
        assert_eq!(mem.swap_used_mb, 128);
        assert_eq!(mem.swap_total_mb, 512);
        assert_eq!(compute_ram_pct(&mem), 25);

        let net1 = parse_proc_net_dev("  lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n  eth0: 10000 5 0 0 0 0 0 0 2000 3 0 0 0 0 0 0\n").unwrap();
        let net2 = parse_proc_net_dev("  eth0: 22288 9 0 0 0 0 0 0 5072 5 0 0 0 0 0 0\n").unwrap();
        let net_line = format_net_line(Some(&net1), Some(&net2), Some("192.168.100.21"));
        assert!(net_line.contains("eth0 192.168.100.21") && net_line.contains("12 KB/s") && net_line.contains("3 KB/s"));
        assert_eq!(format_uptime_load(Some("8045.12 100.0"), Some("0.42 0.35 0.21")), "UP 02:14  LD 0.42");
    }

    #[test]
    fn fuzz_corrupt_or_decreasing_counters_never_overflow() {
        for seed in 0u64..128 {
            let p = [Some(CoreCounters { busy: 500 + seed * 7, total: 1000 + seed * 11 }); 4];
            let c = [Some(CoreCounters { busy: 100, total: 900 }); 4];
            let pcts = compute_cpu_usage(&p, &c);
            assert!(pcts.iter().all(|&v| v <= 100));
            assert!(compute_pct(u64::MAX / 2, u64::MAX) <= 100);
            assert_eq!(compute_pct(50, 0), 0);
        }
        assert_eq!(parse_proc_stat_cores("cpu0 garbage\nbadline"), [None; 4]);
        assert!(parse_proc_net_dev("lo: 1 2 3").is_none());
        let bad_mem = parse_meminfo_mb("MemTotal: abc kB\nSwapFree: 999999 kB\n");
        assert_eq!(bad_mem.total_mb, 0);
        assert_eq!(bad_mem.swap_used_mb, 0);
    }
}
