use std::env;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use anyhow::{bail, Context, Result};
use linuxbox_schema::DeviceConfig;

#[must_use]
pub fn resolve_ssh_target<'a>(host_opt: Option<&'a str>, cfg: &'a DeviceConfig, state_ip: &'a str) -> String {
    if let Some(h) = host_opt
        && !h.trim().is_empty()
    {
        return h.trim().to_string();
    }
    if !state_ip.trim().is_empty() {
        return state_ip.trim().to_string();
    }
    if !cfg.hostname.trim().is_empty() {
        return cfg.hostname.trim().to_string();
    }
    cfg.usb_gadget_ip.clone()
}

#[must_use]
pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\"))
        && let Ok(home) = env::var("USERPROFILE").or_else(|_| env::var("HOME"))
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(trimmed)
}

/// Returns a root-scoped `DeviceConfig` when key-based SSH authentication is active
/// (empty `ssh_password`), so privileged operations connect via `PermitRootLogin prohibit-password`
/// instead of piping an empty password to `sudo -S`.
#[must_use]
pub fn privileged_device_cfg(cfg: &DeviceConfig) -> DeviceConfig {
    let mut next = cfg.clone();
    if next.user != "root" && next.ssh_password.is_empty() {
        next.user = "root".to_string();
    }
    next
}

fn base_ssh_command(host: &str, cfg: &DeviceConfig, interactive: bool) -> Command {
    let mut cmd = Command::new("ssh");
    cmd.arg("-p")
        .arg(cfg.ssh_port.to_string())
        .arg("-o")
        .arg("StrictHostKeyChecking=no")
        .arg("-o")
        .arg(if cfg!(windows) {
            "UserKnownHostsFile=NUL"
        } else {
            "UserKnownHostsFile=/dev/null"
        })
        .arg("-o")
        .arg("ConnectTimeout=6")
        .arg("-o")
        .arg("ConnectionAttempts=1")
        .arg("-o")
        .arg("LogLevel=ERROR");

    if !cfg.ssh_pubkey_path.trim().is_empty() {
        let key_path = expand_tilde(&cfg.ssh_pubkey_path);
        let priv_path = if key_path.extension().and_then(|e| e.to_str()) == Some("pub") {
            key_path.with_extension("")
        } else {
            key_path
        };
        if priv_path.is_file() {
            cmd.arg("-i").arg(priv_path);
        }
    }

    if !cfg.ssh_password.is_empty() {
        if let Ok(exe) = env::current_exe() {
            cmd.env("SSH_ASKPASS", exe)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env("DISPLAY", "none:0")
                .env("LINUXBOX_ASKPASS_ACTIVE", "1")
                .env("LINUXBOX_ASKPASS_SECRET", &cfg.ssh_password);
        }
    } else if !interactive {
        cmd.arg("-o").arg("BatchMode=yes");
    }

    cmd.arg(format!("{}@{}", cfg.user, host));
    cmd
}

/// Runs a non-interactive SSH command on `host` and collects stdout/stderr.
///
/// # Errors
/// Returns an error if spawning `ssh` fails.
pub fn run_ssh_command(host: &str, cfg: &DeviceConfig, remote_cmd: &str) -> Result<Output> {
    let mut cmd = base_ssh_command(host, cfg, false);
    cmd.arg(remote_cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.output()
        .with_context(|| format!("Failed to invoke ssh for {}@{host}", cfg.user))
}

fn spawn_piped_ssh(
    host: &str,
    cfg: &DeviceConfig,
    remote_cmd: &str,
    op: &str,
) -> Result<std::process::Child> {
    let mut cmd = base_ssh_command(host, cfg, false);
    cmd.arg(remote_cmd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.spawn()
        .with_context(|| format!("Failed to {op} to {}@{host}", cfg.user))
}

/// Spawns a persistent SSH child with piped stdin/stdout/stderr for JSON-line RPC.
///
/// # Errors
/// Returns an error if spawning the SSH child process fails.
pub fn spawn_ssh_stdio(host: &str, cfg: &DeviceConfig, remote_cmd: &str) -> Result<std::process::Child> {
    spawn_piped_ssh(host, cfg, remote_cmd, "spawn persistent ssh session")
}

/// Streams raw `payload` bytes over SSH stdin to `remote_cmd` and waits for completion.
///
/// # Errors
/// Returns an error if spawning SSH, writing stdin, or waiting for output fails.
pub fn stream_bytes_ssh(
    host: &str,
    cfg: &DeviceConfig,
    payload: &[u8],
    remote_cmd: &str,
) -> Result<Output> {
    let mut child = spawn_piped_ssh(host, cfg, remote_cmd, "spawn ssh upload")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(payload)?;
    }
    let output = child.wait_with_output()?;
    Ok(output)
}

/// Launches an interactive TTY SSH session (or remote command with `-t`).
///
/// # Errors
/// Returns an error if starting SSH fails or the session exits with a non-zero status.
pub fn run_interactive_ssh(host: &str, cfg: &DeviceConfig, remote_cmd: Option<&str>) -> Result<()> {
    let mut cmd = base_ssh_command(host, cfg, true);
    if let Some(rc) = remote_cmd {
        cmd.arg("-t").arg(rc);
    }
    let status = cmd
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .with_context(|| format!("Failed to start interactive ssh to {}@{host}", cfg.user))?;
    if !status.success() {
        bail!("SSH exited with status {status}");
    }
    Ok(())
}

/// Runs a multi-line Python script on the remote host via `sh -s` stdin so
/// Windows OpenSSH argv quoting cannot mangle quotes or shell pipelines.
///
/// # Errors
/// Returns an error if streaming the script over SSH fails.
pub fn run_remote_python(
    host: &str,
    cfg: &DeviceConfig,
    py_script: &str,
    privileged: bool,
) -> Result<Output> {
    let eff_cfg = if privileged {
        privileged_device_cfg(cfg)
    } else {
        cfg.clone()
    };
    let sh_script = if !privileged || eff_cfg.user == "root" {
        format!("python3 - << 'EOF_LINUXBOX_PY'\n{py_script}\nEOF_LINUXBOX_PY\n")
    } else {
        let pw = eff_cfg.ssh_password.replace('\'', "'\\''");
        format!(
            "TMP_PY=$(mktemp /tmp/linuxbox_py.XXXXXX.py)\n\
             trap 'rm -f \"$TMP_PY\"' EXIT\n\
             cat << 'EOF_LINUXBOX_PY' > \"$TMP_PY\"\n\
             {py_script}\n\
             EOF_LINUXBOX_PY\n\
             chmod 600 \"$TMP_PY\"\n\
             if sudo -n true 2>/dev/null; then\n\
                 sudo -n python3 \"$TMP_PY\"\n\
             else\n\
                 printf '%s\\n' '{pw}' | sudo -S python3 \"$TMP_PY\"\n\
             fi\n"
        )
    };
    stream_bytes_ssh(host, &eff_cfg, sh_script.as_bytes(), "sh -s")
}

/// Runs a shell command as root on the remote target, using key-based root SSH or `sudo -S`.
///
/// # Errors
/// Returns an error if spawning or waiting for the SSH process fails.
pub fn run_privileged_ssh(host: &str, cfg: &DeviceConfig, inner: &str) -> Result<Output> {
    let eff_cfg = privileged_device_cfg(cfg);
    let cmd = if eff_cfg.user == "root" {
        inner.to_string()
    } else {
        let pw = eff_cfg.ssh_password.replace('\'', "'\\''");
        format!(
            "printf '%s\\n' '{pw}' | sudo -S sh -c '{}'",
            inner.replace('\'', "'\\''")
        )
    };
    run_ssh_command(host, &eff_cfg, &cmd)
}
