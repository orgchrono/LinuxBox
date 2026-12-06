//! Shell subprocess and loopback TCP stream workers for the opt-in ADB multiplexer.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use crate::common::{RuntimeConfig, find_in_path, resolve_user_ids};
use crate::input_bridge::SharedInputBridge;
use crate::input_bridge_core::{InputCommand, parse_adb_input_args, parse_line_command};

fn spawn_child_pipe<R: Read + Send + 'static>(
    mut pipe: R,
    closed: Arc<AtomicBool>,
    tx: mpsc::Sender<Vec<u8>>,
) {
    let _ = thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while !closed.load(Ordering::Relaxed) {
            match pipe.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
}

fn build_shell_command(cfg: &RuntimeConfig, shell_cmd: &str) -> Command {
    let (_, _, home) = resolve_user_ids(&cfg.user);
    let as_user = cfg!(target_os = "linux") && find_in_path("su-exec").is_some();
    let mut cmd = if as_user {
        let mut c = Command::new("su-exec");
        c.arg(&cfg.user).arg("/bin/sh");
        c
    } else if cfg!(target_os = "linux") {
        Command::new("/bin/sh")
    } else {
        Command::new("sh")
    };
    if !shell_cmd.is_empty() {
        cmd.arg("-c").arg(shell_cmd);
    }
    if home.is_dir() {
        cmd.current_dir(&home);
    }
    cmd.env("HOME", home.to_string_lossy().as_ref())
        .env("USER", &cfg.user)
        .env("TERM", "xterm")
        .env("LINUXBOX_ADB", "1")
        .env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

pub(crate) fn run_shell<F: Fn(&[u8]) -> bool>(
    cfg: &RuntimeConfig,
    cmd_str: &str,
    data_rx: mpsc::Receiver<Vec<u8>>,
    closed: &Arc<AtomicBool>,
    send: &F,
) {
    let Ok(mut child): Result<Child, _> = build_shell_command(cfg, cmd_str).spawn() else {
        let _ = send(b"adb-daemon: failed to spawn shell\n");
        return;
    };
    if let Some(mut sin) = child.stdin.take() {
        let c = Arc::clone(closed);
        let _ = thread::spawn(move || {
            while !c.load(Ordering::Relaxed) {
                let Ok(bytes) = data_rx.recv() else { break };
                if sin.write_all(&bytes).is_err() || sin.flush().is_err() {
                    break;
                }
            }
        });
    }
    let (out_tx, out_rx) = mpsc::channel();
    if let Some(sout) = child.stdout.take() {
        spawn_child_pipe(sout, Arc::clone(closed), out_tx.clone());
    }
    if let Some(serr) = child.stderr.take() {
        spawn_child_pipe(serr, Arc::clone(closed), out_tx.clone());
    }
    drop(out_tx);
    while !closed.load(Ordering::Relaxed) {
        match out_rx.recv_timeout(Duration::from_millis(120)) {
            Ok(chunk) => {
                if !send(&chunk) {
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
}

pub(crate) fn run_tcp_loopback<F: Fn(&[u8]) -> bool>(
    port: u16,
    data_rx: mpsc::Receiver<Vec<u8>>,
    closed: &Arc<AtomicBool>,
    send: &F,
) {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut target) = TcpStream::connect_timeout(&addr, Duration::from_secs(4)) else {
        return;
    };
    let _ = target.set_read_timeout(Some(Duration::from_millis(300)));
    let Ok(mut target_wr) = target.try_clone() else { return };
    let c = Arc::clone(closed);
    let wr_join = thread::spawn(move || {
        while !c.load(Ordering::Relaxed) {
            let Ok(bytes) = data_rx.recv() else { break };
            if target_wr.write_all(&bytes).is_err() {
                break;
            }
        }
        let _ = target_wr.shutdown(Shutdown::Both);
    });
    let mut buf = [0u8; 16_384];
    while !closed.load(Ordering::Relaxed) {
        match target.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if !send(&buf[..n]) {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => break,
        }
    }
    let _ = target.shutdown(Shutdown::Both);
    let _ = wr_join.join();
}

pub(crate) fn run_input_stream<F: Fn(&[u8]) -> bool>(
    bridge: &SharedInputBridge,
    data_rx: &mpsc::Receiver<Vec<u8>>,
    closed: &Arc<AtomicBool>,
    send: &F,
) {
    let mut pending = String::new();
    while !closed.load(Ordering::Relaxed) {
        match data_rx.recv_timeout(Duration::from_millis(120)) {
            Ok(chunk) => {
                pending.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(nl) = pending.find('\n') {
                    let line: String = pending.drain(..=nl).collect();
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let reply = match parse_line_command(trimmed) {
                        Ok(InputCommand::Ping) => "PONG\n".to_string(),
                        Ok(cmd) => match bridge.execute(&cmd) {
                            Ok(()) => "OK\n".to_string(),
                            Err(e) => format!("ERR: {e}\n"),
                        },
                        Err(e) => format!("ERR: {e}\n"),
                    };
                    if !send(reply.as_bytes()) {
                        return;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(crate) fn run_input_oneshot<F: Fn(&[u8]) -> bool>(
    bridge: &SharedInputBridge,
    args: &str,
    send: &F,
) {
    match parse_adb_input_args(args) {
        Ok(cmd) => {
            if let Err(e) = bridge.execute(&cmd) {
                let _ = send(format!("ERR: {e}\n").as_bytes());
            }
        }
        Err(e) => {
            let _ = send(format!("ERR: {e}\n").as_bytes());
        }
    }
}
