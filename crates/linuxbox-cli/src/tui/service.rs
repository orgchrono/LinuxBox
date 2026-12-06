//! TUI Service layer: background worker threads, SSH/UART suspension, and command dispatch.

use std::io::{self, Write};
use std::sync::mpsc;
use std::thread;

use anyhow::Result;
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use linuxbox_schema::{export_json_schemas, validate_all};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::builder_cmd::{BuildTarget, RunnerKind, run_build, run_flash};
use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::leds::{LedsAction, handle_leds_capture};
use crate::logs::capture_logs_with_options;
use crate::pipeline::{PipelineOptions, PipelineStage, run_pipeline_with_callback};
use crate::ssh::{resolve_ssh_target, run_interactive_ssh};
use crate::stage::render_to_dir;
use crate::test_suite::{TestSuiteKind, run_ssh_tests_with_options};
use crate::uart::run_uart_monitor;

use super::state::{TabKind, TuiApp, WorkerMsg};

pub fn suspend_and_run<F>(term: &mut Terminal<CrosstermBackend<io::Stdout>>, op: F) -> Result<()>
where
    F: FnOnce() -> Result<()>,
{
    disable_raw_mode()?;
    execute!(term.backend_mut(), LeaveAlternateScreen)?;
    term.show_cursor()?;

    let res = op();
    if let Err(ref e) = res {
        eprintln!("\n[error] {e}");
    }
    print!("\nPress Enter to return to LinuxBox TUI...");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);

    enable_raw_mode()?;
    execute!(term.backend_mut(), EnterAlternateScreen)?;
    term.hide_cursor()?;
    term.clear()?;
    res
}

pub fn start_pipeline(app: &mut TuiApp, plan_only: bool) {
    if app.busy {
        return;
    }
    app.reset_stages();
    app.busy = true;
    app.busy_label = if plan_only {
        "Plan / Diff".into()
    } else {
        "Pipeline Deploy".into()
    };
    let opts = PipelineOptions {
        host: None,
        plan_only,
        skip_packages: app.skip_packages,
        skip_tests: !app.verify_gate,
        no_rollback: !app.backup_rollback,
        force_x_restart: false,
        suite: TestSuiteKind::All,
        from: PipelineStage::Preflight,
        to: PipelineStage::Commit,
    };
    let mut ctx_clone = app.ctx.clone();
    let (tx, rx) = mpsc::channel();
    app.rx = Some(rx);
    app.push_log(format!(">>> Starting {}...", app.busy_label));
    thread::spawn(move || {
        let res = run_pipeline_with_callback(&mut ctx_clone, &opts, |ev| {
            let _ = tx.send(WorkerMsg::PipelineEv(ev));
        });
        let _ = tx.send(WorkerMsg::PipelineDone(Box::new(ctx_clone), res.map_err(|e| format!("{e:#}"))));
    });
}

pub fn start_tests(app: &mut TuiApp, suite: TestSuiteKind) {
    if app.busy {
        return;
    }
    app.busy = true;
    app.busy_label = format!("linuxbox test ({})", suite.as_str());
    let mut ctx_clone = app.ctx.clone();
    let (tx, rx) = mpsc::channel();
    app.rx = Some(rx);
    app.push_log(format!(">>> Running SSH tests ({})...", suite.as_str()));
    thread::spawn(move || {
        let res = run_ssh_tests_with_options(&mut ctx_clone, None, suite, false, None, true)
            .map_err(|e| format!("{e:#}"));
        let _ = tx.send(WorkerMsg::TestDone(Box::new(ctx_clone), res));
    });
}

pub fn start_bg_task<F>(app: &mut TuiApp, label: &str, f: F)
where
    F: FnOnce(&mut AppContext) -> Result<Vec<String>> + Send + 'static,
{
    if app.busy {
        return;
    }
    app.busy = true;
    app.busy_label = label.to_string();
    let mut ctx_clone = app.ctx.clone();
    let (tx, rx) = mpsc::channel();
    app.rx = Some(rx);
    app.push_log(format!(">>> Running {label}..."));
    thread::spawn(move || {
        let res = f(&mut ctx_clone).map_err(|e| format!("{e:#}"));
        let _ = tx.send(WorkerMsg::BgDone(Box::new(ctx_clone), res));
    });
}

pub fn poll_worker(app: &mut TuiApp) {
    let mut clear_rx = false;
    let mut msgs = Vec::new();
    if let Some(ref rx) = app.rx {
        while let Ok(m) = rx.try_recv() {
            msgs.push(m);
        }
    }
    for m in msgs {
        if app.apply_worker_msg(m) {
            clear_rx = true;
        }
    }
    if clear_rx {
        app.rx = None;
    }
}

pub fn activate_selected(
    app: &mut TuiApp,
    term: &mut Terminal<CrosstermBackend<io::Stdout>>,
    toggle_only: bool,
) -> Result<()> {
    if app.busy {
        app.push_log("Wait for the current background task to finish.");
        return Ok(());
    }
    match app.tab {
        TabKind::Pipeline => match app.list_idx {
            0 if !toggle_only => start_pipeline(app, false),
            1 if !toggle_only => start_pipeline(app, true),
            2 => app.skip_packages = !app.skip_packages,
            3 => app.verify_gate = !app.verify_gate,
            4 => app.backup_rollback = !app.backup_rollback,
            _ => {}
        },
        TabKind::Tests if !toggle_only => {
            let suite = match app.list_idx {
                0 => TestSuiteKind::All,
                1 => TestSuiteKind::System,
                2 => TestSuiteKind::Desktop,
                3 => TestSuiteKind::Services,
                _ => TestSuiteKind::Leds,
            };
            start_tests(app, suite);
        }
        TabKind::Leds if !toggle_only => activate_led_item(app, term)?,
        TabKind::Config if !toggle_only => activate_config_item(app),
        TabKind::Tools if !toggle_only => activate_tools_item(app, term)?,
        _ => {}
    }
    Ok(())
}

fn activate_led_item(app: &mut TuiApp, term: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    const SEMANTIC_ROLES: [&str; 6] = ["online", "busy", "warning", "standby", "shutdown", "night"];
    let state_len = app.ctx.board.led_states.len();
    if app.list_idx < state_len {
        let name = app.ctx.board.led_states[app.list_idx].name.clone();
        start_bg_task(app, &format!("LED state {name}"), move |ctx| {
            let out = handle_leds_capture(ctx, LedsAction::State { host: None, name: name.clone() }, true)?;
            Ok(capture_or_fallback(&out, format!("[OK] Applied LED state: {name}")))
        });
        return Ok(());
    }
    let tail_idx = app.list_idx - state_len;
    if let Some(&sem_role) = SEMANTIC_ROLES.get(tail_idx) {
        let role = sem_role.to_string();
        start_bg_task(app, &format!("LED semantic {role}"), move |ctx| {
            let out = handle_leds_capture(ctx, LedsAction::Semantic { host: None, role: role.clone() }, true)?;
            Ok(capture_or_fallback(&out, format!("[OK] Applied semantic role: {role}")))
        });
        return Ok(());
    }
    match tail_idx - SEMANTIC_ROLES.len() {
        0 => start_bg_task(app, "linuxbox leds inspect", |ctx| {
            let out = handle_leds_capture(ctx, LedsAction::Inspect { host: None, json: false }, true)?;
            Ok(capture_or_fallback(&out, "[OK] Pinmux inspection finished"))
        }),
        1 => start_bg_task(app, "linuxbox leds electrical-probe", |ctx| {
            let out = handle_leds_capture(ctx, LedsAction::ElectricalProbe { host: None, all_free: false, json: false }, true)?;
            Ok(capture_or_fallback(&out, "[OK] Electrical pre-screen finished"))
        }),
        2 => start_bg_task(app, "linuxbox leds test-cycle", |ctx| {
            let out = handle_leds_capture(ctx, LedsAction::TestCycle { host: None, delay: 1.5, group: "all".into() }, true)?;
            Ok(capture_or_fallback(&out, "[OK] Test-cycle finished"))
        }),
        idx @ (3 | 4) => {
            let window = if idx == 3 { "net" } else { "all" };
            suspend_and_run(term, || {
                handle_leds_capture(
                    &mut app.ctx,
                    LedsAction::Calibrate {
                        host: None,
                        all_free: false,
                        binary: false,
                        window: window.into(),
                        pins: None,
                        camera: None,
                        settle_ms: 350,
                        apply_board: true,
                        out: None,
                    },
                    false,
                )
                .map(|_| ())
            })?;
            if let Ok(reloaded) = AppContext::load(Some(&app.ctx.root), Some(&app.ctx.config_path)) {
                app.ctx = reloaded;
            }
            app.push_log(format!("[OK] {window} calibration finished and SSOT updated."));
        }
        _ => start_bg_task(app, "linuxbox leds status", |ctx| {
            let out = handle_leds_capture(ctx, LedsAction::Status { host: None }, true)?;
            Ok(capture_or_fallback(&out, "[OK] LED status fetched"))
        }),
    }
    Ok(())
}

fn activate_config_item(app: &mut TuiApp) {
    match app.list_idx {
        0 => match validate_all(&app.ctx.config, &app.ctx.board, &app.ctx.profiles) {
            Ok(()) => app.push_log(format!(
                "[OK] Valid SSOT: board={} audio={} leds={}",
                app.ctx.board.id,
                app.ctx.config.desktop.audio_output.as_str(),
                app.ctx.board.leds.len()
            )),
            Err(e) => app.push_log(format!("[ERR] Invalid SSOT: {e}")),
        },
        1 => {
            let out = app.ctx.root.join("schemas");
            match export_json_schemas(&out) {
                Ok(files) => app.push_log(format!("[OK] Exported {} schemas to {}", files.len(), out.display())),
                Err(e) => app.push_log(format!("[ERR] Schema export: {e}")),
            }
        }
        _ => {
            let out = app.ctx.root.join(".linuxbox/stage");
            match render_to_dir(&app.ctx, &out) {
                Ok(()) => app.push_log(format!("[OK] Stage updated at {}", out.display())),
                Err(e) => app.push_log(format!("[ERR] Stage: {e}")),
            }
        }
    }
}

fn activate_tools_item(app: &mut TuiApp, term: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
    match app.list_idx {
        0 => start_bg_task(app, "Discover SSH", |ctx| {
            let (found, mut lines) = discover_box_with_options(ctx, None, true)?;
            lines.push(match found {
                Some(ip) => format!("[OK] Found Box at {ip}"),
                None => "[warn] No Box found on subnet".into(),
            });
            Ok(lines)
        }),
        1 => start_bg_task(app, "Capture logs", |ctx| {
            let (_p, lines) = capture_logs_with_options(ctx, None, None, true)?;
            Ok(lines)
        }),
        2 => {
            let ip = resolve_ssh_target(None, &app.ctx.config.device, &app.ctx.state.last_discovered_ip);
            let cfg = &app.ctx.config.device;
            suspend_and_run(term, || run_interactive_ssh(&ip, cfg, None))?;
            app.push_log(format!("SSH session closed ({ip})."));
        }
        3 => {
            let ctx = &app.ctx;
            suspend_and_run(term, || run_uart_monitor(ctx, None, 115_200))?;
            app.push_log("UART monitor closed.");
        }
        4 => {
            let ctx = &app.ctx;
            suspend_and_run(term, || run_build(ctx, BuildTarget::Linuxbox, RunnerKind::Auto, None, false))?;
            app.push_log("Linux OS build finished.");
        }
        _ => {
            let ctx = &app.ctx;
            suspend_and_run(term, || run_flash(ctx, None))?;
        }
    }
    Ok(())
}

fn capture_or_fallback(out: &str, fallback: impl Into<String>) -> Vec<String> {
    let lines: Vec<String> = out
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect();
    if lines.is_empty() { vec![fallback.into()] } else { lines }
}
