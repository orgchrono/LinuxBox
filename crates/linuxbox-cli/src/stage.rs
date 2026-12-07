use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use linuxbox_schema::{load_toml, ProfileSpec};
use walkdir::WalkDir;

use crate::context::AppContext;
use crate::ssh::expand_tilde;

fn copy_file_ensure_dir(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(src, dst)
        .with_context(|| format!("Copy '{}' -> '{}'", src.display(), dst.display()))?;
    Ok(())
}

fn copy_dir_flat_files(src_dir: &Path, dst_dir: &Path) -> Result<()> {
    if !src_dir.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst_dir)?;
    for entry in WalkDir::new(src_dir).max_depth(1).min_depth(1) {
        let entry = entry?;
        if entry.file_type().is_file() {
            let name = entry.file_name();
            copy_file_ensure_dir(entry.path(), &dst_dir.join(name))?;
        }
    }
    Ok(())
}

fn render_static_assets(ctx: &AppContext, assets: &Path, rootfs: &Path) -> Result<()> {
    let user = &ctx.config.device.user;
    let user_home = rootfs.join("home").join(user);
    let root_home = rootfs.join("root");

    // 1. Target binaries, C helpers, and OpenRC init scripts
    copy_dir_flat_files(&assets.join("usr-local-bin"), &rootfs.join("usr/local/bin"))?;
    if let Some(daemon_bin) = crate::daemon_build::daemon_binary_path(&ctx.root, &ctx.board.arch)
        && daemon_bin.is_file()
    {
        copy_file_ensure_dir(&daemon_bin, &rootfs.join("usr/local/bin/linuxbox-daemon"))?;
    }
    copy_dir_flat_files(&assets.join("c"), &rootfs.join("usr/local/src/linuxbox"))?;
    copy_dir_flat_files(&assets.join("init.d"), &rootfs.join("etc/init.d"))?;

    // 2. Static /etc configuration files
    for (src, dst) in [
        ("etc/firefox/policies/policies.json", "etc/firefox/policies/policies.json"),
        ("etc/X11/Xwrapper.config", "etc/X11/Xwrapper.config"),
        ("etc/X11/00-keyboard.conf", "etc/X11/xorg.conf.d/00-keyboard.conf"),
        ("etc/X11/45-linuxbox-mouse.conf", "etc/X11/xorg.conf.d/45-linuxbox-mouse.conf"),
    ] {
        copy_file_ensure_dir(&assets.join(src), &rootfs.join(dst))?;
    }
    for (src, dst) in [
        ("etc/rc_keymaps", "etc/rc_keymaps"),
        ("etc/udev", "etc/udev/rules.d"),
        ("etc/NetworkManager", "etc/NetworkManager/conf.d"),
        ("etc/NetworkManager/system-connections", "etc/NetworkManager/system-connections"),
        ("etc/polkit-1/rules.d", "etc/polkit-1/rules.d"),
        ("etc/elogind/logind.conf.d", "etc/elogind/logind.conf.d"),
        ("etc/conf.d", "etc/conf.d"),
        ("etc/security/limits.d", "etc/security/limits.d"),
        ("etc/profile.d", "etc/profile.d"),
        ("etc/chrony", "etc/chrony"),
        ("etc/network", "etc/network"),
        ("etc/modules-load.d", "etc/modules-load.d"),
        ("etc/nftables.d", "etc/nftables.d"),
    ] {
        copy_dir_flat_files(&assets.join(src), &rootfs.join(dst))?;
    }

    // 3. Desktop configs and browser profiles
    let desk = assets.join("desktop");
    for home in [&user_home, &root_home] {
        copy_file_ensure_dir(&desk.join("xinitrc"), &home.join(".xinitrc"))?;
        copy_file_ensure_dir(&desk.join("profile"), &home.join(".profile"))?;
        copy_file_ensure_dir(&desk.join("tint2rc"), &home.join(".config/tint2/tint2rc"))?;
        copy_file_ensure_dir(&desk.join("e16-file.menu"), &home.join(".e16/menus/file.menu"))?;
        copy_dir_flat_files(&desk.join("e16-menus"), &home.join(".e16/menus"))?;
        copy_file_ensure_dir(&desk.join("mpv.conf"), &home.join(".config/mpv/mpv.conf"))?;
        copy_file_ensure_dir(&desk.join("volumeicon.conf"), &home.join(".config/volumeicon/volumeicon"))?;
        copy_file_ensure_dir(&desk.join("netsurf-choices"), &home.join(".config/netsurf/Choices"))?;
        copy_file_ensure_dir(&desk.join("dunstrc"), &home.join(".config/dunst/dunstrc"))?;
        copy_file_ensure_dir(&desk.join("rofi.rasi"), &home.join(".config/rofi/config.rasi"))?;
        copy_file_ensure_dir(&desk.join("conky.conf"), &home.join(".config/conky/conky.conf"))?;
        copy_file_ensure_dir(&desk.join("clipitrc"), &home.join(".config/clipit/clipitrc"))?;
    }
    copy_file_ensure_dir(
        &desk.join("xinitrc"),
        &rootfs.join("etc/linuxbox/xinitrc"),
    )?;
    copy_file_ensure_dir(
        &desk.join("gtk3-settings.ini"),
        &user_home.join(".config/gtk-3.0/settings.ini"),
    )?;
    copy_file_ensure_dir(
        &desk.join("pcmanfm-desktop.conf"),
        &user_home.join(".config/pcmanfm/default/desktop-items-0.conf"),
    )?;
    copy_file_ensure_dir(
        &desk.join("firefox-profiles.ini"),
        &user_home.join(".mozilla/firefox/profiles.ini"),
    )?;
    copy_file_ensure_dir(
        &desk.join("firefox-user.js"),
        &user_home.join(".mozilla/firefox/linuxbox.default/user.js"),
    )?;

    // 4. SVG icons and .desktop shortcuts
    fs::create_dir_all(rootfs.join("usr/share/backgrounds"))?;
    copy_dir_flat_files(&desk.join("icons"), &rootfs.join("usr/share/pixmaps"))?;
    copy_dir_flat_files(&desk.join("desktop-entries"), &user_home.join("Desktop"))?;
    copy_dir_flat_files(
        &desk.join("desktop-entries"),
        &rootfs.join("usr/share/applications"),
    )?;

    // 5. Optional SSH authorized_keys
    if !ctx.config.device.ssh_pubkey_path.trim().is_empty() {
        let pub_path = expand_tilde(&ctx.config.device.ssh_pubkey_path);
        if pub_path.is_file() {
            let pubkey = fs::read_to_string(&pub_path)?;
            for ak_dir in [user_home.join(".ssh"), root_home.join(".ssh")] {
                fs::create_dir_all(&ak_dir)?;
                fs::write(ak_dir.join("authorized_keys"), &pubkey)?;
            }
        }
    }
    Ok(())
}

fn render_ssot_artifacts(ctx: &AppContext, out_dir: &Path, rootfs: &Path) -> Result<()> {
    // 6. SSOT-rendered runtime configs and build plan
    let lb_etc = rootfs.join("etc/linuxbox");
    fs::create_dir_all(&lb_etc)?;
    fs::write(lb_etc.join("runtime.env"), ctx.plan.render_runtime_env())?;
    fs::write(lb_etc.join("leds.conf"), ctx.plan.render_leds_conf())?;
    fs::write(
        lb_etc.join("linuxbox-leds-overlay.dts"),
        ctx.plan.render_leds_dts_overlay(),
    )?;
    fs::write(lb_etc.join("ir-actions.json"), ctx.plan.render_ir_actions_json())?;
    fs::write(
        lb_etc.join("irq-policy.conf"),
        ctx.plan.render_irq_policy_conf(),
    )?;
    fs::write(
        lb_etc.join("default-mode"),
        format!("{}\n", ctx.plan.effective_default_mode()),
    )?;

    if let Some(rem) = &ctx.remote {
        if !rem.scancodes.is_empty() {
            let keymap_path = rootfs
                .join("etc/rc_keymaps")
                .join(ctx.plan.effective_keymap_filename());
            if let Some(parent) = keymap_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(keymap_path, rem.render_rc_keymap_toml())?;
        }
        let remote_json = serde_json::to_string_pretty(rem)? + "\n";
        fs::write(lb_etc.join("remote.json"), remote_json)?;
    }
    if let Some(ed) = &ctx.edition {
        let edition_json = serde_json::to_string_pretty(ed)? + "\n";
        fs::write(lb_etc.join("edition.json"), edition_json)?;
    }

    let mut profiles_catalog: BTreeMap<String, ProfileSpec> = BTreeMap::new();
    let profiles_dir = ctx.root.join("profiles");
    if profiles_dir.is_dir() {
        for entry in WalkDir::new(&profiles_dir)
            .max_depth(1)
            .min_depth(1)
            .sort_by_file_name()
        {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type().is_file()
                && path.extension().and_then(|e| e.to_str()) == Some("toml")
            {
                let spec: ProfileSpec = load_toml(path).with_context(|| {
                    format!("Failed to load profile catalog entry '{}'", path.display())
                })?;
                profiles_catalog.insert(spec.id.clone(), spec);
            }
        }
    }
    let catalog_json = serde_json::to_string_pretty(&profiles_catalog)? + "\n";
    fs::write(lb_etc.join("profiles.json"), catalog_json)?;
    let sources_json = serde_json::to_string_pretty(&ctx.sources)? + "\n";
    fs::write(lb_etc.join("sources.json"), sources_json)?;
    fs::write(
        lb_etc.join("constants.json"),
        linuxbox_schema::DEFAULTS.to_constants_json()?,
    )?;
    fs::write(
        lb_etc.join("i18n.json"),
        linuxbox_i18n::export_i18n_json(&linuxbox_schema::DEFAULTS.defaults.lang)?,
    )?;

    fs::create_dir_all(rootfs.join("etc/modprobe.d"))?;
    fs::write(
        rootfs.join("etc/modprobe.d/linuxbox.conf"),
        ctx.plan.render_modprobe_blacklist(),
    )?;
    fs::create_dir_all(rootfs.join("etc/modules-load.d"))?;
    fs::write(
        rootfs.join("etc/modules-load.d/linuxbox.conf"),
        ctx.plan.render_modules_load(),
    )?;
    fs::write(rootfs.join("etc/sysctl.conf"), ctx.plan.render_sysctl_conf())?;
    fs::write(rootfs.join("etc/asound.conf"), ctx.plan.render_asound_conf())?;
    fs::write(
        rootfs.join("etc/hostname"),
        format!("{}\n", ctx.config.device.hostname),
    )?;
    fs::write(
        rootfs.join("etc/locale.conf"),
        format!("LANG={}\n", ctx.config.desktop.locale),
    )?;
    fs::write(
        rootfs.join("etc/vconsole.conf"),
        format!("KEYMAP=\"{}\"\n", ctx.config.desktop.keymap_console),
    )?;

    let plan_json = ctx.plan.to_build_plan_json()?;
    fs::write(out_dir.join("build-plan.json"), plan_json + "\n")?;
    fs::write(
        out_dir.join("extlinux.conf.sample"),
        ctx.plan.render_extlinux_conf("${ROOT_UUID}", None),
    )?;
    Ok(())
}

/// Renders all static target assets and SSOT-generated configs into `out_dir`.
///
/// # Errors
/// Returns an error if copying assets, generating i18n/JSON catalogs, or writing staging files fails.
pub fn render_to_dir(ctx: &AppContext, out_dir: &Path) -> Result<()> {
    let assets = ctx.root.join("assets");
    let rootfs = out_dir.join("rootfs");
    if out_dir.exists() {
        fs::remove_dir_all(out_dir)?;
    }
    fs::create_dir_all(&rootfs)?;
    render_static_assets(ctx, &assets, &rootfs)?;
    render_ssot_artifacts(ctx, out_dir, &rootfs)
}
