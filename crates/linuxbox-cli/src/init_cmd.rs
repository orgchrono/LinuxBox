use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use linuxbox_i18n::{tf, MsgKey};
use linuxbox_schema::{
    load_board, load_edition, load_profiles, load_remote, validate_all, validate_edition,
    validate_remote, AudioOutput, LedBehaviorPreset, UserConfig, DEFAULTS,
};

#[derive(Debug, Clone)]
pub struct InitOptions {
    pub edition: String,
    pub board: String,
    pub remote: Option<String>,
    pub profiles: Vec<String>,
    pub user: String,
    pub hostname: String,
    pub ssh_pubkey: Option<String>,
    pub ssh_password: Option<String>,
    pub led_preset: String,
    pub out: PathBuf,
    pub force: bool,
}

impl Default for InitOptions {
    fn default() -> Self {
        Self {
            edition: DEFAULTS.defaults.edition.clone(),
            board: DEFAULTS.defaults.board.clone(),
            remote: None,
            profiles: DEFAULTS.defaults.profiles.clone(),
            user: DEFAULTS.defaults.user.clone(),
            hostname: DEFAULTS.defaults.hostname.clone(),
            ssh_pubkey: None,
            ssh_password: None,
            led_preset: LedBehaviorPreset::Standard.as_str().to_string(),
            out: PathBuf::from(&DEFAULTS.paths.config_filename),
            force: false,
        }
    }
}

fn ssh_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(|h| PathBuf::from(h).join(".ssh"))
}

#[must_use]
pub fn detect_default_ssh_pubkey() -> Option<String> {
    let ssh_dir = ssh_home_dir()?;
    for rel in ["linuxbox_ed25519.pub", "id_ed25519.pub", "id_rsa.pub"] {
        if ssh_dir.join(rel).is_file() {
            return Some(format!("~/.ssh/{rel}"));
        }
    }
    None
}

fn generate_default_ed25519_pubkey() -> Option<String> {
    let ssh_dir = ssh_home_dir()?;
    let priv_path = ssh_dir.join("linuxbox_ed25519");
    let pub_path = ssh_dir.join("linuxbox_ed25519.pub");
    if pub_path.is_file() {
        return Some("~/.ssh/linuxbox_ed25519.pub".to_string());
    }
    if fs::create_dir_all(&ssh_dir).is_err() {
        return None;
    }
    let status = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "linuxbox"])
        .arg("-f")
        .arg(&priv_path)
        .status()
        .ok()?;
    if status.success() && pub_path.is_file() {
        Some("~/.ssh/linuxbox_ed25519.pub".to_string())
    } else {
        None
    }
}

fn toml_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn render_init_toml(opts: &InitOptions, pubkey_path: &str, password: &str) -> String {
    let profiles_arr = opts
        .profiles
        .iter()
        .map(|p| format!("\"{}\"", toml_escape(p.trim())))
        .collect::<Vec<_>>()
        .join(", ");
    let remote_line = opts
        .remote
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_default(|r| format!("remote = \"{}\"\n", toml_escape(r)));

    format!(
        "# ==============================================================================\n\
# LinuxBox — Generated via 'linuxbox init'\n\
# ==============================================================================\n\
\n\
edition = \"{edition}\"\n\
board = \"{board}\"\n\
{remote_line}profiles = [{profiles_arr}]\n\
\n\
[device]\n\
hostname = \"{hostname}\"\n\
mdns_hostname = \"{hostname}.local\"\n\
user = \"{user}\"\n\
ssh_port = {ssh_port}\n\
ssh_password = \"{password}\"\n\
ssh_pubkey_path = \"{pubkey}\"\n\
usb_gadget_ip = \"{usb_ip}\"\n\
\n\
[leds]\n\
preset = \"{preset}\"\n\
power_mode = \"green_pure\"\n\
net_mode = \"activity\"\n\
intensity_pct = {intensity_pct}\n\
effect = \"solid\"\n\
effect_speed = \"normal\"\n\
\n\
[power]\n\
button_action = \"standby_3tap_poweroff\"\n\
triple_tap_window_ms = {triple_tap_window_ms}\n\
\n\
[desktop]\n\
theme = \"{theme}\"\n\
browser = \"{browser}\"\n\
xorg_driver = \"fbdev\"\n\
audio_output = \"{audio_output}\"\n\
web_hub_port = {web_hub_port}\n\
keymap_console = \"{keymap_console}\"\n\
keymap_x11 = \"{keymap_x11}\"\n\
locale = \"{locale}\"\n\
\n\
[memory]\n\
zram_mb = {zram_mb}\n\
zram_algo = \"{zram_algo}\"\n\
swappiness = {swappiness}\n",
        edition = toml_escape(&opts.edition),
        board = toml_escape(&opts.board),
        remote_line = remote_line,
        profiles_arr = profiles_arr,
        hostname = toml_escape(&opts.hostname),
        user = toml_escape(&opts.user),
        ssh_port = DEFAULTS.network.ssh_port,
        password = toml_escape(password),
        pubkey = toml_escape(pubkey_path),
        usb_ip = toml_escape(&DEFAULTS.defaults.usb_gadget_ip),
        preset = toml_escape(&opts.led_preset),
        intensity_pct = DEFAULTS.leds.intensity_default_pct,
        triple_tap_window_ms = DEFAULTS.ir.triple_tap_window_ms,
        theme = toml_escape(&DEFAULTS.defaults.theme),
        browser = toml_escape(&DEFAULTS.defaults.browser),
        audio_output = AudioOutput::Hdmi.as_str(),
        web_hub_port = DEFAULTS.network.web_hub_port,
        keymap_console = toml_escape(&DEFAULTS.defaults.keymap_console),
        keymap_x11 = toml_escape(&DEFAULTS.defaults.keymap_x11),
        locale = toml_escape(&DEFAULTS.defaults.locale),
        zram_mb = DEFAULTS.hardware.zram_mb,
        zram_algo = toml_escape(&DEFAULTS.hardware.zram_algo),
        swappiness = DEFAULTS.hardware.swappiness,
    )
}

/// Generates a validated `linuxbox.toml` config file in the workspace.
///
/// # Errors
/// Returns an error if the target config already exists (without `--force`) or SSOT validation fails.
pub fn run_init(root: &Path, opts: &InitOptions) -> Result<PathBuf> {
    let out_path = if opts.out.is_absolute() {
        opts.out.clone()
    } else {
        root.join(&opts.out)
    };

    if out_path.exists() && !opts.force {
        bail!(
            "{}",
            tf(
                linuxbox_i18n::MsgKey::ErrorsInitFileExists,
                &[("path", &out_path.display().to_string())],
            )
        );
    }

    let board = load_board(&root.join("boards"), &opts.board)
        .with_context(|| format!("Invalid board '{}'", opts.board))?;
    let profiles = load_profiles(&root.join("profiles"), &opts.profiles)
        .with_context(|| format!("Invalid profiles: {}", opts.profiles.join(", ")))?;
    if root.join("editions").is_dir() {
        let ed = load_edition(&root.join("editions"), &opts.edition)
            .with_context(|| format!("Invalid edition '{}'", opts.edition))?;
        validate_edition(&ed)
            .with_context(|| format!("Edition '{}' failed SSOT validation", opts.edition))?;
    }
    let remote_id = opts
        .remote
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or(board.ir.remote.as_deref())
        .unwrap_or(DEFAULTS.defaults.remote.as_str());
    if root.join("remotes").is_dir() && !remote_id.is_empty() {
        let rem = load_remote(&root.join("remotes"), remote_id)
            .with_context(|| format!("Invalid IR remote '{remote_id}'"))?;
        validate_remote(&rem)
            .with_context(|| format!("IR remote '{remote_id}' failed SSOT validation"))?;
    }

    let pubkey_path = match &opts.ssh_pubkey {
        Some(p) => p.trim().to_string(),
        None => detect_default_ssh_pubkey()
            .or_else(generate_default_ed25519_pubkey)
            .unwrap_or_default(),
    };
    let password = match &opts.ssh_password {
        Some(pw) => pw.clone(),
        None => DEFAULTS.network.ssh_default_password.clone(),
    };

    let rendered = render_init_toml(opts, &pubkey_path, &password);
    let parsed: UserConfig = toml::from_str(&rendered)
        .context("Generated configuration is not valid UserConfig TOML")?;
    validate_all(&parsed, &board, &profiles)
        .context("Generated configuration failed SSOT validation")?;

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(&out_path, rendered.as_bytes())
        .with_context(|| format!("Failed to write '{}'", out_path.display()))?;

    let profiles_joined = opts.profiles.join(", ");
    println!(
        "{}",
        tf(
            MsgKey::CliInitCreated,
            &[
                ("path", &out_path.display().to_string()),
                ("edition", &opts.edition),
                ("board", &board.id),
                ("remote", remote_id),
                ("profiles", &profiles_joined),
            ],
        )
    );
    Ok(out_path)
}
