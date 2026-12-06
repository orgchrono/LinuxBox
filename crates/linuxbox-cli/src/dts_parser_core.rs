#![forbid(unsafe_code)]
//! Pure DTS text tokenizer, block indexer, and direct property helpers for `RK322x` patching.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

pub const FALLBACK_GPIO_NODES: &[(&str, &str)] = &[
    ("gpiochip0", "gpio@11110000"),
    ("gpiochip1", "gpio@11120000"),
    ("gpiochip2", "gpio@11130000"),
    ("gpiochip3", "gpio@11140000"),
];

#[derive(Debug, Clone)]
pub(crate) struct DtsBlock {
    pub name: String,
    pub path: String,
    pub start: usize,
    pub end: usize,
    pub depth: usize,
    pub indent: String,
}

pub(crate) fn strip_strings(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' {
            out.push_str("\"\"");
            while let Some(inner) = chars.next() {
                if inner == '\\' {
                    let _ = chars.next();
                } else if inner == '"' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub(crate) fn parse_int_auto(tok: &str) -> Option<u64> {
    let t = tok.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if let Some(oct) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        u64::from_str_radix(oct, 8).ok()
    } else if let Some(bin) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        u64::from_str_radix(bin, 2).ok()
    } else {
        t.parse::<u64>().ok()
    }
}

fn is_dts_ident_char(c: char, allow_colon: bool, allow_slash: bool) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '.' | ',' | '+' | '-' | '@')
        || (allow_colon && c == ':')
        || (allow_slash && c == '/')
}

fn parse_open_block_name(stripped: &str) -> String {
    let Some(brace) = stripped.find('{') else {
        return String::new();
    };
    let head = stripped[..brace].trim_end();
    if head.is_empty() {
        return String::new();
    }
    if head.chars().all(|c| is_dts_ident_char(c, false, true)) {
        return head.to_string();
    }
    if let Some(colon) = head.find(':') {
        let lbl = head[..colon].trim_end();
        let rest = head[colon + 1..].trim_start();
        if !lbl.is_empty()
            && !rest.is_empty()
            && lbl.chars().all(|c| is_dts_ident_char(c, true, false))
            && rest.chars().all(|c| is_dts_ident_char(c, false, true))
        {
            return rest.to_string();
        }
    }
    String::new()
}

pub(crate) fn leading_indent(line: &str) -> String {
    let non_ws = line.trim_start();
    line[..line.len() - non_ws.len()].to_string()
}

pub(crate) fn brace_delta(line: &str) -> isize {
    let clean = strip_strings(line);
    let no_cmt = clean.split("//").next().unwrap_or(&clean);
    let opens = no_cmt.bytes().filter(|&b| b == b'{').count().cast_signed();
    let closes = no_cmt.bytes().filter(|&b| b == b'}').count().cast_signed();
    opens - closes
}

pub(crate) fn index_blocks(lines: &[String]) -> Vec<DtsBlock> {
    let mut stack: Vec<usize> = Vec::new();
    let mut blocks: Vec<DtsBlock> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let clean = strip_strings(line);
        let no_cmt = clean.split("//").next().unwrap_or(&clean);
        let stripped = no_cmt.trim();
        let opens = no_cmt.bytes().filter(|&b| b == b'{').count();
        let closes = no_cmt.bytes().filter(|&b| b == b'}').count();

        for _ in 0..opens {
            let name = parse_open_block_name(stripped);
            let parent_path = stack.last().map_or("", |&i| blocks[i].path.as_str());
            let full_path = if name == "/" {
                "/".to_string()
            } else if parent_path.is_empty() || parent_path == "/" {
                if name.is_empty() { "/".to_string() } else { format!("/{name}") }
            } else {
                format!("{parent_path}/{name}")
            };
            let blk_idx = blocks.len();
            blocks.push(DtsBlock {
                name,
                path: full_path,
                start: idx,
                end: idx,
                depth: stack.len(),
                indent: leading_indent(line),
            });
            stack.push(blk_idx);
        }
        for _ in 0..closes {
            if let Some(finished) = stack.pop() {
                blocks[finished].end = idx;
            }
        }
    }
    blocks
}

pub(crate) fn extract_angle_prop(line: &str, prop_name: &str) -> Option<(String, Vec<String>)> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix(prop_name)?.trim_start().strip_prefix('=')?.trim_start();
    let inner = rest.strip_prefix('<')?;
    let end_gt = inner.find('>')?;
    let after = inner[end_gt + 1..].trim();
    if !after.starts_with(';') {
        return None;
    }
    let toks = inner[..end_gt].split_whitespace().map(String::from).collect();
    Some((leading_indent(line), toks))
}

pub(crate) fn extract_string_prop_exact(line: &str, prop_name: &str) -> Option<(String, String)> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix(prop_name)?.trim_start().strip_prefix('=')?.trim_start();
    let inner = rest.strip_prefix('"')?;
    let end_q = inner.find('"')?;
    if !inner[end_q + 1..].trim().starts_with(';') {
        return None;
    }
    Some((leading_indent(line), inner[..end_q].to_string()))
}

pub(crate) fn block_inner(lines: &[String], start: usize, end: usize) -> &[String] {
    if start + 1 >= end || end > lines.len() {
        &[]
    } else {
        &lines[start + 1..end]
    }
}

pub(crate) fn find_node_phandle(lines: &[String], blk: Option<&DtsBlock>) -> Option<u64> {
    let blk = blk?;
    if blk.start == blk.end && let Some(ln) = lines.get(blk.start) {
        if let Some(brace) = ln.find('{') {
            for prop in ["linux,phandle", "phandle"] {
                if let Some((_, toks)) = extract_angle_prop(&ln[brace + 1..], prop)
                    && let Some(first) = toks.first()
                    && let Some(val) = parse_int_auto(first)
                {
                    return Some(val);
                }
            }
        }
        return None;
    }
    let mut depth = 0isize;
    for ln in block_inner(lines, blk.start, blk.end) {
        if depth == 0 {
            for prop in ["linux,phandle", "phandle"] {
                if let Some((_, toks)) = extract_angle_prop(ln, prop)
                    && let Some(first) = toks.first()
                    && let Some(val) = parse_int_auto(first)
                {
                    return Some(val);
                }
            }
        }
        depth += brace_delta(ln);
    }
    None
}

pub(crate) fn resolve_gpio_phandles(lines: &[String], blocks: &[DtsBlock]) -> BTreeMap<String, u64> {
    let mut alias_paths = BTreeMap::new();
    if let Some(aliases) = blocks.iter().find(|b| b.path == "/aliases") {
        for ln in block_inner(lines, aliases.start, aliases.end) {
            for n in 0..=3 {
                let key = format!("gpio{n}");
                if let Some((_, target)) = extract_string_prop_exact(ln, &key) {
                    alias_paths.insert(format!("gpiochip{n}"), target.trim().to_string());
                }
            }
        }
    }

    let mut phandles = BTreeMap::new();
    for &(chip, fallback_name) in FALLBACK_GPIO_NODES {
        let target_blk = alias_paths
            .get(chip)
            .and_then(|wanted| blocks.iter().find(|b| &b.path == wanted))
            .or_else(|| {
                let suffix = format!("/{fallback_name}");
                blocks.iter().find(|b| b.name == fallback_name || b.path.ends_with(&suffix))
            });
        if let Some(ph) = find_node_phandle(lines, target_blk) {
            phandles.insert(chip.to_string(), ph);
        }
    }
    phandles
}

pub(crate) fn find_gpio_leds_block<'a>(lines: &[String], blocks: &'a [DtsBlock]) -> Option<&'a DtsBlock> {
    for blk in blocks {
        let mut depth = 0isize;
        for ln in block_inner(lines, blk.start, blk.end) {
            if depth == 0 && matches!(extract_string_prop_exact(ln, "compatible"), Some((_, v)) if v == "gpio-leds") {
                return Some(blk);
            }
            depth += brace_delta(ln);
        }
    }
    blocks.iter().find(|b| matches!(b.path.as_str(), "/leds" | "/gpio-leds"))
}

pub(crate) fn ensure_direct_prop_in_block(
    lines: &mut Vec<String>,
    start: usize,
    end: usize,
    prop_name: &str,
    prop_val_literal: &str,
    indent: &str,
) -> (usize, bool) {
    let mut depth = 0isize;
    let mut first_child_idx = None;
    for (idx, line) in lines.iter_mut().enumerate().take(end).skip(start + 1) {
        let clean = strip_strings(line);
        let delta = brace_delta(line);
        if depth == 0 {
            if clean.contains('{') && first_child_idx.is_none() {
                first_child_idx = Some(idx);
            } else {
                let trimmed = line.trim_start();
                if let Some(after_name) = trimmed.strip_prefix(prop_name)
                    && after_name.trim_start().starts_with('=')
                    && trimmed.contains(';')
                {
                    let desired = format!("{}{prop_name} = {prop_val_literal};", leading_indent(line));
                    if *line != desired {
                        *line = desired;
                        return (0, true);
                    }
                    return (0, false);
                }
            }
        }
        depth += delta;
    }
    let insert_at = first_child_idx.unwrap_or(end);
    lines.insert(insert_at, format!("{indent}{prop_name} = {prop_val_literal};"));
    (1, true)
}

pub(crate) fn first_prop_indent(lines: &[String], start: usize, end: usize, fallback: String) -> String {
    for ln in block_inner(lines, start, end) {
        let trimmed = ln.trim_start();
        if let Some(eq_pos) = trimmed.find('=') {
            let lhs = trimmed[..eq_pos].trim_end();
            if !lhs.is_empty() && lhs.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ',' | '.' | '-')) {
                return leading_indent(ln);
            }
        }
    }
    fallback
}

pub(crate) fn collect_child_paths(blocks: &[DtsBlock], parent_path: &str) -> Vec<String> {
    let Some(parent) = blocks.iter().find(|b| b.path == parent_path) else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter(|b| b.start > parent.start && b.end < parent.end && b.depth == parent.depth + 1)
        .map(|b| b.path.clone())
        .collect()
}

pub(crate) fn render_missing_board_led_lines(
    plan: &Value,
    gpio_phandles: &BTreeMap<String, u64>,
    existing_pins: &mut BTreeSet<(u64, u64)>,
    existing_names: &mut BTreeSet<String>,
    node_indent: &str,
    prop_indent: &str,
    include_default_trigger: bool,
) -> (Vec<String>, usize) {
    let mut insert_lines = Vec::new();
    let mut leds_injected = 0usize;
    for led in plan.pointer("/board/leds").and_then(Value::as_array).into_iter().flatten() {
        let chip = led.get("chip").and_then(Value::as_str).unwrap_or("").trim();
        let Some(&ph) = gpio_phandles.get(chip) else { continue };
        let line_num = led.get("line").and_then(Value::as_u64).unwrap_or(0);
        if existing_pins.contains(&(ph, line_num)) { continue; }
        let role_name = led.get("role").and_then(Value::as_str).unwrap_or("led").trim().replace('_', "-");
        if existing_names.contains(&role_name) { continue; }
        let flag: u64 = u64::from(led.get("active_low").and_then(Value::as_bool).unwrap_or(false));
        let label = led.get("label").and_then(Value::as_str).unwrap_or(&role_name).replace('"', "'");
        insert_lines.extend([
            String::new(),
            format!("{node_indent}{role_name} {{"),
            format!("{prop_indent}gpios = <0x{ph:02x} 0x{line_num:02x} 0x{flag:02x}>;"),
            format!("{prop_indent}label = \"{label}\";"),
            format!("{prop_indent}default-state = \"off\";"),
        ]);
        if include_default_trigger {
            insert_lines.push(format!("{prop_indent}linux,default-trigger = \"none\";"));
        }
        insert_lines.push(format!("{node_indent}}};"));
        existing_pins.insert((ph, line_num));
        existing_names.insert(role_name);
        leds_injected += 1;
    }
    (insert_lines, leds_injected)
}
