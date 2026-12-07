//! Imperative patch applicators for locale, keymap, timezone, and TV display settings.

use serde_json::{Map, Value};

use crate::common::{RuntimeConfig, atomic_write_file, kodi_jsonrpc};
use crate::ir_mouse_cfg_core::{ir_mouse_settings_json, normalize_sensitivity};
use crate::web_settings::{
    XORG_KBD_CONF_PATH, build_settings_status, load_ir_mouse_settings, run_cmd,
    update_runtime_env_file,
};
use crate::web_settings_core::{
    ALLOWED_LOCALES, ALLOWED_TIMEZONES, find_keymap, render_xorg_keyboard_conf,
};

fn apply_locale(cfg: &RuntimeConfig, lc: &Map<String, Value>) -> Result<(), String> {
    let mut updates: Vec<(&str, String)> = Vec::new();
    let mut next_loc: Option<String> = None;
    if let Some(loc) = lc.get("locale").and_then(Value::as_str).map(str::trim) {
        if !ALLOWED_LOCALES.iter().any(|&(k, _)| k == loc) {
            return Err(format!("Unsupported locale: {loc}"));
        }
        let _ = atomic_write_file("/etc/locale.conf", format!("LANG={loc}\n").as_bytes(), 0o644);
        updates.push(("LINUXBOX_LOCALE", loc.to_string()));
        next_loc = Some(loc.to_string());
    }
    if let Some(km) = lc
        .get("keymap")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
    {
        let Some((_, cons, _)) = find_keymap(&km) else {
            return Err(format!("Unsupported keymap: {km}"));
        };
        let _ = atomic_write_file("/etc/vconsole.conf", format!("KEYMAP=\"{cons}\"\n").as_bytes(), 0o644);
        let _ = atomic_write_file(XORG_KBD_CONF_PATH, render_xorg_keyboard_conf(&km).as_bytes(), 0o644);
        let xauth = format!("/home/{}/.Xauthority", cfg.user);
        let _ = run_cmd(
            &[
                "su-exec",
                &cfg.user,
                "env",
                "DISPLAY=:0",
                &format!("XAUTHORITY={xauth}"),
                "setxkbmap",
                "-layout",
                &km,
            ],
            None,
        );
        updates.push(("LINUXBOX_KEYMAP_X11", km));
        updates.push(("LINUXBOX_KEYMAP_CONSOLE", cons.to_string()));
    }
    if let Some(tz) = lc.get("timezone").and_then(Value::as_str).map(str::trim) {
        if !ALLOWED_TIMEZONES.contains(&tz) {
            return Err(format!("Unsupported timezone: {tz}"));
        }
        #[cfg(unix)]
        if std::path::Path::new(&format!("/usr/share/zoneinfo/{tz}")).exists() {
            let _ = std::fs::remove_file("/etc/localtime.tmp");
            if std::os::unix::fs::symlink(format!("/usr/share/zoneinfo/{tz}"), "/etc/localtime.tmp").is_ok() {
                let _ = std::fs::rename("/etc/localtime.tmp", "/etc/localtime");
            }
        }
        let _ = atomic_write_file("/etc/timezone", format!("{tz}\n").as_bytes(), 0o644);
    }
    if !updates.is_empty() {
        let refs: Vec<(&str, &str)> = updates.iter().map(|(k, v)| (*k, v.as_str())).collect();
        update_runtime_env_file(cfg, &refs);
    }
    if let Some(loc_val) = next_loc {
        let mut refreshed = cfg.clone();
        refreshed.locale.clone_from(&loc_val);
        let home = std::path::PathBuf::from(format!("/home/{}", cfg.user));
        let _ = crate::linuxtv_sync::patch_guisettings_for_home(&refreshed, &home);
        let (k_lang, k_country, sub_lang, h24, temp) =
            crate::linuxtv_sync::resolve_kodi_locale_spec(&loc_val, &home);
        let mut rpc_pairs = vec![
            ("locale.country", serde_json::json!(k_country)),
            ("locale.use24hourclock", serde_json::json!(h24)),
            ("locale.temperatureunit", serde_json::json!(temp)),
            ("locale.subtitlelanguage", serde_json::json!(sub_lang)),
            ("locale.audiolanguage", serde_json::json!(sub_lang)),
            ("subtitles.parsecaptions", serde_json::json!(true)),
        ];
        if let Some(kl) = k_lang {
            rpc_pairs.insert(0, ("locale.language", serde_json::json!(kl)));
        }
        for (sid, val_json) in rpc_pairs {
            let _ = kodi_jsonrpc(
                &cfg.kodi_rpc_host,
                cfg.kodi_rpc_port,
                "Settings.SetSettingValue",
                Some(serde_json::json!({"setting": sid, "value": val_json})),
                500,
            );
        }
        let _ = kodi_jsonrpc(
            &cfg.kodi_rpc_host,
            cfg.kodi_rpc_port,
            "Settings.SetSettingValue",
            Some(serde_json::json!({"setting": "subtitles.languages", "value": [sub_lang]})),
            500,
        );
    }
    Ok(())
}

fn apply_mouse(cfg: &RuntimeConfig, m: &Map<String, Value>) -> Result<(), String> {
    let mut cur = load_ir_mouse_settings(cfg);
    if let Some(sens) = m.get("sensitivity").and_then(Value::as_str) {
        cur.sensitivity = normalize_sensitivity(sens).to_string();
    }
    if let Some(hold) = m.get("ok_hold_right_click").and_then(Value::as_bool) {
        cur.ok_hold_right_click = hold;
    }
    let body = serde_json::to_string_pretty(&ir_mouse_settings_json(&cur))
        .map_err(|e| format!("Failed encoding mouse settings: {e}"))?
        + "\n";
    atomic_write_file(&cfg.ir_mouse_path, body.as_bytes(), 0o644)
        .map_err(|e| format!("Failed writing {}: {e}", cfg.ir_mouse_path))?;
    let _ = run_cmd(&["pkill", "-HUP", "-f", "linuxbox-daemon ir-daemon"], None);
    Ok(())
}

pub fn apply_settings_patch(cfg: &RuntimeConfig, patch: &Map<String, Value>) -> Result<Value, String> {
    if let Some(lc) = patch.get("locale").and_then(Value::as_object) {
        apply_locale(cfg, lc)?;
    }
    if let Some(dp) = patch.get("display").and_then(Value::as_object) {
        crate::display_ctl::apply_display_patch(cfg, dp)?;
    }
    if let Some(mp) = patch.get("mouse").and_then(Value::as_object) {
        apply_mouse(cfg, mp)?;
    }
    Ok(build_settings_status(cfg))
}
