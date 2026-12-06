#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Imperative Widevine CDM, musl fcntl64 shim, and HTTPS fetch helpers for `linuxtv-setup`.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::common::{atomic_write_file, find_in_path};
use crate::linuxtv_archive_core::md5_hex;
use crate::linuxtv_setup_core::{
    ArchProfile, KodiSources, LEGACY_WV_COMPAT_SO, LIBGCC_CANDIDATES, LIBGCOMPAT_SO, WV_COMPAT_C,
    WV_COMPAT_SO, select_widevine_candidate,
};

pub(crate) fn is_root() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub(crate) fn is_musl_runtime() -> bool {
    if Path::new(LIBGCOMPAT_SO).is_file() {
        return true;
    }
    for dir in ["/lib", "/usr/lib"] {
        if let Ok(entries) = fs::read_dir(dir) {
            for ent in entries.flatten() {
                if let Some(name) = ent.file_name().to_str()
                    && name.starts_with("ld-musl-")
                {
                    return true;
                }
            }
        }
    }
    false
}

fn find_libgcc_s() -> Option<&'static str> {
    LIBGCC_CANDIDATES.iter().copied().find(|p| Path::new(p).is_file())
}

pub(crate) fn active_wv_compat_so() -> Option<&'static str> {
    if Path::new(WV_COMPAT_SO).is_file() {
        Some(WV_COMPAT_SO)
    } else if Path::new(LEGACY_WV_COMPAT_SO).is_file() {
        Some(LEGACY_WV_COMPAT_SO)
    } else {
        None
    }
}

pub(crate) fn run_status(prog: &str, args: &[&str]) -> Result<(), String> {
    let status = Command::new(prog)
        .args(args)
        .status()
        .map_err(|e| format!("Failed to launch {prog}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{prog} exited with status {status}"))
    }
}

pub(crate) fn run_as_root(args: &[&str]) -> Result<(), String> {
    if is_root() {
        run_status(args[0], &args[1..])
    } else {
        let mut full = Vec::with_capacity(args.len() + 2);
        full.push("-n");
        full.extend_from_slice(args);
        run_status("sudo", &full)
    }
}

pub(crate) fn ensure_xbmcbinaddons_symlink() -> Result<&'static str, String> {
    let src = Path::new("/usr/lib/kodi/addons");
    let dst = Path::new("/usr/bin/addons");
    if !src.is_dir() {
        return Ok("src_missing");
    }
    if let Ok(target) = fs::read_link(dst)
        && fs::canonicalize(target).ok() == fs::canonicalize(src).ok()
    {
        return Ok("ok");
    }
    if dst.exists() && fs::symlink_metadata(dst).is_ok_and(|m| !m.file_type().is_symlink()) {
        return Ok("dst_exists_not_symlink");
    }
    #[cfg(unix)]
    {
        let _ = fs::remove_file(dst);
        if std::os::unix::fs::symlink(src, dst).is_ok() {
            return Ok("linked");
        }
    }
    run_as_root(&["ln", "-sfn", "/usr/lib/kodi/addons", "/usr/bin/addons"])?;
    Ok("linked")
}

pub(crate) fn ensure_wvcompat_shim(force: bool, profile: &ArchProfile) -> Result<Option<String>, String> {
    if !profile.needs_fcntl64_shim || !is_musl_runtime() {
        return Ok(None);
    }
    if !force && let Some(existing) = active_wv_compat_so() {
        return Ok(Some(existing.to_string()));
    }
    let tmp_dir = std::env::temp_dir().join(format!("linuxbox_wvcompat_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
    let c_file = tmp_dir.join("wvcompat.c");
    let so_tmp = tmp_dir.join("liblinuxbox-wvcompat.so");
    atomic_write_file(&c_file, WV_COMPAT_C.as_bytes(), 0o644).map_err(|e| e.to_string())?;

    let have_gcc = find_in_path("gcc").is_some() && Path::new("/usr/include/fcntl.h").is_file();
    let mut installed_virtual = false;
    let res = (|| -> Result<(), String> {
        if !have_gcc {
            run_as_root(&["apk", "add", "--no-cache", "--virtual", ".linuxbox-wv-build", "gcc", "musl-dev"])?;
            installed_virtual = true;
        }
        run_status(
            "gcc",
            &[
                "-shared",
                "-fPIC",
                "-O2",
                "-Wall",
                "-o",
                so_tmp.to_str().unwrap_or(""),
                c_file.to_str().unwrap_or(""),
            ],
        )?;
        if find_in_path("strip").is_some() {
            let _ = Command::new("strip").args(["--strip-unneeded", so_tmp.to_str().unwrap_or("")]).status();
        }
        let parent = Path::new(WV_COMPAT_SO).parent().unwrap_or(Path::new("/usr/local/lib"));
        run_as_root(&["mkdir", "-p", parent.to_str().unwrap_or("/usr/local/lib")])?;
        run_as_root(&["install", "-m", "0755", so_tmp.to_str().unwrap_or(""), WV_COMPAT_SO])?;
        Ok(())
    })();

    if installed_virtual {
        let _ = run_as_root(&["apk", "del", ".linuxbox-wv-build"]);
    }
    let _ = fs::remove_dir_all(&tmp_dir);
    res?;
    Ok(Some(WV_COMPAT_SO.to_string()))
}

pub(crate) fn verify_widevine_dlopen(so_path: &Path, profile: &ArchProfile) -> Result<String, String> {
    let mut cmd = if Path::new("/usr/local/bin/linuxbox-wvcheck").is_file() {
        let mut c = Command::new("/usr/local/bin/linuxbox-wvcheck");
        c.arg(so_path);
        c
    } else {
        let mut c = Command::new("python3");
        c.arg("-c").arg(
            "import ctypes, sys; lib = ctypes.CDLL(sys.argv[1]); lib.GetCdmVersion.restype = ctypes.c_char_p; ver = lib.GetCdmVersion(); rc = lib.InitializeCdmModule_4() if hasattr(lib, 'InitializeCdmModule_4') else None; print(f'CDM_VER={ver.decode(errors=\"replace\")}|INIT_4={rc}'); assert ver and hasattr(lib, 'CreateCdmInstance')",
        ).arg(so_path);
        c
    };
    if is_musl_runtime() {
        let libgcc = find_libgcc_s();
        let wv_compat = active_wv_compat_so();
        if profile.needs_fcntl64_shim {
            if !Path::new(LIBGCOMPAT_SO).is_file() || libgcc.is_none() || wv_compat.is_none() {
                return Err("Missing compatibility libraries (libgcompat/libgcc_s/liblinuxbox-wvcompat)".to_string());
            }
            cmd.env(
                "LD_PRELOAD",
                format!("{LIBGCOMPAT_SO}:{}:{}", libgcc.unwrap(), wv_compat.unwrap()),
            );
        } else if Path::new(LIBGCOMPAT_SO).is_file()
            && let Some(gcc) = libgcc
        {
            let preload = match wv_compat {
                Some(wv) => format!("{LIBGCOMPAT_SO}:{gcc}:{wv}"),
                None => format!("{LIBGCOMPAT_SO}:{gcc}"),
            };
            cmd.env("LD_PRELOAD", preload);
        }
    }
    let out = cmd.output().map_err(|e| format!("Failed running Widevine probe: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Widevine probe failed ({}): {}", out.status, stderr.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub(crate) fn fetch_bytes(url: &str, timeout_secs: u64, profile: &ArchProfile) -> Result<Vec<u8>, String> {
    let ua = format!("Kodi/21.3 (Linux; {})", profile.ua_arch);
    let timeout_str = timeout_secs.to_string();
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", &timeout_str, "-A", &ua, url])
        .output()
        .map_err(|e| format!("Failed launching curl for {url}: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("curl failed for {url}: {}", stderr.trim()));
    }
    if out.stdout.starts_with(&[0x1f, 0x8b]) {
        let mut child = Command::new("gzip")
            .arg("-dc")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed launching gzip -dc: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&out.stdout).map_err(|e| e.to_string())?;
        }
        let dec = child.wait_with_output().map_err(|e| e.to_string())?;
        if !dec.status.success() {
            return Err(format!("gzip decompress failed for {url}"));
        }
        return Ok(dec.stdout);
    }
    Ok(out.stdout)
}

pub(crate) fn install_widevine_cdm(
    home_dir: &Path,
    force: bool,
    profile: &ArchProfile,
    sources: &KodiSources,
) -> Result<(String, String), String> {
    let cdm_dir = home_dir.join(".kodi/cdm");
    fs::create_dir_all(&cdm_dir).map_err(|e| e.to_string())?;
    let so_path = cdm_dir.join("libwidevinecdm.so");

    let raw = fetch_bytes(&sources.wv_modules_url, 35, profile)?;
    let manifest: Value = serde_json::from_slice(&raw).map_err(|e| format!("Invalid Widevine manifest JSON: {e}"))?;
    let chosen = select_widevine_candidate(&manifest, profile, &sources.wv_base_url)?;

    let mut need_download = force || !so_path.is_file();
    if !need_download && !chosen.md5.is_empty() {
        let existing = fs::read(&so_path).map_err(|e| e.to_string())?;
        need_download = md5_hex(&existing) != chosen.md5;
    }
    if need_download {
        let blob = fetch_bytes(&chosen.url, 60, profile)?;
        if !chosen.md5.is_empty() {
            let got = md5_hex(&blob);
            if got != chosen.md5 {
                return Err(format!("Invalid MD5 for Widevine {}: expected {}, got {got}", chosen.ver, chosen.md5));
            }
        }
        atomic_write_file(&so_path, &blob, 0o755).map_err(|e| e.to_string())?;
    }
    let meta = json!({
        "version": chosen.ver,
        "arch": profile.norm_arch,
        "platform": chosen.matched_key,
        "os": "linux",
        "md5": chosen.md5,
    });
    let meta_txt = format!("{}\n", serde_json::to_string_pretty(&meta).unwrap_or_default());
    for fname in ["manifest.json", "widevine_config.json"] {
        atomic_write_file(cdm_dir.join(fname), meta_txt.as_bytes(), 0o644).map_err(|e| e.to_string())?;
    }
    let probe = verify_widevine_dlopen(&so_path, profile)?;
    Ok((chosen.ver, probe))
}
