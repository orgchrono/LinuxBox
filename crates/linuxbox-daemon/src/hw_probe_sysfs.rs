//! Sysfs, procfs, block device, SDIO/Wi-Fi, and RC input readers for `hw-probe`.

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::common::read_trimmed;
use crate::hw_probe_core::sdio_wifi_chip;

pub(crate) fn read_dt_strings(path: &str) -> Vec<String> {
    let Ok(raw) = fs::read(path) else {
        return Vec::new();
    };
    raw.split(|&b| b == 0)
        .filter_map(|chunk| {
            let s = String::from_utf8_lossy(chunk).trim().to_string();
            if s.is_empty() { None } else { Some(s) }
        })
        .collect()
}

pub(crate) fn sorted_dir_names(dir: &str, prefix: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with(prefix) { Some(name) } else { None }
        })
        .collect();
    out.sort();
    out
}

pub(crate) fn detect_blocks() -> (Vec<Value>, Vec<String>, &'static str) {
    let mut detail = Vec::new();
    let mut labels = Vec::new();
    let (mut has_mmc, mut has_sd) = (false, false);
    for bn in sorted_dir_names("/sys/block", "") {
        if bn.starts_with("loop") || bn.starts_with("ram") || bn.starts_with("zram") {
            continue;
        }
        let base = Path::new("/sys/block").join(&bn);
        let sz = read_trimmed(base.join("size"))
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let cents = (sz.saturating_mul(100).saturating_add(1_048_576)) / 2_097_152;
        let size_gib = f64::from(u32::try_from(cents).unwrap_or(u32::MAX)) / 100.0;
        let kind = if bn.starts_with("nvme") {
            "nvme"
        } else if let Some(t) = read_trimmed(base.join("device/type")) {
            let up = t.to_ascii_uppercase();
            if up == "MMC" {
                has_mmc = true;
                "emmc"
            } else if up == "SD" {
                has_sd = true;
                "sd"
            } else {
                "disk"
            }
        } else if read_trimmed(base.join("removable")).as_deref() == Some("1") {
            "usb"
        } else {
            "disk"
        };
        let label = format!("{bn}({size_gib}GiB:{kind})");
        labels.push(label.clone());
        detail.push(json!({"name": bn, "size_gib": size_gib, "kind": kind, "label": label}));
    }
    let storage_kind = if !has_mmc && has_sd { "sd" } else { "emmc" };
    (detail, labels, storage_kind)
}

pub(crate) fn detect_wifi_and_ouis() -> (Vec<String>, Vec<String>, Vec<String>) {
    let (mut nets, mut ouis, mut hints) = (Vec::new(), Vec::new(), Vec::new());
    for iface in sorted_dir_names("/sys/class/net", "") {
        if iface == "lo" {
            continue;
        }
        nets.push(iface.clone());
        if let Some(mac) = read_trimmed(format!("/sys/class/net/{iface}/address")) {
            let low = mac.to_ascii_lowercase();
            let parts: Vec<&str> = low.split(':').collect();
            if parts.len() == 6 && !low.starts_with("00:00:00") {
                let oui = parts[..3].join(":");
                if !ouis.contains(&oui) {
                    ouis.push(oui);
                }
            }
        }
        if let Ok(uev) = fs::read_to_string(format!("/sys/class/net/{iface}/device/uevent")) {
            for ln in uev.lines() {
                if let Some(drv) = ln.strip_prefix("DRIVER=").map(str::trim)
                    && !drv.is_empty()
                    && !["stmmac-platform", "dwmac-rk", "meson6-dwmac", "sun8i-dwmac"].contains(&drv)
                    && !hints.iter().any(|h| h == drv)
                {
                    hints.push(drv.to_string());
                }
            }
        }
    }
    for sd in sorted_dir_names("/sys/bus/sdio/devices", "") {
        if let (Some(v), Some(d)) = (
            read_trimmed(format!("/sys/bus/sdio/devices/{sd}/vendor")),
            read_trimmed(format!("/sys/bus/sdio/devices/{sd}/device")),
        ) {
            let chip = sdio_wifi_chip(&v, &d);
            if !hints.contains(&chip) {
                hints.push(chip);
            }
        }
    }
    if let Ok(mods) = fs::read_to_string("/proc/modules") {
        let low = mods.to_ascii_lowercase();
        for &(tok, chip) in &[
            ("ssv6051", "ssv6051p"),
            ("8189", "rtl8189"),
            ("8723", "rtl8723"),
            ("brcmfmac", "brcmfmac"),
            ("aic8800", "aic8800"),
        ] {
            if low.contains(tok) && !hints.iter().any(|h| h == chip) {
                hints.push(chip.to_string());
            }
        }
    }
    (nets, ouis, hints)
}

pub(crate) fn collect_rc_devices() -> Vec<Value> {
    let lirc: Vec<String> = sorted_dir_names("/dev", "lirc")
        .into_iter()
        .map(|n| format!("/dev/{n}"))
        .collect();
    sorted_dir_names("/sys/class/rc", "rc")
        .into_iter()
        .map(|rc| {
            let (mut drv, mut name) = (String::new(), String::new());
            if let Ok(uev) = fs::read_to_string(format!("/sys/class/rc/{rc}/uevent")) {
                for ln in uev.lines() {
                    if let Some(v) = ln.strip_prefix("DRV_NAME=") {
                        drv = v.trim().into();
                    } else if let Some(v) = ln.strip_prefix("NAME=") {
                        name = v.trim().into();
                    }
                }
            }
            let protos = read_trimmed(format!("/sys/class/rc/{rc}/protocols")).unwrap_or_default();
            json!({"rc": rc, "name": name, "driver": drv, "protocols": protos, "lirc": lirc})
        })
        .collect()
}
