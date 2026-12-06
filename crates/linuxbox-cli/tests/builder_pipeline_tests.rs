use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn root_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn builder_has_zero_python_and_pipeline_files_are_pure_lf() {
    let root = root_dir();
    let builder_dir = root.join("builder");
    for entry in walkdir::WalkDir::new(&builder_dir) {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            assert_ne!(
                entry.path().extension().and_then(|e| e.to_str()),
                Some("py"),
                "Legacy Python file forbidden under builder/: {}",
                entry.path().display()
            );
        }
    }

    let targets = [
        "builder/build-image.sh",
        "builder/build-ffmpeg-v4l2request.sh",
        "builder/check-image.sh",
        "builder/Dockerfile",
        ".github/workflows/ci.yml",
        ".github/workflows/build-image.yml",
        ".github/workflows/release.yml",
        ".github/actions/setup-image-builder/action.yml",
        "docs/UPSTREAM-REFERENCES.md",
        "docs/ABOUT.md",
        "docs/COMPATIBLE-DEVICES.md",
        "docs/ROADMAP.md",
        "docs/architecture-ssot.md",
        "docs/linuxtv-kodi-vpu.md",
        "docs/hardware-btv-e9.md",
        "docs/flashing-and-pipeline.md",
        "docs/i18n/pt-BR/README.md",
        "docs/i18n/es/README.md",
        "CONTRIBUTING.md",
        "sources.toml",
        "catalog/defaults.toml",
        "i18n/en-US.toml",
        "i18n/pt-BR.toml",
        "i18n/es-ES.toml",
        "schemas/board.schema.json",
        "schemas/config.schema.json",
        "schemas/defaults.schema.json",
        "schemas/edition.schema.json",
        "schemas/i18n.schema.json",
        "schemas/profile.schema.json",
        "schemas/remote.schema.json",
        "schemas/sources.schema.json",
        "README.md",
        "AGENTS.md",
    ];
    for rel in targets {
        let p = root.join(rel);
        assert!(p.is_file(), "Expected file missing: {}", p.display());
        let raw = fs::read(&p).unwrap();
        assert!(
            !raw.windows(2).any(|w| w == b"\r\n"),
            "CRLF line endings forbidden in {rel}"
        );
    }
}

#[test]
fn build_scripts_match_ssot_targets_and_avoid_sigpipe() {
    let root = root_dir();
    let ff_script = fs::read_to_string(root.join("builder/build-ffmpeg-v4l2request.sh")).unwrap();
    assert!(ff_script.starts_with("#!/bin/bash\n"));
    assert!(ff_script.contains("9b16b8731d78e596b4be0d720428ca42df642bb2d78342881ff7f5bc29fc9623"));
    assert!(ff_script.contains("--enable-v4l2-request"));
    assert!(ff_script.contains("h264_v4l2request"));

    let img_script = fs::read_to_string(root.join("builder/build-image.sh")).unwrap();
    assert!(!img_script.contains("patch-dtb.py"));
    for needle in [
        "TARGET=\"linuxbox\"",
        "\"$TARGET\" = \"linuxbox\"",
        "\"$TARGET\" = \"libreelec\"",
        "--rootfs-cache",
        "--uboot-fdt",
        "core-rootfs",
        "resolve_linuxbox_bin",
        "compress_output_image",
        "linuxbox-cursor.c",
        "linuxbox-perf-hud.c",
    ] {
        assert!(img_script.contains(needle), "build-image.sh missing '{needle}'");
    }

    let chk_script = fs::read_to_string(root.join("builder/check-image.sh")).unwrap();
    assert!(!chk_script.contains("printf '%s\\n' \"$DTB_DTS\""));
    assert!(!chk_script.contains("| grep -q \"okay\""));
    assert!(!chk_script.contains("| grep -q 'default-state = \"off\"'"));
    for needle in [
        "TMP_DTS=$(mktemp",
        "rm -f \"$TMP_DTS\"",
        "/hdmi@200a0000/",
        "gpio-leds",
        "default-state = \"off\"",
        "MNT_CHK/SYSTEM",
        "LinuxBox_Core",
    ] {
        assert!(chk_script.contains(needle), "check-image.sh missing '{needle}'");
    }
}

#[test]
fn sources_toml_and_upstream_docs_stay_complete() {
    let root = root_dir();
    let doc: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("sources.toml")).unwrap()).unwrap();

    for val in [
        &doc["rkbin"]["loader_sha256"],
        &doc["rootfs"]["minirootfs_sha256"],
        &doc["images"]["armbian"]["sha256"],
        &doc["images"]["libreelec"]["sha256"],
    ] {
        let hex = val.as_str().unwrap_or("");
        assert!(
            hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
            "Invalid SHA-256 in sources.toml: '{hex}'"
        );
    }

    for k in ["home_url", "wiki_url", "pmbootstrap_repo", "pmaports_repo", "device_target"] {
        let v = doc["nura"].get(k).and_then(toml::Value::as_str).unwrap_or("").trim();
        assert!(!v.is_empty(), "nura.{k} is empty");
    }

    let repo_ids: BTreeSet<&str> = doc["kodi"]["repos"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r.get("id").and_then(toml::Value::as_str))
        .collect();
    let expected_repos: BTreeSet<&str> =
        ["kodi_omega", "slyguy", "castagnait", "sandmann79"].into_iter().collect();
    assert_eq!(repo_ids, expected_repos);

    let refs_doc = fs::read_to_string(root.join("docs/UPSTREAM-REFERENCES.md")).unwrap();
    for expected in [
        "armbian.com/boards/rk322x-box",
        "nura.eco",
        "ilmich.libreelec.tv",
        "mirrors.kodi.tv",
        "slyguy.uk",
    ] {
        assert!(refs_doc.contains(expected), "UPSTREAM-REFERENCES.md missing '{expected}'");
    }
}
