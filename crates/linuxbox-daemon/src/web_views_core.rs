#![forbid(unsafe_code)]
//! Pure FP HTML escaping, script-safe JSON encoding, and Web Hub template renderers.

use serde_json::Value;

use crate::accounts_core::url_encode_component;

#[must_use]
pub fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

#[must_use]
pub fn json_for_script_tag(val: &Value) -> String {
    serde_json::to_string(val)
        .unwrap_or_else(|_| "{}".into())
        .replace("</", "<\\/")
}

#[must_use]
pub fn render_service_badges_html(services: &[(&str, u16, bool)]) -> String {
    use std::fmt::Write;
    let mut pills = String::new();
    for &(name, port, up) in services {
        let (cls, state) = if up {
            ("svc-pill svc-pill-on", "ON")
        } else {
            ("svc-pill svc-pill-off", "OFF")
        };
        let _ = write!(pills, "<span class=\"{cls}\">{} :{port} {state}</span>", html_escape(name));
    }
    format!("<div class=\"svc-badges\">{pills}</div>")
}

#[must_use]
pub fn render_extra_links_html(raw_links: &str) -> String {
    let mut links = Vec::new();
    for entry in raw_links.split([';', ',']) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(3, '|');
        let label = parts.next().unwrap_or("").trim();
        let port = parts.next().and_then(|p| p.trim().parse::<u16>().ok()).unwrap_or(0);
        let path = parts.next().map(str::trim).filter(|s| s.starts_with('/')).unwrap_or("/");
        if !label.is_empty() && port > 0 {
            links.push(format!(
                "<a class=\"btn btn-sec\" data-port=\"{port}\" data-path=\"{}\" href=\"#\">{} (:{port})</a>",
                html_escape(path),
                html_escape(label),
            ));
        }
    }
    links.join("\n    ")
}

#[must_use]
pub fn render_page_template(
    template: &str,
    csrf_token: &str,
    lang: &str,
    i18n_webhub: &Value,
    lan_url: &str,
    state_placeholder: &str,
    state_val: &Value,
) -> String {
    let i18n_json = json_for_script_tag(i18n_webhub);
    let st_json = json_for_script_tag(state_val);
    let lan_enc = url_encode_component(lan_url);
    template
        .replace("__CSRF_TOKEN__", &html_escape(csrf_token))
        .replace("__HTML_LANG__", &html_escape(lang))
        .replace("__I18N_WEBHUB_JSON__", &i18n_json)
        .replace("__LAN_URL__", &html_escape(lan_url))
        .replace("__LAN_URL_ENC__", &lan_enc)
        .replace(state_placeholder, &st_json)
}

#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn render_dash_view(
    template: &str,
    tele: &Value,
    csrf_token: &str,
    lang: &str,
    i18n_webhub: &Value,
    lan_url: &str,
    badges_html: &str,
    extra_links_html: &str,
    kodi_idle_label: &str,
    standby_label: &str,
) -> String {
    let u = |k: &str, d: u64| tele.get(k).and_then(Value::as_u64).unwrap_or(d);
    let s = |k: &str, d: &'static str| tele.get(k).and_then(Value::as_str).unwrap_or(d);
    let f = |k: &str| tele.get(k).and_then(Value::as_f64).unwrap_or(0.0);

    let (mem_used, mem_total, mem_avail) = (u("mem_used", 0), u("mem_total", 1024), u("mem_avail", 0));
    let (swap_used, swap_total) = (u("swap_used", 0), u("swap_total", 0));
    let mem_pct = ((mem_used.saturating_mul(100)) / mem_total.max(1)).min(100);
    let swap_pct = ((swap_used.saturating_mul(100)) / swap_total.max(1)).min(100);
    let cpu_freq = tele.get("cpu_freq_mhz").and_then(Value::as_u64).map_or_else(|| "--".into(), |v| format!("{v} MHz"));
    let gpu_freq = tele.get("gpu_freq_mhz").and_then(Value::as_u64).map_or_else(|| "--".into(), |v| format!("{v} MHz"));
    let kodi_alive = tele.get("kodi_alive").and_then(Value::as_bool).unwrap_or(false);
    let now_raw = s("now_playing", "").trim();
    let now_playing = if !now_raw.is_empty() {
        now_raw
    } else if kodi_alive {
        kodi_idle_label
    } else {
        standby_label
    };

    let base = render_page_template(template, csrf_token, lang, i18n_webhub, lan_url, "__UNUSED__", &Value::Null);
    let replacements = [
        ("__SESSION_MODE__", html_escape(s("session_mode", "linuxtv"))),
        ("__MEM_USED__", mem_used.to_string()),
        ("__MEM_TOTAL__", mem_total.to_string()),
        ("__MEM_PCT__", mem_pct.to_string()),
        ("__MEM_AVAIL__", mem_avail.to_string()),
        ("__CMA_FREE__", u("cma_free_mb", 0).to_string()),
        ("__CMA_TOTAL__", u("cma_total_mb", 0).to_string()),
        ("__ZRAM_ALGO__", html_escape(s("zram_algo", "lz4"))),
        ("__SWAP_USED__", swap_used.to_string()),
        ("__SWAP_TOTAL__", swap_total.to_string()),
        ("__SWAP_PCT__", swap_pct.to_string()),
        ("__SWAPPINESS__", html_escape(s("swappiness", "35"))),
        ("__DISK_USED__", format!("{:.2}", f("disk_used_gb"))),
        ("__DISK_TOTAL__", format!("{:.2}", f("disk_total_gb"))),
        ("__DISK_PCT__", u("disk_pct", 0).to_string()),
        ("__GPU_GOV__", html_escape(s("gpu_gov", "--"))),
        ("__SOC_TEMP__", html_escape(s("soc_temp", "--"))),
        ("__CPU_FREQ__", html_escape(&cpu_freq)),
        ("__GPU_FREQ__", html_escape(&gpu_freq)),
        ("__LOAD_AVG__", html_escape(s("load_avg", "--"))),
        ("__UPTIME__", html_escape(s("uptime", "--"))),
        ("__NOW_PLAYING__", html_escape(now_playing)),
        ("__SERVICE_BADGES__", badges_html.to_string()),
        ("__EXTRA_LINKS__", extra_links_html.to_string()),
    ];
    let mut page = base;
    for (pat, val) in replacements {
        page = page.replace(pat, &val);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_dash_template_and_neutralizes_script_tags() {
        let tpl = include_str!("../../../assets/web/dash.html");
        let tele = json!({
            "mem_used": 256, "mem_total": 1024, "mem_avail": 768,
            "swap_used": 32, "swap_total": 512, "zram_algo": "lz4",
            "swappiness": "35", "cma_free_mb": 96, "cma_total_mb": 128,
            "disk_used_gb": 2.5, "disk_total_gb": 14.25, "disk_pct": 18,
            "gpu_gov": "simple_ondemand", "soc_temp": "52.0 C",
            "cpu_freq_mhz": 1200, "gpu_freq_mhz": 500,
            "load_avg": "0.10 0.08 0.05", "uptime": "1h 5m",
            "session_mode": "linuxtv", "kodi_alive": true, "now_playing": "<Live>",
        });
        let badges = render_service_badges_html(&[("SSH", 22, true)]);
        let extra = render_extra_links_html("Navidrome|4533|/app;Bad|abc|/");
        let html = render_dash_view(
            tpl,
            &tele,
            "tok<1>",
            "en-US",
            &json!({"hub_title": "Test"}),
            "http://127.0.0.1:8080",
            &badges,
            &extra,
            "Kodi ready (idle)",
            "Desktop / Standby mode",
        );
        assert!(html.contains("256 MB / 1024 MB"));
        assert!(html.contains("&lt;Live&gt;"));
        assert!(html.contains("tok&lt;1&gt;"));
        assert!(html.contains("data-port=\"4533\""));
        assert!(html.contains("http://127.0.0.1:8080"));
        assert!(html.contains("http%3A%2F%2F127.0.0.1%3A8080"));
        assert!(!html.contains("__LAN_URL__"));
        assert!(!html.contains("__SESSION_MODE__"));
        assert_eq!(json_for_script_tag(&json!({"x": "</script>"})), "{\"x\":\"<\\/script>\"}");
    }
}
