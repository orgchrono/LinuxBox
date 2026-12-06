use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

fn default_alsa_hdmi_device() -> String {
    crate::defaults::DEFAULTS.hardware.alsa_hdmi_device.clone()
}

fn default_audio_sample_rate() -> u32 {
    crate::defaults::DEFAULTS.hardware.audio_sample_rate
}

fn default_audio_channels() -> u8 {
    crate::defaults::DEFAULTS.hardware.audio_channels
}

/// Hardware audio sink defaults rendered into Kodi/ALSA runtime configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AudioSpec {
    #[serde(default = "default_alsa_hdmi_device")]
    pub alsa_hdmi_device: String,
    #[serde(default = "default_audio_sample_rate")]
    pub sample_rate: u32,
    #[serde(default = "default_audio_channels")]
    pub channels: u8,
}

impl Default for AudioSpec {
    fn default() -> Self {
        Self {
            alsa_hdmi_device: default_alsa_hdmi_device(),
            sample_rate: default_audio_sample_rate(),
            channels: default_audio_channels(),
        }
    }
}

fn default_kodi_hdmi_profile() -> String {
    crate::defaults::DEFAULTS.hardware.kodi_hdmi_profile.clone()
}

fn default_legacy_capture_max_pclk_khz() -> u32 {
    crate::defaults::DEFAULTS.hardware.legacy_capture_max_pclk_khz
}

fn default_boot_timeout_ds() -> u32 {
    crate::defaults::DEFAULTS.hardware.boot_timeout_ds
}

/// Display pipeline defaults (EDID profile selection, capture ceiling, bootloader menu timeout).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DisplaySpec {
    /// Target HDMI output profile for `LinuxTV` ("auto" | "1080p60" | "1080p30" | "720p60").
    #[serde(default = "default_kodi_hdmi_profile")]
    pub kodi_hdmi_profile: String,
    /// DTD pixel clock ceiling (kHz) used to identify legacy capture cards lacking 1080p60 DTDs.
    #[serde(default = "default_legacy_capture_max_pclk_khz")]
    pub legacy_capture_max_pclk_khz: u32,
    /// Extlinux menu timeout in deciseconds (10 = 1.0 s).
    #[serde(default = "default_boot_timeout_ds")]
    pub boot_timeout_ds: u32,
}

impl Default for DisplaySpec {
    fn default() -> Self {
        Self {
            kodi_hdmi_profile: default_kodi_hdmi_profile(),
            legacy_capture_max_pclk_khz: default_legacy_capture_max_pclk_khz(),
            boot_timeout_ds: default_boot_timeout_ds(),
        }
    }
}

fn default_cpu_governor() -> String {
    crate::defaults::DEFAULTS.hardware.cpu_governor.clone()
}

fn default_gpu_governor() -> String {
    crate::defaults::DEFAULTS.hardware.gpu_governor.clone()
}

fn default_gpu_polling_ms() -> u32 {
    crate::defaults::DEFAULTS.hardware.gpu_polling_ms
}

fn default_thermal_warn_high_c() -> u32 {
    crate::defaults::DEFAULTS.hardware.thermal_warn_high_c
}

fn default_thermal_warn_clear_c() -> u32 {
    crate::defaults::DEFAULTS.hardware.thermal_warn_clear_c
}

fn default_kodi_cache_mb() -> u32 {
    crate::defaults::DEFAULTS.hardware.kodi_cache_mb
}

/// Policy mode for hardware interrupt affinity distribution at boot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IrqBalanceMode {
    /// Automatically classify IRQs using topology-aware core mapping plus optional board rules.
    #[default]
    Auto,
    /// Apply only explicit `[[performance.irq_rules]]` declared on the board.
    Custom,
    /// Disable `LinuxBox` IRQ pinning (leave kernel/irqbalance defaults).
    Off,
}

impl IrqBalanceMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Custom => "custom",
            Self::Off => "off",
        }
    }
}

/// Optional board-specific IRQ match pattern mapped to a logical class or CPU list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct IrqAffinityRule {
    /// POSIX extended regex matched case-insensitively against `/proc/interrupts` lines.
    pub pattern: String,
    /// Target class (`net`, `storage`, `display`, `gpu_vpu`, `usb_dma`, `skip`, `big`, `little`, `last`) or CPU list (`1`, `2-3`, `1,3`).
    pub target: String,
}

/// CPU/GPU governor, thermal hysteresis, IRQ affinity, and streaming buffer defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PerformanceSpec {
    /// Preferred `CPUFreq` scaling governor (e.g. "schedutil" with "ondemand" fallback).
    #[serde(default = "default_cpu_governor")]
    pub cpu_governor: String,
    /// Preferred Mali devfreq governor (e.g. "`simple_ondemand`").
    #[serde(default = "default_gpu_governor")]
    pub gpu_governor: String,
    /// Devfreq polling interval in milliseconds (50 ms enables fast burst up to 500 MHz).
    #[serde(default = "default_gpu_polling_ms")]
    pub gpu_polling_ms: u32,
    /// `SoC` temperature threshold (Celsius) to trigger the warning LED state.
    #[serde(default = "default_thermal_warn_high_c")]
    pub thermal_warn_high_c: u32,
    /// Hysteresis temperature (Celsius) at or below which the thermal warning clears.
    #[serde(default = "default_thermal_warn_clear_c")]
    pub thermal_warn_clear_c: u32,
    /// Kodi read-ahead streaming cache budget in MiB.
    #[serde(default = "default_kodi_cache_mb")]
    pub kodi_cache_mb: u32,
    /// Boot-time IRQ affinity distribution strategy.
    #[serde(default)]
    pub irq_balance_mode: IrqBalanceMode,
    /// Optional ordered per-board IRQ routing overrides.
    #[serde(default)]
    pub irq_rules: Vec<IrqAffinityRule>,
}

impl Default for PerformanceSpec {
    fn default() -> Self {
        Self {
            cpu_governor: default_cpu_governor(),
            gpu_governor: default_gpu_governor(),
            gpu_polling_ms: default_gpu_polling_ms(),
            thermal_warn_high_c: default_thermal_warn_high_c(),
            thermal_warn_clear_c: default_thermal_warn_clear_c(),
            kodi_cache_mb: default_kodi_cache_mb(),
            irq_balance_mode: IrqBalanceMode::default(),
            irq_rules: Vec::new(),
        }
    }
}

fn default_flash_protocol() -> String {
    "generic".to_string()
}

const fn default_flash_true() -> bool {
    true
}

const fn default_flash_backup_lba_count() -> u64 {
    8192
}

fn default_flash_write_lba() -> String {
    "0x0".to_string()
}

/// Declarative flashing and low-level bootloader recovery contract for a board.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FlashSpec {
    /// Flashing transport protocol (`"rockusb"`, `"aml-usb"`, `"fel"`, `"generic"`).
    #[serde(default = "default_flash_protocol")]
    pub protocol: String,
    /// USB VID:PID exposed in Loader/Maskrom recovery (e.g. `"2207:320b"`).
    #[serde(default)]
    pub usb_vid_pid: String,
    /// Whether Level 1 soft Loader mode (`reboot loader` / USB gadget) is supported.
    #[serde(default = "default_flash_true")]
    pub supports_loader_mode: bool,
    /// Whether Level 2 hardware `BootROM` / Maskrom mode (`db <miniloader>`) is supported.
    #[serde(default)]
    pub supports_maskrom_mode: bool,
    /// Number of 512-byte sectors backed up before destructive eMMC writes (`8192` = 4 MiB).
    #[serde(default = "default_flash_backup_lba_count")]
    pub backup_lba_count: u64,
    /// Target LBA offset written during full-image flash (hex or decimal).
    #[serde(default = "default_flash_write_lba")]
    pub write_lba: String,
    /// Hardware instructions to enter Level 1 Loader mode.
    #[serde(default)]
    pub loader_hint: String,
    /// Hardware instructions to enter Level 2 Maskrom / `BootROM` mode.
    #[serde(default)]
    pub maskrom_hint: String,
}

impl Default for FlashSpec {
    fn default() -> Self {
        Self {
            protocol: default_flash_protocol(),
            usb_vid_pid: String::new(),
            supports_loader_mode: default_flash_true(),
            supports_maskrom_mode: false,
            backup_lba_count: default_flash_backup_lba_count(),
            write_lba: default_flash_write_lba(),
            loader_hint: String::new(),
            maskrom_hint: String::new(),
        }
    }
}
