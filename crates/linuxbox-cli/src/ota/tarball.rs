//! Deterministic `.tar.gz` OTA payload builder (2025-01-01 timestamps for clockless boards).

use std::collections::BTreeSet;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use flate2::Compression;
use flate2::write::GzEncoder;
use tar::{Builder, Header};
use walkdir::WalkDir;

use crate::context::AppContext;
use crate::stage::render_to_dir;

use super::build_apply_ota_script_with_delta;
use super::manifest::{
    DeltaEffects, ManifestDiff, OtaManifest, OtaOptions, classify_delta_effects,
    compute_stage_manifest, diff_manifests,
};

static OTA_STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

fn append_dir_to_tar<W: std::io::Write>(
    builder: &mut Builder<W>,
    tar_path: &str,
    mode: u32,
) -> Result<()> {
    let mut header = Header::new_gnu();
    header.set_entry_type(tar::EntryType::Directory);
    header.set_size(0);
    header.set_mode(mode);
    header.set_mtime(1_735_689_600);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    builder.append_data(&mut header, tar_path, std::io::empty())?;
    Ok(())
}

fn append_bytes_to_tar<W: std::io::Write>(
    builder: &mut Builder<W>,
    tar_path: &str,
    data: &[u8],
    mode: u32,
) -> Result<()> {
    let mut header = Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_mtime(1_735_689_600);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    builder.append_data(&mut header, tar_path, data)?;
    Ok(())
}

/// Renders a staged rootfs and packages either a delta or full `ota.tar.gz` bundle.
///
/// # Errors
/// Returns an error if rendering, manifest hashing, file reads, or tarball compression fail.
pub fn build_ota_tar_gz_delta(
    ctx: &AppContext,
    opts: &OtaOptions,
    remote_manifest: Option<&OtaManifest>,
) -> Result<(Vec<u8>, OtaManifest, Option<ManifestDiff>)> {
    let seq = OTA_STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_stage =
        std::env::temp_dir().join(format!("linuxbox_ota_stage_{}_{}", std::process::id(), seq));
    render_to_dir(ctx, &tmp_stage)?;

    let rootfs = tmp_stage.join("rootfs");
    let manifest = compute_stage_manifest(ctx, &rootfs)?;
    let manifest_json = serde_json::to_string_pretty(&manifest)? + "\n";
    fs::create_dir_all(rootfs.join("etc/linuxbox"))?;
    fs::write(rootfs.join("etc/linuxbox/manifest.json"), manifest_json.as_bytes())?;

    let can_delta = !opts.full
        && remote_manifest.is_some_and(|rem| {
            rem.board == manifest.board && rem.profiles == manifest.profiles
        });

    let (diff_opt, delta_mode, fx) = if can_delta {
        let diff = diff_manifests(remote_manifest, &manifest);
        let fx = classify_delta_effects(&diff);
        (Some(diff), true, fx)
    } else {
        (
            None,
            false,
            DeltaEffects {
                run_pkgs: true,
                restart_daemons: true,
                reload_linuxtv: true,
                reload_desktop: true,
            },
        )
    };

    let changed_set: Option<BTreeSet<String>> = diff_opt.as_ref().map(|d| {
        let mut s: BTreeSet<String> = d
            .added
            .iter()
            .chain(d.modified.iter())
            .cloned()
            .collect();
        s.insert("/etc/linuxbox/manifest.json".to_string());
        s
    });

    let apply_sh =
        build_apply_ota_script_with_delta(ctx, opts, delta_mode, &fx).replace("\r\n", "\n");
    let encoder = GzEncoder::new(Vec::new(), Compression::fast());
    let mut tar = Builder::new(encoder);

    append_bytes_to_tar(&mut tar, "apply_ota.sh", apply_sh.as_bytes(), 0o755)?;

    for entry in WalkDir::new(&rootfs).min_depth(1).sort_by_file_name() {
        let entry = entry?;
        let rel = entry.path().strip_prefix(&tmp_stage)?;
        let rel_unix = rel.to_string_lossy().replace('\\', "/");
        if entry.file_type().is_dir() {
            if !delta_mode {
                let mode = if rel_unix.ends_with("/.ssh") { 0o700 } else { 0o755 };
                append_dir_to_tar(&mut tar, &rel_unix, mode)?;
            }
            continue;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        if let Some(ref set) = changed_set {
            let root_rel = format!("/{}", rel_unix.strip_prefix("rootfs/").unwrap_or(&rel_unix));
            if !set.contains(&root_rel) {
                continue;
            }
        }
        let data = fs::read(entry.path())
            .with_context(|| format!("Reading staged file '{}'", entry.path().display()))?;

        let mode = if rel_unix.starts_with("rootfs/usr/local/bin/")
            || rel_unix.starts_with("rootfs/etc/init.d/")
            || rel_unix.ends_with("/.xinitrc")
        {
            0o755
        } else if rel_unix.ends_with("/authorized_keys") || rel_unix.ends_with(".nmconnection") {
            0o600
        } else {
            0o644
        };
        append_bytes_to_tar(&mut tar, &rel_unix, &data, mode)?;
    }

    let gz = tar.into_inner()?;
    let bytes = gz.finish()?;
    let _ = fs::remove_dir_all(&tmp_stage);
    Ok((bytes, manifest, diff_opt))
}

/// Builds a full OTA tarball and returns `(tar_gz_bytes, manifest)`.
///
/// # Errors
/// Returns an error if delta/full OTA bundle construction fails.
pub fn build_ota_tar_gz_with_manifest(
    ctx: &AppContext,
    opts: &OtaOptions,
) -> Result<(Vec<u8>, OtaManifest)> {
    let (bytes, manifest, _) = build_ota_tar_gz_delta(ctx, opts, None)?;
    Ok((bytes, manifest))
}

/// Builds a full uncompressed-descriptor OTA `.tar.gz` archive byte vector.
///
/// # Errors
/// Returns an error if bundle generation fails.
pub fn build_ota_tar_gz(ctx: &AppContext) -> Result<Vec<u8>> {
    let (bytes, _) = build_ota_tar_gz_with_manifest(ctx, &OtaOptions::default())?;
    Ok(bytes)
}
