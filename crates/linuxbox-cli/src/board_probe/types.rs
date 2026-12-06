use std::path::PathBuf;

use clap::Subcommand;
use serde::{Deserialize, Serialize};

#[derive(Debug, Subcommand)]
pub enum BoardAction {
    /// Lists all supported board profiles in boards/*.toml
    List,
    /// Collects hardware info (DT, RAM, storage, ALSA, network, BT, safe GPIOs) via SSH
    Probe {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Ranks boards/*.toml profiles against the device hardware via SSH
    Match {
        #[arg(long)]
        host: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DevAction {
    /// Shows on-device Developer Mode status, `SoC`, and architecture via SSH
    Status {
        #[arg(long)]
        host: Option<String>,
    },
    /// Enables on-device Developer Mode (and optionally Kodi debug OSD / ADB TCP)
    Enable {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        kodi_osd: bool,
        #[arg(long)]
        adb: bool,
    },
    /// Disables on-device Developer Mode
    Disable {
        #[arg(long)]
        host: Option<String>,
    },
    /// Collects and prints the Multi-ARM JSON report from hw-probe on the device
    Probe {
        #[arg(long)]
        host: Option<String>,
    },
    /// Exports the active `RemoteSpec` TOML (including dynamic Kodi overrides) via SSH
    ExportRemote {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value = "custom-captured")]
        remote_id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct BoardSummary {
    pub id: String,
    pub soc: String,
    pub ram_mb: u32,
    pub storage: String,
    pub remote: String,
    pub led_count: usize,
    pub protected_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeLedPin {
    #[serde(default)]
    pub chip: String,
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub consumer: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeInspectJson {
    #[serde(default)]
    pub protected: Vec<ProbeLedPin>,
    #[serde(default)]
    pub free_unclaimed: Vec<serde_json::Value>,
    #[serde(default, alias = "known_led_candidates")]
    pub known_leds: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BoardProbeReport {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub compatible: Vec<String>,
    #[serde(default)]
    pub uname_arch: String,
    #[serde(default)]
    pub soc_family: String,
    #[serde(default)]
    pub soc: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub gpu_driver: String,
    #[serde(default)]
    pub vpu_driver: String,
    #[serde(default)]
    pub vpu_nodes: Vec<String>,
    #[serde(default)]
    pub wifi_hints: Vec<String>,
    #[serde(default)]
    pub mac_ouis: Vec<String>,
    #[serde(default)]
    pub rc_devices: Vec<serde_json::Value>,
    #[serde(default)]
    pub uart_console: String,
    #[serde(default)]
    pub uart_earlycon: String,
    #[serde(default)]
    pub dtb_guess: String,
    #[serde(default)]
    pub fallback_dtb: String,
    #[serde(default)]
    pub storage_kind: String,
    #[serde(default)]
    pub elogind_power_guard: bool,
    #[serde(default)]
    pub dev_mode: Option<serde_json::Value>,
    #[serde(default)]
    pub ram_mb: u32,
    #[serde(default)]
    pub blocks: Vec<String>,
    #[serde(default)]
    pub alsa_cards: Vec<String>,
    #[serde(default)]
    pub net_ifaces: Vec<String>,
    #[serde(default)]
    pub bt_adapters: Vec<String>,
    #[serde(default)]
    pub input_devices: Vec<String>,
    #[serde(default)]
    pub led_inspect: Option<ProbeInspectJson>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardMatch {
    pub id: String,
    pub score: u32,
    pub reasons: Vec<String>,
}
