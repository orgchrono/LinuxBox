//! Pure FCIS 60 Hz linear pointer physics, diagonal chord blending, and 8-way keypad math.
#![forbid(unsafe_code)]

use crate::ir_core::{
    KEY_BACK, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_OK, KEY_PLAYPAUSE,
    KEY_RIGHT, KEY_UP,
};
use crate::ir_uinput::{BTN_LEFT_CODE, BTN_RIGHT_CODE};

pub const MOUSE_TICK_MS: u64 = 16;
pub const IR_HOLD_TIMEOUT_MS: u64 = 220;
pub const IR_CHORD_WINDOW_MS: u64 = 280;
pub const ACCEL_RAMP_MS: u64 = 1200;
pub const BASE_SPEED_PX_S: f64 = 140.0;
pub const MAX_SPEED_PX_S: f64 = 920.0;
pub const TAP_NUDGE_PX: f64 = 3.0;
pub const COAST_DECAY: f64 = 0.45;
const STOP_SPEED_PX_S: f64 = 45.0;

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
        KEY_7 | 71 => Some((-1, -1)),             // KEY_7 / KEY_KP7
        KEY_UP | 9 | 72 => Some((0, -1)),         // KEY_UP / KEY_8 / KEY_KP8
        10 | KEY_KP9 => Some((1, -1)),            // KEY_9 / KEY_KP9
        KEY_LEFT | 5 | 75 => Some((-1, 0)),       // KEY_LEFT / KEY_4 / KEY_KP4
        KEY_RIGHT | 7 | 77 => Some((1, 0)),       // KEY_RIGHT / KEY_6 / KEY_KP6
        KEY_1 | 79 => Some((-1, 1)),              // KEY_1 / KEY_KP1
        KEY_DOWN | 3 | 80 => Some((0, 1)),        // KEY_DOWN / KEY_2 / KEY_KP2
        4 | KEY_KP3 => Some((1, 1)),              // KEY_3 / KEY_KP3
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

#[allow(clippy::cast_possible_truncation)] // Clamped inside -64..=64 before truncation to integer pixels
fn trunc_delta_i32(v: f64) -> i32 {
    v.clamp(-64.0, 64.0).trunc() as i32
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
    started: [u64; 2],
}

impl AxisState {
    fn dir(&self, now_ms: u64) -> i8 {
        i8::from(self.held[1] || self.until[1] > now_ms) - i8::from(self.held[0] || self.until[0] > now_ms)
    }

    fn ir_dir(&self, now_ms: u64) -> i8 {
        i8::from(self.until[1] > now_ms) - i8::from(self.until[0] > now_ms)
    }

    fn is_active(&self, now_ms: u64) -> bool {
        self.held[0] || self.held[1] || self.until[0] > now_ms || self.until[1] > now_ms
    }

    fn update(&mut self, dir: i8, now_ms: u64, is_press: bool, is_release: bool, has_release: bool) {
        if dir == 0 {
            return;
        }
        let idx = usize::from(dir > 0);
        if is_release {
            self.held[idx] = false;
            self.until[idx] = 0;
            return;
        }
        if is_press {
            let opp = 1 - idx;
            self.held[opp] = false;
            self.until[opp] = 0;
        }
        if self.until[idx] <= now_ms {
            self.started[idx] = now_ms;
        }
        self.until[idx] = now_ms + IR_HOLD_TIMEOUT_MS;
        if has_release {
            self.held[idx] = true;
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
    last_vec: (f64, f64),
    rem_x: f64,
    rem_y: f64,
    last_tick_ms: Option<u64>,
}

impl IrMousePhysics {
    pub fn reset(&mut self) {
        *self = Self::default();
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
        let perp_dir = perp.ir_dir(now_ms);
        if perp_dir == 0 {
            return;
        }
        let p_idx = usize::from(perp_dir > 0);
        if now_ms.saturating_sub(perp.started[p_idx]) <= IR_CHORD_WINDOW_MS {
            self.chord_owner = Some(code);
            self.chord_vec = if dx != 0 { (dx, perp_dir) } else { (perp_dir, dy) };
            self.chord_until_ms = now_ms + IR_HOLD_TIMEOUT_MS;
        } else {
            perp.until[p_idx] = 0;
            if dx != 0 {
                self.rem_y = 0.0;
            } else {
                self.rem_x = 0.0;
            }
        }
    }

    pub fn on_key(&mut self, code: u16, val: i32, now_ms: u64, base_step_px: i32, has_release: bool) -> bool {
        let Some((dx, dy)) = direction_for_key(code) else {
            return false;
        };
        if val == 0 {
            self.axis_x.update(dx, now_ms, false, true, has_release);
            self.axis_y.update(dy, now_ms, false, true, has_release);
            if self.chord_owner == Some(code) {
                self.chord_owner = None;
                self.chord_until_ms = 0;
            }
            return true;
        }
        let is_press = val == 1;
        if is_press {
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
        }
        self.axis_x.update(dx, now_ms, is_press, false, has_release);
        self.axis_y.update(dy, now_ms, is_press, false, has_release);
        if val == 2 && self.chord_owner == Some(code) {
            self.chord_until_ms = now_ms + IR_HOLD_TIMEOUT_MS;
        }
        if is_press && self.speed_px_s == 0.0 {
            let (ax, ay) = self.active_axes(now_ms);
            let (ux, uy) = normalize_dir(ax, ay);
            let sc = step_scale(base_step_px);
            self.rem_x += ux * TAP_NUDGE_PX * sc;
            self.rem_y += uy * TAP_NUDGE_PX * sc;
            self.last_vec = (ux, uy);
            self.speed_px_s = BASE_SPEED_PX_S * sc;
            self.last_tick_ms = Some(now_ms);
        }
        true
    }

    pub fn tick(&mut self, now_ms: u64, base_step_px: i32) -> (i32, i32) {
        let dt_ms = self.last_tick_ms.map_or(0, |prev| now_ms.saturating_sub(prev).min(64));
        self.last_tick_ms = Some(now_ms);
        let sc = step_scale(base_step_px);
        let elapsed_sec = f64::from(u32::try_from(dt_ms).unwrap_or(64)) / 1000.0;
        let (ax, ay) = self.active_axes(now_ms);

        if ax != 0 || ay != 0 {
            let (ux, uy) = normalize_dir(ax, ay);
            let max_ramp = u32::try_from(ACCEL_RAMP_MS).unwrap_or(1200);
            self.active_hold_ms = self.active_hold_ms.saturating_add(dt_ms).min(ACCEL_RAMP_MS);
            let t = f64::from(u32::try_from(self.active_hold_ms).unwrap_or(max_ramp)) / f64::from(max_ramp);
            self.speed_px_s = (BASE_SPEED_PX_S + (MAX_SPEED_PX_S - BASE_SPEED_PX_S) * t * t.sqrt()) * sc;
            self.last_vec = (ux, uy);
            self.rem_x += ux * self.speed_px_s * elapsed_sec;
            self.rem_y += uy * self.speed_px_s * elapsed_sec;
        } else if self.speed_px_s > STOP_SPEED_PX_S {
            let tick_denom = f64::from(u32::try_from(MOUSE_TICK_MS).unwrap_or(16));
            self.speed_px_s *= COAST_DECAY.powf(f64::from(u32::try_from(dt_ms).unwrap_or(64)) / tick_denom);
            if self.speed_px_s <= STOP_SPEED_PX_S {
                self.speed_px_s = 0.0;
                self.active_hold_ms = 0;
                self.last_tick_ms = None;
            } else {
                self.rem_x += self.last_vec.0 * self.speed_px_s * elapsed_sec;
                self.rem_y += self.last_vec.1 * self.speed_px_s * elapsed_sec;
            }
        } else {
            self.speed_px_s = 0.0;
            self.active_hold_ms = 0;
            self.last_tick_ms = None;
        }

        let (dx, dy) = (trunc_delta_i32(self.rem_x), trunc_delta_i32(self.rem_y));
        self.rem_x -= f64::from(dx);
        self.rem_y -= f64::from(dy);
        if self.speed_px_s == 0.0 && ax == 0 && ay == 0 {
            self.rem_x = 0.0;
            self.rem_y = 0.0;
        }
        (dx, dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_tap_gives_crisp_nudge_and_stops_cleanly() {
        let mut ph = IrMousePhysics::default();
        assert!(ph.on_key(KEY_RIGHT, 1, 0, 18, false));
        assert_eq!(ph.tick(0, 18), (3, 0));
        for now in (16u64..=420).step_by(16) {
            let _ = ph.tick(now, 18);
        }
        assert!(!ph.is_active(450));
        assert_eq!(ph.tick(450, 18), (0, 0));
    }

    #[test]
    fn sustained_hold_ramps_smoothly_without_step_jumps() {
        let mut ph = IrMousePhysics::default();
        assert!(ph.on_key(KEY_RIGHT, 1, 0, 18, true));
        let mut samples = Vec::new();
        for i in 0..=80u64 {
            let now = i * 16;
            if i > 0 && i % 6 == 0 {
                ph.on_key(KEY_RIGHT, 2, now, 18, true);
            }
            let (dx, dy) = ph.tick(now, 18);
            assert_eq!(dy, 0);
            samples.push(dx);
        }
        assert_eq!(samples[0], 3);
        let (early, late) = (samples[2], samples[76]);
        assert!((1..=4).contains(&early) && (13..=16).contains(&late) && late > early);
    }

    #[test]
    fn evdev_simultaneous_keys_move_diagonally_and_release_cleanly() {
        let mut ph = IrMousePhysics::default();
        assert!(ph.on_key(KEY_UP, 1, 0, 18, true) && ph.on_key(KEY_RIGHT, 1, 0, 18, true));
        let (mut sx, mut sy) = (0i32, 0i32);
        for i in 1..=20u64 {
            let (dx, dy) = ph.tick(i * 16, 18);
            sx += dx;
            sy += dy;
        }
        assert!(sx > 20 && sy < -20 && (sx + sy).abs() <= 4);

        assert!(ph.on_key(KEY_UP, 0, 336, 18, true));
        let straight_y: i32 = (22..=32u64).map(|i| ph.tick(i * 16, 18).1).sum();
        assert_eq!(straight_y, 0);
    }

    #[test]
    fn ir_quick_chord_latches_diagonal_while_long_hold_makes_clean_turn() {
        let mut chord = IrMousePhysics::default();
        assert!(chord.on_key(KEY_UP, 1, 0, 18, false) && chord.on_key(KEY_RIGHT, 1, 120, 18, false));
        let (mut cx, mut cy) = (0i32, 0i32);
        for now in (136u64..=460).step_by(16) {
            if matches!(now, 232 | 344 | 440) { chord.on_key(KEY_RIGHT, 2, now, 18, false); }
            let (dx, dy) = chord.tick(now, 18);
            cx += dx;
            cy += dy;
        }
        assert!(cx > 40 && cy < -40);

        let mut turn = IrMousePhysics::default();
        assert!(turn.on_key(KEY_UP, 1, 0, 18, false));
        for now in (100u64..=480).step_by(108) { turn.on_key(KEY_UP, 2, now, 18, false); }
        assert!(turn.on_key(KEY_RIGHT, 1, 520, 18, false));
        let (mut tx, mut ty) = (0i32, 0i32);
        for now in (536u64..=660).step_by(16) {
            let (dx, dy) = turn.tick(now, 18);
            tx += dx;
            ty += dy;
        }
        assert!(tx > 15 && ty == 0);
    }

    #[test]
    fn keypad_eight_way_diagonals_and_opposite_reversal_work() {
        assert_eq!(direction_for_key(KEY_7), Some((-1, -1)));
        assert_eq!(direction_for_key(KEY_KP9), Some((1, -1)));
        assert_eq!(direction_for_key(KEY_1), Some((-1, 1)));
        assert_eq!(direction_for_key(KEY_KP3), Some((1, 1)));
        assert_eq!(click_for_key(KEY_5), Some(BTN_LEFT_CODE));
        assert_eq!(click_for_key(KEY_KP0), Some(BTN_RIGHT_CODE));
        assert_eq!(pcbox_nav_key(crate::ir_core::KEY_F6), None);
        assert_eq!(pcbox_nav_key(KEY_OK), Some(KEY_ENTER));
        assert_eq!(pcbox_nav_key(KEY_CHANNELUP), Some(KEY_PAGEUP));

        let mut ph = IrMousePhysics::default();
        ph.on_key(KEY_RIGHT, 1, 0, 18, false);
        ph.on_key(KEY_LEFT, 1, 16, 18, false);
        let (dx, dy) = ph.tick(32, 18);
        assert!(dx < 0 && dy == 0);
    }
}
