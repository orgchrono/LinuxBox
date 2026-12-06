//! Native SSOT DTS/DTB and U-Boot FIT image patcher.

use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::Args;
use linuxbox_schema::defaults::DEFAULTS;
use serde_json::Value;

use crate::patch_dtb_core::patch_dts_text;
use crate::patch_dtb_fit_core::{find_uboot_fit_fdt1, update_fit_header_fdt1_size};
use crate::patch_dtb_uboot_core::patch_uboot_fit_leds_dts;

#[derive(Debug, Args)]
pub struct PatchDtbArgs {
    /// Path to rendered build-plan.json
    #[arg(long)]
    pub plan: PathBuf,
    /// Input .dts file
    #[arg(long = "in")]
    pub dts_in: Option<PathBuf>,
    /// Output .dts file
    #[arg(long = "out")]
    pub dts_out: Option<PathBuf>,
    /// Input .dtb file (requires dtc)
    #[arg(long)]
    pub dtb_in: Option<PathBuf>,
    /// Output .dtb file (requires dtc)
    #[arg(long)]
    pub dtb_out: Option<PathBuf>,
    /// Raw firmware .img file to patch embedded U-Boot FIT fdt-1 in-place
    #[arg(long)]
    pub image: Option<PathBuf>,
    /// Patch U-Boot FIT fdt-1 (pull-down phy-pins, disable U-Boot GMAC, default-state=off)
    #[arg(long)]
    pub uboot_fdt: bool,
}

fn run_dtc(args: &[&str]) -> Result<()> {
    let status = Command::new("dtc")
        .args(args)
        .status()
        .context("Failed to execute dtc (device-tree-compiler)")?;
    if !status.success() {
        bail!("dtc {args:?} exited with status {status}");
    }
    Ok(())
}

fn write_lf_text(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let norm = text.replace("\r\n", "\n");
    fs::write(path, norm.as_bytes()).with_context(|| format!("Writing {}", path.display()))
}

fn patch_dtb_bytes(
    dtb_bytes: &[u8],
    plan: &Value,
    patch_fn: fn(&str, &Value) -> (String, Value),
) -> Result<(Vec<u8>, Value)> {
    let tmp_dir = std::env::temp_dir().join(format!("linuxbox_dtb_patch_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir)?;
    let in_dtb = tmp_dir.join("in.dtb");
    let raw_dts = tmp_dir.join("in.dts");
    let patched_dts = tmp_dir.join("out.dts");
    let out_dtb = tmp_dir.join("out.dtb");

    let res = (|| -> Result<(Vec<u8>, Value)> {
        fs::write(&in_dtb, dtb_bytes)?;
        run_dtc(&[
            "-q",
            "-I",
            "dtb",
            "-O",
            "dts",
            "-o",
            raw_dts.to_str().unwrap_or(""),
            in_dtb.to_str().unwrap_or(""),
        ])?;
        let src = String::from_utf8_lossy(&fs::read(&raw_dts)?).into_owned();
        let (patched, stats) = patch_fn(&src, plan);
        write_lf_text(&patched_dts, &patched)?;
        run_dtc(&[
            "-q",
            "-I",
            "dts",
            "-O",
            "dtb",
            "-o",
            out_dtb.to_str().unwrap_or(""),
            patched_dts.to_str().unwrap_or(""),
        ])?;
        Ok((fs::read(&out_dtb)?, stats))
    })();
    let _ = fs::remove_dir_all(&tmp_dir);
    res
}

fn patch_uboot_fit_image(img_path: &Path, plan: &Value) -> Result<()> {
    let hdr_bytes = DEFAULTS.hardware.uboot_fit_header_bytes;
    let max_fdt_bytes = DEFAULTS.hardware.uboot_fdt_max_bytes;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(img_path)
        .with_context(|| format!("Opening image {} for U-Boot FIT patch", img_path.display()))?;
    let total_len = usize::try_from(file.metadata()?.len()).unwrap_or(usize::MAX);
    let scan_len = total_len.min(32 * 1024 * 1024);
    let mut buf = vec![0u8; scan_len];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut buf)?;

    let slot = find_uboot_fit_fdt1(&buf, hdr_bytes).ok_or_else(|| {
        anyhow::anyhow!(
            "No valid {hdr_bytes}-byte U-Boot FIT header + fdt-1 found in first 32 MiB of {}",
            img_path.display()
        )
    })?;

    let fdt_bytes = &buf[slot.data_abs_offset..slot.data_abs_offset + slot.data_size];
    let (new_fdt, stats) = patch_dtb_bytes(fdt_bytes, plan, patch_uboot_fit_leds_dts)?;
    let mut hdr_mut = buf[slot.fit_offset..slot.fit_offset + hdr_bytes].to_vec();
    if let Err(msg) =
        update_fit_header_fdt1_size(&mut hdr_mut, &slot, &new_fdt, hdr_bytes, max_fdt_bytes)
    {
        bail!("{msg}");
    }

    file.seek(SeekFrom::Start(u64::try_from(slot.fit_offset)?))?;
    file.write_all(&hdr_mut)?;
    file.seek(SeekFrom::Start(u64::try_from(slot.data_abs_offset)?))?;
    file.write_all(&new_fdt)?;
    if new_fdt.len() < slot.data_size {
        let pad = vec![0u8; slot.data_size - new_fdt.len()];
        file.write_all(&pad)?;
    }
    file.sync_all()?;
    println!(
        "OK: U-Boot FIT fdt-1 patched in {} at 0x{:x} ({} -> {} bytes, {stats})",
        img_path.display(),
        slot.data_abs_offset,
        slot.data_size,
        new_fdt.len(),
    );
    Ok(())
}

/// Patches a Linux DTS/DTB or U-Boot FIT `fdt-1` image according to a resolved `build-plan.json`.
///
/// # Errors
/// Returns an error if required files or `dtc` are missing, JSON parsing fails, or patching fails.
pub fn run_patch_dtb(args: &PatchDtbArgs) -> Result<()> {
    let plan_raw = fs::read_to_string(&args.plan)
        .with_context(|| format!("Reading plan {}", args.plan.display()))?;
    let plan: Value = serde_json::from_str(&plan_raw)
        .with_context(|| format!("Parsing plan JSON {}", args.plan.display()))?;

    let patch_fn: fn(&str, &Value) -> (String, Value) = if args.uboot_fdt {
        patch_uboot_fit_leds_dts
    } else {
        patch_dts_text
    };

    if let Some(img_path) = &args.image {
        if !args.uboot_fdt {
            bail!("--image currently requires --uboot-fdt");
        }
        return patch_uboot_fit_image(img_path, &plan);
    }

    if let (Some(dts_in), Some(dts_out)) = (&args.dts_in, &args.dts_out) {
        let src = String::from_utf8_lossy(
            &fs::read(dts_in).with_context(|| format!("Reading {}", dts_in.display()))?,
        )
        .into_owned();
        let (patched, stats) = patch_fn(&src, &plan);
        write_lf_text(dts_out, &patched)?;
        println!("OK: DTS patched ({stats})");
        return Ok(());
    }

    if let (Some(dtb_in), Some(dtb_out)) = (&args.dtb_in, &args.dtb_out) {
        let src_bytes =
            fs::read(dtb_in).with_context(|| format!("Reading {}", dtb_in.display()))?;
        let (out_bytes, stats) = patch_dtb_bytes(&src_bytes, &plan, patch_fn)?;
        if let Some(parent) = dtb_out.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        fs::write(dtb_out, out_bytes)?;
        println!("OK: DTB patched -> {} ({stats})", dtb_out.display());
        return Ok(());
    }

    bail!("Provide (--in and --out), (--dtb-in and --dtb-out), or (--uboot-fdt --image)");
}
