use std::time::Instant;

use anyhow::{bail, Result};
use linuxbox_schema::{validate_all, DeviceConfig, DEFAULTS};

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ota::rollback_remote_backup;
use crate::ssh::{resolve_ssh_target, run_privileged_ssh, run_ssh_command};

use super::{PipelineEvent, PipelineOptions, PipelineStage, PipelineSummary};

pub(crate) fn elapsed_ms(t0: Instant) -> u64 {
    u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn should_run(stage: PipelineStage, opts: &PipelineOptions) -> bool {
    stage >= opts.from && stage <= opts.to
}

pub(crate) fn run_preflight_stage<F>(
    ctx: &mut AppContext,
    opts: &PipelineOptions,
    summary: &mut PipelineSummary,
    on_event: &mut F,
) -> Result<String>
where
    F: FnMut(PipelineEvent),
{
    let stage = PipelineStage::Preflight;
    let mut host = match opts.host.as_deref() {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip),
    };
    if !should_run(stage, opts) {
        summary.host.clone_from(&host);
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
        return Ok(host);
    }

    let t0 = Instant::now();
    on_event(PipelineEvent::StageStart(stage));
    if let Err(e) = validate_all(&ctx.config, &ctx.board, &ctx.profiles) {
        let msg = format!("SSOT validation failed: {e}");
        on_event(PipelineEvent::StageFail(stage, elapsed_ms(t0), msg.clone()));
        bail!("{msg}");
    }
    if opts.host.as_deref().map_or("", str::trim).is_empty()
        && let Ok((found_opt, disc_logs)) = discover_box_with_options(ctx, None, true)
    {
        for line in disc_logs {
            on_event(PipelineEvent::StageLog(stage, line));
        }
        if let Some(found) = found_opt {
            host = found;
        }
    }
    let ping = run_ssh_command(&host, &ctx.config.device, "echo LINUXBOX_SSH_OK");
    let ssh_ok = matches!(
        &ping,
        Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).contains("LINUXBOX_SSH_OK")
    );
    if !ssh_ok {
        let msg = format!("SSH unreachable for {}@{host}", ctx.config.device.user);
        on_event(PipelineEvent::StageFail(stage, elapsed_ms(t0), msg.clone()));
        bail!("{msg}");
    }
    summary.host.clone_from(&host);
    on_event(PipelineEvent::StageOk(
        stage,
        elapsed_ms(t0),
        format!("SSOT valid | SSH ok ({host})"),
    ));
    Ok(host)
}

pub(crate) fn query_remote_active_mode(host: &str, cfg: &DeviceConfig) -> Option<String> {
    let ms_bin = DEFAULTS.paths.mode_switch_bin.as_str();
    let cmd = format!("if [ -x {ms_bin} ]; then {ms_bin} status 2>/dev/null; fi");
    let out = run_ssh_command(host, cfg, &cmd).ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    txt.lines()
        .find_map(|ln| ln.strip_prefix("active_mode="))
        .map(|v| match v.trim() {
            "desktop" => "pcbox".to_string(),
            other => other.to_string(),
        })
}

pub(crate) fn switch_remote_mode(host: &str, cfg: &DeviceConfig, target: &str) -> Result<()> {
    let norm_target = if target == "desktop" { "pcbox" } else { target };
    let ms_bin = DEFAULTS.paths.mode_switch_bin.as_str();
    let switch_cmd = format!("{ms_bin} {norm_target}");
    let out = run_privileged_ssh(host, cfg, &switch_cmd)?;
    if !out.status.success() {
        bail!(
            "Failed to switch Box mode to '{norm_target}': {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if norm_target == "pcbox" {
        let wait_sh = concat!(
            "i=0; while [ \"$i\" -lt 35 ]; do ",
            "if pgrep -x Xorg >/dev/null 2>&1 && pgrep -x e16 >/dev/null 2>&1 && ! pgrep -x kodi-gbm >/dev/null 2>&1 && ! pgrep -x kodi.bin >/dev/null 2>&1; then ",
            "echo DESK_OK; exit 0; ",
            "fi; sleep 1; i=$((i+1)); done; exit 1"
        );
        let w = run_ssh_command(host, cfg, wait_sh)?;
        if !w.status.success() || !String::from_utf8_lossy(&w.stdout).contains("DESK_OK") {
            bail!("PCBox (Xorg + E16) did not start within 35s after exiting linuxtv mode");
        }
    } else if norm_target == "linuxtv" {
        let wait_sh = concat!(
            "i=0; while [ \"$i\" -lt 25 ]; do ",
            "if ! pgrep -x Xorg >/dev/null 2>&1 && (pgrep -x kodi-gbm >/dev/null 2>&1 || pgrep -x kodi.bin >/dev/null 2>&1); then ",
            "echo LTV_OK; exit 0; ",
            "fi; sleep 1; i=$((i+1)); done; exit 0"
        );
        let _ = run_ssh_command(host, cfg, wait_sh);
    }
    Ok(())
}

fn maybe_rollback<F>(
    host: &str,
    cfg: &DeviceConfig,
    opts: &PipelineOptions,
    stage: PipelineStage,
    summary: &mut PipelineSummary,
    label: &str,
    on_event: &mut F,
) where
    F: FnMut(PipelineEvent),
{
    if !opts.no_rollback
        && let Some(ref bp) = summary.backup_path
    {
        on_event(PipelineEvent::StageLog(stage, format!("{label} {bp}...")));
        if rollback_remote_backup(host, cfg, bp).is_ok() {
            summary.rolled_back = true;
            on_event(PipelineEvent::StageLog(stage, "Rollback completed cleanly".into()));
        }
    }
}

pub(crate) struct RollbackTarget<'a> {
    pub(crate) host: &'a str,
    pub(crate) cfg: &'a DeviceConfig,
    pub(crate) opts: &'a PipelineOptions,
}

pub(crate) fn fail_and_rollback<F>(
    target: &RollbackTarget<'_>,
    stage: PipelineStage,
    t0: Instant,
    summary: &mut PipelineSummary,
    rollback_label: &str,
    err: &anyhow::Error,
    on_event: &mut F,
) -> anyhow::Error
where
    F: FnMut(PipelineEvent),
{
    let msg = format!("{err}");
    on_event(PipelineEvent::StageFail(stage, elapsed_ms(t0), msg.clone()));
    maybe_rollback(
        target.host,
        target.cfg,
        target.opts,
        stage,
        summary,
        rollback_label,
        on_event,
    );
    anyhow::anyhow!("{msg}")
}
