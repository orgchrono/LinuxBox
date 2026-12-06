pub mod build;
pub mod flash;
pub mod flash_core;
pub mod sources;

use std::path::PathBuf;

use clap::ValueEnum;

pub use build::{run_build, run_build_with_options};
pub use flash::{pick_wsl_distro_from_list, run_flash, run_flash_with_options};
pub use flash_core::FlashMode;
pub use sources::{
    compute_sha256, ensure_cached_download, fetch_github_release_asset,
    resolve_github_release_asset, resolve_image_source, verify_sha256_if_configured,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum FlashModeArg {
    /// Detect Rockchip Loader or Maskrom automatically via USB enumeration
    Auto,
    /// Require Level 1 Loader mode (no miniloader `db` step)
    Loader,
    /// Require Level 2 Maskrom / `BootROM` mode (uploads miniloader via `db`)
    Maskrom,
}

impl From<FlashModeArg> for FlashMode {
    fn from(value: FlashModeArg) -> Self {
        match value {
            FlashModeArg::Auto => Self::Auto,
            FlashModeArg::Loader => Self::Loader,
            FlashModeArg::Maskrom => Self::Maskrom,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FlashOptions {
    pub image: Option<PathBuf>,
    pub mode: FlashMode,
    pub probe: bool,
    pub enter_loader: bool,
    pub backup_emmc: Option<PathBuf>,
    pub no_backup: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum BuildTarget {
    /// Flagship dual-mode image: `LinuxTV` (default) + `PCBox` desktop + Web Hub
    Linuxbox,
    /// Minimal headless base (`OpenRC` + SSH + networking + LEDs)
    Core,
    /// Upstream `LibreELEC` image
    Libreelec,
    /// Upstream Armbian minimal image
    Armbian,
}

impl BuildTarget {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linuxbox => "linuxbox",
            Self::Core => "core",
            Self::Libreelec => "libreelec",
            Self::Armbian => "armbian",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    pub rootfs_cache: Option<PathBuf>,
    pub uboot_fdt: bool,
    pub compress: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum RunnerKind {
    Auto,
    Native,
    Wsl,
    Docker,
}
