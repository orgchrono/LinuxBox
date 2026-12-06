use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};

/// Map a board architecture identifier from SSOT (`board.arch`) to a Rust static musl target triple.
#[must_use]
pub fn musl_target_for_arch(arch: &str) -> Option<&'static str> {
    match arch.trim().to_ascii_lowercase().as_str() {
        "armv7" | "armv7l" | "armhf" | "arm" => Some("armv7-unknown-linux-musleabihf"),
        "aarch64" | "arm64" => Some("aarch64-unknown-linux-musl"),
        "x86_64" | "amd64" => Some("x86_64-unknown-linux-musl"),
        "riscv64" | "riscv64gc" => Some("riscv64gc-unknown-linux-musl"),
        _ => None,
    }
}

/// Return the expected compiled `linuxbox-daemon` binary path for the given repo root and board arch.
#[must_use]
pub fn daemon_binary_path(root: &Path, arch: &str) -> Option<PathBuf> {
    let triple = musl_target_for_arch(arch)?;
    Some(
        root.join("target")
            .join(triple)
            .join("release-target")
            .join("linuxbox-daemon"),
    )
}

fn resolve_rust_tool(env_override: Option<&str>, base_name: &str) -> OsString {
    if let Some(key) = env_override
        && let Some(val) = std::env::var_os(key)
        && !val.is_empty()
    {
        return val;
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(h) = home {
        let exe_name = if cfg!(windows) {
            format!("{base_name}.exe")
        } else {
            base_name.to_string()
        };
        let candidate = PathBuf::from(h).join(".cargo").join("bin").join(exe_name);
        if candidate.is_file() {
            return candidate.into_os_string();
        }
    }
    OsString::from(base_name)
}

/// Cross-compiles the static musl `linuxbox-daemon` multi-call binary directly on Windows or Linux.
///
/// # Errors
/// Returns an error if `arch` is unsupported, `rustup target add` fails, or `cargo build` fails.
pub fn build_daemon_for_arch(root: &Path, arch: &str) -> Result<PathBuf> {
    let Some(triple) = musl_target_for_arch(arch) else {
        bail!("Unsupported target architecture '{arch}' for static linuxbox-daemon build");
    };
    let Some(bin_path) = daemon_binary_path(root, arch) else {
        bail!("Cannot compute binary output path for arch '{arch}'");
    };

    let rustup = resolve_rust_tool(None, "rustup");
    let cargo = resolve_rust_tool(Some("CARGO"), "cargo");

    let list_out = Command::new(&rustup)
        .args(["target", "list", "--installed"])
        .current_dir(root)
        .output()
        .with_context(|| {
            format!(
                "Executing '{}' to inspect installed Rust targets for {triple}",
                Path::new(&rustup).display()
            )
        })?;
    if !list_out.status.success() {
        bail!(
            "rustup target list failed ({}): {}",
            list_out.status,
            String::from_utf8_lossy(&list_out.stderr).trim()
        );
    }

    let installed = String::from_utf8_lossy(&list_out.stdout);
    if !installed.lines().any(|ln| ln.trim() == triple) {
        let add_out = Command::new(&rustup)
            .args(["target", "add", triple])
            .current_dir(root)
            .output()
            .with_context(|| format!("Executing rustup target add {triple}"))?;
        if !add_out.status.success() {
            bail!(
                "rustup target add {triple} failed ({}): {}",
                add_out.status,
                String::from_utf8_lossy(&add_out.stderr).trim()
            );
        }
    }

    let build_out = Command::new(&cargo)
        .args([
            "build",
            "-p",
            "linuxbox-daemon",
            "--profile",
            "release-target",
            "--target",
            triple,
        ])
        .current_dir(root)
        .output()
        .with_context(|| {
            format!(
                "Executing '{}' to cross-compile linuxbox-daemon ({triple})",
                Path::new(&cargo).display()
            )
        })?;
    if !build_out.status.success() {
        let stdout = String::from_utf8_lossy(&build_out.stdout);
        let stderr = String::from_utf8_lossy(&build_out.stderr);
        bail!(
            "cargo build linuxbox-daemon ({triple}) failed ({}):\n{}\n{}",
            build_out.status,
            stdout.trim(),
            stderr.trim()
        );
    }

    let meta = fs::metadata(&bin_path).with_context(|| {
        format!(
            "Built linuxbox-daemon binary missing at '{}'",
            bin_path.display()
        )
    })?;
    if meta.len() == 0 {
        bail!(
            "Built linuxbox-daemon binary is empty at '{}'",
            bin_path.display()
        );
    }
    Ok(bin_path)
}
