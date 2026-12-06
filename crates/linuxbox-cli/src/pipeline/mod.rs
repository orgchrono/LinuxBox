pub mod apply;
pub mod stages;

use anyhow::Result;
use clap::ValueEnum;

use crate::context::AppContext;
use crate::ota::ManifestDiff;
use crate::test_suite::{SshTestReport, TestSuiteKind};
use apply::{run_apply_and_verify, run_stage_and_plan};
use stages::{run_preflight_stage, switch_remote_mode};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum PipelineStage {
    Preflight,
    Stage,
    Plan,
    Snapshot,
    Apply,
    Verify,
    Commit,
}

impl PipelineStage {
    pub const ALL: [PipelineStage; 7] = [
        Self::Preflight,
        Self::Stage,
        Self::Plan,
        Self::Snapshot,
        Self::Apply,
        Self::Verify,
        Self::Commit,
    ];

    #[must_use]
    pub fn index(self) -> usize {
        match self {
            Self::Preflight => 1,
            Self::Stage => 2,
            Self::Plan => 3,
            Self::Snapshot => 4,
            Self::Apply => 5,
            Self::Verify => 6,
            Self::Commit => 7,
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Preflight => "Preflight SSOT & SSH",
            Self::Stage => "Stage & Manifest SHA-256",
            Self::Plan => "Plan & Diff vs Box",
            Self::Snapshot => "Lock & Backup Snapshot",
            Self::Apply => "Apply OTA Bundle",
            Self::Verify => "Verify Gate (linuxbox test)",
            Self::Commit => "Commit State",
        }
    }
}

#[derive(Debug, Clone)]
// Independent CLI pipeline feature toggles mapped directly from subcommand flags.
#[allow(clippy::struct_excessive_bools)]
pub struct PipelineOptions {
    pub host: Option<String>,
    pub plan_only: bool,
    pub skip_packages: bool,
    pub skip_tests: bool,
    pub no_rollback: bool,
    pub force_x_restart: bool,
    pub suite: TestSuiteKind,
    pub from: PipelineStage,
    pub to: PipelineStage,
}

impl Default for PipelineOptions {
    fn default() -> Self {
        Self {
            host: None,
            plan_only: false,
            skip_packages: false,
            skip_tests: false,
            no_rollback: false,
            force_x_restart: false,
            suite: TestSuiteKind::All,
            from: PipelineStage::Preflight,
            to: PipelineStage::Commit,
        }
    }
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    StageStart(PipelineStage),
    StageLog(PipelineStage, String),
    StageOk(PipelineStage, u64, String),
    StageFail(PipelineStage, u64, String),
    StageSkipped(PipelineStage, String),
}

#[derive(Debug, Clone, Default)]
pub struct PipelineSummary {
    pub host: String,
    pub manifest_sha256: String,
    pub diff: ManifestDiff,
    pub backup_path: Option<String>,
    pub test_passed: usize,
    pub test_failed: usize,
    pub rolled_back: bool,
    pub report: Option<SshTestReport>,
}

/// Runs the 7-stage deploy/verify pipeline emitting structured events to `on_event`.
///
/// # Errors
/// Returns an error if preflight, staging, OTA apply, or post-apply tests fail.
pub fn run_pipeline_with_callback<F>(
    ctx: &mut AppContext,
    opts: &PipelineOptions,
    mut on_event: F,
) -> Result<PipelineSummary>
where
    F: FnMut(PipelineEvent),
{
    let mut summary = PipelineSummary::default();
    let host = run_preflight_stage(ctx, opts, &mut summary, &mut on_event)?;
    run_stage_and_plan(ctx, &host, opts, &mut summary, &mut on_event)?;

    if opts.plan_only {
        for s in [
            PipelineStage::Snapshot,
            PipelineStage::Apply,
            PipelineStage::Verify,
            PipelineStage::Commit,
        ] {
            on_event(PipelineEvent::StageSkipped(s, "--plan dry-run".into()));
        }
        return Ok(summary);
    }

    let (prior_mode, temporarily_left_linuxtv) =
        run_apply_and_verify(ctx, &host, opts, &mut summary, &mut on_event)?;
    if !summary.rolled_back
        && temporarily_left_linuxtv
        && prior_mode.as_deref() == Some("linuxtv")
    {
        on_event(PipelineEvent::StageLog(
            PipelineStage::Commit,
            "Restoring LinuxTV mode that was active before deploy...".into(),
        ));
        let _ = switch_remote_mode(&host, &ctx.config.device, "linuxtv");
    }

    Ok(summary)
}

/// Runs the 7-stage deploy/verify pipeline and prints progress to stdout/stderr.
///
/// # Errors
/// Returns an error if preflight, staging, OTA apply, or post-apply tests fail.
pub fn run_pipeline(ctx: &mut AppContext, opts: &PipelineOptions) -> Result<PipelineSummary> {
    let summary = run_pipeline_with_callback(ctx, opts, |ev| match ev {
        PipelineEvent::StageStart(s) => {
            println!("[{}/7] {}...", s.index(), s.label());
        }
        PipelineEvent::StageLog(_, msg) => {
            println!("      {msg}");
        }
        PipelineEvent::StageOk(s, ms, info) => {
            println!("[{}/7] {} [OK {}ms] -> {info}", s.index(), s.label(), ms);
        }
        PipelineEvent::StageFail(s, ms, err) => {
            eprintln!("[{}/7] {} [FAIL {}ms] -> {err}", s.index(), s.label(), ms);
        }
        PipelineEvent::StageSkipped(s, reason) => {
            println!("[{}/7] {} [SKIP] ({reason})", s.index(), s.label());
        }
    })?;
    if !opts.plan_only {
        println!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::CliDeployFinished,
                &[("host", &summary.host)],
            )
        );
    }
    Ok(summary)
}
