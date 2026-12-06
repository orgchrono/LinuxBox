//! RGB/HSV frame delta analysis, LED hotspot ROI tracking, and color classification.

use anyhow::{Context, Result, bail};
use image::RgbImage;

#[derive(Debug, Clone, PartialEq)]
pub struct LedRoi {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub peak_delta: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoiSample {
    pub energy: f32,
    pub peak_delta: f32,
    pub hue_deg: f32,
    pub sat: f32,
    pub dr_mean: f32,
    pub dg_mean: f32,
    pub db_mean: f32,
}

#[must_use]
pub fn downscale_rgb(img: &RgbImage, max_width: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || w <= max_width {
        return img.clone();
    }
    let new_w = max_width.max(1);
    let new_h = u32::try_from(((u64::from(h) * u64::from(new_w)) / u64::from(w)).max(1)).unwrap_or(1);
    let mut out = RgbImage::new(new_w, new_h);
    for y in 0..new_h {
        let sy = u32::try_from(((u64::from(y) * u64::from(h)) / u64::from(new_h)).min(u64::from(h - 1)))
            .unwrap_or(h - 1);
        for x in 0..new_w {
            let sx = u32::try_from(((u64::from(x) * u64::from(w)) / u64::from(new_w)).min(u64::from(w - 1)))
                .unwrap_or(w - 1);
            out.put_pixel(x, y, *img.get_pixel(sx, sy));
        }
    }
    out
}

#[must_use]
pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let rf = r.clamp(0.0, 255.0) / 255.0;
    let gf = g.clamp(0.0, 255.0) / 255.0;
    let bf = b.clamp(0.0, 255.0) / 255.0;
    let max_c = rf.max(gf).max(bf);
    let min_c = rf.min(gf).min(bf);
    let delta = max_c - min_c;

    let hue = if delta <= 1e-6 {
        0.0
    } else if (max_c - rf).abs() <= 1e-6 {
        60.0 * (((gf - bf) / delta).rem_euclid(6.0))
    } else if (max_c - gf).abs() <= 1e-6 {
        60.0 * (((bf - rf) / delta) + 2.0)
    } else {
        60.0 * (((rf - gf) / delta) + 4.0)
    };
    let sat = if max_c <= 1e-6 { 0.0 } else { delta / max_c };
    (hue.rem_euclid(360.0), sat, max_c)
}

/// Computes the per-pixel minimum RGB frame across multiple dark/baseline exposures.
///
/// # Errors
/// Returns an error if `frames` is empty or image dimensions differ.
pub fn compute_dark_reference(frames: &[&RgbImage]) -> Result<RgbImage> {
    let first = frames.first().context("compute_dark_reference requires >= 1 frame")?;
    let (w, h) = first.dimensions();
    let mut out = (*first).clone();
    for frame in &frames[1..] {
        if frame.dimensions() != (w, h) {
            bail!("Frame dimension mismatch during dark reference calculation");
        }
        for (dst, src) in out.pixels_mut().zip(frame.pixels()) {
            dst[0] = dst[0].min(src[0]);
            dst[1] = dst[1].min(src[1]);
            dst[2] = dst[2].min(src[2]);
        }
    }
    Ok(out)
}

/// Computes per-pixel Euclidean RGB excursion across frames to locate active LEDs.
///
/// # Errors
/// Returns an error if `frames` is empty or image dimensions differ.
pub fn compute_delta_map(frames: &[&RgbImage]) -> Result<(Vec<f32>, u32, u32)> {
    let first = frames.first().context("compute_delta_map requires >= 1 frame")?;
    let (w, h) = first.dimensions();
    let n_pix = (w as usize) * (h as usize);
    let mut min_r = vec![255u8; n_pix];
    let mut min_g = vec![255u8; n_pix];
    let mut min_b = vec![255u8; n_pix];
    let mut max_r = vec![0u8; n_pix];
    let mut max_g = vec![0u8; n_pix];
    let mut max_b = vec![0u8; n_pix];

    for frame in frames {
        if frame.dimensions() != (w, h) {
            bail!("Frame dimension mismatch during delta map calculation");
        }
        for (i, p) in frame.pixels().enumerate() {
            min_r[i] = min_r[i].min(p[0]);
            min_g[i] = min_g[i].min(p[1]);
            min_b[i] = min_b[i].min(p[2]);
            max_r[i] = max_r[i].max(p[0]);
            max_g[i] = max_g[i].max(p[1]);
            max_b[i] = max_b[i].max(p[2]);
        }
    }

    let mut delta = Vec::with_capacity(n_pix);
    for i in 0..n_pix {
        let dr = f32::from(max_r[i] - min_r[i]);
        let dg = f32::from(max_g[i] - min_g[i]);
        let db = f32::from(max_b[i] - min_b[i]);
        delta.push((dr * dr + dg * dg + db * db).sqrt());
    }
    Ok((delta, w, h))
}

#[must_use]
// Bounded camera image dimensions (<=4K) and clamped nonnegative ROI coordinates fit safely in f32/u32.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn detect_hotspot_roi(delta_map: &[f32], w: u32, h: u32, min_peak: f32) -> Option<LedRoi> {
    if w == 0 || h == 0 || delta_map.len() != (w as usize) * (h as usize) {
        return None;
    }
    let (mut best_idx, mut peak_delta) = (0usize, 0.0f32);
    for (idx, &val) in delta_map.iter().enumerate() {
        if val > peak_delta {
            peak_delta = val;
            best_idx = idx;
        }
    }
    if peak_delta < min_peak {
        return None;
    }

    let mx = (best_idx % w as usize) as f32;
    let my = (best_idx / w as usize) as f32;
    let r_win = (w.min(h) as f32 * 0.14).max(12.0);
    let r_win_sq = r_win * r_win;
    let thresh = peak_delta * 0.35;

    let x0 = (mx - r_win).floor().max(0.0) as u32;
    let y0 = (my - r_win).floor().max(0.0) as u32;
    let x1 = (mx + r_win).ceil().min((w - 1) as f32) as u32;
    let y1 = (my + r_win).ceil().min((h - 1) as f32) as u32;

    let mut w_sum = 0.0f32;
    let mut sum_x = 0.0f32;
    let mut sum_y = 0.0f32;
    let mut area = 0.0f32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 - mx;
            let dy = y as f32 - my;
            if dx * dx + dy * dy > r_win_sq {
                continue;
            }
            let d = delta_map[y as usize * w as usize + x as usize];
            if d >= thresh {
                w_sum += d;
                sum_x += x as f32 * d;
                sum_y += y as f32 * d;
                area += 1.0;
            }
        }
    }

    let (cx, cy) = if w_sum > 0.0 { (sum_x / w_sum, sum_y / w_sum) } else { (mx, my) };
    let max_rad = (w.min(h) as f32 * 0.12).max(6.0);
    let radius = ((area / std::f32::consts::PI).sqrt() * 1.8).clamp(6.0, max_rad);
    Some(LedRoi { cx, cy, radius, peak_delta })
}

#[must_use]
// Bounded camera ROI dimensions and clamped pixel window coordinates fit safely in f32/u32.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
pub fn measure_roi_color(frame: &RgbImage, dark_ref: &RgbImage, roi: &LedRoi) -> RoiSample {
    let (w, h) = frame.dimensions();
    let x0 = (roi.cx - roi.radius).floor().max(0.0) as u32;
    let y0 = (roi.cy - roi.radius).floor().max(0.0) as u32;
    let x1 = (roi.cx + roi.radius).ceil().min((w - 1) as f32) as u32;
    let y1 = (roi.cy + roi.radius).ceil().min((h - 1) as f32) as u32;
    let r_sq = roi.radius * roi.radius;

    let mut count = 0.0f32;
    let mut mag_sum = 0.0f32;
    let mut peak_delta = 0.0f32;
    let mut rgb_sum = [0.0f32; 3];
    let (mut cos_sum, mut sin_sum, mut hue_w_sum, mut sat_num) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);

    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 - roi.cx;
            let dy = y as f32 - roi.cy;
            if dx * dx + dy * dy > r_sq {
                continue;
            }
            let p = frame.get_pixel(x, y);
            let d = dark_ref.get_pixel(x, y);
            let dr = (f32::from(p[0]) - f32::from(d[0])).max(0.0);
            let dg = (f32::from(p[1]) - f32::from(d[1])).max(0.0);
            let db = (f32::from(p[2]) - f32::from(d[2])).max(0.0);
            let mag = (dr * dr + dg * dg + db * db).sqrt();

            count += 1.0;
            mag_sum += mag;
            peak_delta = peak_delta.max(mag);
            rgb_sum[0] += dr;
            rgb_sum[1] += dg;
            rgb_sum[2] += db;

            if mag > 4.0 {
                let (hue, sat, _) = rgb_to_hsv(dr, dg, db);
                let is_clipped = p[0] >= 250 && p[1] >= 250 && p[2] >= 250;
                let w_hue = mag * sat * if is_clipped { 0.05 } else { 1.0 };
                let rad = hue.to_radians();
                cos_sum += w_hue * rad.cos();
                sin_sum += w_hue * rad.sin();
                hue_w_sum += w_hue;
                sat_num += mag * sat;
            }
        }
    }

    let denom = count.max(1.0);
    let rgb_mean = [rgb_sum[0] / denom, rgb_sum[1] / denom, rgb_sum[2] / denom];
    let hue_deg = if hue_w_sum > 1e-4 {
        sin_sum.atan2(cos_sum).to_degrees().rem_euclid(360.0)
    } else {
        rgb_to_hsv(rgb_mean[0], rgb_mean[1], rgb_mean[2]).0
    };
    let sat = if mag_sum > 1e-4 { (sat_num / mag_sum).clamp(0.0, 1.0) } else { 0.0 };

    RoiSample {
        energy: mag_sum / denom,
        peak_delta,
        hue_deg,
        sat,
        dr_mean: rgb_mean[0],
        dg_mean: rgb_mean[1],
        db_mean: rgb_mean[2],
    }
}

pub fn classify_matrix_samples(samples: &[RoiSample]) -> Vec<String> {
    if samples.is_empty() {
        return Vec::new();
    }
    let max_energy = samples.iter().map(|s| s.energy).fold(0.0f32, f32::max);
    let off_energy_thresh = 10.0f32.max(max_energy * 0.12);

    let mut base_labels = Vec::with_capacity(samples.len());
    let mut max_red_energy = 0.0f32;
    let mut max_green_energy = 0.0f32;

    for s in samples {
        if s.energy < off_energy_thresh || s.peak_delta < 22.0 {
            base_labels.push("off");
            continue;
        }
        let h = s.hue_deg.rem_euclid(360.0);
        let family = if s.sat < 0.12 {
            if s.dg_mean >= s.dr_mean * 1.15 { "green" } else { "orange" }
        } else if !(18.0..335.0).contains(&h) {
            "red"
        } else if h <= 55.0 {
            "orange"
        } else if h <= 98.0 {
            "lime"
        } else if h <= 192.0 {
            "green"
        } else if h <= 265.0 {
            "blue"
        } else {
            "magenta"
        };

        if family == "red" {
            max_red_energy = max_red_energy.max(s.energy);
        } else if family == "green" {
            max_green_energy = max_green_energy.max(s.energy);
        }
        base_labels.push(family);
    }

    samples
        .iter()
        .zip(base_labels)
        .map(|(s, fam)| match fam {
            "red" => {
                if max_red_energy > 0.0 && s.energy < 0.62 * max_red_energy {
                    "red_weak".to_string()
                } else {
                    "red_strong".to_string()
                }
            }
            "green" => {
                if max_green_energy > 0.0 && s.energy < 0.55 * max_green_energy {
                    "green_weak".to_string()
                } else {
                    "green".to_string()
                }
            }
            other => other.to_string(),
        })
        .collect()
}
