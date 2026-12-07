#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Materializes `skin.linuxbox`, `service.linuxbox.accounts`, and `plugin.video.linuxbox.ytfree`.

use std::fs;
use std::path::Path;

use crate::common::{RuntimeConfig, atomic_write_file};
use crate::linuxtv_assets::{
    ACCOUNTS_ACCOUNTS_UI_PY, ACCOUNTS_ADDON_XML, ACCOUNTS_BRIDGE_COMMON_PY,
    ACCOUNTS_DISPLAY_UI_PY, ACCOUNTS_MANAGER_PY, ACCOUNTS_PLAYBACK_PROMPT_PY, ACCOUNTS_PLAYBACK_TRACKS_PY,
    ACCOUNTS_PROMPT_DIALOG_XML, ACCOUNTS_SERVICE_PY, ACCOUNTS_SYSTEM_UI_PY,
    ACCOUNTS_WIFI_UI_PY, LINUXBOX_ACCOUNTS_ADDON_REV, LINUXBOX_SKIN_REV, LINUXBOX_YTFREE_ADDON_REV,
    SKIN_CARD_THUMB_VAR_XML, SKIN_COLORS_DEFAULTS_XML, SKIN_DIALOG_QR_PANEL_XML, SKIN_HOME_XML,
    SKIN_INCLUDES_PERF_HUD_XML, SKIN_VIEW_500_WALL_XML, YTFREE_ADDON_XML, YTFREE_DEFAULT_PY,
    YTFREE_ICON_PNG,
};
use crate::linuxtv_dialog_skin_core::DIALOG_PATCHER_TAG;
use crate::linuxtv_skin_core::{
    fnv1a64_fingerprint, merge_po_catalog, parse_i18n_skin_strings, patch_dialog_addon_settings_xml,
    patch_dialog_button_menu_xml, patch_dialog_confirm_xml, patch_dialog_notification_xml,
    patch_dialog_seekbar_xml, patch_estuary_variables_xml, patch_includes_perf_hud_xml,
    patch_myvideonav_xml, patch_skin_addon_xml, patch_topbar_clock_xml, patch_video_osd_xml,
    patch_view54_infowall_xml, patch_window_perf_hud_xml,
};
use crate::theme_core::{list_themes, render_kodi_colors_xml};

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let dp = dst.join(entry.file_name());
        if sp.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

fn copy_or_link_dir(src: &Path, dst: &Path) {
    if !src.is_dir() {
        return;
    }
    if let Ok(meta) = fs::symlink_metadata(dst) {
        if meta.file_type().is_symlink() {
            if fs::canonicalize(dst).ok() == fs::canonicalize(src).ok() {
                return;
            }
            let _ = fs::remove_file(dst);
        } else {
            let _ = fs::remove_dir_all(dst);
        }
    }
    #[cfg(unix)]
    if std::os::unix::fs::symlink(src, dst).is_ok() {
        return;
    }
    let _ = copy_dir_recursive(src, dst);
}

fn write_lf(path: &Path, text: &str) {
    let norm = text.replace("\r\n", "\n");
    let _ = atomic_write_file(path, norm.as_bytes(), 0o644);
}

fn sync_skin_languages(cfg: &RuntimeConfig, skin_dir: &Path) {
    let entries = parse_i18n_skin_strings(&cfg.i18n);
    let lang_root = skin_dir.join("language");
    for (folder, lang_tag, mode) in [
        ("resource.language.en_gb", "en_GB", 0u8),
        ("resource.language.pt_br", "pt_BR", 1u8),
        ("resource.language.es_es", "es_ES", 2u8),
    ] {
        let po_dir = lang_root.join(folder);
        let _ = fs::create_dir_all(&po_dir);
        let po_path = po_dir.join("strings.po");
        let existing = fs::read_to_string(&po_path).unwrap_or_default();
        let mapped: Vec<(u32, &str, &str)> = entries
            .iter()
            .map(|(id, en, pt, es)| {
                let dst = match mode {
                    1 => pt.as_str(),
                    2 => es.as_str(),
                    _ => "",
                };
                (*id, en.as_str(), dst)
            })
            .collect();
        write_lf(&po_path, &merge_po_catalog(&existing, lang_tag, &mapped));
    }
}

fn copy_estuary_base_tree(base_skin_dir: &Path, skin_dir: &Path) {
    let _ = fs::create_dir_all(skin_dir);
    if let Ok(rd) = fs::read_dir(base_skin_dir) {
        for ent in rd.flatten() {
            let name = ent.file_name();
            let name_str = name.to_string_lossy();
            if matches!(name_str.as_ref(), "xml" | "colors" | "language" | "addon.xml") {
                continue;
            }
            let sp = ent.path();
            let dp = skin_dir.join(&name);
            if sp.is_dir() {
                copy_or_link_dir(&sp, &dp);
            } else if sp.is_file() {
                let _ = fs::copy(&sp, &dp);
            }
        }
    }
    for sub in ["colors", "xml", "language"] {
        let src_sub = base_skin_dir.join(sub);
        let dst_sub = skin_dir.join(sub);
        if fs::symlink_metadata(&dst_sub).is_ok_and(|m| m.file_type().is_symlink()) {
            let _ = fs::remove_file(&dst_sub);
        }
        if src_sub.is_dir() {
            let _ = copy_dir_recursive(&src_sub, &dst_sub);
        }
    }
}

fn build_skin_stamp_and_required(
    cfg: &RuntimeConfig,
    base_skin_dir: &Path,
    skin_dir: &Path,
    themes: &[crate::theme_core::ThemePalette],
) -> (String, Vec<std::path::PathBuf>) {
    let mut required = vec![
        skin_dir.join("addon.xml"), skin_dir.join("colors/defaults.xml"),
        skin_dir.join("xml/Variables.xml"), skin_dir.join("xml/MyVideoNav.xml"),
        skin_dir.join("xml/View_54_InfoWall.xml"), skin_dir.join("xml/Includes_Home.xml"),
        skin_dir.join("xml/View_500_Wall.xml"), skin_dir.join("xml/Includes_PerfHud.xml"),
        skin_dir.join("xml/Home.xml"), skin_dir.join("language/resource.language.en_gb/strings.po"),
        skin_dir.join("language/resource.language.pt_br/strings.po"),
        skin_dir.join("language/resource.language.es_es/strings.po"),
    ];
    for th in themes {
        if th.kodi_colors != "SKINDEFAULT" {
            required.push(skin_dir.join(format!("colors/{}.xml", th.kodi_colors)));
        }
    }
    for opt in ["VideoOSD.xml", "DialogSeekBar.xml", "DialogConfirm.xml", "DialogAddonSettings.xml", "DialogNotification.xml", "DialogButtonMenu.xml", "Custom_1109_TopBarOverlay.xml"] {
        if base_skin_dir.join("xml").join(opt).is_file() {
            required.push(skin_dir.join("xml").join(opt));
        }
    }
    let i18n_bytes = serde_json::to_vec(&cfg.i18n).unwrap_or_default();
    let themes_bytes = serde_json::to_vec(&cfg.constants["themes"]).unwrap_or_default();
    let expected_stamp = format!(
        "{LINUXBOX_SKIN_REV}-{:016x}",
        fnv1a64_fingerprint(&[
            SKIN_COLORS_DEFAULTS_XML.as_bytes(), SKIN_CARD_THUMB_VAR_XML.as_bytes(),
            SKIN_VIEW_500_WALL_XML.as_bytes(), SKIN_HOME_XML.as_bytes(),
            SKIN_INCLUDES_PERF_HUD_XML.as_bytes(), SKIN_DIALOG_QR_PANEL_XML.as_bytes(),
            DIALOG_PATCHER_TAG, &i18n_bytes, &themes_bytes,
        ])
    );
    (expected_stamp, required)
}

pub(crate) fn sync_linuxbox_skin(
    cfg: &RuntimeConfig,
    home_dir: &Path,
    base_skin_dir: &Path,
    force: bool,
) -> &'static str {
    let base_addon_xml = base_skin_dir.join("addon.xml");
    if !base_addon_xml.is_file() {
        return "skipped_no_base";
    }
    let skin_dir = home_dir.join(".kodi/addons/skin.linuxbox");
    let rev_file = skin_dir.join(".linuxbox_skin_rev");
    let themes = list_themes(&cfg.constants);
    let (expected_stamp, required) = build_skin_stamp_and_required(cfg, base_skin_dir, &skin_dir, &themes);
    if !force
        && fs::read_to_string(&rev_file).is_ok_and(|s| s.trim() == expected_stamp)
        && required.iter().all(|p| p.is_file())
    {
        return "kept";
    }

    let existed = skin_dir.join("addon.xml").is_file();
    copy_estuary_base_tree(base_skin_dir, &skin_dir);

    if let Ok(base_xml) = fs::read_to_string(&base_addon_xml) {
        write_lf(&skin_dir.join("addon.xml"), &patch_skin_addon_xml(&base_xml));
    }
    let _ = fs::create_dir_all(skin_dir.join("colors"));
    let _ = fs::create_dir_all(skin_dir.join("xml"));
    write_lf(&skin_dir.join("colors/defaults.xml"), SKIN_COLORS_DEFAULTS_XML);
    for th in &themes {
        if th.kodi_colors != "SKINDEFAULT" {
            write_lf(&skin_dir.join(format!("colors/{}.xml", th.kodi_colors)), &render_kodi_colors_xml(th));
        }
    }

    let vars_path = skin_dir.join("xml/Variables.xml");
    if let Ok(raw) = fs::read_to_string(&vars_path)
        && let Ok(patched) = patch_estuary_variables_xml(&raw, SKIN_CARD_THUMB_VAR_XML)
    {
        write_lf(&vars_path, &patched);
    }

    for (rel, f) in [
        ("xml/MyVideoNav.xml", patch_myvideonav_xml as fn(&str) -> String),
        ("xml/View_54_InfoWall.xml", patch_view54_infowall_xml),
        ("xml/VideoOSD.xml", patch_video_osd_xml),
        ("xml/DialogSeekBar.xml", patch_dialog_seekbar_xml),
        ("xml/DialogAddonSettings.xml", patch_dialog_addon_settings_xml),
        ("xml/DialogNotification.xml", patch_dialog_notification_xml),
        ("xml/DialogButtonMenu.xml", patch_dialog_button_menu_xml),
        ("xml/Includes.xml", patch_includes_perf_hud_xml),
        ("xml/Custom_1109_TopBarOverlay.xml", patch_topbar_clock_xml),
        ("xml/VideoFullScreen.xml", patch_window_perf_hud_xml),
        ("xml/Settings.xml", patch_window_perf_hud_xml),
        ("xml/SettingsCategory.xml", patch_window_perf_hud_xml),
        ("xml/AddonBrowser.xml", patch_window_perf_hud_xml),
    ] {
        let p = skin_dir.join(rel);
        if let Ok(raw) = fs::read_to_string(&p) {
            let mut next = f(&raw);
            if rel == "xml/MyVideoNav.xml" {
                next = patch_window_perf_hud_xml(&next);
            } else if rel == "xml/Includes.xml" {
                next = patch_topbar_clock_xml(&next);
            }
            write_lf(&p, &next);
        }
    }

    let inc_home = skin_dir.join("xml/Includes_Home.xml");
    if let Ok(raw) = fs::read_to_string(&inc_home) {
        write_lf(&inc_home, &raw.replace(">500</scrolltime>", ">180</scrolltime>"));
    }
    let confirm_p = skin_dir.join("xml/DialogConfirm.xml");
    if let Ok(raw) = fs::read_to_string(&confirm_p) {
        write_lf(&confirm_p, &patch_dialog_confirm_xml(&raw, SKIN_DIALOG_QR_PANEL_XML));
    }

    write_lf(&skin_dir.join("xml/Includes_PerfHud.xml"), SKIN_INCLUDES_PERF_HUD_XML);
    write_lf(&skin_dir.join("xml/View_500_Wall.xml"), SKIN_VIEW_500_WALL_XML);
    write_lf(&skin_dir.join("xml/Home.xml"), SKIN_HOME_XML);
    sync_skin_languages(cfg, &skin_dir);
    write_lf(&rev_file, &format!("{expected_stamp}\n"));
    if existed { "updated" } else { "written" }
}

fn sync_embedded_addon(
    addon_dir: &Path,
    rev_file_name: &str,
    rev: &str,
    files: &[(&str, &str)],
    extra_blobs: &[&[u8]],
    force: bool,
) -> &'static str {
    let mut parts: Vec<&[u8]> = Vec::with_capacity(files.len() * 2 + extra_blobs.len());
    for &(name, content) in files {
        parts.push(name.as_bytes());
        parts.push(content.as_bytes());
    }
    parts.extend_from_slice(extra_blobs);
    let expected_stamp = format!("{rev}-{:016x}", fnv1a64_fingerprint(&parts));
    let rev_file = addon_dir.join(rev_file_name);
    if !force
        && fs::read_to_string(&rev_file).is_ok_and(|s| s.trim() == expected_stamp)
        && files.iter().all(|(name, _)| addon_dir.join(name).is_file())
    {
        return "kept";
    }
    let existed = addon_dir.join("addon.xml").is_file();
    let _ = fs::create_dir_all(addon_dir);
    for &(name, content) in files {
        let dst = addon_dir.join(name);
        if let Some(parent) = dst.parent() {
            let _ = fs::create_dir_all(parent);
        }
        write_lf(&dst, content);
    }
    write_lf(&rev_file, &format!("{expected_stamp}\n"));
    if existed { "updated" } else { "written" }
}

pub(crate) fn sync_linuxbox_accounts_addon(home_dir: &Path, force: bool) -> &'static str {
    sync_embedded_addon(
        &home_dir.join(".kodi/addons/service.linuxbox.accounts"),
        ".linuxbox_accounts_rev",
        LINUXBOX_ACCOUNTS_ADDON_REV,
        &[
            ("addon.xml", ACCOUNTS_ADDON_XML),
            ("bridge_common.py", ACCOUNTS_BRIDGE_COMMON_PY),
            ("accounts_ui.py", ACCOUNTS_ACCOUNTS_UI_PY),
            ("system_ui.py", ACCOUNTS_SYSTEM_UI_PY),
            ("display_ui.py", ACCOUNTS_DISPLAY_UI_PY),
            ("playback_tracks.py", ACCOUNTS_PLAYBACK_TRACKS_PY),
            ("service.py", ACCOUNTS_SERVICE_PY),
            ("manager.py", ACCOUNTS_MANAGER_PY),
            ("wifi_ui.py", ACCOUNTS_WIFI_UI_PY),
            ("playback_prompt.py", ACCOUNTS_PLAYBACK_PROMPT_PY),
            ("resources/skins/default/1080i/DialogLinuxBoxPrompt.xml", ACCOUNTS_PROMPT_DIALOG_XML),
        ],
        &[],
        force,
    )
}

pub(crate) fn sync_linuxbox_ytfree_addon(home_dir: &Path, force: bool) -> &'static str {
    let status = sync_embedded_addon(
        &home_dir.join(".kodi/addons/plugin.video.linuxbox.ytfree"),
        ".linuxbox_ytfree_rev",
        LINUXBOX_YTFREE_ADDON_REV,
        &[("addon.xml", YTFREE_ADDON_XML), ("default.py", YTFREE_DEFAULT_PY)],
        &[YTFREE_ICON_PNG],
        force,
    );
    let icon_dst = home_dir.join(".kodi/addons/plugin.video.linuxbox.ytfree/icon.png");
    if status != "kept" || !icon_dst.is_file() {
        let _ = fs::write(&icon_dst, YTFREE_ICON_PNG);
    }
    status
}
