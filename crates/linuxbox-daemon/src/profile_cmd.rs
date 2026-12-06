//! Native profile-query subcommand replacing inline Python JSON queries in appliance-ctl.
#![forbid(unsafe_code)]

use std::fs;
use serde_json::Value;

const DEFAULT_PROFILES_JSON: &str = "/etc/linuxbox/profiles.json";

pub fn query_profiles_json(raw: &str, mode: &str, prof: Option<&str>, field: Option<&str>) -> Result<String, i32> {
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(raw) else {
        return Err(1);
    };
    if mode == "list" {
        let keys: Vec<&str> = root.keys().filter(|k| k.as_str() != "base-desktop").map(String::as_str).collect();
        return Ok(keys.join(" "));
    }
    if mode == "field" {
        let p_id = prof.ok_or(2)?;
        let fld = field.ok_or(2)?;
        let Some(p_obj) = root.get(p_id).and_then(Value::as_object) else {
            return Err(2);
        };
        let str_list = |arr: Option<&Vec<Value>>| -> Vec<String> {
            arr.into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        };
        return match fld {
            "name" => Ok(p_obj.get("name").and_then(Value::as_str).unwrap_or(p_id).to_string()),
            "alpine_pkgs" | "debian_pkgs" => {
                let pkgs = p_obj.get("packages").and_then(Value::as_object);
                let (req_k, opt_k) = if fld == "alpine_pkgs" {
                    ("alpine_required", "alpine_optional")
                } else {
                    ("debian_required", "debian_optional")
                };
                let mut combined = str_list(pkgs.and_then(|m| m.get(req_k)).and_then(Value::as_array));
                combined.extend(str_list(pkgs.and_then(|m| m.get(opt_k)).and_then(Value::as_array)));
                Ok(combined.join(" "))
            }
            "openrc_default" => {
                let svcs = str_list(
                    p_obj.get("openrc").and_then(Value::as_object).and_then(|m| m.get("default")).and_then(Value::as_array),
                );
                Ok(svcs.join(" "))
            }
            _ => Ok(String::new()),
        };
    }
    Err(2)
}

pub fn run(args: &[String]) -> i32 {
    let Some(mode) = args.first().map(String::as_str) else {
        return 2;
    };
    let (prof, field, path) = match mode {
        "list" => (None, None, args.get(1).map_or(DEFAULT_PROFILES_JSON, String::as_str)),
        "field" => (
            args.get(1).map(String::as_str),
            args.get(2).map(String::as_str),
            args.get(3).map_or(DEFAULT_PROFILES_JSON, String::as_str),
        ),
        _ => return 2,
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return 1;
    };
    match query_profiles_json(&raw, mode, prof, field) {
        Ok(out) => {
            println!("{out}");
            0
        }
        Err(rc) => rc,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_list_fields_and_missing_profile() {
        let raw = r#"{
            "base-desktop": {"name": "Base"},
            "hub-sala": {
                "name": "Hub Sala",
                "packages": {
                    "alpine_required": ["avahi"],
                    "alpine_optional": ["mpv"],
                    "debian_required": ["avahi-daemon"],
                    "debian_optional": []
                },
                "openrc": {"default": ["avahi-daemon", "chronyd"]}
            }
        }"#;
        assert_eq!(query_profiles_json(raw, "list", None, None).unwrap(), "hub-sala");
        assert_eq!(query_profiles_json(raw, "field", Some("hub-sala"), Some("name")).unwrap(), "Hub Sala");
        assert_eq!(query_profiles_json(raw, "field", Some("hub-sala"), Some("alpine_pkgs")).unwrap(), "avahi mpv");
        assert_eq!(query_profiles_json(raw, "field", Some("hub-sala"), Some("debian_pkgs")).unwrap(), "avahi-daemon");
        assert_eq!(query_profiles_json(raw, "field", Some("hub-sala"), Some("openrc_default")).unwrap(), "avahi-daemon chronyd");
        assert_eq!(query_profiles_json(raw, "field", Some("unknown"), Some("name")), Err(2));
    }
}
