//! Canonical LED preset synthesis and tri-state combination enumeration.

use std::collections::BTreeMap;

use linuxbox_schema::{LedGroup, LedPinDrive, LedStatePreset, PinDriveState};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct CameraSampleDiagnostic {
    pub group: String,
    pub pins: String,
    pub hue_deg: f32,
    pub sat: f32,
    pub energy: f32,
    pub peak_delta: f32,
    pub classified: String,
}

type PinCanonKey = (String, u32, u8, u8);

fn recipe_sort_key(pins: &[LedPinDrive]) -> (usize, isize, Vec<PinCanonKey>) {
    let hiz = pins.iter().filter(|p| p.state == PinDriveState::Hiz).count();
    let active_count = pins.len().cast_signed() - hiz.cast_signed();
    let mut canon: Vec<PinCanonKey> = pins
        .iter()
        .map(|p| {
            let st_ord = match p.state {
                PinDriveState::High => 0,
                PinDriveState::Low => 1,
                PinDriveState::Hiz => 2,
            };
            (p.chip.clone(), p.line, st_ord, p.duty.unwrap_or(100))
        })
        .collect();
    canon.sort();
    (hiz, -active_count, canon)
}

fn color_rank(color: &str) -> (u8, usize, &str) {
    const ORDER: &[&str] = &[
        "green", "green_weak", "lime", "yellow", "orange", "amber", "blue", "red_weak",
        "red_strong", "off", "all_off",
    ];
    let norm = if color == "all_off" { "off" } else { color };
    match ORDER.iter().position(|c| *c == norm) {
        Some(idx) => (0, idx, norm),
        None => (1, 999, norm),
    }
}

#[must_use]
pub fn synthesize_presets_from_vision(
    observations: &[(LedGroup, String, Vec<LedPinDrive>)],
    emit_all_off: bool,
) -> Vec<LedStatePreset> {
    let mut grouped: BTreeMap<(u8, String), Vec<Vec<LedPinDrive>>> = BTreeMap::new();
    for (grp, clr, pins) in observations {
        let clr_norm = clr.trim().to_ascii_lowercase();
        if clr_norm.is_empty() || pins.is_empty() {
            continue;
        }
        let grp_ord = match grp {
            LedGroup::Power => 0,
            LedGroup::Net => 1,
            LedGroup::All => 2,
        };
        grouped.entry((grp_ord, clr_norm)).or_default().push(pins.clone());
    }

    let mut entries: Vec<_> = grouped.into_iter().collect();
    entries.sort_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| color_rank(&a.0.1).cmp(&color_rank(&b.0.1))));

    let mut out = Vec::new();
    let mut power_off_pins: Option<Vec<LedPinDrive>> = None;
    let mut net_off_pins: Option<Vec<LedPinDrive>> = None;

    for ((grp_ord, clr), mut recipes) in entries {
        recipes.sort_by_key(|p| recipe_sort_key(p));
        let best = recipes.into_iter().next().unwrap_or_default();
        if best.is_empty() {
            continue;
        }
        match grp_ord {
            0 => {
                let name = if clr == "off" {
                    power_off_pins = Some(best.clone());
                    "power_off".to_string()
                } else {
                    clr.clone()
                };
                out.push(LedStatePreset {
                    name,
                    group: LedGroup::Power,
                    color: clr.clone(),
                    description: format!("State '{clr}' detected via camera in Power window"),
                    pins: best,
                });
            }
            1 => {
                let name = if clr.starts_with("net_") { clr.clone() } else { format!("net_{clr}") };
                let pure_color = clr.strip_prefix("net_").unwrap_or(&clr).to_string();
                if pure_color == "off" {
                    net_off_pins = Some(best.clone());
                }
                out.push(LedStatePreset {
                    name,
                    group: LedGroup::Net,
                    color: pure_color.clone(),
                    description: format!("State '{pure_color}' detected via camera in Net window"),
                    pins: best,
                });
            }
            _ => {
                out.push(LedStatePreset {
                    name: if clr == "off" || clr == "all_off" { "off".to_string() } else { clr.clone() },
                    group: LedGroup::All,
                    color: if clr == "off" { "all_off".to_string() } else { clr },
                    description: "Global state detected via camera".to_string(),
                    pins: best,
                });
            }
        }
    }

    if emit_all_off && !out.iter().any(|s| s.group == LedGroup::All && s.name == "off") {
        let mut combined = Vec::new();
        for src in power_off_pins.into_iter().flatten().chain(net_off_pins.into_iter().flatten()) {
            if let Some(pos) = combined
                .iter()
                .position(|x: &LedPinDrive| x.chip == src.chip && x.line == src.line)
            {
                combined[pos] = src;
            } else {
                combined.push(src);
            }
        }
        if !combined.is_empty() {
            out.push(LedStatePreset {
                name: "off".to_string(),
                group: LedGroup::All,
                color: "all_off".to_string(),
                description: "Turn off all LEDs (Power and Net)".to_string(),
                pins: combined,
            });
        }
    }

    out
}

pub fn format_pins_short(pins: &[LedPinDrive]) -> String {
    pins.iter()
        .map(|p| format!("{}:{}={}", p.chip, p.line, p.state.as_str()))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn generate_tristate_combos(pins: &[(String, u32)], allow_hiz: bool) -> Vec<Vec<LedPinDrive>> {
    let states: &[PinDriveState] = if allow_hiz {
        &[PinDriveState::High, PinDriveState::Low, PinDriveState::Hiz]
    } else {
        &[PinDriveState::High, PinDriveState::Low]
    };
    let mut combos = vec![Vec::with_capacity(pins.len())];
    for (chip, line) in pins {
        let mut next = Vec::with_capacity(combos.len() * states.len());
        for prefix in &combos {
            for &st in states {
                let mut row = prefix.clone();
                row.push(LedPinDrive {
                    chip: chip.clone(),
                    line: *line,
                    state: st,
                    duty: None,
                });
                next.push(row);
            }
        }
        combos = next;
    }
    combos
}
