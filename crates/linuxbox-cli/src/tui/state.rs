//! TUI `ViewModel`: tab state, pipeline/test telemetry, menu builders, and state reducers.

use std::sync::mpsc::Receiver;

use crate::context::AppContext;
use crate::pipeline::{PipelineEvent, PipelineStage, PipelineSummary};
use crate::test_suite::SshTestReport;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Pipeline,
    Tests,
    Leds,
    Config,
    Tools,
}

impl TabKind {
    pub const ALL: [TabKind; 5] = [
        TabKind::Pipeline,
        TabKind::Tests,
        TabKind::Leds,
        TabKind::Config,
        TabKind::Tools,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::Pipeline => 0,
            Self::Tests => 1,
            Self::Leds => 2,
            Self::Config => 3,
            Self::Tools => 4,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Pipeline => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabPipeline),
            Self::Tests => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabTests),
            Self::Leds => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabLeds),
            Self::Config => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabConfig),
            Self::Tools => linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiTabTools),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageStatus {
    Pending,
    Running,
    Ok(u64),
    Fail(u64),
    Skip,
}

#[derive(Debug, Clone)]
pub struct StageRow {
    pub stage: PipelineStage,
    pub status: StageStatus,
    pub detail: String,
}

pub enum WorkerMsg {
    PipelineEv(PipelineEvent),
    PipelineDone(Box<AppContext>, Result<PipelineSummary, String>),
    TestDone(Box<AppContext>, Result<SshTestReport, String>),
    BgDone(Box<AppContext>, Result<Vec<String>, String>),
}

// Interactive TUI session UI flags representing distinct operator state toggles.
#[allow(clippy::struct_excessive_bools)]
pub struct TuiApp {
    pub ctx: AppContext,
    pub tab: TabKind,
    pub list_idx: usize,
    pub skip_packages: bool,
    pub verify_gate: bool,
    pub backup_rollback: bool,
    pub stages: Vec<StageRow>,
    pub last_report: Option<SshTestReport>,
    pub logs: Vec<String>,
    pub log_scroll: u16,
    pub busy: bool,
    pub busy_label: String,
    pub spinner: usize,
    pub rx: Option<Receiver<WorkerMsg>>,
}

impl TuiApp {
    pub fn new(ctx: AppContext) -> Self {
        let stages = PipelineStage::ALL
            .iter()
            .map(|&s| StageRow {
                stage: s,
                status: StageStatus::Pending,
                detail: String::new(),
            })
            .collect();
        let mut logs = vec![format!(
            "LinuxBox TUI v{} ready | Edition={} | Board={} | Audio={} | IP={}",
            env!("CARGO_PKG_VERSION"),
            ctx.plan.effective_edition_id(),
            ctx.board.id,
            ctx.config.desktop.audio_output.as_str(),
            if ctx.state.last_discovered_ip.is_empty() {
                "(undiscovered)"
            } else {
                &ctx.state.last_discovered_ip
            }
        )];
        if !ctx.state.last_manifest_sha256.is_empty() {
            logs.push(format!(
                "Last applied manifest: {} ({})",
                &ctx.state.last_manifest_sha256[..ctx.state.last_manifest_sha256.len().min(12)],
                ctx.state.last_ota_at
            ));
        }
        Self {
            ctx,
            tab: TabKind::Pipeline,
            list_idx: 0,
            skip_packages: false,
            verify_gate: true,
            backup_rollback: true,
            stages,
            last_report: None,
            logs,
            log_scroll: 0,
            busy: false,
            busy_label: String::new(),
            spinner: 0,
            rx: None,
        }
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        self.logs.push(msg.into());
        if self.logs.len() > 400 {
            let drain = self.logs.len() - 400;
            self.logs.drain(0..drain);
        }
        self.log_scroll = u16::try_from(self.logs.len().saturating_sub(14)).unwrap_or(u16::MAX);
    }

    pub fn tab_items(&self) -> Vec<String> {
        match self.tab {
            TabKind::Pipeline => vec![
                "Run Full Deploy [1/7 -> 7/7] (Enter / r)".into(),
                "Run Plan / Dry-Run Diff (p)".into(),
                format!(
                    "[{}] --skip-packages (fast deploy without apk)",
                    if self.skip_packages { "x" } else { " " }
                ),
                format!(
                    "[{}] Verify Gate (linuxbox test after apply)",
                    if self.verify_gate { "x" } else { " " }
                ),
                format!(
                    "[{}] Automatic Backup + Rollback",
                    if self.backup_rollback { "x" } else { " " }
                ),
            ],
            TabKind::Tests => vec![
                "Run Suite: ALL (system + desktop + services + leds)".into(),
                "Run Suite: SYSTEM".into(),
                "Run Suite: DESKTOP".into(),
                "Run Suite: SERVICES".into(),
                "Run Suite: LEDS (debugfs readback)".into(),
            ],
            TabKind::Leds => {
                let mut items: Vec<String> = self
                    .ctx
                    .board
                    .led_states
                    .iter()
                    .map(|s| {
                        let clr = if s.color.is_empty() { s.name.as_str() } else { s.color.as_str() };
                        format!("Apply state: [{}] {} ({clr})", s.group.as_str(), s.name)
                    })
                    .collect();
                items.extend([
                    "Semantic: online (solid green)".into(),
                    "Semantic: busy (lime)".into(),
                    "Semantic: warning (orange / error)".into(),
                    "Semantic: standby (dim red)".into(),
                    "Semantic: shutdown (bright red)".into(),
                    "Semantic: night (all off)".into(),
                    "Inspect free pins (pinmux + bus pruning)".into(),
                    "Pre-screen GPIO lines (electrical-probe)".into(),
                    "Run visual Test-Cycle (1.5s)".into(),
                    "Calibrate NET window only (fast, keeps Power)".into(),
                    "Run full Tri-State calibrator (writes SSOT)".into(),
                    "Show current LED status".into(),
                ]);
                items
            }
            TabKind::Config => vec![
                "Validate full SSOT (linuxbox validate)".into(),
                "Export JSON Schemas (schemas/)".into(),
                "Render Stage (.linuxbox/stage)".into(),
            ],
            TabKind::Tools => vec![
                "Discover Box on LAN (Discover SSH)".into(),
                "Capture full diagnostics (linuxbox logs)".into(),
                "Open interactive SSH shell".into(),
                "Open UART serial monitor (115200)".into(),
                "Build Linux OS image (linuxbox build --target linuxbox)".into(),
                "Flash USB image / Maskrom instructions".into(),
            ],
        }
    }

    pub fn clamp_idx(&mut self) {
        let len = self.tab_items().len();
        if len == 0 {
            self.list_idx = 0;
        } else if self.list_idx >= len {
            self.list_idx = len - 1;
        }
    }

    pub fn reset_stages(&mut self) {
        for s in &mut self.stages {
            s.status = StageStatus::Pending;
            s.detail.clear();
        }
    }

    pub fn apply_worker_msg(&mut self, msg: WorkerMsg) -> bool {
        match msg {
            WorkerMsg::PipelineEv(ev) => {
                match ev {
                    PipelineEvent::StageStart(s) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Running;
                        }
                        self.push_log(format!("[{}/7] {}...", s.index(), s.label()));
                    }
                    PipelineEvent::StageLog(_, line) => self.push_log(format!("  {line}")),
                    PipelineEvent::StageOk(s, ms, info) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Ok(ms);
                            row.detail.clone_from(&info);
                        }
                        self.push_log(format!("[{}/7] {} [OK {}ms] {info}", s.index(), s.label(), ms));
                    }
                    PipelineEvent::StageFail(s, ms, err) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Fail(ms);
                            row.detail.clone_from(&err);
                        }
                        self.push_log(format!("[{}/7] {} [FAIL {}ms] {err}", s.index(), s.label(), ms));
                    }
                    PipelineEvent::StageSkipped(s, reason) => {
                        if let Some(row) = self.stages.iter_mut().find(|r| r.stage == s) {
                            row.status = StageStatus::Skip;
                            row.detail = reason;
                        }
                    }
                }
                false
            }
            WorkerMsg::PipelineDone(new_ctx, res) => {
                self.ctx = *new_ctx;
                match res {
                    Ok(summary) => {
                        if let Some(rep) = summary.report {
                            self.last_report = Some(rep);
                        }
                        self.push_log("[OK] Pipeline completed");
                    }
                    Err(e) => self.push_log(format!("[ERR] Pipeline: {e}")),
                }
                self.busy = false;
                self.busy_label.clear();
                true
            }
            WorkerMsg::TestDone(new_ctx, res) => {
                self.ctx = *new_ctx;
                match res {
                    Ok(rep) => {
                        for c in &rep.checks {
                            let tag = if c.passed { "PASS" } else { "FAIL" };
                            self.push_log(format!("[{tag}] {}::{} ({}ms) {}", c.suite, c.name, c.duration_ms, c.detail));
                        }
                        self.push_log(format!("[OK] Tests: {} PASS, {} FAIL", rep.passed, rep.failed));
                        self.last_report = Some(rep);
                    }
                    Err(e) => self.push_log(format!("[ERR] Test: {e}")),
                }
                self.busy = false;
                self.busy_label.clear();
                true
            }
            WorkerMsg::BgDone(new_ctx, res) => {
                self.ctx = *new_ctx;
                match res {
                    Ok(lines) => {
                        for line in lines {
                            if !line.trim().is_empty() {
                                self.push_log(line);
                            }
                        }
                    }
                    Err(e) => self.push_log(format!("[ERR] {e}")),
                }
                self.busy = false;
                self.busy_label.clear();
                true
            }
        }
    }
}
