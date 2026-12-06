pub mod capture;

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use clap::ValueEnum;

use crate::context::AppContext;
use crate::discover::pick_target_host;
use crate::ssh::run_remote_python;
use capture::build_remote_capture_py;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ScreenMode {
    Auto,
    Kodi,
    Drm,
    X11,
    Obs,
}

impl ScreenMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Kodi => "kodi",
            Self::Drm => "drm",
            Self::X11 => "x11",
            Self::Obs => "obs",
        }
    }
}

/// Decodes RFC 4648 base64 payloads, ignoring ASCII whitespace/line breaks.
///
/// # Errors
/// Returns an error if length mod 4 or padding/characters are invalid.
pub fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    fn digit(idx: usize, pos: &str, ch: u8) -> Result<u8> {
        val(ch).ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsInvalidBase64Char,
                    &[("block", &idx.to_string()), ("pos", pos)],
                )
            )
        })
    }

    let cleaned: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if cleaned.is_empty() {
        return Ok(Vec::new());
    }
    if !cleaned.len().is_multiple_of(4) {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsInvalidBase64Len,
                &[("len", &cleaned.len().to_string())],
            )
        );
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    let (chunks, _) = cleaned.as_chunks::<4>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = (idx + 1) * 4 == cleaned.len();
        let bad_pad = || {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::tf(
                    linuxbox_i18n::MsgKey::ErrorsInvalidBase64Pad,
                    &[("block", &idx.to_string())],
                )
            )
        };
        let a = digit(idx, "0", chunk[0])?;
        let b = digit(idx, "1", chunk[1])?;
        if chunk[2] == b'=' {
            if chunk[3] != b'=' || !is_last {
                return Err(bad_pad());
            }
            out.push((a << 2) | (b >> 4));
            continue;
        }
        let c = digit(idx, "2", chunk[2])?;
        if chunk[3] == b'=' {
            if !is_last {
                return Err(bad_pad());
            }
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            continue;
        }
        let d = digit(idx, "3", chunk[3])?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }
    Ok(out)
}

/// Captures a PNG screenshot from the target device (or OBS WebSocket).
///
/// # Errors
/// Returns an error if SSH/OBS capture or PNG decoding fails.
pub fn run_screen(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    mode: ScreenMode,
    out_opt: Option<&Path>,
    obs_url_opt: Option<&str>,
) -> Result<PathBuf> {
    let out_path = out_opt.map_or_else(|| {
            ctx.root
                .join(&linuxbox_schema::DEFAULTS.paths.out_relpath)
                .join("screen.png")
        }, PathBuf::from);
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent)?;
    }

    if mode == ScreenMode::Obs {
        return crate::obs_ws::run_obs_screen_capture(&out_path, obs_url_opt);
    }

    let ip = pick_target_host(ctx, host_opt, true)?;
    let py = build_remote_capture_py(mode, &ctx.config.device.user);
    let out = run_remote_python(&ip, &ctx.config.device, &py, true)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsScreenCaptureFailed,
                &[
                    ("host", &ip),
                    ("status", &out.status.to_string()),
                    ("stderr", stderr.trim()),
                ],
            )
        );
    }

    let eff_mode = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_SCREEN_MODE:"))
        .map_or(mode.as_str(), str::trim);
    let b64 = stdout
        .lines()
        .find_map(|l| l.strip_prefix("LINUXBOX_SCREEN_PNG_B64:"))
        .map(str::trim)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                linuxbox_i18n::t(linuxbox_i18n::MsgKey::ErrorsScreenMissingMarker)
            )
        })?;
    let png = decode_base64(b64)?;
    if !png.starts_with(PNG_MAGIC) {
        bail!(
            "{}",
            linuxbox_i18n::tf(
                linuxbox_i18n::MsgKey::ErrorsScreenInvalidPng,
                &[("len", &png.len().to_string())],
            )
        );
    }
    fs::write(&out_path, &png)?;
    println!(
        "{}",
        linuxbox_i18n::tf(
            linuxbox_i18n::MsgKey::CliScreenSaved,
            &[
                ("mode", eff_mode),
                ("path", &out_path.display().to_string()),
                ("bytes", &png.len().to_string()),
            ],
        )
    );
    Ok(out_path)
}
