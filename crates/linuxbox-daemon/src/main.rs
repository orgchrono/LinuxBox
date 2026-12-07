mod accounts_cmd;
mod accounts_core;
mod accounts_detect;
mod accounts_ipc;
mod accounts_store;
mod adb_core;
mod adb_daemon;
mod adb_streams;
mod adb_sync;
mod auth_ctl;
mod cast_core;
mod cast_ctl;
mod common;
mod common_cfg;
mod common_env;
mod common_soc_core;
mod desktop_core;
mod desktop_ctl;
mod device_login_core;
mod display_core;
mod display_ctl;
mod edid_core;
mod expand_core;
mod expand_rootfs;
mod extlinux_cmd;
mod extlinux_core;
mod hw_probe_cmd;
mod hw_probe_core;
mod hw_probe_export_core;
mod hw_probe_sysfs;
mod input_bridge;
mod input_bridge_core;
mod input_keycodes_core;
mod input_uinput;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_actions_exec;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_bindings;
mod ir_cli;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_core;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_daemon;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_dispatch;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_hw;
mod ir_mouse_cfg_core;
mod ir_mouse_core;
mod ir_overrides_core;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_session;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod ir_uinput;
mod led_cli;
mod led_config_core;
mod led_daemon;
mod led_effects_core;
mod led_gpio;
mod led_pwm;
mod led_rt;
mod led_hw_cmd;
mod led_ini_core;
mod led_inspect_core;
mod led_math_core;
mod led_net;
mod led_patterns_core;
mod led_preset_core;
mod led_rpc_cmd;
mod led_state_core;
mod led_targets_core;
mod linuxtv_addons_core;
mod linuxtv_addon_xml_core;
mod linuxtv_archive_core;
mod linuxtv_assets;
mod linuxtv_dialog_skin_core;
mod linuxtv_init_cmd;
mod linuxtv_po_core;
mod linuxtv_ramcache;
mod linuxtv_setup_cmd;
mod linuxtv_setup_core;
mod linuxtv_skin_core;
mod linuxtv_skin_fs;
mod linuxtv_streaming_sync;
mod linuxtv_sync;
mod linuxtv_widevine;
mod linuxtv_xml_core;
mod linuxtv_youtube_core;
mod perf_hud;
mod perf_hud_core;
mod perf_hud_fmt_core;
mod perf_hud_font_core;
mod perf_hud_img_core;
mod perf_hud_sysfs;
mod playback_markers_core;
mod png_core;
mod profile_cmd;
mod qr_core;
mod qr_ecc_core;
mod self_test;
mod session_ctl;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod splash;
mod sqlite_ro_core;
mod sqlite_wal_core;
mod theme_core;
mod web_auth;
mod web_auth_core;
mod web_cast;
mod web_core;
mod web_dev;
mod web_dev_core;
mod web_hub;
mod web_leds;
mod web_proxy;
mod web_qr_core;
mod web_routes;
mod web_settings;
mod web_settings_apply;
mod web_settings_core;
mod web_telemetry;
mod web_wifi;
mod wifi_core;
mod wifi_ctl;
mod ytfree_cmd;

use crate::common::{RuntimeConfig, install_signal_handlers};

fn main() {
    install_signal_handlers();

    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map_or("", String::as_str);
    let rest = if args.len() > 2 { &args[2..] } else { &[] };

    let code = match mode {
        "web-hub" => web_hub::run(rest),
        "led-daemon" => {
            let cfg = RuntimeConfig::load();
            led_daemon::run(&cfg)
        }
        "led-ctl" => {
            let cfg = RuntimeConfig::load();
            led_cli::run(&cfg, rest)
        }
        "ir-daemon" => {
            let cfg = RuntimeConfig::load();
            ir_daemon::run(&cfg, rest)
        }
        "splash" => {
            let cfg = RuntimeConfig::load();
            splash::run(&cfg, rest)
        }
        "expand-rootfs" => expand_rootfs::run(),
        "extlinux-sync" => {
            let cfg = RuntimeConfig::load();
            extlinux_cmd::run(&cfg, rest)
        }
        "hw-probe" => {
            let cfg = RuntimeConfig::load();
            hw_probe_cmd::run(&cfg, rest)
        }
        "kodi-ping" => {
            let cfg = RuntimeConfig::load();
            extlinux_cmd::run_kodi_ping(&cfg, rest)
        }
        "kodi-graceful-stop" => {
            let cfg = RuntimeConfig::load();
            extlinux_cmd::run_kodi_graceful_stop(&cfg, rest)
        }
        "linuxtv-sync" => {
            let cfg = RuntimeConfig::load();
            linuxtv_sync::run(&cfg, rest)
        }
        "linuxtv-init" => {
            let cfg = RuntimeConfig::load();
            linuxtv_init_cmd::run(&cfg, rest)
        }
        "linuxtv-setup" => {
            let cfg = RuntimeConfig::load();
            linuxtv_setup_cmd::run(&cfg, rest)
        }
        "profile-query" => profile_cmd::run(rest),
        "account-hub" => accounts_cmd::run_cli(&RuntimeConfig::load(), rest),
        "perf-hud" => {
            perf_hud::run_cli(rest);
            0
        }
        "desktop-ctl" => desktop_ctl::run(&RuntimeConfig::load(), rest),
        "session-ctl" => session_ctl::run(&RuntimeConfig::load(), rest),
        "auth-ctl" => auth_ctl::run(&RuntimeConfig::load(), rest),
        "settings-ctl" => match rest.first().map_or("status", String::as_str) {
            "status" => web_settings::run_settings_status_json(&RuntimeConfig::load()),
            "apply" => web_settings::run_apply_settings_json(&RuntimeConfig::load(), rest.get(1).map_or("{}", String::as_str)),
            _ => { eprintln!("Usage: linuxbox-daemon settings-ctl <status|apply <json>>"); 2 }
        },
        "display-ctl" => display_ctl::run_cli(&RuntimeConfig::load(), rest),
        "wifi-ctl" => wifi_ctl::run_cli(&RuntimeConfig::load(), rest),
        "cast-ctl" => cast_ctl::run_cli(&RuntimeConfig::load(), rest),
        "input-bridge" => input_bridge::run_cli(&RuntimeConfig::load(), rest),
        "adb-daemon" => adb_daemon::run_cli(&RuntimeConfig::load(), rest),
        "self-test" => self_test::run_cli(rest),
        "playback-plan" => extlinux_cmd::run_playback_plan(rest),
        "--version" | "-V" => {
            println!(
                "linuxbox-daemon {} ({})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::ARCH
            );
            0
        }
        _ => {
            eprintln!("Usage: linuxbox-daemon <web-hub|led-daemon|led-ctl|ir-daemon|splash|expand-rootfs|extlinux-sync|hw-probe|adb-daemon|cast-ctl|input-bridge|self-test|kodi-ping|kodi-graceful-stop|linuxtv-sync|linuxtv-init|linuxtv-setup|profile-query|account-hub|perf-hud|desktop-ctl|session-ctl|auth-ctl|settings-ctl|display-ctl|wifi-ctl|playback-plan|--version> [args]");
            2
        }
    };
    std::process::exit(code);
}
