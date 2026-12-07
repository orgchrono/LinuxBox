//! `RuntimeConfig` & SSOT environment/constants loader for `linuxbox-daemon`.

use std::collections::BTreeMap;

use serde_json::Value;

pub use crate::common_env::{detect_board_soc, is_rk322x_soc, load_json_file, parse_env_file};
use crate::common_env::{env_get, parse_network_cfg};
pub use crate::common_soc_core::{
    json_i64, json_str, json_u64, normalize_lang, parse_int_auto, parse_scancode_csv,
};

pub const DEFAULT_SARADC_THRESHOLD: i32 = 120;
pub const DEFAULT_MASKROM_HOLD_SEC: f64 = 5.0;
pub const DEFAULT_THERMAL_HIGH_C: i32 = 92;
pub const DEFAULT_THERMAL_CLEAR_C: i32 = 85;

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn parse_cli_opts<T>(res: Result<T, String>) -> Result<T, ()> {
    res.map_err(|e| eprintln!("ERR: {e}"))
}

#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    pub constants: Value,
    pub i18n: Value,
    pub user: String,
    pub board_soc: String,
    pub locale: String,
    pub web_hub_port: u16,
    pub kodi_rpc_host: String,
    pub kodi_rpc_port: u16,
    pub kodi_rpc_timeout_ms: u64,
    pub adb_tcp_port: u16,
    pub input_udp_port: u16,
    pub vnc_port: u16,
    #[allow(dead_code)]
    pub kodi_eventserver_port: u16,
    pub power_state_file: String,
    pub session_mode_file: String,
    pub standby_hold_file: String,
    pub input_token_file: String,
    #[allow(dead_code)]
    pub cast_state_file: String,
    pub ir_keymap_path: String,
    pub ir_actions_path: String,
    pub ir_overrides_path: String,
    pub ir_mouse_path: String,
    pub ir_last_events_path: String,
    pub ir_learning_lock_path: String,
    pub kodi_action_file: String,
    pub dev_mode_file: String,
    pub led_ctl_bin: String,
    #[allow(dead_code)]
    pub hw_probe_bin: String,
    pub mode_switch_bin: String,
    #[allow(dead_code)]
    pub settings_gui_bin: String,
    #[allow(dead_code)]
    pub app_menu_bin: String,
    pub open_url_bin: String,
    pub power_scancodes: Vec<u64>,
    pub mode_toggle_scancodes: Vec<u64>,
    pub ir_power_action: String,
    pub triple_tap_window_ms: u64,
    pub min_tap_gap_ms: u64,
    pub action_debounce_ms: u64,
    pub mode_switch_debounce_ms: u64,
    pub mouse_step_px: i32,
    pub saradc_threshold: i32,
    pub maskrom_hold_sec: f64,
    pub allow_destructive_maskrom: bool,
    pub thermal_warn_high_mc: i32,
    pub thermal_warn_clear_mc: i32,
}

struct ParsedIrHwConfig {
    power_scancodes: Vec<u64>,
    mode_toggle_scancodes: Vec<u64>,
    ir_power_action: String,
    triple_tap_window_ms: u64,
    min_tap_gap_ms: u64,
    action_debounce_ms: u64,
    mode_switch_debounce_ms: u64,
    mouse_step_px: i32,
    saradc_threshold: i32,
    maskrom_hold_sec: f64,
    allow_destructive_maskrom: bool,
    high_c: i32,
    clear_c: i32,
}

fn parse_ir_hw_cfg(env_map: &BTreeMap<String, String>, ir: &Value, hw: &Value) -> ParsedIrHwConfig {
    let power_raw = env_get(env_map, "LINUXBOX_POWER_SCANCODES", "BTV_POWER_SCANCODES")
        .unwrap_or_else(|| "0x140,0x145,0x40,0x00ff40,0xfe0140,0xfb0408,0x40404d".into());
    let mode_raw = env_get(env_map, "LINUXBOX_MODE_TOGGLE_SCANCODES", "BTV_MODE_TOGGLE_SCANCODES")
        .unwrap_or_default();

    let ir_power_action = env_get(env_map, "LINUXBOX_IR_POWER_ACTION", "BTV_IR_POWER_ACTION")
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "standby_3tap_poweroff" | "standby_toggle" | "poweroff"))
        .unwrap_or_else(|| "standby_3tap_poweroff".into());

    let def_win_ms = json_u64(ir, "triple_tap_window_ms", 3000);
    let triple_tap_window_ms = env_get(
        env_map,
        "LINUXBOX_POWER_TRIPLE_TAP_WINDOW_MS",
        "BTV_POWER_TRIPLE_TAP_WINDOW_MS",
    )
    .and_then(|v| v.parse::<u64>().ok())
    .unwrap_or(def_win_ms)
    .clamp(500, 10_000);

    let min_tap_gap_ms = json_u64(ir, "min_tap_gap_ms", 220).max(50);
    let action_debounce_ms = json_u64(ir, "action_debounce_ms", 350).max(50);
    let mode_switch_debounce_ms = json_u64(ir, "mode_switch_debounce_ms", 2000).max(200);
    let mouse_step_px = i32::try_from(json_u64(ir, "mouse_step_px", 18).clamp(2, 120)).unwrap_or(18);

    let def_saradc = i32::try_from(json_i64(hw, "saradc_threshold", i64::from(DEFAULT_SARADC_THRESHOLD)))
        .unwrap_or(DEFAULT_SARADC_THRESHOLD);
    let saradc_threshold = env_get(env_map, "LINUXBOX_SARADC_THRESHOLD", "BTV_SARADC_THRESHOLD")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(def_saradc);

    let def_hold = hw
        .get("maskrom_hold_sec")
        .and_then(Value::as_f64)
        .unwrap_or(DEFAULT_MASKROM_HOLD_SEC);
    let maskrom_hold_sec = env_get(env_map, "LINUXBOX_MASKROM_HOLD_SEC", "BTV_MASKROM_HOLD_SEC")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(def_hold)
        .max(3.0);

    let allow_destructive_maskrom = env_get(
        env_map,
        "LINUXBOX_ALLOW_DESTRUCTIVE_MASKROM",
        "BTV_ALLOW_DESTRUCTIVE_MASKROM",
    )
    .is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"));

    let def_high_c = i32::try_from(json_i64(hw, "thermal_warn_high_c", i64::from(DEFAULT_THERMAL_HIGH_C)))
        .unwrap_or(DEFAULT_THERMAL_HIGH_C);
    let def_clear_c = i32::try_from(json_i64(hw, "thermal_warn_clear_c", i64::from(DEFAULT_THERMAL_CLEAR_C)))
        .unwrap_or(DEFAULT_THERMAL_CLEAR_C);
    let high_c = env_get(env_map, "LINUXBOX_THERMAL_WARN_HIGH_C", "BTV_THERMAL_WARN_HIGH_C")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(def_high_c)
        .clamp(60, 105);
    let clear_c = env_get(env_map, "LINUXBOX_THERMAL_WARN_CLEAR_C", "BTV_THERMAL_WARN_CLEAR_C")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(def_clear_c)
        .clamp(50, high_c - 2);

    ParsedIrHwConfig {
        power_scancodes: parse_scancode_csv(&power_raw),
        mode_toggle_scancodes: parse_scancode_csv(&mode_raw),
        ir_power_action,
        triple_tap_window_ms,
        min_tap_gap_ms,
        action_debounce_ms,
        mode_switch_debounce_ms,
        mouse_step_px,
        saradc_threshold,
        maskrom_hold_sec,
        allow_destructive_maskrom,
        high_c,
        clear_c,
    }
}

impl RuntimeConfig {
    pub fn load() -> Self {
        let constants = load_json_file("/etc/linuxbox/constants.json");
        let i18n = load_json_file("/etc/linuxbox/i18n.json");

        let paths = constants.get("paths").unwrap_or(&Value::Null);
        let defs = constants.get("defaults").unwrap_or(&Value::Null);
        let net = constants.get("network").unwrap_or(&Value::Null);
        let ir = constants.get("ir").unwrap_or(&Value::Null);
        let hw = constants.get("hardware").unwrap_or(&Value::Null);

        let runtime_env_path = json_str(paths, "runtime_env", "/etc/linuxbox/runtime.env");
        let mut env_map = parse_env_file(&runtime_env_path);
        if env_map.is_empty() && runtime_env_path == "/etc/linuxbox/runtime.env" {
            env_map = parse_env_file("/etc/btv/runtime.env");
        }

        let user = env_get(&env_map, "LINUXBOX_USER", "BTV_USER")
            .unwrap_or_else(|| json_str(defs, "user", "box"));
        let board_soc = env_get(&env_map, "LINUXBOX_BOARD_SOC", "BTV_BOARD_SOC")
            .unwrap_or_else(|| detect_board_soc(None));
        let locale = env_get(&env_map, "LINUXBOX_LOCALE", "BTV_LOCALE")
            .unwrap_or_else(|| json_str(defs, "locale", "en_US.UTF-8"));

        let net_cfg = parse_network_cfg(&env_map, net, ir);

        let rc_dir = json_str(paths, "rc_keymaps_dir", "/etc/rc_keymaps");
        let km_fallback = json_str(defs, "keymap_file_fallback", "linuxbox_remote.toml");
        let ir_keymap_path = env_get(&env_map, "LINUXBOX_IR_KEYMAP", "BTV_IR_KEYMAP")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{}/{}", rc_dir.trim_end_matches('/'), km_fallback));

        let ir_actions_path = env_get(&env_map, "LINUXBOX_IR_ACTIONS_FILE", "BTV_IR_ACTIONS_FILE")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| json_str(paths, "ir_actions_json", "/etc/linuxbox/ir-actions.json"));

        let ir_hw = parse_ir_hw_cfg(&env_map, ir, hw);

        Self {
            user,
            board_soc,
            locale,
            web_hub_port: net_cfg.web_hub_port,
            kodi_rpc_host: net_cfg.kodi_rpc_host,
            kodi_rpc_port: net_cfg.kodi_rpc_port,
            kodi_rpc_timeout_ms: net_cfg.kodi_rpc_timeout_ms,
            adb_tcp_port: net_cfg.adb_tcp_port,
            input_udp_port: net_cfg.input_udp_port,
            vnc_port: net_cfg.vnc_port,
            kodi_eventserver_port: net_cfg.kodi_eventserver_port,
            power_state_file: json_str(paths, "power_state_file", "/run/linuxbox_power_state"),
            session_mode_file: json_str(paths, "session_mode_file", "/run/linuxbox-session-mode"),
            standby_hold_file: json_str(paths, "standby_hold_file", "/run/linuxbox_standby_hold"),
            input_token_file: json_str(paths, "input_token_file", "/run/linuxbox-input-bridge.token"),
            cast_state_file: json_str(paths, "cast_state_file", "/run/linuxbox-cast-state.json"),
            ir_keymap_path,
            ir_actions_path,
            ir_overrides_path: json_str(paths, "ir_overrides_file", "/etc/linuxbox/ir-overrides.json"),
            ir_mouse_path: json_str(paths, "ir_mouse_file", "/etc/linuxbox/ir-mouse.json"),
            ir_last_events_path: json_str(paths, "ir_last_events_file", "/run/linuxbox-ir-last.json"),
            ir_learning_lock_path: json_str(paths, "ir_learning_lock_file", "/run/linuxbox-ir-learning.lock"),
            kodi_action_file: json_str(paths, "kodi_action_file", "/tmp/linuxbox-kodi-ipc/action.json"),
            dev_mode_file: json_str(paths, "dev_mode_file", "/etc/linuxbox/dev-mode.json"),
            led_ctl_bin: json_str(paths, "led_ctl_bin", "/usr/local/bin/led-ctl"),
            hw_probe_bin: json_str(paths, "hw_probe_bin", "/usr/local/bin/hw-probe"),
            mode_switch_bin: json_str(paths, "mode_switch_bin", "/usr/local/bin/mode-switch"),
            settings_gui_bin: json_str(paths, "settings_gui_bin", "/usr/local/bin/settings-gui"),
            app_menu_bin: json_str(paths, "app_menu_bin", "/usr/local/bin/app-menu"),
            open_url_bin: json_str(paths, "open_url_bin", "/usr/local/bin/open-url"),
            constants,
            i18n,
            power_scancodes: ir_hw.power_scancodes,
            mode_toggle_scancodes: ir_hw.mode_toggle_scancodes,
            ir_power_action: ir_hw.ir_power_action,
            triple_tap_window_ms: ir_hw.triple_tap_window_ms,
            min_tap_gap_ms: ir_hw.min_tap_gap_ms,
            action_debounce_ms: ir_hw.action_debounce_ms,
            mode_switch_debounce_ms: ir_hw.mode_switch_debounce_ms,
            mouse_step_px: ir_hw.mouse_step_px,
            saradc_threshold: ir_hw.saradc_threshold,
            maskrom_hold_sec: ir_hw.maskrom_hold_sec,
            allow_destructive_maskrom: ir_hw.allow_destructive_maskrom,
            thermal_warn_high_mc: ir_hw.high_c * 1000,
            thermal_warn_clear_mc: ir_hw.clear_c * 1000,
        }
    }

    pub fn i18n_ir(&self, key: &str, default_text: &str) -> String {
        self.i18n_msg("ir", key, default_text)
    }

    /// Resolves the active UI locale tag (`en-US`, `pt-BR`, `es-ES`).
    pub fn locale_tag(&self) -> &'static str {
        let lang_env = std::env::var("LINUXBOX_LANG").ok();
        let def_lang = self
            .constants
            .get("defaults")
            .and_then(|d| d.get("lang"))
            .and_then(Value::as_str);
        lang_env
            .as_deref()
            .and_then(normalize_lang)
            .or_else(|| normalize_lang(&self.locale))
            .or_else(|| def_lang.and_then(normalize_lang))
            .unwrap_or("en-US")
    }

    /// Merges `en-US` fallback keys with the active locale overrides for one i18n section.
    pub fn i18n_section(&self, section: &str) -> Value {
        let msgs = self.i18n.get("messages").unwrap_or(&Value::Null);
        let mut merged = serde_json::Map::new();
        for lang in ["en-US", self.locale_tag()] {
            if let Some(obj) = msgs.get(lang).and_then(|l| l.get(section)).and_then(Value::as_object) {
                for (k, v) in obj {
                    if let Some(s) = v.as_str()
                        && !s.is_empty()
                    {
                        merged.insert(k.clone(), Value::String(s.to_string()));
                    }
                }
            }
        }
        Value::Object(merged)
    }

    /// Looks up `messages.<locale>.<section>.<key>` in `/etc/linuxbox/i18n.json` with `en-US` fallback.
    pub fn i18n_msg(&self, section: &str, key: &str, default_text: &str) -> String {
        let tag = self.locale_tag();
        let msgs = self.i18n.get("messages").unwrap_or(&Value::Null);
        msgs.get(tag)
            .and_then(|l| l.get(section))
            .and_then(|s| s.get(key))
            .and_then(Value::as_str)
            .or_else(|| {
                msgs.get("en-US")
                    .and_then(|l| l.get(section))
                    .and_then(|s| s.get(key))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(if default_text.is_empty() { key } else { default_text })
            .to_string()
    }
}
