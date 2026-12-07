#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
//! Native Rust CLI extensions for `service.linuxbox.accounts` & `plugin.video.linuxbox.ytfree`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::accounts_core::ytfree_extract_video_id;
use crate::accounts_ipc::{detect_lan_ip, ensure_kodi_ipc_dir, ytfree_record_search};
use crate::accounts_store::{atomic_write_json_owned, youtube_auth_state_with_cfg};
use crate::common::{RuntimeConfig, unix_now_secs};
use crate::device_login_core::{
    INNERTUBE_FEEDS, extract_device_login, parse_innertube_renderers,
};
use crate::qr_core::render_qr_png;

pub(crate) fn val_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.windows(2).find_map(|w| if w[0] == flag { Some(w[1].as_str()) } else { None })
}

fn ipc_file(cfg: &RuntimeConfig, key: &str, default_path: &str) -> PathBuf {
    PathBuf::from(cfg.constants.get("paths").and_then(|p| p.get(key)).and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(default_path))
}

pub(crate) fn write_qr_tmp(
    qr_data: &str,
    prefix: &str,
    skip_login_prefix: bool,
) -> Result<String, String> {
    let png = render_qr_png(qr_data, 8, 4).map_err(|e| e.clone())?;
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in qr_data.as_bytes() { h ^= u64::from(*b); h = h.wrapping_mul(0x0100_0000_01b3); }
    let target = PathBuf::from(format!("/tmp/{prefix}{:012x}.png", h & 0xffff_ffff_ffff));
    if let Ok(rd) = fs::read_dir("/tmp") {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let same_bucket = n.starts_with(prefix)
                && (!skip_login_prefix || prefix != "linuxbox-qr-" || !n.starts_with("linuxbox-qr-login-"));
            if same_bucket
                && Path::new(&n).extension().is_some_and(|e| e.eq_ignore_ascii_case("png"))
                && e.path() != target
            {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    if !target.is_file() {
        fs::write(&target, png).map_err(|e| e.to_string())?;
    }
    Ok(target.to_string_lossy().into_owned())
}

fn ytfree_state_path(home: &Path) -> PathBuf {
    let primary = home.join(".config/linuxbox/ytfree.json");
    let legacy = home.join(".config/btv/ytfree.json");
    if !primary.exists() && legacy.exists() { legacy } else { primary }
}

fn load_ytfree_state(home: &Path) -> Value {
    let p = ytfree_state_path(home);
    if let Ok(raw) = fs::read_to_string(&p)
        && let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(&raw)
    {
        let h: Vec<Value> = obj.remove("history").and_then(|v| v.as_array().cloned()).unwrap_or_default().into_iter().take(25).collect();
        let f: Vec<Value> = obj.remove("favorites").and_then(|v| v.as_array().cloned()).unwrap_or_default().into_iter().take(100).collect();
        return json!({"history": h, "favorites": f});
    }
    json!({"history": [], "favorites": []})
}

fn innertube_post(endpoint: &str, body: &Value) -> Option<Value> {
    let url = format!("https://www.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
    let mut payload = body.clone();
    if let Some(m) = payload.as_object_mut() {
        m.insert("context".into(), json!({"client": {"clientName": "WEB", "clientVersion": "2.20250501.00.00", "hl": "pt", "gl": "BR"}}));
    }
    let body_str = serde_json::to_string(&payload).ok()?;
    let out = Command::new("curl")
        .args(["-sS", "-m", "8", "-H", "Content-Type: application/json", "-A", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/134.0.0.0 Safari/537.36", "-d", &body_str, &url])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() { return None; }
    serde_json::from_slice(&out.stdout).ok()
}

const YTFREE_FEED_CACHE_TTL_SECS: u64 = 180;

fn cache_key_slug(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
        .collect()
}

fn read_feed_cache(fid: &str) -> Option<Vec<Value>> {
    let p = PathBuf::from(format!("/tmp/linuxbox-ytfree-cache/feed_{}.json", cache_key_slug(fid)));
    let meta = fs::metadata(&p).ok()?;
    let mtime = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    if now.saturating_sub(mtime) > YTFREE_FEED_CACHE_TTL_SECS {
        return None;
    }
    let items: Vec<Value> = fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok())?;
    (!items.is_empty()).then_some(items)
}

fn write_feed_cache(fid: &str, items: &[Value]) {
    if items.is_empty() {
        return;
    }
    let dir = Path::new("/tmp/linuxbox-ytfree-cache");
    let _ = fs::create_dir_all(dir);
    let p = dir.join(format!("feed_{}.json", cache_key_slug(fid)));
    if let Ok(raw) = serde_json::to_string(items) {
        let _ = fs::write(p, raw);
    }
}

fn browse_feed_uncached(fid: &str, limit: usize) -> Vec<Value> {
    if let Some((_, bid)) = INNERTUBE_FEEDS.iter().find(|&&(k, _)| k == fid) {
        return innertube_post("browse", &json!({"browseId": bid}))
            .map_or_default(|v| parse_innertube_renderers(&v, limit));
    }
    if fid == "trending" {
        let (music, news, br) = thread::scope(|s| {
            let t_m = s.spawn(|| browse_feed_uncached("music", 12));
            let t_n = s.spawn(|| browse_feed_uncached("news", 12));
            let t_s = s.spawn(|| search_items("brasil destaques hoje", 12));
            (
                t_m.join().unwrap_or_default(),
                t_n.join().unwrap_or_default(),
                t_s.join().unwrap_or_default(),
            )
        });
        let mut merged = Vec::new();
        let mut seen = BTreeSet::new();
        for src in [music, news, br] {
            for it in src {
                let vid = it.get("video_id").and_then(Value::as_str).unwrap_or("").to_string();
                if !vid.is_empty() && seen.insert(vid) {
                    merged.push(it);
                    if merged.len() >= limit {
                        return merged;
                    }
                }
            }
        }
        return merged;
    }
    search_items(fid, limit)
}

fn browse_feed_items(feed: &str, limit: usize) -> Vec<Value> {
    let fid = feed.trim().to_ascii_lowercase();
    if fid.is_empty() {
        return Vec::new();
    }
    if let Some(cached) = read_feed_cache(&fid) {
        return cached.into_iter().take(limit).collect();
    }
    let items = browse_feed_uncached(&fid, limit);
    write_feed_cache(&fid, &items);
    items
}

fn search_items(query: &str, limit: usize) -> Vec<Value> {
    let q = query.trim();
    if q.is_empty() { return Vec::new(); }
    innertube_post("search", &json!({"query": q}))
        .map_or_default(|v| parse_innertube_renderers(&v, limit))
}

fn handle_extract_login(cfg: &RuntimeConfig, home: &Path, args: &[String]) -> i32 {
    let heading = val_after(args, "--heading").unwrap_or("");
    let body = val_after(args, "--body").unwrap_or("");
    let default_hub = format!("http://{}:{}/accounts", detect_lan_ip(), cfg.web_hub_port);
    let hub_url = val_after(args, "--hub-url").filter(|s| !s.is_empty()).unwrap_or(&default_hub);
    let yt = youtube_auth_state_with_cfg(cfg, home);
    let yt_step = yt.get("step_label").and_then(Value::as_str).unwrap_or("");
    let _ = ensure_kodi_ipc_dir(cfg, home);
    let qr_path = ipc_file(cfg, "kodi_active_qr_file", "/tmp/linuxbox-kodi-ipc/active-qr.json");
    if let Some(mut info) = extract_device_login(heading, body, hub_url, yt_step) {
        let kind = info.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "api_key_required" {
            info["heading"] = json!(cfg.i18n_msg("accounts", "yt_api_heading", "YouTube: Google API Key"));
            info["hint"] = json!(cfg.i18n_msg("accounts", "yt_api_hint", "Configure API v3 at {url} or use YouTube Free").replace("{url}", hub_url));
        } else if kind == "youtube_oauth" && yt_step.is_empty() {
            info["hint"] = json!(cfg.i18n_msg("accounts", "yt_oauth_hint", "Authorize on your phone and wait for the next step"));
        } else if kind == "device_code" {
            info["hint"] = json!(cfg.i18n_msg("accounts", "device_qr_hint", "Scan the QR code or open /accounts on your phone"));
        } else if kind == "netflix_guide" {
            info["heading"] = json!(cfg.i18n_msg("netflix", "qr_heading", "Netflix • Phone QR Guide"));
            info["hint"] = json!(cfg.i18n_msg("netflix", "qr_hint", "Open on your phone for remote keyboard or .key file"));
        }
        let qr_u = info.get("qr_url").and_then(Value::as_str).unwrap_or("");
        let img = write_qr_tmp(qr_u, "linuxbox-qr-login-", false).unwrap_or_default();
        info["active"] = json!(true);
        info["image_path"] = json!(img);
        info["ts"] = json!(unix_now_secs());
        let _ = atomic_write_json_owned(&qr_path, &info, 0o644, Some(home));
        println!("{info}");
    } else {
        let _ = fs::remove_file(&qr_path);
        println!("null");
    }
    0
}

pub fn try_run_cli(cfg: &RuntimeConfig, home: &Path, args: &[String]) -> Option<i32> {
    if args.iter().any(|a| a == "--extract-login") {
        return Some(handle_extract_login(cfg, home, args));
    }
    if args.iter().any(|a| a == "--clear-qr") {
        let qr_path = ipc_file(cfg, "kodi_active_qr_file", "/tmp/linuxbox-kodi-ipc/active-qr.json");
        let _ = fs::remove_file(qr_path);
        println!("ok");
        return Some(0);
    }
    if args.iter().any(|a| a == "--ytfree-labels") {
        let pairs = [
            ("title", "ytfree_title", "YouTube Free"), ("search", "ytfree_search", "Search Videos"),
            ("trending", "ytfree_trending", "Trending"), ("music", "ytfree_music", "Music"),
            ("gaming", "ytfree_gaming", "Gaming"), ("news", "ytfree_news", "News"),
            ("sports", "ytfree_sports", "Sports"), ("history", "ytfree_history", "Recent Searches"),
            ("favorites", "ytfree_favorites", "Local Favorites"), ("fav_menu", "ytfree_fav_menu", "Add / Remove favorite"),
            ("fav_add", "ytfree_fav_add", "Added to favorites"), ("fav_del", "ytfree_fav_del", "Removed from favorites"),
            ("search_prompt", "ytfree_search_prompt", "Search YouTube (No API)"), ("no_yt", "ytfree_no_yt", "Add-on plugin.video.youtube not found."),
        ];
        let mut out = serde_json::Map::new();
        for (k, ik, def) in pairs {
            out.insert(k.into(), json!(cfg.i18n_msg("accounts", ik, def)));
        }
        println!("{}", Value::Object(out));
        return Some(0);
    }
    if args.iter().any(|a| a == "--ytfree-state") {
        println!("{}", load_ytfree_state(home));
        return Some(0);
    }
    if let Some(q) = val_after(args, "--ytfree-record-search") {
        let _ = ytfree_record_search(home, q);
        println!("ok");
        return Some(0);
    }
    if let Some(raw_q) = val_after(args, "--ytfree-extract-id") {
        println!("{}", ytfree_extract_video_id(raw_q));
        return Some(0);
    }
    if let Some(raw_json) = val_after(args, "--ytfree-toggle-fav") {
        let Ok(item) = serde_json::from_str::<Value>(raw_json) else { return Some(1); };
        let vid = item.get("video_id").and_then(Value::as_str).unwrap_or("").trim();
        if vid.is_empty() { return Some(1); }
        let mut st = load_ytfree_state(home);
        let orig = st.get("favorites").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut favs: Vec<Value> = orig.iter().filter(|f| f.get("video_id").and_then(Value::as_str) != Some(vid)).cloned().collect();
        let added = favs.len() == orig.len();
        if added {
            favs.insert(0, json!({
                "video_id": vid,
                "title": item.get("title").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(vid),
                "channel": item.get("channel").and_then(Value::as_str).unwrap_or(""),
                "duration": item.get("duration").and_then(Value::as_str).unwrap_or(""),
                "thumb": format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"),
            }));
        }
        favs.truncate(100);
        st["favorites"] = Value::Array(favs);
        let _ = atomic_write_json_owned(&ytfree_state_path(home), &st, 0o644, Some(home));
        println!("{}", json!({"added": added}));
        return Some(0);
    }
    if let Some(q) = val_after(args, "--ytfree-search") {
        println!("{}", Value::Array(search_items(q, 30)));
        return Some(0);
    }
    if let Some(f) = val_after(args, "--ytfree-feed") {
        println!("{}", Value::Array(browse_feed_items(f, 30)));
        return Some(0);
    }
    None
}
