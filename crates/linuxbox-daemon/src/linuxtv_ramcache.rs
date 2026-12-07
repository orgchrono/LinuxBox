#![forbid(unsafe_code)]
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Bounded RAM/tmpfs (`zram`-backed) Kodi `archive_cache` and add-on ephemeral cache SQLite router.

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::Command;
use std::time::UNIX_EPOCH;

use serde_json::Value;

use crate::common::RuntimeConfig;

const YT_EPHEMERAL_DBS: &[&str] = &[
    "cache.sqlite",
    "data_cache.sqlite",
    "feeds.sqlite",
    "requests_cache.sqlite",
];

/// Allowlist predicate proving only ephemeral cache databases move to RAM/tmpfs; user tokens/DBs stay on eMMC.
#[must_use]
pub fn is_ephemeral_cache_db(file_name: &str) -> bool {
    matches!(
        file_name,
        "cache.sqlite"
            | "data_cache.sqlite"
            | "feeds.sqlite"
            | "requests_cache.sqlite"
            | "nf_cache.sqlite3"
            | "cache.db"
    )
}

#[must_use]
pub fn is_yt_profile_hash(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Pure oldest-first budget planner returning paths to prune so RAM cache stays within `max_bytes`.
#[must_use]
pub fn plan_pruned_files(mut entries: Vec<(PathBuf, u64, u64)>, max_bytes: u64) -> Vec<PathBuf> {
    let mut total: u64 = entries.iter().map(|e| e.1).sum();
    if total <= max_bytes {
        return Vec::new();
    }
    entries.sort_by_key(|e| (e.2, e.0.clone()));
    let mut drop_list = Vec::new();
    for (p, sz, _) in entries {
        if total <= max_bytes {
            break;
        }
        total = total.saturating_sub(sz);
        drop_list.push(p);
    }
    drop_list
}

#[cfg(unix)]
fn make_symlink(target: &Path, link: &Path) -> bool {
    std::os::unix::fs::symlink(target, link).is_ok()
}

#[cfg(not(unix))]
fn make_symlink(_target: &Path, _link: &Path) -> bool {
    false
}

fn ensure_dir_symlink(link: &Path, target: &Path) -> bool {
    let _ = fs::create_dir_all(target);
    if fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink())
        && fs::read_link(link).is_ok_and(|cur| cur == target)
    {
        return false;
    }
    if link.is_dir() {
        if let Ok(rd) = fs::read_dir(link) {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_file() && let Some(name) = p.file_name() {
                    let dst = target.join(name);
                    if !dst.exists() {
                        let _ = fs::copy(&p, &dst);
                    }
                }
            }
        }
        let _ = fs::remove_dir_all(link);
    } else if fs::symlink_metadata(link).is_ok() {
        let _ = fs::remove_file(link);
    }
    if let Some(parent) = link.parent() {
        let _ = fs::create_dir_all(parent);
    }
    make_symlink(target, link)
}

fn ensure_ephemeral_db_symlink(orig: &Path, ram_file: &Path) -> bool {
    let Some(fname) = orig.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if !is_ephemeral_cache_db(fname) {
        return false;
    }
    if let Some(parent) = ram_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::symlink_metadata(orig).is_ok_and(|m| m.file_type().is_symlink())
        && fs::read_link(orig).is_ok_and(|cur| cur == ram_file)
    {
        return false;
    }
    if orig.is_file() && !ram_file.is_file() {
        let _ = fs::copy(orig, ram_file);
    }
    if !ram_file.is_file() {
        let _ = fs::write(ram_file, b"");
    }
    for suffix in ["", "-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{suffix}", orig.display()));
        if fs::symlink_metadata(&side).is_ok() {
            let _ = fs::remove_file(&side);
        }
    }
    make_symlink(ram_file, orig)
}

fn collect_cache_files(dir: &Path, out: &mut Vec<(PathBuf, u64, u64)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for ent in rd.flatten() {
        let p = ent.path();
        if p.is_dir() {
            collect_cache_files(&p, out);
        } else if let Ok(md) = ent.metadata() && md.is_file() {
            let mtime = md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            out.push((p, md.len(), mtime));
        }
    }
}

pub(crate) fn sync_kodi_ramcache(cfg: &RuntimeConfig, home_dir: &Path) -> &'static str {
    let paths = cfg.constants.get("paths").unwrap_or(&Value::Null);
    let hw = cfg.constants.get("hardware").unwrap_or(&Value::Null);
    let ram_root_str = paths.get("kodi_ramcache_dir").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("/tmp/linuxbox-kodi-ramcache");
    let max_mb = hw.get("kodi_ramcache_max_mb").and_then(Value::as_u64).unwrap_or(24).max(8);
    let ram_root = Path::new(ram_root_str);
    if fs::create_dir_all(ram_root).is_err() {
        return "err";
    }

    let mut existing = Vec::new();
    collect_cache_files(ram_root, &mut existing);
    for p in plan_pruned_files(existing, max_mb.saturating_mul(1024 * 1024)) {
        let _ = fs::remove_file(p);
    }

    let mut changed = 0u32;
    if ensure_dir_symlink(&home_dir.join(".kodi/temp/archive_cache"), &ram_root.join("archive_cache")) {
        changed += 1;
    }

    let yt_base = home_dir.join(".kodi/userdata/addon_data/plugin.video.youtube");
    if let Ok(rd) = fs::read_dir(&yt_base) {
        for ent in rd.flatten() {
            let p = ent.path();
            if p.is_dir() && let Some(name) = p.file_name().and_then(|n| n.to_str()) && is_yt_profile_hash(name) {
                for &db in YT_EPHEMERAL_DBS {
                    if ensure_ephemeral_db_symlink(&p.join(db), &ram_root.join(format!("yt-{name}")).join(db)) {
                        changed += 1;
                    }
                }
            }
        }
    }

    let nf_db = home_dir.join(".kodi/userdata/addon_data/plugin.video.netflix/database");
    if nf_db.is_dir() && ensure_ephemeral_db_symlink(&nf_db.join("nf_cache.sqlite3"), &ram_root.join("nf_cache.sqlite3")) {
        changed += 1;
    }
    let sg_dir = home_dir.join(".kodi/userdata/addon_data/script.module.slyguy");
    if sg_dir.is_dir() && ensure_ephemeral_db_symlink(&sg_dir.join("cache.db"), &ram_root.join("slyguy_cache.db")) {
        changed += 1;
    }

    #[cfg(target_os = "linux")]
    if crate::linuxtv_widevine::is_root() {
        let _ = Command::new("chown").args(["-R", &format!("{0}:{0}", cfg.user)]).arg(ram_root).status();
    }
    if changed > 0 { "linked" } else { "kept" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_never_touches_tokens_or_user_dbs_and_prunes_oldest() {
        for cache_db in ["cache.sqlite", "data_cache.sqlite", "feeds.sqlite", "requests_cache.sqlite", "nf_cache.sqlite3", "cache.db"] {
            assert!(is_ephemeral_cache_db(cache_db));
        }
        for keep in [
            "access_manager.json", "api_keys.json", "settings.xml", "settings.db",
            "bookmarks.sqlite", "history.sqlite", "watch_later.sqlite",
            "nf_local.sqlite3", "nf_shared.sqlite3", "MyVideos131.db",
        ] {
            assert!(!is_ephemeral_cache_db(keep), "token/data file must stay on eMMC: {keep}");
        }
        assert!(is_yt_profile_hash("65e506c8040249a0a51f5541ae403b22"));
        assert!(!is_yt_profile_hash("default"));

        let drops = plan_pruned_files(
            vec![
                (PathBuf::from("new.sqlite"), 600, 30),
                (PathBuf::from("old.sqlite"), 700, 10),
                (PathBuf::from("mid.sqlite"), 500, 20),
            ],
            1000,
        );
        assert_eq!(drops, vec![PathBuf::from("old.sqlite"), PathBuf::from("mid.sqlite")]);
    }
}
