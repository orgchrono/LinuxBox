use std::fmt::Write as _;

use linuxbox_schema::{LedGroup, LedPinDrive, LedStatePreset};

pub(crate) fn merge_scoped_led_states(
    existing: &[LedStatePreset],
    incoming: &[LedStatePreset],
    target_group: LedGroup,
) -> Vec<LedStatePreset> {
    let mut merged: Vec<LedStatePreset> = existing
        .iter()
        .filter(|st| st.group != target_group && st.group != LedGroup::All)
        .cloned()
        .collect();

    for st in incoming {
        if st.group == target_group {
            merged.push(st.clone());
        }
    }

    let find_off = |grp: LedGroup, off_name: &str| {
        merged.iter().find(|st| st.group == grp && (st.name == off_name || st.color == "off")).map(|st| st.pins.clone())
    };
    let power_off_pins = find_off(LedGroup::Power, "power_off");
    let net_off_pins = find_off(LedGroup::Net, "net_off");
    let ir_off_pins = find_off(LedGroup::Ir, "ir_off");

    if let (Some(p_pins), Some(n_pins)) = (power_off_pins, net_off_pins) {
        let mut combined: Vec<LedPinDrive> = Vec::new();
        let upsert = |dst: &mut Vec<LedPinDrive>, src: &LedPinDrive| {
            if let Some(pos) = dst
                .iter()
                .position(|x| x.chip == src.chip && x.line == src.line)
            {
                dst[pos] = src.clone();
            } else {
                dst.push(src.clone());
            }
        };
        let ordered_sources: &[&[LedPinDrive]] = match target_group {
            LedGroup::Power => &[&n_pins, ir_off_pins.as_deref().unwrap_or(&[]), &p_pins],
            LedGroup::Ir => &[&p_pins, &n_pins, ir_off_pins.as_deref().unwrap_or(&[])],
            _ => &[&p_pins, ir_off_pins.as_deref().unwrap_or(&[]), &n_pins],
        };
        for group_pins in ordered_sources {
            for p in *group_pins {
                upsert(&mut combined, p);
            }
        }
        merged.push(LedStatePreset {
            name: "off".into(),
            group: LedGroup::All,
            color: "all_off".into(),
            description: "Turns off all LEDs (Power, Net, and IR)".into(),
            pins: combined,
        });
    } else if let Some(explicit_off) = incoming
        .iter()
        .find(|st| st.group == LedGroup::All && st.name == "off")
        .or_else(|| {
            existing
                .iter()
                .find(|st| st.group == LedGroup::All && st.name == "off")
        })
    {
        merged.push(explicit_off.clone());
    }

    for st in incoming {
        if st.group == LedGroup::All && st.name != "off" {
            merged.push(st.clone());
        }
    }
    for st in existing {
        if st.group == LedGroup::All
            && st.name != "off"
            && !merged.iter().any(|m| m.name == st.name)
        {
            merged.push(st.clone());
        }
    }

    merged.sort_by_key(|st| match st.group {
        LedGroup::Power => 0u8,
        LedGroup::Net => 1u8,
        LedGroup::Ir => 2u8,
        LedGroup::All => 3u8,
    });
    merged
}

fn escape_toml_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub(crate) fn format_led_states_toml(states: &[LedStatePreset]) -> String {
    let mut out = String::new();
    for (idx, st) in states.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let color = if st.color.is_empty() {
            st.name.as_str()
        } else {
            st.color.as_str()
        };
        let _ = writeln!(out, "[[led_states]]");
        let _ = writeln!(out, "name = \"{}\"", escape_toml_str(&st.name));
        let _ = writeln!(out, "group = \"{}\"", st.group.as_str());
        let _ = writeln!(out, "color = \"{}\"", escape_toml_str(color));
        if !st.description.is_empty() {
            let _ = writeln!(out, "description = \"{}\"", escape_toml_str(&st.description));
        }
        let _ = writeln!(out, "pins = [");
        for p in &st.pins {
            if let Some(duty) = p.duty {
                let _ = writeln!(
                    out,
                    "  {{ chip = \"{}\", line = {}, state = \"{}\", duty = {} }},",
                    escape_toml_str(&p.chip),
                    p.line,
                    p.state.as_str(),
                    duty
                );
            } else {
                let _ = writeln!(
                    out,
                    "  {{ chip = \"{}\", line = {}, state = \"{}\" }},",
                    escape_toml_str(&p.chip),
                    p.line,
                    p.state.as_str()
                );
            }
        }
        let _ = writeln!(out, "]");
    }
    out
}
