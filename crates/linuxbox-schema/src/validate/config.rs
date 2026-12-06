use std::collections::HashMap;

use crate::board::BoardSpec;
use crate::config::UserConfig;
use crate::edition::EditionSpec;
use crate::profile::ProfileSpec;
use crate::SchemaError;

use super::board::{validate_board_hardware, validate_board_leds};

/// Validates combined `UserConfig`, `BoardSpec`, and active `ProfileSpec` entries.
///
/// # Errors
/// Returns `SchemaError::Validation` if any SSOT constraint is violated.
pub fn validate_all(
    config: &UserConfig,
    board: &BoardSpec,
    profiles: &[ProfileSpec],
) -> Result<(), SchemaError> {
    if config.device.hostname.trim().is_empty()
        || !config
            .device
            .hostname
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid device.hostname '{}': use ASCII letters, digits, or '-'",
            config.device.hostname
        )));
    }

    if config.device.user.trim().is_empty()
        || !config
            .device
            .user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid device.user '{}'",
            config.device.user
        )));
    }

    let min_pct = crate::defaults::DEFAULTS.leds.intensity_min_pct;
    let max_pct = crate::defaults::DEFAULTS.leds.intensity_max_pct;
    if !(min_pct..=max_pct).contains(&config.leds.intensity_pct) {
        return Err(SchemaError::Validation(format!(
            "leds.intensity_pct {} must be between {} and {}",
            config.leds.intensity_pct, min_pct, max_pct
        )));
    }

    if let Some(standby_pct) = config.leds.standby_intensity_pct
        && !(min_pct..=max_pct).contains(&standby_pct)
    {
        return Err(SchemaError::Validation(format!(
            "leds.standby_intensity_pct {standby_pct} must be between {min_pct} and {max_pct}"
        )));
    }

    if !(500..=10_000).contains(&config.power.triple_tap_window_ms) {
        return Err(SchemaError::Validation(format!(
            "power.triple_tap_window_ms {} must be between 500 and 10000",
            config.power.triple_tap_window_ms
        )));
    }

    validate_board_hardware(board)?;

    let zram_mb = config
        .memory
        .zram_mb
        .unwrap_or(board.memory.default_zram_mb);
    let max_zram = (board.ram_mb * 75) / 100;
    if zram_mb > max_zram {
        return Err(SchemaError::Validation(format!(
            "zram_mb ({zram_mb} MB) exceeds 75% of board RAM ({max_zram} MB of {} MB)",
            board.ram_mb
        )));
    }

    let swappiness = config.memory.swappiness.unwrap_or(board.memory.swappiness);
    if swappiness > 100 {
        return Err(SchemaError::Validation(format!(
            "swappiness ({swappiness}) must be <= 100"
        )));
    }

    validate_board_leds(board, &config.leds)?;

    let mut svc_runlevel: HashMap<&str, &str> = HashMap::new();
    for prof in profiles {
        for (lvl, list) in [
            ("sysinit", &prof.openrc.sysinit),
            ("boot", &prof.openrc.boot),
            ("default", &prof.openrc.default),
        ] {
            for svc in list {
                if let Some(prev_lvl) = svc_runlevel.insert(svc.as_str(), lvl)
                    && prev_lvl != lvl
                {
                    return Err(SchemaError::Validation(format!(
                        "OpenRC conflict: service '{svc}' assigned to both '{prev_lvl}' and '{lvl}' (profile '{}')",
                        prof.id
                    )));
                }
            }
        }
    }

    Ok(())
}

/// Validates an edition specification and its layer/target references.
///
/// # Errors
/// Returns `SchemaError::Validation` if the edition id, layers, or target are invalid.
pub fn validate_edition(edition: &EditionSpec) -> Result<(), SchemaError> {
    if edition.id.trim().is_empty()
        || !edition
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid edition id '{}'",
            edition.id
        )));
    }
    if edition.rootfs_layers.is_empty() {
        return Err(SchemaError::Validation(format!(
            "Edition '{}' must declare at least one rootfs layer",
            edition.id
        )));
    }
    for layer in &edition.rootfs_layers {
        if !matches!(
            layer.as_str(),
            "minirootfs" | "core-rootfs" | "tv-rootfs" | "pc-rootfs" | "libreelec" | "armbian"
        ) {
            return Err(SchemaError::Validation(format!(
                "Edition '{}' references unknown rootfs layer '{layer}'",
                edition.id
            )));
        }
    }
    if !matches!(
        edition.builder_target.as_str(),
        "linuxbox" | "core" | "libreelec" | "armbian"
    ) {
        return Err(SchemaError::Validation(format!(
            "Edition '{}' has invalid builder_target '{}'",
            edition.id, edition.builder_target
        )));
    }
    Ok(())
}
