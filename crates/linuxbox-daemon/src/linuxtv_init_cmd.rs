#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Native `LinuxTV` userdata, skin, add-on settings, SQLite DB, and bytecode bootstrapper.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{RuntimeConfig, atomic_write_file, find_in_path, parse_env_file};
use crate::linuxtv_assets::{
    ESTUARY_HIDE_EMPTY_SETTINGS, FAVOURITE_ADDONS, INPUTSTREAM_ADAPTIVE_SETTINGS_XML,
    OBSOLETE_ADDONS, REMOTE_KEYMAP_XML, YOUTUBE_SETTINGS_XML,
};
use crate::linuxtv_setup_cmd::resolve_default_home;
use crate::linuxtv_ramcache::sync_kodi_ramcache;
use crate::linuxtv_skin_fs::{
    sync_linuxbox_accounts_addon, sync_linuxbox_skin, sync_linuxbox_ytfree_addon,
};
use crate::linuxtv_streaming_sync::{
    sync_addon_xml_settings, sync_addons_db_via_helper, sync_amazon_all, sync_netflix_all,
    sync_slyguy_db, sync_slyguy_perf_patches, sync_youtube_all,
};
use crate::linuxtv_sync::{patch_guisettings_for_home, resolve_kodi_cache_mb};
use crate::linuxtv_widevine::is_root;
use crate::linuxtv_xml_core::{
    build_advanced_settings_xml, build_favourites_xml, build_sources_xml, should_upgrade_existing,
};

struct InitOpts {
    home_dir: Option<PathBuf>,
    force: bool,
    sync_extlinux: bool,
    cma_mb: u32,
    include_linuxtv: bool,
}

fn parse_args(args: &[String]) -> Result<InitOpts, String> {
    let mut opts = InitOpts {
        home_dir: None,
        force: false,
        sync_extlinux: false,
        cma_mb: 128,
        include_linuxtv: false,
    };
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--home" => {
                i += 1;
                let v = args.get(i).ok_or_else(|| "--home requires a directory".to_string())?;
                opts.home_dir = Some(PathBuf::from(v));
            }
            "--force" => opts.force = true,
            "--sync-extlinux" => opts.sync_extlinux = true,
            "--include-linuxtv" => opts.include_linuxtv = true,
            "--cma-mb" => {
                i += 1;
                let v = args.get(i).ok_or_else(|| "--cma-mb requires an integer".to_string())?;
                opts.cma_mb = v.parse::<u32>().unwrap_or(128).clamp(32, 512);
            }
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }
    Ok(opts)
}

fn resolve_addon_icon(home_dir: &Path, addon_id: &str) -> Option<String> {
    let addon_dir = home_dir.join(".kodi/addons").join(addon_id);
    if let Ok(xml) = fs::read_to_string(addon_dir.join("addon.xml"))
        && let Some(a0) = xml.find("<assets>")
        && let Some(i0) = xml[a0..].find("<icon>")
        && let Some(i1) = xml[a0 + i0 + "<icon>".len()..].find("</icon>")
    {
        let rel = xml[a0 + i0 + "<icon>".len()..a0 + i0 + "<icon>".len() + i1].trim();
        let cand = addon_dir.join(rel);
        if !rel.is_empty() && cand.is_file() {
            return Some(cand.to_string_lossy().replace('\\', "/"));
        }
    }
    for fallback in ["icon.png", "resources/icon.png", "resources/media/icon.png"] {
        let cand = addon_dir.join(fallback);
        if cand.is_file() {
            return Some(cand.to_string_lossy().replace('\\', "/"));
        }
    }
    None
}

fn compile_addon_bytecode(home_dir: &Path) -> String {
    if find_in_path("python3").is_none() {
        return "roots=0".to_string();
    }
    let mut compiled = 0usize;
    let sys_addons = Path::new("/usr/share/kodi/addons");
    let user_addons = home_dir.join(".kodi/addons");
    for (dir, require_root) in [(sys_addons, true), (user_addons.as_path(), false)] {
        if !dir.is_dir() || (require_root && !is_root()) {
            continue;
        }
        if let Ok(st) = Command::new("python3")
            .args(["-m", "compileall", "-q", "-o", "0", "-o", "1", "-x", r"diagnose\.py$", dir.to_str().unwrap_or("")])
            .status()
            && st.success()
        {
            compiled += 1;
        }
    }
    format!("roots={compiled}")
}

fn chown_userdata_trees(home_dir: &Path, videos: &Path, music: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if is_root() && let Ok(meta) = fs::metadata(home_dir) {
            let owner = format!("{}:{}", meta.uid(), meta.gid());
            for tree in [home_dir.join(".kodi"), videos.to_path_buf(), music.to_path_buf()] {
                if tree.exists() {
                    let _ = Command::new("chown").args(["-R", &owner, tree.to_str().unwrap_or("")]).status();
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (home_dir, videos, music);
}

pub fn init_userdata(cfg: &RuntimeConfig, home_dir: &Path, force: bool) -> Vec<(String, String)> {
    let userdata = home_dir.join(".kodi/userdata");
    let cdm_dir = home_dir.join(".kodi/cdm");
    let keymaps_dir = userdata.join("keymaps");
    let ia_dir = userdata.join("addon_data/inputstream.adaptive");
    let yt_dir = userdata.join("addon_data/plugin.video.youtube");
    let videos_dir = home_dir.join("Videos");
    let music_dir = home_dir.join("Music");
    for d in [&userdata, &cdm_dir, &keymaps_dir, &ia_dir, &yt_dir, &videos_dir, &music_dir] {
        let _ = fs::create_dir_all(d);
    }

    let env_map = parse_env_file("/etc/linuxbox/runtime.env");
    let cache_mb = resolve_kodi_cache_mb(cfg, &env_map);
    let fav_items: Vec<(String, String, Option<String>)> = cfg
        .constants
        .get("streaming_platforms")
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|item| item.get("favorite").and_then(serde_json::Value::as_bool).unwrap_or(false))
                .filter_map(|item| {
                    let aid = item.get("addon_id").and_then(serde_json::Value::as_str)?.trim();
                    let name = item.get("name").and_then(serde_json::Value::as_str)?.trim();
                    let fav_lbl = item
                        .get("favorite_label")
                        .and_then(serde_json::Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(name);
                    if aid.is_empty() || fav_lbl.is_empty() {
                        return None;
                    }
                    Some((fav_lbl.to_string(), format!("plugin://{aid}/"), resolve_addon_icon(home_dir, aid)))
                })
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            FAVOURITE_ADDONS
                .iter()
                .map(|&(label, aid, url)| (label.to_string(), url.to_string(), resolve_addon_icon(home_dir, aid)))
                .collect()
        });
    let fav_refs: Vec<(&str, &str, Option<&str>)> = fav_items
        .iter()
        .map(|(l, u, ic)| (l.as_str(), u.as_str(), ic.as_deref()))
        .collect();
    let has_disney_icon = fav_items
        .iter()
        .any(|(_, url, ic)| url.contains("slyguy.disney.plus") && ic.is_some());

    sync_userdata_trees(
        cfg,
        home_dir,
        force,
        cache_mb,
        &fav_refs,
        has_disney_icon,
        &userdata,
        &keymaps_dir,
        &ia_dir,
        &yt_dir,
        &videos_dir,
        &music_dir,
    )
}

#[allow(clippy::too_many_arguments)]
fn sync_userdata_trees(
    cfg: &RuntimeConfig,
    home_dir: &Path,
    force: bool,
    cache_mb: u32,
    fav_refs: &[(&str, &str, Option<&str>)],
    has_disney_icon: bool,
    userdata: &Path,
    keymaps_dir: &Path,
    ia_dir: &Path,
    yt_dir: &Path,
    videos_dir: &Path,
    music_dir: &Path,
) -> Vec<(String, String)> {
    let _ = fs::remove_file(keymaps_dir.join("btv_remote.xml"));
    for old_aid in OBSOLETE_ADDONS {
        let old_dir = home_dir.join(".kodi/addons").join(old_aid);
        if fs::symlink_metadata(&old_dir).is_ok_and(|m| m.file_type().is_symlink()) {
            let _ = fs::remove_file(&old_dir);
        } else if old_dir.is_dir() {
            let _ = fs::remove_dir_all(&old_dir);
        }
    }

    let mut summary = Vec::new();
    let targets = [
        ("advancedsettings.xml", userdata.join("advancedsettings.xml"), build_advanced_settings_xml(cache_mb)),
        ("favourites.xml", userdata.join("favourites.xml"), build_favourites_xml(fav_refs)),
        ("sources.xml", userdata.join("sources.xml"), build_sources_xml(&home_dir.to_string_lossy())),
        ("keymaps/linuxbox_remote.xml", keymaps_dir.join("linuxbox_remote.xml"), REMOTE_KEYMAP_XML.to_string()),
        ("inputstream.adaptive/settings.xml", ia_dir.join("settings.xml"), INPUTSTREAM_ADAPTIVE_SETTINGS_XML.to_string()),
        ("plugin.video.youtube/settings.xml", yt_dir.join("settings.xml"), YOUTUBE_SETTINGS_XML.to_string()),
    ];
    for (key, path, content) in targets {
        let keep = path.is_file()
            && !force
            && fs::read_to_string(&path).is_ok_and(|t| !should_upgrade_existing(key, &t, has_disney_icon));
        if keep {
            summary.push((key.to_string(), "kept".to_string()));
        } else {
            let _ = atomic_write_file(&path, content.as_bytes(), 0o644);
            summary.push((key.to_string(), "written".to_string()));
        }
    }

    summary.push(("skin".into(), sync_linuxbox_skin(cfg, home_dir, Path::new("/usr/share/kodi/addons/skin.estuary"), force).into()));
    let skin_perf = if home_dir.join(".kodi/addons/skin.linuxbox/addon.xml").is_file() {
        sync_addon_xml_settings(
            &home_dir.join(".kodi/userdata/addon_data/skin.linuxbox/settings.xml"),
            "<settings>",
            &[("no_slide_animations", "type", "bool", "true")],
            false,
        )
    } else {
        "absent"
    };
    summary.push(("skin_perf".into(), skin_perf.into()));
    summary.push(("accounts_addon".into(), sync_linuxbox_accounts_addon(home_dir, force).into()));
    summary.push(("ytfree_addon".into(), sync_linuxbox_ytfree_addon(home_dir, force).into()));

    let est_pairs: Vec<(&str, &str, &str, &str)> = ESTUARY_HIDE_EMPTY_SETTINGS.iter().map(|&k| (k, "type", "bool", "true")).collect();
    summary.push(("estuary_settings".into(), sync_addon_xml_settings(&home_dir.join(".kodi/userdata/addon_data/skin.estuary/settings.xml"), "<settings>", &est_pairs, false).into()));
    summary.push(("slyguy_settings".into(), sync_slyguy_db(home_dir)));
    summary.push(("slyguy_perf".into(), sync_slyguy_perf_patches(home_dir).into()));
    summary.push(("netflix_settings".into(), sync_netflix_all(home_dir).into()));
    summary.push(("youtube_settings".into(), sync_youtube_all(home_dir).into()));
    summary.push(("amazon_settings".into(), sync_amazon_all(home_dir).into()));
    summary.push(("guisettings".into(), patch_guisettings_for_home(cfg, home_dir).into()));
    summary.push(("addons_db".into(), sync_addons_db_via_helper(home_dir)));
    summary.push(("bytecode".into(), compile_addon_bytecode(home_dir)));
    summary.push(("ramcache".into(), sync_kodi_ramcache(cfg, home_dir).into()));

    chown_userdata_trees(home_dir, videos_dir, music_dir);
    summary
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let Ok(opts) = crate::common_cfg::parse_cli_opts(parse_args(args)) else {
        return 2;
    };
    if opts.sync_extlinux {
        let mut ext_args = vec!["--cma-mb".to_string(), opts.cma_mb.to_string()];
        if opts.include_linuxtv {
            ext_args.push("--include-linuxtv".to_string());
        }
        let rc = crate::extlinux_cmd::run(cfg, &ext_args);
        if rc != 0 || opts.home_dir.is_none() {
            return rc;
        }
    }
    let home = opts.home_dir.unwrap_or_else(resolve_default_home);
    let results = init_userdata(cfg, &home, opts.force);
    let summary = results.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(", ");
    println!("OK: LinuxTV userdata in {} ({summary})", home.join(".kodi/userdata").display());
    0
}
