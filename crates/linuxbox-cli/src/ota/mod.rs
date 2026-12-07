//! Transactional OTA execution, remote manifest inspection, and backup/rollback helpers.

pub mod manifest;
pub mod snapshot;
pub mod tarball;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use chrono::Utc;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_ssh_command, stream_bytes_ssh};

pub use manifest::{
    BACKUP_SNAPSHOT_ITEMS, DeltaEffects, ManifestDiff, OtaManifest, OtaOptions, OtaRunResult,
    classify_delta_effects, compute_stage_manifest, diff_manifests,
};
pub use snapshot::{create_remote_snapshot, rollback_remote_backup};
pub use tarball::{
    build_ota_tar_gz, build_ota_tar_gz_delta, build_ota_tar_gz_with_manifest,
};

const APPLY_OTA_SH_TEMPLATE: &str = include_str!("apply_ota.sh");

#[must_use]
pub fn build_apply_ota_script(ctx: &AppContext, opts: &OtaOptions) -> String {
    build_apply_ota_script_with_delta(
        ctx,
        opts,
        false,
        &DeltaEffects {
            run_pkgs: true,
            restart_daemons: true,
            reload_linuxtv: true,
            reload_desktop: true,
        },
    )
}

#[must_use]
pub fn build_apply_ota_script_with_delta(
    ctx: &AppContext,
    opts: &OtaOptions,
    delta_mode: bool,
    fx: &DeltaEffects,
) -> String {
    let alp_req = ctx.plan.packages.alpine_required.join(" ");
    let alp_opt = ctx.plan.packages.alpine_optional.join(" ");
    let deb_req = ctx.plan.packages.debian_required.join(" ");
    let deb_opt = ctx.plan.packages.debian_optional.join(" ");
    let svc_sysinit = ctx.plan.openrc.sysinit.join(" ");
    let svc_boot = ctx.plan.openrc.boot.join(" ");
    let svc_default = ctx.plan.openrc.default.join(" ");
    let blacklist_mods = ctx.plan.board.wifi.blacklist_modules.join(" ");
    let host_epoch = Utc::now().timestamp().to_string();
    let host_utc = Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let skip_pkgs = if opts.skip_packages { "1" } else { "0" };
    let do_backup = if opts.backup { "1" } else { "0" };
    let force_x = if opts.force_x_restart { "1" } else { "0" };
    let has_linuxtv = if ctx.config.profiles.iter().any(|p| p == "linuxtv") { "1" } else { "0" };
    let cma_mb = ctx.board.boot.cma_mb.to_string();
    let kodi_port = linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_port.to_string();
    let bflag = |b: bool| if b { "1" } else { "0" };

    let mut out = APPLY_OTA_SH_TEMPLATE.to_string();
    for (token, val) in [
        ("__USER__", ctx.config.device.user.as_str()),
        ("__HOSTNAME__", ctx.config.device.hostname.as_str()),
        ("__ALP_REQ__", &alp_req),
        ("__ALP_OPT__", &alp_opt),
        ("__DEB_REQ__", &deb_req),
        ("__DEB_OPT__", &deb_opt),
        ("__SVC_SYSINIT__", &svc_sysinit),
        ("__SVC_BOOT__", &svc_boot),
        ("__SVC_DEFAULT__", &svc_default),
        ("__BLACKLIST_MODS__", &blacklist_mods),
        ("__MIRROR__", ctx.sources.rootfs.mirror.as_str()),
        ("__BRANCH__", ctx.sources.rootfs.branch.as_str()),
        ("__HOST_EPOCH__", &host_epoch),
        ("__HOST_UTC__", &host_utc),
        ("__SKIP_PKGS__", skip_pkgs),
        ("__DO_BACKUP__", do_backup),
        ("__FORCE_X__", force_x),
        ("__HAS_LINUXTV__", has_linuxtv),
        ("__DELTA_MODE__", bflag(delta_mode)),
        ("__DELTA_RUN_PKGS__", bflag(fx.run_pkgs)),
        ("__DELTA_RESTART_DAEMONS__", bflag(fx.restart_daemons)),
        ("__DELTA_RELOAD_LINUXTV__", bflag(fx.reload_linuxtv)),
        ("__DELTA_RELOAD_DESKTOP__", bflag(fx.reload_desktop)),
        ("__CMA_MB__", &cma_mb),
        ("__BACKUP_ITEMS__", BACKUP_SNAPSHOT_ITEMS),
        ("__KODI_HOST__", linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_host.as_str()),
        ("__KODI_PORT__", &kodi_port),
    ] {
        out = out.replace(token, val);
    }
    out
}

#[must_use]
pub fn fetch_remote_manifest(host: &str, cfg: &linuxbox_schema::DeviceConfig) -> Option<OtaManifest> {
    let out = run_ssh_command(
        host,
        cfg,
        "if [ -f /etc/linuxbox/manifest.json ]; then cat /etc/linuxbox/manifest.json; elif [ -f /etc/btv/manifest.json ]; then cat /etc/btv/manifest.json; fi 2>/dev/null || true",
    )
    .ok()?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str(trimmed).ok()
}

fn execute_ssh_ota(
    ctx: &mut AppContext,
    target_ip: &str,
    payload: &[u8],
    manifest: OtaManifest,
    quiet: bool,
) -> Result<OtaRunResult> {
    if !quiet {
        println!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::CliOtaSending,
                &[
                    ("bytes", &payload.len().to_string()),
                    ("user", &ctx.config.device.user),
                    ("host", target_ip),
                ],
            )
        );
    }

    let eff_cfg = crate::ssh::privileged_device_cfg(&ctx.config.device);
    let remote_exec = if eff_cfg.user == "root" {
        "cat > /tmp/linuxbox_ota_payload.tar.gz && rm -rf /tmp/linuxbox_ota && mkdir -p /tmp/linuxbox_ota && tar -xzf /tmp/linuxbox_ota_payload.tar.gz -C /tmp/linuxbox_ota && rm -f /tmp/linuxbox_ota_payload.tar.gz && sh /tmp/linuxbox_ota/apply_ota.sh".to_string()
    } else {
        let pw = eff_cfg.ssh_password.replace('\'', "'\\''");
        format!(
            "cat > /tmp/linuxbox_ota_payload.tar.gz && printf '%s\\n' '{pw}' | sudo -S sh -c 'rm -rf /tmp/linuxbox_ota && mkdir -p /tmp/linuxbox_ota && tar -xzf /tmp/linuxbox_ota_payload.tar.gz -C /tmp/linuxbox_ota && rm -f /tmp/linuxbox_ota_payload.tar.gz && sh /tmp/linuxbox_ota/apply_ota.sh'"
        )
    };

    let output = stream_bytes_ssh(target_ip, &eff_cfg, payload, &remote_exec)?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !quiet {
        println!("{stdout}");
        if !stderr.trim().is_empty() {
            eprintln!("{stderr}");
        }
    }

    if !stdout.contains("OTA_COMMIT_SUCCESS") {
        bail!("OTA did not reach [OTA_COMMIT_SUCCESS] (exit status: {})", output.status);
    }

    let backup_path = stdout
        .lines()
        .find_map(|l| l.strip_prefix("[OTA_BACKUP_PATH] "))
        .map(|s| s.trim().to_string());

    ctx.state.last_discovered_ip.clone_from(&target_ip.to_string());
    ctx.state.last_ota_at = Utc::now().to_rfc3339();
    ctx.state.last_board.clone_from(&ctx.board.id);
    ctx.state.last_manifest_sha256 = manifest.manifest_sha256;
    ctx.save_state()?;
    if !quiet {
        println!("{}", linuxbox_i18n::t(linuxbox_i18n::MsgKey::CliOtaConfirmed));
    }
    Ok(OtaRunResult {
        host: target_ip.to_string(),
        backup_path,
        stdout,
    })
}

/// Builds and optionally streams an incremental or full OTA update to `host_opt`.
///
/// # Errors
/// Returns an error if host discovery, daemon/tarball packaging, SSH transfer, or remote execution fails.
pub fn run_ota_with_options(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    dry_run: bool,
    out_opt: Option<&Path>,
    opts: &OtaOptions,
    quiet: bool,
) -> Result<OtaRunResult> {
    if !dry_run && std::env::var_os("LINUXBOX_SKIP_DAEMON_BUILD").is_none() {
        match crate::daemon_build::build_daemon_for_arch(&ctx.root, &ctx.board.arch) {
            Ok(bin_path) => {
                if !quiet {
                    let bytes = fs::metadata(&bin_path).map_or(0, |m| m.len());
                    println!("native linuxbox-daemon ({}) ready: {} bytes", ctx.board.arch, bytes);
                }
            }
            Err(err) => {
                if !quiet {
                    eprintln!("[warn] native linuxbox-daemon build skipped ({err}); falling back to Python daemons");
                }
            }
        }
    }
    let target_ip = if dry_run {
        String::new()
    } else {
        match host_opt {
            Some(h) if !h.trim().is_empty() => h.trim().to_string(),
            _ => {
                if let (Some(found), _) = discover_box_with_options(ctx, None, quiet)? {
                    found
                } else {
                    resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
                }
            }
        }
    };

    let remote_mf = if !dry_run && !opts.full {
        fetch_remote_manifest(&target_ip, &ctx.config.device)
    } else {
        None
    };

    let (payload, manifest, diff_opt) = build_ota_tar_gz_delta(ctx, opts, remote_mf.as_ref())?;
    if !quiet
        && let Some(ref d) = diff_opt
    {
        println!(
            "[ota] Incremental delta payload: {} added, {} modified ({} unchanged skipped)",
            d.added.len(),
            d.modified.len(),
            d.unchanged
        );
    }
    if dry_run {
        let out_path = out_opt.map_or_else(|| ctx.root.join(".linuxbox").join("ota-dry-run.tar.gz"), PathBuf::from);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&out_path, &payload)?;
        if !quiet {
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliOtaDryRun,
                    &[
                        ("bytes", &payload.len().to_string()),
                        ("manifest", &manifest.manifest_sha256[..12]),
                        ("path", &out_path.display().to_string()),
                    ],
                )
            );
        }
        return Ok(OtaRunResult {
            host: String::new(),
            backup_path: None,
            stdout: String::new(),
        });
    }

    execute_ssh_ota(ctx, &target_ip, &payload, manifest, quiet)
}

/// Runs a default incremental OTA update or dry-run bundle generation.
///
/// # Errors
/// Returns an error if OTA generation, SSH streaming, or target activation fails.
pub fn run_ota(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    dry_run: bool,
    out_opt: Option<&Path>,
) -> Result<()> {
    let _ = run_ota_with_options(ctx, host_opt, dry_run, out_opt, &OtaOptions::default(), false)?;
    Ok(())
}
