use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use linuxbox_schema::ImageSource;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::context::AppContext;

/// Computes the lowercase hex SHA-256 digest of a file.
///
/// # Errors
/// Returns an error if the file cannot be opened or read.
pub fn compute_sha256(path: &Path) -> Result<String> {
    let mut f = File::open(path)
        .with_context(|| format!("Failed to open '{}' for SHA-256 check", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 65_536];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Verifies `path` against `expected_hex` when non-empty.
///
/// # Errors
/// Returns an error if hashing fails or the digest mismatches.
pub fn verify_sha256_if_configured(path: &Path, expected_hex: &str) -> Result<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Ok(());
    }
    let actual = compute_sha256(path)?;
    if actual != expected {
        bail!(
            "SHA-256 mismatch for '{}': expected {expected}, got {actual}",
            path.display()
        );
    }
    Ok(())
}

/// Downloads `url` into `cache_dir/filename` if missing or failing checksum, then verifies SHA-256.
///
/// # Errors
/// Returns an error on empty URL, unsafe filename, download failure, or checksum mismatch.
pub fn ensure_cached_download(
    cache_dir: &Path,
    filename: &str,
    url: &str,
    expected_sha256: &str,
) -> Result<PathBuf> {
    let trimmed_url = url.trim();
    if trimmed_url.is_empty() {
        bail!("Empty download URL for '{filename}'");
    }
    if filename.trim().is_empty()
        || filename.contains("..")
        || filename.contains('/')
        || filename.contains('\\')
    {
        bail!("Invalid cache filename: '{filename}'");
    }
    fs::create_dir_all(cache_dir)?;
    let dst = cache_dir.join(filename);
    if dst.is_file() {
        if expected_sha256.trim().is_empty() {
            println!("[cache] Using cached file '{}'", dst.display());
            return Ok(dst);
        }
        if verify_sha256_if_configured(&dst, expected_sha256).is_ok() {
            println!("[cache] Cached SHA-256 verified: '{}'", dst.display());
            return Ok(dst);
        }
        let _ = fs::remove_file(&dst);
    }

    let tmp_part = cache_dir.join(format!("{filename}.part"));
    let _ = fs::remove_file(&tmp_part);
    println!("[download] Downloading '{filename}' from '{trimmed_url}'...");
    let status = Command::new("curl")
        .args(["-fSL", "--retry", "2", "--connect-timeout", "15", "-o"])
        .arg(&tmp_part)
        .arg(trimmed_url)
        .status()
        .context("Failed to execute 'curl' for cached download")?;
    if !status.success() {
        let _ = fs::remove_file(&tmp_part);
        bail!("Download failed ({status}) for '{trimmed_url}'");
    }
    if let Err(e) = verify_sha256_if_configured(&tmp_part, expected_sha256) {
        let _ = fs::remove_file(&tmp_part);
        return Err(e);
    }
    fs::rename(&tmp_part, &dst)
        .with_context(|| format!("Failed to move '{}' to '{}'", tmp_part.display(), dst.display()))?;
    println!("[download] Verified and saved to '{}'", dst.display());
    Ok(dst)
}

fn is_signature_or_checksum_asset(name_lower: &str) -> bool {
    [".sha", ".sha256", ".asc", ".sig", ".torrent"]
        .iter()
        .any(|ext| name_lower.ends_with(ext))
}

/// Resolves the first matching asset `(name, download_url, sha256)` from a GitHub Releases API JSON response.
///
/// # Errors
/// Returns an error if parsing fails or no asset matches all `required_substrings`.
pub fn resolve_github_release_asset(
    api_json: &str,
    required_substrings: &[String],
) -> Result<(String, String, String)> {
    let parsed: Value = serde_json::from_str(api_json)
        .context("Failed to parse GitHub releases API JSON")?;
    let releases: Vec<&Value> = match &parsed {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![&parsed],
        _ => bail!("Unexpected GitHub releases API response (expected array or object)"),
    };

    let needles: Vec<String> = required_substrings
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if needles.is_empty() {
        bail!("Empty asset_contains while resolving GitHub release");
    }

    for release in releases {
        let Some(assets) = release.get("assets").and_then(Value::as_array) else {
            continue;
        };
        for asset in assets {
            let Some(name) = asset.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(dl_url) = asset.get("browser_download_url").and_then(Value::as_str) else {
                continue;
            };
            let name_lower = name.to_ascii_lowercase();
            if is_signature_or_checksum_asset(&name_lower) {
                continue;
            }
            if needles.iter().all(|n| name_lower.contains(n)) {
                let raw_digest = asset
                    .get("digest")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let sha256 = raw_digest
                    .strip_prefix("sha256:")
                    .unwrap_or(raw_digest)
                    .trim()
                    .to_ascii_lowercase();
                return Ok((name.to_string(), dl_url.to_string(), sha256));
            }
        }
    }

    bail!(
        "No asset found in GitHub API matching: {}",
        required_substrings.join(", ")
    );
}

/// Fetches a GitHub Releases API JSON endpoint via `curl` and resolves a matching asset.
///
/// # Errors
/// Returns an error if `curl` fails, the response is invalid UTF-8, or no asset matches.
pub fn fetch_github_release_asset(
    api_url: &str,
    required_substrings: &[String],
) -> Result<(String, String, String)> {
    let trimmed = api_url.trim();
    if trimmed.is_empty() {
        bail!("Empty releases_api_url");
    }
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--connect-timeout",
            "15",
            "--max-time",
            "30",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: LinuxBox-CLI",
            trimmed,
        ])
        .output()
        .with_context(|| format!("Failed to query GitHub Releases API '{trimmed}'"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        bail!(
            "Releases API request '{trimmed}' failed ({}): {}",
            output.status,
            err.trim()
        );
    }
    let body = String::from_utf8(output.stdout)
        .context("Releases API response is not valid UTF-8")?;
    resolve_github_release_asset(&body, required_substrings)
}

/// Resolves a base image file from direct URL or GitHub Releases API fallback into `cache_dir`.
///
/// # Errors
/// Returns an error if neither direct URL nor API fallback yields a valid cached image.
pub fn resolve_image_source(
    cache_dir: &Path,
    img_src: &ImageSource,
    section_name: &str,
) -> Result<PathBuf> {
    let mut direct_err: Option<String> = None;
    if !img_src.url.trim().is_empty() {
        match ensure_cached_download(cache_dir, &img_src.filename, &img_src.url, &img_src.sha256) {
            Ok(path) => return Ok(path),
            Err(err) => direct_err = Some(err.to_string()),
        }
    }

    if !img_src.releases_api_url.trim().is_empty() && !img_src.asset_contains.is_empty() {
        println!(
            "[sources] Resolving official '{section_name}' release via API {}...",
            img_src.releases_api_url
        );
        match fetch_github_release_asset(&img_src.releases_api_url, &img_src.asset_contains) {
            Ok((name, dl_url, digest)) => {
                match ensure_cached_download(cache_dir, &name, &dl_url, &digest) {
                    Ok(path) => return Ok(path),
                    Err(err) => {
                        direct_err = Some(format!(
                            "{}; API fallback '{name}' failed: {err}",
                            direct_err.unwrap_or_else(|| "missing direct URL".to_string())
                        ));
                    }
                }
            }
            Err(err) => {
                direct_err = Some(format!(
                    "{}; API fallback failed: {err}",
                    direct_err.unwrap_or_else(|| "missing direct URL".to_string())
                ));
            }
        }
    }

    let mut hints = Vec::new();
    if !img_src.page_url.trim().is_empty() {
        hints.push(format!("Page: {}", img_src.page_url.trim()));
    }
    if !img_src.releases_url.trim().is_empty() {
        hints.push(format!("Releases: {}", img_src.releases_url.trim()));
    }
    let hint_suffix = if hints.is_empty() {
        String::new()
    } else {
        format!(" ({})", hints.join(" | "))
    };
    let reason = direct_err.unwrap_or_else(|| format!("empty URL in [images.{section_name}]"));
    bail!(
        "Could not obtain base image for '{section_name}': {reason}. \
Pass --base-image <path/to/image.img.xz> or update [images.{section_name}] in sources.toml.{hint_suffix}"
    )
}

pub(crate) fn resolve_rkbin_loader(ctx: &AppContext) -> Result<Option<PathBuf>> {
    let cache_dir = ctx.root.join(".linuxbox/cache");
    let loader = cache_dir.join(&ctx.sources.rkbin.loader_name);
    if loader.is_file() {
        verify_sha256_if_configured(&loader, &ctx.sources.rkbin.loader_sha256)?;
        return Ok(Some(loader));
    }
    if !ctx.sources.rkbin.loader_url.trim().is_empty() {
        return Ok(Some(ensure_cached_download(
            &cache_dir,
            &ctx.sources.rkbin.loader_name,
            &ctx.sources.rkbin.loader_url,
            &ctx.sources.rkbin.loader_sha256,
        )?));
    }
    Ok(None)
}
