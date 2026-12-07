//! IR state machine & semantic/mouse dispatcher.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use serde_json::Value;

use crate::common::{
    RuntimeConfig, atomic_write_file, is_linuxtv_mode, spawn_as_user, unix_now_secs,
};
use crate::ir_bindings::{
    OverrideBindings, load_ir_actions_with_constants, parse_rc_keymap_toml,
};
use crate::ir_core::{
    ActionMaps, KEY_MUTE, KEY_POWER, KEY_SLEEP, KEY_VOLDOWN, KEY_VOLUP, KEY_WAKEUP,
    MOUSE_CLICK_DEBOUNCE_MS, allow_mouse_click, keyname_by_code,
};
use crate::ir_session::{adjust_desktop_volume, is_learning_lock_active};

pub struct IrState {
    pub cfg: RuntimeConfig,
    pub actions: ActionMaps,
    pub overrides: OverrideBindings,
    pub power_scancodes: BTreeSet<u64>,
    pub mode_toggle_scancodes: BTreeSet<u64>,
    pub mapped_scancodes: BTreeSet<u64>,
    pub scancode_to_keycode: HashMap<u64, u16>,
    pub mouse_mode: bool,
    pub in_standby: Arc<AtomicBool>,
    pub power_tap_count: u32,
    pub last_power_ts: Option<Instant>,
    pub last_mode_toggle_ts: Option<Instant>,
    pub last_action_ts: HashMap<String, Instant>,
    pub history: Vec<Value>,
    pub uinput: Option<crate::ir_uinput::VirtualMouse>,
    pub uinput_tried: bool,
    pub mouse_physics: crate::ir_mouse_core::IrMousePhysics,
    pub ok_hold: crate::ir_mouse_cfg_core::OkHoldState,
    pub mouse_settings: crate::ir_mouse_cfg_core::IrMouseSettings,
    pub has_lirc: bool,
    pub last_perf_hud_ms: Option<u64>,
    pub last_mouse_click_ms: Option<u64>,
    pub last_ir_pulse_ms: Option<u64>,
    epoch: Instant,
}

impl IrState {
    pub fn new(cfg: RuntimeConfig) -> Self {
        let actions = load_ir_actions_with_constants(&cfg.ir_actions_path, cfg.constants.get("ir"));
        let keymap_entries = parse_rc_keymap_toml(&cfg.ir_keymap_path);
        let mut mapped_scancodes = BTreeSet::new();
        let mut scancode_to_keycode = HashMap::new();
        for (sc, code) in keymap_entries {
            mapped_scancodes.insert(sc);
            scancode_to_keycode.insert(sc, code);
        }
        let power_scancodes = cfg.power_scancodes.iter().copied().collect();
        let mode_toggle_scancodes = cfg.mode_toggle_scancodes.iter().copied().collect();
        let mut overrides = OverrideBindings::default();
        overrides.maybe_reload(&cfg.ir_overrides_path);
        let mouse_settings = std::fs::read_to_string(&cfg.ir_mouse_path)
            .map_or_else(|_| crate::ir_mouse_cfg_core::IrMouseSettings::default(), |s| crate::ir_mouse_cfg_core::parse_ir_mouse_settings(&s));
        let mut mouse_physics = crate::ir_mouse_core::IrMousePhysics::default();
        mouse_physics.set_sensitivity(crate::ir_mouse_cfg_core::sensitivity_scale(&mouse_settings.sensitivity));

        Self {
            cfg,
            actions,
            overrides,
            power_scancodes,
            mode_toggle_scancodes,
            mapped_scancodes,
            scancode_to_keycode,
            mouse_mode: false,
            in_standby: Arc::new(AtomicBool::new(false)),
            power_tap_count: 0,
            last_power_ts: None,
            last_mode_toggle_ts: None,
            last_action_ts: HashMap::new(),
            history: Vec::new(),
            uinput: None,
            uinput_tried: false,
            mouse_physics,
            ok_hold: crate::ir_mouse_cfg_core::OkHoldState::default(),
            mouse_settings,
            has_lirc: true,
            last_perf_hud_ms: None,
            last_mouse_click_ms: None,
            last_ir_pulse_ms: None,
            epoch: Instant::now(),
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn pulse_led_feedback(&mut self) {
        if self.in_standby.load(Ordering::SeqCst) {
            return;
        }
        let now_ms = self.now_ms();
        if self.last_ir_pulse_ms.is_some_and(|prev| now_ms.saturating_sub(prev) < 120) {
            return;
        }
        self.last_ir_pulse_ms = Some(now_ms);
        let _ = atomic_write_file("/run/linuxbox-ir-pulse", b"1\n", 0o644);
        #[cfg(target_os = "linux")]
        if let Some(pid) = crate::led_hw_cmd::running_led_daemon_pid() {
            // SAFETY: Sends SIGHUP to live led-daemon PID so idle wait wakes for immediate IR confirmation.
            unsafe {
                libc::kill(pid, libc::SIGHUP);
            }
        }
    }

    pub fn reload_mouse_settings(&mut self) {
        self.mouse_settings = std::fs::read_to_string(&self.cfg.ir_mouse_path)
            .map_or_else(|_| crate::ir_mouse_cfg_core::IrMouseSettings::default(), |s| crate::ir_mouse_cfg_core::parse_ir_mouse_settings(&s));
        self.mouse_physics.set_sensitivity(crate::ir_mouse_cfg_core::sensitivity_scale(&self.mouse_settings.sensitivity));
    }

    pub fn set_mouse_mode(&mut self, enabled: bool) {
        self.mouse_mode = enabled;
        self.reload_mouse_settings();
        self.mouse_physics.reset();
        self.ok_hold.reset();
        crate::ir_session::signal_desktop_cursor(enabled);
    }

    pub fn trigger_perf_hud_double_tap(&mut self) -> bool {
        let now_ms = self.now_ms();
        let (hit, next) = crate::ir_core::check_double_tap(self.last_perf_hud_ms, now_ms, crate::ir_core::PERF_HUD_DOUBLE_TAP_MS);
        self.last_perf_hud_ms = next;
        hit
    }

    fn ensure_uinput(&mut self) -> Option<&mut crate::ir_uinput::VirtualMouse> {
        if !self.uinput_tried {
            self.uinput_tried = true;
            self.uinput = crate::ir_uinput::VirtualMouse::open();
        }
        self.uinput.as_mut()
    }

    pub fn record_event(&mut self, sc_opt: Option<u64>, key_name: &str, mode_key: &str, act: &str, disp: &str) {
        let sc_hex = sc_opt.map_or_default(|s| format!("0x{s:x}"));
        let ts = (unix_now_secs() * 1000.0).round() / 1000.0;
        self.history.push(serde_json::json!({
            "ts": ts, "scancode": sc_hex, "key": key_name,
            "mode": mode_key, "action": act, "disposition": disp,
        }));
        if self.history.len() > 20 {
            let drain_n = self.history.len() - 20;
            self.history.drain(0..drain_n);
        }
        if let Ok(bytes) = serde_json::to_vec(&self.history) {
            let _ = atomic_write_file(&self.cfg.ir_last_events_path, &bytes, 0o644);
        }
    }

    pub fn dispatch_semantic_action(&mut self, action: &str, in_ltv: bool) -> String {
        let act = action.trim();
        if act.is_empty() || act == "noop" {
            return "noop".to_string();
        }
        if act.starts_with("power:") {
            self.handle_power_button();
            return "power".to_string();
        }
        if let Some(rest) = act.strip_prefix("mode:") {
            let mode_arg = rest.trim().to_ascii_lowercase();
            let tgt = if mode_arg == "toggle" { None } else { Some(mode_arg.as_str()) };
            self.handle_mode_switch(tgt);
            return format!("mode:{mode_arg}");
        }
        if self.in_standby.load(Ordering::SeqCst) {
            return "ignored_standby".to_string();
        }

        if !matches!(act, "kodi:perf_hud" | "pcbox:perf_hud") {
            let now = Instant::now();
            if let Some(prev) = self.last_action_ts.get(act)
                && u64::try_from(now.duration_since(*prev).as_millis()).unwrap_or(u64::MAX) < self.cfg.action_debounce_ms
            {
                return "debounced".to_string();
            }
            self.last_action_ts.insert(act.to_string(), now);
        }

        if act == "led:cycle_preset" {
            let nxt = self.cycle_led_preset();
            return format!("led:{nxt}");
        }
        if let Some(op_raw) = act.strip_prefix("kodi:") && in_ltv {
            return self.dispatch_kodi_action(op_raw.trim().to_ascii_lowercase().as_str());
        }
        if let Some(op_raw) = act.strip_prefix("pcbox:") && !in_ltv {
            return self.dispatch_pcbox_action(op_raw.trim().to_ascii_lowercase().as_str());
        }
        "ignored".to_string()
    }

    #[must_use]
    pub fn mouse_physics_active(&self) -> bool {
        let now_ms = self.now_ms();
        self.mouse_mode && (self.mouse_physics.is_active(now_ms) || self.ok_hold.is_pending())
    }

    fn emit_mouse_click(&mut self, btn: u16, now_ms: u64) {
        if !allow_mouse_click(self.last_mouse_click_ms, now_ms, MOUSE_CLICK_DEBOUNCE_MS) {
            return;
        }
        self.last_mouse_click_ms = Some(now_ms);
        if !self.ensure_uinput().is_some_and(|m| m.click(btn)) {
            let xbtn = if btn == crate::ir_uinput::BTN_RIGHT_CODE { "3" } else { "1" };
            let _ = spawn_as_user(&self.cfg.user, "xdotool", &["click", xbtn]);
        }
    }

    pub fn tick_mouse_physics(&mut self) {
        if !self.mouse_mode {
            return;
        }
        let now_ms = self.now_ms();
        if let Some(btn) = self.ok_hold.tick(now_ms) {
            self.emit_mouse_click(btn, now_ms);
        }
        let (dx, dy) = self.mouse_physics.tick(now_ms, self.cfg.mouse_step_px);
        if dx == 0 && dy == 0 {
            return;
        }
        if self.ensure_uinput().is_some_and(|m| m.move_rel(dx, dy)) {
            return;
        }
        let horiz_arg = dx.to_string();
        let vert_arg = dy.to_string();
        let _ = spawn_as_user(&self.cfg.user, "xdotool", &["mousemove_relative", "--", &horiz_arg, &vert_arg]);
    }

    pub fn process_key_event(&mut self, sc_opt: Option<u64>, code: u16, val: i32) {
        self.process_key_event_with_source(sc_opt, code, val, false);
    }

    pub fn process_key_event_with_source(&mut self, sc_opt: Option<u64>, code: u16, val: i32, has_release: bool) {
        let in_ltv = is_linuxtv_mode(&self.cfg.session_mode_file);
        if val == 0 {
            if self.mouse_mode && !in_ltv && !self.in_standby.load(Ordering::SeqCst) {
                let now_ms = self.now_ms();
                let _ = self.mouse_physics.on_key(code, 0, now_ms, self.cfg.mouse_step_px, has_release);
                if crate::ir_mouse_core::is_left_click_key(code)
                    && let Some(btn) = self.ok_hold.on_ok_event(0, now_ms, has_release, self.mouse_settings.ok_hold_right_click)
                {
                    self.emit_mouse_click(btn, now_ms);
                }
            }
            return;
        }
        let kname = if code != 0 {
            keyname_by_code(code).map_or_else(|| format!("CODE_{code}"), str::to_string)
        } else {
            sc_opt.map_or_else(|| "CODE_0".to_string(), |sc| format!("SC_0x{sc:x}"))
        };

        if in_ltv && self.mouse_mode {
            self.set_mouse_mode(false);
        }
        let mode_key = if in_ltv { "linuxtv" } else { "pcbox" };

        if is_learning_lock_active(&self.cfg.ir_learning_lock_path) {
            if val == 1 {
                self.record_event(sc_opt, &kname, mode_key, "", "learning_paused");
            }
            return;
        }
        if val == 1 && !self.in_standby.load(Ordering::SeqCst) {
            self.pulse_led_feedback();
        }
        self.overrides.maybe_reload(&self.cfg.ir_overrides_path);
        let ovr_act = (val == 1).then(|| sc_opt.and_then(|sc| self.overrides.resolve(sc, mode_key).map(str::to_string))).flatten();
        let def_act = (val == 1 && code != 0)
            .then(|| (if in_ltv { &self.actions.linuxtv } else { &self.actions.pcbox }).get(&kname).cloned())
            .flatten();
        let sem_act = ovr_act.or(def_act);

        if let Some(ref act) = sem_act {
            let disp = self.dispatch_semantic_action(act, in_ltv);
            if val == 1 {
                self.record_event(sc_opt, &kname, mode_key, act, &disp);
            }
            if !matches!(disp.as_str(), "ignored" | "noop" | "native_kodi" | "passthrough") {
                return;
            }
        }
        if matches!(code, KEY_POWER | KEY_SLEEP | KEY_WAKEUP) && val == 1 {
            self.handle_power_button();
            self.record_event(sc_opt, &kname, mode_key, "power:fallback", "power");
            return;
        }
        if val == 1 && sem_act.is_none() {
            self.record_event(sc_opt, &kname, mode_key, "", "unmapped_key");
        }
        if self.in_standby.load(Ordering::SeqCst) || in_ltv || code == 0 {
            return;
        }
        match code {
            KEY_VOLUP => { adjust_desktop_volume(&self.cfg.user, "up"); return; }
            KEY_VOLDOWN => { adjust_desktop_volume(&self.cfg.user, "down"); return; }
            KEY_MUTE if val == 1 => { adjust_desktop_volume(&self.cfg.user, "mute"); return; }
            _ => {}
        }
        if !self.mouse_mode {
            if let Some(nav_code) = crate::ir_mouse_core::pcbox_nav_key(code) {
                let _ = self.ensure_uinput().is_some_and(|m| m.tap_key(nav_code));
            }
            return;
        }
        let now_ms = self.now_ms();
        if self.mouse_physics.on_key(code, val, now_ms, self.cfg.mouse_step_px, has_release) {
            self.tick_mouse_physics();
            return;
        }
        if crate::ir_mouse_core::is_left_click_key(code) {
            if let Some(btn) = self.ok_hold.on_ok_event(val, now_ms, has_release, self.mouse_settings.ok_hold_right_click) {
                self.emit_mouse_click(btn, now_ms);
            }
            return;
        }
        if val == 1 && let Some(btn) = crate::ir_mouse_core::click_for_key(code) {
            self.emit_mouse_click(btn, now_ms);
            return;
        }
        if val != 0 && matches!(code, 402 | 403) {
            let wheel = if code == 402 { 1 } else { -1 };
            let _ = self.ensure_uinput().is_some_and(|m| m.scroll_rel(wheel));
        }
    }
}
