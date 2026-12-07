//! Pure FCIS 60 Hz linear pointer physics, diagonal chord blending, and 8-way keypad math.
#![forbid(unsafe_code)]

use crate::ir_core::{
    KEY_BACK, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_OK, KEY_PLAYPAUSE,
    KEY_RIGHT, KEY_UP,
};
use crate::ir_uinput::{BTN_LEFT_CODE, BTN_RIGHT_CODE};

#[cfg(target_os = "linux")]
pub const MOUSE_TICK_MS: u64 = 16;
pub const TAP_NUDGE_PX: f64 = 4.0;
pub const TAP_HOLD_DELAY_MS: u64 = 160;
pub const IR_HOLD_TIMEOUT_MS: u64 = 165;
pub const IR_CHORD_WINDOW_MS: u64 = 280;
pub const ACCEL_RAMP_MS: u64 = 950;
pub const BASE_SPEED_PX_S: f64 = 140.0;
pub const MAX_SPEED_PX_S: f64 = 1320.0;

pub const KEY_PAGEUP: u16 = 104;
pub const KEY_PAGEDOWN: u16 = 109;
const KEY_1: u16 = 2;
const KEY_5: u16 = 6;
const KEY_7: u16 = 8;
const KEY_0: u16 = 11;
const KEY_KP9: u16 = 73;
const KEY_KP3: u16 = 81;
const KEY_KP0: u16 = 82;
const KEY_CHANNELUP: u16 = 402;
const KEY_CHANNELDOWN: u16 = 403;

#[must_use]
pub const fn direction_for_key(code: u16) -> Option<(i8, i8)> {
    match code {
        KEY_7 | 71 => Some((-1, -1)),
        KEY_UP | 9 | 72 => Some((0, -1)),
        10 | KEY_KP9 => Some((1, -1)),
        KEY_LEFT | 5 | 75 => Some((-1, 0)),
        KEY_RIGHT | 7 | 77 => Some((1, 0)),
        KEY_1 | 79 => Some((-1, 1)),
        KEY_DOWN | 3 | 80 => Some((0, 1)),
        4 | KEY_KP3 => Some((1, 1)),
        _ => None,
    }
}

#[must_use]
pub const fn click_for_key(code: u16) -> Option<u16> {
    match code {
        KEY_ENTER | KEY_OK | KEY_5 | 76 => Some(BTN_LEFT_CODE),
        KEY_BACK | KEY_ESC | KEY_0 | KEY_KP0 => Some(BTN_RIGHT_CODE),
        _ => None,
    }
}

#[must_use]
pub const fn pcbox_nav_key(code: u16) -> Option<u16> {
    match code {
        KEY_UP | KEY_DOWN | KEY_LEFT | KEY_RIGHT | KEY_BACKSPACE | KEY_1..=KEY_0
        | KEY_PLAYPAUSE | 128 | 163 | 165 => Some(code),
        KEY_ENTER | KEY_OK => Some(KEY_ENTER),
        KEY_BACK | KEY_ESC => Some(KEY_ESC),
        KEY_CHANNELUP => Some(KEY_PAGEUP),
        KEY_CHANNELDOWN => Some(KEY_PAGEDOWN),
        _ => None,
    }
}

#[allow(clippy::cast_possible_truncation)] // Clamped inside -96..=96 before truncation to integer pixels
fn trunc_delta_i32(v: f64) -> i32 {
    v.clamp(-96.0, 96.0).trunc() as i32
}

#[must_use]
pub const fn is_left_click_key(code: u16) -> bool {
    matches!(code, KEY_ENTER | KEY_OK | KEY_5 | 76)
}

fn step_scale(base_step_px: i32) -> f64 {
    (f64::from(base_step_px.clamp(4, 64)) / 18.0).clamp(0.4, 2.5)
}

fn normalize_dir(ax: i8, ay: i8) -> (f64, f64) {
    if ax != 0 && ay != 0 {
        (f64::from(ax) * std::f64::consts::FRAC_1_SQRT_2, f64::from(ay) * std::f64::consts::FRAC_1_SQRT_2)
    } else {
        (f64::from(ax), f64::from(ay))
    }
}

#[derive(Debug, Default)]
struct AxisState {
    held: [bool; 2],
    until: [u64; 2],
    pressed_at: [Option<u64>; 2],
    hold_ready_at: [u64; 2],
}

impl AxisState {
    fn dir(&self, now_ms: u64) -> i8 {
        let neg = (self.held[0] && now_ms >= self.hold_ready_at[0]) || self.until[0] > now_ms;
        let pos = (self.held[1] && now_ms >= self.hold_ready_at[1]) || self.until[1] > now_ms;
        i8::from(pos) - i8::from(neg)
    }

    fn is_active(&self, now_ms: u64) -> bool {
        self.held[0] || self.held[1] || self.until[0] > now_ms || self.until[1] > now_ms
    }

    fn update(&mut self, dir: i8, now_ms: u64, val: i32, has_release: bool) {
        if dir == 0 {
            return;
        }
        let idx = usize::from(dir > 0);
        if val == 0 {
            self.held[idx] = false;
            self.until[idx] = 0;
            self.pressed_at[idx] = None;
            self.hold_ready_at[idx] = 0;
            return;
        }
        let opp = 1 - idx;
        if val == 1 {
            self.held[opp] = false;
            self.until[opp] = 0;
            self.pressed_at[opp] = None;
            self.hold_ready_at[opp] = 0;
            if has_release {
                if !self.held[idx] {
                    self.held[idx] = true;
                    self.pressed_at[idx] = Some(now_ms);
                    self.hold_ready_at[idx] = now_ms + TAP_HOLD_DELAY_MS;
                }
            } else {
                // Initial NEC tap emits ONLY the micro-nudge; continuous glide waits for repeat (`val == 2`).
                self.pressed_at[idx] = Some(now_ms);
                self.until[idx] = 0;
            }
            return;
        }
        if has_release {
            self.held[idx] = true;
            self.hold_ready_at[idx] = self.hold_ready_at[idx].min(now_ms);
        } else {
            self.until[idx] = now_ms + IR_HOLD_TIMEOUT_MS;
        }
    }
}

#[derive(Debug, Default)]
pub struct IrMousePhysics {
    axis_x: AxisState,
    axis_y: AxisState,
    chord_owner: Option<u16>,
    chord_vec: (i8, i8),
    chord_until_ms: u64,
    active_hold_ms: u64,
    speed_px_s: f64,
    sensitivity_scale: f64,
    last_vec: (f64, f64),
    rem_x: f64,
    rem_y: f64,
    last_tick_ms: Option<u64>,
}

impl IrMousePhysics {
    pub fn reset(&mut self) {
        let sens = self.sensitivity_scale;
        *self = Self::default();
        self.sensitivity_scale = sens;
    }

    pub fn set_sensitivity(&mut self, scale: f64) {
        self.sensitivity_scale = if scale.is_finite() && scale > 0.1 { scale.clamp(0.4, 3.0) } else { 1.0 };
    }

    fn effective_sensitivity(&self) -> f64 {
        if self.sensitivity_scale > 0.1 { self.sensitivity_scale } else { 1.0 }
    }

    fn active_axes(&self, now_ms: u64) -> (i8, i8) {
        if self.chord_until_ms > now_ms {
            return self.chord_vec;
        }
        (self.axis_x.dir(now_ms), self.axis_y.dir(now_ms))
    }

    #[must_use]
    pub fn is_active(&self, now_ms: u64) -> bool {
        self.axis_x.is_active(now_ms)
            || self.axis_y.is_active(now_ms)
            || self.chord_until_ms > now_ms
            || self.speed_px_s > 0.0
            || self.rem_x.abs() >= 1.0
            || self.rem_y.abs() >= 1.0
    }

    fn check_ir_chord(&mut self, code: u16, dx: i8, dy: i8, now_ms: u64) {
        if (dx != 0) == (dy != 0) {
            return;
        }
        let perp = if dx != 0 { &mut self.axis_y } else { &mut self.axis_x };
        let best = [0usize, 1]
            .into_iter()
            .filter_map(|i| perp.pressed_at[i].map(|ts| (i, ts)))
            .max_by_key(|&(_, ts)| ts);
        let Some((p_idx, ts)) = best else { return };
        let perp_dir = if p_idx == 1 { 1i8 } else { -1i8 };
        if now_ms.saturating_sub(ts) <= IR_CHORD_WINDOW_MS {
            self.chord_owner = Some(code);
            self.chord_vec = if dx != 0 { (dx, perp_dir) } else { (perp_dir, dy) };
        } else {
            perp.until[p_idx] = 0;
            perp.pressed_at[p_idx] = None;
            if dx != 0 { self.rem_y = 0.0; } else { self.rem_x = 0.0; }
        }
    }

    pub fn on_key(&mut self, code: u16, val: i32, now_ms: u64, base_step_px: i32, has_release: bool) -> bool {
        let Some((dx, dy)) = direction_for_key(code) else {
            return false;
        };
        if val == 0 {
            self.axis_x.update(dx, now_ms, 0, has_release);
            self.axis_y.update(dy, now_ms, 0, has_release);
            if self.chord_owner == Some(code) {
                self.chord_owner = None;
                self.chord_until_ms = 0;
            }
            if !self.axis_x.is_active(now_ms) && !self.axis_y.is_active(now_ms) {
                self.speed_px_s = 0.0;
                self.active_hold_ms = 0;
                self.rem_x = 0.0;
                self.rem_y = 0.0;
                self.last_tick_ms = None;
            }
            return true;
        }
        if val == 1 {
            let reverses = (dx != 0 && f64::from(dx) * self.last_vec.0 < -0.1)
                || (dy != 0 && f64::from(dy) * self.last_vec.1 < -0.1);
            if !has_release || reverses {
                self.chord_owner = None;
                self.chord_until_ms = 0;
            }
            if reverses {
                self.active_hold_ms = 0;
                self.speed_px_s = 0.0;
                self.rem_x = 0.0;
                self.rem_y = 0.0;
            }
            if !has_release {
                self.check_ir_chord(code, dx, dy, now_ms);
            }
            let sc = step_scale(base_step_px);
            let (ux, uy) = normalize_dir(dx, dy);
            self.rem_x += ux * TAP_NUDGE_PX * sc;
            self.rem_y += uy * TAP_NUDGE_PX * sc;
            self.last_vec = (ux, uy);
            if self.last_tick_ms.is_none() {
                self.last_tick_ms = Some(now_ms);
            }
        }
        self.axis_x.update(dx, now_ms, val, has_release);
        self.axis_y.update(dy, now_ms, val, has_release);
        if val == 2 {
            if self.chord_owner == Some(code) {
                self.chord_until_ms = now_ms + IR_HOLD_TIMEOUT_MS;
            }
            if self.speed_px_s == 0.0 {
                self.speed_px_s = BASE_SPEED_PX_S * step_scale(base_step_px) * self.effective_sensitivity();
                self.last_tick_ms = Some(now_ms);
            }
        }
        true
    }

    pub fn tick(&mut self, now_ms: u64, base_step_px: i32) -> (i32, i32) {
        let dt_ms = self.last_tick_ms.map_or(0, |prev| now_ms.saturating_sub(prev).min(64));
        self.last_tick_ms = Some(now_ms);
        let sc = step_scale(base_step_px) * self.effective_sensitivity();
        let elapsed_sec = f64::from(u32::try_from(dt_ms).unwrap_or(64)) / 1000.0;
        let (ax, ay) = self.active_axes(now_ms);

        if ax == 0 && ay == 0 {
            let (dx, dy) = (trunc_delta_i32(self.rem_x), trunc_delta_i32(self.rem_y));
            self.rem_x = 0.0;
            self.rem_y = 0.0;
            self.speed_px_s = 0.0;
            self.active_hold_ms = 0;
            self.last_tick_ms = None;
            return (dx, dy);
        }

        let (ux, uy) = normalize_dir(ax, ay);
        let max_ramp = u32::try_from(ACCEL_RAMP_MS).unwrap_or(950);
        self.active_hold_ms = self.active_hold_ms.saturating_add(dt_ms).min(ACCEL_RAMP_MS);
        let t = f64::from(u32::try_from(self.active_hold_ms).unwrap_or(max_ramp)) / f64::from(max_ramp);
        self.speed_px_s = (BASE_SPEED_PX_S + (MAX_SPEED_PX_S - BASE_SPEED_PX_S) * t * t.sqrt()) * sc;
        self.last_vec = (ux, uy);
        self.rem_x += ux * self.speed_px_s * elapsed_sec;
        self.rem_y += uy * self.speed_px_s * elapsed_sec;

        let (dx, dy) = (trunc_delta_i32(self.rem_x), trunc_delta_i32(self.rem_y));
        self.rem_x -= f64::from(dx);
        self.rem_y -= f64::from(dy);
        (dx, dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_ir_or_evdev_tap_moves_exact_four_pixels_with_zero_drift() {
        let mut ir = IrMousePhysics::default();
        assert!(ir.on_key(KEY_RIGHT, 1, 0, 18, false));
        assert_eq!(ir.tick(0, 18), (4, 0));
        assert!(!ir.is_active(0));
        for now in (16u64..=320).step_by(16) {
            assert_eq!(ir.tick(now, 18), (0, 0));
        }

        let mut ev = IrMousePhysics::default();
        assert!(ev.on_key(KEY_LEFT, 1, 0, 18, true));
        assert_eq!(ev.tick(0, 18), (-4, 0));
        assert_eq!(ev.tick(64, 18), (0, 0));
        assert!(ev.on_key(KEY_LEFT, 0, 90, 18, true));
        assert!(!ev.is_active(90));
        for now in (96u64..=320).step_by(16) {
            assert_eq!(ev.tick(now, 18), (0, 0));
        }
    }

    #[test]
    fn sustained_hold_ramps_faster_with_sensitivity_and_stops_dead_on_release() {
        let mut ph = IrMousePhysics::default();
        ph.set_sensitivity(1.9);
        assert!(ph.on_key(KEY_RIGHT, 1, 0, 18, true));
        let mut samples = Vec::new();
        for i in 0..=70u64 {
            let now = i * 16;
            if i >= 10 && i % 6 == 0 { ph.on_key(KEY_RIGHT, 2, now, 18, true); }
            samples.push(ph.tick(now, 18).0);
        }
        assert_eq!(samples[0], 4);
        assert_eq!(samples[5], 0);
        assert!(samples[65] > samples[12] && samples[65] >= 25);
        assert!(ph.on_key(KEY_RIGHT, 0, 1130, 18, true));
        assert_eq!(ph.tick(1136, 18), (0, 0));
        assert!(!ph.is_active(1136));
    }

    #[test]
    fn diagonals_chords_and_keypad_reversal_work() {
        let mut ph = IrMousePhysics::default();
        assert!(ph.on_key(KEY_UP, 1, 0, 18, true) && ph.on_key(KEY_RIGHT, 1, 0, 18, true));
        let (mut sx, mut sy) = (0i32, 0i32);
        for i in 0..=25u64 { let (dx, dy) = ph.tick(i * 16, 18); sx += dx; sy += dy; }
        assert!(sx > 25 && sy < -25 && (sx + sy).abs() <= 4);
        assert!(ph.on_key(KEY_UP, 0, 416, 18, true));
        assert_eq!((27..=36u64).map(|i| ph.tick(i * 16, 18).1).sum::<i32>(), 0);

        let mut chord = IrMousePhysics::default();
        assert!(chord.on_key(KEY_UP, 1, 0, 18, false) && chord.on_key(KEY_RIGHT, 1, 120, 18, false));
        let (mut cx, mut cy) = (0i32, 0i32);
        for now in (136u64..=520).step_by(16) {
            if matches!(now, 232 | 344 | 456) { chord.on_key(KEY_RIGHT, 2, now, 18, false); }
            let (dx, dy) = chord.tick(now, 18); cx += dx; cy += dy;
        }
        assert!(cx > 25 && cy < -25);

        let mut turn = IrMousePhysics::default();
        assert!(turn.on_key(KEY_UP, 1, 0, 18, false));
        for now in (110u64..=480).step_by(110) { turn.on_key(KEY_UP, 2, now, 18, false); }
        assert!(turn.on_key(KEY_RIGHT, 1, 520, 18, false) && turn.on_key(KEY_RIGHT, 2, 628, 18, false));
        let tx: i32 = (644u64..=760).step_by(16).map(|now| turn.tick(now, 18).0).sum();
        assert!(tx > 15);
        assert_eq!((direction_for_key(KEY_7), click_for_key(KEY_5), pcbox_nav_key(KEY_CHANNELUP)), (Some((-1, -1)), Some(BTN_LEFT_CODE), Some(KEY_PAGEUP)));
    }

    #[test]
    fn fuzz_arbitrary_sensitivity_and_tick_deltas_remain_bounded() {
        for &sens in &[f64::NAN, f64::INFINITY, -5.0, 0.0, 0.4, 1.0, 2.5, 100.0] {
            let mut ph = IrMousePhysics::default();
            ph.set_sensitivity(sens);
            ph.on_key(KEY_DOWN, 1, 0, 32, true);
            for step in 1u64..=30 {
                let (dx, dy) = ph.tick(step * 16, 32);
                assert!((-96..=96).contains(&dx) && (-96..=96).contains(&dy));
            }
            ph.on_key(KEY_DOWN, 0, 500, 32, true);
            assert_eq!(ph.tick(516, 32), (0, 0));
        }
    }
}
