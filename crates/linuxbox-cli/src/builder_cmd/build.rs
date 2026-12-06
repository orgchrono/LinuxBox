use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

use crate::context::AppContext;
use crate::stage::render_to_dir;

use super::flash::{command_exists, detect_wsl_linux_distro, sh_quote, to_wsl_path, wsl_bash_command};
use super::sources::{compute_sha256, resolve_image_source, verify_sha256_if_configured};
use super::{BuildOptions, BuildTarget, RunnerKind};

struct BuildArgsSpec<'a> {
    plan_arg: String,
    stage_arg: String,
    target: &'a str,
    base_arg: String,
    out_arg: &'a str,
    rootfs_mirror: &'a str,
    rootfs_branch: &'a str,
    mini_url: &'a str,
    mini_sha: &'a str,
    rootfs_cache: Option<String>,
    uboot_fdt: bool,
    compress: bool,
}

impl BuildArgsSpec<'_> {
    fn to_argv(&self) -> Vec<String> {
        let mut argv = vec![
            "--plan".into(),
            self.plan_arg.clone(),
            "--stage".into(),
            self.stage_arg.clone(),
            "--target".into(),
            self.target.to_string(),
            "--base-image".into(),
            self.base_arg.clone(),
            "--out".into(),
            self.out_arg.to_string(),
            "--rootfs-mirror".into(),
            self.rootfs_mirror.to_string(),
            "--rootfs-branch".into(),
            self.rootfs_branch.to_string(),
        ];
        if !self.mini_url.is_empty() {
            argv.push("--minirootfs-url".into());
            argv.push(self.mini_url.to_string());
        }
        if !self.mini_sha.is_empty() {
            argv.push("--minirootfs-sha256".into());
            argv.push(self.mini_sha.to_string());
        }
        if let Some(ref rc) = self.rootfs_cache {
            argv.push("--rootfs-cache".into());
            argv.push(rc.clone());
        }
        if self.uboot_fdt {
            argv.push("--uboot-fdt".into());
        }
        if self.compress {
            argv.push("--compress".into());
        }
        argv
    }

    fn to_shell_flags(&self) -> String {
        self.to_argv()
            .iter()
            .map(|a| sh_quote(a))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

struct RunnerRequest<'a, F> {
    ctx: &'a AppContext,
    resolved_base: &'a Path,
    out_rel: &'a str,
    opts: &'a BuildOptions,
    spec_fn: &'a F,
}

fn run_runner_native<'a, F>(stage_dir: &Path, req: &RunnerRequest<'a, F>) -> Result<()>
where
    F: Fn(String, String, String, Option<String>) -> BuildArgsSpec<'a>,
{
    if !cfg!(target_os = "linux") {
        bail!("Runner 'native' is only supported on a Linux host.");
    }
    let spec = (req.spec_fn)(
        stage_dir.join("build-plan.json").display().to_string(),
        stage_dir.display().to_string(),
        req.resolved_base.display().to_string(),
        req.opts.rootfs_cache.as_ref().map(|p| p.display().to_string()),
    );
    let status = Command::new("bash")
        .arg(req.ctx.root.join("builder/build-image.sh"))
        .args(spec.to_argv())
        .status()
        .context("Failed to execute builder/build-image.sh")?;
    if !status.success() {
        bail!("build-image.sh failed with {status}");
    }
    let check_st = Command::new("bash")
        .arg(req.ctx.root.join("builder/check-image.sh"))
        .arg(req.ctx.root.join(req.out_rel))
        .status()
        .context("Failed to execute builder/check-image.sh")?;
    if !check_st.success() {
        bail!("check-image.sh failed with {check_st}");
    }
    Ok(())
}

fn run_runner_wsl<'a, F>(req: &RunnerRequest<'a, F>) -> Result<()>
where
    F: Fn(String, String, String, Option<String>) -> BuildArgsSpec<'a>,
{
    let root_wsl = to_wsl_path(&req.ctx.root);
    let stage_wsl = format!("{root_wsl}/.linuxbox/stage");
    let spec = (req.spec_fn)(
        format!("{stage_wsl}/build-plan.json"),
        stage_wsl,
        to_wsl_path(req.resolved_base),
        req.opts.rootfs_cache.as_deref().map(to_wsl_path),
    );
    let wsl_cmd = format!(
        "cd {} && sudo bash builder/build-image.sh {} && sudo bash builder/check-image.sh {}",
        sh_quote(&root_wsl),
        spec.to_shell_flags(),
        sh_quote(req.out_rel),
    );
    let wsl_distro = detect_wsl_linux_distro();
    println!(
        "[build] Running in WSL2 ({}): {wsl_cmd}",
        wsl_distro.as_deref().unwrap_or("default")
    );
    let status = wsl_bash_command(wsl_distro.as_deref(), &wsl_cmd)
        .status()
        .context("Failed to execute build inside WSL2")?;
    if !status.success() {
        bail!("WSL2 build failed with {status}");
    }
    Ok(())
}

fn run_runner_docker<'a, F>(req: &RunnerRequest<'a, F>) -> Result<()>
where
    F: Fn(String, String, String, Option<String>) -> BuildArgsSpec<'a>,
{
    let img_tag = "linuxbox-builder:latest";
    let has_img = Command::new("docker")
        .args(["image", "inspect", img_tag])
        .output()
        .is_ok_and(|o| o.status.success());
    if !has_img {
        println!("[build] Building Docker builder image '{img_tag}'...");
        let st = Command::new("docker")
            .args(["build", "-t", img_tag, "-f"])
            .arg(req.ctx.root.join("builder/Dockerfile"))
            .arg(&req.ctx.root)
            .status()?;
        if !st.success() {
            bail!("Failed to build docker builder image");
        }
    }
    let vol = format!("{}:/workspace", req.ctx.root.display());
    let map_in_container = |p: &Path| -> String {
        match p.strip_prefix(&req.ctx.root) {
            Ok(rel) => format!("/workspace/{}", rel.to_string_lossy().replace('\\', "/")),
            Err(_) => p.to_string_lossy().replace('\\', "/"),
        }
    };
    let spec = (req.spec_fn)(
        ".linuxbox/stage/build-plan.json".into(),
        ".linuxbox/stage".into(),
        map_in_container(req.resolved_base),
        req.opts.rootfs_cache.as_deref().map(map_in_container),
    );
    let build_cmd = format!(
        "bash builder/build-image.sh {} && bash builder/check-image.sh {}",
        spec.to_shell_flags(),
        sh_quote(req.out_rel)
    );
    let st = Command::new("docker")
        .args([
            "run", "--rm", "--privileged", "-v", &vol, "-w", "/workspace", img_tag, "bash", "-c",
            &build_cmd,
        ])
        .status()?;
    if !st.success() {
        bail!("Docker build failed with {st}");
    }
    Ok(())
}

/// Builds a bootable OS image with default-or-override runner, rootfs cache, U-Boot FDT patch, and `.xz` compression.
///
/// # Errors
/// Returns an error if image download, staging, runner execution, or image validation fails.
pub fn run_build_with_options(
    ctx: &AppContext,
    target: BuildTarget,
    runner: RunnerKind,
    base_image: Option<&Path>,
    opts: &BuildOptions,
) -> Result<()> {
    let (img_src, section_name) = match target {
        BuildTarget::Linuxbox
        | BuildTarget::Core
        | BuildTarget::Armbian => (&ctx.sources.images.armbian, "armbian"),
        BuildTarget::Libreelec => (&ctx.sources.images.libreelec, "libreelec"),
    };

    let cache_dir = ctx.root.join(".linuxbox").join("cache");
    let resolved_base = match base_image {
        Some(img) => {
            if !img.is_file() {
                bail!("Base image not found at '{}'", img.display());
            }
            verify_sha256_if_configured(img, &img_src.sha256)?;
            img.to_path_buf()
        }
        None => resolve_image_source(&cache_dir, img_src, section_name)?,
    };

    let stage_dir = ctx.root.join(".linuxbox").join("stage");
    render_to_dir(ctx, &stage_dir)?;
    println!("[build] SSOT staging rendered at '{}'", stage_dir.display());

    let effective_runner = match runner {
        RunnerKind::Auto => {
            if cfg!(target_os = "linux") {
                RunnerKind::Native
            } else if cfg!(windows) && command_exists("wsl") {
                RunnerKind::Wsl
            } else if command_exists("docker") {
                RunnerKind::Docker
            } else {
                bail!("No Linux runner available (install Docker or WSL2 on Windows).");
            }
        }
        other => other,
    };

    let out_name = format!("linuxbox-{}-{}.img", target.as_str(), ctx.board.id);
    let out_rel = format!(".linuxbox/out/{out_name}");
    let mini_url = ctx.sources.rootfs.minirootfs_url.trim();
    let mini_sha = ctx.sources.rootfs.minirootfs_sha256.trim();
    let rootfs_mirror = ctx.sources.rootfs.mirror.trim();
    let rootfs_branch = ctx.sources.rootfs.branch.trim();

    let mk_spec = |plan_arg: String, stage_arg: String, base_arg: String, rootfs_cache: Option<String>| {
        BuildArgsSpec {
            plan_arg,
            stage_arg,
            target: target.as_str(),
            base_arg,
            out_arg: &out_rel,
            rootfs_mirror,
            rootfs_branch,
            mini_url,
            mini_sha,
            rootfs_cache,
            uboot_fdt: opts.uboot_fdt,
            compress: opts.compress,
        }
    };

    let req = RunnerRequest {
        ctx,
        resolved_base: &resolved_base,
        out_rel: &out_rel,
        opts,
        spec_fn: &mk_spec,
    };
    match effective_runner {
        RunnerKind::Native => run_runner_native(&stage_dir, &req)?,
        RunnerKind::Wsl => run_runner_wsl(&req)?,
        RunnerKind::Docker => run_runner_docker(&req)?,
        RunnerKind::Auto => unreachable!(),
    }

    let out_img = ctx.root.join(&out_rel);
    if out_img.is_file() {
        let digest = compute_sha256(&out_img)?;
        let sha_path = ctx.root.join(format!("{out_rel}.sha256"));
        std::fs::write(&sha_path, format!("{digest}  {out_name}\n"))?;
        println!("[build] SHA-256 checksum written to '{}'", sha_path.display());
    }
    let out_xz = ctx.root.join(format!("{out_rel}.xz"));
    if opts.compress && out_xz.is_file() {
        let digest = compute_sha256(&out_xz)?;
        let sha_xz_path = ctx.root.join(format!("{out_rel}.xz.sha256"));
        std::fs::write(&sha_xz_path, format!("{digest}  {out_name}.xz\n"))?;
        println!(
            "[build] Compressed image and checksum written to '{}'",
            out_xz.display()
        );
    }
    Ok(())
}

/// Builds a bootable OS image with default options.
///
/// # Errors
/// Returns an error if image download, staging, runner execution, or validation fails.
pub fn run_build(
    ctx: &AppContext,
    target: BuildTarget,
    runner: RunnerKind,
    base_image: Option<&Path>,
    compress: bool,
) -> Result<()> {
    run_build_with_options(
        ctx,
        target,
        runner,
        base_image,
        &BuildOptions {
            compress,
            ..Default::default()
        },
    )
}
