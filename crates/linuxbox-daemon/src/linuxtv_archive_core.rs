#![forbid(unsafe_code)]
//! Pure RFC 1321 MD5 digest and ZIP Central Directory safety checks for `LinuxTV` provisioning.

use std::collections::BTreeSet;
use std::fmt::Write as _;

#[rustfmt::skip]
const MD5_K: [u32; 64] = [
    0xd76a_a478, 0xe8c7_b756, 0x2420_70db, 0xc1bd_ceee, 0xf57c_0faf, 0x4787_c62a, 0xa830_4613, 0xfd46_9501,
    0x6980_98d8, 0x8b44_f7af, 0xffff_5bb1, 0x895c_d7be, 0x6b90_1122, 0xfd98_7193, 0xa679_438e, 0x49b4_0821,
    0xf61e_2562, 0xc040_b340, 0x265e_5a51, 0xe9b6_c7aa, 0xd62f_105d, 0x0244_1453, 0xd8a1_e681, 0xe7d3_fbc8,
    0x21e1_cde6, 0xc337_07d6, 0xf4d5_0d87, 0x455a_14ed, 0xa9e3_e905, 0xfcef_a3f8, 0x676f_02d9, 0x8d2a_4c8a,
    0xfffa_3942, 0x8771_f681, 0x6d9d_6122, 0xfde5_380c, 0xa4be_ea44, 0x4bde_cfa9, 0xf6bb_4b60, 0xbebf_bc70,
    0x289b_7ec6, 0xeaa1_27fa, 0xd4ef_3085, 0x0488_1d05, 0xd9d4_d039, 0xe6db_99e5, 0x1fa2_7cf8, 0xc4ac_5665,
    0xf429_2244, 0x432a_ff97, 0xab94_23a7, 0xfc93_a039, 0x655b_59c3, 0x8f0c_cc92, 0xffef_f47d, 0x8584_5dd1,
    0x6fa8_7e4f, 0xfe2c_e6e0, 0xa301_4314, 0x4e08_11a1, 0xf753_7e82, 0xbd3a_f235, 0x2ad7_d2bb, 0xeb86_d391,
];

const MD5_S: [[u32; 4]; 4] = [
    [7, 12, 17, 22],
    [5, 9, 14, 20],
    [4, 11, 16, 23],
    [6, 10, 15, 21],
];

/// Computes the lowercase hex RFC 1321 MD5 digest of `data`.
pub fn md5_hex(data: &[u8]) -> String {
    let mut padded = data.to_vec();
    let bit_len = u64::try_from(data.len()).unwrap_or(u64::MAX).wrapping_mul(8);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    let (blocks, _) = padded.as_chunks::<64>();
    for blk in blocks {
        let mut words_le = [0u32; 16];
        let (words, _) = blk.as_chunks::<4>();
        for (idx, word) in words.iter().enumerate() {
            words_le[idx] = u32::from_le_bytes(*word);
        }
        let (mut ha, mut hb, mut hc, mut hd) = (a0, b0, c0, d0);
        for (idx, &k_val) in MD5_K.iter().enumerate() {
            let (mix, word_idx) = match idx {
                0..=15 => ((hb & hc) | ((!hb) & hd), idx),
                16..=31 => ((hd & hb) | ((!hd) & hc), (5 * idx + 1) % 16),
                32..=47 => (hb ^ hc ^ hd, (3 * idx + 5) % 16),
                _ => (hc ^ (hb | (!hd)), (7 * idx) % 16),
            };
            let shift = MD5_S[idx / 16][idx % 4];
            let temp = hd;
            hd = hc;
            hc = hb;
            let sum = ha.wrapping_add(mix).wrapping_add(k_val).wrapping_add(words_le[word_idx]);
            hb = hb.wrapping_add(sum.rotate_left(shift));
            ha = temp;
        }
        a0 = a0.wrapping_add(ha);
        b0 = b0.wrapping_add(hb);
        c0 = c0.wrapping_add(hc);
        d0 = d0.wrapping_add(hd);
    }

    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            let _ = write!(out, "{byte:02x}");
        }
    }
    out
}

/// Validates ZIP entry names for path traversal safety and expected top-level addon directory.
pub fn validate_zip_entry_paths(entries: &[String], expected_id: &str) -> Result<(), String> {
    let mut top_dirs = BTreeSet::new();
    for raw in entries {
        let norm = raw.replace('\\', "/");
        if norm.is_empty()
            || norm.starts_with('/')
            || norm.split('/').any(|part| part == "..")
        {
            return Err(format!("Unsafe zip entry in {expected_id}: {norm}"));
        }
        let top = norm.split('/').next().unwrap_or("");
        if !top.is_empty() {
            top_dirs.insert(top.to_string());
        }
    }
    if !top_dirs.contains(expected_id) {
        return Err(format!(
            "Zip missing expected root directory '{expected_id}': {top_dirs:?}"
        ));
    }
    Ok(())
}

/// Parses Central Directory entries from raw ZIP bytes without extracting to disk.
pub fn list_zip_entries_from_bytes(zip: &[u8]) -> Result<Vec<String>, String> {
    const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    const CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
    if zip.len() < 22 {
        return Err("Archive too small to be a valid ZIP".to_string());
    }
    let min_pos = zip.len().saturating_sub(65_557);
    let max_pos = zip.len() - 22;
    let mut eocd_pos = None;
    for idx in (min_pos..=max_pos).rev() {
        if zip[idx..idx + 4] == EOCD_SIG {
            let comment_len = usize::from(u16::from_le_bytes([zip[idx + 20], zip[idx + 21]]));
            if idx + 22 + comment_len == zip.len() {
                eocd_pos = Some(idx);
                break;
            }
        }
    }
    let eocd = eocd_pos.ok_or_else(|| "ZIP End of Central Directory not found".to_string())?;
    let total_entries = usize::from(u16::from_le_bytes([zip[eocd + 10], zip[eocd + 11]]));
    let cd_size = usize::try_from(u32::from_le_bytes([
        zip[eocd + 12],
        zip[eocd + 13],
        zip[eocd + 14],
        zip[eocd + 15],
    ]))
    .map_err(|_| "ZIP Central Directory size out of range".to_string())?;
    let cd_offset = usize::try_from(u32::from_le_bytes([
        zip[eocd + 16],
        zip[eocd + 17],
        zip[eocd + 18],
        zip[eocd + 19],
    ]))
    .map_err(|_| "ZIP Central Directory offset out of range".to_string())?;

    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= eocd)
        .ok_or_else(|| "ZIP Central Directory bounds invalid".to_string())?;

    let mut entries = Vec::with_capacity(total_entries);
    let mut pos = cd_offset;
    for _ in 0..total_entries {
        if pos + 46 > cd_end || zip[pos..pos + 4] != CD_SIG {
            return Err("Corrupt ZIP Central Directory header".to_string());
        }
        let name_len = usize::from(u16::from_le_bytes([zip[pos + 28], zip[pos + 29]]));
        let extra_len = usize::from(u16::from_le_bytes([zip[pos + 30], zip[pos + 31]]));
        let comment_len = usize::from(u16::from_le_bytes([zip[pos + 32], zip[pos + 33]]));
        let name_start = pos + 46;
        let name_end = name_start + name_len;
        let next_pos = name_end + extra_len + comment_len;
        if next_pos > cd_end {
            return Err("ZIP entry extends past Central Directory".to_string());
        }
        entries.push(String::from_utf8_lossy(&zip[name_start..name_end]).into_owned());
        pos = next_pos;
    }
    Ok(entries)
}

/// Validates ZIP bytes contain no path traversal and include the expected addon folder.
pub fn validate_zip_bytes(zip: &[u8], expected_id: &str) -> Result<(), String> {
    let entries = list_zip_entries_from_bytes(zip)?;
    validate_zip_entry_paths(&entries, expected_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_zip(entry_names: &[&str]) -> Vec<u8> {
        let mut cd = Vec::new();
        for name in entry_names {
            let nb = name.as_bytes();
            let mut hdr = vec![0u8; 46];
            hdr[..4].copy_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
            hdr[28..30].copy_from_slice(&u16::try_from(nb.len()).unwrap().to_le_bytes());
            cd.extend_from_slice(&hdr);
            cd.extend_from_slice(nb);
        }
        let mut eocd = vec![0u8; 22];
        let count_le = u16::try_from(entry_names.len()).unwrap().to_le_bytes();
        eocd[..4].copy_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
        eocd[8..10].copy_from_slice(&count_le);
        eocd[10..12].copy_from_slice(&count_le);
        eocd[12..16].copy_from_slice(&u32::try_from(cd.len()).unwrap().to_le_bytes());
        eocd[16..20].copy_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&eocd);
        cd
    }

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex(b"message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
    }

    #[test]
    fn validates_zip_paths_and_central_directory() {
        let good = synthetic_zip(&["plugin.video.netflix/addon.xml", "plugin.video.netflix/default.py"]);
        assert!(validate_zip_bytes(&good, "plugin.video.netflix").is_ok());

        let wrong_root = synthetic_zip(&["other.addon/addon.xml"]);
        assert!(validate_zip_bytes(&wrong_root, "plugin.video.netflix").is_err());

        let traversal = synthetic_zip(&["plugin.video.netflix/../etc/passwd"]);
        assert!(validate_zip_bytes(&traversal, "plugin.video.netflix").is_err());

        assert!(validate_zip_entry_paths(&["/abs/file".into()], "plugin.video.netflix").is_err());
    }
}
