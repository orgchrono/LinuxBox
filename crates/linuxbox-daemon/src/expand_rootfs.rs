//! Imperative shell for online rootfs MBR/BLKPG + resize2fs expansion.

use std::fs;
#[cfg(target_os = "linux")]
use std::fs::OpenOptions;
#[cfg(target_os = "linux")]
use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(target_os = "linux")]
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(target_os = "linux")]
use crate::expand_core::patch_mbr_partition_entry;
use crate::expand_core::{
    detect_root_device_from_mounts, needs_expansion, resolve_disk_and_part,
};

#[cfg(target_os = "linux")]
const BLKPG_IOCTL: libc::c_ulong = 0x1269;
#[cfg(target_os = "linux")]
const BLKPG_RESIZE_PARTITION: libc::c_int = 3;

#[cfg(target_os = "linux")]
#[repr(C)]
struct BlkpgPartition {
    start: i64,
    length: i64,
    pno: libc::c_int,
    devname: [u8; 64],
    volname: [u8; 64],
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct BlkpgIoctlArg {
    op: libc::c_int,
    flags: libc::c_int,
    datalen: libc::c_int,
    data: *mut libc::c_void,
}

fn clean_pkg_caches() {
    for dir in ["/var/cache/apk", "/root/.cache"] {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                let _ = fs::remove_file(p);
            }
        }
    }
}

fn run_quiet(bin: &str, args: &[&str]) -> bool {
    Command::new(bin)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(target_os = "linux")]
fn apply_mbr_and_blkpg(disk: &str, part_name: &str, pno: u32, total_sectors: u64) {
    let Ok(mut f) = OpenOptions::new().read(true).write(true).open(disk) else {
        return;
    };
    let mut mbr = [0u8; 512];
    if f.read_exact(&mut mbr).is_err() {
        return;
    }
    let Some((start_lba, new_count)) = patch_mbr_partition_entry(&mut mbr, pno, total_sectors) else {
        return;
    };
    if f.seek(SeekFrom::Start(0)).is_ok() && f.write_all(&mbr).is_ok() {
        let _ = f.flush();
        let _ = f.sync_all();
    }
    let mut bp = BlkpgPartition {
        start: i64::try_from(start_lba.saturating_mul(512)).unwrap_or(i64::MAX),
        length: i64::try_from(new_count.saturating_mul(512)).unwrap_or(i64::MAX),
        pno: libc::c_int::try_from(pno).unwrap_or(libc::c_int::MAX),
        devname: [0u8; 64],
        volname: [0u8; 64],
    };
    let pname = part_name.as_bytes();
    let n = pname.len().min(63);
    bp.devname[..n].copy_from_slice(&pname[..n]);
    let mut arg = BlkpgIoctlArg {
        op: BLKPG_RESIZE_PARTITION,
        flags: 0,
        datalen: libc::c_int::try_from(std::mem::size_of::<BlkpgPartition>()).unwrap_or(0),
        data: (&raw mut bp).cast::<libc::c_void>(),
    };
    #[allow(clippy::cast_possible_wrap)] // Linux BLKPG ioctl request passes bit-preserved to musl libc::ioctl
    let blkpg_req = BLKPG_IOCTL as libc::Ioctl;
    // SAFETY: `f` is open block device and `BlkpgIoctlArg` points to stack-live `BlkpgPartition`.
    unsafe {
        let _ = libc::ioctl(f.as_raw_fd(), blkpg_req, &raw mut arg);
    }
}

#[cfg(not(target_os = "linux"))]
fn apply_mbr_and_blkpg(_disk: &str, _part_name: &str, _pno: u32, _total_sectors: u64) {}

pub fn run() -> i32 {
    clean_pkg_caches();
    let Ok(mounts) = fs::read_to_string("/proc/mounts") else { return 0 };
    let Some(raw_dev) = detect_root_device_from_mounts(&mounts) else { return 0 };
    let part_path = fs::canonicalize(raw_dev).unwrap_or_else(|_| Path::new(raw_dev).to_path_buf());
    let part_str = part_path.to_string_lossy().into_owned();
    if !part_path.exists() {
        return 0;
    }
    let Some((disk, disk_name, pno)) = resolve_disk_and_part(&part_str) else { return 0 };
    if !Path::new(&disk).exists() {
        return 0;
    }

    let part_name = part_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let sys_disk = format!("/sys/class/block/{disk_name}/size");
    let sys_part_nested = format!("/sys/class/block/{disk_name}/{part_name}/size");
    let sys_part_flat = format!("/sys/class/block/{part_name}/size");
    let sys_part = if Path::new(&sys_part_nested).exists() {
        sys_part_nested
    } else {
        sys_part_flat
    };
    let Ok(total_sectors) = fs::read_to_string(&sys_disk).ok().and_then(|s| s.trim().parse::<u64>().ok()).ok_or(()) else {
        return 0;
    };
    let Ok(part_sectors) = fs::read_to_string(&sys_part).ok().and_then(|s| s.trim().parse::<u64>().ok()).ok_or(()) else {
        return 0;
    };

    if !needs_expansion(part_sectors, total_sectors) {
        let _ = run_quiet("resize2fs", &[&part_str]);
        return 0;
    }
    println!(
        ">>> [eMMC-Expand] Expanding {} ({}MB -> {}MB)...",
        part_str,
        part_sectors * 512 / (1024 * 1024),
        total_sectors * 512 / (1024 * 1024),
    );
    apply_mbr_and_blkpg(&disk, part_name, pno, total_sectors);
    let _ = run_quiet("partx", &["-u", &disk]);
    let _ = run_quiet("partprobe", &[&disk]);
    if !run_quiet("which", &["resize2fs"]) {
        let _ = run_quiet("apk", &["add", "--no-cache", "e2fsprogs-extra"]);
    }
    let _ = Command::new("resize2fs").arg(&part_str).status();
    0
}
