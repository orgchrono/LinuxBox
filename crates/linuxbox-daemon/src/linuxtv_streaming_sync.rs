#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Streaming add-on settings (`XML` + `linuxbox-kodi-db`) and WAL/Addons33 synchronization.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::common::atomic_write_file;
use crate::linuxtv_assets::{NETFLIX_VIEWMODE_KEYS, OBSOLETE_ADDONS, SYSTEM_BINARY_ADDONS};
use crate::linuxtv_xml_core::{
    format_utc_timestamp, patch_disney_api_py, patch_kodi_settings_xml,
    patch_netflix_credentials_py, patch_slyguy_player_py, patch_slyguy_plugin_py,
    patch_slyguy_proxy_py, patch_youtube_settings_xml,
};
use crate::linuxtv_youtube_core::{
    patch_youtube_data_client_py, patch_youtube_login_client_py, patch_youtube_provider_py,
    patch_youtube_strings_po, patch_youtube_xbmc_context_py, patch_youtube_yt_login_py,
};

const KODI_DB_BIN: &str = "/usr/local/bin/linuxbox-kodi-db";

fn has_vpu_ffmpeg() -> bool {
    Path::new("/usr/local/lib/linuxbox-ffmpeg-v4l2request/libavcodec.so.60").is_file()
        || Path::new("/usr/local/lib/btv-ffmpeg-v4l2request/libavcodec.so.60").is_file()
}

pub(crate) fn sync_addon_xml_settings(
    path: &Path,
    default_header: &str,
    updates: &[(&str, &str, &str, &str)],
    must_exist: bool,
) -> &'static str {
    let existed = path.is_file();
    if must_exist && !existed {
        return "absent";
    }
    let existing = fs::read_to_string(path).ok();
    let (patched, changed) = patch_kodi_settings_xml(existing.as_deref(), default_header, updates);
    if !changed {
        return "kept";
    }
    if atomic_write_file(path, patched.as_bytes(), 0o644).is_err() {
        return "err";
    }
    if existed { "patched" } else { "written" }
}

pub(crate) fn sync_netflix_all(home_dir: &Path) -> &'static str {
    let cred_p = home_dir.join(".kodi/addons/plugin.video.netflix/resources/lib/common/credentials.py");
    if let Ok(raw) = fs::read_to_string(&cred_p)
        && let Some(patched) = patch_netflix_credentials_py(&raw)
    {
        let _ = atomic_write_file(&cred_p, patched.as_bytes(), 0o644);
    }
    let settings_p = home_dir.join(".kodi/userdata/addon_data/plugin.video.netflix/settings.xml");
    let mut pairs: Vec<(&str, &str, &str, &str)> = vec![
        ("customview", "default", "false", "true"),
        ("enable_vp9_profiles", "default", "false", "true"),
    ];
    for &k in NETFLIX_VIEWMODE_KEYS {
        pairs.push((k, "default", "false", "500"));
    }
    if has_vpu_ffmpeg() {
        pairs.push(("enable_hevc_profiles", "default", "false", "true"));
    }
    sync_addon_xml_settings(&settings_p, "<settings version=\"2\">", &pairs, true)
}

type PyPatcher = fn(&str) -> Option<String>;

fn patch_py_files(base: &Path, items: &[(&str, PyPatcher)]) -> (u8, u8) {
    let (mut patched, mut kept) = (0u8, 0u8);
    for &(rel, patcher) in items {
        let p = base.join(rel);
        let Ok(raw) = fs::read_to_string(&p) else { continue };
        if let Some(next) = patcher(&raw) {
            if atomic_write_file(&p, next.as_bytes(), 0o644).is_ok() { patched += 1; }
        } else { kept += 1; }
    }
    (patched, kept)
}

pub(crate) fn sync_youtube_all(home_dir: &Path) -> &'static str {
    let settings_p = home_dir.join(".kodi/userdata/addon_data/plugin.video.youtube/settings.xml");
    let mut res = "absent";
    if let Ok(raw) = fs::read_to_string(&settings_p) {
        let (patched, changed) = patch_youtube_settings_xml(&raw);
        res = if !changed { "kept" } else if atomic_write_file(&settings_p, patched.as_bytes(), 0o644).is_ok() { "patched" } else { "err" };
    }
    let yt_addon = home_dir.join(".kodi/addons/plugin.video.youtube/resources");
    let (patched_py, _) = patch_py_files(&yt_addon, &[
        ("lib/youtube_plugin/youtube/helper/yt_login.py", patch_youtube_yt_login_py),
        ("lib/youtube_plugin/youtube/client/login_client.py", patch_youtube_login_client_py),
        ("lib/youtube_plugin/youtube/client/data_client.py", patch_youtube_data_client_py),
        ("lib/youtube_plugin/youtube/provider.py", patch_youtube_provider_py),
        ("lib/youtube_plugin/kodion/context/xbmc/xbmc_context.py", patch_youtube_xbmc_context_py),
    ]);
    if patched_py > 0 && res != "err" { res = "patched"; }
    for lang in ["pt_br", "es_es", "en_us"] {
        let po_p = yt_addon.join(format!("language/resource.language.{lang}/strings.po"));
        if let Ok(raw) = fs::read_to_string(&po_p) && let Some(next) = patch_youtube_strings_po(&raw, lang) {
            let _ = atomic_write_file(&po_p, next.as_bytes(), 0o644);
        }
    }
    res
}

pub(crate) fn sync_amazon_all(home_dir: &Path) -> &'static str {
    let settings_p = home_dir.join(".kodi/userdata/addon_data/plugin.video.amazon-test/settings.xml");
    if !settings_p.is_file() && !home_dir.join(".kodi/addons/plugin.video.amazon-test").is_dir() {
        return "absent";
    }
    let pairs = [
        ("pv_episode_thumbnails", "default", "false", "true"),
        ("useshowfanart", "default", "false", "true"),
        ("viewenable", "default", "false", "true"),
        ("movieview", "default", "false", "6"),
        ("showview", "default", "false", "6"),
        ("seasonview", "default", "false", "6"),
        ("episodeview", "default", "false", "6"),
    ];
    sync_addon_xml_settings(&settings_p, "<settings version=\"2\">", &pairs, false)
}

pub(crate) fn sync_slyguy_perf_patches(home_dir: &Path) -> &'static str {
    let (patched, kept) = patch_py_files(
        home_dir,
        &[
            (".kodi/addons/script.module.slyguy/resources/lib/proxy.py", patch_slyguy_proxy_py),
            (".kodi/addons/slyguy.disney.plus/resources/lib/api.py", patch_disney_api_py),
            (".kodi/addons/script.module.slyguy/resources/modules/slyguy/plugin.py", patch_slyguy_plugin_py),
            (".kodi/addons/script.module.slyguy/resources/lib/player.py", patch_slyguy_player_py),
        ],
    );
    if patched > 0 { "patched" } else if kept > 0 { "kept" } else { "absent" }
}

fn run_kodi_db(args: &[String]) -> Option<String> {
    if !Path::new(KODI_DB_BIN).is_file() {
        return None;
    }
    let out = Command::new(KODI_DB_BIN).args(args).output().ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        None
    }
}

fn dir_has_file(dir: &Path, pred: impl Fn(&str) -> bool) -> bool {
    let Ok(rd) = fs::read_dir(dir) else { return false };
    rd.flatten().any(|e| {
        e.path().is_file()
            && e.file_name().to_str().is_some_and(|n| !n.starts_with('.') && pred(n))
    })
}

fn is_amazon_configured(home_dir: &Path) -> bool {
    let base = home_dir.join(".kodi/userdata/addon_data/plugin.video.amazon-test");
    let is_session_file = |n: &str| {
        let low = n.to_ascii_lowercase();
        low.contains("cookie")
            || low.contains("account")
            || low.contains("token")
            || low.contains("session")
            || Path::new(n).extension().is_some_and(|e| e.eq_ignore_ascii_case("lst"))
    };
    dir_has_file(&base.join("config"), is_session_file) || dir_has_file(&base, is_session_file)
}

fn is_netflix_configured(home_dir: &Path) -> bool {
    let base = home_dir.join(".kodi/userdata/addon_data/plugin.video.netflix");
    if dir_has_file(&base, |n| {
        let low = n.to_ascii_lowercase();
        low.contains("cookie") || low.contains("authkey") || low.contains("authenticationkey")
    }) {
        return true;
    }
    let nf_db = base.join("database/nf_local.sqlite3");
    nf_db.is_file()
        && run_kodi_db(&["has-netflix-session".into(), nf_db.to_string_lossy().into_owned()])
            .as_deref()
            == Some("1")
}

fn xml_setting_nonempty(xml: &str, key: &str) -> bool {
    let needle = format!("id=\"{key}\"");
    let Some(pos) = xml.find(&needle) else { return false };
    let rest = &xml[pos + needle.len()..];
    let Some(gt) = rest.find('>') else { return false };
    if gt > 0 && rest[..gt].ends_with('/') {
        return false;
    }
    let after = &rest[gt + 1..];
    after.find("</setting>").is_some_and(|end| !after[..end].trim().is_empty())
}

fn xml_has_youtube_key(home_dir: &Path) -> bool {
    let p = home_dir.join(".kodi/userdata/addon_data/plugin.video.youtube/settings.xml");
    fs::read_to_string(p).is_ok_and(|xml| xml_setting_nonempty(&xml, "youtube.api.key"))
}

fn json_has_api_key(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Object(m) => {
            m.get("api_key").and_then(|s| s.as_str()).is_some_and(|s| !s.trim().is_empty())
                || m.values().any(json_has_api_key)
        }
        _ => false,
    }
}

fn is_youtube_api_configured(home_dir: &Path) -> bool {
    if xml_has_youtube_key(home_dir) {
        return true;
    }
    let yt_dir = home_dir.join(".kodi/userdata/addon_data/plugin.video.youtube");
    if fs::read_to_string(yt_dir.join("api_keys.json")).ok().and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok()).is_some_and(|v| json_has_api_key(&v)) {
        return true;
    }
    let Ok(raw) = fs::read_to_string(yt_dir.join("access_manager.json")) else { return false };
    raw.split("\"access_token\"").nth(1).and_then(|s| s.split('"').nth(1)).is_some_and(|tok| tok.split('|').any(|p| !p.trim().is_empty()))
}

fn is_iptvsimple_configured(home_dir: &Path) -> bool {
    let p = home_dir.join(".kodi/userdata/addon_data/pvr.iptvsimple/instance-settings-1.xml");
    fs::read_to_string(&p).is_ok_and(|xml| xml_setting_nonempty(&xml, "m3uUrl") || xml_setting_nonempty(&xml, "m3uPath"))
}

fn is_deferred_unconfigured_addon(home_dir: &Path, aid: &str) -> bool {
    match aid {
        "plugin.video.amazon-test" => !is_amazon_configured(home_dir),
        "plugin.video.netflix" => !is_netflix_configured(home_dir),
        "plugin.video.youtube" => !is_youtube_api_configured(home_dir),
        "pvr.iptvsimple" => !is_iptvsimple_configured(home_dir),
        _ => false,
    }
}

pub(crate) fn sync_slyguy_db(home_dir: &Path) -> String {
    let db_p = home_dir.join(".kodi/userdata/addon_data/script.module.slyguy/settings.db");
    if !db_p.is_file() {
        return "absent".to_string();
    }
    let vpu = if has_vpu_ffmpeg() { "1" } else { "0" };
    run_kodi_db(&["slyguy".into(), db_p.to_string_lossy().into_owned(), vpu.into()])
        .unwrap_or_else(|| "skipped".to_string())
}

pub(crate) fn sync_addons_db_via_helper(home_dir: &Path) -> String {
    let db_dir = home_dir.join(".kodi/userdata/Database");
    let mut wal_args = vec!["wal".to_string()];
    let mut video_dbs = Vec::new();
    for name in ["Addons33.db", "Textures13.db", "ViewModes6.db"] {
        let p = db_dir.join(name);
        if p.is_file() {
            wal_args.push(p.to_string_lossy().into_owned());
        }
    }
    if let Ok(rd) = fs::read_dir(&db_dir) {
        for ent in rd.flatten() {
            if let Some(n) = ent.file_name().to_str()
                && n.starts_with("MyVideos")
                && Path::new(n).extension().is_some_and(|e| e.eq_ignore_ascii_case("db"))
            {
                let vp = ent.path().to_string_lossy().into_owned();
                wal_args.push(vp.clone());
                video_dbs.push(vp);
            }
        }
    }
    let sg_db = home_dir.join(".kodi/userdata/addon_data/script.module.slyguy/settings.db");
    if sg_db.is_file() {
        wal_args.push(sg_db.to_string_lossy().into_owned());
    }
    if wal_args.len() > 1 {
        let _ = run_kodi_db(&wal_args);
    }
    for vdb in video_dbs {
        let _ = run_kodi_db(&["clean-sd-flags".into(), vdb]);
    }

    let addons_db = db_dir.join("Addons33.db");
    if !addons_db.is_file() {
        return "absent".to_string();
    }
    let mut target_ids: Vec<String> = Vec::new();
    for &aid in SYSTEM_BINARY_ADDONS {
        if Path::new("/usr/share/kodi/addons").join(aid).join("addon.xml").is_file()
            || home_dir.join(".kodi/addons").join(aid).join("addon.xml").is_file()
        {
            target_ids.push(aid.to_string());
        }
    }
    if let Ok(rd) = fs::read_dir(home_dir.join(".kodi/addons")) {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let n = e.file_name().to_str()?.to_string();
                if p.is_dir() && !OBSOLETE_ADDONS.contains(&n.as_str()) && p.join("addon.xml").is_file() {
                    Some(n)
                } else {
                    None
                }
            })
            .collect();
        names.sort();
        for n in names {
            if !target_ids.contains(&n) {
                target_ids.push(n);
            }
        }
    }
    let mut enable_ids = Vec::new();
    let mut disable_ids = Vec::new();
    for aid in target_ids {
        if is_deferred_unconfigured_addon(home_dir, &aid) {
            disable_ids.push(aid);
        } else {
            enable_ids.push(aid);
        }
    }
    if enable_ids.is_empty() && disable_ids.is_empty() {
        return "none".to_string();
    }
    let now_secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let mut cmd_args = vec![
        "addons".to_string(),
        addons_db.to_string_lossy().into_owned(),
        format_utc_timestamp(now_secs),
    ];
    cmd_args.extend(enable_ids);
    if !disable_ids.is_empty() {
        cmd_args.push("--disable".to_string());
        cmd_args.extend(disable_ids);
    }
    run_kodi_db(&cmd_args).unwrap_or_else(|| "skipped".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfigured_heavy_addons_are_deferred_without_touching_accounts() {
        let base = std::env::temp_dir().join("lb_defer_addons_test");
        let _ = fs::remove_dir_all(&base);
        let amz_cfg = base.join(".kodi/userdata/addon_data/plugin.video.amazon-test/config");
        let nf_dir = base.join(".kodi/userdata/addon_data/plugin.video.netflix");
        let pvr_dir = base.join(".kodi/userdata/addon_data/pvr.iptvsimple");
        fs::create_dir_all(&amz_cfg).unwrap();
        fs::create_dir_all(&nf_dir).unwrap();
        fs::create_dir_all(&pvr_dir).unwrap();
        fs::write(amz_cfg.join("proxyaddress"), b"127.0.0.1:40795").unwrap();
        fs::write(amz_cfg.join("loginlock"), b"0").unwrap();
        fs::write(amz_cfg.join("deviceid"), b"anon-id").unwrap();
        fs::write(
            pvr_dir.join("instance-settings-1.xml"),
            "<settings><setting id=\"m3uUrl\" default=\"true\" /></settings>\n",
        )
        .unwrap();

        assert!(!is_amazon_configured(&base));
        assert!(!is_netflix_configured(&base));
        assert!(!is_youtube_api_configured(&base));
        assert!(!is_iptvsimple_configured(&base));
        assert!(is_deferred_unconfigured_addon(&base, "plugin.video.amazon-test"));
        assert!(is_deferred_unconfigured_addon(&base, "plugin.video.netflix"));
        assert!(is_deferred_unconfigured_addon(&base, "plugin.video.youtube"));
        assert!(is_deferred_unconfigured_addon(&base, "pvr.iptvsimple"));
        assert!(!is_deferred_unconfigured_addon(&base, "script.module.slyguy"));

        let yt_dir = base.join(".kodi/userdata/addon_data/plugin.video.youtube");
        fs::create_dir_all(&yt_dir).unwrap();
        fs::write(yt_dir.join("access_manager.json"), b"{\"access_token\":\"keep\"}").unwrap();
        fs::write(amz_cfg.join("accounts.lst"), b"saved").unwrap();
        fs::write(base.join(".kodi/userdata/addon_data/plugin.video.netflix/NFAuthenticationKey.key"), b"key").unwrap();
        fs::write(
            yt_dir.join("settings.xml"),
            "<settings version=\"2\"><setting id=\"youtube.api.key\" default=\"false\">AIzaTestKey1234567890</setting></settings>\n",
        )
        .unwrap();
        fs::write(
            pvr_dir.join("instance-settings-1.xml"),
            "<settings><setting id=\"m3uUrl\">http://example.com/list.m3u</setting></settings>\n",
        )
        .unwrap();
        assert!(is_amazon_configured(&base));
        assert!(is_netflix_configured(&base));
        assert!(is_youtube_api_configured(&base));
        assert!(is_iptvsimple_configured(&base));
        assert!(!is_deferred_unconfigured_addon(&base, "plugin.video.youtube"));
        assert_eq!(fs::read_to_string(yt_dir.join("access_manager.json")).unwrap(), "{\"access_token\":\"keep\"}");
        let _ = fs::remove_dir_all(&base);
    }
}
