//! Native Rust entrypoint for `linuxbox-daemon self-test --spec-hex <hex>`.

mod desktop;
mod desktop_core;
mod e2e_core;
mod e2e_suites;
mod helpers;
mod leds;
mod linuxtv;
mod services;
mod system;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::Value;

use helpers::{CheckFn, CheckOutcome, SelfTestSpec};

fn suite_checks(suite: &str) -> &'static [(&'static str, CheckFn)] {
    match suite {
        "system" => &[
            ("passwd_bash", system::check_passwd_bash),
            ("gnu_toolchain", system::check_gnu_toolchain),
            ("dir_permissions", system::check_dir_permissions),
            ("home_ownership", system::check_home_ownership),
            ("kernel_memory", system::check_kernel_memory),
            ("openrc_clean", system::check_openrc_clean),
            ("no_bloat_daemons", system::check_no_bloat_daemons),
            ("clock_valid", system::check_clock_valid),
            ("asound_default", system::check_asound_default),
            ("etc_linuxbox_ownership", system::check_etc_linuxbox_ownership),
            ("ota_tmp_clean", system::check_ota_tmp_clean),
            ("eth0_no_apipa_conflict", system::check_eth0_no_apipa_conflict),
        ],
        "desktop" => &[
            ("xwrapper_readable", desktop::check_xwrapper_readable),
            ("xorg_running", desktop::check_xorg_running),
            ("wm_non_root", desktop::check_wm_non_root),
            ("browser_launch", desktop::check_browser_launch),
            ("tray_and_wallpaper", desktop::check_tray_and_wallpaper),
            ("desktop_shortcuts_valid", desktop::check_desktop_shortcuts_valid),
            ("e16_menu_paths_valid", desktop::check_e16_menu_paths_valid),
            ("native_linux_tools_ready", desktop::check_native_linux_tools_ready),
        ],
        "services" => &[
            ("web_hub_head_get", services::check_web_hub_head_get),
            ("web_hub_csrf", services::check_web_hub_csrf),
            ("ir_daemon_running", services::check_ir_daemon),
            ("ir_actions_loaded", services::check_ir_actions_loaded),
            ("hdmi_connected", services::check_hdmi_connected),
            ("chronyd_running", services::check_chronyd_running),
            ("default_services_healthy", services::check_default_services_healthy),
        ],
        "leds" => &[
            ("led_daemon_running", leds::check_led_daemon),
            ("protected_gpios_untouched", leds::check_protected_gpios),
            ("pinmux_pruning_available", leds::check_pinmux_pruning),
            ("electrical_readback", leds::check_electrical_readback),
        ],
        "linuxtv" => &[
            ("session_mode_linuxtv", linuxtv::check_session_mode_linuxtv),
            ("cma_reserved", linuxtv::check_cma_reserved),
            ("gpu_hw_gbm", linuxtv::check_gpu_hw_gbm),
            ("kodi_jsonrpc_alive", linuxtv::check_kodi_jsonrpc_alive),
            ("widevine_cdm_valid", linuxtv::check_widevine_cdm_valid),
            ("streaming_addons_ready", linuxtv::check_streaming_addons_ready),
            ("remote_keymap_and_ir", linuxtv::check_remote_keymap_and_ir),
            ("ir_actions_loaded", services::check_ir_actions_loaded),
            ("extlinux_boot_menu", linuxtv::check_extlinux_boot_menu),
            ("hevc_and_display_caps", linuxtv::check_hevc_and_display_caps),
        ],
        "dev" => &[
            ("dev_status_probe", e2e_suites::check_dev_status_probe),
            ("settings_mouse_api", e2e_suites::check_settings_mouse_api),
            ("perf_hud_snapshot", e2e_suites::check_perf_hud_snapshot),
            ("wifi_status_api", e2e_suites::check_wifi_status_api),
        ],
        "cast" => &[
            ("cast_status_api", e2e_suites::check_cast_status_api),
            ("native_control_binary", e2e_suites::check_native_control_binary),
            ("qr_png_generation", e2e_suites::check_qr_png_generation),
        ],
        "adb" => &[
            ("adb_daemon_cli", e2e_suites::check_adb_daemon_cli),
            ("adb_client_ready", e2e_suites::check_adb_client_ready),
            ("scrcpy_ready", e2e_suites::check_scrcpy_ready),
        ],
        "ssh" => &[
            ("sshd_running", e2e_suites::check_sshd_running),
            ("sshd_config_valid", e2e_suites::check_sshd_config_valid),
            ("sudoers_nopasswd_scoped", e2e_suites::check_sudoers_nopasswd_scoped),
        ],
        _ => &[],
    }
}

pub fn select_all_suites(session_mode: &str, kodi_running: bool, xorg_running: bool) -> Vec<&'static str> {
    let mut suites = match session_mode.trim().to_ascii_lowercase().as_str() {
        "linuxtv" => vec!["system", "services", "leds", "linuxtv"],
        "pcbox" | "desktop" => vec!["system", "desktop", "services", "leds"],
        "core" => vec!["system", "services", "leds"],
        _ if kodi_running => vec!["system", "services", "leds", "linuxtv"],
        _ if xorg_running => vec!["system", "desktop", "services", "leds"],
        _ => vec!["system", "services", "leds"],
    };
    suites.extend_from_slice(&["dev", "cast", "adb", "ssh"]);
    suites
}

pub fn run_cli(args: &[String]) -> i32 {
    let spec_hex = args
        .windows(2)
        .find_map(|w| (w[0] == "--spec-hex").then_some(w[1].as_str()));
    let Some(hex_str) = spec_hex else {
        eprintln!("Usage: linuxbox-daemon self-test --spec-hex <hex>");
        return 2;
    };
    let spec = match SelfTestSpec::from_hex(hex_str) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("self-test error: {e}");
            return 2;
        }
    };
    let suites_list: Vec<&str> = if spec.suite == "all" {
        let mode = helpers::read_text("/run/linuxbox-session-mode");
        let ps_rows = helpers::get_ps_lines();
        let kodi_running = ps_rows
            .iter()
            .any(|(_, _, cmd)| matches!(helpers::cmd_basename(cmd), "kodi-gbm" | "kodi.bin"));
        let xorg_running = ps_rows
            .iter()
            .any(|(_, _, cmd)| helpers::cmd_basename(cmd) == "Xorg");
        select_all_suites(&mode, kodi_running, xorg_running)
    } else {
        vec![spec.suite.as_str()]
    };

    let mut plan: Vec<(&str, &'static str, CheckFn)> = Vec::new();
    for sname in suites_list {
        for &(cname, check_fn) in suite_checks(sname) {
            plan.push((sname, cname, check_fn));
        }
    }

    let (mut par_idx, mut seq_idx) = (Vec::new(), Vec::new());
    for (i, &(_, cname, _)) in plan.iter().enumerate() {
        if matches!(cname, "electrical_readback" | "browser_launch") {
            seq_idx.push(i);
        } else {
            par_idx.push(i);
        }
    }

    let mut slots: Vec<Option<CheckOutcome>> = (0..plan.len()).map(|_| None).collect();
    let run_one = |&(sname, cname, check_fn): &(&str, &'static str, CheckFn)| {
        let t0 = Instant::now();
        let (passed, detail) = check_fn(&spec);
        let duration_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
        CheckOutcome {
            suite: sname.to_string(),
            name: cname.to_string(),
            passed,
            duration_ms,
            detail,
        }
    };

    let n_workers = par_idx.len().clamp(1, 4);
    let cursor = AtomicUsize::new(0);
    let par_results = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(n_workers);
        for _ in 0..n_workers {
            handles.push(scope.spawn(|| {
                let mut local = Vec::new();
                loop {
                    let pos = cursor.fetch_add(1, Ordering::Relaxed);
                    let Some(&idx) = par_idx.get(pos) else { break };
                    local.push((idx, run_one(&plan[idx])));
                }
                local
            }));
        }
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect::<Vec<_>>()
    });
    for (idx, out) in par_results {
        slots[idx] = Some(out);
    }
    for idx in seq_idx {
        slots[idx] = Some(run_one(&plan[idx]));
    }

    let json_arr: Vec<Value> = slots.into_iter().flatten().map(|c| c.to_json()).collect();
    println!("LINUXBOX_TEST_REPORT_JSON:{}", Value::Array(json_arr));
    0
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use helpers::{format_utc_iso, parse_passwd_entry, parse_ps_output, parse_user_groups};
    use leds::find_protected_gpio_violations;

    #[test]
    fn decodes_spec_and_parses_passwd_ps_gpio_cleanly() {
        use std::fmt::Write;
        let raw_json = r#"{"user":"box","web_hub_port":8080,"suite":"all","protected_gpios":["gpiochip2:11"]}"#;
        let mut hex = String::with_capacity(raw_json.len() * 2);
        for b in raw_json.as_bytes() {
            let _ = write!(hex, "{b:02x}");
        }
        let spec = SelfTestSpec::from_hex(&hex).unwrap();
        assert_eq!(spec.user, "box");
        assert_eq!(spec.suite, "all");
        assert_eq!(spec.protected_gpios, vec!["gpiochip2:11"]);

        let pw = parse_passwd_entry("box:x:1000:1000::/home/box:/bin/bash\n", "box").unwrap();
        assert_eq!(pw.uid, 1000);
        assert_eq!(pw.shell, "/bin/bash");
        let grps = parse_user_groups("video:x:44:box\naudio:x:18:\ninput:x:102:box\n", "box", 1000);
        assert!(grps.contains("video") && grps.contains("input") && !grps.contains("audio"));

        let ps = parse_ps_output(" 101 box /usr/bin/kodi-gbm --audio-backend=alsa\n 102 root /usr/local/bin/linuxbox-daemon web-hub\n");
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].1, "box");

        let dbg = "gpiochip2: GPIOs 64-95\n gpio-75 ( |linuxbox-led) out lo\n gpio-11 ( |linuxbox-led) out hi\n";
        let viol = find_protected_gpio_violations(dbg, &BTreeSet::from(["gpiochip2:11"]));
        assert_eq!(viol, vec!["gpiochip2:11"]);
        assert_eq!(format_utc_iso(1_767_225_600), "2026-01-01T00:00:00Z");
    }

    #[test]
    fn selects_all_suites_from_active_session_mode() {
        assert_eq!(
            select_all_suites("linuxtv", false, false),
            vec!["system", "services", "leds", "linuxtv", "dev", "cast", "adb", "ssh"]
        );
        assert_eq!(
            select_all_suites("pcbox", false, false),
            vec!["system", "desktop", "services", "leds", "dev", "cast", "adb", "ssh"]
        );
        assert_eq!(
            select_all_suites("desktop\n", false, false),
            vec!["system", "desktop", "services", "leds", "dev", "cast", "adb", "ssh"]
        );
        assert_eq!(
            select_all_suites("core", false, false),
            vec!["system", "services", "leds", "dev", "cast", "adb", "ssh"]
        );
        assert_eq!(
            select_all_suites("", true, false),
            vec!["system", "services", "leds", "linuxtv", "dev", "cast", "adb", "ssh"]
        );
        assert_eq!(
            select_all_suites("", false, true),
            vec!["system", "desktop", "services", "leds", "dev", "cast", "adb", "ssh"]
        );
        assert_eq!(
            select_all_suites("", false, false),
            vec!["system", "services", "leds", "dev", "cast", "adb", "ssh"]
        );
    }
}
