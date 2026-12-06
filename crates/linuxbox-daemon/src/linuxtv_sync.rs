//! Imperative shell for fast `LinuxTV` guisettings.xml, viewstates, & HDMI EDID sync.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::{RuntimeConfig, atomic_write_file, json_str, parse_env_file};
use crate::common_soc_core::json_u64;
use crate::edid_core::{
    ALSA_HDMI_FALLBACK, DrmConnector, kodi_filecache_memory_step, patch_guisettings_xml,
    select_kodi_screenmode, select_kodi_whitelist_and_refresh,
};
use crate::linuxtv_xml_core::patch_guisettings_viewstates;

pub(crate) fn resolve_kodi_cache_mb(
    cfg: &RuntimeConfig,
    env_map: &BTreeMap<String, String>,
) -> u32 {
    let hw = cfg.constants.get("hardware").unwrap_or(&Value::Null);
    let ssot_cache_mb = u32::try_from(json_u64(hw, "kodi_cache_mb", 24)).unwrap_or(24);
    env_map
        .get("LINUXBOX_KODI_CACHE_MB")
        .and_then(|s| s.parse::<u32>().ok())
        .map_or(ssot_cache_mb, |v| v.clamp(16, 128))
}

pub fn patch_guisettings_for_home(cfg: &RuntimeConfig, home: &Path) -> &'static str {
    let gui_path = home.join(".kodi/userdata/guisettings.xml");
    if !gui_path.is_file() {
        return "absent";
    }
    let Ok(meta) = fs::metadata(&gui_path) else {
        return "err";
    };
    if meta.len() < 4096 {
        if fs::read_to_string(&gui_path)
            .is_ok_and(|s| s.contains("videoplayer.useprime\""))
        {
            let _ = fs::remove_file(&gui_path);
            return "removed_stub";
        }
        return "too_small";
    }

    let Ok(xml) = fs::read_to_string(&gui_path) else {
        return "err";
    };

    let hw = cfg.constants.get("hardware").unwrap_or(&Value::Null);
    let alsa_default = json_str(hw, "alsa_hdmi_device", ALSA_HDMI_FALLBACK);
    let (desired, ensure_present, target_screenmode) = build_guisettings_desired(cfg, home, hw, &alsa_default);

    let (p1, ch1) = patch_guisettings_xml(&xml, &desired, &ensure_present, target_screenmode, &alsa_default);
    let (p2, ch2) = patch_guisettings_viewstates(&p1);
    if ch1 || ch2 {
        if let Err(err) = atomic_write_file(&gui_path, p2.as_bytes(), 0o644) {
            eprintln!("ERR: failed to write {}: {err}", gui_path.display());
            return "err";
        }
        return "patched";
    }
    "ok"
}

fn build_guisettings_desired(
    cfg: &RuntimeConfig,
    home: &Path,
    _hw: &Value,
    alsa_default: &str,
) -> (BTreeMap<String, String>, Vec<&'static str>, Option<&'static str>) {
    let env_map = load_runtime_env_map(cfg);
    let hdmi_mode = env_map.get("LINUXBOX_HDMI_MODE").map_or("auto", String::as_str);
    let max_pclk = env_map
        .get("LINUXBOX_LEGACY_CAPTURE_MAX_PCLK_KHZ")
        .and_then(|s| s.parse::<u32>().ok())
        .map_or(75_000, |v| v.clamp(10_000, 600_000));
    let alsa_device = env_map
        .get("LINUXBOX_ALSA_HDMI_DEVICE")
        .filter(|s| !s.is_empty())
        .cloned()
        .unwrap_or_else(|| alsa_default.to_string());
    let sample_rate = env_map
        .get("LINUXBOX_AUDIO_SAMPLE_RATE")
        .and_then(|s| s.parse::<u32>().ok())
        .map_or(48_000, |v| v.clamp(44_100, 192_000))
        .to_string();
    let cache_mb = resolve_kodi_cache_mb(cfg, &env_map);

    let (kodi_lang, kodi_country, sub_lang, use_24h, temp_unit) = resolve_kodi_locale(cfg, home);
    let connectors = read_drm_connectors(Path::new("/sys/class/drm"));
    let target_screenmode = select_kodi_screenmode(&connectors, hdmi_mode, max_pclk);
    let wl_sel = select_kodi_whitelist_and_refresh(&connectors, hdmi_mode, max_pclk);

    let mut desired = BTreeMap::new();
    let mut ensure_present = vec![
        "locale.use24hourclock",
        "locale.temperatureunit",
        "locale.subtitlelanguage",
        "locale.audiolanguage",
        "subtitles.languages",
        "subtitles.parsecaptions",
        "filelists.showparentdiritems",
        "videolibrary.showemptytvshows",
        "filecache.buffermode",
        "filecache.memorysize",
        "filecache.readfactor",
        "filecache.chunksize",
        "videoplayer.hqscalers",
        "videoplayer.prefervaapirender",
        "videoplayer.usevaapi",
        "subtitles.captionsalign",
        "subtitles.overridestyles",
        "myvideos.selectaction",
        "general.addonupdates",
        "debug.showloginfo",
        "services.esallinterfaces",
        "services.upnp",
        "services.upnprenderer",
        "services.zeroconf",
        "services.wsdiscovery",
    ];

    insert_base_kodi_settings(&mut desired, kodi_country, use_24h, temp_unit, sub_lang, &alsa_device, &sample_rate);
    desired.insert(
        "filecache.memorysize".to_string(),
        kodi_filecache_memory_step(cache_mb).to_string(),
    );
    desired.insert("services.webserverport".to_string(), cfg.kodi_rpc_port.to_string());
    if let Some(lang) = kodi_lang {
        desired.insert("locale.language".to_string(), lang.to_string());
    }
    if home.join(".kodi/addons/skin.linuxbox/addon.xml").is_file() {
        desired.insert("lookandfeel.skin".to_string(), "skin.linuxbox".to_string());
    }
    if let Some((adj, wl)) = wl_sel {
        desired.insert("videoplayer.adjustrefreshrate".to_string(), adj.to_string());
        ensure_present.push("videoplayer.adjustrefreshrate");
        if wl.contains("03840021600") {
            desired.insert("videoplayer.allowedhdrformats".to_string(), "0,1".to_string());
            desired.insert("winsystem.ishdrdisplay".to_string(), "true".to_string());
            ensure_present.push("videoplayer.allowedhdrformats");
            ensure_present.push("winsystem.ishdrdisplay");
        }
        desired.insert("videoscreen.whitelist".to_string(), wl);
        ensure_present.push("videoscreen.whitelist");
    }
    (desired, ensure_present, target_screenmode)
}

fn insert_base_kodi_settings(
    desired: &mut BTreeMap<String, String>,
    kodi_country: &str,
    use_24h: &str,
    temp_unit: &str,
    sub_lang: &str,
    alsa_device: &str,
    sample_rate: &str,
) {
    for (k, v) in [
        ("addons.unknownsources", "true"),
        ("lookandfeel.enablerssfeeds", "false"),
        ("locale.country", kodi_country),
        ("locale.use24hourclock", use_24h),
        ("locale.temperatureunit", temp_unit),
        ("locale.subtitlelanguage", sub_lang),
        ("locale.audiolanguage", sub_lang),
        ("subtitles.languages", sub_lang),
        ("subtitles.parsecaptions", "true"),
        ("filelists.showparentdiritems", "false"),
        ("videolibrary.showemptytvshows", "false"),
        ("audiooutput.audiodevice", alsa_device),
        ("audiooutput.channels", "1"),
        ("audiooutput.config", "1"),
        ("audiooutput.samplerate", sample_rate),
        ("audiooutput.passthrough", "false"),
        ("audiooutput.streamsilence", "1"),
        ("audiooutput.guisoundmode", "1"),
        ("videoplayer.useprimedecoder", "true"),
        ("videoplayer.useprimedecoderforhw", "true"),
        ("videoplayer.useprimerenderer", "0"),
        ("videoplayer.hqscalers", "100"),
        ("videoplayer.prefervaapirender", "false"),
        ("videoplayer.usevaapi", "false"),
        ("videoscreen.hwscalingfilter", "true"),
        ("subtitles.captionsalign", "1"),
        ("subtitles.overridestyles", "1"),
        ("filecache.buffermode", "0"),
        ("filecache.readfactor", "400"),
        ("filecache.chunksize", "131072"),
        ("services.webserver", "true"),
        ("services.webserverauthentication", "false"),
        ("services.esenabled", "true"),
        ("services.esallinterfaces", "true"),
        ("services.upnp", "true"),
        ("services.upnprenderer", "true"),
        ("myvideos.selectaction", "2"),
        ("general.addonupdates", "2"),
        ("debug.showloginfo", "false"),
        ("services.zeroconf", "false"),
        ("services.wsdiscovery", "false"),
    ] {
        desired.insert(k.to_string(), v.to_string());
    }
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let mut home_dir: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--home"
            && let Some(val) = args.get(i + 1)
        {
            home_dir = Some(PathBuf::from(val));
            i += 2;
            continue;
        }
        i += 1;
    }

    let home = home_dir.unwrap_or_else(|| {
        std::env::var("HOME").map_or_else(|_| PathBuf::from(format!("/home/{}", cfg.user)), PathBuf::from)
    });

    if !home.join(".kodi/addons/skin.linuxbox/.linuxbox_skin_rev").is_file() {
        eprintln!("INFO: skin.linuxbox revision marker missing; deferring to full linuxtv-init");
        return 2;
    }

    match patch_guisettings_for_home(cfg, &home) {
        "absent" | "too_small" | "removed_stub" => 2,
        "err" => 1,
        "patched" => {
            println!("INFO: linuxtv-sync patched guisettings.xml");
            0
        }
        _ => {
            println!("INFO: linuxtv-sync verified guisettings.xml (up-to-date)");
            0
        }
    }
}

fn load_runtime_env_map(cfg: &RuntimeConfig) -> BTreeMap<String, String> {
    let paths = cfg.constants.get("paths").unwrap_or(&Value::Null);
    let env_path = json_str(paths, "runtime_env", "/etc/linuxbox/runtime.env");
    parse_env_file(&env_path)
}

/// Resolves `(locale.language, locale.country, subtitlelanguage, use24hourclock, temperatureunit)` for a runtime locale string.
pub fn resolve_kodi_locale_spec(locale: &str, home: &Path) -> (Option<&'static str>, &'static str, &'static str, &'static str, &'static str) {
    let has_addon = |aid: &str| {
        home.join(".kodi/addons").join(aid).join("addon.xml").is_file()
            || Path::new("/usr/share/kodi/addons").join(aid).join("addon.xml").is_file()
    };
    let low = locale.to_ascii_lowercase();
    if low.starts_with("pt") {
        return if has_addon("resource.language.pt_br") {
            (Some("resource.language.pt_br"), "Brazil", "Portuguese (Brazil)", "24hours", "c")
        } else {
            (Some("resource.language.en_gb"), "UK (24h)", "Portuguese (Brazil)", "24hours", "c")
        };
    }
    if low.starts_with("es") {
        return if has_addon("resource.language.es_es") {
            (Some("resource.language.es_es"), "Spain", "Spanish", "24hours", "c")
        } else {
            (Some("resource.language.en_gb"), "Central Europe", "Spanish", "24hours", "c")
        };
    }
    if low.starts_with("en_gb") {
        return (Some("resource.language.en_gb"), "UK (24h)", "English", "24hours", "c");
    }
    (Some("resource.language.en_gb"), "USA (12h)", "English", "regional", "regional")
}

fn resolve_kodi_locale(cfg: &RuntimeConfig, home: &Path) -> (Option<&'static str>, &'static str, &'static str, &'static str, &'static str) {
    resolve_kodi_locale_spec(&cfg.locale, home)
}

#[cfg(unix)]
fn read_drm_connectors(drm_root: &Path) -> Vec<DrmConnector> {
    use crate::common::read_trimmed;
    let Ok(entries) = fs::read_dir(drm_root) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("card") && n.contains("-HDMI-A-"))
        })
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|d| {
            let connected = read_trimmed(d.join("status")).is_some_and(|s| s.eq_ignore_ascii_case("connected"));
            let modes = fs::read_to_string(d.join("modes"))
                .map_or_else(|_| Vec::new(), |t| t.lines().map(str::trim).filter(|l| !l.is_empty()).map(ToString::to_string).collect());
            let edid = fs::read(d.join("edid")).unwrap_or_default();
            DrmConnector { connected, modes, edid }
        })
        .collect()
}

#[cfg(not(unix))]
fn read_drm_connectors(_drm_root: &Path) -> Vec<DrmConnector> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pt_br_locale_sets_24h_celsius_subtitles_and_hides_parent_dir() {
        let root = std::env::temp_dir().join("lb_sync_pt_br_test");
        let _ = fs::remove_dir_all(&root);
        let userdata = root.join(".kodi/userdata");
        let pt_addon = root.join(".kodi/addons/resource.language.pt_br");
        fs::create_dir_all(&userdata).unwrap();
        fs::create_dir_all(&pt_addon).unwrap();
        fs::write(pt_addon.join("addon.xml"), "<addon id=\"resource.language.pt_br\"/>").unwrap();

        let (lang, country, sub, h24, temp) = resolve_kodi_locale_spec("pt_BR.UTF-8", &root);
        assert_eq!((lang, country, sub, h24, temp), (Some("resource.language.pt_br"), "Brazil", "Portuguese (Brazil)", "24hours", "c"));

        let mut cfg = RuntimeConfig::load();
        cfg.locale = "pt_BR.UTF-8".into();
        let gui_xml = format!(
            "<settings version=\"2\">\n\
             \x20\x20<setting id=\"locale.language\" default=\"true\">resource.language.en_gb</setting>\n\
             \x20\x20<setting id=\"locale.country\" default=\"true\">USA (12h)</setting>\n\
             \x20\x20<setting id=\"locale.subtitlelanguage\" default=\"true\">original</setting>\n\
             \x20\x20<setting id=\"filelists.showparentdiritems\" default=\"true\">true</setting>\n\
             \x20\x20<setting id=\"pad\" default=\"true\">{}</setting>\n\
             </settings>\n",
            "x".repeat(4096)
        );
        fs::write(userdata.join("guisettings.xml"), gui_xml).unwrap();
        assert_eq!(patch_guisettings_for_home(&cfg, &root), "patched");
        let patched = fs::read_to_string(userdata.join("guisettings.xml")).unwrap();
        let _ = fs::remove_dir_all(&root);
        assert!(patched.contains(">resource.language.pt_br</setting>"));
        assert!(patched.contains(">Brazil</setting>"));
        assert!(patched.contains("id=\"locale.use24hourclock\" default=\"false\">24hours</setting>"));
        assert!(patched.contains("id=\"locale.temperatureunit\" default=\"false\">c</setting>"));
        assert!(patched.contains("id=\"locale.subtitlelanguage\" default=\"false\">Portuguese (Brazil)</setting>"));
        assert!(patched.contains("id=\"subtitles.languages\" default=\"false\">Portuguese (Brazil)</setting>"));
        assert!(patched.contains("id=\"subtitles.parsecaptions\" default=\"false\">true</setting>"));
        assert!(patched.contains("id=\"filelists.showparentdiritems\" default=\"false\">false</setting>"));
        assert!(patched.contains("id=\"videolibrary.showemptytvshows\" default=\"false\">false</setting>"));
    }
}
