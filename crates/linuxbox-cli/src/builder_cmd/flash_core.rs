#![forbid(unsafe_code)]

use linuxbox_schema::FlashSpec;

/// Requested bootloader transport level when flashing a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlashMode {
    /// Detect Loader vs Maskrom automatically from USB enumeration.
    #[default]
    Auto,
    /// Level 1 soft Loader mode (Rockusb bootloader running from eMMC/RAM).
    Loader,
    /// Level 2 hardware `BootROM` / Maskrom mode (uploads miniloader first via `db`).
    Maskrom,
}

/// Live USB bootloader state parsed from `rkdeveloptool ld` output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedUsbFlashState {
    Maskrom,
    Loader,
    None,
}

impl DetectedUsbFlashState {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Maskrom => "Maskrom (Level 2 BootROM)",
            Self::Loader => "Loader (Level 1 Rockusb)",
            Self::None => "Not detected",
        }
    }
}

/// Ordered flashing plan derived declaratively from [`FlashSpec`] and live USB state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RockusbPlan {
    pub needs_miniloader: bool,
    pub backup_sectors: Option<u64>,
    pub write_lba: String,
    pub effective_state: DetectedUsbFlashState,
}

/// Parses `rkdeveloptool ld` stdout into [`DetectedUsbFlashState`].
#[must_use]
pub fn parse_rkdeveloptool_ld(raw: &str) -> DetectedUsbFlashState {
    for line in raw.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("not found") || lower.contains("did not find") || lower.contains("no devices") {
            continue;
        }
        if lower.contains("maskrom") {
            return DetectedUsbFlashState::Maskrom;
        }
        if lower.contains("loader") {
            return DetectedUsbFlashState::Loader;
        }
    }
    DetectedUsbFlashState::None
}

/// Builds a deterministic Rockusb command plan from board SSOT [`FlashSpec`].
///
/// # Errors
/// Returns an error if the board does not use `rockusb`, if the requested mode mismatches
/// the USB enumeration state, or if no Rockusb device is attached.
pub fn build_rockusb_plan(
    flash: &FlashSpec,
    mode: FlashMode,
    detected: DetectedUsbFlashState,
    backup_enabled: bool,
) -> Result<RockusbPlan, String> {
    if !flash.protocol.eq_ignore_ascii_case("rockusb") {
        let hint = if flash.loader_hint.trim().is_empty() {
            String::new()
        } else {
            format!(" Hint: {}", flash.loader_hint.trim())
        };
        return Err(format!(
            "Board flash protocol '{}' does not use Rockusb/rkdeveloptool.{hint}",
            flash.protocol
        ));
    }

    let (effective_state, needs_miniloader) = match (mode, detected) {
        (FlashMode::Loader, _) => {
            if !flash.supports_loader_mode {
                return Err("Board SSOT marks Level 1 Loader mode unsupported".to_string());
            }
            if detected == DetectedUsbFlashState::Maskrom {
                return Err(
                    "Device is in Level 2 Maskrom mode, which requires miniloader upload; re-run with --mode auto or --mode maskrom"
                        .to_string(),
                );
            }
            (DetectedUsbFlashState::Loader, false)
        }
        (FlashMode::Maskrom, _) => {
            if !flash.supports_maskrom_mode {
                return Err("Board SSOT marks Level 2 Maskrom mode unsupported".to_string());
            }
            if detected == DetectedUsbFlashState::Loader {
                return Err(
                    "Device is already in Level 1 Loader mode; re-run with --mode auto or --mode loader"
                        .to_string(),
                );
            }
            (DetectedUsbFlashState::Maskrom, true)
        }
        (FlashMode::Auto, DetectedUsbFlashState::Maskrom) => {
            if !flash.supports_maskrom_mode {
                return Err("Maskrom USB gadget detected but board SSOT disables Maskrom".to_string());
            }
            (DetectedUsbFlashState::Maskrom, true)
        }
        (FlashMode::Auto, DetectedUsbFlashState::Loader) => {
            if !flash.supports_loader_mode {
                return Err("Loader USB gadget detected but board SSOT disables Loader".to_string());
            }
            (DetectedUsbFlashState::Loader, false)
        }
        (FlashMode::Auto, DetectedUsbFlashState::None) => {
            return Err("No Rockchip Loader or Maskrom USB device detected".to_string());
        }
    };

    let backup_sectors = if backup_enabled && flash.backup_lba_count > 0 {
        Some(flash.backup_lba_count)
    } else {
        None
    };
    let write_lba = if flash.write_lba.trim().is_empty() {
        "0x0".to_string()
    } else {
        flash.write_lba.trim().to_string()
    };

    Ok(RockusbPlan {
        needs_miniloader,
        backup_sectors,
        write_lba,
        effective_state,
    })
}

/// Converts a [`RockusbPlan`] into ordered `rkdeveloptool` argument vectors.
///
/// # Errors
/// Returns an error if miniloader upload is needed but no miniloader path was provided.
pub fn build_rkdeveloptool_commands(
    plan: &RockusbPlan,
    loader_path: Option<&str>,
    backup_path: Option<&str>,
    image_path: &str,
) -> Result<Vec<Vec<String>>, String> {
    let mut cmds = Vec::new();
    if plan.needs_miniloader {
        let ldr = loader_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Maskrom mode requires a miniloader binary (rkdeveloptool db)".to_string())?;
        cmds.push(vec!["rkdeveloptool".into(), "db".into(), ldr.into()]);
    }
    if let Some(sectors) = plan.backup_sectors
        && let Some(bkp) = backup_path.map(str::trim).filter(|s| !s.is_empty())
    {
        cmds.push(vec![
            "rkdeveloptool".into(),
            "rl".into(),
            "0x0".into(),
            sectors.to_string(),
            bkp.into(),
        ]);
    }
    cmds.push(vec![
        "rkdeveloptool".into(),
        "wl".into(),
        plan.write_lba.clone(),
        image_path.into(),
    ]);
    cmds.push(vec!["rkdeveloptool".into(), "rd".into()]);
    Ok(cmds)
}

/// Formats board-specific Level 1 / Level 2 recovery instructions from [`FlashSpec`].
#[must_use]
pub fn format_board_flash_hints(board_id: &str, flash: &FlashSpec) -> Vec<String> {
    let mut lines = vec![format!(
        "Board '{board_id}' flash protocol: {} (USB ID: {}, write LBA: {}, pre-flash backup: {} sectors)",
        flash.protocol,
        if flash.usb_vid_pid.trim().is_empty() {
            "n/a"
        } else {
            flash.usb_vid_pid.trim()
        },
        flash.write_lba,
        flash.backup_lba_count
    )];
    if !flash.loader_hint.trim().is_empty() {
        lines.push(format!("  - {}", flash.loader_hint.trim()));
    }
    if !flash.maskrom_hint.trim().is_empty() {
        lines.push(format!("  - {}", flash.maskrom_hint.trim()));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rockusb_spec() -> FlashSpec {
        FlashSpec {
            protocol: "rockusb".into(),
            usb_vid_pid: "2207:320b".into(),
            supports_loader_mode: true,
            supports_maskrom_mode: true,
            backup_lba_count: 8192,
            write_lba: "0x0".into(),
            loader_hint: "Hold Recovery".into(),
            maskrom_hint: "Short Maskrom".into(),
        }
    }

    #[test]
    fn parse_rkdeveloptool_ld_detects_maskrom_loader_or_none() {
        assert_eq!(
            parse_rkdeveloptool_ld("DevNo=1\tVid=0x2207,Pid=0x320b,LocationID=101\tMaskrom"),
            DetectedUsbFlashState::Maskrom
        );
        assert_eq!(
            parse_rkdeveloptool_ld("DevNo=1\tVid=0x2207,Pid=0x320b,LocationID=101\tLoader"),
            DetectedUsbFlashState::Loader
        );
        assert_eq!(
            parse_rkdeveloptool_ld("Did not find any rockusb device, please plug device in!"),
            DetectedUsbFlashState::None
        );
    }

    #[test]
    fn auto_plan_distinguishes_loader_from_maskrom_and_builds_backup_cmds() {
        let spec = rockusb_spec();

        let loader_plan = build_rockusb_plan(
            &spec,
            FlashMode::Auto,
            DetectedUsbFlashState::Loader,
            true,
        )
        .unwrap();
        assert!(!loader_plan.needs_miniloader);
        assert_eq!(loader_plan.backup_sectors, Some(8192));
        let loader_cmds = build_rkdeveloptool_commands(
            &loader_plan,
            None,
            Some("/tmp/bkp.img"),
            "/tmp/linuxbox.img",
        )
        .unwrap();
        assert_eq!(loader_cmds[0], vec!["rkdeveloptool", "rl", "0x0", "8192", "/tmp/bkp.img"]);
        assert_eq!(loader_cmds[1], vec!["rkdeveloptool", "wl", "0x0", "/tmp/linuxbox.img"]);
        assert_eq!(loader_cmds[2], vec!["rkdeveloptool", "rd"]);

        let maskrom_plan = build_rockusb_plan(
            &spec,
            FlashMode::Auto,
            DetectedUsbFlashState::Maskrom,
            false,
        )
        .unwrap();
        assert!(maskrom_plan.needs_miniloader);
        assert_eq!(maskrom_plan.backup_sectors, None);
        let maskrom_cmds = build_rkdeveloptool_commands(
            &maskrom_plan,
            Some("/tmp/miniloader.bin"),
            None,
            "/tmp/linuxbox.img",
        )
        .unwrap();
        assert_eq!(maskrom_cmds[0], vec!["rkdeveloptool", "db", "/tmp/miniloader.bin"]);
        assert_eq!(maskrom_cmds[1], vec!["rkdeveloptool", "wl", "0x0", "/tmp/linuxbox.img"]);
    }

    #[test]
    fn explicit_mode_mismatch_fails_safely() {
        let spec = rockusb_spec();
        assert!(build_rockusb_plan(&spec, FlashMode::Maskrom, DetectedUsbFlashState::Loader, true).is_err());
        assert!(build_rockusb_plan(&spec, FlashMode::Loader, DetectedUsbFlashState::Maskrom, true).is_err());
    }
}
