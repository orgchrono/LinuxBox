#![forbid(unsafe_code)]

pub mod board;
pub mod config;
pub mod defaults;
pub mod defaults_catalog;
pub mod edition;
pub mod profile;
pub mod remote;
pub mod render;
pub mod validate;

use std::fs;
use std::path::{Path, PathBuf};

use thiserror::Error;

pub use board::{
    AudioSpec, BoardMemoryDefaults, BoardSpec, BootSpec, ButtonSpec, DisplaySpec, FlashSpec,
    GpioPin, IrSpec, IrqAffinityRule, IrqBalanceMode, LedGroup, LedPinDrive, LedRole,
    LedSemanticsSpec, LedSpec, LedStatePreset, PerformanceSpec, PinDriveState, StorageSpec,
    WifiSpec, XorgDriver,
};
pub use config::{
    AlpineSource, AudioOutput, DesktopConfig, DeviceConfig, ImageSource, ImagesManifest,
    IrPowerAction, KodiRepoSource, KodiSource, LedBehaviorPreset, LedEffect, LedEffectSpeed,
    LedSemanticsOverride, LedUserConfig, MemoryOverride, NetLedMode, NuraSource, PowerLedMode,
    PowerUserConfig, RkbinSource, RootfsLayers, RootfsSource, RuntimeState, SourcesManifest,
    UserConfig,
};
pub use defaults::{
    DEFAULTS, DefaultsSpec, DefaultsValuesSpec, HardwareDefaultsSpec, IrDefaultsSpec,
    LedEffectKind, LedEffectSpec, LedsDefaultsSpec, NetworkDefaultsSpec, PathsDefaultsSpec,
    SocPinRef, SocPinSpec, SocProfileSpec, StreamingPlatformSpec, ThemeSpec,
};
pub use edition::{EditionDefaultMode, EditionSpec};
pub use profile::{HubLink, OpenRcSpec, PackageList, ProfileSpec};
pub use remote::{parse_hex_or_dec_u32, RemoteActionsSpec, RemoteSpec, KNOWN_LINUX_KEY_NAMES};
pub use render::{export_json_schemas, ResolvedPlan};
pub use validate::{validate_all, validate_edition, validate_remote, validate_sources};

#[derive(Debug, Error)]
pub enum SchemaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("TOML parse error: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Validation error: {0}")]
    Validation(String),
    #[error("Missing board '{0}'")]
    MissingBoard(String),
    #[error("Missing profile '{0}'")]
    MissingProfile(String),
    #[error("Missing edition '{0}'")]
    MissingEdition(String),
    #[error("Missing remote '{0}'")]
    MissingRemote(String),
}

/// Loads and deserializes a TOML file into `T`.
///
/// # Errors
/// Returns an error if the file cannot be read or contains invalid TOML.
pub fn load_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, SchemaError> {
    let raw = fs::read_to_string(path)?;
    Ok(toml::from_str(&raw)?)
}

/// Resolves the filesystem path for a board catalog TOML by `board_id`.
///
/// # Errors
/// Returns [`SchemaError::MissingBoard`] if no board TOML defines `board_id`,
/// or an I/O / TOML error if scanning `boards_dir` fails.
pub fn resolve_board_toml_path(boards_dir: &Path, board_id: &str) -> Result<PathBuf, SchemaError> {
    let direct = boards_dir.join(format!("{board_id}.toml"));
    if direct.is_file() {
        return Ok(direct);
    }
    if boards_dir.is_dir() {
        for entry in fs::read_dir(boards_dir)? {
            let p = entry?.path();
            if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                let spec: BoardSpec = load_toml(&p)?;
                if spec.id == board_id {
                    return Ok(p);
                }
            }
        }
    }
    Err(SchemaError::MissingBoard(board_id.to_string()))
}

/// Loads a board catalog specification by `board_id`.
///
/// # Errors
/// Returns an error if the matching TOML is unreadable, malformed, or absent.
pub fn load_board(boards_dir: &Path, board_id: &str) -> Result<BoardSpec, SchemaError> {
    let path = resolve_board_toml_path(boards_dir, board_id)?;
    load_toml(&path)
}

/// Loads all profile specifications referenced by `profile_ids`.
///
/// # Errors
/// Returns an error if any requested profile file is unreadable, malformed, or missing.
pub fn load_profiles(
    profiles_dir: &Path,
    profile_ids: &[String],
) -> Result<Vec<ProfileSpec>, SchemaError> {
    let mut out = Vec::with_capacity(profile_ids.len());
    for pid in profile_ids {
        let direct = profiles_dir.join(format!("{pid}.toml"));
        if direct.is_file() {
            out.push(load_toml(&direct)?);
            continue;
        }
        let mut found = None;
        if profiles_dir.is_dir() {
            for entry in fs::read_dir(profiles_dir)? {
                let p = entry?.path();
                if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                    let spec: ProfileSpec = load_toml(&p)?;
                    if spec.id == *pid {
                        found = Some(spec);
                        break;
                    }
                }
            }
        }
        match found {
            Some(spec) => out.push(spec),
            None => return Err(SchemaError::MissingProfile(pid.clone())),
        }
    }
    Ok(out)
}

/// Loads an edition catalog specification by `edition_id`.
///
/// # Errors
/// Returns an error if the edition TOML is unreadable, malformed, or absent.
pub fn load_edition(editions_dir: &Path, edition_id: &str) -> Result<EditionSpec, SchemaError> {
    let direct = editions_dir.join(format!("{edition_id}.toml"));
    if direct.is_file() {
        return load_toml(&direct);
    }
    if editions_dir.is_dir() {
        for entry in fs::read_dir(editions_dir)? {
            let p = entry?.path();
            if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                let spec: EditionSpec = load_toml(&p)?;
                if spec.id == edition_id {
                    return Ok(spec);
                }
            }
        }
    }
    Err(SchemaError::MissingEdition(edition_id.to_string()))
}

/// Loads an IR remote specification by `remote_id`.
///
/// # Errors
/// Returns an error if the remote TOML is unreadable, malformed, or absent.
pub fn load_remote(remotes_dir: &Path, remote_id: &str) -> Result<RemoteSpec, SchemaError> {
    let direct = remotes_dir.join(format!("{remote_id}.toml"));
    if direct.is_file() {
        return load_toml(&direct);
    }
    if remotes_dir.is_dir() {
        for entry in fs::read_dir(remotes_dir)? {
            let p = entry?.path();
            if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                let spec: RemoteSpec = load_toml(&p)?;
                if spec.id == remote_id {
                    return Ok(spec);
                }
            }
        }
    }
    Err(SchemaError::MissingRemote(remote_id.to_string()))
}
