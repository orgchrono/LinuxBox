//! Kodi semantic IR action mapping extension & IR daemon main event loop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::common::{RuntimeConfig, STOP_REQUESTED};
use crate::ir_dispatch::IrState;
use crate::ir_hw::{load_ir_keymap_to_kernel, monitor_physical_button};

impl IrState {
    pub fn dispatch_kodi_action(&mut self, op: &str) -> String {
        if self.dispatch_kodi_static_op(op) {
            return format!("kodi:{op}");
        }
        match op {
            "settings" => self.dispatch_settings_action(),
            "context_menu" => self.dispatch_context_menu_action(),
            "subtitles" => {
                let lbl = self.cfg.i18n_ir("subtitles_label", "Subtitles");
                if self.kodi_current_window_id() == Some(10159) {
                    self.dispatch_kodi_direct("Dialog.Close(all,true)", "Input.ExecuteAction", Some(serde_json::json!({"action": "close"})), &lbl);
                } else {
                    self.dispatch_kodi_direct("ActivateWindow(osdsubtitlesettings)", "GUI.ActivateWindow", Some(serde_json::json!({"window": "osdsubtitlesettings"})), &lbl);
                }
            }
            "home" => return "native_kodi".to_string(),
            "perf_hud" => {
                if matches!(self.kodi_current_window_id(), Some(10103 | 10109)) {
                    self.last_perf_hud_ms = None;
                    return "native_kodi".to_string();
                }
                if !self.trigger_perf_hud_double_tap() {
                    return "native_kodi".to_string();
                }
                let enabled = crate::perf_hud::toggle_perf_hud();
                let (key, fallback) = if enabled {
                    ("perf_hud_on", "Performance HUD enabled")
                } else {
                    ("perf_hud_off", "Performance HUD disabled")
                };
                self.kodi_notify(key, fallback, 1600, 400);
            }
            _ => {}
        }
        format!("kodi:{op}")
    }
}

pub fn run(cfg: &RuntimeConfig, extra_args: &[String]) -> i32 {
    if let Some(rc) = crate::ir_cli::try_run_cli(cfg, extra_args) {
        return rc;
    }
    if let Some(pos) = extra_args.iter().position(|a| a == "--load-keymap") {
        let km_path = extra_args
            .get(pos + 1)
            .filter(|a| !a.starts_with('-'))
            .map_or(cfg.ir_keymap_path.as_str(), String::as_str);
        let applied = load_ir_keymap_to_kernel(km_path);
        println!("OK: {applied} scancodes loaded from {km_path}");
        return 0;
    }

    let _ = load_ir_keymap_to_kernel(&cfg.ir_keymap_path);
    let mut state = IrState::new(cfg.clone());

    let btn_cfg = cfg.clone();
    let btn_stop = Arc::new(AtomicBool::new(false));
    let btn_stop_clone = Arc::clone(&btn_stop);
    let hud_stop_clone = Arc::clone(&btn_stop);
    let btn_handle = thread::spawn(move || monitor_physical_button(&btn_cfg, &btn_stop_clone));
    let hud_handle = crate::perf_hud::spawn_perf_hud_worker(hud_stop_clone);

    let rc = run_event_loop(&mut state);

    btn_stop.store(true, Ordering::SeqCst);
    let _ = btn_handle.join();
    let _ = hud_handle.join();
    rc
}

#[cfg(target_os = "linux")]
fn handle_fd_chunk(
    state: &mut IrState,
    fd: i32,
    is_lirc: bool,
    chunk: &[u8],
    lirc_bufs: &mut std::collections::HashMap<i32, Vec<u8>>,
    ev_bufs: &mut std::collections::HashMap<i32, Vec<u8>>,
    last_msc: &mut Option<u64>,
) {
    use crate::ir_core::{
        EV_KEY, EV_MSC, LircScancode, MSC_SCAN, RawInputEvent, parse_input_events,
        parse_lirc_packets,
    };
    let lirc_sz = std::mem::size_of::<LircScancode>();
    let ev_sz = std::mem::size_of::<RawInputEvent>();
    if is_lirc {
        let buf = lirc_bufs.entry(fd).or_default();
        buf.extend_from_slice(chunk);
        let usable = (buf.len() / lirc_sz) * lirc_sz;
        if usable == 0 {
            return;
        }
        let pkt_bytes: Vec<u8> = buf.drain(0..usable).collect();
        for (sc, code, val) in parse_lirc_packets(&pkt_bytes, &state.scancode_to_keycode) {
            if code == 0 {
                handle_raw_scancode(state, sc, val);
                continue;
            }
            state.process_key_event_with_source(Some(sc), code, val, false);
        }
    } else {
        let buf = ev_bufs.entry(fd).or_default();
        buf.extend_from_slice(chunk);
        let usable = (buf.len() / ev_sz) * ev_sz;
        if usable == 0 {
            return;
        }
        let raw_evs: Vec<u8> = buf.drain(0..usable).collect();
        for (ev_type, code, val) in parse_input_events(&raw_evs) {
            if ev_type == EV_MSC && code == MSC_SCAN {
                let sc = u64::from(val.cast_unsigned());
                *last_msc = Some(sc);
                if handle_msc_scan(state, sc) {
                    continue;
                }
            }
            if ev_type == EV_KEY && (val != 0 || state.mouse_mode) {
                state.process_key_event_with_source(*last_msc, code, val, true);
            }
        }
    }
}

#[cfg(target_os = "linux")]
struct FdReadCtx {
    lirc_sz: usize,
    ev_sz: usize,
    lirc_bufs: std::collections::HashMap<i32, Vec<u8>>,
    ev_bufs: std::collections::HashMap<i32, Vec<u8>>,
    last_msc: Option<u64>,
}

#[cfg(target_os = "linux")]
fn drain_ready_fds(
    state: &mut IrState,
    pollfds: &[libc::pollfd],
    is_lirc_fd: &[bool],
    ctx: &mut FdReadCtx,
) {
    use crate::ir_core::read_len_for;
    let mut tmp = [0u8; 512];
    for idx in 0..pollfds.len() {
        if (pollfds[idx].revents & libc::POLLIN) == 0 {
            continue;
        }
        let fd = pollfds[idx].fd;
        let packet_sz = if is_lirc_fd[idx] { ctx.lirc_sz } else { ctx.ev_sz };
        // SAFETY: `fd` is open and `tmp` is a stack buffer whose bounded length limits `read(2)`.
        let n = unsafe { libc::read(fd, tmp.as_mut_ptr().cast(), read_len_for(packet_sz, tmp.len())) };
        let Ok(n_usize) = usize::try_from(n) else {
            continue;
        };
        if n_usize == 0 {
            continue;
        }
        handle_fd_chunk(
            state,
            fd,
            is_lirc_fd[idx],
            &tmp[..n_usize],
            &mut ctx.lirc_bufs,
            &mut ctx.ev_bufs,
            &mut ctx.last_msc,
        );
    }
}

fn run_event_loop(state: &mut IrState) -> i32 {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = state;
        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            thread::sleep(std::time::Duration::from_millis(200));
        }
        0
    }

    #[cfg(target_os = "linux")]
    {
        use std::time::{Duration, Instant};
        use crate::ir_core::{LircScancode, RawInputEvent};
        use crate::ir_hw::{open_input_devices, open_lirc_devices, set_fd_grab};

        let mut ctx = FdReadCtx {
            lirc_sz: std::mem::size_of::<LircScancode>(),
            ev_sz: std::mem::size_of::<RawInputEvent>(),
            lirc_bufs: std::collections::HashMap::new(),
            ev_bufs: std::collections::HashMap::new(),
            last_msc: None,
        };

        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            let lirc_fds = open_lirc_devices();
            let ev_fds = open_input_devices(!lirc_fds.is_empty());
            state.has_lirc = !lirc_fds.is_empty();
            let total = lirc_fds.len() + ev_fds.len();
            if total == 0 {
                for _ in 0..15 {
                    if STOP_REQUESTED.load(Ordering::SeqCst) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(200));
                }
                continue;
            }

            let mut pollfds: Vec<libc::pollfd> = Vec::with_capacity(total);
            let mut is_lirc_fd: Vec<bool> = Vec::with_capacity(total);
            for &fd in &lirc_fds {
                pollfds.push(libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
                is_lirc_fd.push(true);
            }
            for &fd in &ev_fds {
                pollfds.push(libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
                is_lirc_fd.push(false);
            }

            ctx.lirc_bufs = lirc_fds.iter().map(|&fd| (fd, Vec::new())).collect();
            ctx.ev_bufs = ev_fds.iter().map(|&fd| (fd, Vec::new())).collect();
            let mut ev_grabbed = false;
            let window_start = Instant::now();

            while !STOP_REQUESTED.load(Ordering::SeqCst) && window_start.elapsed() < Duration::from_secs(30) {
                let want_ev_grab = !state.has_lirc && state.mouse_mode;
                if want_ev_grab != ev_grabbed {
                    for &fd in &ev_fds {
                        let _ = set_fd_grab(fd, want_ev_grab);
                    }
                    ev_grabbed = want_ev_grab;
                }
                for p in &mut pollfds {
                    p.revents = 0;
                }
                let nfds = libc::nfds_t::try_from(pollfds.len()).unwrap_or(libc::nfds_t::MAX);
                let poll_ms = if state.mouse_physics_active() {
                    i32::try_from(crate::ir_mouse_core::MOUSE_TICK_MS).unwrap_or(16)
                } else {
                    2000
                };
                // SAFETY: `pollfds` is a valid initialized `libc::pollfd` array of length `nfds`.
                let rc = unsafe { libc::poll(pollfds.as_mut_ptr(), nfds, poll_ms) };
                if rc > 0 {
                    drain_ready_fds(state, &pollfds, &is_lirc_fd, &mut ctx);
                }
                if crate::common::take_reload_flag() {
                    state.reload_mouse_settings();
                }
                if state.mouse_physics_active() {
                    state.tick_mouse_physics();
                }
            }
            if ev_grabbed {
                for &fd in &ev_fds {
                    let _ = set_fd_grab(fd, false);
                }
            }
            for fd in lirc_fds.into_iter().chain(ev_fds) {
                // SAFETY: `fd` is owned by this poll window and no longer referenced after loop exit.
                unsafe { libc::close(fd) };
            }
        }
        0
    }
}

#[cfg(target_os = "linux")]
fn handle_raw_scancode(state: &mut IrState, sc: u64, val: i32) {
    let in_ltv = crate::common::is_linuxtv_mode(&state.cfg.session_mode_file);
    let mode_key = if in_ltv { "linuxtv" } else { "pcbox" };
    if crate::ir_session::is_learning_lock_active(&state.cfg.ir_learning_lock_path) {
        if val == 1 {
            state.record_event(Some(sc), &format!("SC_0x{sc:x}"), mode_key, "", "learning_paused");
        }
        return;
    }
    state.overrides.maybe_reload(&state.cfg.ir_overrides_path);
    if val == 1 && state.overrides.resolve(sc, mode_key).is_some() {
        state.process_key_event(Some(sc), 0, val);
    } else if val == 1 {
        if state.power_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
            state.handle_power_button();
            state.record_event(Some(sc), "MSC_POWER", "global", "power:scancode", "power");
        } else if state.mode_toggle_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
            state.handle_mode_switch(None);
            state.record_event(Some(sc), "MSC_MODE", "global", "mode:scancode", "mode");
        } else {
            state.record_event(Some(sc), &format!("SC_0x{sc:x}"), mode_key, "", "unmapped_scancode");
        }
    }
}

#[cfg(target_os = "linux")]
fn handle_msc_scan(state: &mut IrState, sc: u64) -> bool {
    let in_ltv = crate::common::is_linuxtv_mode(&state.cfg.session_mode_file);
    let mode_key = if in_ltv { "linuxtv" } else { "pcbox" };
    if crate::ir_session::is_learning_lock_active(&state.cfg.ir_learning_lock_path) {
        return true;
    }
    state.overrides.maybe_reload(&state.cfg.ir_overrides_path);
    if !state.mapped_scancodes.contains(&sc) && state.overrides.resolve(sc, mode_key).is_some() {
        state.process_key_event(Some(sc), 0, 1);
        return true;
    }
    if state.power_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
        state.handle_power_button();
        state.record_event(Some(sc), "MSC_POWER", "global", "power:scancode", "power");
        return true;
    }
    if state.mode_toggle_scancodes.contains(&sc) && !state.mapped_scancodes.contains(&sc) {
        state.handle_mode_switch(None);
        state.record_event(Some(sc), "MSC_MODE", "global", "mode:scancode", "mode");
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;
    use crate::ir_bindings::OverrideBindings;
    use crate::ir_core::normalize_scancode_hex;

    #[test]
    fn normalizes_scancode_and_overrides() {
        assert_eq!(normalize_scancode_hex(0x40), "0x000040");
        assert_eq!(normalize_scancode_hex(0x0040_404d), "0x40404d");
        let tmp = std::env::temp_dir().join("lb_daemon_ovr_test.json");
        fs::write(&tmp, r#"{"bindings":{"linuxtv":{"0x140":"kodi:netflix"},"global":{},"pcbox":{}}}"#).unwrap();
        let mut ovr = OverrideBindings::default();
        ovr.maybe_reload(tmp.to_str().unwrap());
        let _ = fs::remove_file(&tmp);
        assert_eq!(ovr.resolve(0x140, "linuxtv"), Some("kodi:netflix"));
        assert_eq!(ovr.resolve(0x140, "pcbox"), None);
    }

    #[test]
    fn dispatches_semantic_noop_standby_and_home_actions() {
        let mut st = IrState::new(RuntimeConfig::load());
        assert!(!st.mouse_mode);
        assert_eq!(st.dispatch_semantic_action("noop", true), "noop");
        assert_eq!(st.dispatch_semantic_action("kodi:home", true), "native_kodi");
        assert_eq!(st.dispatch_semantic_action("pcbox:perf_hud", false), "passthrough");
        st.in_standby.store(true, Ordering::SeqCst);
        assert_eq!(st.dispatch_semantic_action("kodi:netflix", true), "ignored_standby");
    }
}
