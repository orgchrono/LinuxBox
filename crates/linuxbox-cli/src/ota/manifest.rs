//! OTA manifest types, stage hashing, and diff classification.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::context::AppContext;

pub const BACKUP_SNAPSHOT_ITEMS: &str = "\
etc/linuxbox etc/btv etc/X11 etc/chrony etc/NetworkManager/conf.d etc/asound.conf etc/sysctl.conf \
extlinux/extlinux.conf boot/extlinux/extlinux.conf \
etc/init.d/box-performance etc/init.d/ir-remote etc/init.d/leds-early etc/init.d/boot-ready \
etc/init.d/btv-performance etc/init.d/btv-ir-remote etc/init.d/btv-leds-early etc/init.d/btv-boot-ready \
usr/local/bin/account-hub usr/local/bin/app-menu usr/local/bin/appliance-ctl usr/local/bin/autologin \
usr/local/bin/enter-loader usr/local/bin/expand-rootfs usr/local/bin/hdmi-init usr/local/bin/hw-probe usr/local/bin/ir-mouse-daemon \
usr/local/bin/led-ctl usr/local/bin/linuxtv-init usr/local/bin/linuxtv-setup usr/local/bin/mode-switch \
usr/local/bin/open-url usr/local/bin/settings-gui usr/local/bin/start-desktop usr/local/bin/start-linuxtv \
usr/local/bin/streaming-validator usr/local/bin/theme-switcher usr/local/bin/web-hub \
usr/local/bin/btv-autologin usr/local/bin/btv-start-desktop usr/local/bin/btv-open-url \
usr/local/bin/btv-hdmi-init usr/local/bin/btv-led-ctl usr/local/bin/btv-web-hub \
usr/local/bin/btv-ir-mouse-daemon usr/local/bin/btv-theme-switcher \
usr/local/bin/btv-streaming-validator usr/local/bin/btv-expand-rootfs usr/local/bin/btv-appliance-ctl \
usr/local/bin/btv-settings-gui usr/local/bin/btv-app-menu usr/local/bin/btv-account-hub \
usr/local/bin/btv-mode-switch usr/local/bin/btv-start-linuxtv usr/local/bin/btv-linuxtv-init usr/local/bin/btv-linuxtv-setup";

#[derive(Debug, Clone)]
// Independent CLI/pipeline OTA mode toggles mapped directly from CLI options.
#[allow(clippy::struct_excessive_bools)]
pub struct OtaOptions {
    pub skip_packages: bool,
    pub backup: bool,
    pub force_x_restart: bool,
    pub full: bool,
}

impl Default for OtaOptions {
    fn default() -> Self {
        Self {
            skip_packages: false,
            backup: true,
            force_x_restart: false,
            full: false,
        }
    }
}

#[derive(Debug, Clone, Default)]
// Boolean delta action flags for target apply steps.
#[allow(clippy::struct_excessive_bools)]
pub struct DeltaEffects {
    pub run_pkgs: bool,
    pub restart_daemons: bool,
    pub reload_linuxtv: bool,
    pub reload_desktop: bool,
}

#[must_use]
pub fn classify_delta_effects(diff: &ManifestDiff) -> DeltaEffects {
    let mut fx = DeltaEffects::default();
    for path in diff.added.iter().chain(diff.modified.iter()) {
        if path == "/etc/linuxbox/profiles.json" || path == "/etc/linuxbox/sources.json" {
            fx.run_pkgs = true;
        }
        if path.ends_with("/linuxbox-daemon")
            || path.starts_with("/etc/init.d/")
            || path.starts_with("/etc/udev/")
            || path.starts_with("/etc/modprobe.d/")
            || matches!(
                path.as_str(),
                "/etc/linuxbox/leds.conf"
                    | "/etc/linuxbox/runtime.env"
                    | "/etc/linuxbox/ir-actions.json"
                    | "/etc/linuxbox/irq-policy.conf"
                    | "/etc/sysctl.conf"
            )
        {
            fx.restart_daemons = true;
        }
        if path.ends_with("/linuxbox-daemon")
            || path.ends_with("/start-linuxtv")
            || path.ends_with("/mode-switch")
            || path.ends_with("/linuxtv-init")
            || path.ends_with("/linuxtv-setup")
            || path.ends_with("/linuxbox-kodi-db.c")
            || path.starts_with("/etc/linuxbox/")
        {
            fx.reload_linuxtv = true;
        }
        if path.ends_with("/.xinitrc")
            || path.ends_with(".desktop")
            || path.contains("/.config/tint2/")
            || path.contains("/.config/pcmanfm/")
            || path.contains("/.config/gtk-3.0/")
            || path.contains("/.e16/")
            || path.ends_with("/theme-switcher")
            || path.ends_with("/linuxbox-perf-hud.c")
            || path.ends_with("/linuxbox-perf-hud-draw.h")
            || path.ends_with("/linuxbox-perf-hud-json.h")
            || path.ends_with("/linuxbox-perf-hud-x11.h")
            || path.ends_with("/linuxbox-cursor.c")
            || path.ends_with("/linuxbox-wallpaper.c")
            || path.starts_with("/usr/local/src/linuxbox/linuxbox-control")
        {
            fx.reload_desktop = true;
        }
    }
    fx
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OtaManifest {
    pub version: String,
    pub board: String,
    pub profiles: Vec<String>,
    pub manifest_sha256: String,
    pub files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ManifestDiff {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub unchanged: usize,
    pub x11_changed: bool,
}

#[derive(Debug, Clone)]
pub struct OtaRunResult {
    pub host: String,
    pub backup_path: Option<String>,
    pub stdout: String,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Walks a rendered stage `rootfs` directory and hashes all managed target files.
///
/// # Errors
/// Returns an error if directory traversal, relative-path computation, or file reads fail.
pub fn compute_stage_manifest(ctx: &AppContext, rootfs_dir: &Path) -> Result<OtaManifest> {
    let mut files = BTreeMap::new();
    for entry in WalkDir::new(rootfs_dir).min_depth(1).sort_by_file_name() {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry.path().strip_prefix(rootfs_dir)?;
        let rel_unix = format!("/{}", rel.to_string_lossy().replace('\\', "/"));
        if rel_unix == "/etc/linuxbox/manifest.json" {
            continue;
        }
        let data = fs::read(entry.path())
            .with_context(|| format!("Reading staged file '{}'", entry.path().display()))?;
        files.insert(rel_unix, sha256_hex(&data));
    }

    let mut summary = String::new();
    let _ = writeln!(summary, "edition={}", ctx.plan.effective_edition_id());
    let _ = writeln!(summary, "board={}", ctx.board.id);
    let _ = writeln!(summary, "profiles={}", ctx.config.profiles.join(","));
    for (k, v) in &files {
        let _ = writeln!(summary, "{k}:{v}");
    }

    Ok(OtaManifest {
        version: env!("CARGO_PKG_VERSION").to_string(),
        board: ctx.board.id.clone(),
        profiles: ctx.config.profiles.clone(),
        manifest_sha256: sha256_hex(summary.as_bytes()),
        files,
    })
}

fn path_touches_x11_session(path: &str) -> bool {
    path.ends_with("/.xinitrc")
        || path.ends_with("/Xwrapper.config")
        || path.ends_with("/00-keyboard.conf")
        || path.ends_with("/45-linuxbox-mouse.conf")
        || path.ends_with("/hdmi-init")
        || path.ends_with("/98-linuxbox-ir-x11.rules")
        || path.ends_with("/autologin")
        || path.ends_with("/start-desktop")
}

#[must_use]
pub fn diff_manifests(remote: Option<&OtaManifest>, local: &OtaManifest) -> ManifestDiff {
    let mut diff = ManifestDiff::default();
    let Some(rem) = remote else {
        diff.added = local.files.keys().cloned().collect();
        diff.x11_changed = diff.added.iter().any(|p| path_touches_x11_session(p));
        return diff;
    };

    for (path, local_hash) in &local.files {
        match rem.files.get(path) {
            None => {
                if path_touches_x11_session(path) {
                    diff.x11_changed = true;
                }
                diff.added.push(path.clone());
            }
            Some(rem_hash) if rem_hash != local_hash => {
                if path_touches_x11_session(path) {
                    diff.x11_changed = true;
                }
                diff.modified.push(path.clone());
            }
            Some(_) => {
                diff.unchanged += 1;
            }
        }
    }
    diff
}
