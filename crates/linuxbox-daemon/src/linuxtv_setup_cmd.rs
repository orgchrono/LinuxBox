#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Native `LinuxTV` provisioner CLI: coordinates Widevine CDM, streaming suite, and linuxtv-init.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::{RuntimeConfig, atomic_write_file, find_in_path};
use crate::linuxtv_addons_core::{RepoAddonEntry, parse_addons_xml};
use crate::linuxtv_archive_core::validate_zip_bytes;
use crate::linuxtv_setup_core::{
    ArchProfile, DEFAULT_ADDONS, DEFAULT_SOURCES_JSON, KodiSources, REQUIRED_SYSTEM_SHIMS,
    SYSTEM_BUILTIN_ADDONS, build_shim_addon_xml, detect_arch_profile, parse_kodi_sources_json,
};
use crate::linuxtv_widevine::{
    active_wv_compat_so, ensure_wvcompat_shim, ensure_xbmcbinaddons_symlink, fetch_bytes,
    install_widevine_cdm, is_musl_runtime, run_status, verify_widevine_dlopen,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SetupMode {
    Full,
    EnsureOnly,
    CheckOnly,
}

struct SetupOpts {
    home_dir: PathBuf,
    mode: SetupMode,
    skip_widevine: bool,
    skip_addons: bool,
    force: bool,
}

pub(crate) fn resolve_default_home() -> PathBuf {
    for var in ["LINUXBOX_USER", "BTV_USER"] {
        if let Ok(val) = std::env::var(var)
            && !val.trim().is_empty()
        {
            return PathBuf::from("/home").join(val.trim());
        }
    }
    if let Ok(home) = std::env::var("HOME")
        && !home.trim().is_empty()
    {
        return PathBuf::from(home.trim());
    }
    PathBuf::from("/home/box")
}

fn parse_args(args: &[String]) -> Result<SetupOpts, String> {
    let mut opts = SetupOpts {
        home_dir: resolve_default_home(),
        mode: SetupMode::Full,
        skip_widevine: false,
        skip_addons: false,
        force: false,
    };
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--home" => {
                i += 1;
                let val = args.get(i).ok_or_else(|| "--home requires a directory".to_string())?;
                opts.home_dir = PathBuf::from(val);
            }
            "--skip-widevine" => opts.skip_widevine = true,
            "--skip-addons" => opts.skip_addons = true,
            "--ensure-only" => opts.mode = SetupMode::EnsureOnly,
            "--check-only" => opts.mode = SetupMode::CheckOnly,
            "--force" => opts.force = true,
            other => return Err(format!("Unknown argument: {other}")),
        }
        i += 1;
    }
    Ok(opts)
}

fn ensure_system_python_shims(addons_dir: &Path) -> Result<Vec<&'static str>, String> {
    let mut created = Vec::new();
    for &(aid, name, ver, provider) in REQUIRED_SYSTEM_SHIMS {
        let target = addons_dir.join(aid);
        fs::create_dir_all(target.join("lib")).map_err(|e| e.to_string())?;
        let xml_path = target.join("addon.xml");
        let content = build_shim_addon_xml(aid, name, ver, provider);
        if fs::read_to_string(&xml_path).ok().as_deref() != Some(content.as_str()) {
            atomic_write_file(&xml_path, content.as_bytes(), 0o644).map_err(|e| e.to_string())?;
            created.push(aid);
        }
    }
    Ok(created)
}

struct AddonSyncCtx<'a> {
    addons_dir: &'a Path,
    force: bool,
    profile: &'a ArchProfile,
    sources: &'a KodiSources,
    catalog: &'a BTreeMap<String, RepoAddonEntry>,
}

#[derive(Default)]
struct AddonSyncState {
    visited: BTreeSet<String>,
    installed: Vec<String>,
    skipped: Vec<String>,
}

fn ensure_addon_recursive(
    aid: &str,
    optional: bool,
    ctx: &AddonSyncCtx<'_>,
    state: &mut AddonSyncState,
) -> Result<(), String> {
    if state.visited.contains(aid)
        || SYSTEM_BUILTIN_ADDONS.contains(&aid)
        || matches!(aid, "script.module.pycryptodome" | "script.module.pil")
        || aid.starts_with("kodi.binary.")
    {
        return Ok(());
    }
    state.visited.insert(aid.to_string());

    let entry = ctx.catalog.get(aid);
    let zip_url = entry
        .map(|e| e.zip_url.clone())
        .or_else(|| ctx.sources.direct_fallbacks.get(aid).cloned());
    let Some(zip_url) = zip_url else {
        if !optional {
            eprintln!("WARN: dependency/add-on '{aid}' not found in repositories");
        }
        return Ok(());
    };
    if let Some(ent) = entry {
        for (dep_id, dep_opt) in &ent.reqs {
            ensure_addon_recursive(dep_id, *dep_opt, ctx, state)?;
        }
    }
    let existing_dir = ctx.addons_dir.join(aid);
    if existing_dir.join("addon.xml").is_file() && !ctx.force {
        state.skipped.push(aid.to_string());
        return Ok(());
    }
    let zbytes = match fetch_bytes(&zip_url, 45, ctx.profile) {
        Ok(b) => b,
        Err(err) => match ctx.sources.direct_fallbacks.get(aid) {
            Some(fb) if fb != &zip_url => fetch_bytes(fb, 45, ctx.profile)?,
            _ if optional => return Ok(()),
            _ => return Err(format!("Failed downloading {aid} from {zip_url}: {err}")),
        },
    };
    validate_zip_bytes(&zbytes, aid)?;
    if existing_dir.exists() {
        let _ = fs::remove_dir_all(&existing_dir);
    }
    let tmp_zip = std::env::temp_dir().join(format!("linuxbox_addon_{}_{aid}.zip", std::process::id()));
    atomic_write_file(&tmp_zip, &zbytes, 0o644).map_err(|e| e.to_string())?;
    let extract_res = run_status(
        "unzip",
        &["-qo", tmp_zip.to_str().unwrap_or(""), "-d", ctx.addons_dir.to_str().unwrap_or("")],
    );
    let _ = fs::remove_file(&tmp_zip);
    extract_res?;
    state.installed.push(aid.to_string());
    Ok(())
}

fn install_streaming_suite(
    home_dir: &Path,
    force: bool,
    profile: &ArchProfile,
    sources: &KodiSources,
) -> Result<(Vec<String>, Vec<String>), String> {
    let addons_dir = home_dir.join(".kodi/addons");
    fs::create_dir_all(&addons_dir).map_err(|e| e.to_string())?;
    ensure_system_python_shims(&addons_dir)?;

    let mut catalog = BTreeMap::new();
    for (repo_name, xml_url, datadir) in &sources.repos {
        match fetch_bytes(xml_url, 30, profile) {
            Ok(raw) => {
                let xml = String::from_utf8_lossy(&raw);
                parse_addons_xml(&xml, repo_name, datadir, &mut catalog);
            }
            Err(err) => eprintln!("WARN: failed reading repo {repo_name} ({xml_url}): {err}"),
        }
    }
    let ctx = AddonSyncCtx { addons_dir: &addons_dir, force, profile, sources, catalog: &catalog };
    let mut state = AddonSyncState::default();
    for &target in DEFAULT_ADDONS {
        ensure_addon_recursive(target, false, &ctx, &mut state)?;
    }
    Ok((state.installed, state.skipped))
}

fn has_all_required_addons(home_dir: &Path) -> bool {
    let addons_dir = home_dir.join(".kodi/addons");
    addons_dir.is_dir()
        && DEFAULT_ADDONS.iter().all(|a| addons_dir.join(a).is_dir())
        && REQUIRED_SYSTEM_SHIMS.iter().all(|(a, _, _, _)| addons_dir.join(a).is_dir())
}

fn chown_kodi_tree(home_dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let kodi_dir = home_dir.join(".kodi");
        if crate::linuxtv_widevine::is_root() && kodi_dir.exists() && let Ok(meta) = fs::metadata(home_dir) {
            let owner = format!("{}:{}", meta.uid(), meta.gid());
            let _ = Command::new("chown").args(["-R", &owner, kodi_dir.to_str().unwrap_or("")]).status();
        }
    }
    #[cfg(not(unix))]
    let _ = home_dir;
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let Ok(opts) = crate::common_cfg::parse_cli_opts(parse_args(args)) else {
        return 2;
    };
    let raw_arch = std::env::var("LINUXBOX_BOARD_ARCH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| std::env::consts::ARCH.to_string());
    let profile = detect_arch_profile(&raw_arch);
    let sources = parse_kodi_sources_json(fs::read_to_string(DEFAULT_SOURCES_JSON).ok().as_deref());

    if opts.mode == SetupMode::CheckOnly {
        let so_path = opts.home_dir.join(".kodi/cdm/libwidevinecdm.so");
        if !so_path.is_file() {
            eprintln!("ERR: {} not found", so_path.display());
            return 1;
        }
        return match verify_widevine_dlopen(&so_path, &profile) {
            Ok(probe) => { println!("OK: {probe}"); 0 }
            Err(err) => { eprintln!("ERR: {err}"); 1 }
        };
    }

    if let Ok(state) = ensure_xbmcbinaddons_symlink() && matches!(state, "linked" | "ok") {
        println!("OK: binary add-ons mapped (/usr/bin/addons -> /usr/lib/kodi/addons: {state})");
    }

    if !opts.skip_widevine {
        let so_path = opts.home_dir.join(".kodi/cdm/libwidevinecdm.so");
        let shim_ok = !profile.needs_fcntl64_shim || !is_musl_runtime() || active_wv_compat_so().is_some();
        let mut ready = false;
        if opts.mode == SetupMode::EnsureOnly && !opts.force && shim_ok && so_path.is_file()
            && let Ok(probe) = verify_widevine_dlopen(&so_path, &profile)
        {
            println!("OK: Widevine CDM already provisioned ({probe})");
            ready = true;
        }
        if !ready {
            match ensure_wvcompat_shim(opts.force, &profile) {
                Ok(Some(so)) => println!("OK: Widevine shim ready at {so}"),
                Ok(None) => {}
                Err(e) => { eprintln!("ERR: {e}"); return 1; }
            }
            match install_widevine_cdm(&opts.home_dir, opts.force, &profile, &sources) {
                Ok((ver, probe)) => println!("OK: Widevine CDM {ver} validated ({probe})"),
                Err(e) => { eprintln!("ERR: {e}"); return 1; }
            }
        }
    }

    if !opts.skip_addons {
        if opts.mode == SetupMode::EnsureOnly && !opts.force && has_all_required_addons(&opts.home_dir) {
            println!("OK: add-ons already provisioned ({} present)", DEFAULT_ADDONS.len());
        } else {
            match install_streaming_suite(&opts.home_dir, opts.force, &profile, &sources) {
                Ok((inst, kept)) => {
                    let list = if inst.is_empty() { "none".to_string() } else { inst.join(", ") };
                    println!("OK: add-ons installed={} ({list}), kept={}", inst.len(), kept.len());
                    let addons_dir = opts.home_dir.join(".kodi/addons");
                    if addons_dir.is_dir() && find_in_path("python3").is_some() {
                        let _ = Command::new("python3")
                            .args(["-m", "compileall", "-q", "-x", r"diagnose\.py$", addons_dir.to_str().unwrap_or("")])
                            .status();
                    }
                }
                Err(e) => { eprintln!("ERR: {e}"); return 1; }
            }
        }
    }

    let home_str = opts.home_dir.to_string_lossy().into_owned();
    let init_rc = crate::linuxtv_init_cmd::run(cfg, &["--home".to_string(), home_str]);
    if init_rc != 0 {
        eprintln!("ERR: linuxtv-init failed with exit code {init_rc}");
        return init_rc;
    }

    chown_kodi_tree(&opts.home_dir);
    0
}
