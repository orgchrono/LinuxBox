#![forbid(unsafe_code)]
//! Pure domain logic for `LinuxTV` Widevine CDM selection, sources lookup, and system shims.

use std::collections::BTreeMap;

use serde_json::Value;

pub const DEFAULT_WV_MODULES_URL: &str = "https://slyguy.uk/.decryptmodules/modules.json.gz";
pub const DEFAULT_WV_BASE_URL: &str = "https://slyguy.uk/.decryptmodules/widevine/";
pub const DEFAULT_SOURCES_JSON: &str = "/etc/linuxbox/sources.json";
pub const WV_COMPAT_SO: &str = "/usr/local/lib/liblinuxbox-wvcompat.so";
pub const LEGACY_WV_COMPAT_SO: &str = "/usr/local/lib/libbtv-wvcompat.so";
pub const LIBGCOMPAT_SO: &str = "/lib/libgcompat.so.0";
pub const LIBGCC_CANDIDATES: &[&str] = &["/lib/libgcc_s.so.1", "/usr/lib/libgcc_s.so.1"];

pub const DEFAULT_REPO_SOURCES: &[(&str, &str, &str)] = &[
    (
        "kodi_omega",
        "https://mirrors.kodi.tv/addons/omega/addons.xml.gz",
        "https://mirrors.kodi.tv/addons/omega/",
    ),
    (
        "slyguy",
        "https://slyguy.uk/.repo/repository.slyguy/addons.xml",
        "https://slyguy.uk/.repo/repository.slyguy/",
    ),
    (
        "castagnait",
        "https://raw.githubusercontent.com/CastagnaIT/repository.castagnait/kodi/kodi19/addons.xml",
        "https://raw.githubusercontent.com/CastagnaIT/repository.castagnait/kodi/kodi19/",
    ),
    (
        "sandmann79",
        "https://raw.githubusercontent.com/Sandmann79/xbmc/master/packages-py3/addons.xml",
        "https://raw.githubusercontent.com/Sandmann79/xbmc/master/packages-py3/",
    ),
];

pub const DEFAULT_DIRECT_ZIP_FALLBACKS: &[(&str, &str)] = &[
    ("repository.slyguy", "https://slyguy.uk/repository.slyguy.zip"),
    (
        "repository.castagnait",
        "https://castagnait.github.io/repository.castagnait/repository.castagnait-2.0.1.zip",
    ),
    (
        "repository.sandmann79.plugins",
        "https://github.com/Sandmann79/xbmc/releases/download/Repository/repository.sandmann79.plugins-1.0.4.zip",
    ),
];

pub const DEFAULT_ADDONS: &[&str] = &[
    "resource.language.pt_br",
    "repository.slyguy",
    "repository.castagnait",
    "repository.sandmann79.plugins",
    "script.module.inputstreamhelper",
    "slyguy.dependencies",
    "script.module.slyguy",
    "plugin.video.netflix",
    "slyguy.disney.plus",
    "plugin.video.amazon-test",
    "slyguy.max",
    "slyguy.paramount.plus",
    "plugin.video.youtube",
    "slyguy.pluto.tv.provider",
    "slyguy.samsung.tv.plus",
    "slyguy.plex.live",
];

pub const REQUIRED_SYSTEM_SHIMS: &[(&str, &str, &str, &str)] = &[
    ("script.module.pycryptodome", "PyCryptodome (System)", "3.24.1", "LinuxBox"),
    ("script.module.pil", "Pillow / PIL (System)", "13.0.0", "LinuxBox"),
];

pub const SYSTEM_BUILTIN_ADDONS: &[&str] = &[
    "xbmc.python",
    "xbmc.gui",
    "xbmc.addon",
    "xbmc.core",
    "xbmc.metadata",
    "kodi.resource",
    "inputstream.adaptive",
    "inputstream.ffmpegdirect",
    "inputstream.rtmp",
    "pvr.iptvsimple",
    "vfs.libarchive",
    "resource.language.en_gb",
];

pub const WV_COMPAT_C: &str = "\
#define _GNU_SOURCE
#include <fcntl.h>
#include <stdarg.h>

/* Widevine CDM ARMv7 (glibc) expects fcntl64; on ARM32 musl, fcntl already uses the 64-bit syscall. */
int fcntl64(int fd, int cmd, ...) {
    va_list ap;
    unsigned long arg = 0;
    va_start(ap, cmd);
    arg = va_arg(ap, unsigned long);
    va_end(ap);
    return fcntl(fd, cmd, arg);
}
";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchProfile {
    pub norm_arch: String,
    pub ua_arch: String,
    pub widevine_keys: Vec<&'static str>,
    pub needs_fcntl64_shim: bool,
}

pub fn detect_arch_profile(raw: &str) -> ArchProfile {
    let low = raw.trim().to_ascii_lowercase();
    if low.starts_with("armv7") || matches!(low.as_str(), "armhf" | "arm") {
        return ArchProfile {
            norm_arch: "armv7".to_string(),
            ua_arch: "armv7l".to_string(),
            widevine_keys: vec!["Linuxarmv7"],
            needs_fcntl64_shim: true,
        };
    }
    if matches!(low.as_str(), "aarch64" | "arm64") {
        return ArchProfile {
            norm_arch: "aarch64".to_string(),
            ua_arch: "aarch64".to_string(),
            widevine_keys: vec!["Linuxarm64", "Linuxaarch64"],
            needs_fcntl64_shim: false,
        };
    }
    if matches!(low.as_str(), "x86_64" | "amd64") {
        return ArchProfile {
            norm_arch: "x86_64".to_string(),
            ua_arch: "x86_64".to_string(),
            widevine_keys: vec!["Linuxx86_64", "Linux64"],
            needs_fcntl64_shim: false,
        };
    }
    if low.starts_with("riscv64") {
        return ArchProfile {
            norm_arch: "riscv64".to_string(),
            ua_arch: "riscv64".to_string(),
            widevine_keys: vec!["Linuxriscv64"],
            needs_fcntl64_shim: false,
        };
    }
    ArchProfile {
        norm_arch: if low.is_empty() { "armv7".to_string() } else { low.clone() },
        ua_arch: if low.is_empty() { "armv7l".to_string() } else { low },
        widevine_keys: vec!["Linuxarmv7"],
        needs_fcntl64_shim: false,
    }
}

#[derive(Debug, Clone)]
pub struct KodiSources {
    pub wv_modules_url: String,
    pub wv_base_url: String,
    pub repos: Vec<(String, String, String)>,
    pub direct_fallbacks: BTreeMap<String, String>,
}

impl Default for KodiSources {
    fn default() -> Self {
        Self {
            wv_modules_url: DEFAULT_WV_MODULES_URL.to_string(),
            wv_base_url: DEFAULT_WV_BASE_URL.to_string(),
            repos: DEFAULT_REPO_SOURCES
                .iter()
                .map(|(a, b, c)| ((*a).to_string(), (*b).to_string(), (*c).to_string()))
                .collect(),
            direct_fallbacks: DEFAULT_DIRECT_ZIP_FALLBACKS
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        }
    }
}

pub fn parse_kodi_sources_json(raw: Option<&str>) -> KodiSources {
    let mut out = KodiSources::default();
    let Some(txt) = raw else { return out };
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(txt) else {
        return out;
    };
    let Some(Value::Object(kodi)) = root.get("kodi") else {
        return out;
    };
    if let Some(u) = kodi.get("widevine_modules_url").and_then(Value::as_str)
        && !u.trim().is_empty()
    {
        out.wv_modules_url = u.trim().to_string();
    }
    if let Some(u) = kodi.get("widevine_base_url").and_then(Value::as_str)
        && !u.trim().is_empty()
    {
        out.wv_base_url = u.trim().to_string();
    }
    if let Some(Value::Array(raw_repos)) = kodi.get("repos") {
        let mut parsed = Vec::new();
        for entry in raw_repos {
            let Some(obj) = entry.as_object() else { continue };
            let rid = obj.get("id").and_then(Value::as_str).unwrap_or("").trim();
            let xml_u = obj.get("xml_url").and_then(Value::as_str).unwrap_or("").trim();
            let ddir = obj.get("datadir").and_then(Value::as_str).unwrap_or("").trim();
            if !rid.is_empty() && !xml_u.is_empty() && !ddir.is_empty() {
                parsed.push((rid.to_string(), xml_u.to_string(), ddir.to_string()));
            }
            let fid = obj.get("zip_fallback_id").and_then(Value::as_str).unwrap_or("").trim();
            let furl = obj.get("zip_fallback_url").and_then(Value::as_str).unwrap_or("").trim();
            if !fid.is_empty() && !furl.is_empty() {
                out.direct_fallbacks.insert(fid.to_string(), furl.to_string());
            }
        }
        if !parsed.is_empty() {
            out.repos = parsed;
        }
    }
    out
}

pub fn build_shim_addon_xml(addon_id: &str, name: &str, version: &str, provider: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <addon id=\"{addon_id}\" name=\"{name}\" version=\"{version}\" provider-name=\"{provider}\">\n\
         \x20\x20<requires>\n\
         \x20\x20\x20\x20<import addon=\"xbmc.python\" version=\"3.0.0\"/>\n\
         \x20\x20</requires>\n\
         \x20\x20<extension point=\"xbmc.python.module\" library=\"lib\" />\n\
         \x20\x20<extension point=\"xbmc.addon.metadata\">\n\
         \x20\x20\x20\x20<platform>all</platform>\n\
         \x20\x20\x20\x20<summary lang=\"en\">{name} (Alpine native site-packages shim)</summary>\n\
         \x20\x20</extension>\n\
         </addon>\n"
    )
}

pub fn parse_version_tuple(ver: &str) -> Vec<u64> {
    let core = ver.split('+').next().unwrap_or("");
    core.split('.')
        .map(|tok| {
            let digits: String = tok.chars().filter(char::is_ascii_digit).collect();
            if digits.is_empty() { 0 } else { digits.parse::<u64>().unwrap_or(0) }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidevineCandidate {
    pub ver: String,
    pub md5: String,
    pub url: String,
    pub matched_key: String,
}

pub fn select_widevine_candidate(
    manifest: &Value,
    profile: &ArchProfile,
    wv_base_url: &str,
) -> Result<WidevineCandidate, String> {
    let platforms = manifest
        .get("widevine")
        .and_then(|v| v.get("platforms"))
        .and_then(Value::as_object)
        .ok_or_else(|| "Missing widevine.platforms in manifest".to_string())?;

    let mut matched_key = profile.widevine_keys[0].to_string();
    let mut entries: &[Value] = &[];
    for &pk in &profile.widevine_keys {
        if let Some(arr) = platforms.get(pk).and_then(Value::as_array)
            && !arr.is_empty()
        {
            entries = arr;
            matched_key = pk.to_string();
            break;
        }
    }
    let active: Vec<&Value> = entries
        .iter()
        .filter(|e| !e.get("revoked").and_then(Value::as_bool).unwrap_or(false))
        .collect();
    let pool: Vec<&Value> = if active.is_empty() { entries.iter().collect() } else { active };
    let chosen = pool
        .into_iter()
        .max_by_key(|e| parse_version_tuple(e.get("ver").and_then(Value::as_str).unwrap_or("0")))
        .ok_or_else(|| {
            format!(
                "No Widevine entry found for {:?} ({})",
                profile.widevine_keys, profile.norm_arch
            )
        })?;

    let ver = chosen.get("ver").and_then(Value::as_str).unwrap_or("").to_string();
    let md5 = chosen.get("md5").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let src = chosen.get("src").and_then(Value::as_str).unwrap_or("");
    let url = if src.starts_with("http") {
        src.to_string()
    } else {
        format!("{}/{}", wv_base_url.trim_end_matches('/'), src.trim_start_matches('/'))
    };
    Ok(WidevineCandidate { ver, md5, url, matched_key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_arch_and_parses_sources() {
        let arm = detect_arch_profile("armv7l");
        assert_eq!(arm.norm_arch, "armv7");
        assert!(arm.needs_fcntl64_shim);

        let src = parse_kodi_sources_json(Some(
            r#"{"kodi":{"widevine_base_url":"https://mirror.example/wv/","repos":[{"id":"sly","xml_url":"https://x/addons.xml","datadir":"https://x/"}]}}"#,
        ));
        assert_eq!(src.wv_base_url, "https://mirror.example/wv/");
        assert_eq!(src.repos.len(), 1);
    }

    #[test]
    fn selects_non_revoked_highest_widevine_and_builds_shim_xml() {
        let manifest: Value = serde_json::from_str(
            r#"{"widevine":{"platforms":{"Linuxarmv7":[
                {"ver":"4.10.2710.0","md5":"aaa","src":"old.so","revoked":false},
                {"ver":"4.10.2999.0","md5":"bbb","src":"bad.so","revoked":true}
            ]}}}"#,
        )
        .unwrap();
        let cand = select_widevine_candidate(&manifest, &detect_arch_profile("armv7"), DEFAULT_WV_BASE_URL).unwrap();
        assert_eq!(cand.ver, "4.10.2710.0");
        assert!(cand.url.ends_with("/old.so"));
        assert!(build_shim_addon_xml("script.module.pil", "PIL", "13.0.0", "LinuxBox").contains("<platform>all</platform>"));
    }
}
