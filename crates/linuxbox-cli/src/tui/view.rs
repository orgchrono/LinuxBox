//! TUI View: pure Ratatui widget rendering reading `ViewModel` state (`TuiApp`).

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Tabs, Wrap};
use ratatui::Frame;

use super::state::{StageStatus, TabKind, TuiApp};

pub fn render_ui(f: &mut Frame, app: &TuiApp) {
    let root_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Min(12),
            Constraint::Length(2),
        ])
        .split(f.area());

    let ip_disp = if app.ctx.state.last_discovered_ip.is_empty() {
        "N/A"
    } else {
        &app.ctx.state.last_discovered_ip
    };
    let test_disp = if app.ctx.state.last_test_at.is_empty() {
        "n/a".to_string()
    } else {
        format!(
            "{}/{} OK",
            app.ctx.state.last_test_passed,
            app.ctx.state.last_test_passed + app.ctx.state.last_test_failed
        )
    };
    let mf_disp = if app.ctx.state.last_manifest_sha256.len() >= 8 {
        &app.ctx.state.last_manifest_sha256[..8]
    } else {
        "-"
    };
    let spin_chars = ["|", "/", "-", "\\"];
    let status_badge = if app.busy {
        format!(" [{} {}]", spin_chars[app.spinner % 4], app.busy_label)
    } else {
        " [IDLE]".into()
    };

    let status_line = linuxbox_i18n::tf(
        linuxbox_i18n::MsgKey::TuiHeaderStatus,
        &[
            ("board", &app.ctx.board.id),
            ("audio", app.ctx.config.desktop.audio_output.as_str()),
            ("ip", ip_disp),
            ("manifest", mf_disp),
            ("tests", &test_disp),
        ],
    );
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" LinuxBox v{} ", env!("CARGO_PKG_VERSION")),
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(status_line),
        Span::styled(
            status_badge,
            Style::default().fg(if app.busy { Color::Yellow } else { Color::Green }),
        ),
    ]))
    .block(Block::default().borders(Borders::ALL).title("Status"));
    f.render_widget(header, root_chunks[0]);

    let titles: Vec<Line> = TabKind::ALL.iter().map(|t| Line::from(t.title())).collect();
    let tabs = Tabs::new(titles)
        .select(app.tab.index())
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelTabs)),
        )
        .highlight_style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD));
    f.render_widget(tabs, root_chunks[1]);

    let body_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(46), Constraint::Percentage(54)])
        .split(root_chunks[2]);

    render_left_pane(f, body_chunks[0], app);
    render_right_pane(f, body_chunks[1], app);

    let footer = Paragraph::new(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiFooterBar))
        .style(Style::default().fg(Color::DarkGray));
    f.render_widget(footer, root_chunks[3]);
}

fn render_left_pane(f: &mut Frame, area: Rect, app: &TuiApp) {
    let items: Vec<ListItem> = app
        .tab_items()
        .into_iter()
        .map(|s| ListItem::new(Line::from(s)))
        .collect();
    let mut state = ListState::default().with_selected(Some(app.list_idx));
    let list = List::new(items)
        .block(Block::default().borders(Borders::ALL).title(app.tab.title()))
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("> ");
    f.render_stateful_widget(list, area, &mut state);
}

fn render_tests_panel(app: &TuiApp) -> Paragraph<'_> {
    let lines: Vec<Line> = if let Some(ref rep) = app.last_report {
        rep.checks
            .iter()
            .map(|c| {
                let color = if c.passed { Color::Green } else { Color::Red };
                let tag = if c.passed { "PASS" } else { "FAIL" };
                Line::from(vec![
                    Span::styled(
                        format!("[{tag}] "),
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(format!("{:8} {:24} {}ms", c.suite, c.name, c.duration_ms)),
                ])
            })
            .collect()
    } else {
        vec![Line::from(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiSshHint))]
    };
    Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelSshResults)),
        )
        .wrap(Wrap { trim: true })
}

fn render_config_panel(app: &TuiApp) -> Paragraph<'_> {
    let lines = vec![
        Line::from(format!("Board: {} ({}, {}MB RAM)", app.ctx.board.id, app.ctx.board.soc, app.ctx.board.ram_mb)),
        Line::from(format!("Profiles: {}", app.ctx.config.profiles.join(", "))),
        Line::from(format!(
            "Audio: {} | Xorg: {}",
            app.ctx.config.desktop.audio_output.as_str(),
            app.ctx.plan.xorg_driver.as_str()
        )),
        Line::from(format!(
            "zRAM: {}MB ({}) | Swappiness: {}",
            app.ctx.plan.zram_mb, app.ctx.plan.zram_algo, app.ctx.plan.swappiness
        )),
        Line::from(format!(
            "LEDs: {} | States: {} | Protected: {}",
            app.ctx.board.leds.len(),
            app.ctx.board.led_states.len(),
            app.ctx.board.protected_gpios.len()
        )),
        Line::from(format!("Maskrom ADC destructive: {}", app.ctx.board.buttons.allow_destructive_maskrom)),
    ];
    Paragraph::new(lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelSsot)),
        )
        .wrap(Wrap { trim: true })
}

fn render_right_pane(f: &mut Frame, area: Rect, app: &TuiApp) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(10), Constraint::Min(6)])
        .split(area);

    let top_widget = match app.tab {
        TabKind::Tests => render_tests_panel(app),
        TabKind::Config => render_config_panel(app),
        _ => {
            let lines: Vec<Line> = app
                .stages
                .iter()
                .map(|r| {
                    let (tag, style) = match r.status {
                        StageStatus::Pending => ("WAIT ".to_string(), Style::default().fg(Color::DarkGray)),
                        StageStatus::Running => ("RUN  ".to_string(), Style::default().fg(Color::Yellow)),
                        StageStatus::Ok(ms) => (
                            format!("OK {ms:>4}ms"),
                            Style::default().fg(Color::Green).add_modifier(Modifier::BOLD),
                        ),
                        StageStatus::Fail(ms) => (
                            format!("FAIL {ms}ms"),
                            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                        ),
                        StageStatus::Skip => ("SKIP ".to_string(), Style::default().fg(Color::DarkGray)),
                    };
                    Line::from(vec![
                        Span::styled(format!("[{tag}] "), style),
                        Span::raw(format!("[{}/7] {}  {}", r.stage.index(), r.stage.label(), r.detail)),
                    ])
                })
                .collect();
            Paragraph::new(lines)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelPipeline)),
                )
                .wrap(Wrap { trim: true })
        }
    };
    f.render_widget(top_widget, split[0]);

    let log_lines: Vec<Line> = app.logs.iter().map(|l| Line::from(l.as_str())).collect();
    let logs = Paragraph::new(log_lines)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(linuxbox_i18n::t(linuxbox_i18n::MsgKey::TuiPanelLogs)),
        )
        .wrap(Wrap { trim: false })
        .scroll((app.log_scroll, 0));
    f.render_widget(logs, split[1]);
}
