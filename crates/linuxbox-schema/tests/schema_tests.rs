use std::fs;
use std::path::{Path, PathBuf};

use linuxbox_schema::{
    export_json_schemas, load_board, load_edition, load_profiles, load_remote, load_toml,
    validate_all, validate_edition, validate_remote, validate_sources, BoardSpec, EditionSpec,
    IrPowerAction, IrqAffinityRule, IrqBalanceMode, KodiRepoSource, LedBehaviorPreset, LedEffect,
    LedEffectSpeed, LedGroup, LedPinDrive, LedRole, LedSemanticsSpec, LedSpec, LedStatePreset,
    PinDriveState, ProfileSpec, RemoteSpec, ResolvedPlan, SchemaError, SourcesManifest, UserConfig,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn parses_and_validates_all_repo_ssot_files() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let sources: SourcesManifest = load_toml(&root.join("sources.toml")).unwrap();
    assert_eq!(sources.version, "0.2.0");
    validate_sources(&sources).unwrap();
    assert_ne!(sources.rkbin.loader_url, "");
    assert_ne!(sources.nura.home_url, "");
    assert_eq!(sources.rootfs.provider, "alpine");
    assert_eq!(sources.rootfs.layers.core, "core-rootfs");
    assert_eq!(sources.rootfs.layers.tv, "tv-rootfs");
    assert_eq!(sources.rootfs.layers.pc, "pc-rootfs");
    assert_ne!(sources.images.armbian.url, "");
    assert_ne!(sources.images.libreelec.url, "");
    assert_ne!(sources.kodi.widevine_modules_url, "");
    let kodi_ids: Vec<&str> = sources.kodi.repos.iter().map(|r| r.id.as_str()).collect();
    for expected in ["kodi_omega", "slyguy", "castagnait", "sandmann79"] {
        assert!(kodi_ids.contains(&expected), "missing kodi repo '{expected}'");
    }

    let editions_dir = root.join("editions");
    let mut edition_ids = Vec::new();
    for entry in fs::read_dir(&editions_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|e| e.to_str()) == Some("toml") {
            let ed: EditionSpec = load_toml(&p).unwrap();
            validate_edition(&ed).unwrap();
            edition_ids.push(ed.id);
        }
    }
    for exp in ["linuxbox", "core", "libreelec"] {
        assert!(edition_ids.contains(&exp.to_string()), "missing edition '{exp}'");
    }

    let remotes_dir = root.join("remotes");
    let mut remote_ids = Vec::new();
    for entry in fs::read_dir(&remotes_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|e| e.to_str()) == Some("toml") {
            let rem: RemoteSpec = load_toml(&p).unwrap();
            validate_remote(&rem).unwrap();
            remote_ids.push(rem.id);
        }
    }
    assert!(remote_ids.contains(&"btv-e9-nec".to_string()));
    assert!(remote_ids.contains(&"generic-android-tvbox".to_string()));

    let boards_dir = root.join("boards");
    let profiles_dir = root.join("profiles");

    let mut profile_ids = Vec::new();
    for entry in fs::read_dir(&profiles_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|e| e.to_str()) == Some("toml") {
            let prof: ProfileSpec = load_toml(&p).unwrap();
            profile_ids.push(prof.id);
        }
    }
    assert!(profile_ids.len() >= 6);

    let all_profiles = load_profiles(&profiles_dir, &profile_ids).unwrap();

    let mut board_count = 0;
    for entry in fs::read_dir(&boards_dir).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().and_then(|e| e.to_str()) == Some("toml") {
            let board: BoardSpec = load_toml(&p).unwrap();
            validate_all(&cfg, &board, &all_profiles).unwrap();
            board_count += 1;
        }
    }
    assert!(board_count >= 4);

    let board = load_board(&boards_dir, &cfg.board).unwrap();
    let edition = load_edition(&editions_dir, &cfg.edition).unwrap();
    let remote = load_remote(
        &remotes_dir,
        cfg.remote
            .as_deref()
            .or(board.ir.remote.as_deref())
            .unwrap_or("btv-e9-nec"),
    )
    .unwrap();
    let active_profiles = load_profiles(&profiles_dir, &cfg.profiles).unwrap();
    validate_all(&cfg, &board, &active_profiles).unwrap();
    validate_edition(&edition).unwrap();
    validate_remote(&remote).unwrap();
}

#[test]
fn rejects_protected_gpio_and_invalid_chip_and_excessive_zram() {
    let root = repo_root();
    let mut cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let mut board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();

    // Collide LED with protected USB host regulator pin (gpiochip3:20)
    board.leds[0].chip = "gpiochip3".into();
    board.leds[0].line = 20;
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("protected_gpios")));

    // Invalid line >= 32
    board.leds[0].chip = "gpiochip0".into();
    board.leds[0].line = 42;
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("invalid line")));

    // Invalid chip
    board.leds[0].chip = "gpiochip9".into();
    board.leds[0].line = 1;
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("invalid chip")));

    // Duplicate pin across two roles
    board.leds[0].chip = board.leds[1].chip.clone();
    board.leds[0].line = board.leds[1].line;
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("Duplicate LED GPIO")));

    // Restore valid LED and test excessive zRAM
    board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    cfg.memory.zram_mb = Some(900); // > 75% of 1024
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("zram_mb")));

    // Reject out-of-range CMA reservations
    cfg = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    board.boot.cma_mb = 512; // > 25% of 1024
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("cma_mb")));

    board.boot.cma_mb = 8; // < 16 MB minimum
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("cma_mb")));
}

#[test]
fn rejects_openrc_runlevel_conflict() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    let mut profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();
    profiles[0].openrc.default.push("box-performance".into());

    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("OpenRC conflict")));
}

#[test]
fn rejects_duplicate_led_role() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let mut board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();
    board.leds.push(LedSpec {
        role: LedRole::PowerOk,
        label: "dup".into(),
        chip: "gpiochip0".into(),
        line: 15,
        active_low: false,
        default_trigger: "none".into(),
        window: None,
        channel: None,
        off_state: None,
        default_duty: None,
        standby_duty: None,
        description: String::new(),
    });
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("Duplicate LED role")));
}

#[test]
fn renders_runtime_configs_overlay_ir_and_schemas() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let board = load_board(&root.join("boards"), &cfg.board).unwrap();
    let edition = load_edition(&root.join("editions"), &cfg.edition).unwrap();
    let remote = load_remote(&root.join("remotes"), "btv-e9-nec").unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();
    let plan = ResolvedPlan::resolve_with_ssot(&cfg, &board, &profiles, Some(edition), Some(remote));

    let env_txt = plan.render_runtime_env();
    assert!(env_txt.contains("LINUXBOX_EDITION=\"linuxbox\""));
    assert!(env_txt.contains("LINUXBOX_DEFAULT_MODE=\"linuxtv\""));
    assert!(env_txt.contains("LINUXBOX_BOARD_SOC=\"RK3229\""));
    assert!(env_txt.contains("LINUXBOX_HOSTNAME=\"box\""));
    assert!(env_txt.contains("LINUXBOX_BROWSER=\"firefox-esr\""));
    assert!(env_txt.contains("LINUXBOX_ZRAM_SIZE_MB=\"512\""));
    assert!(env_txt.contains("LINUXBOX_AUDIO_OUTPUT=\"hdmi\""));
    assert!(env_txt.contains("LINUXBOX_ALSA_HDMI_DEVICE=\"ALSA:default|Default (HDMI 100c0000.i2s0-i2s-hifi i2s-hifi-0)\""));
    assert!(env_txt.contains("LINUXBOX_AUDIO_SAMPLE_RATE=\"48000\""));
    assert!(env_txt.contains("LINUXBOX_HDMI_MODE=\"auto\""));
    assert!(env_txt.contains("LINUXBOX_LEGACY_CAPTURE_MAX_PCLK_KHZ=\"75000\""));
    assert!(env_txt.contains("LINUXBOX_BOOT_TIMEOUT_DS=\"10\""));
    assert!(env_txt.contains("LINUXBOX_CPU_GOVERNOR=\"schedutil\""));
    assert!(env_txt.contains("LINUXBOX_GPU_GOVERNOR=\"simple_ondemand\""));
    assert!(env_txt.contains("LINUXBOX_GPU_POLLING_MS=\"50\""));
    assert!(env_txt.contains("LINUXBOX_THERMAL_WARN_HIGH_C=\"92\""));
    assert!(env_txt.contains("LINUXBOX_THERMAL_WARN_CLEAR_C=\"85\""));
    assert!(env_txt.contains("LINUXBOX_KODI_CACHE_MB=\"24\""));
    assert!(env_txt.contains("LINUXBOX_REMOTE_ID=\"btv-e9-nec\""));
    assert!(env_txt.contains("LINUXBOX_IR_KEYMAP=\"/etc/rc_keymaps/btv_e9.toml\""));
    assert!(env_txt.contains("LINUXBOX_IR_ACTIONS_FILE=\"/etc/linuxbox/ir-actions.json\""));
    assert!(env_txt.contains("LINUXBOX_ALLOW_DESTRUCTIVE_MASKROM=\"0\""));

    let ir_actions = plan.render_ir_actions_json();
    let ir_val: serde_json::Value = serde_json::from_str(&ir_actions).unwrap();
    assert_eq!(ir_val["remote_id"], "btv-e9-nec");
    assert_eq!(ir_val["linuxtv"]["KEY_F6"], "mode:pcbox");
    assert!(ir_val["linuxtv"].get("BTN_MOUSE").is_none());
    assert_eq!(ir_val["pcbox"]["KEY_TV"], "mode:linuxtv");
    assert_eq!(ir_val["pcbox"]["KEY_VIDEO"], "mode:linuxtv");

    let asound = plan.render_asound_conf();
    assert!(asound.contains("CARD=HDMI"));
    assert!(asound.contains("card HDMI"));
    assert!(asound.contains("linuxbox_softvol"));
    assert!(asound.contains("Master"));

    let leds_txt = plan.render_leds_conf();
    assert!(leds_txt.contains("[led.power_ok]"));
    assert!(leds_txt.contains("chip = gpiochip3"));
    assert!(leds_txt.contains("line = 21"));

    let dts = plan.render_leds_dts_overlay();
    assert!(dts.contains("/dts-v1/;"));
    assert!(dts.contains("linuxbox-leds {"));
    assert!(dts.contains("compatible = \"gpio-leds\";"));
    assert!(dts.contains("gpios = <&gpio3 21 0>;"));
    assert!(dts.contains("gpios = <&gpio0 1 0>;"));
    assert!(dts.contains("linux,default-trigger = \"none\";"));
    assert!(!dts.contains("default-state = \"on\";"));
    assert!(dts.contains("default-state = \"off\";"));

    let sysctl = plan.render_sysctl_conf();
    assert!(sysctl.contains("vm.oom_kill_allocating_task=0"));
    assert!(sysctl.contains("vm.swappiness=100"));
    assert!(sysctl.contains("vm.vfs_cache_pressure=65"));
    assert!(sysctl.contains("vm.min_free_kbytes=12288"));

    let extlinux = plan.render_extlinux_conf("1111-2222", None);
    assert!(extlinux.contains("MENU TITLE LinuxBox / LinuxTV Boot Menu"));
    assert!(extlinux.contains("PROMPT 1"));
    assert!(extlinux.contains("TIMEOUT 10"));
    assert!(extlinux.contains("DEFAULT LinuxTV_Kodi"));
    assert!(extlinux.contains("LABEL LinuxTV_Kodi"));
    assert!(extlinux.contains("LABEL PCBox_Desktop"));
    assert!(extlinux.contains("LABEL LinuxBox_Recovery"));
    assert!(extlinux.contains("linuxbox.mode=linuxtv"));
    assert!(extlinux.contains("linuxbox.mode=pcbox"));
    assert!(extlinux.contains("fdt /rk322x-box.dtb"));
    assert!(extlinux.contains("video=HDMI-A-1:1280x720@60e"));
    assert!(extlinux.contains("cma=128M"));

    let plan_json = plan.to_build_plan_json().unwrap();
    assert!(plan_json.contains("\"btv-e9-xt-mx5\""));

    let tmp_dir = std::env::temp_dir().join("linuxbox_schema_export_test");
    let _ = fs::remove_dir_all(&tmp_dir);
    let written = export_json_schemas(&tmp_dir).unwrap();
    assert_eq!(written.len(), 8);
    for p in &written {
        let raw = fs::read_to_string(p).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(val.get("$schema").is_some());
    }
    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn rejects_invalid_led_states_and_protected_pins() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();
    let mut board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();

    // Protected pin inside led_states must be rejected (gpiochip2:11 is HDMI PHY regulator)
    board.led_states.push(LedStatePreset {
        name: "bad_hdmi".into(),
        group: LedGroup::Power,
        color: String::new(),
        description: String::new(),
        pins: vec![LedPinDrive {
            chip: "gpiochip2".into(),
            line: 11,
            state: PinDriveState::Low,
            duty: None,
        }],
    });
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("protected_gpios")));

    // Duplicate pin inside same preset must be rejected
    board.led_states.pop();
    board.led_states.push(LedStatePreset {
        name: "dup_pin".into(),
        group: LedGroup::Power,
        color: String::new(),
        description: String::new(),
        pins: vec![
            LedPinDrive {
                chip: "gpiochip3".into(),
                line: 21,
                state: PinDriveState::High,
                duty: None,
            },
            LedPinDrive {
                chip: "gpiochip3".into(),
                line: 21,
                state: PinDriveState::Hiz,
                duty: None,
            },
        ],
    });
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("Duplicate pin")));

    // Empty pins inside led_states must be rejected
    board.led_states.pop();
    board.led_states.push(LedStatePreset {
        name: "empty_pins".into(),
        group: LedGroup::Power,
        color: "green".into(),
        description: String::new(),
        pins: vec![],
    });
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("at least one pin")));

    // Reject invalid duty cycles (0%, >=100%, or non-HIGH pin)
    for bad_drive in [
        LedPinDrive {
            chip: "gpiochip3".into(),
            line: 21,
            state: PinDriveState::High,
            duty: Some(0),
        },
        LedPinDrive {
            chip: "gpiochip3".into(),
            line: 21,
            state: PinDriveState::High,
            duty: Some(100),
        },
        LedPinDrive {
            chip: "gpiochip3".into(),
            line: 21,
            state: PinDriveState::Low,
            duty: Some(50),
        },
    ] {
        board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
        board.led_states.push(LedStatePreset {
            name: "bad_duty".into(),
            group: LedGroup::Power,
            color: "orange".into(),
            description: String::new(),
            pins: vec![bad_drive],
        });
        let err = validate_all(&cfg, &board, &profiles).unwrap_err();
        assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("duty cycle")));
    }

    // Duplicate state name must be rejected
    board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    let dup = board.led_states[0].clone();
    board.led_states.push(dup);
    let err = validate_all(&cfg, &board, &profiles).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("Duplicate LED state name")));
}

#[test]
fn validates_and_renders_led_states_truth_table() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();
    let board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    let plan = ResolvedPlan::resolve(&cfg, &board, &profiles);
    let leds_txt = plan.render_leds_conf();
    assert!(leds_txt.contains("gpiochip3:21=high@35"));
    assert!(leds_txt.contains("[state.lime]"));
    assert!(leds_txt.contains("group = power"));
    assert!(leds_txt.contains("gpiochip0:1=high@18"));
    assert!(leds_txt.contains("preset = standard"));
    assert!(leds_txt.contains("effect = solid"));
    assert!(leds_txt.contains("effect_speed = normal"));
    assert!(leds_txt.contains("window = power"));
    assert!(leds_txt.contains("channel = green"));
    assert!(leds_txt.contains("off_state = low"));
    assert!(leds_txt.contains("default_duty = 35"));
    assert!(leds_txt.contains("gpiochip2:8=high@25"));
    assert!(leds_txt.contains("default_duty = 25"));
    assert!(leds_txt.contains("standby_duty = 18"));
    assert!(leds_txt.contains("[preset.cinema]"));
    assert!(leds_txt.contains("[preset.stealth]"));
    assert!(plan.render_runtime_env().contains("LINUXBOX_IR_POWER_ACTION=\"standby_3tap_poweroff\""));

    let legacy_sem: LedSemanticsSpec = toml::from_str(
        r#"
net_idle = "custom_eth"
net_txrx = "blink:custom_eth"
"#,
    )
    .unwrap();
    assert_eq!(legacy_sem.net_eth_idle, "custom_eth");
    assert_eq!(legacy_sem.net_eth_txrx, "blink:custom_eth");
    assert_eq!(legacy_sem.net_wifi_idle, "net_lime");
    assert_eq!(legacy_sem.warning, "orange");
}

#[test]
fn resolves_led_presets_manual_overrides_and_rejects_incoherent_specs() {
    let root = repo_root();
    let base_cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let board = load_board(&root.join("boards"), "btv-e9-xt-mx5").unwrap();
    let profiles = load_profiles(&root.join("profiles"), &base_cfg.profiles).unwrap();
    let state_names: std::collections::HashSet<&str> =
        board.led_states.iter().map(|s| s.name.as_str()).collect();

    for preset in LedBehaviorPreset::ALL {
        let mut cfg = base_cfg.clone();
        cfg.leds.preset = preset;
        validate_all(&cfg, &board, &profiles).unwrap();
        let resolved = cfg.leds.resolve_semantics(&board.led_semantics);
        for (role, target) in resolved.entries() {
            let clean = target.strip_prefix("blink:").unwrap_or(target);
            assert!(
                state_names.contains(clean),
                "preset {} role {} resolved to unknown state {}",
                preset.as_str(),
                role,
                clean
            );
        }
    }

    let mut custom = base_cfg.clone();
    custom.leds.preset = LedBehaviorPreset::Stealth;
    custom.leds.semantics.standby = Some("red_weak".into());
    custom.leds.standby_intensity_pct = Some(60);
    custom.leds.effect = LedEffect::Heartbeat;
    custom.leds.effect_speed = LedEffectSpeed::Fast;
    custom.power.button_action = IrPowerAction::StandbyToggle;
    custom.power.triple_tap_window_ms = 1800;
    validate_all(&custom, &board, &profiles).unwrap();

    let plan = ResolvedPlan::resolve(&custom, &board, &profiles);
    assert_eq!(plan.effective_led_semantics.online, "off");
    assert_eq!(plan.effective_led_semantics.standby, "red_weak");
    assert_eq!(plan.effective_led_semantics.net_eth_idle, "net_off");
    let leds_txt = plan.render_leds_conf();
    assert!(leds_txt.contains("preset = stealth"));
    assert!(leds_txt.contains("standby_intensity_pct = 60"));
    assert!(leds_txt.contains("effect = heartbeat"));
    assert!(leds_txt.contains("effect_speed = fast"));
    assert!(leds_txt.contains("\nstandby = red_weak\n"));
    let env_txt = plan.render_runtime_env();
    assert!(env_txt.contains("LINUXBOX_IR_POWER_ACTION=\"standby_toggle\""));
    assert!(env_txt.contains("LINUXBOX_POWER_TRIPLE_TAP_WINDOW_MS=\"1800\""));

    let mut bad_sem = custom.clone();
    bad_sem.leds.semantics.standby = Some("nonexistent_red".into());
    assert!(validate_all(&bad_sem, &board, &profiles).is_err());

    let mut bad_si = custom.clone();
    bad_si.leds.standby_intensity_pct = Some(2);
    assert!(validate_all(&bad_si, &board, &profiles).is_err());

    let mut bad_win = custom.clone();
    bad_win.power.triple_tap_window_ms = 100;
    assert!(validate_all(&bad_win, &board, &profiles).is_err());

    let mut bad_board = board.clone();
    bad_board.leds[0].off_state = Some(PinDriveState::High);
    assert!(validate_all(&base_cfg, &bad_board, &profiles).is_err());

    let mut bad_duty_board = board.clone();
    bad_duty_board.leds[0].default_duty = Some(100);
    assert!(validate_all(&base_cfg, &bad_duty_board, &profiles).is_err());
}

#[test]
fn rejects_invalid_sources_and_remotes() {
    let root = repo_root();
    let valid: SourcesManifest = load_toml(&root.join("sources.toml")).unwrap();

    let mut short_sha = valid.clone();
    short_sha.rkbin.loader_sha256 = "abcd".into();
    let err = validate_sources(&short_sha).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("SHA-256")));

    let mut non_hex_sha = valid.clone();
    non_hex_sha.images.armbian.sha256 = "z".repeat(64);
    let err = validate_sources(&non_hex_sha).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("SHA-256")));

    let mut bad_url = valid.clone();
    bad_url.nura.home_url = "ftp://nura.eco/".into();
    let err = validate_sources(&bad_url).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("URL")));

    let mut dup_kodi = valid;
    dup_kodi.kodi.repos.push(KodiRepoSource {
        id: "slyguy".into(),
        xml_url: "https://slyguy.uk/addons.xml".into(),
        datadir: "https://slyguy.uk/".into(),
        ..Default::default()
    });
    let err = validate_sources(&dup_kodi).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("Duplicate Kodi repo id")));

    let mut bad_rem = load_remote(&root.join("remotes"), "btv-e9-nec").unwrap();
    bad_rem
        .actions
        .linuxtv
        .insert("KEY_TV".into(), "invalid_prefix:foo".into());
    let err = validate_remote(&bad_rem).unwrap_err();
    assert!(matches!(err, SchemaError::Validation(msg) if msg.contains("invalid action")));
}

#[test]
fn renders_irq_policy_and_validates_board_irq_rules() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let mut board = load_board(&root.join("boards"), &cfg.board).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();

    board.performance.irq_balance_mode = IrqBalanceMode::Custom;
    board.performance.irq_rules = vec![IrqAffinityRule {
        pattern: "nvme0q1".into(),
        target: "2-3".into(),
    }];
    validate_all(&cfg, &board, &profiles).unwrap();

    let plan = ResolvedPlan::resolve(&cfg, &board, &profiles);
    let pol = plan.render_irq_policy_conf();
    assert!(pol.contains("MODE=custom\n"));
    assert!(pol.contains("NET="));
    assert!(pol.contains("GPU_VPU="));
    assert!(pol.contains("RULE\t2-3\tnvme0q1\n"));
    let env_txt = plan.render_runtime_env();
    assert!(env_txt.contains("LINUXBOX_IRQ_BALANCE_MODE=\"custom\""));
    assert!(env_txt.contains("LINUXBOX_IRQ_POLICY_FILE=\"/etc/linuxbox/irq-policy.conf\""));

    let mut bad_tgt = board.clone();
    bad_tgt.performance.irq_rules[0].target = "cpu0".into();
    assert!(validate_all(&cfg, &bad_tgt, &profiles).is_err());

    let mut bad_pat = board;
    bad_pat.performance.irq_rules[0].pattern = "foo\nbar".into();
    assert!(validate_all(&cfg, &bad_pat, &profiles).is_err());
}

#[test]
fn renders_multi_arch_modules_and_validates_module_names() {
    let root = repo_root();
    let cfg: UserConfig = load_toml(&root.join("linuxbox.example.toml")).unwrap();
    let profiles = load_profiles(&root.join("profiles"), &cfg.profiles).unwrap();

    for (board_id, exp_arch, exp_kern_mod, exp_ir_mod) in [
        ("btv-e9-xt-mx5", "armv7", "lima", "rockchip_ir"),
        ("amlogic-s905x3", "aarch64", "meson_drm", "meson_ir"),
        ("h616-tvbox", "aarch64", "sun4i_drm", "sunxi_cir"),
        ("rk3318-box", "aarch64", "panfrost", "gpio_ir_recv"),
    ] {
        let board = load_board(&root.join("boards"), board_id).unwrap();
        validate_all(&cfg, &board, &profiles).unwrap();
        let plan = ResolvedPlan::resolve(&cfg, &board, &profiles);
        let mods_txt = plan.render_modules_load();
        assert!(mods_txt.contains(exp_kern_mod), "{board_id} missing {exp_kern_mod}");
        let env_txt = plan.render_runtime_env();
        assert!(env_txt.contains(&format!("LINUXBOX_BOARD_ARCH=\"{exp_arch}\"")));
        assert!(env_txt.contains(exp_kern_mod));
        assert!(env_txt.contains(exp_ir_mod));
        let ext_txt = plan.render_extlinux_conf("1111-2222", None);
        assert!(ext_txt.contains("HW GPU/VPU"));
    }

    let mut bad_mod_board = load_board(&root.join("boards"), "amlogic-s905x3").unwrap();
    bad_mod_board.boot.kernel_modules = vec!["bad;rm -rf /".into()];
    assert!(validate_all(&cfg, &bad_mod_board, &profiles).is_err());

    let mut bad_ir_board = load_board(&root.join("boards"), "amlogic-s905x3").unwrap();
    bad_ir_board.ir.driver_modules = vec!["../evil".into()];
    assert!(validate_all(&cfg, &bad_ir_board, &profiles).is_err());
}
