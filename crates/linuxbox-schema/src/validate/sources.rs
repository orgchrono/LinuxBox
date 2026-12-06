use std::collections::HashSet;

use crate::config::{ImageSource, SourcesManifest};
use crate::remote::{parse_hex_or_dec_u32, RemoteSpec, KNOWN_LINUX_KEY_NAMES};
use crate::SchemaError;

fn is_valid_action_target(act: &str) -> bool {
    let trimmed = act.trim();
    trimmed == "noop"
        || trimmed.starts_with("power:")
        || trimmed.starts_with("mode:")
        || trimmed.starts_with("kodi:")
        || trimmed.starts_with("pcbox:")
        || trimmed.starts_with("led:")
}

/// Validates an IR remote definition, scancodes, Linux keycodes, and mode actions.
///
/// # Errors
/// Returns `SchemaError::Validation` on invalid id, protocol, scancode, or action.
pub fn validate_remote(remote: &RemoteSpec) -> Result<(), SchemaError> {
    if remote.id.trim().is_empty()
        || !remote
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(SchemaError::Validation(format!(
            "Invalid remote id '{}'",
            remote.id
        )));
    }
    if !matches!(
        remote.protocol.as_str(),
        "nec" | "rc-5" | "rc-6" | "sony" | "jvc" | "rc5" | "rc6"
    ) {
        return Err(SchemaError::Validation(format!(
            "Remote '{}' uses unsupported IR protocol '{}'",
            remote.id, remote.protocol
        )));
    }
    for (sc_str, key_name) in &remote.scancodes {
        if parse_hex_or_dec_u32(sc_str).is_none() {
            return Err(SchemaError::Validation(format!(
                "Remote '{}' has invalid scancode '{sc_str}'",
                remote.id
            )));
        }
        let known = KNOWN_LINUX_KEY_NAMES.contains(&key_name.as_str())
            || ((key_name.starts_with("KEY_") || key_name.starts_with("BTN_"))
                && key_name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'));
        if !known {
            return Err(SchemaError::Validation(format!(
                "Remote '{}' maps {sc_str} to unknown Linux keycode '{key_name}'",
                remote.id
            )));
        }
    }
    for (mode_name, map) in [
        ("linuxtv", &remote.actions.linuxtv),
        ("pcbox", &remote.actions.pcbox),
    ] {
        for (key, action) in map {
            if !key.starts_with("KEY_") && !key.starts_with("BTN_") {
                return Err(SchemaError::Validation(format!(
                    "Remote '{}' actions.{mode_name} key '{key}' must start with KEY_ or BTN_",
                    remote.id
                )));
            }
            if !is_valid_action_target(action) {
                return Err(SchemaError::Validation(format!(
                    "Remote '{}' actions.{mode_name}.{key} has invalid action '{action}'",
                    remote.id
                )));
            }
        }
    }
    Ok(())
}

fn validate_optional_http_url(field: &str, raw: &str) -> Result<(), SchemaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err(SchemaError::Validation(format!(
            "Invalid URL in sources.{field} '{raw}': must start with http:// or https://"
        )));
    }
    Ok(())
}

fn validate_required_http_url(field: &str, raw: &str) -> Result<(), SchemaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SchemaError::Validation(format!(
            "Missing required URL in sources.{field}"
        )));
    }
    validate_optional_http_url(field, trimmed)
}

fn validate_optional_sha256(field: &str, raw: &str) -> Result<(), SchemaError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    if trimmed.len() != 64 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(SchemaError::Validation(format!(
            "Invalid SHA-256 in sources.{field} '{raw}': expected 64 hex chars"
        )));
    }
    Ok(())
}

fn validate_image_source(name: &str, img: &ImageSource) -> Result<(), SchemaError> {
    for (sub, url) in [
        ("url", img.url.as_str()),
        ("page_url", img.page_url.as_str()),
        ("releases_url", img.releases_url.as_str()),
        ("releases_api_url", img.releases_api_url.as_str()),
        ("repo_url", img.repo_url.as_str()),
    ] {
        validate_optional_http_url(&format!("{name}.{sub}"), url)?;
    }
    validate_optional_sha256(&format!("{name}.sha256"), &img.sha256)?;
    Ok(())
}

/// Validates upstream URLs, SHA-256 hashes, and Kodi repository definitions in `sources.toml`.
///
/// # Errors
/// Returns `SchemaError::Validation` on invalid URLs, malformed checksums, or duplicate repo IDs.
pub fn validate_sources(sources: &SourcesManifest) -> Result<(), SchemaError> {
    for (field, url) in [
        ("rkbin.loader_url", sources.rkbin.loader_url.as_str()),
        ("rkbin.repo_url", sources.rkbin.repo_url.as_str()),
        ("rkbin.alt_loader_url", sources.rkbin.alt_loader_url.as_str()),
        ("rkbin.rkdeveloptool_url", sources.rkbin.rkdeveloptool_url.as_str()),
        ("nura.home_url", sources.nura.home_url.as_str()),
        ("nura.wiki_url", sources.nura.wiki_url.as_str()),
        ("nura.pmbootstrap_repo", sources.nura.pmbootstrap_repo.as_str()),
        ("nura.pmaports_repo", sources.nura.pmaports_repo.as_str()),
        ("nura.repo_mirror", sources.nura.repo_mirror.as_str()),
        ("nura.images_url", sources.nura.images_url.as_str()),
        ("rootfs.mirror", sources.rootfs.mirror.as_str()),
        ("rootfs.pmbootstrap_repo", sources.rootfs.pmbootstrap_repo.as_str()),
        ("rootfs.minirootfs_url", sources.rootfs.minirootfs_url.as_str()),
        ("kodi.widevine_modules_url", sources.kodi.widevine_modules_url.as_str()),
        ("kodi.widevine_base_url", sources.kodi.widevine_base_url.as_str()),
    ] {
        validate_optional_http_url(field, url)?;
    }

    for (field, sha) in [
        ("rkbin.loader_sha256", sources.rkbin.loader_sha256.as_str()),
        ("rootfs.minirootfs_sha256", sources.rootfs.minirootfs_sha256.as_str()),
    ] {
        validate_optional_sha256(field, sha)?;
    }

    validate_image_source("images.armbian", &sources.images.armbian)?;
    validate_image_source("images.libreelec", &sources.images.libreelec)?;
    if let Some(multitool) = &sources.images.multitool {
        validate_image_source("images.multitool", multitool)?;
    }

    let mut seen_repos = HashSet::new();
    for repo in &sources.kodi.repos {
        let id = repo.id.trim();
        if id.is_empty() {
            return Err(SchemaError::Validation(
                "sources.kodi.repos entry has empty id".into(),
            ));
        }
        if !seen_repos.insert(id) {
            return Err(SchemaError::Validation(format!(
                "Duplicate Kodi repo id '{id}' in sources.kodi.repos"
            )));
        }
        validate_required_http_url(&format!("kodi.repos[{id}].xml_url"), &repo.xml_url)?;
        validate_required_http_url(&format!("kodi.repos[{id}].datadir"), &repo.datadir)?;
        validate_optional_http_url(
            &format!("kodi.repos[{id}].zip_fallback_url"),
            &repo.zip_fallback_url,
        )?;
        validate_optional_http_url(&format!("kodi.repos[{id}].project_url"), &repo.project_url)?;
    }

    Ok(())
}
