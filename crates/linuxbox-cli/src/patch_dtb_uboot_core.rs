#![forbid(unsafe_code)]
//! Pure U-Boot FIT `fdt-1` LED and EPHY pull-down patcher for `RK322x` cold-boot silencing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::dts_parser_core::{
    block_inner, brace_delta, collect_child_paths, ensure_direct_prop_in_block, extract_angle_prop,
    extract_string_prop_exact, find_gpio_leds_block, find_node_phandle, first_prop_indent,
    index_blocks, leading_indent, parse_int_auto, render_missing_board_led_lines,
    resolve_gpio_phandles,
};

use crate::patch_dtb_core::init_dts_blocks;

fn patch_rockchip_pins_in_body(
    block_body: &str,
    net_pins: &BTreeSet<(u64, u64)>,
    pull_down_phandle: Option<u64>,
) -> Option<(String, usize)> {
    let mut search_from = 0usize;
    let (stmt_start, indent, raw_tokens, semi_end) = loop {
        let rel = block_body[search_from..].find("rockchip,pins")?;
        let pos = search_from + rel;
        let line_start = block_body[..pos].rfind('\n').map_or(0, |i| i + 1);
        let prefix = &block_body[line_start..pos];
        if !prefix.trim().is_empty() {
            search_from = pos + "rockchip,pins".len();
            continue;
        }
        let after_name = &block_body[pos + "rockchip,pins".len()..];
        let trimmed_eq = after_name.trim_start();
        if !trimmed_eq.starts_with('=') {
            search_from = pos + "rockchip,pins".len();
            continue;
        }
        let trimmed_lt = trimmed_eq[1..].trim_start();
        if !trimmed_lt.starts_with('<') {
            search_from = pos + "rockchip,pins".len();
            continue;
        }
        let gt_rel = trimmed_lt.find('>')?;
        let after_gt = &trimmed_lt[gt_rel + 1..];
        let after_gt_trim = after_gt.trim_start();
        if !after_gt_trim.starts_with(';') {
            return None;
        }
        let semi_offset = block_body.len() - after_gt_trim.len() + 1;
        break (
            line_start,
            prefix.to_string(),
            trimmed_lt[1..gt_rel].to_string(),
            semi_offset,
        );
    };

    let mut nums = Vec::new();
    for tok in raw_tokens.split_whitespace() {
        nums.push(parse_int_auto(tok)?);
    }
    if nums.is_empty() || !nums.len().is_multiple_of(4) {
        return None;
    }

    let mut changed_tuples = 0usize;
    let (pin_tuples, _) = nums.as_chunks_mut::<4>();
    for chunk in pin_tuples {
        if net_pins.contains(&(chunk[0], chunk[1])) {
            let new_cfg = pull_down_phandle.unwrap_or(chunk[3]);
            if chunk[2] != 0 || chunk[3] != new_cfg {
                chunk[2] = 0;
                chunk[3] = new_cfg;
                changed_tuples += 1;
            }
        }
    }
    if changed_tuples == 0 {
        return None;
    }

    let formatted = nums.iter().map(|n| format!("0x{n:02x}")).collect::<Vec<_>>().join(" ");
    let mut new_body = String::with_capacity(block_body.len() + 16);
    new_body.push_str(&block_body[..stmt_start]);
    let _ = write!(new_body, "{indent}rockchip,pins = <{formatted}>;");
    new_body.push_str(&block_body[semi_end..]);
    Some((new_body, changed_tuples))
}

fn disable_uboot_ethernet(lines: &mut Vec<String>) -> usize {
    let blocks = index_blocks(lines);
    let eth_blk = blocks
        .iter()
        .find(|b| b.name == "ethernet@30200000" || b.name.starts_with("ethernet@"))
        .cloned()
        .or_else(|| {
            blocks.iter().find(|blk| {
                let mut depth = 0isize;
                for ln in block_inner(lines, blk.start, blk.end) {
                    if depth == 0
                        && let Some((_, compat)) = extract_string_prop_exact(ln, "compatible")
                        && (compat.contains("gmac") || compat.contains("dwmac"))
                    {
                        return true;
                    }
                    depth += brace_delta(ln);
                }
                false
            }).cloned()
        });
    if let Some(eb) = eth_blk {
        let indent = format!("{}\t", if eb.indent.is_empty() { "\t" } else { &eb.indent });
        let (_, changed) = ensure_direct_prop_in_block(lines, eb.start, eb.end, "status", "\"disabled\"", &indent);
        if changed {
            return 1;
        }
    }
    0
}

fn silence_and_inject_uboot_leds(
    lines: &mut Vec<String>,
    plan: &Value,
    gpio_phandles: &BTreeMap<String, u64>,
    expected_flags: &BTreeMap<(u64, u64), u64>,
    phy_pins_phandle: Option<u64>,
) -> (usize, usize) {
    let mut blocks = index_blocks(lines);
    if find_gpio_leds_block(lines, &blocks).is_none() && !blocks.is_empty() {
        let root_end = blocks.iter().find(|b| b.path == "/").unwrap_or(&blocks[0]).end;
        lines.splice(
            root_end..root_end,
            [String::new(), "\tleds {".into(), "\t\tcompatible = \"gpio-leds\";".into(), "\t};".into()],
        );
        blocks = index_blocks(lines);
    }

    let (mut existing_leds_silenced, mut leds_injected) = (0usize, 0usize);
    if let Some(leds_path) = find_gpio_leds_block(lines, &blocks).map(|b| b.path.clone()) {
        let child_paths = collect_child_paths(&blocks, &leds_path);
        let (mut existing_pins, mut existing_names) = (BTreeSet::new(), BTreeSet::new());
        for cpath in child_paths.into_iter().rev() {
            blocks = index_blocks(lines);
            let Some(cblk) = blocks.iter().find(|b| b.path == cpath).cloned() else { continue };
            existing_names.insert(cblk.name.clone());
            let fallback_indent = format!("{}\t", if cblk.indent.is_empty() { "\t\t" } else { &cblk.indent });
            let child_indent = first_prop_indent(lines, cblk.start, cblk.end, fallback_indent);
            let mut changed_gpio_pol = false;
            for ln in lines.iter_mut().take(cblk.end).skip(cblk.start + 1) {
                if let Some((indent, toks)) = extract_angle_prop(ln, "gpios")
                    && toks.len() >= 2
                    && let (Some(g_ph), Some(g_line)) = (parse_int_auto(&toks[0]), parse_int_auto(&toks[1]))
                {
                    existing_pins.insert((g_ph, g_line));
                    if toks.len() >= 3
                        && let Some(&want_flag) = expected_flags.get(&(g_ph, g_line))
                        && let Some(cur_flag) = parse_int_auto(&toks[2])
                        && cur_flag != want_flag
                    {
                        *ln = format!("{indent}gpios = <0x{g_ph:02x} 0x{g_line:02x} 0x{want_flag:02x}>;");
                        changed_gpio_pol = true;
                    }
                }
            }
            let (_, ch_state) = ensure_direct_prop_in_block(lines, cblk.start, cblk.end, "default-state", "\"off\"", &child_indent);
            if changed_gpio_pol || ch_state { existing_leds_silenced += 1; }
        }
        blocks = index_blocks(lines);
        if let Some(mut lb) = blocks.iter().find(|b| b.path == leds_path).cloned() {
            let parent_indent = if lb.indent.is_empty() { "\t" } else { &lb.indent };
            let node_indent = format!("{parent_indent}\t");
            let prop_indent = format!("{node_indent}\t");
            if let Some(phy_ph) = phy_pins_phandle {
                let (d1, _) = ensure_direct_prop_in_block(lines, lb.start, lb.end, "pinctrl-names", "\"default\"", &node_indent);
                let _ = ensure_direct_prop_in_block(lines, lb.start, lb.end + d1, "pinctrl-0", &format!("<0x{phy_ph:02x}>"), &node_indent);
                blocks = index_blocks(lines);
                lb = blocks.iter().find(|b| b.path == leds_path).cloned().unwrap_or(lb);
            }
            let (insert_lines, added) = render_missing_board_led_lines(
                plan,
                gpio_phandles,
                &mut existing_pins,
                &mut existing_names,
                &node_indent,
                &prop_indent,
                false,
            );
            leds_injected = added;
            if !insert_lines.is_empty() {
                let _ = leading_indent("");
                lines.splice(lb.end..lb.end, insert_lines);
            }
        }
    }
    (existing_leds_silenced, leds_injected)
}

/// Silences EPHY pull-down pins and injects `default-state = "off"` LEDs in U-Boot FIT `fdt-1`.
pub fn patch_uboot_fit_leds_dts(dts_text: &str, plan: &Value) -> (String, Value) {
    let (mut lines, had_trailing_nl, mut blocks) = init_dts_blocks(dts_text);

    let gpio_phandles = resolve_gpio_phandles(&lines, &blocks);
    let mut net_pins = BTreeSet::new();
    let mut expected_flags = BTreeMap::new();
    for led in plan.pointer("/board/leds").and_then(Value::as_array).into_iter().flatten() {
        let role = led.get("role").and_then(Value::as_str).unwrap_or("").trim();
        let window = led.get("window").and_then(Value::as_str).unwrap_or("").trim();
        let chip = led.get("chip").and_then(Value::as_str).unwrap_or("").trim();
        let line_num = led.get("line").and_then(Value::as_u64).unwrap_or(0);
        let flag = u64::from(led.get("active_low").and_then(Value::as_bool).unwrap_or(false));
        if let Some(&ph) = gpio_phandles.get(chip) {
            expected_flags.insert((ph, line_num), flag);
        }
        if (window == "net" || role.starts_with("net"))
            && let Some(bank_str) = chip.strip_prefix("gpiochip")
            && let Ok(bank) = bank_str.parse::<u64>()
        {
            net_pins.insert((bank, line_num));
        }
    }

    let pull_down_phandle = find_node_phandle(
        &lines,
        blocks.iter().find(|b| b.name == "pcfg-pull-down" || b.path.ends_with("/pcfg-pull-down")),
    );
    let phy_pins_blk = blocks
        .iter()
        .find(|b| b.name == "phy-pins" || b.path.ends_with("/phy-pins"))
        .cloned();
    let phy_pins_phandle = find_node_phandle(&lines, phy_pins_blk.as_ref());

    let mut phy_pins_patched = 0usize;
    if let Some(ppb) = phy_pins_blk
        && !net_pins.is_empty()
        && ppb.start + 1 < ppb.end
    {
        let body = block_inner(&lines, ppb.start, ppb.end).join("\n");
        if let Some((new_body, changed)) = patch_rockchip_pins_in_body(&body, &net_pins, pull_down_phandle) {
            phy_pins_patched = changed;
            lines.splice(ppb.start + 1..ppb.end, new_body.lines().map(String::from));
            blocks = index_blocks(&lines);
        }
    }

    if let Some(phy_ph) = phy_pins_phandle
        && let Some(pc) = blocks.iter().find(|b| b.path == "/pinctrl" || b.name == "pinctrl")
    {
        let mut depth = 0isize;
        for line in lines.iter_mut().take(pc.end).skip(pc.start + 1) {
            if depth == 0 && let Some((indent, toks)) = extract_angle_prop(line, "pinctrl-0") {
                let cells: Vec<u64> = toks.iter().filter_map(|t| parse_int_auto(t)).collect();
                if cells.len() == toks.len() && !cells.is_empty() && !cells.contains(&phy_ph) {
                    let mut next = cells;
                    next.push(phy_ph);
                    let fmt = next.iter().map(|c| format!("0x{c:02x}")).collect::<Vec<_>>().join(" ");
                    *line = format!("{indent}pinctrl-0 = <{fmt}>;");
                }
                break;
            }
            depth += brace_delta(line);
        }
    }

    let ethernet_disabled = disable_uboot_ethernet(&mut lines);
    let (existing_leds_silenced, leds_injected) = silence_and_inject_uboot_leds(
        &mut lines,
        plan,
        &gpio_phandles,
        &expected_flags,
        phy_pins_phandle,
    );

    let suffix = if had_trailing_nl || !lines.is_empty() { "\n" } else { "" };
    let out = format!("{}{suffix}", lines.join("\n"));
    let stats = json!({
        "phy_pins_patched": phy_pins_patched,
        "ethernet_disabled": ethernet_disabled,
        "existing_leds_silenced": existing_leds_silenced,
        "leds_injected": leds_injected,
        "gpio_phandles": gpio_phandles,
    });
    (out, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UBOOT_DTS_FIXTURE: &str = "\
/dts-v1/;

/ {
\taliases {
\t\tgpio0 = \"/pinctrl/gpio@11110000\";
\t\tgpio2 = \"/pinctrl/gpio@11130000\";
\t\tgpio3 = \"/pinctrl/gpio@11140000\";
\t};
\tethernet@30200000 {
\t\tcompatible = \"rockchip,rk3228-gmac\";
\t\tpinctrl-0 = <0x48>;
\t\tstatus = \"okay\";
\t};
\tpinctrl {
\t\tpinctrl-0 = <0x49>;
\t\tpcfg-pull-down {
\t\t\tphandle = <0x4c>;
\t\t};
\t\tgmac {
\t\t\tphy-pins {
\t\t\t\trockchip,pins = <0x02 0x0e 0x02 0x4b 0x02 0x08 0x02 0x4b>;
\t\t\t\tphandle = <0x48>;
\t\t\t};
\t\t};
\t\tgpio@11110000 {
\t\t\tphandle = <0x81>;
\t\t};
\t\tgpio@11130000 {
\t\t\tphandle = <0x83>;
\t\t};
\t\tgpio@11140000 {
\t\t\tphandle = <0x84>;
\t\t};
\t};
\tleds {
\t\tcompatible = \"gpio-leds\";
\t\tmain {
\t\t\tgpios = <0x84 0x15 0x01>;
\t\t\tdefault-state = \"on\";
\t\t};
\t};
};
";

    #[test]
    fn patches_uboot_fit_ephy_and_is_idempotent() {
        let plan = json!({
            "board": {
                "leds": [
                    {"role": "power_ok", "window": "power", "label": "btv:green:power", "chip": "gpiochip3", "line": 21, "active_low": false},
                    {"role": "power_standby", "window": "power", "label": "btv:red:standby", "chip": "gpiochip0", "line": 1, "active_low": false},
                    {"role": "net_link", "window": "net", "label": "btv:green:net", "chip": "gpiochip2", "line": 8, "active_low": false},
                    {"role": "net_err", "window": "net", "label": "btv:red:net", "chip": "gpiochip2", "line": 14, "active_low": false},
                ]
            }
        });
        let (patched, stats) = patch_uboot_fit_leds_dts(UBOOT_DTS_FIXTURE, &plan);
        assert_eq!(stats["phy_pins_patched"], 2);
        assert_eq!(stats["ethernet_disabled"], 1);
        assert_eq!(stats["existing_leds_silenced"], 1);
        assert_eq!(stats["leds_injected"], 3);
        assert!(patched.contains("rockchip,pins = <0x02 0x0e 0x00 0x4c 0x02 0x08 0x00 0x4c>;"));
        assert!(patched.contains("pinctrl-0 = <0x49 0x48>;"));
        assert!(patched.contains("gpios = <0x84 0x15 0x00>;"));
        assert!(patched.contains("status = \"disabled\";"));
        let (patched_2, stats_2) = patch_uboot_fit_leds_dts(&patched, &plan);
        assert_eq!(patched_2, patched);
        assert_eq!(stats_2["phy_pins_patched"], 0);
        assert_eq!(stats_2["ethernet_disabled"], 0);
        assert_eq!(stats_2["existing_leds_silenced"], 0);
        assert_eq!(stats_2["leds_injected"], 0);
    }
}
