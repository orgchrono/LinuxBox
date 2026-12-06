//! Pure FCIS IR override table management, protected navigation check, and binding matrix builder.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};

use serde_json::{Map, Value, json};

use crate::ir_core::{
    ActionMaps, KEY_BACK, KEY_BACKSPACE, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_OK, KEY_RIGHT,
    KEY_UP, keyname_by_code, normalize_scancode_hex, parse_u64_auto,
};

pub const PROTECTED_NAV_KEYCODES: [u16; 9] = [
    KEY_UP,
    KEY_DOWN,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_ENTER,
    KEY_OK,
    KEY_BACK,
    KEY_BACKSPACE,
    KEY_ESC,
];

pub const ASSIGNABLE_FUNCTIONS: &[(&str, &str, &str)] = &[
    ("global", "power:standby_3tap_poweroff", "func_power_3tap"),
    ("global", "led:cycle_preset", "func_led_cycle"),
    ("linuxtv", "mode:pcbox", "func_mode_pcbox"),
    ("linuxtv", "kodi:free_tv", "func_kodi_free_tv"),
    ("linuxtv", "kodi:ytfree", "func_kodi_ytfree"),
    ("linuxtv", "kodi:disney", "func_kodi_disney"),
    ("linuxtv", "kodi:netflix", "func_kodi_netflix"),
    ("linuxtv", "kodi:accounts", "func_kodi_accounts"),
    ("linuxtv", "kodi:settings", "func_pcbox_settings"),
    ("linuxtv", "kodi:context_menu", "func_kodi_context_menu"),
    ("linuxtv", "kodi:quick_menu", "func_kodi_quick_menu"),
    ("linuxtv", "kodi:subtitles", "func_kodi_subtitles"),
    ("linuxtv", "kodi:aspect", "func_kodi_aspect"),
    ("linuxtv", "kodi:bookmark", "func_kodi_bookmark"),
    ("linuxtv", "kodi:favourites", "func_kodi_favourites"),
    ("linuxtv", "kodi:remote_mapper", "func_kodi_remote_mapper"),
    ("linuxtv", "kodi:dev_mode", "func_kodi_dev_mode"),
    ("pcbox", "mode:linuxtv", "func_mode_linuxtv"),
    ("pcbox", "pcbox:toggle_mouse", "func_pcbox_toggle_mouse"),
    ("pcbox", "pcbox:web_hub", "func_pcbox_web_hub"),
    ("pcbox", "pcbox:settings", "func_pcbox_settings"),
    ("pcbox", "pcbox:app_menu", "func_pcbox_app_menu"),
    ("pcbox", "pcbox:browser", "func_pcbox_browser"),
    ("pcbox", "pcbox:files", "func_pcbox_files"),
];

pub fn is_protected_nav_keycode(code: u16) -> bool {
    code != 0 && PROTECTED_NAV_KEYCODES.contains(&code)
}

pub fn format_keycode_name(code: u16) -> String {
    if code == 0 {
        return String::new();
    }
    keyname_by_code(code).map_or_else(|| format!("KEY_{code}"), ToOwned::to_owned)
}

pub fn empty_overrides() -> Value {
    json!({
        "version": 1,
        "bindings": { "global": {}, "linuxtv": {}, "pcbox": {} },
        "scancodes": {}
    })
}

pub fn load_overrides_from_str(raw: Option<&str>) -> Value {
    let mut base = empty_overrides();
    let Some(text) = raw else {
        return base;
    };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(text) else {
        return base;
    };
    if let Some(Value::Object(bindings)) = root.get("bindings") {
        for scope in ["global", "linuxtv", "pcbox"] {
            if let Some(Value::Object(src)) = bindings.get(scope) {
                let mut dst = Map::new();
                for (k, v) in src {
                    if let (Some(sc), Some(act)) = (parse_u64_auto(k), v.as_str()) {
                        dst.insert(normalize_scancode_hex(sc), Value::String(act.trim().to_string()));
                    }
                }
                base["bindings"][scope] = Value::Object(dst);
            }
        }
    }
    if let Some(Value::Object(sc_meta)) = root.get("scancodes") {
        let mut dst = Map::new();
        for (k, v) in sc_meta {
            if v.is_object()
                && let Some(sc) = parse_u64_auto(k)
            {
                dst.insert(normalize_scancode_hex(sc), v.clone());
            }
        }
        base["scancodes"] = Value::Object(dst);
    }
    base
}

pub struct AssignOverrideReq<'a> {
    pub scancode_raw: &'a str,
    pub scope: &'a str,
    pub action: &'a str,
    pub keycode: u16,
    pub protocol: &'a str,
}

pub fn assign_override_value(
    existing: &Value,
    req: &AssignOverrideReq<'_>,
    sc_table: &HashMap<u64, u16>,
    now_ts: f64,
) -> (Value, Option<Value>) {
    let scope_clean = req.scope.trim().to_ascii_lowercase();
    let action_clean = req.action.trim();
    if !ASSIGNABLE_FUNCTIONS
        .iter()
        .any(|&(s, a, _)| s == scope_clean && a == action_clean)
    {
        return (
            json!({"ok": false, "error": format!("Unknown assignable function {scope_clean}:{action_clean}")}),
            None,
        );
    }
    let Some(sc_int) = parse_u64_auto(req.scancode_raw) else {
        return (json!({"ok": false, "error": format!("Invalid scancode '{}'", req.scancode_raw)}), None);
    };
    let sc_hex = normalize_scancode_hex(sc_int);
    let eff_keycode = if req.keycode != 0 { req.keycode } else { sc_table.get(&sc_int).copied().unwrap_or(0) };
    if is_protected_nav_keycode(eff_keycode) {
        return (
            json!({
                "ok": false,
                "blocked_nav": true,
                "scancode": sc_hex,
                "keycode": eff_keycode,
                "key_name": format_keycode_name(eff_keycode),
            }),
            None,
        );
    }

    let mut data = existing.clone();
    let bindings = data.as_object_mut().and_then(|o| o.get_mut("bindings")).and_then(Value::as_object_mut);
    let Some(bindings_obj) = bindings else {
        return (json!({"ok": false, "error": "Corrupt overrides structure"}), None);
    };
    if !bindings_obj.get(&scope_clean).is_some_and(Value::is_object) {
        bindings_obj.insert(scope_clean.clone(), Value::Object(Map::new()));
    }
    let scope_map = bindings_obj.get_mut(&scope_clean).and_then(Value::as_object_mut).expect("scope map");
    let replaced_action = scope_map.remove(&sc_hex).and_then(|v| v.as_str().map(ToOwned::to_owned));
    let replaced_scancode = remove_action_bindings(scope_map, action_clean).into_iter().last();
    scope_map.insert(sc_hex.clone(), Value::String(action_clean.to_string()));

    let kname = format_keycode_name(eff_keycode);
    data["scancodes"][&sc_hex] = json!({
        "keycode": eff_keycode,
        "key_name": kname,
        "protocol": req.protocol,
        "updated_ts": (now_ts * 1000.0).round() / 1000.0,
    });

    let resp = json!({
        "ok": true,
        "scope": scope_clean,
        "action": action_clean,
        "scancode": sc_hex,
        "keycode": eff_keycode,
        "key_name": kname,
        "replaced_action": replaced_action,
        "replaced_scancode": replaced_scancode,
    });
    (resp, Some(data))
}

fn remove_action_bindings(scope_map: &mut Map<String, Value>, action: &str) -> Vec<String> {
    let keys: Vec<String> = scope_map
        .iter()
        .filter(|(_, v)| v.as_str() == Some(action))
        .map(|(k, _)| k.clone())
        .collect();
    for k in &keys {
        scope_map.remove(k);
    }
    keys
}

pub fn unbind_override_value(existing: &Value, scope: &str, action: &str) -> (Value, Value) {
    let scope_clean = scope.trim().to_ascii_lowercase();
    let action_clean = action.trim();
    let mut data = existing.clone();
    let removed = data
        .get_mut("bindings")
        .and_then(Value::as_object_mut)
        .and_then(|b| b.get_mut(&scope_clean))
        .and_then(Value::as_object_mut)
        .map_or_else(Vec::new, |scope_map| remove_action_bindings(scope_map, action_clean));
    let resp = json!({"ok": true, "scope": scope_clean, "action": action_clean, "removed": removed});
    (resp, data)
}

pub fn build_bindings_state(
    actions: &ActionMaps,
    overrides: &Value,
    sc_entries: &[(u64, u16)],
    i18n_lookup: &dyn Fn(&str, &str) -> String,
) -> Vec<Value> {
    let mut key_to_scs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for &(sc_int, code) in sc_entries {
        let kname = format_keycode_name(code);
        let sc_hex = normalize_scancode_hex(sc_int);
        let bucket = key_to_scs.entry(kname).or_default();
        if !bucket.contains(&sc_hex) {
            bucket.push(sc_hex);
        }
    }

    let mut rows = Vec::with_capacity(ASSIGNABLE_FUNCTIONS.len());
    for &(scope, action, i18n_k) in ASSIGNABLE_FUNCTIONS {
        let mut custom_scs: Vec<String> = overrides
            .get("bindings")
            .and_then(|b| b.get(scope))
            .and_then(Value::as_object)
            .map_or_default(|m| {
                m.iter()
                    .filter(|(_, v)| v.as_str() == Some(action))
                    .map(|(k, _)| k.clone())
                    .collect()
            });
        custom_scs.sort();

        let mut default_keys: Vec<String> = Vec::new();
        let modes: &[(&str, &BTreeMap<String, String>)] = if scope == "global" {
            &[("linuxtv", &actions.linuxtv), ("pcbox", &actions.pcbox)]
        } else if scope == "linuxtv" {
            &[("linuxtv", &actions.linuxtv)]
        } else {
            &[("pcbox", &actions.pcbox)]
        };
        for &(_, mode_map) in modes {
            for (kname, act) in mode_map {
                let matches = act == action || (action == "kodi:ytfree" && act == "kodi:search");
                if matches && !default_keys.contains(kname) {
                    default_keys.push(kname.clone());
                }
            }
        }

        let mut default_scs: Vec<String> = Vec::new();
        for kname in &default_keys {
            if let Some(list) = key_to_scs.get(kname) {
                for sc_hex in list {
                    if !default_scs.contains(sc_hex) {
                        default_scs.push(sc_hex.clone());
                    }
                }
            }
        }
        default_scs.sort_by_key(|sc| {
            let v = parse_u64_auto(sc).unwrap_or(0);
            (u8::from(v <= 0xFFFF), sc.clone())
        });

        let (source, sc_hex, key_name, scancodes_disp) = if let Some(first) = custom_scs.first() {
            let kn = overrides
                .get("scancodes")
                .and_then(|s| s.get(first))
                .and_then(|m| m.get("key_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            ("custom", first.clone(), kn, custom_scs)
        } else if let Some(first) = default_scs.first() {
            ("default", first.clone(), default_keys.join(", "), default_scs)
        } else {
            ("unassigned", String::new(), String::new(), Vec::new())
        };

        rows.push(json!({
            "scope": scope,
            "action": action,
            "i18n_key": i18n_k,
            "label": i18n_lookup(i18n_k, action),
            "source": source,
            "scancode": sc_hex,
            "scancodes": scancodes_disp,
            "key_name": key_name,
        }));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir_core::default_actions;

    #[test]
    fn assigns_enforces_one_to_one_blocks_nav_and_sorts_extended_scancodes() {
        let base = load_overrides_from_str(None);
        let mut sc_tab = HashMap::new();
        sc_tab.insert(0x0040_400b, KEY_UP);
        let r = |sc: &'static str| AssignOverrideReq { scancode_raw: sc, scope: "linuxtv", action: "kodi:disney", keycode: 0, protocol: "nec" };
        let (nav_err, nav_upd) = assign_override_value(&base, &r("0x40400b"), &sc_tab, 1.0);
        assert_eq!(nav_err["blocked_nav"], true);
        assert!(nav_upd.is_none());

        let (ok1, upd1) = assign_override_value(&base, &r("0x404099"), &sc_tab, 10.5);
        assert_eq!(ok1["ok"], true);
        let upd1 = upd1.unwrap();
        let (ok2, upd2) = assign_override_value(&upd1, &r("0x4040aa"), &sc_tab, 11.0);
        assert_eq!(ok2["replaced_scancode"], "0x404099");
        let upd2 = upd2.unwrap();

        let actions = default_actions();
        let sc_list = vec![(0x0142, 60), (0x0040_400d, 60)];
        let rows = build_bindings_state(&actions, &upd2, &sc_list, &|_, fb| fb.to_string());
        let disney = rows.iter().find(|r| r["action"] == "kodi:disney").unwrap();
        assert_eq!(disney["source"], "custom");
        assert_eq!(disney["scancodes"], json!(["0x4040aa"]));
        let dflt = rows.iter().find(|r| r["action"] == "kodi:ytfree").unwrap();
        assert_eq!(dflt["scancode"], "0x40400d");

        let (u_resp, upd3) = unbind_override_value(&upd2, "linuxtv", "kodi:disney");
        assert_eq!(u_resp["removed"], json!(["0x4040aa"]));
        assert_eq!(upd3["bindings"]["linuxtv"], json!({}));
    }
}
