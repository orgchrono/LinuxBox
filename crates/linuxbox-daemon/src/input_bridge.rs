//! Imperative UDP (:8086) listener & local loopback sender for zero-WebView `/dev/uinput`.

use std::fs;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::common::{
    RuntimeConfig, STOP_REQUESTED, atomic_write_file, random_hex_16_bytes,
};
use crate::input_bridge_core::{InputCommand, parse_adb_input_args, parse_udp_command};
use crate::input_uinput::VirtualInputHub;

pub(crate) struct SharedInputBridge {
    hub: Mutex<Option<VirtualInputHub>>,
    token: Mutex<String>,
    token_path: String,
}

impl SharedInputBridge {
    pub(crate) fn new(token_path: &str) -> Self {
        let initial = fs::read_to_string(token_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| s.len() >= 16)
            .unwrap_or_else(|| {
                let tok = random_hex_16_bytes();
                let _ = atomic_write_file(token_path, format!("{tok}\n").as_bytes(), 0o600);
                tok
            });
        Self {
            hub: Mutex::new(None),
            token: Mutex::new(initial),
            token_path: token_path.to_string(),
        }
    }

    pub(crate) fn token(&self) -> String {
        self.token
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn rotate_token(&self) -> String {
        let next = random_hex_16_bytes();
        let _ = atomic_write_file(&self.token_path, format!("{next}\n").as_bytes(), 0o600);
        let mut guard = self.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (*guard).clone_from(&next);
        next
    }

    pub(crate) fn execute(&self, cmd: &InputCommand) -> Result<(), String> {
        if matches!(cmd, InputCommand::Ping) {
            return Ok(());
        }
        let mut guard = self.hub.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.is_none() {
            *guard = VirtualInputHub::open();
        }
        let Some(hub) = guard.as_mut() else {
            return Err("/dev/uinput unavailable".to_string());
        };
        if hub.dispatch(cmd) {
            Ok(())
        } else {
            Err("uinput dispatch failed".to_string())
        }
    }
}

pub(crate) fn spawn_udp_listener(port: u16, bridge: Arc<SharedInputBridge>) {
    let _ = thread::Builder::new().name("linuxbox-input-udp".into()).spawn(move || {
        run_udp_loop(port, &bridge);
    });
}

fn run_udp_loop(port: u16, bridge: &SharedInputBridge) {
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    let Ok(sock) = UdpSocket::bind(addr) else {
        eprintln!("ERR: input-bridge bind {addr} failed");
        return;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 512];
    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let tok = bridge.token();
                if let Ok(cmd) = parse_udp_command(&buf[..n], &tok) {
                    if matches!(cmd, InputCommand::Ping) {
                        let _ = sock.send_to(b"PONG\n", src);
                    } else {
                        let _ = bridge.execute(&cmd);
                    }
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => thread::sleep(Duration::from_millis(25)),
        }
    }
}

fn send_local_input(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let raw = args.join(" ");
    let cmd = match parse_adb_input_args(&raw) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("ERR: {e}");
            return 2;
        }
    };
    if let Ok(tok) = fs::read_to_string(&cfg.input_token_file) {
        let tok_clean = tok.trim();
        if !tok_clean.is_empty()
            && let Ok(sock) = UdpSocket::bind("127.0.0.1:0")
        {
            let target = SocketAddr::from(([127, 0, 0, 1], cfg.input_udp_port));
            let _ = sock.set_read_timeout(Some(Duration::from_millis(25)));
            let ping_pkt = format!("{tok_clean} PING");
            let mut reply_buf = [0u8; 16];
            if sock.send_to(ping_pkt.as_bytes(), target).is_ok()
                && sock.recv_from(&mut reply_buf).is_ok_and(|(n, _)| reply_buf[..n].starts_with(b"PONG"))
            {
                let pkt = format!("{tok_clean} {}", cmd.to_wire_line());
                if sock.send_to(pkt.as_bytes(), target).is_ok() {
                    return 0;
                }
            }
        }
    }
    let bridge = SharedInputBridge::new(&cfg.input_token_file);
    match bridge.execute(&cmd) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("ERR: {e}");
            1
        }
    }
}

pub fn run_cli(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    if let Some(pos) = args.iter().position(|a| a == "--send") {
        return send_local_input(cfg, &args[pos + 1..]);
    }
    let port = args
        .windows(2)
        .find_map(|w| if w[0] == "--port" { w[1].parse::<u16>().ok() } else { None })
        .filter(|&p| p > 0)
        .unwrap_or(cfg.input_udp_port);
    let bridge = SharedInputBridge::new(&cfg.input_token_file);
    run_udp_loop(port, &bridge);
    0
}
