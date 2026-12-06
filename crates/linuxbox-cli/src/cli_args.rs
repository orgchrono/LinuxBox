//! Clap CLI argument structures for `linuxbox`.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use linuxbox_cli::board_probe::{BoardAction, DevAction};
use linuxbox_cli::builder_cmd::{BuildTarget, FlashModeArg, RunnerKind};
use linuxbox_cli::ir_cmd::IrAction;
use linuxbox_cli::leds::LedsAction;
use linuxbox_cli::patch_dtb_cmd::PatchDtbArgs;
use linuxbox_cli::pipeline::PipelineStage;
use linuxbox_cli::remote_cmd::RemoteArgs;
use linuxbox_cli::screen::ScreenMode;
use linuxbox_cli::sources_cmd::SourcesAction;
use linuxbox_cli::test_suite::TestSuiteKind;

#[derive(Debug, Parser)]
#[command(name = "linuxbox", version, about = "LinuxBox — Multi-platform SSOT CLI for RK322x TV Box")]
pub struct Cli {
    /// Repository root directory (boards/, profiles/, editions/, remotes/, assets/)
    #[arg(long, global = true)]
    pub root: Option<PathBuf>,

    /// Path to user config file (default: linuxbox.toml or linuxbox.example.toml)
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,

    /// CLI/TUI language override (en-US, pt-BR, es-ES)
    #[arg(long, global = true)]
    pub lang: Option<String>,

    /// Internal multiplatform `SSH_ASKPASS` mode
    #[arg(long, hide = true)]
    pub internal_askpass: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Open interactive TUI dashboard (ratatui)
    Tui,
    /// Generate validated initial config TOML detecting local SSH key
    Init {
        #[arg(long)]
        edition: Option<String>,
        #[arg(long)]
        board: Option<String>,
        #[arg(long)]
        remote: Option<String>,
        #[arg(long, value_delimiter = ',')]
        profiles: Option<Vec<String>>,
        #[arg(long)]
        user: Option<String>,
        #[arg(long)]
        hostname: Option<String>,
        #[arg(long)]
        ssh_pubkey: Option<String>,
        #[arg(long)]
        ssh_password: Option<String>,
        #[arg(long)]
        led_preset: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        force: bool,
    },
    /// Validate user config, edition, board, IR remote, `OpenRC` profiles, and sources
    Validate,
    /// List, probe connectivity, or download upstream sources declared in sources.toml
    Sources {
        #[command(subcommand)]
        action: Option<SourcesAction>,
    },
    /// Export SSOT JSON Schemas
    Schema {
        #[command(subcommand)]
        action: SchemaAction,
    },
    /// Materialize assets/, SSOT configs (runtime.env, leds.conf, ir-actions.json, overlay DTS) and build-plan.json
    Render {
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Discover `LinuxBox` on LAN via mDNS/hostname and parallel SSH port probe
    Discover {
        #[arg(long)]
        subnet: Option<String>,
    },
    /// Run sequential deterministic deployment pipeline
    #[command(visible_alias = "pipeline")]
    Deploy {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, visible_alias = "dry-run")]
        plan: bool,
        #[arg(long)]
        skip_packages: bool,
        #[arg(long)]
        skip_tests: bool,
        #[arg(long)]
        no_rollback: bool,
        #[arg(long)]
        force_x_restart: bool,
        #[arg(long, value_enum, default_value_t = TestSuiteKind::All)]
        suite: TestSuiteKind,
        #[arg(long, value_enum, default_value_t = PipelineStage::Preflight)]
        from: PipelineStage,
        #[arg(long, value_enum, default_value_t = PipelineStage::Commit)]
        to: PipelineStage,
    },
    /// Stream and apply OTA update via single SSH connection
    Ota {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        full: bool,
    },
    /// Open interactive SSH shell on device
    Ssh {
        #[arg(long)]
        host: Option<String>,
    },
    /// Capture full diagnostic logs from device
    Logs {
        #[arg(long)]
        host: Option<String>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run automated E2E QA suite over SSH
    Test {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, value_enum, default_value_t = TestSuiteKind::All)]
        suite: TestSuiteKind,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// LED control, Tri-State calibration, pinmux pruning, and Device Tree Overlay
    Leds {
        #[command(subcommand)]
        action: LedsAction,
    },
    /// Cross-platform UART serial monitor
    Uart {
        #[arg(long)]
        port: Option<String>,
        #[arg(long, default_value_t = 115200)]
        baud: u32,
    },
    /// Extract DTBs (0xd00dfeed) and hardware map from raw images
    ExtractDtb {
        image: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, default_value_t = 16)]
        max: usize,
    },
    /// Build bootable firmware image (native, WSL2, or Docker)
    Build {
        #[arg(long, value_enum, default_value_t = BuildTarget::Linuxbox)]
        target: BuildTarget,
        #[arg(long, value_enum, default_value_t = RunnerKind::Auto)]
        runner: RunnerKind,
        #[arg(long)]
        base_image: Option<PathBuf>,
        #[arg(long)]
        rootfs_cache: Option<PathBuf>,
        #[arg(long)]
        uboot_fdt: bool,
        #[arg(long)]
        compress: bool,
    },
    /// Flash image onto eMMC via rkdeveloptool (Level 1 Loader / Level 2 Maskrom)
    Flash {
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = FlashModeArg::Auto)]
        mode: FlashModeArg,
        /// Probe USB Loader/Maskrom enumeration and display board [flash] hints
        #[arg(long)]
        probe: bool,
        /// Trigger 'adb reboot bootloader' (Level 1) or print SSH/hardware entry hints
        #[arg(long)]
        enter_loader: bool,
        /// Save pre-flash 4 MiB eMMC backup to this path (default: .linuxbox/backups/)
        #[arg(long)]
        backup_emmc: Option<PathBuf>,
        /// Skip pre-flash eMMC sector `0..backup_lba_count` readback
        #[arg(long)]
        no_backup: bool,
    },
    /// Capture live screenshot from device (Kodi GBM, DRM framebuffer, X11, or OBS)
    Screen {
        #[arg(long)]
        host: Option<String>,
        #[arg(long, value_enum, default_value_t = ScreenMode::Auto)]
        mode: ScreenMode,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        obs_url: Option<String>,
    },
    /// Capture, inspect, and audit dual-mode IR mappings
    Ir {
        #[command(subcommand)]
        action: IrAction,
    },
    /// List SSOT boards or probe hardware scaffold via SSH
    Board {
        #[command(subcommand)]
        action: BoardAction,
    },
    /// Manage Developer Mode, intra-box ARM probe, and custom IR export over SSH
    Dev {
        #[command(subcommand)]
        action: DevAction,
    },
    /// Cross-compile static native linuxbox-daemon binary for target board arch
    BuildDaemon {
        #[arg(long)]
        arch: Option<String>,
    },
    /// Apply deterministic SSOT patches to Linux or U-Boot FIT DTS/DTB
    PatchDtb(PatchDtbArgs),
    /// Send zero-WebView input events over UDP (:8086) or ADB TCP (:5555 linuxbox:input)
    Remote(RemoteArgs),
    /// Start read-only stdio MCP (Model Context Protocol) JSON-RPC server
    Mcp,
}

#[derive(Debug, Subcommand)]
pub enum SchemaAction {
    /// Export JSON Schemas for editor validation/autocomplete
    Export {
        #[arg(long, default_value = "schemas")]
        out: PathBuf,
    },
}
