//! Imperative CLI handlers for IR bindings management and live scancode capture.

use std::collections::HashMap;
use std::fs;

use serde_json::{Value, json};

use crate::common::{RuntimeConfig, atomic_write_file, unix_now_secs};
use crate::ir_bindings::{load_ir_actions_with_constants, parse_rc_keymap_toml};
use crate::ir_overrides_core::{
    AssignOverrideReq, assign_override_value, build_bindings_state, empty_overrides,
    load_overrides_from_str, unbind_override_value,
};

pub fn try_run_cli(cfg: &RuntimeConfig, args: &[String]) -> Option<i32> {
    let has = |f: &str| args.iter().any(|a| a == f);
    let pos_of = |f: &str| args.iter().position(|a| a == f);

    if has("--list-bindings-json") {
        let (bindings, overrides) = list_bindings_value(cfg);
        println!("{}", json!({"ok": true, "bindings": bindings, "overrides": overrides}));
        return Some(0);
    }
    if let Some(i) = pos_of("--assign-override") {
        let (Some(sc_s), Some(sc_a), Some(sc_c)) = (args.get(i + 1), args.get(i + 2), args.get(i + 3)) else {
            eprintln!("Usage: --assign-override <SCOPE> <ACTION> <SCANCODE>");
            return Some(2);
        };
        let keycode = args.windows(2).find_map(|w| if w[0] == "--keycode" { w[1].parse::<u16>().ok() } else { None }).unwrap_or(0);
        let proto = args.windows(2).find_map(|w| if w[0] == "--protocol" { Some(w[1].as_str()) } else { None }).unwrap_or("nec");
        let res = assign_override_cmd(cfg, sc_c, sc_s, sc_a, keycode, proto);
        println!("{res}");
        return Some(i32::from(!res["ok"].as_bool().unwrap_or(false)));
    }
    if let Some(i) = pos_of("--unbind-override") {
        let (Some(sc_s), Some(sc_a)) = (args.get(i + 1), args.get(i + 2)) else {
            return Some(2);
        };
        let res = unbind_override_cmd(cfg, sc_s, sc_a);
        println!("{res}");
        return Some(0);
    }
    if has("--reset-overrides") {
        println!("{}", reset_overrides_cmd(cfg));
        return Some(0);
    }
    if let Some(i) = pos_of("--capture-json").or_else(|| pos_of("--capture")) {
        let json_out = args[i] == "--capture-json";
        let dur = args.get(i + 1).and_then(|s| s.parse::<f64>().ok()).unwrap_or(25.0).max(1.0);
        return Some(capture_ir_scancodes(cfg, dur, json_out));
    }
    if let Some(i) = pos_of("--capture-one") {
        let dur = args.get(i + 1).and_then(|s| s.parse::<f64>().ok()).unwrap_or(10.0).max(1.0);
        let res = capture_one_cmd(cfg, dur);
        println!("{res}");
        return Some(i32::from(!res["ok"].as_bool().unwrap_or(false)));
    }
    None
}

pub fn list_bindings_value(cfg: &RuntimeConfig) -> (Vec<Value>, Value) {
    let actions = load_ir_actions_with_constants(&cfg.ir_actions_path, cfg.constants.get("ir"));
    let overrides = load_overrides_from_str(fs::read_to_string(&cfg.ir_overrides_path).ok().as_deref());
    let sc_entries = parse_rc_keymap_toml(&cfg.ir_keymap_path);
    let rows = build_bindings_state(&actions, &overrides, &sc_entries, &|k, fb| cfg.i18n_ir(k, fb));
    (rows, overrides)
}

pub fn assign_override_cmd(
    cfg: &RuntimeConfig,
    scancode: &str,
    scope: &str,
    action: &str,
    keycode: u16,
    protocol: &str,
) -> Value {
    let existing = load_overrides_from_str(fs::read_to_string(&cfg.ir_overrides_path).ok().as_deref());
    let sc_table: HashMap<u64, u16> = parse_rc_keymap_toml(&cfg.ir_keymap_path).into_iter().collect();
    let req = AssignOverrideReq { scancode_raw: scancode, scope, action, keycode, protocol };
    let (resp, maybe_next) = assign_override_value(&existing, &req, &sc_table, unix_now_secs());
    if let Some(next) = maybe_next {
        let text = format!("{}\n", serde_json::to_string_pretty(&next).unwrap_or_else(|_| "{}".into()));
        if let Err(e) = atomic_write_file(&cfg.ir_overrides_path, text.as_bytes(), 0o644) {
            return json!({"ok": false, "error": format!("Failed writing overrides: {e}")});
        }
    }
    resp
}

pub fn unbind_override_cmd(cfg: &RuntimeConfig, scope: &str, action: &str) -> Value {
    let existing = load_overrides_from_str(fs::read_to_string(&cfg.ir_overrides_path).ok().as_deref());
    let (resp, next) = unbind_override_value(&existing, scope, action);
    let text = format!("{}\n", serde_json::to_string_pretty(&next).unwrap_or_else(|_| "{}".into()));
    if let Err(e) = atomic_write_file(&cfg.ir_overrides_path, text.as_bytes(), 0o644) {
        return json!({"ok": false, "error": format!("Failed writing overrides: {e}")});
    }
    resp
}

pub fn reset_overrides_cmd(cfg: &RuntimeConfig) -> Value {
    let text = format!("{}\n", serde_json::to_string_pretty(&empty_overrides()).unwrap_or_else(|_| "{}".into()));
    if let Err(e) = atomic_write_file(&cfg.ir_overrides_path, text.as_bytes(), 0o644) {
        return json!({"ok": false, "error": format!("Failed resetting overrides: {e}")});
    }
    json!({"ok": true})
}

pub fn capture_one_cmd(cfg: &RuntimeConfig, timeout_sec: f64) -> Value {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (cfg, timeout_sec);
        json!({"ok": false, "error": "IR capture requires Linux"})
    }
    #[cfg(target_os = "linux")]
    linux_capture::capture_one(cfg, timeout_sec)
}

fn capture_ir_scancodes(cfg: &RuntimeConfig, duration_sec: f64, json_out: bool) -> i32 {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (cfg, duration_sec, json_out);
        eprintln!("IR capture requires Linux");
        1
    }
    #[cfg(target_os = "linux")]
    linux_capture::capture_all(cfg, duration_sec, json_out)
}

#[cfg(target_os = "linux")]
mod linux_capture {
    use super::{
        atomic_write_file, fs, json, parse_rc_keymap_toml, unix_now_secs, HashMap, RuntimeConfig,
        Value,
    };
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    use crate::common::STOP_REQUESTED;
    use crate::ir_core::{
        EV_KEY, EV_MSC, LIRC_PACKET_BYTES, MSC_SCAN, normalize_scancode_hex, parse_input_events,
        parse_lirc_packets, read_len_for,
    };
    use crate::ir_hw::{find_rc_event_devices, open_lirc_devices};
    use crate::ir_overrides_core::{format_keycode_name, is_protected_nav_keycode};

    struct FdList(Vec<i32>);
    impl Drop for FdList {
        fn drop(&mut self) {
            for &fd in &self.0 {
                // SAFETY: `FdList` owns every opened descriptor exclusively until `Drop`.
                unsafe { libc::close(fd); }
            }
        }
    }

    fn open_capture_fds() -> (bool, FdList) {
        let lirc = open_lirc_devices();
        if !lirc.is_empty() {
            return (true, FdList(lirc));
        }
        let mut evs = Vec::new();
        for path in find_rc_event_devices() {
            if let Ok(cp) = std::ffi::CString::new(path.as_str()) {
                // SAFETY: `cp` is a valid NUL-terminated `/dev/input/event*` path opened nonblocking.
                let fd = unsafe { libc::open(cp.as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK) };
                if fd >= 0 {
                    evs.push(fd);
                }
            }
        }
        (false, FdList(evs))
    }

    pub fn capture_one(cfg: &RuntimeConfig, timeout_sec: f64) -> Value {
        let sc_map: HashMap<u64, u16> = parse_rc_keymap_toml(&cfg.ir_keymap_path).into_iter().collect();
        let lock_body = format!("{} {:.3}\n", std::process::id(), unix_now_secs());
        let _ = atomic_write_file(&cfg.ir_learning_lock_path, lock_body.as_bytes(), 0o644);
        let (use_lirc, fds) = open_capture_fds();
        let res = if fds.0.is_empty() {
            json!({"ok": false, "error": "No IR receiver available"})
        } else {
            drain_fds(&fds.0);
            poll_single(&fds.0, use_lirc, &sc_map, timeout_sec)
        };
        let _ = fs::remove_file(&cfg.ir_learning_lock_path);
        res
    }

    fn drain_fds(fds: &[i32]) {
        let mut buf = [0u8; 512];
        for &fd in fds {
            for _ in 0..8 {
                // SAFETY: `fd` is a valid open nonblocking fd and `buf` is a 512-byte stack buffer.
                let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
                if n <= 0 { break; }
            }
        }
    }

    fn poll_ir_events_step(
        pfds: &mut [libc::pollfd],
        use_lirc: bool,
        read_buf: &mut [u8],
        mut on_slice: impl FnMut(usize, &[u8]) -> bool,
    ) -> bool {
        let nfds = libc::nfds_t::try_from(pfds.len()).unwrap_or(libc::nfds_t::MAX);
        // SAFETY: `pfds` is a valid initialized `libc::pollfd` slice of length `nfds`.
        if unsafe { libc::poll(pfds.as_mut_ptr(), nfds, 200) } <= 0 {
            return false;
        }
        for (idx, pfd) in pfds.iter().enumerate() {
            if (pfd.revents & libc::POLLIN) == 0 {
                continue;
            }
            let n = if use_lirc { read_len_for(LIRC_PACKET_BYTES, read_buf.len()) } else { read_buf.len() };
            // SAFETY: `pfd.fd` signaled `POLLIN` and `n <= read_buf.len()`.
            let got = unsafe { libc::read(pfd.fd, read_buf.as_mut_ptr().cast(), n) };
            if let Ok(got_usize) = usize::try_from(got)
                && got_usize > 0
                && on_slice(idx, &read_buf[..got_usize])
            {
                return true;
            }
        }
        false
    }

    fn capture_result_json(sc: u64, code: u16) -> Value {
        let blocked = is_protected_nav_keycode(code);
        json!({
            "ok": !blocked,
            "blocked_nav": blocked,
            "scancode": normalize_scancode_hex(sc),
            "scancode_int": sc,
            "keycode": code,
            "key_name": format_keycode_name(code),
            "protocol": "nec",
        })
    }

    fn take_lirc_packets(buf: &mut Vec<u8>, slice: &[u8], sc_map: &HashMap<u64, u16>) -> Vec<(u64, u16, i32)> {
        buf.extend_from_slice(slice);
        let usable = (buf.len() / LIRC_PACKET_BYTES) * LIRC_PACKET_BYTES;
        if usable == 0 { return Vec::new(); }
        let pkts: Vec<u8> = buf.drain(..usable).collect();
        parse_lirc_packets(&pkts, sc_map)
    }

    fn poll_single(fds: &[i32], use_lirc: bool, sc_map: &HashMap<u64, u16>, timeout_sec: f64) -> Value {
        let deadline = Instant::now() + Duration::from_secs_f64(timeout_sec.max(1.0));
        let mut lirc_bufs: Vec<Vec<u8>> = vec![Vec::new(); fds.len()];
        let mut pfds: Vec<libc::pollfd> = fds.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
        let mut last_msc: Option<u64> = None;
        let mut read_buf = [0u8; 512];
        let mut found: Option<Value> = None;
        while Instant::now() < deadline && !STOP_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
            let stop = poll_ir_events_step(&mut pfds, use_lirc, &mut read_buf, |idx, slice| {
                if use_lirc {
                    for (sc, code, val) in take_lirc_packets(&mut lirc_bufs[idx], slice, sc_map) {
                        if val == 2 { continue; }
                        found = Some(capture_result_json(sc, code));
                        return true;
                    }
                } else {
                    for (ev_t, code, val) in parse_input_events(slice) {
                        if ev_t == EV_MSC && code == MSC_SCAN {
                            last_msc = Some(u64::from(val.cast_unsigned()));
                        } else if ev_t == EV_KEY && val == 1 && let Some(sc) = last_msc {
                            found = Some(capture_result_json(sc, code));
                            return true;
                        }
                    }
                }
                false
            });
            if stop && let Some(res) = found {
                return res;
            }
        }
        if !use_lirc && let Some(sc) = last_msc {
            let code = sc_map.get(&sc).copied().unwrap_or(0);
            return capture_result_json(sc, code);
        }
        json!({"ok": false, "timeout": true})
    }

    pub fn capture_all(cfg: &RuntimeConfig, duration_sec: f64, json_out: bool) -> i32 {
        let sc_map: HashMap<u64, u16> = parse_rc_keymap_toml(&cfg.ir_keymap_path).into_iter().collect();
        let (use_lirc, fds) = open_capture_fds();
        if fds.0.is_empty() {
            if json_out { println!("LINUXBOX_IR_CAPTURE_JSON:{}", json!({"ok": false, "error": "No IR receiver available"})); }
            return 1;
        }
        drain_fds(&fds.0);
        let start = Instant::now();
        let dur = Duration::from_secs_f64(duration_sec.clamp(1.0, 120.0));
        let mut lirc_bufs: Vec<Vec<u8>> = vec![Vec::new(); fds.0.len()];
        let mut pfds: Vec<libc::pollfd> = fds.0.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
        let mut events: Vec<Value> = Vec::new();
        let mut scancodes: BTreeMap<String, String> = BTreeMap::new();
        let mut pending_scan: Option<(String, Instant)> = None;
        let mut last_scan: Option<(u64, Instant)> = None;
        let mut read_buf = [0u8; 512];
        while start.elapsed() < dur && !STOP_REQUESTED.load(std::sync::atomic::Ordering::SeqCst) {
            poll_ir_events_step(&mut pfds, use_lirc, &mut read_buf, |idx, slice| {
                let elapsed = (start.elapsed().as_secs_f64() * 100.0).round() / 100.0;
                if use_lirc {
                    for (sc, code, _) in take_lirc_packets(&mut lirc_bufs[idx], slice, &sc_map) {
                        let sc_hex = normalize_scancode_hex(sc);
                        let kn = format_keycode_name(code);
                        if last_scan.is_none_or(|(p, t)| p != sc || t.elapsed().as_millis() > 250) {
                            events.push(json!({"t": elapsed, "type": "scan", "scancode": sc_hex}));
                            if !json_out { println!("t=+{elapsed:5.1}s SCAN scancode={sc_hex} key={kn}"); }
                            last_scan = Some((sc, Instant::now()));
                        }
                        scancodes.entry(sc_hex).or_insert_with(|| kn.clone());
                        if code != 0 {
                            events.push(json!({"t": elapsed, "type": "key", "code": code, "name": kn}));
                        }
                    }
                } else {
                    for (ev_t, code, val) in parse_input_events(slice) {
                        if ev_t == EV_MSC && code == MSC_SCAN {
                            let sc = u64::from(val.cast_unsigned());
                            let sc_hex = normalize_scancode_hex(sc);
                            pending_scan = Some((sc_hex.clone(), Instant::now()));
                            if last_scan.is_none_or(|(p, t)| p != sc || t.elapsed().as_millis() > 250) {
                                events.push(json!({"t": elapsed, "type": "scan", "scancode": sc_hex}));
                                scancodes.entry(sc_hex.clone()).or_default();
                                if !json_out { println!("t=+{elapsed:5.1}s SCAN scancode={sc_hex}"); }
                                last_scan = Some((sc, Instant::now()));
                            }
                        } else if ev_t == EV_KEY && val == 1 {
                            let kn = if code != 0 { format_keycode_name(code) } else { format!("KEY_{code}") };
                            events.push(json!({"t": elapsed, "type": "key", "code": code, "name": kn}));
                            if let Some((ref ps, pt)) = pending_scan && pt.elapsed().as_millis() < 300 {
                                scancodes.insert(ps.clone(), kn);
                            }
                        }
                    }
                }
                false
            });
        }
        if json_out {
            println!("LINUXBOX_IR_CAPTURE_JSON:{}", json!({"ok": true, "protocol": "nec", "events": events, "scancodes": scancodes}));
        }
        0
    }
}
