use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use linuxbox_cli::context::AppContext;
use linuxbox_cli::stage::render_to_dir;
use linuxbox_cli::test_suite::{build_test_runner_script, TestSuiteKind};

fn ws_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn e2e_cli_validate_and_version_work_for_all_locales() {
    let bin = env!("CARGO_BIN_EXE_linuxbox");
    let root = ws_root();

    let ver = Command::new(bin).arg("--version").current_dir(&root).output().unwrap();
    assert!(ver.status.success(), "--version failed: {}", String::from_utf8_lossy(&ver.stderr));
    let ver_str = String::from_utf8_lossy(&ver.stdout);
    assert!(ver_str.contains("0.2.0"), "unexpected CLI version: {ver_str}");

    for lang in ["en-US", "pt-BR", "es-ES"] {
        let out = Command::new(bin)
            .args(["--lang", lang, "--config", "linuxbox.example.toml", "validate"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "validate failed for {lang}: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn e2e_staging_renders_ssot_leds_wifi_cast_and_zero_netsurf() {
    let root = ws_root();
    let cfg_path = root.join("linuxbox.example.toml");
    let ctx = AppContext::load(Some(&root), Some(&cfg_path)).unwrap();

    let tmp = std::env::temp_dir().join("linuxbox_e2e_fp_stage");
    let _ = fs::remove_dir_all(&tmp);
    render_to_dir(&ctx, &tmp).unwrap();
    let rfs = tmp.join("rootfs");

    let leds_conf = fs::read_to_string(rfs.join("etc/linuxbox/leds.conf")).unwrap();
    for needle in [
        "[soc_guardrails]",
        "critical_bus_pins",
        "[effect.candle]",
        "[effect.xmas]",
        "[effect.mali_flag]",
        "[effect.semaphore]",
    ] {
        assert!(leds_conf.contains(needle), "leds.conf missing '{needle}'");
    }

    let constants = fs::read_to_string(rfs.join("etc/linuxbox/constants.json")).unwrap();
    for key in ["soc_profiles", "critical_bus_pins", "probe_blocked_pins", "effects", "ir_mouse_file"] {
        assert!(constants.contains(key), "constants.json missing '{key}'");
    }

    let wifi_conf = fs::read_to_string(rfs.join("etc/NetworkManager/conf.d/10-linuxbox-wifi.conf")).unwrap();
    assert!(wifi_conf.contains("wifi.cloned-mac-address=permanent"));
    assert!(wifi_conf.contains("wifi.powersave=2"));

    for rel in [
        "home/box/Desktop/07-linuxbox-cast.desktop",
        "home/box/.e16/menus/linuxbox-leds.menu",
        "home/box/.e16/menus/linuxbox-cast.menu",
        "home/box/.e16/menus/linuxbox-wifi.menu",
        "home/box/.e16/menus/linuxbox-settings.menu",
        "home/box/.e16/menus/linuxbox-dev.menu",
        "usr/local/src/linuxbox/linuxbox-control.c",
        "usr/local/src/linuxbox/linuxbox-perf-hud.c",
        "usr/local/src/linuxbox/linuxbox-perf-hud-draw.h",
        "usr/local/src/linuxbox/linuxbox-json-util.h",
    ] {
        assert!(rfs.join(rel).is_file(), "staged rootfs missing '{rel}'");
    }
    assert!(!rfs.join("home/box/.config/conky/conky.conf").exists());

    let rt_env = fs::read_to_string(rfs.join("etc/linuxbox/runtime.env")).unwrap();
    assert!(rt_env.contains("LINUXBOX_ZRAM_SIZE_MB=\"512\""));
    assert!(rt_env.contains("LINUXBOX_SWAPPINESS=\"100\""));

    let sysctl = fs::read_to_string(rfs.join("etc/sysctl.conf")).unwrap();
    assert!(sysctl.contains("vm.swappiness=100") && sysctl.contains("vm.vfs_cache_pressure=65"));

    let open_url = fs::read_to_string(rfs.join("usr/local/bin/open-url")).unwrap();
    assert!(!open_url.to_ascii_lowercase().contains("netsurf"));

    let desk_prof = fs::read_to_string(root.join("profiles/base-desktop.toml")).unwrap();
    assert!(!desk_prof.to_ascii_lowercase().contains("netsurf"));
    assert!(!desk_prof.to_ascii_lowercase().contains("conky"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn e2e_test_suite_kinds_cover_dev_cast_adb_and_ssh() {
    let all_kinds = [
        (TestSuiteKind::All, "all"),
        (TestSuiteKind::System, "system"),
        (TestSuiteKind::Desktop, "desktop"),
        (TestSuiteKind::Services, "services"),
        (TestSuiteKind::Leds, "leds"),
        (TestSuiteKind::Linuxtv, "linuxtv"),
        (TestSuiteKind::Dev, "dev"),
        (TestSuiteKind::Cast, "cast"),
        (TestSuiteKind::Adb, "adb"),
        (TestSuiteKind::Ssh, "ssh"),
    ];
    for (kind, name) in all_kinds {
        assert_eq!(kind.as_str(), name);
        let payload = format!(r#"{{"suite":"{name}"}}"#);
        let script = build_test_runner_script(&payload);
        assert!(script.contains("/usr/local/bin/linuxbox-daemon self-test --spec-hex"));
        assert!(script.contains(&hex::encode(payload.as_bytes())));
    }
}
