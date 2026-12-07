use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::Local;
use linuxbox_schema::{
    load_toml, resolve_board_toml_path as schema_resolve_board_toml_path, validate_all,
    BoardSpec, LedGroup, LedStatePreset, ProfileSpec, UserConfig, DEFAULTS,
};
use serde::Deserialize;

use crate::context::AppContext;
use super::toml_fmt::{format_led_states_toml, merge_scoped_led_states};

#[derive(Debug, Deserialize)]
pub(crate) struct CalibrationReportPayload {
    #[serde(default)]
    pub(crate) target_window: Option<String>,
    #[serde(default)]
    pub(crate) synthesized_states: Vec<LedStatePreset>,
}

pub(crate) fn resolve_board_toml_path(boards_dir: &Path, board_id: &str) -> Result<PathBuf> {
    Ok(schema_resolve_board_toml_path(boards_dir, board_id)?)
}

/// Applies calibrated LED states from a JSON report into `board_toml_path`.
///
/// # Errors
/// Returns an error if reading, parsing, validating, or writing the board TOML fails.
pub fn apply_calibration_json_to_board_toml(
    board_toml_path: &Path,
    calibration_json_path: &Path,
    cfg: &UserConfig,
    profiles: &[ProfileSpec],
) -> Result<usize> {
    let raw_json = fs::read_to_string(calibration_json_path).with_context(|| {
        format!(
            "Failed to read calibration JSON '{}'",
            calibration_json_path.display()
        )
    })?;
    let payload: CalibrationReportPayload = serde_json::from_str(&raw_json).with_context(|| {
        format!(
            "Failed to parse calibration JSON '{}'",
            calibration_json_path.display()
        )
    })?;
    if payload.synthesized_states.is_empty() {
        bail!(
            "Calibration JSON '{}' contains no synthesized_states",
            calibration_json_path.display()
        );
    }

    let mut board: BoardSpec = load_toml(board_toml_path)
        .with_context(|| format!("Failed to load board '{}'", board_toml_path.display()))?;
    let next_states = match payload.target_window.as_deref().map(str::trim) {
        Some("net") => merge_scoped_led_states(
            &board.led_states,
            &payload.synthesized_states,
            LedGroup::Net,
        ),
        Some("power") => merge_scoped_led_states(
            &board.led_states,
            &payload.synthesized_states,
            LedGroup::Power,
        ),
        Some("ir") => merge_scoped_led_states(
            &board.led_states,
            &payload.synthesized_states,
            LedGroup::Ir,
        ),
        _ => payload.synthesized_states.clone(),
    };
    board.led_states.clone_from(&next_states);
    validate_all(cfg, &board, profiles)
        .map_err(|e| anyhow::anyhow!("Calibration failed SSOT validation: {e}"))?;

    let raw_toml = fs::read_to_string(board_toml_path)?.replace("\r\n", "\n");
    let prefix = if let Some(pos) = raw_toml.find("\n[[led_states]]") {
        raw_toml[..pos].trim_end()
    } else if raw_toml.starts_with("[[led_states]]") {
        ""
    } else {
        raw_toml.trim_end()
    };

    let rendered = format_led_states_toml(&next_states);
    let updated = if prefix.is_empty() {
        rendered
    } else {
        format!("{prefix}\n\n{rendered}")
    };
    fs::write(board_toml_path, updated.as_bytes())?;

    let reloaded: BoardSpec = load_toml(board_toml_path)
        .with_context(|| format!("Round-trip reload failed for '{}'", board_toml_path.display()))?;
    validate_all(cfg, &reloaded, profiles)
        .map_err(|e| anyhow::anyhow!("Round-trip SSOT validation failed: {e}"))?;

    Ok(reloaded.led_states.len())
}

pub(crate) fn parse_pins_tuples(raw: &str, soc: &str) -> Result<Vec<(String, u32)>> {
    let (max_chips, max_lines) = DEFAULTS.gpio_limits_for_soc(soc);
    let mut parsed = Vec::new();
    for tok in raw.split(',') {
        let trimmed = tok.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((chip, line_str)) = trimmed.split_once(':') else {
            bail!(
                "Invalid pin '{trimmed}' in --pins: expected gpiochip<0-{}>:<0-{}>",
                max_chips.saturating_sub(1),
                max_lines.saturating_sub(1)
            );
        };
        let chip = chip.trim();
        let chip_num = chip
            .strip_prefix("gpiochip")
            .and_then(|s| s.parse::<u32>().ok());
        if chip_num.is_none_or(|n| n >= max_chips) {
            bail!("Invalid GPIO chip '{chip}' in --pins");
        }
        let line: u32 = line_str
            .trim()
            .parse()
            .with_context(|| format!("Invalid GPIO line in --pins: '{trimmed}'"))?;
        if line >= max_lines {
            bail!(
                "Invalid GPIO line {line} in --pins (must be 0..{})",
                max_lines.saturating_sub(1)
            );
        }
        parsed.push((chip.to_string(), line));
    }
    if parsed.is_empty() {
        bail!("--pins cannot be empty");
    }
    Ok(parsed)
}

pub(crate) fn save_and_maybe_apply_calibration(
    ctx: &AppContext,
    raw_json: &str,
    apply_board: bool,
    out: Option<PathBuf>,
    quiet: bool,
    captured: &mut String,
) -> Result<()> {
    let trimmed = raw_json.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let save_path = if let Some(p) = out { p } else {
        let ts = Local::now().format("%Y%m%d_%H%M%S");
        ctx.root
            .join(".linuxbox")
            .join(format!("led-calibration-{}-{ts}.json", ctx.board.id))
    };
    if let Some(parent) = save_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&save_path, format!("{trimmed}\n"))?;
    let _ = writeln!(captured, "[leds] Calibration saved to '{}'", save_path.display());
    if !quiet {
        println!("[leds] Calibration saved to '{}'", save_path.display());
    }
    if apply_board {
        let parsed: CalibrationReportPayload =
            serde_json::from_str(trimmed).unwrap_or(CalibrationReportPayload {
                target_window: None,
                synthesized_states: Vec::new(),
            });
        if parsed.synthesized_states.is_empty() {
            let msg = "[warn] Calibration produced no synthesized states; board TOML unchanged.";
            let _ = writeln!(captured, "{msg}");
            if !quiet {
                println!("{msg}");
            }
        } else {
            let board_toml = resolve_board_toml_path(&ctx.root.join("boards"), &ctx.board.id)?;
            let count = apply_calibration_json_to_board_toml(
                &board_toml,
                &save_path,
                &ctx.config,
                &ctx.profiles,
            )?;
            let msg = format!(
                "[leds] Wrote {count} [[led_states]] entries into SSOT '{}'",
                board_toml.display()
            );
            let _ = writeln!(captured, "{msg}");
            if !quiet {
                println!("{msg}");
            }
        }
    }
    Ok(())
}
