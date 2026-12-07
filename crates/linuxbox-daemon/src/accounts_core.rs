//! Pure FCIS streaming accounts catalog, XML, and `YouTube` auth state.
#![forbid(unsafe_code)]

use serde_json::{Value, json};

pub struct ServiceSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub addon_id: &'static str,
    pub auth_kind: &'static str,
    pub category: &'static str,
    pub login_builtin: &'static str,
    pub open_builtin: &'static str,
}

pub const STREAMING_SERVICES: [ServiceSpec; 10] = [
    ServiceSpec { id: "youtube", name: "YouTube", addon_id: "plugin.video.youtube", auth_kind: "device_code", category: "google", login_builtin: "RunPlugin(plugin://plugin.video.youtube/sign/in/)", open_builtin: "ActivateWindow(10025,\"plugin://plugin.video.youtube/\",return)" },
    ServiceSpec { id: "ytfree", name: "YouTube Free (No API)", addon_id: "plugin.video.linuxbox.ytfree", auth_kind: "free", category: "free", login_builtin: "ActivateWindow(10025,\"plugin://plugin.video.linuxbox.ytfree/\",return)", open_builtin: "ActivateWindow(10025,\"plugin://plugin.video.linuxbox.ytfree/\",return)" },
    ServiceSpec { id: "disney", name: "Disney+", addon_id: "slyguy.disney.plus", auth_kind: "device_code_or_email", category: "streaming", login_builtin: "RunPlugin(plugin://slyguy.disney.plus/?_=login)", open_builtin: "ActivateWindow(10025,\"plugin://slyguy.disney.plus/\",return)" },
    ServiceSpec { id: "netflix", name: "Netflix", addon_id: "plugin.video.netflix", auth_kind: "email_or_authkey", category: "streaming", login_builtin: "ActivateWindow(10025,\"plugin://plugin.video.netflix/\",return)", open_builtin: "ActivateWindow(10025,\"plugin://plugin.video.netflix/\",return)" },
    ServiceSpec { id: "prime", name: "Prime Video", addon_id: "plugin.video.amazon-test", auth_kind: "email_password", category: "streaming", login_builtin: "RunPlugin(plugin://plugin.video.amazon-test/?mode=LogIn)", open_builtin: "ActivateWindow(10025,\"plugin://plugin.video.amazon-test/\",return)" },
    ServiceSpec { id: "max", name: "HBO Max", addon_id: "slyguy.max", auth_kind: "device_code", category: "streaming", login_builtin: "RunPlugin(plugin://slyguy.max/?_=login)", open_builtin: "ActivateWindow(10025,\"plugin://slyguy.max/\",return)" },
    ServiceSpec { id: "paramount", name: "Paramount+", addon_id: "slyguy.paramount.plus", auth_kind: "device_code_or_email", category: "streaming", login_builtin: "RunPlugin(plugin://slyguy.paramount.plus/?_=login)", open_builtin: "ActivateWindow(10025,\"plugin://slyguy.paramount.plus/\",return)" },
    ServiceSpec { id: "pluto", name: "Pluto TV", addon_id: "slyguy.pluto.tv.provider", auth_kind: "free", category: "free", login_builtin: "ActivateWindow(10025,\"plugin://slyguy.pluto.tv.provider/\",return)", open_builtin: "ActivateWindow(10025,\"plugin://slyguy.pluto.tv.provider/\",return)" },
    ServiceSpec { id: "samsung", name: "Samsung TV Plus", addon_id: "slyguy.samsung.tv.plus", auth_kind: "free", category: "free", login_builtin: "ActivateWindow(10025,\"plugin://slyguy.samsung.tv.plus/\",return)", open_builtin: "ActivateWindow(10025,\"plugin://slyguy.samsung.tv.plus/\",return)" },
    ServiceSpec { id: "plex", name: "Plex Live", addon_id: "slyguy.plex.live", auth_kind: "free", category: "free", login_builtin: "ActivateWindow(10025,\"plugin://slyguy.plex.live/\",return)", open_builtin: "ActivateWindow(10025,\"plugin://slyguy.plex.live/\",return)" },
];

pub fn find_service(id: &str) -> Option<&'static ServiceSpec> {
    STREAMING_SERVICES.iter().find(|s| s.id == id)
}

pub fn unquote_json_scalar(raw: &str) -> String {
    let txt = raw.trim();
    if txt.starts_with('"') && txt.ends_with('"') && txt.len() >= 2
        && let Ok(Value::String(s)) = serde_json::from_str(txt)
    {
        return s;
    }
    txt.to_string()
}

pub fn strip_google_client_suffix(client_id: &str) -> String {
    let clean: String = client_id.split_whitespace().collect();
    clean.strip_suffix(".apps.googleusercontent.com").unwrap_or(&clean).to_string()
}

pub fn split_yt_tokens(raw: &str) -> [String; 4] {
    let mut out = [String::new(), String::new(), String::new(), String::new()];
    if !raw.is_empty() {
        for (i, p) in raw.split('|').take(4).enumerate() {
            out[i] = p.trim().to_string();
        }
    }
    out
}

pub fn parse_youtube_settings_xml(raw: &str) -> (String, String, String) {
    let mut map = std::collections::BTreeMap::new();
    let mut pos = 0usize;
    while let Some(rel) = raw[pos..].find("<setting") {
        let s_idx = pos + rel;
        let Some(gt) = raw[s_idx..].find('>') else { break };
        let tag = &raw[s_idx..=(s_idx + gt)];
        if let Some(id) = extract_xml_attr(tag, "id") {
            let val = if tag.ends_with("/>") {
                String::new()
            } else if let Some(end_rel) = raw[s_idx + gt + 1..].find("</setting>") {
                raw[s_idx + gt + 1..s_idx + gt + 1 + end_rel].trim().to_string()
            } else {
                String::new()
            };
            map.insert(id, val);
        }
        pos = s_idx + gt + 1;
    }
    (
        map.remove("youtube.api.key").unwrap_or_default(),
        map.remove("youtube.api.id").unwrap_or_default(),
        map.remove("youtube.api.secret").unwrap_or_default(),
    )
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    for q in ['"', '\''] {
        let pat = format!("{attr}={q}");
        if let Some(i) = tag.find(&pat) {
            let rest = &tag[i + pat.len()..];
            if let Some(e) = rest.find(q) {
                return Some(rest[..e].to_string());
            }
        }
    }
    None
}

pub fn build_youtube_auth_state(
    settings_keys: (String, String, String),
    store_keys: (String, String, String),
    access_manager: Option<&Value>,
) -> Value {
    let (s_key, s_id, s_sec) = settings_keys;
    let (j_key, j_id, j_sec) = store_keys;
    let api_key = if s_key.is_empty() { &j_key } else { &s_key };
    let client_id = if s_id.is_empty() { &j_id } else { &s_id };
    let client_secret = if s_sec.is_empty() { &j_sec } else { &s_sec };
    let api_v3_ready = !api_key.is_empty() && !client_id.is_empty() && !client_secret.is_empty();
    let keys_synced = !s_key.is_empty() && !s_id.is_empty() && !s_sec.is_empty()
        && s_key == j_key && strip_google_client_suffix(&s_id) == strip_google_client_suffix(&j_id) && s_sec == j_sec;

    let (mut slots_tv, mut slots_user, mut slots_vr) = (false, false, false);
    let mut user_name = String::new();
    if let Some(am) = access_manager.and_then(|v| v.get("access_manager")) {
        let cur_idx = am.get("current_user").map_or_else(|| "0".into(), |v| match v { Value::String(s) => s.clone(), _ => v.to_string() });
        if let Some(uobj) = am.get("users").and_then(|u| u.get(&cur_idx)).and_then(Value::as_object) {
            user_name = uobj.get("name").and_then(Value::as_str).unwrap_or("").trim().to_string();
            let at = split_yt_tokens(uobj.get("access_token").and_then(Value::as_str).unwrap_or(""));
            let rt = split_yt_tokens(uobj.get("refresh_token").and_then(Value::as_str).unwrap_or(""));
            slots_tv = !at[0].is_empty() && !rt[0].is_empty();
            slots_user = !at[1].is_empty() && !rt[1].is_empty();
            slots_vr = !at[2].is_empty() && !rt[2].is_empty();
        }
    }
    let any_slot = slots_tv || slots_user || slots_vr;
    let status = if api_v3_ready && slots_tv && slots_user && slots_vr {
        "connected"
    } else if api_v3_ready && !any_slot {
        "ready_for_oauth"
    } else if !api_v3_ready && !any_slot {
        "api_missing"
    } else {
        "partial"
    };
    let active_order: &[(&str, bool)] = if api_v3_ready {
        &[("tv", slots_tv), ("user", slots_user), ("vr", slots_vr)]
    } else {
        &[("tv", slots_tv), ("vr", slots_vr)]
    };
    let missing: Vec<&str> = active_order.iter().filter_map(|&(n, ok)| (!ok).then_some(n)).collect();
    let next_slot = missing.first().copied().unwrap_or("");
    let next_label = match next_slot {
        "tv" => "YouTube on TV",
        "user" => "Personal Google API (YouTube)",
        "vr" => "YouTube VR",
        _ => "",
    };
    let step_total = missing.len();
    let step_index = usize::from(!missing.is_empty());
    let step_label = if next_slot.is_empty() { String::new() } else { format!("Step 1/{step_total}: {next_label}") };
    let summary = match status {
        "connected" => "API v3 + TV + User + VR active".into(),
        "ready_for_oauth" => "API v3 ready — authorize OAuth".into(),
        "api_missing" => "Google API v3 not configured (or use YouTube Free)".into(),
        _ if !api_v3_ready => {
            let act: Vec<&str> = [("TV", slots_tv), ("VR", slots_vr)].into_iter().filter_map(|(k, b)| b.then_some(k)).collect();
            format!("Partial ({} — missing Google API v3 key)", if act.is_empty() { "no login".into() } else { act.join("/") })
        }
        _ => format!("Partial (API v3 ready — missing OAuth: {})", missing.join(", ")),
    };
    let prefix: String = strip_google_client_suffix(client_id).chars().take(14).collect();
    json!({
        "status": status, "api_v3_ready": api_v3_ready, "keys_synced": keys_synced,
        "oauth_ready": any_slot && missing.is_empty(),
        "has_api_key": !api_key.is_empty(), "has_client_id": !client_id.is_empty(), "has_client_secret": !client_secret.is_empty(),
        "client_id_prefix": prefix, "user_name": user_name,
        "slots": {"tv": slots_tv, "user": slots_user, "vr": slots_vr},
        "missing_slots": missing, "next_slot": next_slot, "step_index": step_index,
        "step_total": step_total, "step_label": step_label, "summary": summary,
    })
}

pub fn ytfree_extract_video_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() == 11 && trimmed.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return trimmed.to_string();
    }
    for marker in ["v=", "/shorts/", "/live/", "youtu.be/"] {
        if let Some(i) = trimmed.find(marker) {
            let cand: String = trimmed[i + marker.len()..].chars().take(11).collect();
            if cand.len() == 11 && cand.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                return cand;
            }
        }
    }
    String::new()
}

pub fn url_encode_component(raw: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xml_yt_states_and_video_ids() {
        let xml = "<settings version=\"2\"><setting id=\"youtube.api.key\">K1</setting><setting id=\"youtube.api.id\">C1</setting><setting id=\"youtube.api.secret\">S1</setting></settings>";
        assert_eq!(parse_youtube_settings_xml(xml), ("K1".into(), "C1".into(), "S1".into()));

        let s_none = build_youtube_auth_state((String::new(), String::new(), String::new()), (String::new(), String::new(), String::new()), None);
        assert_eq!(s_none["status"], "api_missing");
        let s_rdy = build_youtube_auth_state(("K".into(), "C".into(), "S".into()), ("K".into(), "C".into(), "S".into()), None);
        assert_eq!(s_rdy["status"], "ready_for_oauth");
        let am = json!({"access_manager": {"current_user": "0", "users": {"0": {"name": "Box", "access_token": "a|b|c", "refresh_token": "r1|r2|r3"}}}});
        assert_eq!(build_youtube_auth_state(("K".into(), "C".into(), "S".into()), ("K".into(), "C".into(), "S".into()), Some(&am))["status"], "connected");
        assert_eq!(build_youtube_auth_state((String::new(), String::new(), String::new()), (String::new(), String::new(), String::new()), Some(&am))["status"], "partial");

        assert_eq!(ytfree_extract_video_id("https://youtu.be/dQw4w9WgXcQ?t=1"), "dQw4w9WgXcQ");
    }
}
