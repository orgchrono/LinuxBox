//! Sysfs, `devfreq`, `statvfs`, and VPU IRQ telemetry readers shared by HUD and API.

use std::fs;
use std::path::PathBuf;

use crate::common::read_trimmed;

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

/// Reads root filesystem `(used_bytes, total_bytes, used_pct)` via POSIX `statvfs("/")`.
pub(crate) fn read_root_disk_bytes() -> (u128, u128, u8) {
    #[cfg(target_os = "linux")]
    // SAFETY: Stack-zeroed `libc::statvfs` passed with a valid NUL-terminated path `"/"`.
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c"/".as_ptr(), &raw mut st) == 0 && st.f_blocks > 0 {
            let frsize = if st.f_frsize > 0 { u128::from(st.f_frsize) } else { u128::from(st.f_bsize) };
            let blocks = u128::from(st.f_blocks);
            let used_blocks = blocks.saturating_sub(u128::from(st.f_bfree));
            let pct = u8::try_from((used_blocks.saturating_mul(100) + blocks / 2) / blocks).unwrap_or(0).min(100);
            return (used_blocks.saturating_mul(frsize), blocks.saturating_mul(frsize), pct);
        }
    }
    (0, 0, 0)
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
    let Some((dir, _)) = find_devfreq_matching(&["gpu", "mali", "panfrost", "v3d", "kgsl"]) else {
        return (None, None, None);
    };
    let freq = dir.join("cur_freq").to_str().and_then(read_u64_sysfs);
    let gov = dir.join("governor").to_str().and_then(read_trimmed);
    let util = dir.join("load").to_str().and_then(read_trimmed).and_then(|raw| raw.split('@').next()?.trim().parse::<u8>().ok());
    (freq, util, gov)
}

fn parse_vpu_irq_total(interrupts: &str) -> Option<(String, u64)> {
    let (mut total, mut engine) = (0u64, String::new());
    for line in interrupts.lines() {
        let lower = line.to_ascii_lowercase();
        let tag = if lower.contains("rkvdec") || lower.contains("video-codec") { "rkvdec" }
            else if lower.contains("vdpu") { "vdpu" }
            else if lower.contains("hantro") { "hantro" }
            else if lower.contains("vpu") || lower.contains("hevc") { "vpu" }
            else { continue };
        let Some((_irq, rest)) = line.split_once(':') else { continue; };
        let sum: u64 = rest.split_whitespace().take_while(|t| t.bytes().all(|b| b.is_ascii_digit())).filter_map(|t| t.parse::<u64>().ok()).sum();
        total = total.saturating_add(sum);
        if engine.is_empty() && sum > 0 { engine = tag.to_string(); }
    }
    (!engine.is_empty() || total > 0).then_some((engine, total))
}

pub(crate) fn read_vpu_active(prev_irqs: &mut Option<(String, u64)>) -> (bool, Option<String>) {
    if let Some((dir, name)) = find_devfreq_matching(&["vdec", "vpu", "hevc"]) {
        let util = dir.join("load").to_str().and_then(read_trimmed).and_then(|r| r.split('@').next()?.trim().parse::<u8>().ok()).unwrap_or(0);
        if util > 0 { return (true, Some(name)); }
    }
    if let Ok(irqs) = fs::read_to_string("/proc/interrupts")
        && let Some((engine, count)) = parse_vpu_irq_total(&irqs)
    {
        let active = prev_irqs.as_ref().is_some_and(|(_, prev)| count > *prev);
        let label = (!engine.is_empty()).then_some(engine);
        *prev_irqs = Some((label.clone().unwrap_or_default(), count));
        if active { return (true, label); }
    }
    (false, None)
}

pub(crate) fn parse_zram_mm_stat_mb(raw: &str) -> Option<(u64, u64)> {
    let mut cols = raw.split_whitespace().filter_map(|s| s.parse::<u64>().ok());
    let orig = cols.next()?;
    let compr = cols.next()?;
    Some((orig / (1024 * 1024), compr / (1024 * 1024)))
}

pub(crate) fn read_zram_mm_stat_mb() -> (u64, u64) {
    read_trimmed("/sys/block/zram0/mm_stat")
        .as_deref()
        .and_then(parse_zram_mm_stat_mb)
        .unwrap_or((0, 0))
}

#[cfg(test)]
mod tests {
    use super::{parse_vpu_irq_total, parse_zram_mm_stat_mb};

    #[test]
    fn detects_rk3229_video_codec_irqs_as_decoder_activity() {
        let irqs = "  65:          0          0          0          0 GIC-0  65 Level     20060000.rga\n  66:          0          0          0       6689 GIC-0  39 Level     20030000.video-codec\n";
        let (engine, total) = parse_vpu_irq_total(irqs).expect("video-codec IRQs must be recognized");
        assert_eq!(engine, "rkvdec");
        assert_eq!(total, 6689);
        assert_eq!(parse_zram_mm_stat_mb("67108864 20971520 22020096 0"), Some((64, 20)));
    }
}
