use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use flate2::read::GzDecoder;
use linuxbox_cli::builder_cmd::{pick_wsl_distro_from_list, resolve_github_release_asset};
use linuxbox_cli::context::AppContext;
use linuxbox_cli::dtb::extract_dtbs_from_image;
use linuxbox_cli::init_cmd::{run_init, InitOptions};
use linuxbox_cli::leds::apply_calibration_json_to_board_toml;
use linuxbox_cli::ota::{
    build_ota_tar_gz, build_ota_tar_gz_with_manifest, compute_stage_manifest, diff_manifests,
    OtaOptions, BACKUP_SNAPSHOT_ITEMS,
};
use linuxbox_cli::sources_cmd::{render_sources_summary, run_sources_list};
use linuxbox_cli::stage::render_to_dir;
use linuxbox_cli::test_suite::build_test_runner_script;
use linuxbox_schema::{
    load_board, load_profiles, load_toml, validate_all, BoardSpec, LedGroup, UserConfig,
};
use tar::Archive;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn push_be32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_aligned_cstr(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(s.as_bytes());
    buf.push(0);
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn push_be_usize(buf: &mut Vec<u8>, val: usize) {
    push_be32(buf, u32::try_from(val).expect("synthetic FDT length fits u32"));
}

fn build_synthetic_fdt(model: &str, compat: &str) -> Vec<u8> {
    let mut strings = Vec::new();
    let off_model = u32::try_from(strings.len()).expect("strings offset fits u32");
    strings.extend_from_slice(b"model\0");
    let off_compat = u32::try_from(strings.len()).expect("strings offset fits u32");
    strings.extend_from_slice(b"compatible\0");
    let off_gpios = u32::try_from(strings.len()).expect("strings offset fits u32");
    strings.extend_from_slice(b"gpios\0");

    let mut dt_struct = Vec::new();
    // root node ""
    push_be32(&mut dt_struct, 1); // FDT_BEGIN_NODE
    push_aligned_cstr(&mut dt_struct, "");
    // prop model
    push_be32(&mut dt_struct, 3);
    push_be_usize(&mut dt_struct, model.len() + 1);
    push_be32(&mut dt_struct, off_model);
    push_aligned_cstr(&mut dt_struct, model);
    // prop compatible
    push_be32(&mut dt_struct, 3);
    push_be_usize(&mut dt_struct, compat.len() + 1);
    push_be32(&mut dt_struct, off_compat);
    push_aligned_cstr(&mut dt_struct, compat);

    // child node gpio-leds -> working
    push_be32(&mut dt_struct, 1);
    push_aligned_cstr(&mut dt_struct, "gpio-leds");
    push_be32(&mut dt_struct, 1);
    push_aligned_cstr(&mut dt_struct, "working");
    push_be32(&mut dt_struct, 3);
    push_be32(&mut dt_struct, 12);
    push_be32(&mut dt_struct, off_gpios);
    push_be32(&mut dt_struct, 0x10);
    push_be32(&mut dt_struct, 21);
    push_be32(&mut dt_struct, 0);
    push_be32(&mut dt_struct, 2); // end working
    push_be32(&mut dt_struct, 2); // end gpio-leds
    push_be32(&mut dt_struct, 2); // end root
    push_be32(&mut dt_struct, 9); // FDT_END

    let off_struct = 40u32;
    let off_strings = off_struct + u32::try_from(dt_struct.len()).expect("dt_struct fits u32");
    let totalsize = off_strings + u32::try_from(strings.len()).expect("strings fits u32");

    let mut fdt = Vec::with_capacity(totalsize as usize);
    push_be32(&mut fdt, 0xd00d_feed);
    push_be32(&mut fdt, totalsize);
    push_be32(&mut fdt, off_struct);
    push_be32(&mut fdt, off_strings);
    push_be32(&mut fdt, 40); // off_mem_rsvmap
    push_be32(&mut fdt, 17); // version
    push_be32(&mut fdt, 16); // last_comp_version
    push_be32(&mut fdt, 0); // boot_cpuid_phys
    push_be_usize(&mut fdt, strings.len());
    push_be_usize(&mut fdt, dt_struct.len());
    fdt.extend_from_slice(&dt_struct);
    fdt.extend_from_slice(&strings);
    assert!(fdt.len() >= 128);
    fdt
}

#[test]
fn extracts_synthetic_fdt_from_image_stream() {
    let fdt = build_synthetic_fdt("BTV E9 RK3229", "rockchip,rk3229");
    let mut img_bytes = vec![0xAAu8; 4096];
    img_bytes.extend_from_slice(&fdt);
    img_bytes.extend_from_slice(&[0x55u8; 1024]);

    let tmp = std::env::temp_dir().join("linuxbox_cli_fdt_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let img_path = tmp.join("dummy.img");
    let out_dir = tmp.join("out");
    fs::write(&img_path, img_bytes).unwrap();

    let (dtbs, report_path) = extract_dtbs_from_image(&img_path, &out_dir, 4).unwrap();
    assert_eq!(dtbs.len(), 1);
    assert_eq!(dtbs[0].offset, 4096);
    assert_eq!(dtbs[0].model.as_deref(), Some("BTV E9 RK3229"));
    assert_eq!(dtbs[0].compatible.as_deref(), Some("rockchip,rk3229"));
    assert!(dtbs[0]
        .interesting_nodes
        .iter()
        .any(|n| n.contains("gpio-leds/working/gpios") && n.contains("pin=21")));
    assert!(report_path.is_file());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn builds_ota_tar_with_expected_critical_files() {
    let root = repo_root();
    let ctx = AppContext::load(Some(&root), Some(&root.join("linuxbox.example.toml"))).unwrap();
    let payload = build_ota_tar_gz(&ctx).unwrap();

    let dec = GzDecoder::new(Cursor::new(payload));
    let mut arch = Archive::new(dec);
    let mut names = HashSet::new();
    let mut dir_modes = Vec::new();
    for entry in arch.entries().unwrap() {
        let entry = entry.unwrap();
        let entry_type = entry.header().entry_type();
        let mode = entry.header().mode().unwrap_or(0) & 0o777;
        let path = entry.path().unwrap().to_string_lossy().into_owned();
        if entry_type.is_dir() {
            dir_modes.push((path.clone(), mode));
        }
        names.insert(path);
    }
    assert!(!dir_modes.is_empty(), "Expected directory headers in OTA tarball");
    for (dir_path, mode) in &dir_modes {
        let expected = if dir_path.trim_end_matches('/').ends_with("/.ssh") {
            0o700
        } else {
            0o755
        };
        assert_eq!(*mode, expected, "Unexpected dir mode for {dir_path}");
    }

    for required in [
        "apply_ota.sh",
        "rootfs/etc/linuxbox/runtime.env",
        "rootfs/etc/linuxbox/leds.conf",
        "rootfs/etc/linuxbox/linuxbox-leds-overlay.dts",
        "rootfs/etc/linuxbox/ir-actions.json",
        "rootfs/etc/linuxbox/irq-policy.conf",
        "rootfs/etc/linuxbox/default-mode",
        "rootfs/etc/linuxbox/edition.json",
        "rootfs/etc/linuxbox/remote.json",
        "rootfs/etc/linuxbox/profiles.json",
        "rootfs/etc/chrony/chrony.conf",
        "rootfs/etc/nftables.d/60_linuxbox_appliance.nft",
        "rootfs/etc/NetworkManager/system-connections/linuxbox-eth0.nmconnection",
        "rootfs/etc/polkit-1/rules.d/50-linuxbox-desktop.rules",
        "rootfs/etc/firefox/policies/policies.json",
        "rootfs/etc/sysctl.conf",
        "rootfs/etc/init.d/box-performance",
        "rootfs/etc/init.d/ir-remote",
        "rootfs/etc/init.d/leds-early",
        "rootfs/etc/init.d/boot-ready",
        "rootfs/etc/modules-load.d/linuxbox.conf",
        "rootfs/etc/modprobe.d/linuxbox.conf",
        "rootfs/usr/local/bin/autologin",
        "rootfs/usr/local/bin/start-desktop",
        "rootfs/usr/local/bin/open-url",
        "rootfs/usr/local/bin/led-ctl",
        "rootfs/usr/local/bin/irq-balance",
        "rootfs/usr/local/src/linuxbox/linuxbox-led-pwm.c",
        "rootfs/usr/local/src/linuxbox/linuxbox-splash.c",
        "rootfs/usr/local/src/linuxbox/linuxbox-control.c",
        "rootfs/usr/local/bin/theme-switcher",
        "rootfs/home/box/.xinitrc",
        "rootfs/home/box/.e16/menus/file.menu",
        "rootfs/home/box/.e16/menus/linuxbox-leds.menu",
        "rootfs/home/box/.e16/menus/linuxbox-cast.menu",
        "rootfs/home/box/.config/volumeicon/volumeicon",
        "rootfs/home/box/Desktop/01-linuxbox-linuxtv.desktop",
        "rootfs/home/box/Desktop/02-linuxbox-browser.desktop",
        "rootfs/home/box/Desktop/03-linuxbox-files.desktop",
        "rootfs/home/box/Desktop/04-linuxbox-media.desktop",
        "rootfs/home/box/Desktop/05-linuxbox-terminal.desktop",
        "rootfs/home/box/Desktop/06-linuxbox-leds.desktop",
        "rootfs/home/box/Desktop/07-linuxbox-cast.desktop",
        "rootfs/usr/share/pixmaps/linuxbox_terminal.svg",
        "rootfs/usr/share/pixmaps/linuxbox_cast.svg",
    ] {
        assert!(names.contains(required), "Missing '{required}' in OTA tarball");
    }
    assert!(!names.contains("rootfs/usr/local/bin/settings-gui"));
    assert!(!names.contains("rootfs/usr/local/bin/app-menu"));
    assert!(!names.contains("rootfs/etc/modules-load.d/linuxbox-rk3229.conf"));
    assert!(!names.contains("rootfs/etc/modprobe.d/linuxbox-rk3229.conf"));
    assert!(
        dir_modes.iter().any(|(p, _)| p.trim_end_matches('/') == "rootfs/usr/share/backgrounds"),
        "Missing rootfs/usr/share/backgrounds directory in OTA tarball"
    );

    let theme_sw = fs::read_to_string(root.join("assets/usr-local-bin/theme-switcher")).unwrap();
    assert!(theme_sw.contains("eesh theme use"));
    assert!(!theme_sw.contains("eesh -e "));

    let vol_conf = fs::read_to_string(root.join("assets/desktop/volumeicon.conf")).unwrap();
    assert!(vol_conf.contains("theme=White Gnome"));
    assert!(vol_conf.contains("onclick=/usr/local/bin/linuxbox-daemon desktop-ctl --open-audio"));
    assert_curated_desktop_assets(&root);
}

fn assert_curated_desktop_assets(root: &std::path::Path) {
    assert!(!root.join("assets/desktop/desktop-entries/11-linuxbox-settings.desktop").exists());
    assert!(!root.join("assets/desktop/desktop-entries/03-linuxbox-media.desktop").exists());

    let terminal_desktop =
        fs::read_to_string(root.join("assets/desktop/desktop-entries/05-linuxbox-terminal.desktop"))
            .unwrap();
    assert!(terminal_desktop.contains("Exec=/usr/local/bin/linuxbox-daemon desktop-ctl --open-terminal"));

    let leds_desktop =
        fs::read_to_string(root.join("assets/desktop/desktop-entries/06-linuxbox-leds.desktop"))
            .unwrap();
    assert!(leds_desktop.contains("Exec=/usr/local/bin/linuxbox-daemon desktop-ctl --open-leds"));
    assert!(!leds_desktop.contains("settings-gui"));

    let tint2rc = fs::read_to_string(root.join("assets/desktop/tint2rc")).unwrap();
    assert!(tint2rc.contains("panel_items = PPPPPPTSC"));
    assert!(tint2rc.contains("--toggle-perf-hud"));
    assert!(!tint2rc.contains("/usr/local/bin/app-menu"));
    assert!(!tint2rc.contains("/usr/local/bin/settings-gui"));
    assert!(tint2rc.contains("/usr/local/bin/linuxbox-daemon desktop-ctl --open-files"));
    assert!(tint2rc.contains("/usr/local/bin/linuxbox-daemon desktop-ctl --open-terminal"));
    assert!(tint2rc.contains("/usr/local/bin/mode-switch linuxtv"));
    assert!(tint2rc.contains("task_maximum_size = 185 36"));
    assert!(tint2rc.contains("taskbar_distribute_size = 0"));
    assert!(!tint2rc.contains("http://localhost:8080/settings"));
    assert!(!tint2rc.contains("http://localhost:8080/clock"));

    let mut e16_all = fs::read_to_string(root.join("assets/desktop/e16-file.menu")).unwrap();
    for entry in fs::read_dir(root.join("assets/desktop/e16-menus")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|s| s.to_str()) == Some("menu") {
            e16_all.push('\n');
            e16_all.push_str(&fs::read_to_string(&p).unwrap());
        }
    }
    for flag in [
        "--open-network",
        "--open-audio",
        "--open-bluetooth",
        "--open-display",
        "--open-appearance",
        "--open-leds",
        "--open-cast",
        "--open-qr",
    ] {
        assert!(e16_all.contains(flag), "E16 menus missing '{flag}'");
    }
    assert!(!e16_all.contains("http://localhost:8080"));
}

#[test]
fn verifies_sha256_when_configured() {
    use linuxbox_cli::builder_cmd::verify_sha256_if_configured;
    let tmp = std::env::temp_dir().join("linuxbox_sha256_test.bin");
    fs::write(&tmp, b"linuxbox").unwrap();

    // Empty checksum skips check
    verify_sha256_if_configured(&tmp, "").unwrap();
    // Compute dynamically via mismatch check first then verify actual hash:
    let expected = "0000000000000000000000000000000000000000000000000000000000000000";
    let err = verify_sha256_if_configured(&tmp, expected);
    if let Err(e) = err {
        let msg = e.to_string();
        let actual = msg.rsplit("got ").next().unwrap().trim().to_string();
        verify_sha256_if_configured(&tmp, &actual).unwrap();
    }
    assert!(verify_sha256_if_configured(&tmp, "0000").is_err());
    let _ = fs::remove_file(&tmp);
}

#[test]
fn builds_ssh_test_runner_script_with_embedded_spec() {
    let spec = r#"{"user":"box","hostname":"box","web_hub_port":8080,"audio_output":"HDMI","cma_mb":128,"suite":"all","protected_gpios":["gpiochip2:11"],"expected_led_states":["green","lime"],"expected_default_services":["sshd","chronyd"]}"#;
    let script = build_test_runner_script(spec);
    assert!(script.starts_with("#!/bin/sh\nexec /usr/local/bin/linuxbox-daemon self-test --spec-hex "));
    assert!(script.contains(&hex::encode(spec.as_bytes())));
}

#[test]
fn computes_manifest_diff_and_skip_packages_ota() {
    let root = repo_root();
    let ctx = AppContext::load(Some(&root), Some(&root.join("linuxbox.example.toml"))).unwrap();

    let stage_a = std::env::temp_dir().join("linuxbox_manifest_test_a");
    let _ = fs::remove_dir_all(&stage_a);
    render_to_dir(&ctx, &stage_a).unwrap();
    let mf_a = compute_stage_manifest(&ctx, &stage_a.join("rootfs")).unwrap();
    assert!(mf_a.files.contains_key("/etc/asound.conf"));

    // Identical manifest -> 0 added, 0 modified, x11_changed = false
    let diff_same = diff_manifests(Some(&mf_a), &mf_a);
    assert_eq!(diff_same.added, [] as [std::string::String; 0]);
    assert_eq!(diff_same.modified, [] as [std::string::String; 0]);
    assert_eq!(diff_same.unchanged, mf_a.files.len());
    assert!(!diff_same.x11_changed);

    // Non-X11 edit -> x11_changed stays false
    let mut mf_non_x = mf_a.clone();
    mf_non_x
        .files
        .insert("/etc/asound.conf".into(), "deadbeef".into());
    let diff_audio = diff_manifests(Some(&mf_a), &mf_non_x);
    assert_eq!(diff_audio.modified, vec!["/etc/asound.conf".to_string()]);
    assert!(!diff_audio.x11_changed);

    // X11 edit -> x11_changed flips to true
    let mut mf_x = mf_a.clone();
    mf_x.files
        .insert("/home/box/.xinitrc".into(), "cafebabe".into());
    let diff_x = diff_manifests(Some(&mf_a), &mf_x);
    assert!(diff_x.x11_changed);

    // OTA bundle with skip_packages embeds SKIP_PKGS="1" and /etc/linuxbox/manifest.json
    let opts = OtaOptions {
        skip_packages: true,
        backup: true,
        force_x_restart: false,
        full: false,
    };
    let (payload, _mf) = build_ota_tar_gz_with_manifest(&ctx, &opts).unwrap();
    let dec = GzDecoder::new(Cursor::new(payload));
    let mut arch = Archive::new(dec);
    let mut found_manifest = false;
    let mut apply_sh = String::new();
    for entry in arch.entries().unwrap() {
        let mut entry = entry.unwrap();
        let path = entry.path().unwrap().to_string_lossy().into_owned();
        if path == "rootfs/etc/linuxbox/manifest.json" {
            found_manifest = true;
        } else if path == "apply_ota.sh" {
            use std::io::Read;
            entry.read_to_string(&mut apply_sh).unwrap();
        }
    }
    assert!(found_manifest, "Missing rootfs/etc/linuxbox/manifest.json");
    assert!(apply_sh.contains("SKIP_PKGS=\"1\""));
    assert!(apply_sh.contains("DO_BACKUP=\"1\""));
    assert!(apply_sh.contains("/etc/nftables.d/60_linuxbox_appliance.nft"));

    let _ = fs::remove_dir_all(&stage_a);
}

fn stage_calib_board_test(
    dir_name: &str,
) -> (
    UserConfig,
    Vec<linuxbox_schema::ProfileSpec>,
    BoardSpec,
    PathBuf,
    PathBuf,
) {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();
    let orig_board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();

    let tmp_dir = std::env::temp_dir().join(dir_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let board_copy = tmp_dir.join("btv-e9-xt-mx5.toml");
    fs::copy(root.join("boards/btv-e9-xt-mx5.toml"), &board_copy).unwrap();
    (cfg, profiles, orig_board, tmp_dir, board_copy)
}

#[test]
fn imports_calibration_json_into_board_toml_safely() {
    let (cfg, profiles, orig_board, tmp_dir, board_copy) =
        stage_calib_board_test("linuxbox_calib_import_test");

    let calib_ok = tmp_dir.join("calib_ok.json");
    fs::write(
        &calib_ok,
        r#"{
  "version": "0.6.0",
  "synthesized_states": [
    {
      "name": "lime",
      "group": "power",
      "color": "lime",
      "description": "Power lima",
      "pins": [
        { "chip": "gpiochip3", "line": 21, "state": "high" },
        { "chip": "gpiochip0", "line": 0, "state": "hiz" }
      ]
    },
    {
      "name": "net_orange",
      "group": "net",
      "color": "orange",
      "description": "Net laranja",
      "pins": [
        { "chip": "gpiochip2", "line": 9, "state": "high" },
        { "chip": "gpiochip2", "line": 14, "state": "high" }
      ]
    },
    {
      "name": "off",
      "group": "all",
      "color": "all_off",
      "description": "Apaga tudo",
      "pins": [
        { "chip": "gpiochip3", "line": 21, "state": "low" },
        { "chip": "gpiochip0", "line": 0, "state": "high" },
        { "chip": "gpiochip2", "line": 9, "state": "low" },
        { "chip": "gpiochip2", "line": 14, "state": "low" }
      ]
    }
  ]
}"#,
    )
    .unwrap();

    let written_count = apply_calibration_json_to_board_toml(&board_copy, &calib_ok, &cfg, &profiles).unwrap();
    assert_eq!(written_count, 3);

    let reloaded: BoardSpec = load_toml(&board_copy).unwrap();
    validate_all(&cfg, &reloaded, &profiles).unwrap();
    assert_eq!(reloaded.leds.len(), orig_board.leds.len());
    assert_eq!(reloaded.protected_gpios.len(), orig_board.protected_gpios.len());
    assert_eq!(reloaded.led_semantics.warning, "orange");
    assert_eq!(reloaded.led_semantics.standby, "red_weak");
    assert_eq!(reloaded.led_semantics.net_eth_idle, "net_green");
    assert_eq!(reloaded.led_semantics.net_wifi_idle, "net_lime");
    assert_eq!(reloaded.led_semantics.net_down, "net_red_strong");
    assert_eq!(reloaded.led_states[0].group, LedGroup::Power);
    assert_eq!(reloaded.led_states[1].name, "net_orange");
    assert_eq!(reloaded.led_states[1].group, LedGroup::Net);
    assert_eq!(reloaded.led_states[2].group, LedGroup::All);
    assert_eq!(reloaded.led_states[2].color, "all_off");

    let before_bad = fs::read_to_string(&board_copy).unwrap();
    let calib_bad = tmp_dir.join("calib_bad.json");
    fs::write(
        &calib_bad,
        r#"{
  "synthesized_states": [
    {
      "name": "bad_hdmi",
      "group": "power",
      "color": "red",
      "pins": [
        { "chip": "gpiochip2", "line": 11, "state": "low" }
      ]
    }
  ]
}"#,
    )
    .unwrap();
    assert!(apply_calibration_json_to_board_toml(&board_copy, &calib_bad, &cfg, &profiles).is_err());
    assert_eq!(fs::read_to_string(&board_copy).unwrap(), before_bad);

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn merges_net_window_calibration_preserving_power_states() {
    let (cfg, profiles, orig_board, tmp_dir, board_copy) =
        stage_calib_board_test("linuxbox_net_merge_test");

    let calib_net = tmp_dir.join("calib_net.json");
    fs::write(
        &calib_net,
        r#"{
  "version": "0.8.0",
  "target_window": "net",
  "synthesized_states": [
    {
      "name": "net_green",
      "group": "net",
      "color": "green",
      "description": "Cabo Ethernet OK",
      "pins": [
        { "chip": "gpiochip2", "line": 9, "state": "high" },
        { "chip": "gpiochip2", "line": 14, "state": "low" }
      ]
    },
    {
      "name": "net_lime",
      "group": "net",
      "color": "lime",
      "description": "Wi-Fi conectado",
      "pins": [
        { "chip": "gpiochip2", "line": 9, "state": "high" },
        { "chip": "gpiochip2", "line": 14, "state": "hiz" }
      ]
    },
    {
      "name": "net_orange",
      "group": "net",
      "color": "orange",
      "description": "Erro de conexao",
      "pins": [
        { "chip": "gpiochip2", "line": 9, "state": "high" },
        { "chip": "gpiochip2", "line": 14, "state": "high" }
      ]
    },
    {
      "name": "net_red_strong",
      "group": "net",
      "color": "red_strong",
      "description": "Rede desconectada",
      "pins": [
        { "chip": "gpiochip2", "line": 9, "state": "low" },
        { "chip": "gpiochip2", "line": 14, "state": "hiz" }
      ]
    },
    {
      "name": "net_off",
      "group": "net",
      "color": "off",
      "description": "Net apagado",
      "pins": [
        { "chip": "gpiochip2", "line": 9, "state": "low" },
        { "chip": "gpiochip2", "line": 14, "state": "high" }
      ]
    }
  ]
}"#,
    )
    .unwrap();

    // 7 preserved Power states + 5 new Net states + 1 rebuilt All ("off") = 13
    let count = apply_calibration_json_to_board_toml(&board_copy, &calib_net, &cfg, &profiles).unwrap();
    assert_eq!(count, 13);

    let reloaded: BoardSpec = load_toml(&board_copy).unwrap();
    validate_all(&cfg, &reloaded, &profiles).unwrap();

    let power_names: Vec<&str> = reloaded
        .led_states
        .iter()
        .filter(|s| s.group == LedGroup::Power)
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        power_names,
        vec!["green", "lime", "yellow", "orange", "red_weak", "red_strong", "power_off"]
    );
    let net_lime = reloaded
        .led_states
        .iter()
        .find(|s| s.name == "net_lime")
        .expect("net_lime inserted");
    assert_eq!(net_lime.group, LedGroup::Net);

    let all_off = reloaded
        .led_states
        .iter()
        .find(|s| s.name == "off")
        .expect("combined all off rebuilt");
    assert_eq!(all_off.group, LedGroup::All);
    assert_eq!(all_off.pins.len(), 4);
    assert_eq!(orig_board.leds.len(), reloaded.leds.len());

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn ota_tarball_contains_linuxtv_artifacts_and_boot_menu() {
    let root = repo_root();
    let ctx = AppContext::load(Some(&root), Some(&root.join("linuxbox.example.toml"))).unwrap();
    let opts = OtaOptions {
        skip_packages: false,
        backup: true,
        force_x_restart: false,
        full: false,
    };
    let (payload, mf) = build_ota_tar_gz_with_manifest(&ctx, &opts).unwrap();
    assert!(mf.files.contains_key("/usr/local/bin/mode-switch"));
    assert!(mf.files.contains_key("/usr/local/bin/start-linuxtv"));
    assert!(mf.files.contains_key("/usr/local/bin/linuxtv-init"));
    assert!(mf.files.contains_key("/usr/local/bin/linuxtv-setup"));

    let dec = GzDecoder::new(Cursor::new(payload));
    let mut arch = Archive::new(dec);
    let mut paths = Vec::new();
    let mut profiles_json = String::new();
    let mut apply_ota_sh = String::new();
    for entry in arch.entries().unwrap() {
        let mut entry = entry.unwrap();
        let path = entry.path().unwrap().to_string_lossy().into_owned();
        if path == "rootfs/etc/linuxbox/profiles.json" {
            use std::io::Read;
            entry.read_to_string(&mut profiles_json).unwrap();
        } else if path == "apply_ota.sh" {
            use std::io::Read;
            entry.read_to_string(&mut apply_ota_sh).unwrap();
        }
        paths.push(path);
    }

    assert!(paths.iter().any(|p| p == "rootfs/usr/local/bin/mode-switch"));
    assert!(paths.iter().any(|p| p == "rootfs/usr/local/bin/start-linuxtv"));
    assert!(paths.iter().any(|p| p == "rootfs/usr/local/bin/linuxtv-init"));
    assert!(paths.iter().any(|p| p == "rootfs/usr/local/bin/linuxtv-setup"));
    assert!(paths.iter().any(|p| p.ends_with("/01-linuxbox-linuxtv.desktop")));
    assert!(paths.iter().any(|p| p.ends_with("/linuxbox_linuxtv.svg")));
    assert!(profiles_json.contains("\"linuxtv\""));
    assert!(profiles_json.contains("\"kodi-gbm\""));
    assert!(apply_ota_sh.contains("HAS_LINUXTV=\"1\""));
    assert!(apply_ota_sh.contains("LINUXBOX_CMA_MB=\"128\""));
    assert!(apply_ota_sh.contains("kill -HUP 1"));
    assert!(apply_ota_sh.contains("extlinux-sync"));
    assert!(apply_ota_sh.contains("linuxtv-setup --ensure-only"));
    assert!(apply_ota_sh.contains("printf 'pcbox\\n' > /run/linuxbox-session-mode"));
    assert!(apply_ota_sh.contains("for grp in wheel video audio input plugdev netdev"));
    assert!(apply_ota_sh.contains("pkill -TERM -x kodi-gbm"));
    for item in [
        "extlinux/extlinux.conf",
        "boot/extlinux/extlinux.conf",
        "usr/local/bin/mode-switch",
        "usr/local/bin/linuxtv-setup",
    ] {
        assert!(
            BACKUP_SNAPSHOT_ITEMS.contains(item),
            "BACKUP_SNAPSHOT_ITEMS missing {item}"
        );
    }
}

#[test]
fn linuxbox_init_generates_valid_config_and_respects_force() {
    let root = repo_root();
    let tmp_dir = std::env::temp_dir().join("linuxbox_init_cli_test");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();
    let out_file = tmp_dir.join("linuxbox.generated.toml");

    let opts = InitOptions {
        edition: "linuxbox".into(),
        board: "btv-e9-xt-mx5".into(),
        remote: None,
        profiles: vec!["base-desktop".into(), "hub-sala".into(), "linuxtv".into()],
        user: "box".into(),
        hostname: "box".into(),
        ssh_pubkey: Some("~/.ssh/id_test.pub".into()),
        ssh_password: None,
        led_preset: "cinema".into(),
        out: out_file.clone(),
        force: false,
    };

    let created = run_init(&root, &opts).unwrap();
    assert_eq!(created, out_file);
    let parsed: UserConfig = load_toml(&out_file).unwrap();
    assert_eq!(parsed.edition, "linuxbox");
    assert_eq!(parsed.board, "btv-e9-xt-mx5");
    assert_eq!(parsed.device.ssh_pubkey_path, "~/.ssh/id_test.pub");
    assert_eq!(parsed.device.ssh_password, "");
    let board = load_board(&root.join("boards"), &parsed.board).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &parsed.profiles).unwrap();
    validate_all(&parsed, &board, &profiles).unwrap();

    // Refuse overwrite without --force
    let err = run_init(&root, &opts).unwrap_err();
    assert!(
        err.to_string().contains("already exists") || err.to_string().contains("existe"),
        "unexpected error: {err}"
    );

    // Allow overwrite with --force and empty pubkey still avoids hardcoded default passwords
    let mut opts_force = opts;
    opts_force.force = true;
    opts_force.ssh_pubkey = Some(String::new());
    run_init(&root, &opts_force).unwrap();
    let parsed2: UserConfig = load_toml(&out_file).unwrap();
    assert_eq!(parsed2.device.ssh_password, "");

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn resolves_armbian_rolling_asset_ignoring_sha_and_empty_releases() {
    let api_json = r#"[
      {
        "tag_name": "26.11.0-trunk.147",
        "assets": [
          {
            "name": "Armbian_community_26.11.0-trunk.147_Orangepi5_trixie_current_minimal.img.xz",
            "browser_download_url": "https://github.com/armbian/community/releases/download/26.11.0-trunk.147/opi5.img.xz",
            "digest": "sha256:1111111111111111111111111111111111111111111111111111111111111111"
          }
        ]
      },
      {
        "tag_name": "26.11.0-trunk.137",
        "assets": [
          {
            "name": "Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz.sha",
            "browser_download_url": "https://github.com/armbian/community/releases/download/26.11.0-trunk.137/Armbian.img.xz.sha",
            "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
          },
          {
            "name": "Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz",
            "browser_download_url": "https://github.com/armbian/community/releases/download/26.11.0-trunk.137/Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz",
            "digest": "sha256:20e40a14cbfff4cea1f40638d966eb5224b6115b5546e0b6fed327796c9d74e9"
          }
        ]
      }
    ]"#;
    let needles = vec![
        "Rk322x-box".to_string(),
        "trixie_current".to_string(),
        "_minimal.img.xz".to_string(),
    ];
    let (name, url, sha) = resolve_github_release_asset(api_json, &needles).unwrap();
    assert_eq!(
        name,
        "Armbian_community_26.11.0-trunk.137_Rk322x-box_trixie_current_6.18.64_minimal.img.xz"
    );
    assert!(url.ends_with(".img.xz"));
    assert_eq!(
        sha,
        "20e40a14cbfff4cea1f40638d966eb5224b6115b5546e0b6fed327796c9d74e9"
    );
}

#[test]
fn renders_sources_json_in_stage_and_lists_all_pillars() {
    let root = repo_root();
    let ctx = AppContext::load(Some(&root), Some(&root.join("linuxbox.example.toml"))).unwrap();
    let tmp_dir = std::env::temp_dir().join("linuxbox_sources_stage_test");
    let _ = fs::remove_dir_all(&tmp_dir);

    render_to_dir(&ctx, &tmp_dir).unwrap();
    let sources_json = fs::read_to_string(tmp_dir.join("rootfs/etc/linuxbox/sources.json")).unwrap();
    for needle in ["armbian", "rootfs", "libreelec", "kodi", "slyguy", "kodi_omega"] {
        assert!(sources_json.contains(needle), "sources.json missing '{needle}'");
    }

    let summary = render_sources_summary(&ctx);
    for section in ["Rockchip", "Armbian", "Rootfs", "LibreELEC", "kodi_omega"] {
        assert!(summary.contains(section), "sources summary missing '{section}'");
    }
    run_sources_list(&ctx).unwrap();

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn picks_non_docker_wsl_distro_from_utf16_and_utf8() {
    let utf16_txt = "\u{feff}docker-desktop\r\ndocker-desktop-data\r\nUbuntu\r\n";
    let mut raw_utf16 = Vec::with_capacity(utf16_txt.len() * 2);
    for u in utf16_txt.encode_utf16() {
        raw_utf16.extend_from_slice(&u.to_le_bytes());
    }
    assert_eq!(pick_wsl_distro_from_list(&raw_utf16).as_deref(), Some("Ubuntu"));
    assert_eq!(
        pick_wsl_distro_from_list(b"docker-desktop\nDebian\n").as_deref(),
        Some("Debian")
    );
    assert_eq!(pick_wsl_distro_from_list(b"docker-desktop\r\ndocker-desktop-data\r\n"), None);
}

#[test]
fn screen_decode_base64_decodes_png_header_and_rejects_invalid() {
    let raw = linuxbox_cli::screen::decode_base64("iVBOR\nw0KG go=\n").unwrap();
    assert_eq!(&raw, b"\x89PNG\r\n\x1a\n");
    assert!(linuxbox_cli::screen::decode_base64("abc").is_err());
    assert!(linuxbox_cli::screen::decode_base64("ab?d").is_err());
}

#[test]
fn board_list_summarizes_workspace_boards() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let boards = linuxbox_cli::board_probe::list_boards_summary(&root.join("boards")).unwrap();
    assert!(!boards.is_empty());
    let btv = boards.iter().find(|b| b.id == "btv-e9-xt-mx5").expect("btv-e9-xt-mx5 board present");
    assert_eq!(btv.soc, "RK3229");
    assert!(btv.led_count >= 1);
    assert!(btv.protected_count >= 1);
}

#[test]
fn ir_map_table_contains_linuxtv_and_pcbox_actions() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let spec = linuxbox_schema::load_remote(&root.join("remotes"), "btv-e9-nec").unwrap();
    let table = linuxbox_cli::ir_cmd::render_ir_map_table(&spec);
    assert!(table.contains("LINUXTV_ACTION"));
    assert!(table.contains("PCBOX_ACTION"));
    assert!(table.contains("KEY_TV"));
    assert!(table.contains("KEY_VIDEO"));
}

#[test]
fn generates_multi_arm_board_scaffolds_and_ranks_board_matches() {
    use linuxbox_cli::board_probe::{
        format_board_scaffold_toml, match_boards_against_probe, BoardProbeReport, ProbeInspectJson,
        ProbeLedPin,
    };
    use linuxbox_schema::{load_profiles, validate_all, BoardSpec, UserConfig};

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cfg: UserConfig = linuxbox_schema::load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();

    let h616_rep = BoardProbeReport {
        model: "Tanix TX6s H616".into(),
        compatible: vec!["allwinner,sun50i-h616".into()],
        uname_arch: "aarch64".into(),
        ram_mb: 2048,
        storage_kind: "emmc".into(),
        mac_ouis: vec!["00:11:22".into()],
        wifi_hints: vec!["rtl8189ftv".into()],
        led_inspect: Some(ProbeInspectJson {
            protected: vec![ProbeLedPin {
                chip: "gpiochip4".into(),
                line: 40,
                consumer: "ir-rx".into(),
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let h616_toml = format_board_scaffold_toml(&h616_rep);
    let h616_spec: BoardSpec = toml::from_str(&h616_toml).unwrap();
    assert_eq!(h616_spec.soc, "H616");
    assert_eq!(h616_spec.arch, "aarch64");
    assert_eq!(h616_spec.storage.lba_idbloader, 16);
    assert_eq!(h616_spec.boot.cma_mb, 256);
    validate_all(&cfg, &h616_spec, &profiles).unwrap();

    let s905_rep = BoardProbeReport {
        model: "X96 Air S905X3".into(),
        compatible: vec!["amlogic,meson-sm1".into(), "amlogic,s905x3".into()],
        uname_arch: "aarch64".into(),
        ram_mb: 4096,
        storage_kind: "emmc".into(),
        ..Default::default()
    };
    let s905_spec: BoardSpec = toml::from_str(&format_board_scaffold_toml(&s905_rep)).unwrap();
    assert_eq!(s905_spec.soc, "S905X3");
    assert_eq!(s905_spec.storage.lba_idbloader, 1);
    assert_eq!(s905_spec.boot.uart_console, "ttyAML0,115200n8");
    validate_all(&cfg, &s905_spec, &profiles).unwrap();

    let btv_rep = BoardProbeReport {
        model: "Rockchip RK322x Box".into(),
        compatible: vec!["rockchip,rk3229".into(), "btv,xt-mx5".into()],
        uname_arch: "armv7l".into(),
        ram_mb: 1024,
        storage_kind: "emmc".into(),
        mac_ouis: vec!["ec:2c:e9".into()],
        ..Default::default()
    };

    let btv_matches = match_boards_against_probe(&root.join("boards"), &btv_rep).unwrap();
    assert_eq!(btv_matches[0].id, "btv-e9-xt-mx5");
    assert!(btv_matches[0].score >= 85);

    let h616_matches = match_boards_against_probe(&root.join("boards"), &h616_rep).unwrap();
    assert_eq!(h616_matches[0].id, "h616-tvbox");

    let s905_matches = match_boards_against_probe(&root.join("boards"), &s905_rep).unwrap();
    assert_eq!(s905_matches[0].id, "amlogic-s905x3");
}

#[test]
fn maps_board_arches_to_musl_daemon_targets() {
    use linuxbox_cli::daemon_build::{daemon_binary_path, musl_target_for_arch};

    assert_eq!(
        musl_target_for_arch("armv7"),
        Some("armv7-unknown-linux-musleabihf")
    );
    assert_eq!(
        musl_target_for_arch("armhf"),
        Some("armv7-unknown-linux-musleabihf")
    );
    assert_eq!(
        musl_target_for_arch("aarch64"),
        Some("aarch64-unknown-linux-musl")
    );
    assert_eq!(
        musl_target_for_arch("arm64"),
        Some("aarch64-unknown-linux-musl")
    );
    assert_eq!(
        musl_target_for_arch("x86_64"),
        Some("x86_64-unknown-linux-musl")
    );
    assert_eq!(
        musl_target_for_arch("amd64"),
        Some("x86_64-unknown-linux-musl")
    );
    assert_eq!(
        musl_target_for_arch("riscv64"),
        Some("riscv64gc-unknown-linux-musl")
    );
    assert_eq!(musl_target_for_arch("mips64"), None);

    let root = repo_root();
    let expected = root
        .join("target")
        .join("aarch64-unknown-linux-musl")
        .join("release-target")
        .join("linuxbox-daemon");
    assert_eq!(daemon_binary_path(&root, "arm64"), Some(expected));
    assert_eq!(daemon_binary_path(&root, "unknown"), None);
}

#[test]
fn builds_delta_ota_tarball_skipping_unchanged_files() {
    use flate2::read::GzDecoder;
    use linuxbox_cli::ota::{OtaOptions, build_ota_tar_gz_delta};
    use tar::Archive;

    let root = repo_root();
    let ctx = AppContext::load(Some(&root), Some(&root.join("linuxbox.example.toml"))).unwrap();
    let opts = OtaOptions::default();

    let (_full_bytes, mut remote_manifest, diff_none) = build_ota_tar_gz_delta(&ctx, &opts, None).unwrap();
    assert!(diff_none.is_none());

    // Simulate 1 modified file on remote box
    let first_key = remote_manifest.files.keys().next().unwrap().clone();
    remote_manifest.files.insert(first_key.clone(), "0".repeat(64));

    let (delta_bytes, _local_manifest, diff_opt) =
        build_ota_tar_gz_delta(&ctx, &opts, Some(&remote_manifest)).unwrap();
    let diff = diff_opt.expect("delta diff must be produced");
    assert_eq!(diff.added, [] as [std::string::String; 0]);
    assert_eq!(diff.modified, vec![first_key.clone()]);
    assert!(diff.unchanged > 50);

    let gz = GzDecoder::new(&delta_bytes[..]);
    let mut ar = Archive::new(gz);
    let mut paths = Vec::new();
    for entry in ar.entries().unwrap() {
        let entry = entry.unwrap();
        if !entry.header().entry_type().is_dir() {
            paths.push(entry.path().unwrap().to_string_lossy().into_owned());
        }
    }
    assert_eq!(paths.len(), 3, "expected apply_ota.sh + manifest.json + 1 changed file, got {paths:?}");
    assert!(paths.iter().any(|p| p == "apply_ota.sh"));
    assert!(paths.iter().any(|p| p == "rootfs/etc/linuxbox/manifest.json"));
    assert!(paths.iter().any(|p| *p == format!("rootfs{first_key}")));
}

