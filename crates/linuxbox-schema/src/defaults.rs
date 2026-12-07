use std::collections::BTreeMap;
use std::sync::LazyLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::SchemaError;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefaultsValuesSpec {
    pub board: String,
    pub edition: String,
    pub remote: String,
    pub user: String,
    pub hostname: String,
    pub mdns_hostname: String,
    pub usb_gadget_ip: String,
    pub locale: String,
    pub lang: String,
    pub profiles: Vec<String>,
    pub keymap_console: String,
    pub keymap_x11: String,
    pub theme: String,
    pub browser: String,
    pub keymap_file_fallback: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NetworkDefaultsSpec {
    pub web_hub_port: u16,
    pub kodi_jsonrpc_port: u16,
    pub slyguy_proxy_port: u16,
    pub obs_websocket_port: u16,
    pub ssh_port: u16,
    pub adb_tcp_port: u16,
    pub kodi_jsonrpc_host: String,
    pub ssh_default_password: String,
    pub ssh_connect_timeout_sec: u64,
    pub input_udp_port: u16,
    pub vnc_port: u16,
    pub kodi_eventserver_port: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PathsDefaultsSpec {
    pub etc_dir: String,
    pub runtime_env: String,
    pub constants_json: String,
    pub i18n_json: String,
    pub ir_actions_json: String,
    pub leds_conf: String,
    pub sources_json: String,
    pub edition_json: String,
    pub remote_json: String,
    pub profiles_json: String,
    pub manifest_json: String,
    pub default_mode_file: String,
    pub xinitrc_file: String,
    pub rc_keymaps_dir: String,
    pub backup_dir: String,
    pub bootloader_backup_name: String,
    pub power_state_file: String,
    pub session_mode_file: String,
    pub standby_hold_file: String,
    pub input_token_file: String,
    pub cast_state_file: String,
    pub ir_last_events_file: String,
    pub ir_overrides_file: String,
    pub ir_mouse_file: String,
    pub ir_learning_lock_file: String,
    pub dev_mode_file: String,
    pub kodi_ipc_dir: String,
    pub kodi_action_file: String,
    pub kodi_active_qr_file: String,
    pub kodi_autofill_file: String,
    pub ffmpeg_vpu_dir: String,
    pub wvcompat_so: String,
    pub led_ctl_bin: String,
    pub hw_probe_bin: String,
    pub ir_daemon_bin: String,
    pub irq_policy_conf: String,
    pub irq_balance_bin: String,
    pub mode_switch_bin: String,
    pub account_hub_bin: String,
    pub web_hub_bin: String,
    pub settings_gui_bin: String,
    pub app_menu_bin: String,
    pub open_url_bin: String,
    pub kodi_db_bin: String,
    pub daemon_bin: String,
    pub display_json: String,
    pub perf_hud_flag: String,
    pub perf_hud_json: String,
    pub perf_hud_mode: String,
    pub perf_hud_pid: String,
    pub state_relpath: String,
    pub stage_relpath: String,
    pub out_relpath: String,
    pub cache_relpath: String,
    pub logs_relpath: String,
    pub backups_relpath: String,
    pub reports_relpath: String,
    pub config_filename: String,
    pub example_config_filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IrDefaultsSpec {
    pub protocol: String,
    pub variant: String,
    pub min_tap_gap_ms: u32,
    pub triple_tap_window_ms: u32,
    pub action_debounce_ms: u32,
    pub mode_switch_debounce_ms: u32,
    pub mouse_step_px: u32,
    pub kodi_ipc_poll_ms: u32,
    pub kodi_jsonrpc_timeout_ms: u32,
    pub capture_default_sec: u64,
    pub learn_timeout_sec: u64,
    #[serde(default)]
    pub default_linuxtv_actions: BTreeMap<String, String>,
    #[serde(default)]
    pub default_pcbox_actions: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LedEffectKind {
    Interpolate,
    StaticWindows,
    CandleFlicker,
    StepCycle,
}

impl LedEffectKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interpolate => "interpolate",
            Self::StaticWindows => "static_windows",
            Self::CandleFlicker => "candle_flicker",
            Self::StepCycle => "step_cycle",
        }
    }
}

fn default_effect_rate() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedEffectSpec {
    pub kind: LedEffectKind,
    #[serde(default)]
    pub colors: Vec<String>,
    #[serde(default)]
    pub single_channel_colors: Vec<String>,
    #[serde(default)]
    pub window_colors: BTreeMap<String, String>,
    #[serde(default = "default_effect_rate")]
    pub rate: f64,
    #[serde(default)]
    pub window_phase_offset: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LedsDefaultsSpec {
    pub pwm_hz: u32,
    pub gamma: f64,
    pub intensity_default_pct: u8,
    pub intensity_min_pct: u8,
    pub intensity_max_pct: u8,
    pub night_dim_standby_pct: u8,
    pub default_trigger: String,
    #[serde(default)]
    pub effects: BTreeMap<String, LedEffectSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HardwareDefaultsSpec {
    pub cma_mb: u32,
    pub kodi_cache_mb: u32,
    pub zram_mb: u32,
    pub zram_algo: String,
    pub swappiness: u32,
    pub audio_sample_rate: u32,
    pub audio_channels: u8,
    pub alsa_hdmi_device: String,
    pub kodi_hdmi_profile: String,
    pub legacy_capture_max_pclk_khz: u32,
    pub boot_timeout_ds: u32,
    pub cpu_governor: String,
    pub gpu_governor: String,
    pub gpu_polling_ms: u32,
    pub thermal_warn_high_c: u32,
    pub thermal_warn_clear_c: u32,
    pub saradc_threshold: u32,
    pub maskrom_hold_sec: u32,
    pub uboot_fit_header_bytes: usize,
    pub uboot_fdt_max_bytes: usize,
    pub emmc_backup_mib: u32,
    pub irq_balance_mode: String,
    pub irq_pattern_net: String,
    pub irq_pattern_storage: String,
    pub irq_pattern_display: String,
    pub irq_pattern_gpu_vpu: String,
    pub irq_pattern_usb_dma: String,
    pub irq_pattern_skip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StreamingPlatformSpec {
    pub id: String,
    pub name: String,
    pub addon_id: String,
    pub auth_kind: String,
    pub category: String,
    pub accent_hex: String,
    pub login_builtin: String,
    pub open_builtin: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub favorite_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocPinSpec {
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocPinRef {
    pub chip: String,
    pub line: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SocProfileSpec {
    pub family: String,
    pub compatible_hints: Vec<String>,
    pub default_cpu_governor: String,
    pub default_gpu_governor: String,
    pub default_gpu_polling_ms: u32,
    pub default_cma_mb: u32,
    pub max_gpio_chips: u32,
    pub max_gpio_lines_per_chip: u32,
    #[serde(default)]
    pub default_kernel_modules: Vec<String>,
    #[serde(default)]
    pub default_ir_modules: Vec<String>,
    #[serde(default)]
    pub critical_bus_pins: Vec<SocPinSpec>,
    #[serde(default)]
    pub probe_blocked_pins: Vec<SocPinSpec>,
    #[serde(default)]
    pub known_led_candidates: Vec<SocPinRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefaultsSpec {
    pub defaults: DefaultsValuesSpec,
    pub network: NetworkDefaultsSpec,
    pub paths: PathsDefaultsSpec,
    pub ir: IrDefaultsSpec,
    pub leds: LedsDefaultsSpec,
    pub hardware: HardwareDefaultsSpec,
    #[serde(default)]
    pub streaming_platforms: Vec<StreamingPlatformSpec>,
    #[serde(default)]
    pub soc_profiles: Vec<SocProfileSpec>,
}

impl DefaultsSpec {
    /// Serializes canonical SSOT constants to pretty JSON for `/etc/linuxbox/constants.json`.
    ///
    /// # Errors
    /// Returns an error if `serde_json` fails to serialize `DefaultsSpec`.
    pub fn to_constants_json(&self) -> Result<String, SchemaError> {
        Ok(serde_json::to_string_pretty(self)? + "\n")
    }

    /// Finds the declarative `SoC` profile matching a chip/board `soc` identifier.
    #[must_use]
    pub fn find_soc_profile(&self, soc: &str) -> Option<&SocProfileSpec> {
        let low = soc.trim().to_ascii_lowercase();
        if low.is_empty() {
            return None;
        }
        self.soc_profiles.iter().find(|prof| {
            prof.family.eq_ignore_ascii_case(&low)
                || prof
                    .compatible_hints
                    .iter()
                    .any(|hint| low.contains(&hint.to_ascii_lowercase()))
        })
    }

    /// Returns `(max_gpio_chips, max_gpio_lines_per_chip)` from SSOT `[[soc_profiles]]`.
    #[must_use]
    pub fn gpio_limits_for_soc(&self, soc: &str) -> (u32, u32) {
        self.find_soc_profile(soc)
            .map_or((8, 256), |prof| (prof.max_gpio_chips.max(1), prof.max_gpio_lines_per_chip.max(1)))
    }

    /// Returns `true` when `soc` maps to the `rk322x` SSOT family.
    #[must_use]
    pub fn is_rk322x_family(&self, soc: &str) -> bool {
        self.find_soc_profile(soc)
            .is_some_and(|prof| prof.family == "rk322x")
    }

    /// Looks up a declarative streaming platform entry by ID.
    #[must_use]
    pub fn find_streaming_platform(&self, id: &str) -> Option<&StreamingPlatformSpec> {
        self.streaming_platforms.iter().find(|p| p.id == id)
    }
}

pub static DEFAULTS: LazyLock<DefaultsSpec> = LazyLock::new(|| {
    let raw = include_str!("../../../catalog/defaults.toml");
    toml::from_str(raw).expect("valid catalog/defaults.toml")
});
