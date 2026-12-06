//! Imperative HTTP handlers and CLI entrypoint for `account-hub` & Web Hub `/api/accounts`.

use std::fs;
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::accounts_core::ytfree_extract_video_id;
use crate::accounts_store::{
    detect_lan_ip, detect_streaming_services_with_cfg, find_service_spec, has_netflix_authkey,
    queue_kodi_action, read_active_qr, resolve_accounts_home, write_active_qr,
    youtube_auth_state_with_cfg, ytfree_record_search,
};
use crate::common::{RuntimeConfig, kodi_jsonrpc, port_open};
use crate::qr_core::render_qr_png;
use crate::web_core::HttpRequest;
use crate::web_dash::render_screen;
use crate::web_proxy::{handle_csrf_json_post, send_bytes};

const HTML_ACCOUNTS: &str = include_str!("../../../assets/web/accounts.html");

#[must_use]
pub fn render_accounts_html(cfg: &RuntimeConfig, csrf_token: &str) -> String {
    render_screen(
        cfg,
        HTML_ACCOUNTS,
        csrf_token,
        "__INITIAL_ACCOUNTS_JSON__",
        &build_accounts_status(cfg, None),
    )
}

pub fn build_accounts_status(cfg: &RuntimeConfig, home_override: Option<&Path>) -> Value {
    let home = home_override.map_or_else(|| resolve_accounts_home(cfg, None), PathBuf::from);
    let lan_ip = detect_lan_ip();
    let kodi_alive = port_open(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, 80)
        && kodi_jsonrpc(&cfg.kodi_rpc_host, cfg.kodi_rpc_port, "JSONRPC.Ping", None, 1200)
            .ok()
            .and_then(|v| v.as_str().map(|s| s == "pong"))
            .unwrap_or(false);
    json!({
        "active_qr": read_active_qr(cfg),
        "services": detect_streaming_services_with_cfg(cfg, &home),
        "youtube_state": youtube_auth_state_with_cfg(cfg, &home),
        "netflix_authkey_present": has_netflix_authkey(&home),
        "kodi_alive": kodi_alive,
        "hub_url": format!("http://{lan_ip}:{}/accounts", cfg.web_hub_port),
    })
}

fn s_field<'a>(m: &'a Map<String, Value>, k: &str) -> &'a str {
    m.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

pub fn apply_accounts_action(cfg: &RuntimeConfig, patch: &Map<String, Value>) -> Result<Value, String> {
    apply_accounts_action_home(cfg, None, patch)
}

pub fn apply_accounts_action_home(
    cfg: &RuntimeConfig,
    home_override: Option<&Path>,
    patch: &Map<String, Value>,
) -> Result<Value, String> {
    let home = home_override.map_or_else(|| resolve_accounts_home(cfg, None), PathBuf::from);
    let action = s_field(patch, "action");

    match action {
        "play_youtube_free" => {
            let q = s_field(patch, "query_or_url");
            let q = if q.is_empty() { s_field(patch, "query") } else { q };
            let (addon_id, builtin, lbl) = if q.is_empty() {
                let b = find_service_spec("ytfree").map_or("", |s| s.open_builtin);
                (
                    "plugin.video.linuxbox.ytfree",
                    b.to_string(),
                    cfg.i18n_msg("accounts", "opening_ytfree", "Opening YouTube Free on TV"),
                )
            } else {
                let vid = ytfree_extract_video_id(q);
                if vid.is_empty() {
                    ytfree_record_search(&home, q)?;
                    let lbl = cfg
                        .i18n_msg("accounts", "searching_ytfree", "Searching '{query}' on YouTube Free")
                        .replace("{query}", q);
                    (
                        "plugin.video.linuxbox.ytfree",
                        format!(
                            "ActivateWindow(10025,\"plugin://plugin.video.linuxbox.ytfree/?action=search&q={}\",return)",
                            crate::accounts_core::url_encode_component(q)
                        ),
                        lbl,
                    )
                } else {
                    let lbl = cfg
                        .i18n_msg("accounts", "playing_ytfree", "Playing video {id} on TV")
                        .replace("{id}", &vid);
                    (
                        "plugin.video.youtube",
                        format!(
                            "PlayMedia(plugin://plugin.video.youtube/play/?video_id={})",
                            crate::accounts_core::url_encode_component(&vid)
                        ),
                        lbl,
                    )
                }
            };
            queue_kodi_action(
                cfg,
                &home,
                json!({
                    "action": "play_youtube_free",
                    "service_id": "ytfree",
                    "addon_id": addon_id,
                    "builtin": builtin,
                    "label": lbl,
                }),
            )?;
        }
        "connect_service" | "open_service" => apply_service_action(cfg, &home, action, patch)?,
        "send_kodi_text" => {
            let done = patch.get("done").and_then(Value::as_bool).unwrap_or(true);
            let txt = patch.get("text").and_then(Value::as_str).unwrap_or("");
            if txt.is_empty() {
                return Err("Provide text to send to Kodi keyboard.".into());
            }
            kodi_jsonrpc(
                &cfg.kodi_rpc_host,
                cfg.kodi_rpc_port,
                "Input.SendText",
                Some(json!({"text": txt, "done": done})),
                3000,
            )
            .map_err(|e| format!("Failed sending text to Kodi: {e}"))?;
        }
        _ => return Err(format!("Unknown action: {action}")),
    }

    Ok(build_accounts_status(cfg, Some(&home)))
}

fn apply_service_action(
    cfg: &RuntimeConfig,
    home: &Path,
    action: &str,
    patch: &Map<String, Value>,
) -> Result<(), String> {
    let sid = s_field(patch, "service_id");
    let svc = find_service_spec(sid).ok_or_else(|| format!("Unknown service: {sid}"))?;
    let disp_name = if svc.id == "ytfree" {
        cfg.i18n_msg("accounts", "ytfree_title", svc.name)
    } else {
        svc.name.to_string()
    };
    let (builtin, lbl) = if action == "connect_service" && svc.auth_kind != "free" {
        (
            svc.login_builtin,
            cfg.i18n_msg("accounts", "opening_login", "Opening login: {name}")
                .replace("{name}", &disp_name),
        )
    } else {
        (
            svc.open_builtin,
            cfg.i18n_msg("accounts", "opening_service", "Opening {name}")
                .replace("{name}", &disp_name),
        )
    };
    queue_kodi_action(
        cfg,
        home,
        json!({
            "action": action,
            "service_id": sid,
            "addon_id": svc.addon_id,
            "builtin": builtin,
            "label": lbl,
        }),
    )
}

pub fn handle_get_api_accounts(stream: &mut TcpStream, cfg: &RuntimeConfig) {
    let body = serde_json::to_vec(&build_accounts_status(cfg, None)).unwrap_or_else(|_| b"{}".to_vec());
    send_bytes(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        Some(&body),
        &[("Cache-Control", "no-store")],
    );
}

pub fn handle_post_api_accounts(
    stream: &mut TcpStream,
    req: &HttpRequest,
    csrf_token: &str,
    cfg: &RuntimeConfig,
) {
    handle_csrf_json_post(stream, req, csrf_token, |patch| apply_accounts_action(cfg, patch));
}

fn handle_qr_png_cli(args: &[String], qr_data: &str) -> i32 {
    let prefix = crate::ytfree_cmd::val_after(args, "--qr-prefix")
        .filter(|s| !s.is_empty())
        .unwrap_or("linuxbox-qr-");
    if let Some(out) = crate::ytfree_cmd::val_after(args, "--out") {
        let Ok(png) = render_qr_png(qr_data, 8, 4) else {
            eprintln!("Failed encoding QR");
            return 1;
        };
        let p = Path::new(out);
        if let Some(par) = p.parent()
            && !par.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(par);
        }
        return i32::from(fs::write(p, png).is_err());
    }
    match crate::ytfree_cmd::write_qr_tmp(qr_data, prefix, true) {
        Ok(path) => {
            println!("{path}");
            0
        }
        Err(err) => {
            eprintln!("Failed encoding QR: {err}");
            1
        }
    }
}

pub fn run_cli(cfg: &RuntimeConfig, args: &[String]) -> i32 {
    let home_dir = resolve_accounts_home(cfg, crate::ytfree_cmd::val_after(args, "--home"));
    if let Some(rc) = crate::ytfree_cmd::try_run_cli(cfg, &home_dir, args) {
        return rc;
    }
    if let Some(raw_patch) = crate::ytfree_cmd::val_after(args, "--apply-json") {
        let Ok(Value::Object(mut patch)) = serde_json::from_str::<Value>(raw_patch) else {
            println!("{}", json!({"ok": false, "error": "Invalid JSON object for --apply-json"}));
            return 1;
        };
        patch.remove("token");
        return match apply_accounts_action_home(cfg, Some(&home_dir), &patch) {
            Ok(mut res) => {
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("ok".into(), json!(true));
                }
                println!("{res}");
                0
            }
            Err(err) => {
                println!("{}", json!({"ok": false, "error": err}));
                1
            }
        };
    }
    if let Some(raw_qr) = crate::ytfree_cmd::val_after(args, "--write-active-qr") {
        let trimmed = raw_qr.trim();
        let payload = if trimmed.is_empty() || trimmed == "null" {
            None
        } else {
            let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
                return 1;
            };
            Some(v)
        };
        return if write_active_qr(cfg, &home_dir, payload).is_ok() {
            println!("ok");
            0
        } else {
            1
        };
    }
    if let Some(qr_data) = crate::ytfree_cmd::val_after(args, "--qr-png") {
        return handle_qr_png_cli(args, qr_data);
    }
    if args.iter().any(|a| a == "--status-json") {
        let mut st = build_accounts_status(cfg, Some(&home_dir));
        if let Some(obj) = st.as_object_mut() {
            obj.insert("home".into(), json!(home_dir.to_string_lossy()));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&st).unwrap_or_else(|_| "{}".into())
        );
        return 0;
    }
    println!(
        "Usage: linuxbox-daemon account-hub [--home <dir>] [--status-json] [--apply-json <json>] [--write-active-qr <json|null>] [--qr-png <text> [--qr-prefix <p>] [--out <path>]]"
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_accounts_action_home_queues_native_login_without_vault() {
        let base = std::env::temp_dir().join(format!("lb_acc_cmd_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let cfg = RuntimeConfig {
            kodi_action_file: base.join("ipc/action.json").to_string_lossy().into_owned(),
            ..RuntimeConfig::load()
        };
        let patch = serde_json::from_value(
            json!({"action": "connect_service", "service_id": "disney"}),
        )
        .unwrap();
        let st = apply_accounts_action_home(&cfg, Some(&base), &patch).unwrap();
        assert!(st.get("vault").is_none());
        let queued: Value = serde_json::from_str(&fs::read_to_string(&cfg.kodi_action_file).unwrap()).unwrap();
        assert_eq!(queued["action"], "connect_service");
        assert_eq!(queued["addon_id"], "slyguy.disney.plus");
        assert_eq!(queued["builtin"], "RunPlugin(plugin://slyguy.disney.plus/?_=login)");
        let _ = fs::remove_dir_all(&base);
    }
}
