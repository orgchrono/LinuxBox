//! Streaming platform detection and SQLite RO queries for Account Hub.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::accounts_core::{
    STREAMING_SERVICES, build_youtube_auth_state, parse_youtube_settings_xml, unquote_json_scalar,
};
use crate::common::RuntimeConfig;
use crate::sqlite_ro_core::read_table_rows;

pub fn read_sqlite_table_ro(db_path: &Path, table: &str) -> Vec<BTreeMap<String, String>> {
    let Ok(db_bytes) = fs::read(db_path) else { return Vec::new() };
    let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
    let wal_bytes = fs::read(&wal_path).ok();
    read_table_rows(&db_bytes, wal_bytes.as_deref(), table)
}

fn read_slyguy_kv_ro(db_path: &Path, addon_id: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for row in read_sqlite_table_ro(db_path, "settings") {
        if row.get("addon_id").map(String::as_str) == Some(addon_id)
            && let Some(k) = row.get("key")
        {
            out.insert(k.clone(), row.get("value").cloned().unwrap_or_default());
        }
    }
    out
}

pub fn youtube_auth_state(home_dir: &Path) -> Value {
    let yt_dir = home_dir.join(".kodi/userdata/addon_data/plugin.video.youtube");
    let s_keys = fs::read_to_string(yt_dir.join("settings.xml"))
        .map_or_default(|s| parse_youtube_settings_xml(&s));
    let j_keys = fs::read_to_string(yt_dir.join("api_keys.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("keys")?.get("user").cloned())
        .map_or_default(|u| (
            u.get("api_key").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            u.get("client_id").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            u.get("client_secret").and_then(Value::as_str).unwrap_or("").trim().to_string(),
        ));
    let am = fs::read_to_string(yt_dir.join("access_manager.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    build_youtube_auth_state(s_keys, j_keys, am.as_ref())
}

pub fn netflix_authkey_path(home_dir: &Path) -> PathBuf {
    home_dir.join(".kodi/userdata/addon_data/plugin.video.netflix/NFAuthenticationKey.key")
}

pub fn has_netflix_authkey(home_dir: &Path) -> bool {
    let p = netflix_authkey_path(home_dir);
    p.is_file() && fs::metadata(&p).is_ok_and(|m| m.len() >= 16)
}

pub fn detect_streaming_services_with_cfg(cfg: &RuntimeConfig, home_dir: &Path) -> Vec<Value> {
    let addons = home_dir.join(".kodi/addons");
    let addon_data = home_dir.join(".kodi/userdata/addon_data");
    let sly_db = addon_data.join("script.module.slyguy/settings.db");
    let yt_state = youtube_auth_state_with_cfg(cfg, home_dir);
    let nf_authkey = has_netflix_authkey(home_dir);

    STREAMING_SERVICES.iter().map(|svc| {
        let installed = addons.join(svc.addon_id).join("addon.xml").is_file() || addons.join(svc.addon_id).is_dir();
        let (mut connected, mut account_label, mut detail) = (false, String::new(), String::new());
        let mut status = if installed { "disconnected" } else { "not_installed" };
        let disp_name = if svc.id == "ytfree" {
            cfg.i18n_msg("accounts", "ytfree_title", svc.name)
        } else {
            svc.name.to_string()
        };

        if installed {
            if svc.id == "youtube" {
                status = yt_state.get("status").and_then(Value::as_str).unwrap_or("api_missing");
                connected = status == "connected"
                    || yt_state.get("oauth_ready").and_then(Value::as_bool).unwrap_or(false);
                account_label = yt_state.get("user_name").and_then(Value::as_str).unwrap_or("").into();
                detail = yt_state.get("summary").and_then(Value::as_str).unwrap_or("").into();
            } else if svc.auth_kind == "free" {
                status = "free";
                detail = if svc.id == "ytfree" {
                    cfg.i18n_msg("accounts", "free_no_api", "No Google account / API required")
                } else {
                    cfg.i18n_msg("accounts", "free_no_login", "Free without login")
                };
            } else if svc.id == "disney" || svc.id == "max" || svc.id == "paramount" {
                let kv = read_slyguy_kv_ro(&sly_db, svc.addon_id);
                let tok = unquote_json_scalar(kv.get("userdata_access_token").map_or("", String::as_str));
                let rtok = unquote_json_scalar(kv.get("userdata_refresh_token").map_or("", String::as_str));
                let ck = unquote_json_scalar(kv.get("userdata_auth_cookies").map_or("", String::as_str));
                let uid = unquote_json_scalar(kv.get("userdata_user_id").map_or("", String::as_str));
                connected = match svc.id {
                    "disney" => !tok.is_empty() || !rtok.is_empty(),
                    "max" => !tok.is_empty(),
                    _ => !ck.is_empty() || !uid.is_empty(),
                };
                if connected {
                    account_label = unquote_json_scalar(
                        kv.get("userdata_profile")
                            .or_else(|| kv.get("userdata_profile_name"))
                            .or_else(|| kv.get("userdata_username"))
                            .map_or("", String::as_str),
                    );
                }
                status = if connected { "connected" } else { "disconnected" };
            } else if svc.id == "netflix" {
                let nf_db = addon_data.join(svc.addon_id).join("database/nf_local.sqlite3");
                let profs = read_sqlite_table_ro(&nf_db, "profiles");
                let sess = read_sqlite_table_ro(&nf_db, "session");
                connected = !profs.is_empty() || !sess.is_empty();
                if let Some(first) = profs.first() {
                    account_label = first.get("ProfileName").cloned().unwrap_or_default();
                }
                status = if connected { "connected" } else { "disconnected" };
                if !connected && nf_authkey {
                    detail = cfg.i18n_msg("accounts", "nf_authkey_ready", "NFAuthenticationKey.key staged");
                }
            } else if svc.id == "prime" {
                let acc = addon_data.join(svc.addon_id).join("config/accounts.lst");
                if let Ok(raw) = fs::read_to_string(&acc)
                    && let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(&raw)
                {
                    for e in entries {
                        let is_truthy = |v: &Value| match v {
                            Value::Null => false,
                            Value::Bool(b) => *b,
                            Value::String(s) => !s.is_empty(),
                            Value::Array(a) => !a.is_empty(),
                            Value::Object(m) => !m.is_empty(),
                            Value::Number(_) => true,
                        };
                        if e.get("cookie").is_some_and(is_truthy) || e.get("token").is_some_and(is_truthy) {
                            connected = true;
                            account_label = e.get("name").and_then(Value::as_str).unwrap_or("").trim().into();
                            break;
                        }
                    }
                }
                status = if connected { "connected" } else { "disconnected" };
            }
        }
        let mut obj = json!({
            "id": svc.id, "name": disp_name, "addon_id": svc.addon_id, "auth_kind": svc.auth_kind,
            "category": svc.category, "installed": installed, "connected": connected, "status": status,
            "account_label": account_label, "detail": detail, "login_builtin": svc.login_builtin, "open_builtin": svc.open_builtin,
        });
        if svc.id == "youtube" && installed { obj["youtube_state"] = yt_state.clone(); }
        if svc.id == "netflix" && installed { obj["authkey_present"] = json!(nf_authkey); }
        obj
    }).collect()
}

pub fn youtube_auth_state_with_cfg(cfg: &RuntimeConfig, home_dir: &Path) -> Value {
    let mut state = youtube_auth_state(home_dir);
    let status = state.get("status").and_then(Value::as_str).unwrap_or("api_missing").to_string();
    let api_ready = state.get("api_v3_ready").and_then(Value::as_bool).unwrap_or(false);
    let next_slot = state.get("next_slot").and_then(Value::as_str).unwrap_or("");
    let step_total = state.get("step_total").and_then(Value::as_u64).unwrap_or(0);
    if !next_slot.is_empty() && step_total > 0 {
        let slot_label = match next_slot {
            "tv" => cfg.i18n_msg("accounts", "yt_slot_tv", "YouTube on TV"),
            "user" => cfg.i18n_msg("accounts", "yt_slot_user", "Personal Google API (YouTube)"),
            "vr" => cfg.i18n_msg("accounts", "yt_slot_vr", "YouTube VR"),
            _ => String::new(),
        };
        if !slot_label.is_empty() {
            let tmpl = cfg.i18n_msg("accounts", "yt_step_label", "Step 1/{total}: {slot}");
            state["step_label"] = json!(tmpl.replace("{total}", &step_total.to_string()).replace("{slot}", &slot_label));
        }
    }
    let summary = match status.as_str() {
        "connected" => cfg.i18n_msg("accounts", "yt_status_connected", "API v3 + TV + User + VR active"),
        "ready_for_oauth" => cfg.i18n_msg("accounts", "yt_status_ready", "API v3 ready — authorize OAuth"),
        "api_missing" => cfg.i18n_msg("accounts", "yt_status_missing", "Google API v3 not configured (or use YouTube Free)"),
        _ if !api_ready => {
            let tv = state.get("slots").and_then(|s| s.get("tv")).and_then(Value::as_bool).unwrap_or(false);
            let vr = state.get("slots").and_then(|s| s.get("vr")).and_then(Value::as_bool).unwrap_or(false);
            let act: Vec<&str> = [("TV", tv), ("VR", vr)].into_iter().filter_map(|(k, b)| b.then_some(k)).collect();
            let slots_str = if act.is_empty() { cfg.i18n_msg("accounts", "yt_no_login", "no login") } else { act.join("/") };
            cfg.i18n_msg("accounts", "yt_status_partial_no_api", "Partial ({slots} — missing Google API v3 key)")
                .replace("{slots}", &slots_str)
        }
        _ => {
            let miss: Vec<&str> = state.get("missing_slots").and_then(Value::as_array)
                .map_or_default(|a| a.iter().filter_map(Value::as_str).collect());
            cfg.i18n_msg("accounts", "yt_status_partial_oauth", "Partial (API v3 ready — missing OAuth: {missing})")
                .replace("{missing}", &miss.join(", "))
        }
    };
    state["summary"] = json!(summary);
    state
}
