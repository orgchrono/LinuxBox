//! Pure FCIS ARM `SoC` classification, SDIO Wi-Fi ID lookup, Dev Mode merge, and summary formatting.
#![forbid(unsafe_code)]

use serde_json::{Value, json};

pub struct ArmPlatform {
    pub soc_family: &'static str,
    pub soc: &'static str,
    pub arch: &'static str,
    pub gpu_driver: &'static str,
    pub vpu_driver: &'static str,
    pub boot_mode: &'static str,
    pub uart_console: &'static str,
    pub uart_earlycon: &'static str,
    pub lba_idbloader: u64,
    pub lba_uboot_fit: u64,
    pub lba_trust: u64,
    pub lba_boot_part: u64,
    pub dtb_guess: &'static str,
    pub fallback_dtb: &'static str,
}

const SDIO_WIFI_TABLE: &[(&str, &str, &str)] = &[
    ("0x02d0", "0x4330", "bcm4330"),
    ("0x02d0", "0x4334", "bcm4334"),
    ("0x02d0", "0x4345", "bcm43455"),
    ("0x02d0", "0xa9a6", "ap6212"),
    ("0x024c", "0xf179", "rtl8189ftv"),
    ("0x024c", "0x8179", "rtl8188eu"),
    ("0x024c", "0xb723", "rtl8723bs"),
    ("0x024c", "0xd723", "rtl8723ds"),
    ("0x024c", "0xb822", "rtl8822bs"),
    ("0x3030", "0x3030", "ssv6051p"),
    ("0x007a", "0x6018", "esp8089"),
    ("0x8800", "0x8801", "aic8800"),
];

pub fn sdio_wifi_chip(vid: &str, did: &str) -> String {
    let v = vid.trim().to_ascii_lowercase();
    let d = did.trim().to_ascii_lowercase();
    SDIO_WIFI_TABLE
        .iter()
        .find(|&&(tv, td, _)| tv == v && td == d).map_or_else(|| format!("sdio-{v}-{d}"), |&(_, _, name)| name.to_string())
}

pub fn classify_arm_platform(compatible: &[String], uname_arch: &str, model: &str) -> ArmPlatform {
    let mut tokens = compatible.join(" ");
    tokens.push(' ');
    tokens.push_str(model);
    let tokens = tokens.to_ascii_lowercase();
    let ua = uname_arch.trim().to_ascii_lowercase();
    let is_64 = ua.contains("aarch64") || ua.contains("arm64");

    for &(needle, soc, dtb, early) in &[
        ("rk3588", "RK3588", "rk3588-box.dtb", "uart8250,mmio32,0xfeb50000"),
        ("rk3568", "RK3568", "rk3568-box.dtb", "uart8250,mmio32,0xfe660000"),
        ("rk3566", "RK3566", "rk3566-box.dtb", "uart8250,mmio32,0xfe660000"),
        ("rk3399", "RK3399", "rk3399-box.dtb", "uart8250,mmio32,0xff1a0000"),
        ("rk3328", "RK3328", "rk3328-box.dtb", "uart8250,mmio32,0xff130000"),
        ("rk3318", "RK3318", "rk3318-box.dtb", "uart8250,mmio32,0xff130000"),
    ] {
        if tokens.contains(needle) {
            return ArmPlatform {
                soc_family: "rockchip", soc, arch: "aarch64",
                gpu_driver: "lima/panfrost", vpu_driver: "hantro/rkvdec", boot_mode: "extlinux",
                uart_console: "ttyS2,1500000n8", uart_earlycon: early,
                lba_idbloader: 64, lba_uboot_fit: 16384, lba_trust: 24576, lba_boot_part: 32768,
                dtb_guess: dtb, fallback_dtb: "rk3328-box.dtb",
            };
        }
    }

    if tokens.contains("rk3229") || tokens.contains("rk3228") || tokens.contains("rk322x") {
        let soc = if tokens.contains("rk3228") && !tokens.contains("rk3229") { "RK3228" } else { "RK3229" };
        return ArmPlatform {
            soc_family: "rockchip", soc, arch: "armv7",
            gpu_driver: "lima (Mali-400 MP2)", vpu_driver: "hantro/rkvdec", boot_mode: "extlinux",
            uart_console: "ttyS2,115200n8", uart_earlycon: "uart8250,mmio32,0x11030000",
            lba_idbloader: 64, lba_uboot_fit: 16384, lba_trust: 24576, lba_boot_part: 32768,
            dtb_guess: "rk322x-box.dtb", fallback_dtb: "rk3229-xms6.dtb",
        };
    }

    for &(needle, soc, arch, gpu, dtb, early) in &[
        ("h618", "H618", "aarch64", "panfrost (Mali-G31)", "sun50i-h618-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("h616", "H616", "aarch64", "panfrost (Mali-G31)", "sun50i-h616-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("h313", "H313", "aarch64", "panfrost (Mali-G31)", "sun50i-h313-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("sun50i-h6", "H6", "aarch64", "panfrost (Mali-T720)", "sun50i-h6-tvbox.dtb", "uart8250,mmio32,0x05000000"),
        ("sun50i-h5", "H5", "aarch64", "lima (Mali-450)", "sun50i-h5-tvbox.dtb", "uart8250,mmio32,0x01c28000"),
        ("sun8i-h3", "H3", "armv7", "lima (Mali-400)", "sun8i-h3-tvbox.dtb", "uart8250,mmio32,0x01c28000"),
    ] {
        if tokens.contains(needle) {
            return ArmPlatform {
                soc_family: "allwinner", soc, arch, gpu_driver: gpu, vpu_driver: "cedrus", boot_mode: "extlinux",
                uart_console: "ttyS0,115200n8", uart_earlycon: early,
                lba_idbloader: 16, lba_uboot_fit: 80, lba_trust: 24576, lba_boot_part: 32768,
                dtb_guess: dtb,
                fallback_dtb: if arch == "aarch64" { "sun50i-h6-tvbox.dtb" } else { "sun8i-h3-tvbox.dtb" },
            };
        }
    }

    for &(needles, soc, gpu, dtb) in &[
        (&["s905x3", "meson-sm1"][..], "S905X3", "panfrost (Mali-G31)", "meson-sm1-x96-air.dtb"),
        (&["s905x2", "meson-g12a"], "S905X2", "panfrost (Mali-G31)", "meson-g12a-x96-max.dtb"),
        (&["s922x", "meson-g12b"], "S922X", "panfrost (Mali-G52)", "meson-g12b-gtking.dtb"),
        (&["s905w"], "S905W", "lima (Mali-450)", "meson-gxl-s905w-tx3-mini.dtb"),
        (&["s905x", "meson-gxl"], "S905X", "lima (Mali-450)", "meson-gxl-s905x-p212.dtb"),
        (&["s912", "meson-gxm"], "S912", "lima/panfrost", "meson-gxm-q200.dtb"),
        (&["s905", "meson-gxbb", "amlogic"], "S905", "lima (Mali-450)", "meson-gxbb-p200.dtb"),
    ] {
        if needles.iter().any(|n| tokens.contains(n)) {
            return ArmPlatform {
                soc_family: "amlogic", soc, arch: "aarch64", gpu_driver: gpu, vpu_driver: "meson-vdec",
                boot_mode: "extlinux", uart_console: "ttyAML0,115200n8", uart_earlycon: "meson,0xff803000",
                lba_idbloader: 1, lba_uboot_fit: 1024, lba_trust: 8192, lba_boot_part: 32768,
                dtb_guess: dtb, fallback_dtb: "meson-gxl-s905w-tx3-mini.dtb",
            };
        }
    }

    for &(needle, soc, gpu, dtb) in &[
        ("bcm2712", "BCM2712", "v3d", "bcm2712-rpi-5-b.dtb"),
        ("bcm2711", "BCM2711", "v3d", "bcm2711-rpi-4-b.dtb"),
        ("bcm2837", "BCM2837", "vc4", "bcm2837-rpi-3-b.dtb"),
    ] {
        if tokens.contains(needle) {
            return ArmPlatform {
                soc_family: "broadcom", soc,
                arch: if is_64 || needle != "bcm2837" { "aarch64" } else { "armv7" },
                gpu_driver: gpu, vpu_driver: "bcm2835-codec", boot_mode: "extlinux",
                uart_console: "ttyAMA0,115200n8", uart_earlycon: "pl011,0xfe201000",
                lba_idbloader: 2048, lba_uboot_fit: 4096, lba_trust: 8192, lba_boot_part: 32768,
                dtb_guess: dtb, fallback_dtb: dtb,
            };
        }
    }

    ArmPlatform {
        soc_family: "arm-generic",
        soc: if is_64 { "ARM64-TVBox" } else { "ARMv7-TVBox" },
        arch: if is_64 { "aarch64" } else { "armv7" },
        gpu_driver: "lima/panfrost", vpu_driver: "v4l2-request", boot_mode: "extlinux",
        uart_console: "ttyS0,115200n8", uart_earlycon: "uart8250,mmio32,0x11030000",
        lba_idbloader: 64, lba_uboot_fit: 16384, lba_trust: 24576, lba_boot_part: 32768,
        dtb_guess: "board.dtb", fallback_dtb: "board-fallback.dtb",
    }
}

pub fn merge_dev_mode(existing_json: Option<&str>, patch: Option<&Value>, now_secs: Option<f64>) -> Value {
    let mut state = json!({
        "enabled": false,
        "kodi_debug_osd": false,
        "ssh_verbose": false,
        "auto_capture_ir": true,
        "adb_enabled": false,
        "updated_ts": 0.0
    });
    if let Some(raw) = existing_json
        && let Ok(Value::Object(prev)) = serde_json::from_str::<Value>(raw)
    {
        for key in ["enabled", "kodi_debug_osd", "ssh_verbose", "auto_capture_ir", "adb_enabled"] {
            if let Some(v) = prev.get(key).and_then(Value::as_bool) {
                state[key] = json!(v);
            }
        }
        if let Some(ts) = prev.get("updated_ts").and_then(Value::as_f64) {
            state["updated_ts"] = json!(ts);
        }
    }
    if let Some(Value::Object(p)) = patch {
        for key in ["enabled", "kodi_debug_osd", "ssh_verbose", "auto_capture_ir", "adb_enabled"] {
            if let Some(v) = p.get(key).and_then(Value::as_bool) {
                state[key] = json!(v);
            }
        }
    }
    if let Some(ts) = now_secs {
        state["updated_ts"] = json!((ts * 1000.0).round() / 1000.0);
    }
    state
}

fn str_list(v: &Value, key: &str) -> String {
    let items: Vec<&str> = v.get(key).and_then(Value::as_array).map_or_default(|a| a.iter().filter_map(Value::as_str).collect());
    if items.is_empty() { "-".into() } else { items.join(", ") }
}

pub fn format_probe_summary(probe: &Value) -> String {
    let g_str = |k: &str| probe.get(k).and_then(Value::as_str).unwrap_or("?").to_string();
    let g_bool = |k: &str| probe.get(k).and_then(Value::as_bool).unwrap_or(false);
    let rcs: Vec<String> = probe
        .get("rc_devices")
        .and_then(Value::as_array)
        .map_or_default(|arr| {
            arr.iter()
                .map(|r| format!("{}:{}", r.get("rc").and_then(Value::as_str).unwrap_or(""), r.get("name").and_then(Value::as_str).unwrap_or("")))
                .collect()
        });
    let insp = probe.get("led_inspect").and_then(Value::as_object);
    let insp_len = |k: &str| insp.and_then(|m| m.get(k)).and_then(Value::as_array).map_or(0, Vec::len);
    let dev = probe.get("dev_mode").and_then(Value::as_object);
    let dev_b = |k: &str, d: bool| dev.and_then(|m| m.get(k)).and_then(Value::as_bool).unwrap_or(d);

    [
        format!("Model / Board  : {} ({})", g_str("model"), g_str("uname_arch")),
        format!("SoC / Arch     : {} [{}] ({})", g_str("soc"), g_str("soc_family"), g_str("arch")),
        format!("GPU / VPU      : {} | {}", g_str("gpu_driver"), g_str("vpu_driver")),
        format!("RAM / Storage  : {} MiB | {} | Blocks: {}", probe.get("ram_mb").and_then(Value::as_u64).unwrap_or(0), g_str("storage_kind"), str_list(probe, "blocks")),
        format!("Boot / DTB     : {} | {}", g_str("boot_mode"), g_str("dtb_guess")),
        format!("ALSA / DRM     : ALSA({}) | DRM: {}", probe.get("alsa_cards").and_then(Value::as_array).map_or(0, Vec::len), str_list(probe, "drm_outputs")),
        format!("Wi-Fi / BT     : {} | BT: {}", str_list(probe, "wifi_hints"), str_list(probe, "bt_adapters")),
        format!("IR / LIRC      : {} | elogind Power Guard: {}", if rcs.is_empty() { "-".into() } else { rcs.join(", ") }, g_bool("elogind_power_guard")),
        format!("GPIOs (led-ctl): protected={} known_leds={} free={}", insp_len("protected"), insp_len("known_leds"), insp_len("free_unclaimed")),
        format!("Dev Mode       : enabled={} kodi_debug_osd={} adb_enabled={} auto_capture_ir={}", dev_b("enabled", false), dev_b("kodi_debug_osd", false), dev_b("adb_enabled", false), dev_b("auto_capture_ir", true)),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_rockchip_amlogic_and_dev_mode_cleanly() {
        let rk = classify_arm_platform(&["rockchip,rk3229-box".into()], "armv7l", "MXQ Pro");
        assert_eq!(rk.soc, "RK3229");
        assert_eq!(rk.arch, "armv7");
        assert_eq!(rk.lba_uboot_fit, 16384);

        let aml = classify_arm_platform(&["amlogic,meson-sm1".into()], "aarch64", "X96 Air");
        assert_eq!(aml.soc, "S905X3");
        assert_eq!(aml.vpu_driver, "meson-vdec");

        assert_eq!(sdio_wifi_chip("0x024C", "0xF179"), "rtl8189ftv");
        let st = merge_dev_mode(Some(r#"{"enabled":false,"auto_capture_ir":false}"#), Some(&json!({"enabled":true,"kodi_debug_osd":true,"adb_enabled":true})), Some(100.1234));
        assert_eq!(st["enabled"], true);
        assert_eq!(st["kodi_debug_osd"], true);
        assert_eq!(st["adb_enabled"], true);
        assert_eq!(st["auto_capture_ir"], false);
        assert_eq!(st["updated_ts"], 100.123);
    }
}
