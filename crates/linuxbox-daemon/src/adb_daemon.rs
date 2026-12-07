//! Opt-in Dev Mode ADB TCP multiplexer (`CNXN`, `OPEN` shell/exec/sync/tcp-loopback, `OKAY`, `WRTE`, `CLSE`).

use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, SystemTime};

use crate::adb_core::{
    A_CLSE, A_CNXN, A_OKAY, A_OPEN, A_WRTE, AdbHeader, AdbService, MAX_ADB_PAYLOAD,
    build_cnxn_banner, encode_packet, negotiate_cnxn, parse_open_service, verify_payload_checksum,
};
use crate::adb_streams::{run_input_oneshot, run_input_stream, run_shell, run_tcp_loopback};
use crate::adb_sync::handle_sync;
use crate::common::{RuntimeConfig, STOP_REQUESTED, resolve_user_ids};
use crate::hw_probe_cmd::load_dev_mode_value;
use crate::input_bridge::SharedInputBridge;

const MAX_ADB_CLIENTS: usize = 4;
const MAX_ADB_STREAMS: usize = 16;

static ADB_CONFIG_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn notify_config_changed() {
    ADB_CONFIG_EPOCH.fetch_add(1, Ordering::Relaxed);
}

fn dev_adb_active(cfg: &RuntimeConfig) -> bool {
    let v = load_dev_mode_value(cfg);
    v["enabled"].as_bool().unwrap_or(false) && v["adb_enabled"].as_bool().unwrap_or(false)
}

fn dev_mode_mtime(path: &str) -> Option<SystemTime> {
    fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

pub fn run_cli(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    if args.iter().any(|a| matches!(a.as_str(), "--help" | "-h")) {
        println!("Usage: linuxbox-daemon adb-daemon [--port <port>] [--bind <addr:port>] (TCP CNXN/OPEN/SYNC)");
        return 0;
    }
    let val_after = |flag: &str| -> Option<&str> {
        args.windows(2).find_map(|w| if w[0] == flag { Some(w[1].as_str()) } else { None })
    };
    let port = val_after("--port").and_then(|s| s.parse::<u16>().ok()).filter(|&p| p > 0).unwrap_or(cfg.adb_tcp_port);
    let bind_str = val_after("--bind").map_or_else(|| format!("0.0.0.0:{port}"), str::to_string);
    let listener = match TcpListener::bind(&bind_str) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ERR: adb-daemon bind {bind_str}: {e}");
            return 1;
        }
    };
    let _ = listener.set_nonblocking(true);
    let active_clients = Arc::new(AtomicUsize::new(0));
    let bridge = Arc::new(SharedInputBridge::new(&cfg.input_token_file));
    while !STOP_REQUESTED.load(Ordering::Relaxed) {
        if !accept_once(&listener, cfg, &bridge, &active_clients) {
            crate::common::wait_listener_or_sleep(&listener, 500);
        }
    }
    0
}

pub fn spawn_managed_controller(cfg: RuntimeConfig, bridge: Arc<SharedInputBridge>) {
    let _ = thread::Builder::new().name("linuxbox-adb-ctl".into()).spawn(move || {
        let active_clients = Arc::new(AtomicUsize::new(0));
        let mut listener: Option<TcpListener> = None;
        let mut last_epoch = ADB_CONFIG_EPOCH.load(Ordering::Relaxed);
        let mut last_mtime = dev_mode_mtime(&cfg.dev_mode_file);
        let mut lan_enabled = dev_adb_active(&cfg);

        while !STOP_REQUESTED.load(Ordering::Relaxed) {
            let cur_epoch = ADB_CONFIG_EPOCH.load(Ordering::Relaxed);
            let cur_mtime = dev_mode_mtime(&cfg.dev_mode_file);
            if cur_epoch != last_epoch || cur_mtime != last_mtime {
                last_epoch = cur_epoch;
                last_mtime = cur_mtime;
                let next = dev_adb_active(&cfg);
                if next != lan_enabled {
                    lan_enabled = next;
                    listener.take();
                }
            }
            if listener.is_none() {
                let ip = if lan_enabled { [0, 0, 0, 0] } else { [127, 0, 0, 1] };
                let addr = SocketAddr::from((ip, cfg.adb_tcp_port));
                if let Ok(l) = TcpListener::bind(addr) {
                    let _ = l.set_nonblocking(true);
                    listener = Some(l);
                } else {
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
            }
            if let Some(ref l) = listener
                && !accept_once(l, &cfg, &bridge, &active_clients)
            {
                crate::common::wait_listener_or_sleep(l, 500);
            }
        }
    });
}

fn accept_once(
    listener: &TcpListener,
    cfg: &RuntimeConfig,
    bridge: &Arc<SharedInputBridge>,
    clients: &Arc<AtomicUsize>,
) -> bool {
    match listener.accept() {
        Ok((stream, _)) => {
            if clients.load(Ordering::Relaxed) >= MAX_ADB_CLIENTS {
                return true;
            }
            clients.fetch_add(1, Ordering::Relaxed);
            let c_cnt = Arc::clone(clients);
            let c_cfg = cfg.clone();
            let c_bridge = Arc::clone(bridge);
            let _ = thread::Builder::new().name("adb-conn".into()).spawn(move || {
                handle_connection(stream, &c_cfg, &c_bridge);
                c_cnt.fetch_sub(1, Ordering::Relaxed);
            });
            true
        }
        Err(e) if e.kind() == ErrorKind::WouldBlock => false,
        Err(_) => false,
    }
}

struct StreamSlot {
    data_tx: mpsc::SyncSender<Vec<u8>>,
    okay_tx: mpsc::SyncSender<()>,
    closed: Arc<AtomicBool>,
}

fn write_packet(writer: &Arc<Mutex<TcpStream>>, cmd: u32, arg0: u32, arg1: u32, data: &[u8]) -> bool {
    let pkt = encode_packet(cmd, arg0, arg1, data);
    let Ok(mut st) = writer.lock() else { return false };
    st.write_all(&pkt).is_ok()
}

fn send_wrte(
    writer: &Arc<Mutex<TcpStream>>,
    local_id: u32,
    remote_id: u32,
    maxdata: usize,
    okay_rx: &mpsc::Receiver<()>,
    closed: &Arc<AtomicBool>,
    data: &[u8],
) -> bool {
    let step = maxdata.clamp(4096, MAX_ADB_PAYLOAD);
    let chunks: Vec<&[u8]> = if data.is_empty() { vec![&[]] } else { data.chunks(step).collect() };
    for chunk in chunks {
        if closed.load(Ordering::Relaxed) || STOP_REQUESTED.load(Ordering::Relaxed) {
            return false;
        }
        if !write_packet(writer, A_WRTE, local_id, remote_id, chunk) {
            return false;
        }
        let mut waited = 0u32;
        loop {
            if closed.load(Ordering::Relaxed) || STOP_REQUESTED.load(Ordering::Relaxed) {
                return false;
            }
            match okay_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(()) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    waited += 1;
                    if waited >= 75 {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn read_exact_poll(stream: &mut TcpStream, buf: &mut [u8]) -> bool {
    let mut off = 0usize;
    while off < buf.len() {
        if STOP_REQUESTED.load(Ordering::Relaxed) {
            return false;
        }
        match stream.read(&mut buf[off..]) {
            Ok(0) => return false,
            Ok(n) => off += n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => return false,
        }
    }
    true
}

pub(crate) fn handle_connection(stream: TcpStream, cfg: &RuntimeConfig, bridge: &Arc<SharedInputBridge>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
    let Ok(mut rd) = stream.try_clone() else { return };
    let writer = Arc::new(Mutex::new(stream));

    let mut peer_ver = 0x0100_0000u32;
    let mut maxdata = 4096usize;
    let mut next_id = 1u32;
    let mut streams: HashMap<u32, StreamSlot> = HashMap::new();
    let mut raw_hdr = [0u8; 24];

    while read_exact_poll(&mut rd, &mut raw_hdr) {
        let Ok(hdr) = AdbHeader::decode(&raw_hdr) else { break };
        let mut payload = vec![0u8; hdr.data_length as usize];
        if !payload.is_empty() && !read_exact_poll(&mut rd, &mut payload) {
            break;
        }
        if !verify_payload_checksum(&hdr, &payload, peer_ver) {
            break;
        }
        match hdr.command {
            A_CNXN => {
                let (v, m) = negotiate_cnxn(hdr.arg0, hdr.arg1);
                peer_ver = v;
                maxdata = m;
                let banner = build_cnxn_banner("linuxbox", &cfg.board_soc, &cfg.board_soc);
                if !write_packet(&writer, A_CNXN, v, u32::try_from(m).unwrap_or(u32::MAX), &banner) {
                    break;
                }
            }
            A_OPEN => {
                let remote_id = hdr.arg0;
                if remote_id == 0 || streams.len() >= MAX_ADB_STREAMS {
                    let _ = write_packet(&writer, A_CLSE, 0, remote_id, &[]);
                    continue;
                }
                let svc = parse_open_service(&payload);
                if matches!(svc, AdbService::Unsupported(_)) {
                    let _ = write_packet(&writer, A_CLSE, 0, remote_id, &[]);
                    continue;
                }
                let local_id = next_id;
                next_id = next_id.wrapping_add(1).max(1);
                let (data_tx, data_rx) = mpsc::sync_channel::<Vec<u8>>(16);
                let (okay_tx, okay_rx) = mpsc::sync_channel::<()>(1);
                let closed = Arc::new(AtomicBool::new(false));
                streams.insert(local_id, StreamSlot { data_tx, okay_tx, closed: Arc::clone(&closed) });
                if !write_packet(&writer, A_OKAY, local_id, remote_id, &[]) {
                    break;
                }
                spawn_service(svc, cfg.clone(), Arc::clone(bridge), Arc::clone(&writer), local_id, remote_id, maxdata, data_rx, okay_rx, closed);
            }
            A_OKAY => {
                if let Some(slot) = streams.get(&hdr.arg1) {
                    let _ = slot.okay_tx.try_send(());
                }
            }
            A_WRTE => {
                if let Some(slot) = streams.get(&hdr.arg1) {
                    if slot.data_tx.send(payload).is_ok() {
                        let _ = write_packet(&writer, A_OKAY, hdr.arg1, hdr.arg0, &[]);
                    }
                } else {
                    let _ = write_packet(&writer, A_CLSE, 0, hdr.arg0, &[]);
                }
            }
            A_CLSE => {
                if let Some(slot) = streams.remove(&hdr.arg1) {
                    slot.closed.store(true, Ordering::Relaxed);
                    let _ = write_packet(&writer, A_CLSE, hdr.arg1, hdr.arg0, &[]);
                }
            }
            _ => {}
        }
    }
    for (_, slot) in streams.drain() {
        slot.closed.store(true, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_service(
    svc: AdbService,
    cfg: RuntimeConfig,
    bridge: Arc<SharedInputBridge>,
    writer: Arc<Mutex<TcpStream>>,
    local_id: u32,
    remote_id: u32,
    maxdata: usize,
    data_rx: mpsc::Receiver<Vec<u8>>,
    okay_rx: mpsc::Receiver<()>,
    closed: Arc<AtomicBool>,
) {
    let _ = thread::Builder::new().name(format!("adb-s{local_id}")).spawn(move || {
        let okay_rx = Arc::new(Mutex::new(okay_rx));
        let send = |bytes: &[u8]| -> bool {
            let Ok(guard) = okay_rx.lock() else { return false };
            send_wrte(&writer, local_id, remote_id, maxdata, &guard, &closed, bytes)
        };
        match svc {
            AdbService::Shell(cmd) | AdbService::Exec(cmd) => {
                run_shell(&cfg, &cmd, data_rx, &closed, &send);
            }
            AdbService::InputStream => {
                run_input_stream(&bridge, &data_rx, &closed, &send);
            }
            AdbService::InputOneShot(args) => {
                run_input_oneshot(&bridge, &args, &send);
            }
            AdbService::Sync => {
                let (uid, gid, _) = resolve_user_ids(&cfg.user);
                let owner = if uid > 0 { Some((uid, gid)) } else { None };
                handle_sync(data_rx, owner, |chunk| send(chunk));
            }
            AdbService::TcpLoopback(port) => {
                run_tcp_loopback(port, data_rx, &closed, &send);
            }
            AdbService::Unsupported(_) => {}
        }
        closed.store(true, Ordering::Relaxed);
        let _ = write_packet(&writer, A_CLSE, local_id, remote_id, &[]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcp_loopback_cnxn_and_sync_stat_work() {
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = srv.local_addr().unwrap();
        let cfg = RuntimeConfig::load();
        let bridge = Arc::new(SharedInputBridge::new(&cfg.input_token_file));
        let jh = thread::spawn(move || {
            let (conn, _) = srv.accept().unwrap();
            handle_connection(conn, &cfg, &bridge);
        });
        let mut cli = TcpStream::connect(addr).unwrap();
        cli.write_all(&encode_packet(A_CNXN, 0x0100_0001, 65536, b"host::features=stat_v2\0")).unwrap();
        let read_pkt = |s: &mut TcpStream| -> (AdbHeader, Vec<u8>) {
            let mut h = [0u8; 24];
            s.read_exact(&mut h).unwrap();
            let hdr = AdbHeader::decode(&h).unwrap();
            let mut p = vec![0u8; hdr.data_length as usize];
            s.read_exact(&mut p).unwrap();
            (hdr, p)
        };
        let (cnxn, banner) = read_pkt(&mut cli);
        assert_eq!(cnxn.command, A_CNXN);
        assert!(banner.starts_with(b"device::"));
        cli.write_all(&encode_packet(A_OPEN, 9, 0, b"sync:\0")).unwrap();
        let (ok, _) = read_pkt(&mut cli);
        assert_eq!((ok.command, ok.arg1), (A_OKAY, 9));
        let mut stat_req = Vec::new();
        stat_req.extend_from_slice(b"STAT");
        stat_req.extend_from_slice(&4u32.to_le_bytes());
        stat_req.extend_from_slice(b"/tmp");
        stat_req.extend_from_slice(b"QUIT");
        stat_req.extend_from_slice(&0u32.to_le_bytes());
        cli.write_all(&encode_packet(A_WRTE, 9, ok.arg0, &stat_req)).unwrap();
        loop {
            let (h, d) = read_pkt(&mut cli);
            if h.command == A_WRTE && d.starts_with(b"STAT") {
                cli.write_all(&encode_packet(A_OKAY, 9, ok.arg0, &[])).unwrap();
                break;
            }
        }
        cli.write_all(&encode_packet(A_CLSE, 9, ok.arg0, &[])).unwrap();
        drop(cli);
        jh.join().unwrap();
    }
}
