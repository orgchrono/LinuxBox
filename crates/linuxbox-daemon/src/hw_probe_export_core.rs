//! Pure FCIS `BoardSpec` scaffold and `RemoteSpec` custom TOML exporters for hw-probe & Web Hub.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::common::parse_int_auto;
use crate::hw_probe_core::classify_arm_platform;

fn sanitize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = true;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn c_str<'a>(constants: &'a Value, sec: &str, key: &str, dflt: &'a str) -> &'a str {
    constants.get(sec).and_then(|s| s.get(key)).and_then(Value::as_str).unwrap_or(dflt)
}

fn c_u64(constants: &Value, sec: &str, key: &str, dflt: u64) -> u64 {
    constants.get(sec).and_then(|s| s.get(key)).and_then(Value::as_u64).unwrap_or(dflt)
}

pub fn render_board_scaffold_toml(probe: &Value, constants: &Value, board_id: Option<&str>) -> String {
    let compat: Vec<String> = probe
        .get("compatible")
        .and_then(Value::as_array)
        .map_or_default(|a| a.iter().filter_map(Value::as_str).map(ToOwned::to_owned).collect());
    let uname_arch = probe.get("uname_arch").and_then(Value::as_str).unwrap_or("");
    let model_raw = probe.get("model").and_then(Value::as_str).unwrap_or("");
    let plat = classify_arm_platform(&compat, uname_arch, model_raw);

    let soc = probe.get("soc").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(plat.soc);
    let arch = probe.get("arch").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(plat.arch);
    let ram_mb = probe.get("ram_mb").and_then(Value::as_u64).unwrap_or(1024).max(512);
    let max_cma = (ram_mb / 4).max(16);
    let cma_target = if arch == "aarch64" && ram_mb >= 1536 { 256 } else { c_u64(constants, "hardware", "cma_mb", 128) };
    let cma_mb = cma_target.min(max_cma);
    let zram_target = if ram_mb >= 1536 { 512 } else { c_u64(constants, "hardware", "zram_mb", 384) };
    let zram_mb = zram_target.min((ram_mb * 75) / 100);

    let slug = sanitize_slug(&format!("probed-{soc}"));
    let eff_id = board_id.filter(|s| !s.is_empty()).unwrap_or(if slug.is_empty() { "probed-arm-box" } else { &slug });
    let model_safe = (if model_raw.is_empty() { eff_id } else { model_raw }).replace('"', "'");
    let storage_kind = probe.get("storage_kind").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("emmc");
    let overlay_kind = if storage_kind == "emmc" { "emmc" } else { "sd" };
    let wifi_chip = probe.get("wifi_hints").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str).unwrap_or("generic-sdio");
    let ouis = serde_json::to_string(probe.get("mac_ouis").unwrap_or(&json!([]))).unwrap_or_else(|_| "[]".into());
    let dtb_hints = serde_json::to_string(&json!([soc.to_ascii_lowercase(), plat.soc_family])).unwrap_or_else(|_| "[]".into());
    let xorg_drv = if soc.to_ascii_uppercase().starts_with("RK322") { "fbdev" } else { "modesetting" };

    let mut prot_lines = Vec::new();
    if let Some(prot) = probe.get("led_inspect").and_then(|i| i.get("protected")).and_then(Value::as_array) {
        for p in prot {
            let chip = p.get("chip").and_then(Value::as_str).unwrap_or("").trim();
            if chip.is_empty() { continue; }
            let line = p.get("line").and_then(Value::as_u64).unwrap_or(0);
            let cons = p.get("consumer").and_then(Value::as_str).unwrap_or("").trim();
            let reason = if cons.is_empty() { "DT/Hardware protected pin".into() } else { format!("Consumer: {cons}") };
            prot_lines.push(format!("[[protected_gpios]]\nchip = {}\nline = {line}\nreason = {}\n", json!(chip), json!(reason)));
        }
    }
    let prot_block = if prot_lines.is_empty() { "# Add [[protected_gpios]] discovered via led-ctl --inspect\n".into() } else { prot_lines.join("\n") };
    let p_u64 = |k: &str, d: u64| probe.get(k).and_then(Value::as_u64).filter(|&v| v > 0).unwrap_or(d);
    let p_str = |k: &str, d: &'static str| probe.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(d);

    format!(
        "# Starter LinuxBox BoardSpec scaffold probed cleanly via hw-probe\n\
         # compatible = [{}]\n\
         id = \"{eff_id}\"\nname = \"{model_safe}\"\nsoc = \"{soc}\"\narch = \"{arch}\"\n\
         ram_mb = {ram_mb}\nmac_oui = {ouis}\ndtb_hints = {dtb_hints}\nled_profile_name = \"\"\n\n\
         [storage]\nkind = \"{storage_kind}\"\noverlay = \"{overlay_kind}\"\nsector_bytes = 512\n\
         lba_idbloader = {}\nlba_uboot_fit = {}\nlba_trust = {}\nlba_boot_part = {}\n\n\
         [boot]\ndtb = \"{}\"\nfallback_dtb = \"{}\"\nboot_mode = \"{}\"\n\
         hdmi_mode = \"video=HDMI-A-1:1280x720@60e\"\ncma_mb = {cma_mb}\nxorg_driver = \"{xorg_drv}\"\n\
         uart_earlycon = \"{}\"\nuart_console = \"{}\"\n\n\
         [audio]\nsample_rate = {}\nchannels = {}\n\n\
         [display]\nkodi_hdmi_profile = \"{}\"\nlegacy_capture_max_pclk_khz = {}\nboot_timeout_ds = {}\n\n\
         [performance]\ncpu_governor = \"{}\"\ngpu_governor = \"{}\"\ngpu_polling_ms = {}\n\
         thermal_warn_high_c = {}\nthermal_warn_clear_c = {}\nkodi_cache_mb = {}\n\n\
         [wifi]\nchip = \"{wifi_chip}\"\nblacklist_modules = []\nblacklist_cpufreq = false\n\n\
         [memory]\ndefault_zram_mb = {zram_mb}\nzram_algo = \"{}\"\nswappiness = {}\ndisable_emmc_swap = true\n\n\
         [buttons]\nenabled = false\nsaradc_threshold = {}\nshort_press_action = \"restart_desktop\"\n\
         long_press_action = \"enter_usb_loader\"\nmaskrom_hold_sec = {}\nallow_destructive_maskrom = false\n\n\
         [ir]\nremote = \"{}\"\nkeymap = \"{}\"\nprotocol = \"{}\"\n\n{prot_block}",
        compat.join(", "),
        p_u64("lba_idbloader", plat.lba_idbloader), p_u64("lba_uboot_fit", plat.lba_uboot_fit),
        p_u64("lba_trust", plat.lba_trust), p_u64("lba_boot_part", plat.lba_boot_part),
        p_str("dtb_guess", plat.dtb_guess), p_str("fallback_dtb", plat.fallback_dtb),
        p_str("boot_mode", plat.boot_mode), p_str("uart_earlycon", plat.uart_earlycon), p_str("uart_console", plat.uart_console),
        c_u64(constants, "hardware", "audio_sample_rate", 48000), c_u64(constants, "hardware", "audio_channels", 2),
        c_str(constants, "hardware", "kodi_hdmi_profile", "auto"), c_u64(constants, "hardware", "legacy_capture_max_pclk_khz", 75000),
        c_u64(constants, "hardware", "boot_timeout_ds", 10),
        c_str(constants, "hardware", "cpu_governor", "schedutil"), c_str(constants, "hardware", "gpu_governor", "simple_ondemand"),
        c_u64(constants, "hardware", "gpu_polling_ms", 50), c_u64(constants, "hardware", "thermal_warn_high_c", 92),
        c_u64(constants, "hardware", "thermal_warn_clear_c", 85), c_u64(constants, "hardware", "kodi_cache_mb", 40),
        c_str(constants, "hardware", "zram_algo", "lz4"), c_u64(constants, "hardware", "swappiness", 35),
        c_u64(constants, "hardware", "saradc_threshold", 120), c_u64(constants, "hardware", "maskrom_hold_sec", 5),
        c_str(constants, "defaults", "remote", "generic-android-tvbox"),
        c_str(constants, "defaults", "keymap_file_fallback", "linuxbox_remote.toml"),
        c_str(constants, "ir", "protocol", "nec"),
    )
}

pub fn export_merged_remote_toml(
    remote_id: &str,
    remote_doc: &Value,
    actions_doc: &Value,
    overrides_doc: &Value,
    constants: &Value,
) -> String {
    let mut scancodes: BTreeMap<String, String> = BTreeMap::new();
    if let Some(obj) = remote_doc.get("scancodes").and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() { scancodes.insert(k.clone(), s.to_string()); }
        }
    }
    let fill_actions = |dst: &mut BTreeMap<String, String>, key: &str| {
        let src = remote_doc.get("actions").and_then(|a| a.get(key)).or_else(|| actions_doc.get(key));
        if let Some(obj) = src.and_then(Value::as_object) {
            for (k, v) in obj {
                if let Some(s) = v.as_str() { dst.insert(k.clone(), s.to_string()); }
            }
        }
    };
    let (mut linuxtv_act, mut pcbox_act) = (BTreeMap::new(), BTreeMap::new());
    fill_actions(&mut linuxtv_act, "linuxtv");
    fill_actions(&mut pcbox_act, "pcbox");

    let mut power_sc: BTreeSet<u64> = BTreeSet::new();
    if let Some(arr) = remote_doc.get("power_scancodes").and_then(Value::as_array) {
        for v in arr {
            if let Some(n) = v.as_u64() { power_sc.insert(n); }
        }
    }

    let sc_meta = overrides_doc.get("scancodes").and_then(Value::as_object);
    let bindings = overrides_doc.get("bindings").and_then(Value::as_object);
    let mut custom_seq = 1usize;
    for mode_key in ["global", "linuxtv", "pcbox"] {
        let Some(b_map) = bindings.and_then(|b| b.get(mode_key)).and_then(Value::as_object) else { continue };
        for (sc_hex, act_v) in b_map {
            let sc_norm = sc_hex.trim().to_ascii_lowercase();
            let act_str = act_v.as_str().unwrap_or("").trim();
            if sc_norm.is_empty() || act_str.is_empty() { continue; }
            let key_name = if let Some(existing) = scancodes.get(&sc_norm) {
                existing.clone()
            } else {
                let cand = sc_meta.and_then(|m| m.get(&sc_norm)).and_then(|o| o.get("key_name")).and_then(Value::as_str).unwrap_or("").trim();
                let picked = if (cand.starts_with("KEY_") || cand.starts_with("BTN_")) && cand != "KEY_UNKNOWN" {
                    cand.to_string()
                } else {
                    let k = if custom_seq <= 4 { format!("KEY_PROG{custom_seq}") } else { format!("KEY_F{}", (6 + custom_seq).min(12)) };
                    custom_seq += 1;
                    k
                };
                scancodes.insert(sc_norm.clone(), picked.clone());
                picked
            };
            if act_str.starts_with("power:") && let Some(val) = parse_int_auto(&sc_norm) {
                power_sc.insert(val);
            }
            if mode_key == "global" || mode_key == "linuxtv" {
                linuxtv_act.insert(key_name.clone(), act_str.to_string());
            }
            if mode_key == "global" || mode_key == "pcbox" {
                pcbox_act.insert(key_name, act_str.to_string());
            }
        }
    }

    let proto = remote_doc.get("protocol").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or_else(|| c_str(constants, "ir", "protocol", "nec"));
    let var = remote_doc.get("variant").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or_else(|| c_str(constants, "ir", "variant", "nec"));
    let fallback_name = format!("LinuxBox Custom Remote ({remote_id})");
    let name = remote_doc.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(&fallback_name).replace('"', "'");
    let p_hex: Vec<String> = power_sc.into_iter().map(|x| format!("0x{x:x}")).collect();
    let mut lines = vec![
        format!("id = \"{remote_id}\""),
        format!("name = \"{name}\""),
        "description = \"Exported from live LinuxBox intra-box IR overrides\"".into(),
        format!("protocol = \"{proto}\""),
        format!("variant = \"{var}\""),
        format!("keymap_file = \"{}.toml\"", remote_id.replace('-', "_")),
        format!("power_scancodes = [{}]", p_hex.join(", ")),
        String::new(),
        "[scancodes]".into(),
    ];
    for (k, v) in scancodes { lines.push(format!("{k} = \"{v}\"")); }
    lines.push(String::new());
    lines.push("[actions.linuxtv]".into());
    for (k, v) in linuxtv_act { lines.push(format!("{k} = \"{v}\"")); }
    lines.push(String::new());
    lines.push("[actions.pcbox]".into());
    for (k, v) in pcbox_act { lines.push(format!("{k} = \"{v}\"")); }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_board_scaffold_and_merged_remote_toml() {
        let probe = json!({
            "model": "MXQ Test", "compatible": ["rockchip,rk3229"], "uname_arch": "armv7l",
            "ram_mb": 1024, "storage_kind": "emmc", "mac_ouis": ["11:22:33"], "wifi_hints": ["ssv6051p"],
            "led_inspect": {"protected": [{"chip": "gpiochip1", "line": 3, "consumer": "spk-en"}]}
        });
        let board_toml = render_board_scaffold_toml(&probe, &json!({}), None);
        assert!(board_toml.contains("id = \"probed-rk3229\""));
        assert!(board_toml.contains("[storage]") && board_toml.contains("[boot]") && board_toml.contains("[ir]"));
        assert!(board_toml.contains("[[protected_gpios]]"));

        let ov = json!({"bindings": {"linuxtv": {"0x404077": "kodi:disney"}, "global": {}, "pcbox": {}}, "scancodes": {"0x404077": {"key_name": "KEY_PROG1"}}});
        let rem = export_merged_remote_toml("custom-captured", &json!({"scancodes": {"0x40400a": "KEY_POWER"}}), &json!({"linuxtv": {"KEY_POWER": "power:standby_3tap_poweroff"}, "pcbox": {}}), &ov, &json!({}));
        assert!(rem.contains("0x404077 = \"KEY_PROG1\""));
        assert!(rem.contains("[actions.linuxtv]") && rem.contains("KEY_PROG1 = \"kodi:disney\""));
    }
}
