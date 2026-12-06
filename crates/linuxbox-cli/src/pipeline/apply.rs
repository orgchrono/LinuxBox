use std::fs;
use std::time::Instant;

use anyhow::{bail, Result};
use chrono::Utc;
use linuxbox_schema::DEFAULTS;

use crate::context::AppContext;
use crate::ota::{
    compute_stage_manifest, create_remote_snapshot, diff_manifests, fetch_remote_manifest,
    run_ota_with_options, OtaOptions,
};
use crate::stage::render_to_dir;
use crate::test_suite::{run_ssh_tests_with_options, TestSuiteKind};

use super::stages::{
    elapsed_ms, fail_and_rollback, query_remote_active_mode, should_run, switch_remote_mode,
    RollbackTarget,
};
use super::{PipelineEvent, PipelineOptions, PipelineStage, PipelineSummary};

pub(crate) fn run_stage_and_plan<F>(
    ctx: &AppContext,
    host: &str,
    opts: &PipelineOptions,
    summary: &mut PipelineSummary,
    on_event: &mut F,
) -> Result<()>
where
    F: FnMut(PipelineEvent),
{
    let stage = PipelineStage::Stage;
    let stage_dir = ctx.root.join(&DEFAULTS.paths.stage_relpath);
    let local_manifest = if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        if std::env::var_os("LINUXBOX_SKIP_DAEMON_BUILD").is_none() {
            match crate::daemon_build::build_daemon_for_arch(&ctx.root, &ctx.board.arch) {
                Ok(bin_path) => {
                    let bytes = fs::metadata(&bin_path).map_or(0, |m| m.len());
                    on_event(PipelineEvent::StageLog(
                        stage,
                        format!("native linuxbox-daemon ({}) ready: {} bytes", ctx.board.arch, bytes),
                    ));
                }
                Err(err) => {
                    on_event(PipelineEvent::StageLog(
                        stage,
                        format!(
                            "[warn] native linuxbox-daemon build skipped ({err}); falling back to Python daemons"
                        ),
                    ));
                }
            }
        }
        render_to_dir(ctx, &stage_dir)?;
        let mf = compute_stage_manifest(ctx, &stage_dir.join("rootfs"))?;
        fs::write(
            stage_dir
                .join("rootfs")
                .join(DEFAULTS.paths.manifest_json.trim_start_matches('/')),
            serde_json::to_string_pretty(&mf)? + "\n",
        )?;
        summary.manifest_sha256.clone_from(&mf.manifest_sha256);
        on_event(PipelineEvent::StageOk(
            stage,
            elapsed_ms(t0),
            format!("{} files staged | sha256={}", mf.files.len(), &mf.manifest_sha256[..12]),
        ));
        Some(mf)
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
        None
    };

    let stage = PipelineStage::Plan;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        let local_mf = if let Some(ref m) = local_manifest { m.clone() } else {
            render_to_dir(ctx, &stage_dir)?;
            compute_stage_manifest(ctx, &stage_dir.join("rootfs"))?
        };
        let remote_mf = fetch_remote_manifest(host, &ctx.config.device);
        let diff = diff_manifests(remote_mf.as_ref(), &local_mf);
        summary.manifest_sha256 = local_mf.manifest_sha256;
        for p in &diff.added {
            on_event(PipelineEvent::StageLog(stage, format!("+ add {p}")));
        }
        for p in &diff.modified {
            on_event(PipelineEvent::StageLog(stage, format!("~ mod {p}")));
        }
        let info = format!(
            "added={} modified={} unchanged={} x11_changed={}",
            diff.added.len(),
            diff.modified.len(),
            diff.unchanged,
            diff.x11_changed
        );
        summary.diff = diff;
        on_event(PipelineEvent::StageOk(stage, elapsed_ms(t0), info));
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }
    Ok(())
}

fn run_verify_and_commit_stage<F>(
    ctx: &mut AppContext,
    host: &str,
    opts: &PipelineOptions,
    summary: &mut PipelineSummary,
    on_event: &mut F,
) -> Result<()>
where
    F: FnMut(PipelineEvent),
{
    let stage = PipelineStage::Verify;
    if should_run(stage, opts) && !opts.skip_tests {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        match run_ssh_tests_with_options(ctx, Some(host), opts.suite, false, None, true) {
            Ok(rep) => {
                for c in &rep.checks {
                    let tag = if c.passed { "PASS" } else { "FAIL" };
                    on_event(PipelineEvent::StageLog(
                        stage,
                        format!("[{tag}] {}::{} ({}ms) {}", c.suite, c.name, c.duration_ms, c.detail),
                    ));
                }
                summary.test_passed = rep.passed;
                summary.test_failed = rep.failed;
                let info = format!("{}/{} checks PASS", rep.passed, rep.passed + rep.failed);
                summary.report = Some(rep);
                on_event(PipelineEvent::StageOk(stage, elapsed_ms(t0), info));
            }
            Err(e) => {
                let target = RollbackTarget { host, cfg: &ctx.config.device, opts };
                return Err(fail_and_rollback(
                    &target, stage, t0, summary,
                    "Verify failed; rolling back", &e, on_event,
                ));
            }
        }
    } else {
        let reason = if opts.skip_tests { "--skip-tests" } else { "out of --from/--to range" };
        on_event(PipelineEvent::StageSkipped(stage, reason.into()));
    }

    let stage = PipelineStage::Commit;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        ctx.state.last_discovered_ip = host.to_string();
        ctx.state.last_board.clone_from(&ctx.board.id);
        ctx.state.last_ota_at = Utc::now().to_rfc3339();
        if !summary.manifest_sha256.is_empty() {
            ctx.state.last_manifest_sha256.clone_from(&summary.manifest_sha256);
        }
        ctx.save_state()?;
        let short = if summary.manifest_sha256.len() >= 12 {
            &summary.manifest_sha256[..12]
        } else {
            &summary.manifest_sha256
        };
        on_event(PipelineEvent::StageOk(
            stage,
            elapsed_ms(t0),
            format!("state committed (manifest={short})"),
        ));
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }
    Ok(())
}

pub(crate) fn should_switch_to_pcbox_for_apply(
    prior_mode: Option<&str>,
    suite: TestSuiteKind,
    force_x_restart: bool,
) -> bool {
    prior_mode == Some("linuxtv") && (suite == TestSuiteKind::Desktop || force_x_restart)
}

pub(crate) fn run_apply_and_verify<F>(
    ctx: &mut AppContext,
    host: &str,
    opts: &PipelineOptions,
    summary: &mut PipelineSummary,
    on_event: &mut F,
) -> Result<(Option<String>, bool)>
where
    F: FnMut(PipelineEvent),
{
    let stage = PipelineStage::Snapshot;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        match create_remote_snapshot(host, &ctx.config.device) {
            Ok(bp) => {
                let msg = bp
                    .as_deref()
                    .map_or_else(|| "no prior files to snapshot".to_string(), |p| format!("backup={p}"));
                summary.backup_path = bp;
                on_event(PipelineEvent::StageOk(stage, elapsed_ms(t0), msg));
            }
            Err(e) => {
                let msg = format!("{e}");
                on_event(PipelineEvent::StageFail(stage, elapsed_ms(t0), msg.clone()));
                bail!("{msg}");
            }
        }
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    let stage = PipelineStage::Apply;
    let mut prior_mode: Option<String> = None;
    let mut temporarily_left_linuxtv = false;
    if should_run(stage, opts) {
        let t0 = Instant::now();
        on_event(PipelineEvent::StageStart(stage));
        prior_mode = query_remote_active_mode(host, &ctx.config.device);
        if should_switch_to_pcbox_for_apply(
            prior_mode.as_deref(),
            opts.suite,
            opts.force_x_restart,
        ) {
            on_event(PipelineEvent::StageLog(
                stage,
                "Switching temporarily to PCBox for requested Desktop suite / X11 restart...".into(),
            ));
            switch_remote_mode(host, &ctx.config.device, "pcbox")?;
            temporarily_left_linuxtv = true;
        }
        let ota_opts = OtaOptions {
            skip_packages: opts.skip_packages,
            backup: summary.backup_path.is_none(),
            force_x_restart: opts.force_x_restart,
            full: false,
        };
        match run_ota_with_options(ctx, Some(host), false, None, &ota_opts, true) {
            Ok(res) => {
                if summary.backup_path.is_none() {
                    summary.backup_path = res.backup_path;
                }
                for line in res.stdout.lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        on_event(PipelineEvent::StageLog(stage, trimmed.to_string()));
                    }
                }
                if res.stdout.contains("Restarting PCBox session (X11)")
                    || res.stdout.contains("Restarting X11 session")
                {
                    on_event(PipelineEvent::StageLog(
                        stage,
                        "Waiting 5s for tty1/X11 to settle after restart...".into(),
                    ));
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
                on_event(PipelineEvent::StageOk(stage, elapsed_ms(t0), format!("applied to {host}")));
            }
            Err(e) => {
                let target = RollbackTarget { host, cfg: &ctx.config.device, opts };
                return Err(fail_and_rollback(
                    &target, stage, t0, summary,
                    "Running rollback from", &e, on_event,
                ));
            }
        }
    } else {
        on_event(PipelineEvent::StageSkipped(stage, "out of --from/--to range".into()));
    }

    run_verify_and_commit_stage(ctx, host, opts, summary, on_event)?;
    Ok((prior_mode, temporarily_left_linuxtv))
}

#[cfg(test)]
mod tests {
    use super::should_switch_to_pcbox_for_apply;
    use crate::test_suite::TestSuiteKind;

    #[test]
    fn linuxtv_stays_in_linuxtv_unless_desktop_or_x_restart_requested() {
        for suite in [
            TestSuiteKind::All,
            TestSuiteKind::Linuxtv,
            TestSuiteKind::System,
            TestSuiteKind::Services,
            TestSuiteKind::Leds,
        ] {
            assert!(
                !should_switch_to_pcbox_for_apply(Some("linuxtv"), suite, false),
                "suite {suite:?} should apply directly inside LinuxTV without PCBox switch"
            );
        }
        assert!(should_switch_to_pcbox_for_apply(
            Some("linuxtv"),
            TestSuiteKind::Desktop,
            false
        ));
        assert!(should_switch_to_pcbox_for_apply(
            Some("linuxtv"),
            TestSuiteKind::All,
            true
        ));
        assert!(!should_switch_to_pcbox_for_apply(
            Some("pcbox"),
            TestSuiteKind::Desktop,
            true
        ));
    }
}
