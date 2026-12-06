//! Pure FCIS kernel pinctrl/debugfs parsers, `RK322x` bus safety pruning, and electrical signature scoring.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::led_config_core::PinKey;

pub const KNOWN_RK322X_LED_PINS: &[(&str, u32)] = &[
    ("gpiochip3", 21),
    ("gpiochip0", 1),
    ("gpiochip2", 8),
    ("gpiochip2", 14),
    ("gpiochip1", 7),
    ("gpiochip0", 0),
    ("gpiochip0", 7),
    ("gpiochip0", 8),
    ("gpiochip0", 17),
    ("gpiochip0", 25),
    ("gpiochip1", 2),
    ("gpiochip2", 9),
];

#[derive(Debug, Clone, Default)]
pub struct PinmuxEntry {
    pub mux_owner: Option<String>,
    pub function: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DebugGpioEntry {
    pub consumer: String,
    pub direction: String,
    pub level: String,
}

pub fn rk_pin_name(chip: &str, line: u32) -> String {
    let trimmed = chip.trim().trim_start_matches("/dev/").strip_prefix("gpiochip");
    if let Some(Ok(bank)) = trimmed.map(str::parse::<u32>) {
        let port = ["A", "B", "C", "D"][((line / 8) & 0x3) as usize];
        return format!("GPIO{bank}_{port}{}", line % 8);
    }
    format!("{chip}:{line}")
}

pub fn rk322x_critical_bus_reasons() -> BTreeMap<PinKey, String> {
    let mut map = BTreeMap::new();
    for line in 16..=21u32 {
        let k = ("gpiochip1".to_string(), line);
        let r = rk_pin_name(&k.0, line);
        map.insert(k, format!("sdmmc ({r})"));
    }
    map.insert(("gpiochip1".into(), 22), "emmc_cmd (GPIO1_C6)".into());
    map.insert(("gpiochip1".into(), 23), "emmc_pwr_or_strobe (GPIO1_C7)".into());
    for line in 24..=31u32 {
        let k = ("gpiochip1".to_string(), line);
        let r = rk_pin_name(&k.0, line);
        map.insert(k, format!("emmc_bus8 D{} ({r})", line - 24));
    }
    map.insert(("gpiochip2".into(), 7), "emmc_clk (GPIO2_A7)".into());
    map.insert(("gpiochip1".into(), 10), "uart2_tx (GPIO1_B2)".into());
    map.insert(("gpiochip1".into(), 11), "uart2_rx/ir (GPIO1_B3)".into());
    for line in 0..=6u32 {
        let k = ("gpiochip2".to_string(), line);
        let r = rk_pin_name(&k.0, line);
        map.insert(k, format!("emmc/nand adjacent input-only 8mA pad ({r})"));
    }
    map
}

pub fn is_rk322x_probe_blocked(key: &PinKey) -> bool {
    key.0 == "gpiochip2" && key.1 <= 6
}

fn parse_pin_chip_line(raw_line: &str) -> Option<(PinKey, &str)> {
    let trimmed = raw_line.trim();
    let rest_pin = trimmed.strip_prefix("pin")?.trim_start();
    let (_, after_idx) = rest_pin.split_once('(')?;
    let (gpio_tag, tail) = after_idx.split_once("):")?;
    let (bank_s, line_s) = gpio_tag.trim().strip_prefix("gpio")?.split_once('-')?;
    let bank: u32 = bank_s.trim().parse().ok()?;
    let line: u32 = line_s.trim().parse().ok()?;
    Some(((format!("gpiochip{bank}"), line), tail.trim()))
}

pub fn parse_pinmux_pins(text: &str) -> BTreeMap<PinKey, PinmuxEntry> {
    let mut out = BTreeMap::new();
    for raw in text.lines() {
        let Some((key, rest)) = parse_pin_chip_line(raw) else {
            continue;
        };
        let (head, function) = if let Some((h, f_tail)) = rest.split_once(" function ") {
            let fn_name = f_tail.split(" group ").next().map(str::trim).filter(|s| !s.is_empty()).map(ToOwned::to_owned);
            (h.trim(), fn_name)
        } else {
            (rest, None)
        };
        let mux_owner = if head.starts_with("(MUX UNCLAIMED)") {
            None
        } else {
            head.split_whitespace().next().map(ToOwned::to_owned)
        };
        out.insert(key, PinmuxEntry { mux_owner, function });
    }
    out
}

pub fn parse_pinconf_pins(text: &str) -> BTreeMap<PinKey, String> {
    let mut out = BTreeMap::new();
    for raw in text.lines() {
        if let Some((key, rest)) = parse_pin_chip_line(raw) {
            out.insert(key, rest.to_string());
        }
    }
    out
}

pub fn parse_debug_gpio(text: &str) -> BTreeMap<PinKey, DebugGpioEntry> {
    let mut out = BTreeMap::new();
    let mut cur_chip: Option<String> = None;
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with("gpiochip")
            && let Some(tag) = trimmed.split(':').next()
            && tag.strip_prefix("gpiochip").is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        {
            cur_chip = Some(tag.to_string());
            continue;
        }
        let Some(ref chip) = cur_chip else { continue };
        let Some(after_gpio) = trimmed.strip_prefix("gpio-") else { continue };
        let Some((line_s, rest)) = after_gpio.split_once('(') else { continue };
        let Ok(line) = line_s.trim().parse::<u32>() else { continue };
        let Some((inside, after_paren)) = rest.split_once(')') else { continue };
        let Some((_, cons_raw)) = inside.split_once('|') else { continue };
        let mut parts = after_paren.split_whitespace();
        let (Some(dir), Some(lvl)) = (parts.next(), parts.next()) else { continue };
        if !matches!(dir, "in" | "out") || !matches!(lvl, "hi" | "lo") {
            continue;
        }
        out.insert(
            (chip.clone(), line),
            DebugGpioEntry {
                consumer: cons_raw.trim().to_string(),
                direction: dir.to_string(),
                level: lvl.to_string(),
            },
        );
    }
    out
}

pub fn classify_pins(
    protected: &BTreeSet<PinKey>,
    chip_ranges: &[(String, u32)],
    pinmux: &BTreeMap<PinKey, PinmuxEntry>,
    debug_gpio: &BTreeMap<PinKey, DebugGpioEntry>,
    pinconf: &BTreeMap<PinKey, String>,
    ioctl_busy: &BTreeMap<PinKey, String>,
    is_rk322x: bool,
) -> Value {
    let critical = if is_rk322x { rk322x_critical_bus_reasons() } else { BTreeMap::new() };
    let known_idx = |key: &PinKey| -> Option<usize> {
        if !is_rk322x { return None; }
        KNOWN_RK322X_LED_PINS.iter().position(|&(c, l)| c == key.0 && l == key.1)
    };
    let (mut prot_v, mut bus_v, mut mux_v, mut gpio_v, mut free_v) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut known_with_ord: Vec<(usize, Value)> = Vec::new();

    for (chip, line_cnt) in chip_ranges {
        for line in 0..*line_cnt {
            let key = (chip.clone(), line);
            let rk = rk_pin_name(chip, line);
            let pm = pinmux.get(&key);
            let dg = debug_gpio.get(&key);
            let pc = pinconf.get(&key).map_or("", String::as_str);
            let ic = ioctl_busy.get(&key).map_or("", String::as_str);

            if protected.contains(&key) {
                prot_v.push(json!({"chip": chip, "line": line, "rk": rk, "consumer": dg.map_or("", |d| d.consumer.as_str())}));
                continue;
            }
            if let Some(m_own) = pm.and_then(|m| m.mux_owner.as_deref()) {
                mux_v.push(json!({"chip": chip, "line": line, "rk": rk, "mux_owner": m_own, "function": pm.and_then(|m| m.function.as_deref()).unwrap_or("")}));
                continue;
            }
            if let Some(reason) = critical.get(&key) {
                bus_v.push(json!({"chip": chip, "line": line, "rk": rk, "reason": reason, "mux_owner": ""}));
                continue;
            }
            let dg_cons = dg.map_or("", |d| d.consumer.as_str());
            let own_led = |s: &str| matches!(s, "linuxbox-led" | "btv-led");
            let busy = if !dg_cons.is_empty() && !own_led(dg_cons) {
                Some(dg_cons)
            } else if !ic.is_empty() && !own_led(ic) {
                Some(ic)
            } else {
                None
            };
            if let Some(reason) = busy {
                gpio_v.push(json!({"chip": chip, "line": line, "rk": rk, "consumer": reason}));
                continue;
            }
            let pc_low = pc.to_ascii_lowercase();
            let item = json!({
                "chip": chip,
                "line": line,
                "rk": rk,
                "pinconf": pc,
                "has_pull_bias": pc_low.contains("pull up") || pc_low.contains("pull down"),
                "current_consumer": if dg_cons.is_empty() { Value::Null } else { json!(dg_cons) },
                "current_dir": dg.map_or(Value::Null, |d| json!(d.direction)),
                "current_level": dg.map_or(Value::Null, |d| json!(d.level)),
            });
            if let Some(ord) = known_idx(&key) {
                known_with_ord.push((ord, item));
            } else {
                free_v.push(item);
            }
        }
    }
    known_with_ord.sort_by_key(|(ord, _)| *ord);
    let known_v: Vec<Value> = known_with_ord.into_iter().map(|(_, v)| v).collect();
    json!({
        "protected": prot_v,
        "bus_reserved": bus_v,
        "mux_claimed": mux_v,
        "gpio_claimed": gpio_v,
        "known_led_candidates": known_v,
        "free_unclaimed": free_v,
    })
}

pub fn classify_electrical_signature(
    val_after_high: Option<u8>,
    val_after_low: Option<u8>,
    pinconf_str: &str,
    is_known: bool,
) -> Value {
    let (sig, elec_score, note) = match (val_after_high, val_after_low) {
        (Some(ah), Some(al)) => {
            let low = pinconf_str.to_ascii_lowercase();
            let bias_disabled = low.contains("bias disabled");
            let has_pull_up = low.contains("pull up");
            match (ah, al) {
                (0, 0) if bias_disabled => ("external_pulldown_load", 3, "drains LOW without internal pull (active-high LED candidate)"),
                (0, 0) => ("pulldown_or_load", 1, "pulls LOW (internal pull-down or active-high LED)"),
                (1, 1) if bias_disabled => ("external_pullup_load", 3, "pulls HIGH without internal pull (active-low LED candidate)"),
                (1, 1) if has_pull_up => ("pullup_active_low_candidate", 2, "pulls HIGH with pull-up (active-low / Hi-Z candidate)"),
                (1, 1) => ("pullup_or_load", 1, "pulls HIGH"),
                (1, 0) => ("floating_nc", 0, "capacitive retention (likely floating NC pin)"),
                _ => ("dynamic_signal", 1, "dynamic or inverted signal"),
            }
        }
        _ => ("unreadable", 0, "ioctl read unavailable"),
    };
    json!({
        "signature": sig,
        "electrical_score": elec_score,
        "priority_score": elec_score + if is_known { 2 } else { 0 },
        "note": note,
    })
}

pub fn format_inspect_text(cls: &Value, version: &str, kernel_leds_bound: bool) -> String {
    let arr_len = |k: &str| cls.get(k).and_then(Value::as_array).map_or(0, Vec::len);
    let mut lines = vec![
        format!("=== LINUXBOX LED INSPECT v{version} (Deterministic Pruning + Bus Safety) ==="),
        format!(
            "Protected: {} | Bus reserved: {} | Mux claimed: {} | GPIO driver: {} | Known LED candidates: {} | Free extras: {}",
            arr_len("protected"),
            arr_len("bus_reserved"),
            arr_len("mux_claimed"),
            arr_len("gpio_claimed"),
            arr_len("known_led_candidates"),
            arr_len("free_unclaimed")
        ),
    ];
    if kernel_leds_bound {
        lines.push("[info] Kernel 'gpio-leds' driver active; inspect/RPC unbinds safely before driving.".into());
    }
    if let Some(cands) = cls.get("known_led_candidates").and_then(Value::as_array) {
        for c in cands {
            let dir = c["current_dir"].as_str().unwrap_or("");
            let lvl = c["current_level"].as_str().unwrap_or("");
            let cur = if dir.is_empty() { "idle".into() } else { format!("{dir} {lvl}") };
            let pull = if c["has_pull_bias"].as_bool().unwrap_or(false) { " [PULL]" } else { "" };
            lines.push(format!("  {}:{:2} ({}) [{cur}]{pull} | {}", c["chip"].as_str().unwrap_or(""), c["line"].as_u64().unwrap_or(0), c["rk"].as_str().unwrap_or(""), c["pinconf"].as_str().unwrap_or("")));
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kernel_tables_blocks_emmc_adjacent_pads_and_scores_signatures() {
        let pinmux = parse_pinmux_pins("pin 32 (gpio1-0): (MUX UNCLAIMED) (GPIO UNCLAIMED)\npin 40 (gpio1-8): i2s@100b0000 (GPIO UNCLAIMED) function i2s group i2s_bus\n");
        assert!(pinmux[&("gpiochip1".into(), 0)].mux_owner.is_none());
        assert_eq!(pinmux[&("gpiochip1".into(), 8)].mux_owner.as_deref(), Some("i2s@100b0000"));
        assert_eq!(pinmux[&("gpiochip1".into(), 8)].function.as_deref(), Some("i2s"));

        let dbg = parse_debug_gpio("gpiochip3:\n gpio-21 (   |linuxbox-led   ) out hi\ngpiochip1:\n gpio-3  (   |spk-en  ) out lo   IRQ\n");
        assert_eq!(dbg[&("gpiochip3".into(), 21)].direction, "out");
        assert_eq!(dbg[&("gpiochip1".into(), 3)].consumer, "spk-en");

        let mut prot = BTreeSet::new();
        prot.insert(("gpiochip1".into(), 3));
        let ranges: Vec<(String, u32)> = (0..4).map(|i| (format!("gpiochip{i}"), 32)).collect();
        let cls = classify_pins(&prot, &ranges, &pinmux, &dbg, &BTreeMap::new(), &BTreeMap::new(), true);
        let free = cls["free_unclaimed"].as_array().unwrap();
        assert!(!free.iter().any(|x| x["chip"] == "gpiochip2" && x["line"].as_u64().unwrap() <= 6));
        assert!(cls["bus_reserved"].as_array().unwrap().iter().any(|x| x["chip"] == "gpiochip2" && x["line"] == 0));
        let sig = classify_electrical_signature(Some(1), Some(1), "bias disabled", true);
        assert_eq!(sig["electrical_score"], 3);
        assert_eq!(sig["priority_score"], 5);
    }
}
