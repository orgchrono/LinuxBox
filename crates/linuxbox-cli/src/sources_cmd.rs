use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Result};
use clap::{Subcommand, ValueEnum};

use crate::builder_cmd::{
    ensure_cached_download, fetch_github_release_asset, resolve_image_source,
};
use crate::context::AppContext;

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum FetchTarget {
    All,
    Rkbin,
    #[value(alias = "alpine")]
    Rootfs,
    Armbian,
    Libreelec,
}

#[derive(Debug, Subcommand)]
pub enum SourcesAction {
    /// Lista todas as referencias upstream configuradas em sources.toml e estado do cache local
    List,
    /// Verifica conectividade HTTP/API com os servidores upstream
    Check,
    /// Baixa e valida por SHA-256 os artefatos upstream para .linuxbox/cache/
    Fetch {
        #[arg(long, value_enum, default_value_t = FetchTarget::All)]
        target: FetchTarget,
    },
}

fn cache_badge(cache_dir: &Path, filename: &str) -> String {
    let trimmed = filename.trim();
    if trimmed.is_empty() {
        return "-".to_string();
    }
    if cache_dir.join(trimmed).is_file() {
        format!("CACHED (.linuxbox/cache/{trimmed})")
    } else {
        "not downloaded".to_string()
    }
}

fn sha_badge(sha: &str, has_api_fallback: bool) -> String {
    let s = sha.trim();
    if !s.is_empty() {
        format!("pinned ({s})")
    } else if has_api_fallback {
        "auto-api".to_string()
    } else {
        "manual".to_string()
    }
}

fn minirootfs_filename(url: &str) -> &str {
    url.trim()
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("minirootfs.tar.gz")
}

#[must_use]
pub fn render_sources_summary(ctx: &AppContext) -> String {
    let src = &ctx.sources;
    let cache_dir = ctx.root.join(".linuxbox").join("cache");
    let mut out = String::new();

    let _ = writeln!(out, "=== LinuxBox Upstream Sources (sources.toml v{}) ===", src.version);

    let _ = writeln!(out, "\n[1/4] Rockchip (rkbin / Maskrom)");
    let _ = writeln!(out, "  loader_name     : {}", src.rkbin.loader_name);
    let _ = writeln!(out, "  loader_url      : {}", src.rkbin.loader_url);
    let _ = writeln!(out, "  sha256          : {}", sha_badge(&src.rkbin.loader_sha256, false));
    let _ = writeln!(out, "  cache           : {}", cache_badge(&cache_dir, &src.rkbin.loader_name));
    let _ = writeln!(out, "  repo_url        : {}", src.rkbin.repo_url);
    if !src.rkbin.alt_loader_url.is_empty() {
        let _ = writeln!(out, "  alt_loader_url  : {}", src.rkbin.alt_loader_url);
    }
    if !src.rkbin.rkdeveloptool_url.is_empty() {
        let _ = writeln!(out, "  rkdeveloptool   : {}", src.rkbin.rkdeveloptool_url);
    }
    if !src.rkbin.notes.is_empty() {
        let _ = writeln!(out, "  notes           : {}", src.rkbin.notes);
    }

    let _ = writeln!(out, "\n[2/4] Armbian (images.armbian + images.multitool)");
    let arm = &src.images.armbian;
    let arm_api = !arm.releases_api_url.trim().is_empty() && !arm.asset_contains.is_empty();
    let _ = writeln!(out, "  filename        : {}", arm.filename);
    let _ = writeln!(out, "  url             : {}", arm.url);
    let _ = writeln!(out, "  sha256          : {}", sha_badge(&arm.sha256, arm_api));
    let _ = writeln!(out, "  cache           : {}", cache_badge(&cache_dir, &arm.filename));
    if !arm.page_url.is_empty() {
        let _ = writeln!(out, "  page_url        : {}", arm.page_url);
    }
    if !arm.releases_url.is_empty() {
        let _ = writeln!(out, "  releases_url    : {}", arm.releases_url);
    }
    if !arm.releases_api_url.is_empty() {
        let _ = writeln!(
            out,
            "  releases_api    : {} (filter: {:?})",
            arm.releases_api_url, arm.asset_contains
        );
    }
    if !arm.repo_url.is_empty() {
        let _ = writeln!(out, "  repo_url        : {}", arm.repo_url);
    }
    if !arm.role.is_empty() {
        let _ = writeln!(out, "  role            : {}", arm.role);
    }
    if let Some(mt) = &src.images.multitool {
        let _ = writeln!(out, "  multitool.file  : {}", mt.filename);
        let _ = writeln!(out, "  multitool.url   : {}", if mt.url.is_empty() { "(manual via page_url)" } else { &mt.url });
        if !mt.page_url.is_empty() {
            let _ = writeln!(out, "  multitool.page  : {}", mt.page_url);
        }
        if !mt.role.is_empty() {
            let _ = writeln!(out, "  multitool.role  : {}", mt.role);
        }
    }

    let _ = writeln!(out, "\n[3/4] Rootfs Base & Layers ({} / {} {} [{}])", src.rootfs.provider, src.rootfs.branch, src.rootfs.arch, src.rootfs.layers.core);
    let _ = writeln!(out, "  nura.home_url   : {}", src.nura.home_url);
    let _ = writeln!(out, "  nura.wiki_url   : {}", src.nura.wiki_url);
    let _ = writeln!(out, "  nura.pmbootstrap: {}", src.nura.pmbootstrap_repo);
    let _ = writeln!(out, "  nura.pmaports   : {}", src.nura.pmaports_repo);
    let _ = writeln!(out, "  nura.target     : {}", src.nura.device_target);
    let _ = writeln!(out, "  nura.mirror     : {}", src.nura.repo_mirror);
    let _ = writeln!(out, "  nura.images     : {}", src.nura.images_url);
    if !src.nura.notes.is_empty() {
        let _ = writeln!(out, "  nura.notes      : {}", src.nura.notes);
    }
    let mini_name = minirootfs_filename(&src.rootfs.minirootfs_url);
    let _ = writeln!(out, "  rootfs.mirror   : {} ({:?})", src.rootfs.mirror, src.rootfs.repos);
    let _ = writeln!(out, "  rootfs.layers   : {}, {}, {}", src.rootfs.layers.core, src.rootfs.layers.tv, src.rootfs.layers.pc);
    let _ = writeln!(out, "  rootfs.url      : {}", src.rootfs.minirootfs_url);
    let _ = writeln!(out, "  rootfs.sha256   : {}", sha_badge(&src.rootfs.minirootfs_sha256, false));
    let _ = writeln!(out, "  rootfs.cache    : {}", cache_badge(&cache_dir, mini_name));

    let _ = writeln!(out, "\n[4/4] LibreELEC & Kodi LinuxTV (images.libreelec + kodi)");
    let le = &src.images.libreelec;
    let _ = writeln!(out, "  libreelec.file  : {}", le.filename);
    let _ = writeln!(out, "  libreelec.url   : {}", le.url);
    let _ = writeln!(out, "  libreelec.sha256: {}", sha_badge(&le.sha256, false));
    let _ = writeln!(out, "  libreelec.cache : {}", cache_badge(&cache_dir, &le.filename));
    if !le.page_url.is_empty() {
        let _ = writeln!(out, "  libreelec.page  : {}", le.page_url);
    }
    if !le.releases_url.is_empty() {
        let _ = writeln!(out, "  libreelec.rels  : {}", le.releases_url);
    }
    if !le.repo_url.is_empty() {
        let _ = writeln!(out, "  libreelec.repo  : {}", le.repo_url);
    }
    if !le.role.is_empty() {
        let _ = writeln!(out, "  libreelec.role  : {}", le.role);
    }
    let _ = writeln!(out, "  kodi.series     : {}", src.kodi.release_series);
    let _ = writeln!(out, "  widevine.mod    : {}", src.kodi.widevine_modules_url);
    let _ = writeln!(out, "  widevine.base   : {}", src.kodi.widevine_base_url);
    for repo in &src.kodi.repos {
        let _ = writeln!(out, "  kodi.repo[{:<10}] xml={} | zip_fallback={}", repo.id, repo.xml_url, if repo.zip_fallback_url.is_empty() { "-" } else { &repo.zip_fallback_url });
    }

    out
}

/// Prints the configured SSOT upstream source catalog.
///
/// # Errors
/// Returns `Ok(())` cleanly (infallible interface matching sibling CLI subcommands).
pub fn run_sources_list(ctx: &AppContext) -> Result<()> {
    print!("{}", render_sources_summary(ctx));
    Ok(())
}

fn check_http_url(url: &str) -> std::result::Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL vazia".to_string());
    }
    let null_sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let head = Command::new("curl")
        .args([
            "-fsSIL",
            "--connect-timeout",
            "10",
            "--max-time",
            "15",
            "-A",
            "LinuxBox-CLI",
            trimmed,
        ])
        .output();
    if let Ok(out) = head
        && out.status.success()
    {
        return Ok(());
    }

    let range_get = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "15",
            "-r",
            "0-0",
            "-o",
            null_sink,
            "-A",
            "LinuxBox-CLI",
            trimmed,
        ])
        .output()
        .map_err(|e| format!("failed to invoke curl: {e}"))?;
    if range_get.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&range_get.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        format!("curl exited with {}", range_get.status)
    } else {
        stderr
    })
}

/// Verifies HTTP/API reachability of every upstream source declared in `sources.toml`.
///
/// # Errors
/// Returns an error if one or more required upstream URLs or GitHub API checks fail.
pub fn run_sources_check(ctx: &AppContext) -> Result<()> {
    let src = &ctx.sources;
    let mut checks: Vec<(String, String)> = vec![
        ("rkbin.loader_url".into(), src.rkbin.loader_url.clone()),
        ("rkbin.repo_url".into(), src.rkbin.repo_url.clone()),
        ("nura.home_url".into(), src.nura.home_url.clone()),
        ("nura.wiki_url".into(), src.nura.wiki_url.clone()),
        ("nura.pmbootstrap_repo".into(), src.nura.pmbootstrap_repo.clone()),
        ("rootfs.minirootfs_url".into(), src.rootfs.minirootfs_url.clone()),
        ("images.libreelec.url".into(), src.images.libreelec.url.clone()),
        ("kodi.widevine_modules_url".into(), src.kodi.widevine_modules_url.clone()),
    ];
    for repo in &src.kodi.repos {
        checks.push((format!("kodi.repos[{}].xml_url", repo.id), repo.xml_url.clone()));
    }

    let mut failures = 0usize;
    for (label, url) in checks {
        if url.trim().is_empty() {
            println!("[FAIL] {label}: empty required URL in sources.toml");
            failures += 1;
            continue;
        }
        match check_http_url(&url) {
            Ok(()) => println!("[OK]   {label} -> {url}"),
            Err(err) => {
                println!("[FAIL] {label} -> {url} ({err})");
                failures += 1;
            }
        }
    }

    // Armbian uses special check: direct URL with GitHub Releases API fallback
    let arm = &src.images.armbian;
    if !arm.url.trim().is_empty() && check_http_url(&arm.url).is_ok() {
        println!("[OK]   images.armbian.url -> {}", arm.url);
    } else if !arm.releases_api_url.trim().is_empty() && !arm.asset_contains.is_empty() {
        match fetch_github_release_asset(&arm.releases_api_url, &arm.asset_contains) {
            Ok((name, dl_url, sha)) => println!(
                "[FALLBACK-API OK] images.armbian -> {name} (url={dl_url}, sha256={sha})"
            ),
            Err(err) => {
                println!("[FAIL] images.armbian -> direct URL unavailable and API fallback failed: {err}");
                failures += 1;
            }
        }
    } else {
        println!("[FAIL] images.armbian -> {}", arm.url);
        failures += 1;
    }

    if failures > 0 {
        bail!("{failures} upstream source(s) failed HTTP/API check");
    }
    println!("[sources] All primary upstream sources are reachable.");
    Ok(())
}

/// Downloads and SHA-256 verifies cached upstream artifacts requested by `target`.
///
/// # Errors
/// Returns an error if downloads fail or SHA-256 verification does not match.
pub fn run_sources_fetch(ctx: &AppContext, target: FetchTarget) -> Result<()> {
    let cache_dir = ctx.root.join(".linuxbox").join("cache");
    let src = &ctx.sources;

    if matches!(target, FetchTarget::All | FetchTarget::Rkbin) {
        let p = ensure_cached_download(
            &cache_dir,
            &src.rkbin.loader_name,
            &src.rkbin.loader_url,
            &src.rkbin.loader_sha256,
        )?;
        println!("[fetch] rkbin OK -> {}", p.display());
    }
    if matches!(target, FetchTarget::All | FetchTarget::Rootfs) {
        let mini_name = minirootfs_filename(&src.rootfs.minirootfs_url);
        let p = ensure_cached_download(
            &cache_dir,
            mini_name,
            &src.rootfs.minirootfs_url,
            &src.rootfs.minirootfs_sha256,
        )?;
        println!("[fetch] {} minirootfs OK -> {}", src.rootfs.provider, p.display());
    }
    if matches!(target, FetchTarget::All | FetchTarget::Armbian) {
        let p = resolve_image_source(&cache_dir, &src.images.armbian, "armbian")?;
        println!("[fetch] armbian OK -> {}", p.display());
    }
    if matches!(target, FetchTarget::All | FetchTarget::Libreelec) {
        let p = resolve_image_source(&cache_dir, &src.images.libreelec, "libreelec")?;
        println!("[fetch] libreelec OK -> {}", p.display());
    }
    Ok(())
}

/// Dispatches `linuxbox sources <list|check|fetch>` subcommands.
///
/// # Errors
/// Returns an error if checking or fetching upstream sources fails.
pub fn run_sources(ctx: &AppContext, action: Option<SourcesAction>) -> Result<()> {
    match action.unwrap_or(SourcesAction::List) {
        SourcesAction::List => run_sources_list(ctx),
        SourcesAction::Check => run_sources_check(ctx),
        SourcesAction::Fetch { target } => run_sources_fetch(ctx, target),
    }
}
