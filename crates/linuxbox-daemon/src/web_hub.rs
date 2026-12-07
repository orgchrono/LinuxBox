use std::collections::BTreeSet;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::common::{
    STOP_REQUESTED, atomic_write_file, load_json_file, random_hex_16_bytes, RuntimeConfig,
};
use crate::input_bridge::{SharedInputBridge, spawn_udp_listener};
use crate::web_auth_core::AuthSessionStore;
use crate::web_proxy::{read_http_request, send_text};
use crate::web_routes::dispatch_request;
use crate::web_settings::{run_apply_settings_json, run_settings_status_json};

const TOKEN_FILE_PATH: &str = "/run/linuxbox-web-hub.token";

pub(crate) struct HubShared {
    pub(crate) cfg: RuntimeConfig,
    pub(crate) csrf_token: String,
    pub(crate) allowed_profiles: BTreeSet<String>,
    pub(crate) auth: Mutex<AuthSessionStore>,
    pub(crate) input_bridge: Arc<SharedInputBridge>,
}

pub fn run(extra_args: &[String]) -> i32 {
    let mut cfg = RuntimeConfig::load();
    if extra_args.iter().any(|a| a == "--settings-status-json") {
        return run_settings_status_json(&cfg);
    }
    if let Some(raw_json) = extra_args
        .windows(2)
        .find_map(|w| if w[0] == "--apply-settings-json" { Some(w[1].as_str()) } else { None })
    {
        return run_apply_settings_json(&cfg, raw_json);
    }

    let mut i = 0usize;
    while i < extra_args.len() {
        if extra_args[i] == "--port"
            && let Some(val) = extra_args.get(i + 1)
            && let Ok(p) = val.parse::<u16>()
            && p > 0
        {
            cfg.web_hub_port = p;
            i += 2;
            continue;
        }
        i += 1;
    }

    let csrf_token = std::env::var("LINUXBOX_WEB_HUB_CSRF_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(random_hex_16_bytes);

    let token_payload = format!("{csrf_token}\n");
    let _ = atomic_write_file(TOKEN_FILE_PATH, token_payload.as_bytes(), 0o600);

    let port = cfg.web_hub_port;
    let allowed_profiles = load_allowed_profiles();
    let input_bridge = Arc::new(SharedInputBridge::new(&cfg.input_token_file));
    let shared = Arc::new(HubShared {
        cfg,
        csrf_token,
        allowed_profiles,
        auth: Mutex::new(AuthSessionStore::default()),
        input_bridge,
    });

    let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match TcpListener::bind(bind_addr) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("ERR: linuxbox-daemon web-hub failed to bind {bind_addr}: {err}");
            return 1;
        }
    };
    let _ = listener.set_nonblocking(true);
    spawn_udp_listener(shared.cfg.input_udp_port, Arc::clone(&shared.input_bridge));
    crate::adb_daemon::spawn_managed_controller(shared.cfg.clone(), Arc::clone(&shared.input_bridge));
    crate::cast_ctl::ensure_avahi_services(&shared.cfg, false);

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, addr)) => {
                let st = Arc::clone(&shared);
                thread::spawn(move || handle_client(stream, addr, &st));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                crate::common::wait_listener_or_sleep(&listener, 500);
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    0
}

fn load_allowed_profiles() -> BTreeSet<String> {
    let mut set: BTreeSet<String> = [
        "hub-sala",
        "jukebox",
        "nas-cloud",
        "kiosk",
        "iot-print-cam",
        "hub_sala",
        "cloud_seedbox",
        "produtividade_kiosk",
        "iot_print_cam",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    if let Value::Object(map) = load_json_file("/etc/linuxbox/profiles.json") {
        for k in map.keys() {
            set.insert(k.clone());
        }
    }
    set
}

fn handle_client(mut stream: TcpStream, peer: SocketAddr, shared: &HubShared) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let req = match read_http_request(&mut stream) {
        Ok(Some(r)) => r,
        Ok(None) => return,
        Err((code, msg)) => {
            send_text(&mut stream, code, "text/plain; charset=utf-8", msg);
            return;
        }
    };
    dispatch_request(&mut stream, peer.ip(), &req, shared);
}
