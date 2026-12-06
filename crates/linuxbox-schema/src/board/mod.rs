pub mod hardware;
pub mod leds;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use hardware::{
    AudioSpec, DisplaySpec, FlashSpec, IrqAffinityRule, IrqBalanceMode, PerformanceSpec,
};
pub use leds::{
    LedGroup, LedPinDrive, LedRole, LedSemanticsSpec, LedSpec, LedStatePreset, PinDriveState,
};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BoardSpec {
    pub id: String,
    pub name: String,
    pub soc: String,
    pub arch: String,
    pub ram_mb: u32,
    #[serde(default)]
    pub mac_oui: Vec<String>,
    #[serde(default)]
    pub dtb_hints: Vec<String>,
    #[serde(default)]
    pub led_profile_name: String,
    pub storage: StorageSpec,
    pub boot: BootSpec,
    pub wifi: WifiSpec,
    pub memory: BoardMemoryDefaults,
    pub buttons: ButtonSpec,
    pub ir: IrSpec,
    #[serde(default)]
    pub protected_gpios: Vec<GpioPin>,
    #[serde(default)]
    pub leds: Vec<LedSpec>,
    #[serde(default)]
    pub led_states: Vec<LedStatePreset>,
    #[serde(default)]
    pub led_semantics: LedSemanticsSpec,
    #[serde(default)]
    pub audio: AudioSpec,
    #[serde(default)]
    pub display: DisplaySpec,
    #[serde(default)]
    pub performance: PerformanceSpec,
    #[serde(default)]
    pub flash: FlashSpec,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StorageSpec {
    pub kind: String,
    pub overlay: String,
    pub sector_bytes: u32,
    pub lba_idbloader: u64,
    pub lba_uboot_fit: u64,
    pub lba_trust: u64,
    pub lba_boot_part: u64,
}

fn default_cma_mb() -> u32 {
    crate::defaults::DEFAULTS.hardware.cma_mb
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BootSpec {
    pub dtb: String,
    pub fallback_dtb: String,
    pub boot_mode: String,
    pub hdmi_mode: String,
    #[serde(default = "default_cma_mb")]
    pub cma_mb: u32,
    pub xorg_driver: XorgDriver,
    pub uart_earlycon: String,
    pub uart_console: String,
    #[serde(default)]
    pub kernel_modules: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum XorgDriver {
    Fbdev,
    Modesetting,
}

impl XorgDriver {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fbdev => "fbdev",
            Self::Modesetting => "modesetting",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WifiSpec {
    pub chip: String,
    #[serde(default)]
    pub blacklist_modules: Vec<String>,
    #[serde(default)]
    pub blacklist_cpufreq: bool,
    #[serde(default)]
    pub sdio_max_freq_hz: Option<u32>,
    #[serde(default)]
    pub sdio_disable_highspeed: bool,
    #[serde(default)]
    pub sdio_bus_width: Option<u8>,
    #[serde(default)]
    pub sdio_pwrseq_delay_ms: Option<u32>,
    #[serde(default)]
    pub sdio_disable_irq: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BoardMemoryDefaults {
    pub default_zram_mb: u32,
    pub zram_algo: String,
    pub swappiness: u32,
    #[serde(default = "default_true")]
    pub disable_emmc_swap: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ButtonSpec {
    pub enabled: bool,
    pub saradc_threshold: u32,
    pub short_press_action: String,
    pub long_press_action: String,
    pub maskrom_hold_sec: u32,
    #[serde(default)]
    pub allow_destructive_maskrom: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IrSpec {
    #[serde(default)]
    pub remote: Option<String>,
    pub keymap: String,
    pub protocol: String,
    #[serde(default)]
    pub power_scancodes: Vec<u32>,
    #[serde(default)]
    pub driver_modules: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct GpioPin {
    pub chip: String,
    pub line: u32,
    #[serde(default)]
    pub reason: String,
}
