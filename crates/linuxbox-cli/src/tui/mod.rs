//! Interactive `LinuxBox` TUI entrypoint & Ratatui event loop (MVVM module).

mod service;
mod state;
mod view;

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use crate::context::AppContext;
use service::{activate_selected, poll_worker, start_pipeline};
use state::{TabKind, TuiApp};
use view::render_ui;

struct TermGuard;

impl Drop for TermGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

fn init_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut term = Terminal::new(backend)?;
    term.clear()?;
    Ok(term)
}

/// Launches the interactive Ratatui pipeline, SSH test, LED calibration, and tools console.
///
/// # Errors
/// Returns an error if loading SSOT configuration or terminal initialization/I/O fails.
pub fn run_tui(root_opt: Option<&Path>, config_opt: Option<&Path>) -> Result<()> {
    let ctx = AppContext::load(root_opt, config_opt)?;
    let _guard = TermGuard;
    let mut term = init_terminal()?;
    let mut app = TuiApp::new(ctx);
    let mut last_tick = Instant::now();

    loop {
        poll_worker(&mut app);
        term.draw(|f| render_ui(f, &app))?;

        let timeout = Duration::from_millis(80);
        if event::poll(timeout)?
            && let Event::Key(key) = event::read()?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                break;
            }
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => {
                    if app.busy {
                        app.push_log("Task still running — wait or press Ctrl+C.");
                    } else {
                        break;
                    }
                }
                KeyCode::Tab => {
                    let next = (app.tab.index() + 1) % TabKind::ALL.len();
                    app.tab = TabKind::ALL[next];
                    app.list_idx = 0;
                }
                KeyCode::BackTab => {
                    let prev = (app.tab.index() + TabKind::ALL.len() - 1) % TabKind::ALL.len();
                    app.tab = TabKind::ALL[prev];
                    app.list_idx = 0;
                }
                KeyCode::Char('1') => { app.tab = TabKind::Pipeline; app.list_idx = 0; }
                KeyCode::Char('2') => { app.tab = TabKind::Tests; app.list_idx = 0; }
                KeyCode::Char('3') => { app.tab = TabKind::Leds; app.list_idx = 0; }
                KeyCode::Char('4') => { app.tab = TabKind::Config; app.list_idx = 0; }
                KeyCode::Char('5') => { app.tab = TabKind::Tools; app.list_idx = 0; }
                KeyCode::Up | KeyCode::Char('k') => {
                    if app.list_idx > 0 {
                        app.list_idx -= 1;
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    let len = app.tab_items().len();
                    if app.list_idx + 1 < len {
                        app.list_idx += 1;
                    }
                }
                KeyCode::Char(' ') => activate_selected(&mut app, &mut term, true)?,
                KeyCode::Enter | KeyCode::Char('r') => activate_selected(&mut app, &mut term, false)?,
                KeyCode::Char('p') if app.tab == TabKind::Pipeline => start_pipeline(&mut app, true),
                KeyCode::PageUp | KeyCode::Char('[') => {
                    app.log_scroll = app.log_scroll.saturating_sub(5);
                }
                KeyCode::PageDown | KeyCode::Char(']') => {
                    app.log_scroll = app.log_scroll.saturating_add(5);
                }
                _ => {}
            }
            app.clamp_idx();
        }
        if last_tick.elapsed() >= Duration::from_millis(120) {
            app.spinner = app.spinner.wrapping_add(1);
            last_tick = Instant::now();
        }
    }
    Ok(())
}
