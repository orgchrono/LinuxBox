//! Remote SSH test suite orchestration and report persistence.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::Local;
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::context::AppContext;
use crate::discover::pick_target_host;
use crate::ssh::stream_bytes_ssh;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum TestSuiteKind {
    All,
    System,
    Desktop,
    Services,
    Leds,
    Linuxtv,
    Dev,
    Cast,
    Adb,
    Ssh,
}

impl TestSuiteKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::System => "system",
            Self::Desktop => "desktop",
            Self::Services => "services",
            Self::Leds => "leds",
            Self::Linuxtv => "linuxtv",
            Self::Dev => "dev",
            Self::Cast => "cast",
            Self::Adb => "adb",
            Self::Ssh => "ssh",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestCheckResult {
    pub suite: String,
    pub name: String,
    pub passed: bool,
    pub detail: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SshTestReport {
    pub host: String,
    pub board: String,
    pub timestamp: String,
    pub passed: usize,
    pub failed: usize,
    pub checks: Vec<TestCheckResult>,
}

#[derive(Debug, Serialize)]
struct RemoteTestSpec {
    user: String,
    hostname: String,
    web_hub_port: u16,
    kodi_jsonrpc_host: String,
    kodi_jsonrpc_port: u16,
    audio_output: String,
    cma_mb: u32,
    suite: String,
    protected_gpios: Vec<String>,
    expected_led_states: Vec<String>,
    expected_default_services: Vec<String>,
}

#[must_use]
pub fn build_test_runner_script(spec_json: &str) -> String {
    let spec_hex = hex::encode(spec_json.as_bytes());
    format!("#!/bin/sh\nexec /usr/local/bin/linuxbox-daemon self-test --spec-hex {spec_hex}\n")
}

/// Runs the full SSH self-test suite on the target device and prints a structured report.
///
/// # Errors
/// Returns an error if SSH connection fails, the report is malformed, or any check fails.
pub fn run_ssh_tests(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    suite: TestSuiteKind,
    json_out: bool,
    out_opt: Option<&Path>,
) -> Result<SshTestReport> {
    run_ssh_tests_with_options(ctx, host_opt, suite, json_out, out_opt, false)
}

fn emit_and_save_ssh_report(
    ctx: &mut AppContext,
    report: &SshTestReport,
    out_opt: Option<&Path>,
    json_out: bool,
    quiet: bool,
) -> Result<()> {
    let report_path: PathBuf = if let Some(p) = out_opt {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent)?;
        }
        p.to_path_buf()
    } else {
        let dir = ctx.root.join(&linuxbox_schema::DEFAULTS.paths.reports_relpath);
        fs::create_dir_all(&dir)?;
        let ts = Local::now().format("%Y%m%d_%H%M%S");
        dir.join(format!("ssh_test_{ts}.json"))
    };
    fs::write(&report_path, serde_json::to_string_pretty(report)?)?;

    if !quiet {
        if json_out {
            println!("{}", serde_json::to_string_pretty(report)?);
        } else {
            for c in &report.checks {
                let tag = if c.passed { "PASS" } else { "FAIL" };
                println!("  [{tag}] {:8} | {:26} | {:4}ms | {}", c.suite, c.name, c.duration_ms, c.detail);
            }
            println!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::CliTestSummary,
                    &[
                        ("passed", &report.passed.to_string()),
                        ("failed", &report.failed.to_string()),
                        ("path", &report_path.display().to_string()),
                    ],
                )
            );
        }
    }

    ctx.state.last_discovered_ip.clone_from(&report.host);
    ctx.state.last_test_passed = report.passed;
    ctx.state.last_test_failed = report.failed;
    ctx.state.last_test_at.clone_from(&report.timestamp);
    let _ = ctx.save_state();

    if report.failed > 0 {
        bail!("{} SSH test check(s) failed (see '{}')", report.failed, report_path.display());
    }
    Ok(())
}

/// Runs remote SSH verification checks for `suite`, writing JSON output to disk and returning the report.
///
/// # Errors
/// Returns an error if SSH streaming fails, report parsing fails, or any check reports failure.
pub fn run_ssh_tests_with_options(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    suite: TestSuiteKind,
    json_out: bool,
    out_opt: Option<&Path>,
    quiet: bool,
) -> Result<SshTestReport> {
    let target_ip = pick_target_host(ctx, host_opt, quiet || json_out)?;

    let spec = RemoteTestSpec {
        user: ctx.config.device.user.clone(),
        hostname: ctx.config.device.hostname.clone(),
        web_hub_port: ctx.config.desktop.web_hub_port,
        kodi_jsonrpc_host: linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_host.clone(),
        kodi_jsonrpc_port: linuxbox_schema::DEFAULTS.network.kodi_jsonrpc_port,
        audio_output: ctx.config.desktop.audio_output.alsa_card().to_string(),
        cma_mb: ctx.board.boot.cma_mb,
        suite: suite.as_str().to_string(),
        protected_gpios: ctx
            .board
            .protected_gpios
            .iter()
            .map(|p| format!("{}:{}", p.chip, p.line))
            .collect(),
        expected_led_states: ctx.board.led_states.iter().map(|s| s.name.clone()).collect(),
        expected_default_services: ctx.plan.openrc.default.clone(),
    };
    let spec_json = serde_json::to_string(&spec)?;
    let runner = build_test_runner_script(&spec_json).replace("\r\n", "\n");

    let remote_exec = if ctx.config.device.user == "root" {
        "sh -s".to_string()
    } else {
        let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");
        format!("cat > /tmp/.linuxbox_st && printf '%s\\n' '{pw}' | sudo -S sh /tmp/.linuxbox_st; rc=$?; rm -f /tmp/.linuxbox_st; exit $rc")
    };

    if !json_out && !quiet {
        println!(
            "[test] {} ({}@{} | {})...",
            suite.as_str(),
            ctx.config.device.user,
            target_ip,
            ctx.board.id
        );
    }

    let output = stream_bytes_ssh(&target_ip, &ctx.config.device, runner.as_bytes(), &remote_exec)?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let json_line = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_TEST_REPORT_JSON:"))
        .with_context(|| {
            format!(
                "Test runner did not emit LINUXBOX_TEST_REPORT_JSON (status={}):\nstdout={stdout}\nstderr={stderr}",
                output.status
            )
        })?;

    let checks: Vec<TestCheckResult> = serde_json::from_str(json_line)
        .context("Failed to parse remote LINUXBOX_TEST_REPORT_JSON")?;
    let passed = checks.iter().filter(|c| c.passed).count();
    let failed = checks.len().saturating_sub(passed);

    let report = SshTestReport {
        host: target_ip,
        board: ctx.board.id.clone(),
        timestamp: Local::now().to_rfc3339(),
        passed,
        failed,
        checks,
    };

    emit_and_save_ssh_report(ctx, &report, out_opt, json_out, quiet)?;
    Ok(report)
}
