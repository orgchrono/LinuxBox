//! Camera-assisted LED pin discovery and tri-state matrix calibration.

mod gpio_rpc;
mod http_cam;
mod vision_roi;
mod vision_synth;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use image::RgbImage;
use linuxbox_schema::{LedGroup, LedPinDrive, LedRole, PinDriveState};
use serde_json::{Value, json};

use crate::context::AppContext;
use gpio_rpc::GpioRpcClient;
use vision_synth::{format_pins_short, generate_tristate_combos};

pub use http_cam::fetch_camera_frame;
pub use vision_roi::{
    LedRoi, RoiSample, classify_matrix_samples, compute_dark_reference, compute_delta_map,
    detect_hotspot_roi, downscale_rgb, measure_roi_color, rgb_to_hsv,
};
pub use vision_synth::{CameraSampleDiagnostic, synthesize_presets_from_vision};

#[derive(Debug, Clone)]
pub struct CameraCalibOptions {
    pub host: String,
    pub window: String,
    pub explicit_pins: Option<Vec<(String, u32)>>,
    pub all_free: bool,
    pub camera_url: String,
    pub settle_ms: u64,
}

struct RoiCluster {
    cx: f32,
    cy: f32,
    pins: Vec<(String, u32)>,
}

fn assign_windows_to_clusters(
    ctx: &AppContext,
    clusters: Vec<RoiCluster>,
    target_window: &str,
) -> Vec<(LedGroup, Vec<(String, u32)>)> {
    if clusters.is_empty() {
        return Vec::new();
    }
    if matches!(target_window, "net" | "power" | "ir") {
        let grp = match target_window {
            "net" => LedGroup::Net,
            "ir" => LedGroup::Ir,
            _ => LedGroup::Power,
        };
        let all_pins = clusters.into_iter().max_by_key(|c| c.pins.len()).map_or_default(|c| c.pins);
        return vec![(grp, all_pins)];
    }

    let role_anchors = |match_ir: bool, match_net: bool| -> HashSet<(&str, u32)> {
        ctx.board
            .leds
            .iter()
            .filter(|l| match (match_ir, match_net) {
                (true, _) => l.role == LedRole::IrLed,
                (false, false) => matches!(l.role, LedRole::PowerOk | LedRole::PowerStandby),
                (false, true) => matches!(l.role, LedRole::NetLink | LedRole::NetErr),
            })
            .map(|l| (l.chip.as_str(), l.line))
            .collect()
    };
    let power_anchors = role_anchors(false, false);
    let net_anchors = role_anchors(false, true);
    let ir_anchors = role_anchors(true, false);

    if clusters.len() == 1 {
        let c = clusters.into_iter().next().unwrap();
        let has_net = c.pins.iter().any(|(ch, ln)| net_anchors.contains(&(ch.as_str(), *ln)));
        let has_ir = c.pins.iter().any(|(ch, ln)| ir_anchors.contains(&(ch.as_str(), *ln)));
        let grp = if has_net { LedGroup::Net } else if has_ir { LedGroup::Ir } else { LedGroup::Power };
        return vec![(grp, c.pins)];
    }

    let mut assigned = Vec::new();
    let mut used_groups = HashSet::new();
    let mut remaining = Vec::new();
    for c in clusters {
        let p_hits = c.pins.iter().filter(|(ch, ln)| power_anchors.contains(&(ch.as_str(), *ln))).count();
        let n_hits = c.pins.iter().filter(|(ch, ln)| net_anchors.contains(&(ch.as_str(), *ln))).count();
        let i_hits = c.pins.iter().filter(|(ch, ln)| ir_anchors.contains(&(ch.as_str(), *ln))).count();
        if i_hits > p_hits && i_hits > n_hits && used_groups.insert(LedGroup::Ir) {
            assigned.push((LedGroup::Ir, c.pins));
        } else if p_hits > n_hits && used_groups.insert(LedGroup::Power) {
            assigned.push((LedGroup::Power, c.pins));
        } else if n_hits > p_hits && used_groups.insert(LedGroup::Net) {
            assigned.push((LedGroup::Net, c.pins));
        } else {
            remaining.push(c);
        }
    }

    remaining.sort_by(|a, b| a.cx.total_cmp(&b.cx));
    for c in remaining {
        let grp = if used_groups.insert(LedGroup::Power) {
            LedGroup::Power
        } else if used_groups.insert(LedGroup::Net) {
            LedGroup::Net
        } else if used_groups.insert(LedGroup::Ir) {
            LedGroup::Ir
        } else {
            continue;
        };
        assigned.push((grp, c.pins));
    }
    assigned
}

type WindowPinGroups = Vec<(LedGroup, Vec<(String, u32)>)>;
type CapturedSampleSet = (Vec<(LedGroup, String, Vec<LedPinDrive>)>, Vec<CameraSampleDiagnostic>);

struct VisionRunEnv<'a> {
    win_norm: &'a str,
    min_peak: f32,
    cam_timeout: Duration,
    settle: Duration,
    log: &'a mut String,
    quiet: bool,
}

impl VisionRunEnv<'_> {
    fn emit(&mut self, msg: &str) {
        let _ = writeln!(self.log, "{msg}");
        if !self.quiet {
            println!("{msg}");
        }
    }
}

fn discover_window_pin_groups(
    ctx: &AppContext,
    opts: &CameraCalibOptions,
    rpc: &mut GpioRpcClient,
    env: &mut VisionRunEnv<'_>,
    img_w: u32,
    base_frame: &RgbImage,
) -> Result<WindowPinGroups> {
    if let Some(ref pins) = opts.explicit_pins
        && matches!(env.win_norm, "power" | "net" | "ir")
    {
        let grp = match env.win_norm {
            "net" => LedGroup::Net,
            "ir" => LedGroup::Ir,
            _ => LedGroup::Power,
        };
        let lbl = pins.iter().map(|(c, l)| format!("{c}:{l}")).collect::<Vec<_>>().join(", ");
        env.emit(&format!("[discovery] Using explicit pins ({lbl}) directly in {} matrix", env.win_norm));
        return Ok(vec![(grp, pins.clone())]);
    }
    let candidates: Vec<(String, u32, String)> = if let Some(ref pins) = opts.explicit_pins {
        pins.iter().map(|(c, l)| (c.clone(), *l, "explicit".to_string())).collect()
    } else {
        let probed = rpc.probe_electrical(opts.all_free)?;
        env.emit(&format!("[electrical] {} candidates sorted by load/pull", probed.len()));
        probed
            .into_iter()
            .map(|p| {
                (
                    p.chip,
                    p.line,
                    format!("{} (prio={}, elec={}, rk={})", p.signature, p.priority_score, p.electrical_score, p.rk),
                )
            })
            .collect()
    };

    let mut clusters: Vec<RoiCluster> = Vec::new();
    let img_w_f = f32::from(u16::try_from(img_w).unwrap_or(320));
    let cluster_dist = (img_w_f * 0.08).max(10.0);
    let cluster_dist_sq = cluster_dist * cluster_dist;

    for (chip, line, note) in &candidates {
        let mut probe_frames = vec![base_frame.clone()];
        for st in [PinDriveState::High, PinDriveState::Low, PinDriveState::Hiz] {
            rpc.set_pins(&[LedPinDrive { chip: chip.clone(), line: *line, state: st, duty: None }], true)?;
            thread::sleep(env.settle);
            probe_frames.push(downscale_rgb(&fetch_camera_frame(&opts.camera_url, env.cam_timeout)?, 320));
        }
        rpc.release_all()?;
        let refs: Vec<&RgbImage> = probe_frames.iter().collect();
        let (dmap, dw, dh) = compute_delta_map(&refs)?;
        if let Some(roi) = detect_hotspot_roi(&dmap, dw, dh, env.min_peak) {
            env.emit(&format!("  [HIT] {chip}:{line} -> ROI ({:.1}, {:.1}) delta={:.1} | {note}", roi.cx, roi.cy, roi.peak_delta));
            if let Some(existing) = clusters.iter_mut().find(|c| {
                let dx = c.cx - roi.cx;
                let dy = c.cy - roi.cy;
                dx * dx + dy * dy <= cluster_dist_sq
            }) {
                existing.pins.push((chip.clone(), *line));
            } else {
                clusters.push(RoiCluster { cx: roi.cx, cy: roi.cy, pins: vec![(chip.clone(), *line)] });
            }
        }
    }
    Ok(assign_windows_to_clusters(ctx, clusters, env.win_norm))
}

fn capture_window_samples(
    opts: &CameraCalibOptions,
    rpc: &mut GpioRpcClient,
    window_pin_groups: &[(LedGroup, Vec<(String, u32)>)],
    env: &mut VisionRunEnv<'_>,
) -> Result<CapturedSampleSet> {
    let mut raw_obs: Vec<(LedGroup, String, Vec<LedPinDrive>)> = Vec::new();
    let mut diagnostics: Vec<CameraSampleDiagnostic> = Vec::new();
    for (grp, grp_pins) in window_pin_groups {
        if grp_pins.is_empty() {
            continue;
        }
        let combos = generate_tristate_combos(grp_pins, grp_pins.len() <= 3);
        let grp_name = grp.as_str();
        env.emit(&format!(
            "\n--- Optical Matrix [{}] ({} combinations across {} pin(s)) ---",
            grp_name.to_ascii_uppercase(),
            combos.len(),
            grp_pins.len()
        ));
        let mut frames = Vec::with_capacity(combos.len());
        for combo in &combos {
            rpc.set_pins(combo, false)?;
            thread::sleep(env.settle);
            frames.push(downscale_rgb(&fetch_camera_frame(&opts.camera_url, env.cam_timeout)?, 320));
        }
        let refs: Vec<&RgbImage> = frames.iter().collect();
        let dark_ref = compute_dark_reference(&refs)?;
        let (dmap, dw, dh) = compute_delta_map(&refs)?;
        let roi = detect_hotspot_roi(&dmap, dw, dh, env.min_peak)
            .with_context(|| format!("Window '{grp_name}' showed insufficient luminance delta above {:.1}", env.min_peak))?;
        env.emit(&format!("  Locked ROI ({:.1}, {:.1}) radius={:.1}px (peak_delta={:.1})", roi.cx, roi.cy, roi.radius, roi.peak_delta));
        let samples: Vec<RoiSample> = frames.iter().map(|f| measure_roi_color(f, &dark_ref, &roi)).collect();
        let labels = classify_matrix_samples(&samples);
        for ((combo, sample), label) in combos.iter().zip(samples.iter()).zip(labels.iter()) {
            let pin_str = format_pins_short(combo);
            env.emit(&format!(
                "  [{pin_str:28}] H={:5.1} S={:.2} E={:5.1} P={:5.1} => {label}",
                sample.hue_deg, sample.sat, sample.energy, sample.peak_delta
            ));
            diagnostics.push(CameraSampleDiagnostic {
                group: grp_name.to_string(),
                pins: pin_str,
                hue_deg: sample.hue_deg,
                sat: sample.sat,
                energy: sample.energy,
                peak_delta: sample.peak_delta,
                classified: label.clone(),
            });
            raw_obs.push((*grp, label.clone(), combo.clone()));
        }
    }
    Ok((raw_obs, diagnostics))
}

/// Runs closed-loop optical LED pin discovery and tri-state matrix synthesis via camera HTTP stream.
///
/// # Errors
/// Returns an error if camera frames fail, no LED ROI reacts to probing, or GPIO RPC fails.
pub fn run_camera_calibration(
    ctx: &AppContext,
    opts: &CameraCalibOptions,
    quiet: bool,
) -> Result<(Value, String)> {
    let mut log = String::new();
    let win_norm = opts.window.trim().to_ascii_lowercase();
    if !matches!(win_norm.as_str(), "all" | "power" | "net") {
        bail!("Invalid calibration window '{}'", opts.window);
    }

    let cam_timeout = Duration::from_secs(6);
    let settle = Duration::from_millis(opts.settle_ms.clamp(120, 3000));

    let msg_hdr = format!(
        "=== LINUXBOX LED VISION AUTO-CALIBRATE v1.0.0 (window={}, camera={}) ===",
        win_norm,
        opts.camera_url
    );
    let _ = writeln!(log, "{msg_hdr}");
    if !quiet { println!("{msg_hdr}"); }

    let f0 = downscale_rgb(&fetch_camera_frame(&opts.camera_url, cam_timeout)?, 320);
    thread::sleep(Duration::from_millis(120));
    let f1 = downscale_rgb(&fetch_camera_frame(&opts.camera_url, cam_timeout)?, 320);
    let (noise_map, img_w, img_h) = compute_delta_map(&[&f0, &f1])?;
    let base_noise = noise_map.iter().copied().fold(0.0f32, f32::max);
    let min_peak = (base_noise * 2.5).clamp(24.0, 95.0);
    let msg_cam = format!(
        "[camera] Frame {img_w}x{img_h} OK | baseline noise={base_noise:.1} | delta threshold={min_peak:.1}"
    );
    let _ = writeln!(log, "{msg_cam}");
    if !quiet { println!("{msg_cam}"); }

    let mut rpc = GpioRpcClient::connect(&opts.host, &ctx.config.device)?;
    rpc.release_all()?;
    thread::sleep(settle);
    let base_frame = downscale_rgb(&fetch_camera_frame(&opts.camera_url, cam_timeout)?, 320);

    let (raw_obs, diagnostics) = {
        let mut env = VisionRunEnv {
            win_norm: &win_norm,
            min_peak,
            cam_timeout,
            settle,
            log: &mut log,
            quiet,
        };
        let window_pin_groups = discover_window_pin_groups(ctx, opts, &mut rpc, &mut env, img_w, &base_frame)?;
        if window_pin_groups.is_empty() {
            rpc.close();
            bail!("No LED changed the camera image. Verify framing, brightness, and Box power.");
        }
        capture_window_samples(opts, &mut rpc, &window_pin_groups, &mut env)?
    };

    rpc.close();

    let synthesized = synthesize_presets_from_vision(&raw_obs, win_norm == "all");
    if synthesized.is_empty() {
        bail!("No valid states synthesized from optical capture.");
    }

    let msg_s = format!("\n--- Synthesized states ({}) ---", synthesized.len());
    let _ = writeln!(log, "{msg_s}");
    if !quiet { println!("{msg_s}"); }
    for st in &synthesized {
        let msg = format!("  [{}] {} (color={}) -> {}", st.group.as_str(), st.name, st.color, format_pins_short(&st.pins));
        let _ = writeln!(log, "{msg}");
        if !quiet { println!("{msg}"); }
    }

    let payload = json!({
        "version": "0.9.0",
        "target_window": win_norm,
        "camera_url": opts.camera_url,
        "camera_diagnostics": diagnostics,
        "synthesized_states": synthesized,
    });
    Ok((payload, log))
}

#[cfg(test)]
mod tests;
