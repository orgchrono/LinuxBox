//! Animated tty1 loading screen shown while switching between `LinuxTV` and `PCBox` sessions.
//!
//! FCIS split: `bar_frame`, `layout_col`, and `render_frame` are pure; `run` is the thin shell that
//! owns the tty, the `/proc` scan, and timing.

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use crate::common::{RuntimeConfig, STOP_REQUESTED};

const SPINNER: [char; 4] = ['|', '/', '-', '\\'];
const BAR_WIDTH: usize = 24;
const BAR_BLOCK: usize = 6;
const FRAME_MS: u64 = 100;
const MAX_SHOW: Duration = Duration::from_secs(90);
const LINGER: Duration = Duration::from_millis(500);
const DEFAULT_TTY: &str = "/dev/tty1";
const PID_FILE: &str = "/tmp/linuxbox-splash.pid";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplashTarget {
    PcBox,
    LinuxTv,
}

impl SplashTarget {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pcbox" | "desktop" => Some(Self::PcBox),
            "linuxtv" => Some(Self::LinuxTv),
            _ => None,
        }
    }

    fn message_key(self) -> &'static str {
        match self {
            Self::PcBox => "loading_pcbox",
            Self::LinuxTv => "loading_linuxtv",
        }
    }

    fn default_message(self) -> &'static str {
        match self {
            Self::PcBox => "Loading PCBox",
            Self::LinuxTv => "Loading LinuxTV",
        }
    }

    /// Process whose appearance means the new session owns the screen.
    fn session_process(self) -> &'static str {
        match self {
            Self::PcBox => "Xorg",
            Self::LinuxTv => "kodi-gbm",
        }
    }
}

/// Bouncing progress bar, always exactly `BAR_WIDTH + 2` characters wide.
pub fn bar_frame(tick: usize) -> String {
    let range = BAR_WIDTH - BAR_BLOCK;
    let cycle = range * 2;
    let phase = tick % cycle;
    let pos = if phase > range { cycle - phase } else { phase };
    let mut out = String::with_capacity(BAR_WIDTH + 2);
    out.push('[');
    for i in 0..BAR_WIDTH {
        out.push(if i >= pos && i < pos + BAR_BLOCK { '=' } else { ' ' });
    }
    out.push(']');
    out
}

/// 1-based column that centers `width` characters on a `cols`-wide screen.
pub fn layout_col(cols: usize, width: usize) -> usize {
    cols.saturating_sub(width) / 2 + 1
}

/// Draws one frame (cursor-addressed, no screen clear, so it does not flicker).
pub fn render_frame(rows: usize, cols: usize, tick: usize, message: &str) -> String {
    let spinner = SPINNER[tick % SPINNER.len()];
    let title = format!("{spinner} {message}");
    let bar = bar_frame(tick);
    let top = (rows / 2).max(1);
    let title_col = layout_col(cols, message.chars().count() + 2);
    let bar_col = layout_col(cols, BAR_WIDTH + 2);
    format!(
        "\x1b[{top};{title_col}H\x1b[1;36m{title}\x1b[0m\x1b[{};{bar_col}H\x1b[2;37m{bar}\x1b[0m",
        top + 2
    )
}

#[cfg(target_os = "linux")]
fn tty_size(tty: &std::fs::File) -> (usize, usize) {
    use std::os::fd::AsRawFd;
    let mut ws = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: `ws` is a valid, writable `winsize` and the fd is open for the whole call.
    let rc = unsafe { libc::ioctl(tty.as_raw_fd(), libc::TIOCGWINSZ as _, &mut ws) };
    if rc == 0 && ws.ws_row > 0 && ws.ws_col > 0 {
        (usize::from(ws.ws_row), usize::from(ws.ws_col))
    } else {
        (24, 80)
    }
}

#[cfg(not(target_os = "linux"))]
fn tty_size(_tty: &std::fs::File) -> (usize, usize) {
    (24, 80)
}

fn process_running(comm: &str) -> bool {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name()
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
            && std::fs::read_to_string(e.path().join("comm"))
                .is_ok_and(|c| c.trim() == comm)
    })
}

/// Stops a previous splash (same user) so two instances never draw over each other, then
/// records this process as the active one.
fn replace_previous_instance(pid_file: &str) {
    #[cfg(target_os = "linux")]
    if let Some(old) = std::fs::read_to_string(pid_file)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .filter(|&p| p > 1 && u32::try_from(p).ok() != Some(std::process::id()))
    {
        let is_splash = std::fs::read(format!("/proc/{old}/cmdline"))
            .is_ok_and(|raw| raw.split(|&b| b == 0).any(|arg| arg == b"splash"));
        if is_splash {
            // SAFETY: plain signal delivery to a pid we just verified is a LinuxBox splash.
            unsafe { libc::kill(old, libc::SIGTERM) };
            thread::sleep(Duration::from_millis(150));
        }
    }
    let _ = std::fs::write(pid_file, format!("{}\n", std::process::id()));
}

pub fn run(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let Some(target) = args.first().and_then(|a| SplashTarget::parse(a)) else {
        eprintln!("Usage: linuxbox-daemon splash <pcbox|linuxtv>");
        return 2;
    };
    let tty_path = std::env::var("LINUXBOX_SPLASH_TTY").unwrap_or_else(|_| DEFAULT_TTY.to_string());
    let Ok(mut tty) = OpenOptions::new().write(true).open(&tty_path) else {
        return 0;
    };
    replace_previous_instance(PID_FILE);
    let message = cfg.i18n_msg("splash", target.message_key(), target.default_message());
    let (rows, cols) = tty_size(&tty);

    let _ = tty.write_all(b"\x1b[?25l\x1b[2J\x1b[H");
    let started = Instant::now();
    let mut session_seen: Option<Instant> = None;
    let mut tick = 0usize;

    while !STOP_REQUESTED.load(Ordering::SeqCst) && started.elapsed() < MAX_SHOW {
        let _ = tty.write_all(render_frame(rows, cols, tick, &message).as_bytes());
        let _ = tty.flush();
        if session_seen.is_none() && process_running(target.session_process()) {
            session_seen = Some(Instant::now());
        }
        if session_seen.is_some_and(|t| t.elapsed() >= LINGER) {
            // The new session owns the display now; leave it untouched.
            return 0;
        }
        tick = tick.wrapping_add(1);
        thread::sleep(Duration::from_millis(FRAME_MS));
    }

    let _ = tty.write_all(b"\x1b[?25h\x1b[2J\x1b[H");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_targets() {
        assert_eq!(SplashTarget::parse("pcbox"), Some(SplashTarget::PcBox));
        assert_eq!(SplashTarget::parse(" Desktop "), Some(SplashTarget::PcBox));
        assert_eq!(SplashTarget::parse("LINUXTV"), Some(SplashTarget::LinuxTv));
        assert_eq!(SplashTarget::parse("kodi"), None);
    }

    #[test]
    fn bar_keeps_constant_width_and_bounces() {
        let mut seen_start = false;
        let mut seen_end = false;
        for tick in 0..(BAR_WIDTH * 4) {
            let bar = bar_frame(tick);
            assert_eq!(bar.chars().count(), BAR_WIDTH + 2);
            assert_eq!(bar.matches('=').count(), BAR_BLOCK);
            let inner: Vec<char> = bar.chars().skip(1).take(BAR_WIDTH).collect();
            seen_start |= inner[0] == '=';
            seen_end |= inner[BAR_WIDTH - 1] == '=';
        }
        assert!(seen_start && seen_end, "bar must reach both edges");
    }

    #[test]
    fn layout_centers_and_never_underflows() {
        assert_eq!(layout_col(80, 20), 31);
        assert_eq!(layout_col(10, 40), 1);
    }

    #[test]
    fn frame_contains_message_spinner_and_stable_geometry() {
        let f0 = render_frame(24, 80, 0, "Loading PCBox");
        let f1 = render_frame(24, 80, 1, "Loading PCBox");
        assert!(f0.contains("| Loading PCBox"));
        assert!(f1.contains("/ Loading PCBox"));
        assert!(f0.contains("\x1b[12;"), "title row is the vertical center");
        assert!(f0.contains("\x1b[14;"), "bar row is two lines below the title");
        let strip = |s: &str| s.split('[').count();
        assert_eq!(strip(&f0), strip(&f1));
    }
}
