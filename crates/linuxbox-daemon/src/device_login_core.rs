#![forbid(unsafe_code)]
//! Pure parsers for Kodi device-login dialogs, InnerTube/Invidious feeds, and prompt matching.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::accounts_core::url_encode_component;

pub const INNERTUBE_FEEDS: [(&str, &str); 4] = [
    ("music", "UC-9-kyTW8ZkZNDHQJ6FgpwQ"),
    ("gaming", "UCOpNcN46UbXVtpKMrmU4Abg"),
    ("news", "UCYfdidRxbB8Qhf0Nx7ioOYw"),
    ("sports", "UCEgdi0XIXXZ-qJOFPf4JSKw"),
];

pub fn strip_kodi_bbcode(raw: &str) -> String {
    let text = raw.replace("[CR]", "\n").replace("[cr]", "\n");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(pos) = rest.find('[') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(end) = after.find(']') {
            let tag = after[..end].trim();
            let low = tag.trim_start_matches('/').to_ascii_lowercase();
            let is_bb = matches!(low.as_str(), "b" | "i" | "uppercase" | "light") || low.starts_with("color ");
            if is_bb {
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after;
    }
    out.push_str(rest);
    out.trim().to_string()
}

pub fn build_activation_qr_url(url: &str, code: &str) -> String {
    let trimmed = url.trim().trim_end_matches(['.', ',', ';', ':', ')']);
    if trimmed.is_empty() {
        return String::new();
    }
    let full = if trimmed.to_ascii_lowercase().starts_with("http://")
        || trimmed.to_ascii_lowercase().starts_with("https://")
    {
        trimmed.to_string()
    } else {
        format!("https://{}", trimmed.trim_start_matches('/'))
    };
    let low = full.to_ascii_lowercase();
    let cc = code.trim();
    if !cc.is_empty() {
        if low.contains("google.com/device") {
            return format!("https://www.google.com/device?user_code={}", url_encode_component(cc));
        }
        if low.contains("youtube.com/activate") {
            return format!("https://www.youtube.com/activate?user_code={}", url_encode_component(cc));
        }
    }
    full
}

fn find_first_url(text: &str) -> Option<String> {
    let low = text.to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        if let Some(i) = low.find(scheme) {
            let tok: String = text[i..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '<' | '>' | ')')).collect();
            return Some(tok.trim_end_matches(['.', ',', ';', ':']).to_string());
        }
    }
    for tok in text.split_whitespace() {
        let clean = tok.trim_matches(|c: char| matches!(c, '(' | ')' | '"' | '\'' | ',' | ';'));
        if clean.contains('/') && !clean.contains('@') && !clean.starts_with('/') {
            let host = clean.split('/').next().unwrap_or("");
            if host.contains('.') && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
                return Some(clean.trim_end_matches(['.', ',', ';', ':']).to_string());
            }
        }
    }
    None
}

fn is_device_code_token(raw: &str) -> bool {
    let clean = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    if clean.len() < 6 || clean.len() > 16 || clean.contains("--") {
        return false;
    }
    if clean.contains('-') {
        let parts: Vec<&str> = clean.split('-').collect();
        return (2..=4).contains(&parts.len()) && parts.iter().all(|p| (3..=5).contains(&p.len()) && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    }
    clean.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        && clean.chars().any(|c| c.is_ascii_alphabetic())
        && clean.chars().any(|c| c.is_ascii_digit())
}

fn extract_device_code(text: &str, display_url: &str) -> String {
    let url_low = display_url.to_ascii_lowercase();
    for tok in text.split_whitespace() {
        let cand = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-').to_ascii_uppercase();
        if !cand.is_empty() && !url_low.contains(&cand.to_ascii_lowercase()) && is_device_code_token(&cand) {
            return cand;
        }
    }
    String::new()
}

pub fn extract_device_login(heading: &str, body: &str, fallback_hub_url: &str, yt_step_label: &str) -> Option<Value> {
    let clean_h = strip_kodi_bbcode(heading);
    let clean_b = strip_kodi_bbcode(body);
    let combined = match (clean_h.is_empty(), clean_b.is_empty()) {
        (true, true) => return None,
        (true, false) => clean_b.clone(),
        (false, true) => clean_h.clone(),
        (false, false) => format!("{clean_h}\n{clean_b}"),
    };
    let Some(display_url) = find_first_url(&combined) else {
        let clow = combined.to_ascii_lowercase();
        let hub = fallback_hub_url.trim();
        let is_netflix_login = (clow.contains("nfauthentication")
            || clow.contains("chave de autentica")
            || clow.contains("authentication key")
            || (clow.contains("github") && clow.contains("login"))
            || (clow.contains("e-mail") && clow.contains("senha")))
            && !hub.is_empty();
        return is_netflix_login.then(|| {
            json!({
                "kind": "netflix_guide",
                "url": hub,
                "qr_url": hub,
                "code": "NETFLIX",
                "heading": "Netflix • Login",
                "hint": "Scan QR to type on phone or manage key",
                "body": clean_b,
            })
        });
    };
    let code = extract_device_code(&combined, &display_url);
    let qr_url = build_activation_qr_url(&display_url, &code);
    let ulow = display_url.to_ascii_lowercase();
    let (kind, hint) = if ulow.contains("google.com/device") || ulow.contains("youtube.com/activate") {
        let h = if yt_step_label.trim().is_empty() { "Authorize on your phone and wait for the next step" } else { yt_step_label.trim() };
        ("youtube_oauth", h)
    } else {
        ("device_code", "Scan the QR code to activate directly on the provider website")
    };
    Some(json!({
        "kind": kind,
        "url": display_url,
        "qr_url": qr_url,
        "code": code,
        "heading": clean_h,
        "hint": hint,
        "body": clean_b,
    }))
}

fn yt_runs_text(val: Option<&Value>) -> String {
    let Some(v) = val else { return String::new() };
    if let Some(s) = v.as_str() {
        return s.trim().to_string();
    }
    if let Some(s) = v.get("simpleText").and_then(Value::as_str) {
        return s.trim().to_string();
    }
    if let Some(arr) = v.get("runs").and_then(Value::as_array) {
        return arr.iter().filter_map(|r| r.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("").trim().to_string();
    }
    String::new()
}

fn parse_dur_secs(raw: &str) -> u64 {
    raw.split(':').filter_map(|p| p.trim().parse::<u64>().ok()).fold(0u64, |acc, v| acc * 60 + v)
}

pub fn parse_innertube_renderers(root: &Value, max_results: usize) -> Vec<Value> {
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    let mut stack = vec![root];
    while let Some(cur) = stack.pop() {
        if items.len() >= max_results {
            break;
        }
        match cur {
            Value::Array(arr) => {
                for el in arr.iter().rev() { stack.push(el); }
            }
            Value::Object(map) => {
                for key in ["videoRenderer", "compactVideoRenderer", "gridVideoRenderer"] {
                    if let Some(Value::Object(r)) = map.get(key) {
                        let vid = r.get("videoId").and_then(Value::as_str).unwrap_or("").trim();
                        if vid.len() == 11 && seen.insert(vid.to_string()) {
                            let title = yt_runs_text(r.get("title"));
                            let ch = ["ownerText", "shortBylineText", "longBylineText"]
                                .into_iter().map(|k| yt_runs_text(r.get(k))).find(|s| !s.is_empty()).unwrap_or_default();
                            let dur = yt_runs_text(r.get("lengthText"));
                            let views = {
                                let v1 = yt_runs_text(r.get("shortViewCountText"));
                                if v1.is_empty() { yt_runs_text(r.get("viewCountText")) } else { v1 }
                            };
                            items.push(json!({
                                "video_id": vid,
                                "title": if title.is_empty() { vid } else { &title },
                                "channel": ch,
                                "duration": dur,
                                "duration_sec": parse_dur_secs(&dur),
                                "views": views,
                                "thumb": format!("https://i.ytimg.com/vi/{vid}/hqdefault.jpg"),
                            }));
                        }
                    }
                }
                for v in map.values().rev() {
                    if matches!(v, Value::Object(_) | Value::Array(_)) { stack.push(v); }
                }
            }
            _ => {}
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_device_codes_and_innertube_items() {
        let dlg = extract_device_login("[B]Google[/B]", "Go to https://www.google.com/device and enter ABCD-EFGH", "", "").unwrap();
        assert_eq!(dlg["kind"], "youtube_oauth");
        assert_eq!(dlg["code"], "ABCD-EFGH");
        assert_eq!(dlg["qr_url"], "https://www.google.com/device?user_code=ABCD-EFGH");

        let nf = extract_device_login("Login", "Escolha o método de login: use a chave de autenticação, instruções no Leiame do GitHub", "http://192.168.100.21:8080/accounts", "").unwrap();
        assert_eq!(nf["kind"], "netflix_guide");
        assert_eq!(nf["qr_url"], "http://192.168.100.21:8080/accounts");

        let yt = json!({"contents": [{"videoRenderer": {"videoId": "dQw4w9WgXcQ", "title": {"simpleText": "Demo"}, "lengthText": {"simpleText": "3:33"}}}]});
        let items = parse_innertube_renderers(&yt, 10);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["title"], "Demo");
    }
}
