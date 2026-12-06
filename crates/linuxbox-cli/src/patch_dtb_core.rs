#![forbid(unsafe_code)]
//! Pure `RK322x` Linux kernel DTS patcher (enables critical peripherals and silences boot LEDs).

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::dts_parser_core::{
    DtsBlock, block_inner, brace_delta, collect_child_paths, ensure_direct_prop_in_block,
    extract_angle_prop, extract_string_prop_exact, find_gpio_leds_block, first_prop_indent,
    index_blocks, parse_int_auto, render_missing_board_led_lines, resolve_gpio_phandles,
};

fn remove_direct_prop_in_block(
    lines: &mut Vec<String>,
    start: usize,
    end: usize,
    prop_name: &str,
) -> bool {
    let mut depth = 0isize;
    let mut removed = false;
    let mut idx = start + 1;
    let mut cur_end = end;
    while idx < cur_end && idx < lines.len() {
        let delta = brace_delta(&lines[idx]);
        if depth == 0 {
            let trimmed = lines[idx].trim_start();
            if let Some(after) = trimmed.strip_prefix(prop_name) {
                let tail = after.trim_start();
                if tail.starts_with(';') || tail.starts_with('=') {
                    lines.remove(idx);
                    cur_end = cur_end.saturating_sub(1);
                    removed = true;
                    continue;
                }
            }
        }
        depth += delta;
        idx += 1;
    }
    removed
}

pub(crate) fn init_dts_blocks(dts_text: &str) -> (Vec<String>, bool, Vec<DtsBlock>) {
    let norm = dts_text.replace("\r\n", "\n");
    let had_trailing_nl = norm.ends_with('\n');
    let lines: Vec<String> = norm.lines().map(String::from).collect();
    let blocks = index_blocks(&lines);
    (lines, had_trailing_nl, blocks)
}

pub const ENABLE_NODE_TARGETS: &[&str] = &[
    "dwmmc@30020000",
    "mmc@30020000",
    "hdmi@200a0000",
    "hdmi-phy@12030000",
    "phy@12030000",
    "vop@20050000",
    "gpu@20000000",
    "ir@110b0000",
    "ir-receiver",
    "saradc@11060000",
    "adc@11060000",
    "display-subsystem",
    "gpio-leds",
];

fn patch_sdio_wifi_nodes(lines: &mut Vec<String>, plan: &Value) -> usize {
    let Some(wifi) = plan.pointer("/board/wifi") else {
        return 0;
    };
    let max_freq = wifi.get("sdio_max_freq_hz").and_then(Value::as_u64);
    let bus_width = wifi.get("sdio_bus_width").and_then(Value::as_u64);
    let disable_hs = wifi.get("sdio_disable_highspeed").and_then(Value::as_bool).unwrap_or(false);
    let disable_irq = wifi.get("sdio_disable_irq").and_then(Value::as_bool).unwrap_or(false);
    let delay_ms = wifi.get("sdio_pwrseq_delay_ms").and_then(Value::as_u64);
    if max_freq.is_none() && bus_width.is_none() && !disable_hs && !disable_irq && delay_ms.is_none() {
        return 0;
    }

    let mut edits = 0usize;
    let blocks = index_blocks(lines);
    if let Some(mmc_path) = blocks
        .iter()
        .find(|b| matches!(b.name.as_str(), "mmc@30010000" | "dwmmc@30010000"))
        .map(|b| b.path.clone())
    {
        if let Some(hz) = max_freq
            && let Some(blk) = index_blocks(lines).into_iter().find(|b| b.path == mmc_path)
        {
            let ind = first_prop_indent(lines, blk.start, blk.end, format!("{}\t", blk.indent));
            if ensure_direct_prop_in_block(lines, blk.start, blk.end, "max-frequency", &format!("<0x{hz:x}>"), &ind).1 {
                edits += 1;
            }
        }
        if let Some(bw) = bus_width
            && let Some(blk) = index_blocks(lines).into_iter().find(|b| b.path == mmc_path)
        {
            let ind = first_prop_indent(lines, blk.start, blk.end, format!("{}\t", blk.indent));
            if ensure_direct_prop_in_block(lines, blk.start, blk.end, "bus-width", &format!("<0x{bw:02x}>"), &ind).1 {
                edits += 1;
            }
        }
        if disable_hs
            && let Some(blk) = index_blocks(lines).into_iter().find(|b| b.path == mmc_path)
            && remove_direct_prop_in_block(lines, blk.start, blk.end, "cap-sd-highspeed")
        {
            edits += 1;
        }
        if disable_irq
            && let Some(blk) = index_blocks(lines).into_iter().find(|b| b.path == mmc_path)
            && remove_direct_prop_in_block(lines, blk.start, blk.end, "cap-sdio-irq")
        {
            edits += 1;
        }
    }

    if let Some(ms) = delay_ms
        && let Some(pwr_blk) = index_blocks(lines).into_iter().find(|b| {
            (b.name == "sdio-pwrseq" || b.name.starts_with("sdio-pwrseq"))
                && block_inner(lines, b.start, b.end).iter().any(|ln| {
                    matches!(extract_string_prop_exact(ln, "compatible"), Some((_, ref v)) if v.contains("mmc-pwrseq"))
                        || ln.trim_start().starts_with("reset-gpios")
                })
        })
    {
        let ind = first_prop_indent(lines, pwr_blk.start, pwr_blk.end, format!("{}\t", pwr_blk.indent));
        if ensure_direct_prop_in_block(lines, pwr_blk.start, pwr_blk.end, "post-power-on-delay-ms", &format!("<0x{ms:x}>"), &ind).1 {
            edits += 1;
        }
    }
    edits
}

/// Applies deterministic SSOT patches to an `RK322x` Linux kernel DTS (peripherals enabled, Wi-Fi SDIO tuned, boot LEDs off).
#[must_use]
pub fn patch_dts_text(dts_text: &str, plan: &Value) -> (String, Value) {
    let (mut lines, had_trailing_nl, mut blocks) = init_dts_blocks(dts_text);

    let mut nodes_enabled = 0usize;
    for blk in &blocks {
        if !ENABLE_NODE_TARGETS.iter().any(|t| blk.name == *t || blk.name.ends_with(t)) {
            continue;
        }
        let mut depth = 0isize;
        for line in lines.iter_mut().take(blk.end).skip(blk.start + 1) {
            if depth == 0 && matches!(extract_string_prop_exact(line, "status"), Some((_, ref v)) if v == "disabled") {
                *line = line.replacen("\"disabled\"", "\"okay\"", 1);
                nodes_enabled += 1;
            }
            depth += brace_delta(line);
        }
    }

    let gpio_phandles = resolve_gpio_phandles(&lines, &blocks);
    if find_gpio_leds_block(&lines, &blocks).is_none() && !blocks.is_empty() {
        let root_end = blocks.iter().find(|b| b.path == "/").unwrap_or(&blocks[0]).end;
        lines.splice(
            root_end..root_end,
            [String::new(), "\tgpio-leds {".into(), "\t\tcompatible = \"gpio-leds\";".into(), "\t};".into()],
        );
        blocks = index_blocks(&lines);
    }

    let (mut existing_leds_silenced, mut leds_injected) = (0usize, 0usize);
    if let Some(gl_path) = find_gpio_leds_block(&lines, &blocks).map(|b| b.path.clone()) {
        let child_paths = collect_child_paths(&blocks, &gl_path);
        let (mut existing_pins, mut existing_names) = (BTreeSet::new(), BTreeSet::new());
        for cpath in child_paths.into_iter().rev() {
            blocks = index_blocks(&lines);
            let Some(cblk) = blocks.iter().find(|b| b.path == cpath).cloned() else { continue };
            existing_names.insert(cblk.name.clone());
            let child_indent = first_prop_indent(&lines, cblk.start, cblk.end, format!("{}\t", cblk.indent));
            for ln in block_inner(&lines, cblk.start, cblk.end) {
                if let Some((_, toks)) = extract_angle_prop(ln, "gpios")
                    && toks.len() >= 2
                    && let (Some(ph), Some(line_num)) = (parse_int_auto(&toks[0]), parse_int_auto(&toks[1]))
                {
                    existing_pins.insert((ph, line_num));
                }
            }
            let (d1, ch1) = ensure_direct_prop_in_block(&mut lines, cblk.start, cblk.end, "default-state", "\"off\"", &child_indent);
            let (_, ch2) = ensure_direct_prop_in_block(&mut lines, cblk.start, cblk.end + d1, "linux,default-trigger", "\"none\"", &child_indent);
            if ch1 || ch2 { existing_leds_silenced += 1; }
        }
        blocks = index_blocks(&lines);
        if let Some(gl) = blocks.iter().find(|b| b.path == gl_path).cloned() {
            let node_indent = format!("{}\t", if gl.indent.is_empty() { "\t" } else { &gl.indent });
            let prop_indent = format!("{node_indent}\t");
            let (insert_lines, added) = render_missing_board_led_lines(
                plan,
                &gpio_phandles,
                &mut existing_pins,
                &mut existing_names,
                &node_indent,
                &prop_indent,
                true,
            );
            leds_injected = added;
            if !insert_lines.is_empty() {
                lines.splice(gl.end..gl.end, insert_lines);
            }
        }
    }

    let wifi_sdio_patched = patch_sdio_wifi_nodes(&mut lines, plan);

    let suffix = if had_trailing_nl || !lines.is_empty() { "\n" } else { "" };
    let out = format!("{}{suffix}", lines.join("\n"));
    let stats = json!({
        "nodes_enabled": nodes_enabled,
        "existing_leds_silenced": existing_leds_silenced,
        "leds_injected": leds_injected,
        "wifi_sdio_patched": wifi_sdio_patched,
        "gpio_phandles": gpio_phandles,
    });
    (out, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RK3229_DTS_FIXTURE: &str = "\
/dts-v1/;

/ {
\taliases {
\t\tgpio0 = \"/pinctrl/gpio@11110000\";
\t\tgpio1 = \"/pinctrl/gpio@11120000\";
\t\tgpio2 = \"/pinctrl/gpio@11130000\";
\t\tgpio3 = \"/pinctrl/gpio@11140000\";
\t};
\tgpu@20000000 {
\t\tstatus = \"disabled\";
\t};
\thdmi@200a0000 {
\t\tstatus = \"disabled\";
\t};
\tpinctrl {
\t\tgpio@11110000 {
\t\t\tphandle = <0xa6>;
\t\t};
\t\tgpio@11120000 {
\t\t\tphandle = <0x12>;
\t\t};
\t\tgpio@11130000 {
\t\t\tphandle = <0x66>;
\t\t};
\t\tgpio@11140000 {
\t\t\tphandle = <0x62>;
\t\t};
\t};
\tgpio-leds {
\t\tcompatible = \"gpio-leds\";
\t\tworking {
\t\t\tgpios = <0x62 0x15 0x00>;
\t\t\tdefault-state = \"on\";
\t\t\tlinux,default-trigger = \"timer\";
\t\t};
\t};
};
";

    #[test]
    fn patches_rk3229_dts_and_is_idempotent() {
        let plan = json!({
            "board": {
                "leds": [
                    {"role": "power_ok", "label": "btv:green:power", "chip": "gpiochip3", "line": 21, "active_low": false},
                    {"role": "power_standby", "label": "btv:red:standby", "chip": "gpiochip0", "line": 1, "active_low": false},
                    {"role": "net_link", "label": "btv:green:net", "chip": "gpiochip2", "line": 8, "active_low": false},
                    {"role": "net_err", "label": "btv:red:net", "chip": "gpiochip2", "line": 14, "active_low": false},
                ]
            }
        });
        let (patched, stats) = patch_dts_text(RK3229_DTS_FIXTURE, &plan);
        assert_eq!(stats["nodes_enabled"], 2);
        assert_eq!(stats["existing_leds_silenced"], 1);
        assert_eq!(stats["leds_injected"], 3);
        assert!(!patched.contains("status = \"disabled\";"));
        assert!(patched.contains("power-standby {"));
        assert!(patched.contains("gpios = <0xa6 0x01 0x00>;"));
        let (patched_2, stats_2) = patch_dts_text(&patched, &plan);
        assert_eq!(patched_2, patched);
        assert_eq!(stats_2["nodes_enabled"], 0);
        assert_eq!(stats_2["existing_leds_silenced"], 0);
        assert_eq!(stats_2["leds_injected"], 0);
        assert_eq!(stats_2["wifi_sdio_patched"], 0);
    }

    #[test]
    fn patches_sdio_wifi_nodes_and_is_idempotent() {
        let dts = "\
/dts-v1/;

/ {
\tmmc@30010000 {
\t\tbus-width = <0x04>;
\t\tcap-sd-highspeed;
\t\tcap-sdio-irq;
\t\tmax-frequency = <0x8f0d180>;
\t};
\tsdio-pwrseq {
\t\tcompatible = \"mmc-pwrseq-simple\";
\t\treset-gpios = <0x66 0x1a 0x01>;
\t};
\tpinctrl {
\t\tsdio-pwrseq {
\t\t\twifi-enable-h {
\t\t\t\trockchip,pins = <0x02 0x1a 0x00 0x5e>;
\t\t\t};
\t\t};
\t};
};
";
        let plan = json!({
            "board": {
                "wifi": {
                    "chip": "ssv6051p",
                    "sdio_max_freq_hz": 25_000_000,
                    "sdio_disable_highspeed": true,
                    "sdio_pwrseq_delay_ms": 200
                }
            }
        });
        let (out1, st1) = patch_dts_text(dts, &plan);
        assert_eq!(st1["wifi_sdio_patched"], 3);
        assert!(out1.contains("max-frequency = <0x17d7840>;"));
        assert!(!out1.contains("cap-sd-highspeed;"));
        assert!(out1.contains("cap-sdio-irq;"));
        assert!(out1.contains("post-power-on-delay-ms = <0xc8>;"));
        assert!(!out1.contains("rockchip,pins = <0x02 0x1a 0x00 0x5e>;\n\t\t\tpost-power-on-delay-ms"));
        let (out2, st2) = patch_dts_text(&out1, &plan);
        assert_eq!(out2, out1);
        assert_eq!(st2["wifi_sdio_patched"], 0);
    }
}
