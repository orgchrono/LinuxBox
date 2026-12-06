use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use linuxbox_schema::{load_toml, BoardSpec, DEFAULTS};

use super::profiles::classify_arm_profile;
use super::{BoardMatch, BoardProbeReport, BoardSummary};

fn load_all_boards(boards_dir: &Path) -> Result<Vec<BoardSpec>> {
    if !boards_dir.is_dir() {
        bail!("Boards directory not found: '{}'", boards_dir.display());
    }
    let mut specs = Vec::new();
    for entry in fs::read_dir(boards_dir)? {
        let path = entry?.path();
        if !path.is_file() || path.extension().and_then(|s| s.to_str()) != Some("toml") {
            continue;
        }
        let spec: BoardSpec = load_toml(&path)
            .with_context(|| format!("Failed to parse board '{}'", path.display()))?;
        specs.push(spec);
    }
    Ok(specs)
}

/// Lists summary metadata for every board TOML under `boards_dir`.
///
/// # Errors
/// Returns an error if `boards_dir` is missing or any board file fails to parse.
pub fn list_boards_summary(boards_dir: &Path) -> Result<Vec<BoardSummary>> {
    let mut rows: Vec<BoardSummary> = load_all_boards(boards_dir)?
        .into_iter()
        .map(|spec| BoardSummary {
            id: spec.id,
            soc: spec.soc,
            ram_mb: spec.ram_mb,
            storage: format!("{} ({})", spec.storage.kind, spec.storage.overlay),
            remote: spec.ir.remote.unwrap_or_else(|| "-".to_string()),
            led_count: spec.leds.len(),
            protected_count: spec.protected_gpios.len(),
        })
        .collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(rows)
}

/// Scores every SSOT board definition against a probed hardware report.
///
/// # Errors
/// Returns an error if `boards_dir` is missing or any board file fails to parse.
pub fn match_boards_against_probe(
    boards_dir: &Path,
    rep: &BoardProbeReport,
) -> Result<Vec<BoardMatch>> {
    let boards = load_all_boards(boards_dir)?;
    let plat = classify_arm_profile(rep);
    let probed_soc = if rep.soc.trim().is_empty() {
        plat.soc.to_string()
    } else {
        rep.soc.trim().to_string()
    };
    let probed_arch = if rep.arch.trim().is_empty() {
        plat.arch.to_string()
    } else {
        rep.arch.trim().to_string()
    };
    let probed_storage = if !rep.storage_kind.trim().is_empty() {
        rep.storage_kind.trim().to_ascii_lowercase()
    } else if rep
        .blocks
        .iter()
        .any(|b| b.contains("emmc") || b.contains("mmcblk2") || b.contains("mmcblk1"))
    {
        "emmc".to_string()
    } else {
        "sd".to_string()
    };
    let compat_lower = format!("{} {}", rep.compatible.join(" "), rep.model).to_ascii_lowercase();
    let probed_ouis: BTreeSet<String> = rep
        .mac_ouis
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let probed_family = DEFAULTS.find_soc_profile(&probed_soc).map(|p| p.family.as_str());

    let mut out = Vec::new();
    for spec in boards {
        let (score, reasons) = score_board_match(
            &spec,
            rep,
            &probed_soc,
            probed_family,
            &probed_arch,
            &probed_storage,
            &compat_lower,
            &probed_ouis,
        );
        out.push(BoardMatch {
            id: spec.id,
            score,
            reasons,
        });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn score_board_match(
    spec: &BoardSpec,
    rep: &BoardProbeReport,
    probed_soc: &str,
    probed_family: Option<&str>,
    probed_arch: &str,
    probed_storage: &str,
    compat_lower: &str,
    probed_ouis: &BTreeSet<String>,
) -> (u32, Vec<String>) {
    let mut raw_score: u32 = 0;
    let mut reasons = Vec::new();

    if spec
        .mac_oui
        .iter()
        .any(|o| probed_ouis.contains(&o.trim().to_ascii_lowercase()))
    {
        raw_score += 45;
        reasons.push("mac_oui".to_string());
    }
    if spec.soc.eq_ignore_ascii_case(probed_soc) {
        raw_score += 30;
        reasons.push(format!("soc={}", spec.soc));
    } else if let Some(pf) = probed_family
        && DEFAULTS
            .find_soc_profile(&spec.soc)
            .is_some_and(|sf| sf.family == pf)
    {
        raw_score += 12;
        reasons.push(format!("soc_family~{}", spec.soc));
    }
    if spec
        .dtb_hints
        .iter()
        .any(|h| !h.trim().is_empty() && compat_lower.contains(&h.trim().to_ascii_lowercase()))
    {
        raw_score += 20;
        reasons.push("dtb_hint".to_string());
    }
    if spec.arch.eq_ignore_ascii_case(probed_arch) {
        raw_score += 15;
        reasons.push(format!("arch={}", spec.arch));
    }
    if rep.ram_mb > 0 && spec.ram_mb.abs_diff(rep.ram_mb) <= 256 {
        raw_score += 5;
        reasons.push(format!("ram={}MB", spec.ram_mb));
    }
    let wifi_chip = spec.wifi.chip.trim().to_ascii_lowercase();
    if !wifi_chip.is_empty()
        && wifi_chip != "unknown"
        && wifi_chip != "generic-sdio"
        && rep
            .wifi_hints
            .iter()
            .any(|w| w.trim().eq_ignore_ascii_case(&wifi_chip))
    {
        raw_score += 15;
        reasons.push(format!("wifi={}", spec.wifi.chip));
    }
    if spec.storage.kind.eq_ignore_ascii_case(probed_storage) {
        raw_score += 5;
        reasons.push(format!("storage={}", spec.storage.kind));
    }
    if reasons.is_empty() {
        reasons.push("none".to_string());
    }
    (raw_score.min(100), reasons)
}

fn format_protected_gpio_toml(rep: &BoardProbeReport) -> String {
    use std::fmt::Write as _;

    let mut prot_lines = String::new();
    if let Some(ref insp) = rep.led_inspect {
        for p in &insp.protected {
            let reason = if p.consumer.trim().is_empty() {
                "DT/Hardware protected pin".to_string()
            } else {
                format!("Consumer: {}", p.consumer.trim())
            };
            let _ = write!(
                prot_lines,
                "[[protected_gpios]]\nchip = {:?}\nline = {}\nreason = {:?}\n\n",
                p.chip, p.line, reason
            );
        }
    }
    if prot_lines.is_empty() {
        "# Add [[protected_gpios]] discovered via led-ctl --inspect\n".to_string()
    } else {
        prot_lines
    }
}

/// Renders an initial `BoardSpec` TOML scaffold from a probed hardware report.
#[must_use]
pub fn format_board_scaffold_toml(rep: &BoardProbeReport) -> String {
    let plat = classify_arm_profile(rep);
    let soc = if rep.soc.trim().is_empty() { plat.soc } else { rep.soc.trim() };
    let arch = if rep.arch.trim().is_empty() { plat.arch } else { rep.arch.trim() };
    let ram_mb = rep.ram_mb.max(512);
    let max_cma = (ram_mb / 4).max(16);
    let cma_target = if arch == "aarch64" && ram_mb >= 1536 { 256 } else { DEFAULTS.hardware.cma_mb };
    let cma_mb = cma_target.min(max_cma);
    let zram_target = if ram_mb >= 1536 { 512 } else { DEFAULTS.hardware.zram_mb };
    let zram_mb = zram_target.min((ram_mb * 75) / 100);
    let prot_lines = format_protected_gpio_toml(rep);

    let desc_compat = rep.compatible.join(", ");
    let name_safe = if rep.model.trim().is_empty() {
        format!("Probed {soc} Board")
    } else {
        rep.model.replace('"', "'")
    };
    let slug = format!("probed-{}", soc.to_ascii_lowercase().replace(' ', "-"));
    let storage_kind = if rep.storage_kind.trim().is_empty() { "emmc" } else { rep.storage_kind.trim() };
    let overlay_kind = if storage_kind == "emmc" { "emmc" } else { "sd" };
    let wifi_chip = rep.wifi_hints.first().map_or("generic-sdio", String::as_str);
    let ouis_json = serde_json::to_string(&rep.mac_ouis).unwrap_or_else(|_| "[]".to_string());
    let hints_json = serde_json::to_string(&[soc.to_ascii_lowercase(), plat.soc_family.to_string()])
        .unwrap_or_else(|_| "[]".to_string());
    let dtb = if rep.dtb_guess.trim().is_empty() { plat.dtb } else { rep.dtb_guess.trim() };
    let fallback_dtb = if rep.fallback_dtb.trim().is_empty() { plat.fallback_dtb } else { rep.fallback_dtb.trim() };
    let uart_con = if rep.uart_console.trim().is_empty() { plat.uart_console } else { rep.uart_console.trim() };
    let uart_early = if rep.uart_earlycon.trim().is_empty() { plat.uart_earlycon } else { rep.uart_earlycon.trim() };
    let def_remote = if arch == "aarch64" { "generic-android-tvbox" } else { DEFAULTS.defaults.remote.as_str() };

    format!(
        "# Starter LinuxBox BoardSpec scaffold probed cleanly via SSH\n\
         # compatible = [{desc_compat}]\n\
         id = \"{slug}\"\n\
         name = \"{name_safe}\"\n\
         soc = \"{soc}\"\n\
         arch = \"{arch}\"\n\
         ram_mb = {ram_mb}\n\
         mac_oui = {ouis_json}\n\
         dtb_hints = {hints_json}\n\
         led_profile_name = \"\"\n\n\
         [storage]\n\
         kind = \"{storage_kind}\"\n\
         overlay = \"{overlay_kind}\"\n\
         sector_bytes = 512\n\
         lba_idbloader = {lba_idl}\n\
         lba_uboot_fit = {lba_ub}\n\
         lba_trust = {lba_tr}\n\
         lba_boot_part = {lba_bp}\n\n\
         [boot]\n\
         dtb = \"{dtb}\"\n\
         fallback_dtb = \"{fallback_dtb}\"\n\
         boot_mode = \"extlinux\"\n\
         hdmi_mode = \"video=HDMI-A-1:1280x720@60e\"\n\
         cma_mb = {cma_mb}\n\
         xorg_driver = \"{xorg_drv}\"\n\
         uart_earlycon = \"{uart_early}\"\n\
         uart_console = \"{uart_con}\"\n\n\
         [audio]\n\
         sample_rate = {audio_sr}\n\
         channels = {audio_ch}\n\n\
         [wifi]\n\
         chip = \"{wifi_chip}\"\n\
         blacklist_modules = []\n\
         blacklist_cpufreq = false\n\n\
         [memory]\n\
         default_zram_mb = {zram_mb}\n\
         zram_algo = \"{zram_algo}\"\n\
         swappiness = {swappiness}\n\
         disable_emmc_swap = true\n\n\
         [buttons]\n\
         enabled = false\n\
         saradc_threshold = {saradc_thr}\n\
         short_press_action = \"restart_desktop\"\n\
         long_press_action = \"enter_usb_loader\"\n\
         maskrom_hold_sec = {maskrom_sec}\n\
         allow_destructive_maskrom = false\n\n\
         [ir]\n\
         remote = \"{def_remote}\"\n\
         keymap = \"{def_keymap}\"\n\
         protocol = \"{def_proto}\"\n\n\
         {prot_lines}",
        lba_idl = plat.lba_idbloader,
        lba_ub = plat.lba_uboot_fit,
        lba_tr = plat.lba_trust,
        lba_bp = plat.lba_boot_part,
        xorg_drv = plat.xorg_driver,
        audio_sr = DEFAULTS.hardware.audio_sample_rate,
        audio_ch = DEFAULTS.hardware.audio_channels,
        zram_algo = DEFAULTS.hardware.zram_algo,
        swappiness = DEFAULTS.hardware.swappiness,
        saradc_thr = DEFAULTS.hardware.saradc_threshold,
        maskrom_sec = DEFAULTS.hardware.maskrom_hold_sec,
        def_keymap = DEFAULTS.defaults.keymap_file_fallback,
        def_proto = DEFAULTS.ir.protocol,
    )
}
