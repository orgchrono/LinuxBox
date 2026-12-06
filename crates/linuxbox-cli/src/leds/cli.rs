use std::path::PathBuf;

use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum LedsAction {
    /// Shows current LED status on the box
    Status {
        #[arg(long)]
        host: Option<String>,
    },
    /// Inspects available GPIO pins with deterministic pinmux pruning
    Inspect {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Non-destructive electrical probe (HIGH/LOW -> Hi-Z -> read) to rank pins with real LED load
    ElectricalProbe {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        all_free: bool,
        #[arg(long)]
        json: bool,
    },
    /// Sets LED mode and intensity on the box
    Set {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value = "green_pure")]
        power_mode: String,
        #[arg(long, default_value_t = 100)]
        intensity: u8,
        #[arg(long, default_value = "activity")]
        net_mode: String,
    },
    /// Applies a named truth-table state from [[`led_states`]] (e.g. green, lime, orange, `red_weak`, off)
    State {
        #[arg(long)]
        host: Option<String>,
        name: String,
    },
    /// Applies a semantic LED role ([`led_semantics`]: booting, online, busy, warning, standby, shutdown, night)
    Semantic {
        #[arg(long)]
        host: Option<String>,
        role: String,
    },
    /// Applies or lists built-in LED behavior presets (standard, cinema, stealth, `night_dim`, diagnostic)
    Preset {
        #[arg(long)]
        host: Option<String>,
        name: Option<String>,
        #[arg(long)]
        list: bool,
    },
    /// Runs a visual cycle across [[`led_states`]] with debugfs readback
    TestCycle {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, default_value_t = 1.5)]
        delay: f32,
        #[arg(long, default_value = "all")]
        group: String,
    },
    /// Optical LED calibrator (Power/Net/All-Off + camera HTTP feedback)
    Calibrate {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        all_free: bool,
        #[arg(long)]
        binary: bool,
        #[arg(long, default_value = "all")]
        window: String,
        #[arg(long)]
        pins: Option<String>,
        #[arg(long)]
        camera: Option<String>,
        #[arg(long, default_value_t = 350)]
        settle_ms: u64,
        #[arg(long)]
        apply_board: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Imports calibration JSON into boards/<board>.toml
    Import {
        file: PathBuf,
        #[arg(long)]
        board: Option<String>,
    },
    /// Runs non-destructive GPIO electrical probe via ioctl (without /dev/mem)
    Probe {
        #[arg(long)]
        host: Option<String>,
    },
    /// Generates Device Tree Overlay (.dts and .dtbo when dtc is present) from board SSOT
    GenDts {
        #[arg(long)]
        out: Option<PathBuf>,
    },
}
