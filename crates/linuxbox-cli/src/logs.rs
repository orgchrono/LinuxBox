use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use chrono::Local;

use crate::context::AppContext;
use crate::discover::discover_box_with_options;
use crate::ssh::{resolve_ssh_target, run_ssh_command};

/// Captures runtime diagnostic logs (`dmesg`, `OpenRC`, DRM, browser, LED status) over SSH.
///
/// # Errors
/// Returns an error if SSH execution or writing the diagnostic log file fails.
pub fn capture_logs_with_options(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    out_dir_opt: Option<&Path>,
    quiet: bool,
) -> Result<(PathBuf, Vec<String>)> {
    let mut logs = Vec::new();
    let target_ip = match host_opt {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => {
            let (found, disc_logs) = discover_box_with_options(ctx, None, quiet)?;
            logs.extend(disc_logs);
            found.unwrap_or_else(|| {
                resolve_ssh_target(None, &ctx.config.device, &ctx.state.last_discovered_ip)
            })
        }
    };

    let diag_inner = r#"
echo "=== LINUXBOX DIAGNOSTIC ($(date)) ==="
uname -a
cat /proc/cmdline 2>/dev/null || true
printf "Model: "; tr -d '\0' < /sys/firmware/devicetree/base/model 2>/dev/null || echo N/A
echo "=== DF ==="
df -h / /boot 2>/dev/null || true
echo "=== OPENRC ==="
rc-status --all 2>/dev/null || true
echo "=== DRM / HDMI ==="
ls -la /sys/class/drm /dev/fb* /sys/class/leds 2>/dev/null || true
head -n 5 /sys/class/drm/card*-HDMI-A-*/status /sys/class/drm/card*-HDMI-A-*/modes 2>/dev/null || true
echo "=== BROWSER LOG (/tmp/linuxbox-browser.log) ==="
cat /tmp/linuxbox-browser.log 2>/dev/null || cat /tmp/btv-browser.log 2>/dev/null || echo "(vazio)"
echo "=== RUNTIME ENV & LEDS ==="
cat /etc/linuxbox/runtime.env 2>/dev/null || cat /etc/btv/runtime.env 2>/dev/null || true
if [ -x /usr/local/bin/linuxbox-daemon ]; then /usr/local/bin/linuxbox-daemon led-ctl --status; else /usr/bin/python3 /usr/local/bin/led-ctl --status; fi 2>/dev/null || true
echo "=== DMESG ERRORS ==="
dmesg 2>/dev/null | grep -iE "error|warn|fail|oops|panic|vop|hdmi|drm|zram|gpio" || true
echo "=== DMESG FULL ==="
dmesg 2>/dev/null || true
"#;

    let remote_cmd = if ctx.config.device.user == "root" {
        diag_inner.to_string()
    } else {
        let pw = ctx.config.device.ssh_password.replace('\'', "'\\''");
        format!("printf '%s\\n' '{pw}' | sudo -S sh -c '{}'", diag_inner.replace('\'', "'\\''"))
    };

    let msg_collecting = linuxbox_i18n::tf(
        linuxbox_i18n::MsgKey::CliLogsCollecting,
        &[("user", &ctx.config.device.user), ("host", &target_ip)],
    );
    if !quiet {
        println!("{msg_collecting}");
    }
    logs.push(msg_collecting);

    let out = run_ssh_command(&target_ip, &ctx.config.device, &remote_cmd)?;
    if out.stdout.is_empty() && !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("Failed to capture logs from {target_ip}: {err}");
    }

    let out_dir = out_dir_opt.map_or_else(|| ctx.logs_dir(), PathBuf::from);
    fs::create_dir_all(&out_dir)?;
    let ts = Local::now().format("%Y%m%d_%H%M%S");
    let out_file = out_dir.join(format!("box_diag_{ts}.log"));
    fs::write(&out_file, &out.stdout)?;
    let msg_saved = linuxbox_i18n::tf(
        linuxbox_i18n::MsgKey::CliLogsSaved,
        &[("path", &out_file.display().to_string())],
    );
    if !quiet {
        println!("{msg_saved}");
    }
    logs.push(msg_saved);
    Ok((out_file, logs))
}

/// Captures device diagnostic logs into the default `.linuxbox/logs` directory or `out_dir_opt`.
///
/// # Errors
/// Returns an error if remote capture or local file persistence fails.
pub fn capture_logs(
    ctx: &mut AppContext,
    host_opt: Option<&str>,
    out_dir_opt: Option<&Path>,
) -> Result<PathBuf> {
    capture_logs_with_options(ctx, host_opt, out_dir_opt, false).map(|(p, _)| p)
}
