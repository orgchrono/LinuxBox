use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn collect_files(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files(&p, ext, out);
        } else if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            out.push(p);
        }
    }
}

#[test]
fn pure_domain_crates_forbid_unsafe_code() {
    let root = repo_root();
    for rel in [
        "crates/linuxbox-i18n/src/lib.rs",
        "crates/linuxbox-schema/src/lib.rs",
    ] {
        let raw = fs::read_to_string(root.join(rel)).unwrap();
        assert!(
            raw.contains("#![forbid(unsafe_code)]"),
            "{rel} must enforce #![forbid(unsafe_code)]"
        );
    }
}

fn deps_section(toml: &str) -> &str {
    toml.split("[dependencies]").nth(1).unwrap_or("")
}

#[test]
fn workspace_crate_dag_is_acyclic_and_minimal() {
    let root = repo_root();
    let i18n_toml = fs::read_to_string(root.join("crates/linuxbox-i18n/Cargo.toml")).unwrap();
    let schema_toml = fs::read_to_string(root.join("crates/linuxbox-schema/Cargo.toml")).unwrap();
    let daemon_toml = fs::read_to_string(root.join("crates/linuxbox-daemon/Cargo.toml")).unwrap();
    let cli_toml = fs::read_to_string(root.join("crates/linuxbox-cli/Cargo.toml")).unwrap();

    assert!(!deps_section(&i18n_toml).contains("linuxbox-"));
    assert!(
        !deps_section(&schema_toml).contains("linuxbox-cli")
            && !deps_section(&schema_toml).contains("linuxbox-daemon")
    );
    assert!(!deps_section(&daemon_toml).contains("linuxbox-cli"));
    assert!(!deps_section(&cli_toml).contains("linuxbox-daemon"));
}

fn collect_crate_rs_sources(root: &Path) -> Vec<(String, PathBuf, String)> {
    let mut rs_files = Vec::new();
    collect_files(&root.join("crates"), "rs", &mut rs_files);
    rs_files
        .into_iter()
        .filter_map(|path| {
            let rel = path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
            let raw = fs::read_to_string(&path).ok()?;
            Some((rel, path, raw))
        })
        .collect()
}

#[test]
fn pure_core_modules_have_no_io_or_unsafe() {
    let root = repo_root();
    let forbidden = ["std::fs", "std::net", "std::process", "libc::", "unsafe {", "unsafe{"];
    for (rel, _, raw) in collect_crate_rs_sources(&root) {
        if !(rel.contains("/core/") || rel.ends_with("_core.rs") || rel.ends_with("/core.rs")) {
            continue;
        }
        let prod = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
        assert!(
            prod.contains("#![forbid(unsafe_code)]"),
            "Pure FCIS module {rel} must enforce #![forbid(unsafe_code)]"
        );
        for line in prod.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for pat in forbidden {
                assert!(!line.contains(pat), "Pure FCIS module {rel} must not contain '{pat}'");
            }
        }
    }
}

#[test]
fn source_files_respect_loc_cap_and_ratchet() {
    let root = repo_root();
    let ratchet: BTreeMap<&str, usize> = BTreeMap::new();

    for (rel, _, raw) in collect_crate_rs_sources(&root) {
        if rel.contains("/tests/") {
            continue;
        }
        let prod_lines = raw.split("#[cfg(test)]").next().unwrap_or(&raw).lines().count();
        let total_lines = raw.lines().count();
        let prod_limit = ratchet.get(rel.as_str()).copied().unwrap_or(350);
        assert!(
            prod_lines <= prod_limit && total_lines <= 400,
            "LOC cap exceeded for {rel}: prod={prod_lines} (cap {prod_limit}), total={total_lines} (cap 400)"
        );
    }

    let mut asset_files = Vec::new();
    for (dir, ext) in [
        ("assets/c", "c"),
        ("assets/c", "h"),
        ("assets/kodi", "py"),
        ("builder", "py"),
    ] {
        collect_files(&root.join(dir), ext, &mut asset_files);
    }
    for path in asset_files {
        let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let lines = fs::read_to_string(&path).unwrap().lines().count();
        let limit = ratchet.get(rel.as_str()).copied().unwrap_or(350);
        assert!(
            lines <= limit,
            "LOC cap exceeded for {rel}: {lines} > {limit} (split into cohesive modules)"
        );
    }
}

#[test]
fn unit_tests_contain_no_wall_clock_sleeps() {
    let root = repo_root();
    for (rel, path, raw) in collect_crate_rs_sources(&root) {
        if rel.contains("/tests/") {
            continue;
        }
        let Some((_, test_part)) = raw.split_once("#[cfg(test)]") else { continue };
        assert!(
            !test_part.contains("thread::sleep"),
            "Anti-flaky guard: avoid thread::sleep inside unit tests of {}",
            path.display()
        );
    }
}

#[test]
fn zero_web_hub_html_js_css_remains() {
    let root = repo_root();
    assert!(!root.join("assets/web").exists(), "assets/web must be completely removed");
    assert!(!root.join(".oxlintrc.json").exists(), ".oxlintrc.json must be removed");
    assert!(!root.join(".uxlintrc.yml").exists(), ".uxlintrc.yml must be removed");
    assert!(!root.join("assets/desktop/conky.conf").exists(), "assets/desktop/conky.conf must be removed");
    for (rel, _, raw) in collect_crate_rs_sources(&root) {
        if rel.contains("/tests/") {
            continue;
        }
        assert!(
            !raw.contains("assets/web/") && !raw.contains("render_dash_html") && !raw.contains("HTML_"),
            "Legacy HTML/JS/CSS asset reference remains in {rel}"
        );
    }
}

#[test]
fn every_unsafe_block_has_safety_comment() {
    let root = repo_root();
    for (rel, _, raw) in collect_crate_rs_sources(&root) {
        if rel.contains("/tests/") {
            continue;
        }
        let prod = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
        let lines: Vec<&str> = prod.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.contains("unsafe {") || trimmed.contains("unsafe{") {
                let start = idx.saturating_sub(3);
                let has_comment = lines[start..=idx]
                    .iter()
                    .any(|prev| prev.contains("// SAFETY:") || prev.contains("//# SAFETY:"));
                assert!(
                    has_comment,
                    "Missing // SAFETY: invariant comment near {rel}:{}",
                    idx + 1
                );
            }
        }
    }
}
