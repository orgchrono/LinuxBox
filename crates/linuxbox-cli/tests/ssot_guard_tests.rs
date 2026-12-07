use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn non_test_code_lines(raw: &str) -> String {
    let head = raw.split("#[cfg(test)]").next().unwrap_or(raw);
    head.lines()
        .filter(|ln| !ln.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn rust_sources_contain_no_banned_ssot_hardcodes() {
    let root = repo_root();
    let crates_dirs = [
        root.join("crates/linuxbox-schema/src"),
        root.join("crates/linuxbox-cli/src"),
        root.join("crates/linuxbox-daemon/src"),
    ];

    let banned_rust_literals = [
        "btv-e9-xt-mx5",
        "btv-e9-nec",
        "default_value = \"linuxbox\"",
        "default_value = \".linuxbox/stage\"",
        "web_hub_port = 8080",
        "emulator-5554",
        "192.168.",
        "google.com.br",
        "127.0.0.1:5555",
    ];

    for dir in crates_dirs {
        for entry in walkdir::WalkDir::new(&dir) {
            let entry = entry.unwrap();
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("defaults.rs") {
                continue;
            }
            let raw = fs::read_to_string(path).unwrap();
            let scanned = non_test_code_lines(&raw);
            for pat in banned_rust_literals {
                assert!(
                    !scanned.contains(pat),
                    "Forbidden hardcoded pattern '{pat}' in {}",
                    path.display()
                );
            }
            assert!(
                !raw.contains("/tmp/linuxbox-kodi-action.json"),
                "Forbidden legacy root IPC file '/tmp/linuxbox-kodi-action.json' in {}",
                path.display()
            );
        }
    }
}

#[test]
fn remote_keymaps_never_emit_pointer_buttons() {
    let root = repo_root();
    for dir in [root.join("remotes"), root.join("assets/etc/rc_keymaps")] {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let raw = fs::read_to_string(&path).unwrap();
            for (idx, line) in raw.lines().enumerate() {
                let code = line.split('#').next().unwrap_or("").trim();
                assert!(
                    !code.contains("\"BTN_"),
                    "Pointer button mapped in {}:{} ({code}); use a neutral key such as KEY_F6",
                    path.display(),
                    idx + 1
                );
            }
        }
    }
}

#[test]
fn desktop_session_start_hides_raw_x_output_behind_splash() {
    let root = repo_root();
    let start = fs::read_to_string(root.join("assets/usr-local-bin/start-desktop")).unwrap();
    assert!(start.contains("linuxbox-splash"), "start-desktop must prefer the native C loading splash");
    assert!(start.contains("linuxbox-daemon splash"), "start-desktop must keep linuxbox-daemon splash fallback");
    assert!(
        start.contains("-nolisten tcp >\"$STARTX_LOG\" 2>&1"),
        "startx output must go to a log, not the tty1 console"
    );
    assert!(root.join("assets/c/linuxbox-splash.c").is_file());
    assert!(root.join("assets/usr-local-bin/tty-splash").is_file());
}

#[test]
fn target_assets_contain_no_legacy_root_kodi_ipc_file() {
    let root = repo_root();
    let bin_dir = root.join("assets/usr-local-bin");
    for entry in fs::read_dir(&bin_dir).unwrap() {
        let path = entry.unwrap().path();
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap();
        assert!(
            !raw.contains("/tmp/linuxbox-kodi-action.json"),
            "Forbidden legacy IPC file '/tmp/linuxbox-kodi-action.json' in {}",
            path.display()
        );
    }
}

#[test]
fn ssot_defaults_and_privilege_scripts_never_hardcode_default_password_or_nopasswd_all() {
    let root = repo_root();
    let defaults_raw = fs::read_to_string(root.join("catalog/defaults.toml")).unwrap();
    assert!(
        defaults_raw.contains("ssh_default_password = \"\""),
        "catalog/defaults.toml must keep ssh_default_password empty (never hardcoded)"
    );
    for rel in [
        "builder/build-image.sh",
        "crates/linuxbox-cli/src/ota/apply_ota.sh",
    ] {
        let raw = fs::read_to_string(root.join(rel)).unwrap();
        assert!(
            !raw.contains("NOPASSWD: ALL") && !raw.contains("NOPASSWD:ALL"),
            "{rel} must use narrow LINUXBOX_APPLIANCE sudoers allowlists instead of NOPASSWD: ALL"
        );
    }
}

#[test]
fn skin_and_splash_respect_ssot_layout_and_monotonic_contracts() {
    let root = repo_root();
    let wall = fs::read_to_string(root.join("assets/kodi/skin/view_500_wall.xml")).unwrap();
    assert!(!wall.contains("fallback=\"DefaultVideo.png\""), "View_500_Wall cards must use calm dark-slate fallback");
    assert!(!wall.contains("DefaultFolder.png") && !wall.contains("DefaultFolderBack.png"), "View_500_Wall must never render repetitive folder/back placeholders");
    assert!(!wall.contains("<width>330</width>\n\t\t\t\t<height>185</height>"), "Parent card must not render giant white arrow");
    assert!(wall.contains("<top>108</top>") && wall.contains("<height>88</height>") && wall.contains("<top>216</top>"));

    let home = fs::read_to_string(root.join("assets/kodi/skin/home.xml")).unwrap();
    assert!(!home.contains("DefaultFolder.png"), "home.xml must not fall back to DefaultFolder.png");

    let vars = fs::read_to_string(root.join("assets/kodi/skin/card_thumb_var.xml")).unwrap();
    assert!(!vars.contains("DefaultFolder.png") && !vars.contains("DefaultFolderBack.png"), "card_thumb_var.xml must never fall back to folder/back placeholders");
    let badge_sec = vars.split("name=\"LinuxBoxHeroBadgeVar\"").nth(1).unwrap_or("");
    assert!(!badge_sec.contains("Container.NumItems"), "LinuxBoxHeroBadgeVar must not duplicate TopBar item count");
    assert!(vars.contains("LinuxBoxSectionIconVar"), "Variables must expose section icons for Wall tiles");

    let hud_xml = fs::read_to_string(root.join("assets/kodi/skin/includes_perf_hud.xml")).unwrap();
    assert!(hud_xml.contains("LinuxBoxPerf.Img") && !hud_xml.contains("System.FPS"));

    let splash = fs::read_to_string(root.join("assets/c/linuxbox-splash.c")).unwrap();
    assert!(!splash.contains("span * 2 - phase"), "Splash progress bar must never reverse direction");
    assert!(splash.contains("load_or_init_splash_t0_ms"));
}
