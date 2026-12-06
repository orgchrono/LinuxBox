//! MVVM ViewModel/Shell adapters for `/` Dashboard, `/clock`, and shared page rendering.

use serde_json::Value;

use crate::accounts_store::detect_lan_ip;
use crate::common::{RuntimeConfig, parse_env_file, port_open};
use crate::web_qr_core::build_hub_lan_url;
use crate::web_telemetry::collect_telemetry;
use crate::web_views_core::{
    render_dash_view, render_extra_links_html, render_page_template, render_service_badges_html,
};

const HTML_DASH: &str = include_str!("../../../assets/web/dash.html");
const HTML_CLOCK: &str = include_str!("../../../assets/web/clock.html");

#[must_use]
pub fn detect_hub_lan_url(cfg: &RuntimeConfig) -> String {
    build_hub_lan_url(&detect_lan_ip(), cfg.web_hub_port)
}

#[must_use]
pub fn render_screen(
    cfg: &RuntimeConfig,
    template: &str,
    csrf_token: &str,
    state_placeholder: &str,
    state_val: &Value,
) -> String {
    let i18n_webhub = cfg.i18n_section("webhub");
    let lan_url = detect_hub_lan_url(cfg);
    render_page_template(
        template,
        csrf_token,
        cfg.locale_tag(),
        &i18n_webhub,
        &lan_url,
        state_placeholder,
        state_val,
    )
}

fn collect_service_badges(cfg: &RuntimeConfig) -> String {
    let ports: [(&str, u16); 7] = [
        ("DNS AdBlock", 53),
        ("MPD", 6600),
        ("AirPlay", 5000),
        ("MQTT", 1883),
        ("Syncthing", 8384),
        ("Transmission", 9091),
        ("VNC", cfg.vnc_port),
    ];
    let probes: Vec<(&str, u16, bool)> = ports
        .iter()
        .map(|&(name, port)| (name, port, port_open("127.0.0.1", port, 25)))
        .collect();
    render_service_badges_html(&probes)
}

fn load_runtime_extra_links(cfg: &RuntimeConfig) -> String {
    let rt_path = cfg
        .constants
        .get("paths")
        .and_then(|p| p.get("runtime_env"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("/etc/linuxbox/runtime.env");
    let mut env_map = parse_env_file(rt_path);
    if env_map.is_empty() && rt_path == "/etc/linuxbox/runtime.env" {
        env_map = parse_env_file("/etc/btv/runtime.env");
    }
    let raw = [
        "LINUXBOX_WEB_HUB_LINKS",
        "BTV_WEB_HUB_LINKS",
        "LINUXBOX_EXTRA_LINKS",
        "BTV_EXTRA_LINKS",
    ]
    .into_iter()
    .find_map(|k| env_map.get(k))
    .map_or("", String::as_str);
    let rendered = render_extra_links_html(raw);
    if rendered.is_empty() {
        "<div class=\"sub\" data-i18n=\"dash_net_none\">No optional network services active.</div>".to_string()
    } else {
        rendered
    }
}

#[must_use]
pub fn render_dash_html(cfg: &RuntimeConfig, csrf_token: &str) -> String {
    let tele = collect_telemetry(cfg);
    let badges = collect_service_badges(cfg);
    let extra = load_runtime_extra_links(cfg);
    let idle = cfg.i18n_msg("webhub", "kodi_ready_idle", "Kodi ready (idle)");
    let standby = cfg.i18n_msg("webhub", "desktop_standby", "Desktop / Standby mode");
    let i18n_webhub = cfg.i18n_section("webhub");
    let lan_url = detect_hub_lan_url(cfg);
    render_dash_view(
        HTML_DASH,
        &tele,
        csrf_token,
        cfg.locale_tag(),
        &i18n_webhub,
        &lan_url,
        &badges,
        &extra,
        &idle,
        &standby,
    )
}

#[must_use]
pub fn render_clock_html(cfg: &RuntimeConfig, csrf_token: &str) -> String {
    render_screen(cfg, HTML_CLOCK, csrf_token, "__UNUSED__", &Value::Null)
}
