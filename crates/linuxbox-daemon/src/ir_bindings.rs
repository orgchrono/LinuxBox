//! Runtime IR keymap/action JSON loading and user override binding resolution.

use std::collections::BTreeMap;
use std::fs;
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::common::parse_int_auto;
use crate::ir_core::{ActionMaps, default_actions, normalize_scancode_hex, parse_rc_keymap_str};

pub fn parse_rc_keymap_toml(path: &str) -> Vec<(u64, u16)> {
    let Ok(txt) = fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_rc_keymap_str(&txt)
}

fn merge_action_map(dst: &mut BTreeMap<String, String>, val: Option<&Value>) {
    if let Some(Value::Object(m)) = val {
        for (k, v) in m {
            if let Some(s) = v.as_str() {
                dst.insert(k.clone(), s.to_string());
            }
        }
    }
}

pub fn load_ir_actions_with_constants(path: &str, ir_constants: Option<&Value>) -> ActionMaps {
    let mut out = default_actions();
    if let Some(ir) = ir_constants {
        merge_action_map(&mut out.linuxtv, ir.get("default_linuxtv_actions"));
        merge_action_map(&mut out.pcbox, ir.get("default_pcbox_actions"));
    }
    let Ok(txt) = fs::read_to_string(path) else {
        return out;
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&txt) else {
        return out;
    };
    merge_action_map(&mut out.linuxtv, root.get("linuxtv"));
    if root.contains_key("pcbox") {
        merge_action_map(&mut out.pcbox, root.get("pcbox"));
    } else {
        merge_action_map(&mut out.pcbox, root.get("desktop"));
    }
    out
}

#[derive(Default)]
pub struct OverrideBindings {
    pub global: BTreeMap<String, String>,
    pub linuxtv: BTreeMap<String, String>,
    pub pcbox: BTreeMap<String, String>,
    pub stat_sig: Option<(u128, u64)>,
}

impl OverrideBindings {
    pub fn maybe_reload(&mut self, path: &str) {
        let sig = fs::metadata(path).ok().map(|m| {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            (mt, m.len())
        });
        if sig == self.stat_sig {
            return;
        }
        self.stat_sig = sig;
        self.global.clear();
        self.linuxtv.clear();
        self.pcbox.clear();
        let Ok(txt) = fs::read_to_string(path) else {
            return;
        };
        let Ok(Value::Object(root)) = serde_json::from_str::<Value>(&txt) else {
            return;
        };
        let Some(Value::Object(bindings)) = root.get("bindings") else {
            return;
        };
        for (scope, dst) in [
            ("global", &mut self.global),
            ("linuxtv", &mut self.linuxtv),
            ("pcbox", &mut self.pcbox),
        ] {
            if let Some(Value::Object(src)) = bindings.get(scope) {
                for (k, v) in src {
                    if let (Some(sc), Some(act)) = (parse_int_auto(k), v.as_str()) {
                        dst.insert(normalize_scancode_hex(sc), act.trim().to_string());
                    }
                }
            }
        }
    }

    pub fn resolve(&self, sc: u64, mode_key: &str) -> Option<&str> {
        let hex = normalize_scancode_hex(sc);
        let scoped = match mode_key {
            "linuxtv" => self.linuxtv.get(&hex),
            "pcbox" => self.pcbox.get(&hex),
            _ => None,
        };
        scoped
            .or_else(|| self.global.get(&hex))
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }
}
