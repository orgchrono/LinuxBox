#![forbid(unsafe_code)]
//! Pure, side-effect-free floating-point and integer math helpers for LED PWM modulation.

use std::f64::consts::PI;

/// Rounds and clamps a duty-cycle value cleanly inside `0..=100`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn round_duty(v: f64) -> i32 {
    v.round().clamp(0.0, 100.0) as i32
}

/// Applies perceptual gamma dimming (`pct^gamma`) to a base PWM duty cycle.
#[must_use]
pub fn gamma_scale_duty(
    base_duty: i32,
    intensity_pct: i32,
    min_pct: i32,
    max_pct: i32,
    gamma: f64,
) -> i32 {
    let pct = intensity_pct.clamp(min_pct, max_pct);
    let base = base_duty.clamp(1, 100);
    let scale = if pct < max_pct {
        (f64::from(pct) / f64::from(max_pct)).powf(gamma)
    } else {
        1.0
    };
    round_duty(f64::from(base) * scale)
}

/// Scales a PWM duty linearly without letting active channels go dark below `0`.
#[must_use]
pub fn linear_scale_duty(base_duty: i32, scale: f64) -> i32 {
    round_duty(f64::from(base_duty) * scale.max(0.0))
}

/// Linearly interpolates between two integer duty percentages `a` and `b`.
#[must_use]
pub fn lerp_duty(a: i32, b: i32, frac: f64) -> i32 {
    let f = frac.clamp(0.0, 1.0);
    round_duty(f64::from(a) + f64::from(b - a) * f)
}

/// Quadratic raised-cosine breathe wave (`0.04..=1.0`) giving deep contrast even on low-duty LEDs.
#[must_use]
pub fn breathe_wave_scale(t: f64) -> f64 {
    let wave = 0.5 * (1.0 - (t.max(0.0) * 1.8).cos());
    0.04 + 0.96 * wave.powf(2.0)
}

/// Bi-phasic Gaussian double-pulse (`0.05..=1.0`) for symmetric multi-window heartbeat.
#[must_use]
pub fn heartbeat_wave_scale(t: f64) -> f64 {
    let u = (t.max(0.0) % 1.35) / 1.35;
    let e1 = (-((u - 0.12) / 0.045).powi(2)).exp();
    let e2 = 0.78 * (-((u - 0.30) / 0.055).powi(2)).exp();
    0.05 + 0.95 * e1.max(e2).powf(1.6)
}

/// Counter-phase sinusoidal crossfade (`0.30..=1.0`) across indexed LED windows.
#[must_use]
pub fn dual_wave_weight(t: f64, window_idx: usize) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let phase = (t.max(0.0) * 1.9) + (window_idx as f64) * PI;
    0.30 + 0.70 * (0.5 + 0.5 * phase.cos())
}

/// Multi-harmonic organic candle flame envelope (`0.0..=1.0`).
#[must_use]
pub fn candle_flame_sample(tw: f64) -> f64 {
    (0.5
        + 0.28 * (tw * 3.7).sin()
        + 0.14 * (tw * 7.9 + 1.1).sin()
        + 0.08 * (tw * 13.3 + 2.4).sin())
    .clamp(0.0, 1.0)
}

/// Resolves cyclical palette endpoints `(idx0, idx1, frac)` for continuous color interpolation.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
pub fn interpolate_phase_index(phase: f64, len: usize) -> (usize, usize, f64) {
    if len <= 1 {
        return (0, 0, 0.0);
    }
    let wrapped = phase.rem_euclid(len as f64);
    let i0 = (wrapped.floor() as usize) % len;
    (i0, (i0 + 1) % len, wrapped - wrapped.floor())
}

/// Computes discrete non-fading step index for sharp holiday/status color cycling.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn step_cycle_index(
    t: f64,
    rate: f64,
    window_idx: usize,
    window_offset: f64,
    len: usize,
) -> usize {
    if len <= 1 {
        return 0;
    }
    let step = (t.max(0.0) * rate).floor().max(0.0) as usize;
    let win_step = window_offset.round().max(0.0) as usize;
    (step + window_idx * win_step) % len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_helpers_stay_bounded_and_monotonic() {
        assert_eq!(gamma_scale_duty(40, 50, 5, 100, 2.0), 10);
        assert_eq!(gamma_scale_duty(60, 80, 5, 100, 2.0), 38);
        assert_eq!(lerp_duty(20, 80, 0.5), 50);
        assert!(breathe_wave_scale(0.0) < breathe_wave_scale(PI / 1.8));
        assert!(heartbeat_wave_scale(0.16) > heartbeat_wave_scale(0.90));
        assert!(dual_wave_weight(0.0, 0) >= 0.99 && dual_wave_weight(0.0, 1) <= 0.31);
        for i in 0..20 {
            let f = candle_flame_sample(f64::from(i) * 0.25);
            assert!((0.0..=1.0).contains(&f));
        }
        assert_eq!(interpolate_phase_index(3.25, 4), (3, 0, 0.25));
        assert_eq!(step_cycle_index(0.5, 2.0, 1, 2.0, 5), 3);
    }

    #[test]
    fn property_sweep_verifies_wave_and_gamma_invariants_over_1200_samples() {
        let mut prev_dim = 0;
        for pct in 5..=100 {
            let d = gamma_scale_duty(100, pct, 5, 100, 2.0);
            assert!((0..=100).contains(&d) && d >= prev_dim);
            prev_dim = d;
        }
        for step in 0..1200 {
            let t = f64::from(step) * 0.037;
            let b = breathe_wave_scale(t);
            let h = heartbeat_wave_scale(t);
            let c = candle_flame_sample(t);
            assert!((0.04..=1.0).contains(&b) && (0.05..=1.0).contains(&h) && (0.0..=1.0).contains(&c));
            let dw0 = dual_wave_weight(t, 0);
            let dw1 = dual_wave_weight(t, 1);
            assert!((0.30..=1.0).contains(&dw0) && (0.30..=1.0).contains(&dw1));
            assert!(((dw0 + dw1) - 1.30).abs() < 1e-9);
            assert_eq!(round_duty(f64::from(step) - 500.0), (step - 500).clamp(0, 100));
        }
    }
}
