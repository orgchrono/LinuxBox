#![forbid(unsafe_code)]
//! Pure FCIS IR mouse sensitivity presets, JSON persistence parsing, and hold-OK right-click FSM.

use serde_json::{Value, json};

use crate::ir_uinput::{BTN_LEFT_CODE, BTN_RIGHT_CODE};

pub const OK_HOLD_RIGHT_CLICK_MS: u64 = 480;
pub const IR_OK_TAP_GAP_MS: u64 = 165;

pub const MOUSE_SENSITIVITY_PRESETS: &[(&str, f64, &str)] = &[
    ("slow", 0.65, "Slow (0.65x)"),
    ("normal", 1.0, "Normal (1.0x)"),
    ("fast", 1.45, "Fast (1.45x)"),
    ("turbo", 1.9, "Turbo (1.9x)"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrMouseSettings {
    pub sensitivity: String,
    pub ok_hold_right_click: bool,
}

impl Default for IrMouseSettings {
    fn default() -> Self {
        Self {
            sensitivity: "normal".to_string(),
            ok_hold_right_click: true,
        }
    }
}

#[must_use]
pub fn normalize_sensitivity(raw: &str) -> &'static str {
    let low = raw.trim().to_ascii_lowercase();
    for &(id, _, _) in MOUSE_SENSITIVITY_PRESETS {
        if id == low {
            return id;
        }
    }
    "normal"
}

#[must_use]
pub fn sensitivity_scale(preset: &str) -> f64 {
    let norm = normalize_sensitivity(preset);
    for &(id, scale, _) in MOUSE_SENSITIVITY_PRESETS {
        if id == norm {
            return scale;
        }
    }
    1.0
}

#[must_use]
pub fn parse_ir_mouse_settings(raw: &str) -> IrMouseSettings {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return IrMouseSettings::default();
    };
    let sensitivity = val
        .get("sensitivity")
        .and_then(Value::as_str)
        .map_or("normal", normalize_sensitivity)
        .to_string();
    let ok_hold_right_click = val
        .get("ok_hold_right_click")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    IrMouseSettings { sensitivity, ok_hold_right_click }
}

#[must_use]
pub fn ir_mouse_settings_json(s: &IrMouseSettings) -> Value {
    let presets: Vec<Value> = MOUSE_SENSITIVITY_PRESETS
        .iter()
        .map(|&(id, scale, label)| json!({"id": id, "scale": scale, "label": label}))
        .collect();
    json!({
        "sensitivity": normalize_sensitivity(&s.sensitivity),
        "scale": sensitivity_scale(&s.sensitivity),
        "ok_hold_right_click": s.ok_hold_right_click,
        "hold_ms": OK_HOLD_RIGHT_CLICK_MS,
        "presets": presets,
    })
}

/// Deterministic state machine emitting `BTN_LEFT` on short OK tap and `BTN_RIGHT` on sustained hold.
#[derive(Debug, Default)]
pub struct OkHoldState {
    pressed_at: Option<u64>,
    last_repeat_at: u64,
    has_release: bool,
    fired_right: bool,
}

impl OkHoldState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub const fn is_pending(&self) -> bool {
        self.pressed_at.is_some()
    }

    pub fn on_ok_event(
        &mut self,
        val: i32,
        now_ms: u64,
        has_release: bool,
        hold_right_enabled: bool,
    ) -> Option<u16> {
        if !hold_right_enabled {
            self.reset();
            return (val == 1).then_some(BTN_LEFT_CODE);
        }
        if val == 0 {
            let emit_left = self.pressed_at.take().is_some() && !self.fired_right;
            self.fired_right = false;
            return emit_left.then_some(BTN_LEFT_CODE);
        }
        if val == 1 {
            let flushed_prev = if !has_release && self.pressed_at.is_some() && !self.fired_right {
                Some(BTN_LEFT_CODE)
            } else {
                None
            };
            self.pressed_at = Some(now_ms);
            self.last_repeat_at = now_ms;
            self.has_release = has_release;
            self.fired_right = false;
            return flushed_prev;
        }
        if val == 2
            && let Some(start) = self.pressed_at
        {
            self.last_repeat_at = now_ms;
            if !self.fired_right && now_ms.saturating_sub(start) >= OK_HOLD_RIGHT_CLICK_MS {
                self.fired_right = true;
                return Some(BTN_RIGHT_CODE);
            }
        }
        None
    }

    pub fn tick(&mut self, now_ms: u64) -> Option<u16> {
        let start = self.pressed_at?;
        if self.fired_right {
            if !self.has_release && now_ms.saturating_sub(self.last_repeat_at) >= IR_OK_TAP_GAP_MS {
                self.reset();
            }
            return None;
        }
        if now_ms.saturating_sub(start) >= OK_HOLD_RIGHT_CLICK_MS
            && (self.has_release || now_ms.saturating_sub(self.last_repeat_at) < IR_OK_TAP_GAP_MS)
        {
            self.fired_right = true;
            return Some(BTN_RIGHT_CODE);
        }
        if !self.has_release && now_ms.saturating_sub(self.last_repeat_at) >= IR_OK_TAP_GAP_MS {
            self.reset();
            return Some(BTN_LEFT_CODE);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_mouse_settings_and_sensitivity_presets() {
        let d = parse_ir_mouse_settings("invalid");
        assert_eq!(d.sensitivity, "normal");
        assert!(d.ok_hold_right_click);
        let fast = parse_ir_mouse_settings(r#"{"sensitivity":"TURBO","ok_hold_right_click":false}"#);
        assert_eq!(fast.sensitivity, "turbo");
        assert!(!fast.ok_hold_right_click);
        assert!((sensitivity_scale("turbo") - 1.9).abs() < 1e-6);
        assert!((sensitivity_scale("slow") - 0.65).abs() < 1e-6);
    }

    #[test]
    fn ok_hold_emits_left_on_tap_and_right_on_hold_for_both_evdev_and_lirc() {
        let mut ev = OkHoldState::default();
        assert_eq!(ev.on_ok_event(1, 0, true, true), None);
        assert!(ev.is_pending());
        assert_eq!(ev.on_ok_event(0, 120, true, true), Some(BTN_LEFT_CODE));
        assert!(!ev.is_pending());

        assert_eq!(ev.on_ok_event(1, 500, true, true), None);
        assert_eq!(ev.tick(990), Some(BTN_RIGHT_CODE));
        assert_eq!(ev.on_ok_event(0, 1100, true, true), None);
        assert!(!ev.is_pending());

        let mut ir = OkHoldState::default();
        assert_eq!(ir.on_ok_event(1, 0, false, true), None);
        assert_eq!(ir.tick(180), Some(BTN_LEFT_CODE));
        assert!(!ir.is_pending());

        assert_eq!(ir.on_ok_event(1, 300, false, true), None);
        assert_eq!(ir.on_ok_event(1, 410, false, true), Some(BTN_LEFT_CODE));
        assert_eq!(ir.tick(590), Some(BTN_LEFT_CODE));

        assert_eq!(ir.on_ok_event(1, 1000, false, true), None);
        for ts in [1110, 1220, 1330, 1440] {
            assert_eq!(ir.on_ok_event(2, ts, false, true), None);
        }
        assert_eq!(ir.on_ok_event(2, 1550, false, true), Some(BTN_RIGHT_CODE));
        assert_eq!(ir.tick(1800), None);
        assert!(!ir.is_pending());

        assert_eq!(ir.on_ok_event(1, 2000, false, false), Some(BTN_LEFT_CODE));
    }
}
