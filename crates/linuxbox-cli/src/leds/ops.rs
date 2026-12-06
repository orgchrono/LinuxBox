use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Result};

use crate::context::AppContext;
use crate::discover::pick_target_host;
use crate::ssh::{run_privileged_ssh, run_ssh_command, stream_bytes_ssh};

pub(crate) fn sync_led_script_and_conf(ctx: &AppContext, host: &str) -> Result<()> {
    let paths = &linuxbox_schema::DEFAULTS.paths;
    let led_bin = paths.led_ctl_bin.as_str();
    let leds_conf_path = paths.leds_conf.as_str();
    let etc_dir = paths.etc_dir.as_str();
    let script = fs::read(ctx.root.join("assets/usr-local-bin/led-ctl"))?;
    let leds_conf = ctx.plan.render_leds_conf();
    let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");

    let push_script = if ctx.config.device.user == "root" {
        format!(
            "mkdir -p /usr/local/bin {etc_dir} && cat > {led_bin} && chown root:root {led_bin} && chmod 755 {led_bin}"
        )
    } else {
        format!(
            "cat > /tmp/led-ctl.new && printf '%s\\n' '{pw}' | sudo -S sh -c 'mkdir -p /usr/local/bin {etc_dir} && mv -f /tmp/led-ctl.new {led_bin} && chown root:root {led_bin} && chmod 755 {led_bin}'"
        )
    };
    let out1 = stream_bytes_ssh(host, &ctx.config.device, &script, &push_script)?;
    if !out1.status.success() {
        bail!(
            "Failed to upload led-ctl: {}",
            String::from_utf8_lossy(&out1.stderr)
        );
    }

    let push_conf = if ctx.config.device.user == "root" {
        format!(
            "cat > {leds_conf_path} && chown root:root {leds_conf_path} && chmod 644 {leds_conf_path}"
        )
    } else {
        format!(
            "cat > /tmp/leds.conf.new && printf '%s\\n' '{pw}' | sudo -S sh -c 'mv -f /tmp/leds.conf.new {leds_conf_path} && chown root:root {leds_conf_path} && chmod 644 {leds_conf_path}'"
        )
    };
    let out2 = stream_bytes_ssh(host, &ctx.config.device, leds_conf.as_bytes(), &push_conf)?;
    if !out2.status.success() {
        bail!(
            "Failed to upload leds.conf: {}",
            String::from_utf8_lossy(&out2.stderr)
        );
    }
    Ok(())
}

pub(crate) fn native_led_cmd(args: &str) -> String {
    format!("{} led-ctl {args}", linuxbox_schema::DEFAULTS.paths.daemon_bin)
}

pub(crate) fn run_synced_privileged_led_cmd(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    args: &str,
    err_prefix: &str,
    quiet: bool,
    captured: &mut String,
) -> Result<()> {
    let ip = pick_target_host(ctx, host_opt, quiet)?;
    sync_led_script_and_conf(ctx, &ip)?;
    let inner = native_led_cmd(args);
    let out = run_privileged_ssh(&ip, &ctx.config.device, &inner)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    captured.push_str(&stdout);
    if !quiet {
        print!("{stdout}");
    }
    if !out.status.success() {
        bail!("{err_prefix}: {}", String::from_utf8_lossy(&out.stderr));
    }
    Ok(())
}

pub(crate) fn run_led_ssh_query(
    ctx: &AppContext,
    host: &str,
    args: &str,
    quiet: bool,
    captured: &mut String,
    fail_prefix: Option<&str>,
) -> Result<()> {
    let cmd = native_led_cmd(args);
    let out = run_ssh_command(host, &ctx.config.device, &cmd)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    captured.push_str(&stdout);
    if !quiet {
        print!("{stdout}");
    }
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        if let Some(prefix) = fail_prefix {
            bail!("{prefix}: {stderr}");
        }
        if !stderr.trim().is_empty() {
            let _ = writeln!(captured, "{stderr}");
            if !quiet {
                eprintln!("{stderr}");
            }
        }
    }
    Ok(())
}

pub(crate) fn run_led_status(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    quiet: bool,
    captured: &mut String,
) -> Result<()> {
    let ip = pick_target_host(ctx, host_opt, quiet)?;
    run_led_ssh_query(ctx, &ip, "--status", quiet, captured, None)
}

pub(crate) fn run_gen_dts(
    ctx: &AppContext,
    out: Option<PathBuf>,
    quiet: bool,
    captured: &mut String,
) -> Result<()> {
    let out_dts =
        out.unwrap_or_else(|| ctx.root.join(".linuxbox").join("linuxbox-leds-overlay.dts"));
    if let Some(parent) = out_dts.parent() {
        fs::create_dir_all(parent)?;
    }
    let dts = ctx.plan.render_leds_dts_overlay();
    fs::write(&out_dts, dts)?;
    let _ = writeln!(
        captured,
        "[leds] Generated DTS overlay at '{}'",
        out_dts.display()
    );

    let dtbo_path = Path::new(&out_dts).with_extension("dtbo");
    if let Ok(res) = Command::new("dtc")
        .args(["-@", "-I", "dts", "-O", "dtb", "-o"])
        .arg(&dtbo_path)
        .arg(&out_dts)
        .output()
        && res.status.success()
    {
        let _ = writeln!(captured, "[leds] Compiled DTB overlay to '{}'", dtbo_path.display());
    }
    if !quiet {
        print!("{captured}");
    }
    Ok(())
}
