use std::collections::{HashMap, HashSet};

use crate::board::{BoardSpec, PinDriveState};
use crate::config::LedUserConfig;
use crate::SchemaError;

pub(crate) fn validate_semantic_target<'a>(
    role_name: &str,
    raw_target: &'a str,
) -> Result<&'a str, SchemaError> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == ':')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid led_semantics.{role_name} target '{raw_target}'"
        )));
    }
    let target_state = trimmed.strip_prefix("blink:").unwrap_or(trimmed);
    if target_state.is_empty()
        || !target_state
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid state reference '{target_state}' in led_semantics.{role_name}"
        )));
    }
    Ok(target_state)
}

fn is_valid_cpu_list(raw: &str) -> bool {
    if raw.is_empty() {
        return false;
    }
    raw.split(',').all(|seg| {
        if let Some((start, end)) = seg.split_once('-') {
            !start.is_empty()
                && !end.is_empty()
                && start.chars().all(|c| c.is_ascii_digit())
                && end.chars().all(|c| c.is_ascii_digit())
        } else {
            !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit())
        }
    })
}

fn validate_irq_rule_target(target: &str) -> bool {
    matches!(
        target,
        "net" | "storage" | "display" | "gpu_vpu" | "usb_dma" | "skip" | "last" | "big" | "little"
    ) || is_valid_cpu_list(target)
}

fn is_valid_kernel_module_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn validate_gpio_pin(
    soc: &str,
    owner: &str,
    chip: &str,
    line: u32,
    protected: &HashSet<(&str, u32)>,
) -> Result<(), SchemaError> {
    let (max_chips, max_lines) = crate::defaults::DEFAULTS.gpio_limits_for_soc(soc);
    let chip_num = chip
        .strip_prefix("gpiochip")
        .and_then(|s| s.parse::<u32>().ok());
    if chip_num.is_none_or(|n| n >= max_chips) {
        return Err(SchemaError::Validation(format!(
            "{owner} uses invalid chip '{chip}' (expected gpiochip0..{})",
            max_chips.saturating_sub(1)
        )));
    }
    if line >= max_lines {
        return Err(SchemaError::Validation(format!(
            "{owner} uses invalid line {line} (expected 0..{})",
            max_lines - 1
        )));
    }
    if protected.contains(&(chip, line)) {
        return Err(SchemaError::Validation(format!(
            "{owner} pin {chip}:{line} collides with protected_gpios"
        )));
    }
    Ok(())
}

pub(crate) fn validate_board_hardware(board: &BoardSpec) -> Result<(), SchemaError> {
    if board.ram_mb == 0 {
        return Err(SchemaError::Validation("board.ram_mb must be > 0".into()));
    }
    let max_cma = (board.ram_mb / 4).max(16);
    if board.boot.cma_mb < 16 || board.boot.cma_mb > max_cma {
        return Err(SchemaError::Validation(format!(
            "board.boot.cma_mb {} must be between 16 and {} (25% of {}MB RAM)",
            board.boot.cma_mb, max_cma, board.ram_mb
        )));
    }
    for (idx, rule) in board.performance.irq_rules.iter().enumerate() {
        let pat = rule.pattern.trim();
        if pat.is_empty() || rule.pattern.chars().any(|c| matches!(c, '\n' | '\r' | '\t')) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.performance.irq_rules[{idx}].pattern '{}': must be non-empty single line without tabs",
                rule.pattern
            )));
        }
        let tgt = rule.target.trim();
        if !validate_irq_rule_target(tgt) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.performance.irq_rules[{idx}].target '{}': expected logical class (net/storage/display/gpu_vpu/usb_dma/skip/last/big/little) or CPU list (e.g. 1 or 2-3)",
                rule.target
            )));
        }
    }
    for (idx, m) in board.boot.kernel_modules.iter().enumerate() {
        if !is_valid_kernel_module_name(m) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.boot.kernel_modules[{idx}] '{m}': use 1..64 ASCII letters, digits, '_' or '-'",
            )));
        }
    }
    for (idx, m) in board.ir.driver_modules.iter().enumerate() {
        if !is_valid_kernel_module_name(m) {
            return Err(SchemaError::Validation(format!(
                "Invalid board.ir.driver_modules[{idx}] '{m}': use 1..64 ASCII letters, digits, '_' or '-'",
            )));
        }
    }
    if let Some(hz) = board.wifi.sdio_max_freq_hz
        && !(400_000..=150_000_000).contains(&hz)
    {
        return Err(SchemaError::Validation(format!(
            "Invalid board.wifi.sdio_max_freq_hz {hz} (expected 400000..=150000000 Hz)"
        )));
    }
    if let Some(bw) = board.wifi.sdio_bus_width
        && !matches!(bw, 1 | 4)
    {
        return Err(SchemaError::Validation(format!(
            "Invalid board.wifi.sdio_bus_width {bw} (expected 1 or 4)"
        )));
    }
    if let Some(ms) = board.wifi.sdio_pwrseq_delay_ms
        && ms > 2000
    {
        return Err(SchemaError::Validation(format!(
            "Invalid board.wifi.sdio_pwrseq_delay_ms {ms} (expected 0..=2000 ms)"
        )));
    }
    Ok(())
}

pub(crate) fn validate_board_leds(
    board: &BoardSpec,
    leds_cfg: &LedUserConfig,
) -> Result<(), SchemaError> {
    let protected: HashSet<(&str, u32)> = board
        .protected_gpios
        .iter()
        .map(|g| (g.chip.as_str(), g.line))
        .collect();
    let mut seen_led_pins: HashMap<(&str, u32), String> = HashMap::new();
    let mut seen_roles = HashSet::new();

    for led in &board.leds {
        validate_gpio_pin(
            &board.soc,
            &format!("LED '{}'", led.role.as_str()),
            &led.chip,
            led.line,
            &protected,
        )?;
        if let Some(prev_role) =
            seen_led_pins.insert((led.chip.as_str(), led.line), led.role.as_str().to_string())
        {
            return Err(SchemaError::Validation(format!(
                "Duplicate LED GPIO {}:{} used by both '{}' and '{}'",
                led.chip,
                led.line,
                prev_role,
                led.role.as_str()
            )));
        }
        if !seen_roles.insert(led.role) {
            return Err(SchemaError::Validation(format!(
                "Duplicate LED role '{}' in board '{}'",
                led.role.as_str(),
                board.id
            )));
        }
        if let Some(ch) = led.channel.as_deref()
            && (ch.is_empty()
                || !ch
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        {
            return Err(SchemaError::Validation(format!(
                "Invalid channel '{ch}' on LED '{}'",
                led.role.as_str()
            )));
        }
        if let Some(off) = led.off_state {
            let conflicts = (!led.active_low && off == PinDriveState::High)
                || (led.active_low && off == PinDriveState::Low);
            if conflicts {
                return Err(SchemaError::Validation(format!(
                    "LED '{}' off_state '{}' conflicts with active_low = {}",
                    led.role.as_str(),
                    off.as_str(),
                    led.active_low
                )));
            }
        }
        for (duty_kind, duty_opt) in [
            ("default_duty", led.default_duty),
            ("standby_duty", led.standby_duty),
        ] {
            if let Some(duty) = duty_opt
                && !(1..=99).contains(&duty)
            {
                return Err(SchemaError::Validation(format!(
                    "Invalid {duty_kind} ({duty}%) on LED '{}' (expected 1..=99)",
                    led.role.as_str()
                )));
            }
        }
    }

    validate_led_states_and_semantics(board, leds_cfg, &protected)
}

fn validate_led_states_and_semantics(
    board: &BoardSpec,
    leds_cfg: &LedUserConfig,
    protected: &HashSet<(&str, u32)>,
) -> Result<(), SchemaError> {
    let mut seen_state_names = HashSet::new();
    for preset in &board.led_states {
        if preset.name.is_empty()
            || !preset
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(SchemaError::Validation(format!(
                "Invalid led_states preset name '{}' (use ASCII letters, digits, '_' or '-')",
                preset.name
            )));
        }
        if !seen_state_names.insert(preset.name.as_str()) {
            return Err(SchemaError::Validation(format!(
                "Duplicate LED state name '{}' in board '{}'",
                preset.name, board.id
            )));
        }
        if preset.pins.is_empty() {
            return Err(SchemaError::Validation(format!(
                "LED state '{}' must declare at least one pin",
                preset.name
            )));
        }
        if !preset.color.is_empty()
            && !preset
                .color
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(SchemaError::Validation(format!(
                "Invalid LED state color '{}' in '{}' (use ASCII letters, digits, '_' or '-')",
                preset.color, preset.name
            )));
        }
        let mut preset_pins = HashSet::new();
        for pin in &preset.pins {
            validate_gpio_pin(
                &board.soc,
                &format!("LED state '{}'", preset.name),
                &pin.chip,
                pin.line,
                protected,
            )?;
            if let Some(duty) = pin.duty
                && (duty == 0 || duty >= 100 || pin.state != PinDriveState::High)
            {
                return Err(SchemaError::Validation(format!(
                    "Invalid duty cycle ({duty}%) on {}:{} inside LED state '{}' (requires state = \"high\" and 1..=99)",
                    pin.chip, pin.line, preset.name
                )));
            }
            if !preset_pins.insert((pin.chip.as_str(), pin.line)) {
                return Err(SchemaError::Validation(format!(
                    "Duplicate pin {}:{} inside LED state '{}'",
                    pin.chip, pin.line, preset.name
                )));
            }
        }
    }

    for (role_name, raw_target) in board.led_semantics.entries() {
        validate_semantic_target(role_name, raw_target)?;
    }
    let effective_semantics = leds_cfg.resolve_semantics(&board.led_semantics);
    for (role_name, raw_target) in effective_semantics.entries() {
        validate_semantic_target(role_name, raw_target)?;
    }

    if !board.led_states.is_empty() {
        for &(role_name, raw_target) in leds_cfg.preset.role_overrides() {
            let target_state = validate_semantic_target(role_name, raw_target)?;
            if !seen_state_names.contains(target_state) {
                return Err(SchemaError::Validation(format!(
                    "Preset '{}' maps leds.semantics.{role_name} to unknown state '{target_state}' in board '{}'",
                    leds_cfg.preset.as_str(),
                    board.id
                )));
            }
        }
        for (role_name, opt_target) in leds_cfg.semantics.entries() {
            if let Some(raw_target) = opt_target {
                let target_state = validate_semantic_target(role_name, raw_target)?;
                if !seen_state_names.contains(target_state) {
                    return Err(SchemaError::Validation(format!(
                        "leds.semantics.{role_name} references unknown state '{target_state}' in board '{}'",
                        board.id
                    )));
                }
            }
        }
    }
    Ok(())
}
