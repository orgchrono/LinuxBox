//! Pure FCIS core for online root partition detection and MBR resize geometry.
#![forbid(unsafe_code)]

/// Extract the block device mounted at `/` from `/proc/mounts` contents.
pub fn detect_root_device_from_mounts(mounts_txt: &str) -> Option<&str> {
    for ln in mounts_txt.lines() {
        let mut parts = ln.split_whitespace();
        let Some(dev) = parts.next() else { continue };
        let Some(mnt) = parts.next() else { continue };
        if mnt == "/" && dev.starts_with("/dev/") {
            return Some(dev);
        }
    }
    None
}

/// Resolve `(disk_dev, disk_name, partition_number)` from a partition device path.
pub fn resolve_disk_and_part(part_dev: &str) -> Option<(String, String, u32)> {
    let base = part_dev.rsplit('/').next()?;
    if let Some((prefix, rest)) = base.rsplit_once('p')
        && (prefix.starts_with("mmcblk") || prefix.starts_with("nvme"))
        && !rest.is_empty()
        && let Ok(pno) = rest.parse::<u32>()
    {
        return Some((format!("/dev/{prefix}"), prefix.to_string(), pno));
    }
    let split_idx = base.find(|c: char| c.is_ascii_digit())?;
    let (prefix, rest) = base.split_at(split_idx);
    if !prefix.is_empty()
        && prefix.bytes().all(|b| b.is_ascii_lowercase())
        && let Ok(pno) = rest.parse::<u32>()
    {
        return Some((format!("/dev/{prefix}"), prefix.to_string(), pno));
    }
    None
}

/// True when the partition leaves at least 64 MiB (131072 512B sectors) unallocated.
pub fn needs_expansion(part_sectors: u64, total_sectors: u64) -> bool {
    part_sectors < total_sectors.saturating_sub(131_072)
}

/// Patch MBR partition entry `pno` (`1..=4`) in-place, returning `(start_lba, new_sectors)` on update.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn patch_mbr_partition_entry(mbr: &mut [u8], pno: u32, total_sectors: u64) -> Option<(u64, u64)> {
    if mbr.len() < 512 || !(1..=4).contains(&pno) {
        return None;
    }
    if mbr[510] != 0x55 || mbr[511] != 0xAA {
        return None;
    }
    let off = 446 + ((pno - 1) as usize) * 16;
    let start_lba = u64::from(u32::from_le_bytes([mbr[off + 8], mbr[off + 9], mbr[off + 10], mbr[off + 11]]));
    if start_lba < 2048 || total_sectors <= start_lba + 64 {
        return None;
    }
    let new_count = u32::try_from((total_sectors - start_lba - 64).min(u64::from(u32::MAX))).unwrap_or(u32::MAX);
    mbr[off + 12..off + 16].copy_from_slice(&new_count.to_le_bytes());
    Some((start_lba, u64::from(new_count)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_root_mount_and_disk_names() {
        let mounts = "tmpfs /tmp tmpfs rw 0 0\n/dev/mmcblk2p2 / ext4 rw,noatime 0 0\n";
        assert_eq!(detect_root_device_from_mounts(mounts), Some("/dev/mmcblk2p2"));
        assert_eq!(
            resolve_disk_and_part("/dev/mmcblk2p2"),
            Some(("/dev/mmcblk2".into(), "mmcblk2".into(), 2))
        );
        assert_eq!(
            resolve_disk_and_part("/dev/nvme0n1p3"),
            Some(("/dev/nvme0n1".into(), "nvme0n1".into(), 3))
        );
        assert_eq!(
            resolve_disk_and_part("/dev/sda1"),
            Some(("/dev/sda".into(), "sda".into(), 1))
        );
    }

    #[test]
    fn patches_mbr_and_detects_expansion_need() {
        assert!(needs_expansion(1_000_000, 15_000_000));
        assert!(!needs_expansion(14_950_000, 15_000_000));

        let mut mbr = [0u8; 512];
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
        let off = 446 + 16;
        mbr[off + 8..off + 12].copy_from_slice(&32768u32.to_le_bytes());
        mbr[off + 12..off + 16].copy_from_slice(&1_000_000u32.to_le_bytes());

        let patched = patch_mbr_partition_entry(&mut mbr, 2, 15_269_888).unwrap();
        assert_eq!(patched, (32768, 15_269_888 - 32768 - 64));
        assert_eq!(
            u64::from(u32::from_le_bytes([mbr[off + 12], mbr[off + 13], mbr[off + 14], mbr[off + 15]])),
            15_269_888 - 32768 - 64
        );
    }
}
