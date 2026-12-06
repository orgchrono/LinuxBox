pub mod led_modes;
pub mod leds;
pub mod sources;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::board::XorgDriver;

pub use led_modes::{LedEffect, LedEffectSpeed, NetLedMode, PowerLedMode};
pub use leds::{LedBehaviorPreset, LedSemanticsOverride, LedUserConfig};
pub use sources::{
    AlpineSource, ImageSource, ImagesManifest, KodiRepoSource, KodiSource, NuraSource,
    RkbinSource, RootfsLayers, RootfsSource, SourcesManifest,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UserConfig {
    #[serde(default = "default_edition")]
    pub edition: String,
    pub board: String,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub profiles: Vec<String>,
    pub device: DeviceConfig,
    #[serde(default)]
    pub leds: LedUserConfig,
    #[serde(default)]
    pub power: PowerUserConfig,
    #[serde(default)]
    pub desktop: DesktopConfig,
    #[serde(default)]
    pub memory: MemoryOverride,
}

fn default_edition() -> String {
    crate::defaults::DEFAULTS.defaults.edition.clone()
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DeviceConfig {
    pub hostname: String,
    #[serde(default)]
    pub mdns_hostname: String,
    pub user: String,
    #[serde(default = "default_ssh_port")]
    pub ssh_port: u16,
    #[serde(default)]
    pub ssh_password: String,
    #[serde(default)]
    pub ssh_pubkey_path: String,
    #[serde(default = "default_usb_ip")]
    pub usb_gadget_ip: String,
}

fn default_ssh_port() -> u16 {
    crate::defaults::DEFAULTS.network.ssh_port
}

fn default_usb_ip() -> String {
    crate::defaults::DEFAULTS.defaults.usb_gadget_ip.clone()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IrPowerAction {
    #[default]
    #[serde(rename = "standby_3tap_poweroff")]
    Standby3tapPoweroff,
    StandbyToggle,
    Poweroff,
}

impl IrPowerAction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standby3tapPoweroff => "standby_3tap_poweroff",
            Self::StandbyToggle => "standby_toggle",
            Self::Poweroff => "poweroff",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PowerUserConfig {
    /// Action when pressing Power on the IR remote (`standby_3tap_poweroff`, `standby_toggle`, poweroff).
    #[serde(default)]
    pub button_action: IrPowerAction,
    /// Window in ms between consecutive Power taps to confirm shutdown on 3 taps.
    #[serde(default = "default_triple_tap_window_ms")]
    pub triple_tap_window_ms: u32,
}

impl Default for PowerUserConfig {
    fn default() -> Self {
        Self {
            button_action: IrPowerAction::Standby3tapPoweroff,
            triple_tap_window_ms: default_triple_tap_window_ms(),
        }
    }
}

fn default_triple_tap_window_ms() -> u32 {
    crate::defaults::DEFAULTS.ir.triple_tap_window_ms
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AudioOutput {
    #[default]
    Hdmi,
    Analog,
    Spdif,
}

impl AudioOutput {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hdmi => "hdmi",
            Self::Analog => "analog",
            Self::Spdif => "spdif",
        }
    }

    #[must_use]
    pub fn alsa_card(self) -> &'static str {
        match self {
            Self::Hdmi => "HDMI",
            Self::Analog => "analog",
            Self::Spdif => "SPDIF",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DesktopConfig {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_browser")]
    pub browser: String,
    #[serde(default)]
    pub xorg_driver: Option<XorgDriver>,
    #[serde(default)]
    pub audio_output: AudioOutput,
    #[serde(default = "default_web_hub_port")]
    pub web_hub_port: u16,
    #[serde(default = "default_keymap_console")]
    pub keymap_console: String,
    #[serde(default = "default_keymap_x11")]
    pub keymap_x11: String,
    #[serde(default = "default_locale")]
    pub locale: String,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            browser: default_browser(),
            xorg_driver: None,
            audio_output: AudioOutput::default(),
            web_hub_port: default_web_hub_port(),
            keymap_console: default_keymap_console(),
            keymap_x11: default_keymap_x11(),
            locale: default_locale(),
        }
    }
}

fn default_theme() -> String {
    crate::defaults::DEFAULTS.defaults.theme.clone()
}

fn default_browser() -> String {
    crate::defaults::DEFAULTS.defaults.browser.clone()
}

fn default_web_hub_port() -> u16 {
    crate::defaults::DEFAULTS.network.web_hub_port
}

fn default_keymap_console() -> String {
    crate::defaults::DEFAULTS.defaults.keymap_console.clone()
}

fn default_keymap_x11() -> String {
    crate::defaults::DEFAULTS.defaults.keymap_x11.clone()
}

fn default_locale() -> String {
    crate::defaults::DEFAULTS.defaults.locale.clone()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct MemoryOverride {
    pub zram_mb: Option<u32>,
    pub zram_algo: Option<String>,
    pub swappiness: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuntimeState {
    #[serde(default)]
    pub last_discovered_ip: String,
    #[serde(default)]
    pub last_discovered_mac: String,
    #[serde(default)]
    pub last_ota_at: String,
    #[serde(default)]
    pub last_board: String,
    #[serde(default)]
    pub last_manifest_sha256: String,
    #[serde(default)]
    pub last_test_passed: usize,
    #[serde(default)]
    pub last_test_failed: usize,
    #[serde(default)]
    pub last_test_at: String,
}
