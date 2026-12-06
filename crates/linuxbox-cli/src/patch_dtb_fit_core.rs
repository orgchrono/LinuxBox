#![forbid(unsafe_code)]
//! Pure U-Boot FIT image scanner and `fdt-1` slot metadata updater.

const FDT_MAGIC_BE: u32 = 0xd00d_feed;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FitFdt1Slot {
    pub fit_offset: usize,
    pub header_size: usize,
    pub data_abs_offset: usize,
    pub data_size: usize,
    pub data_size_val_offset: usize,
    pub max_slot_bytes: Option<usize>,
}

fn be32(bytes: &[u8], off: usize) -> Option<u32> {
    let b = bytes.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn cstr_bytes(bytes: &[u8], off: usize) -> Option<&str> {
    let tail = bytes.get(off..)?;
    let nul = tail.iter().position(|&b| b == 0)?;
    std::str::from_utf8(&tail[..nul]).ok()
}

struct ParsedFitHeader {
    totalsize: usize,
    fdt1_data_rel: usize,
    fdt1_is_pos: bool,
    fdt1_size: usize,
    fdt1_size_val_off: usize,
    other_abs_offsets: Vec<(usize, bool)>,
}

fn parse_fit_header_at(hdr: &[u8], expected_hdr_bytes: usize) -> Option<ParsedFitHeader> {
    if hdr.len() < 40 || be32(hdr, 0)? != FDT_MAGIC_BE {
        return None;
    }
    let totalsize = usize::try_from(be32(hdr, 4)?).ok()?;
    if totalsize != expected_hdr_bytes || hdr.len() < totalsize {
        return None;
    }
    let off_struct = usize::try_from(be32(hdr, 8)?).ok()?;
    let off_strings = usize::try_from(be32(hdr, 12)?).ok()?;
    let size_strings = usize::try_from(be32(hdr, 32)?).ok()?;
    let size_struct = usize::try_from(be32(hdr, 36)?).ok()?;
    if off_struct < 40
        || off_struct.checked_add(size_struct)? > totalsize
        || off_strings.checked_add(size_strings)? > totalsize
    {
        return None;
    }
    let strings = &hdr[off_strings..off_strings + size_strings];
    let struct_end = off_struct + size_struct;
    let mut pos = off_struct;
    let mut stack: Vec<String> = Vec::new();
    let mut other_abs_offsets = Vec::new();
    let mut cur_rel: Option<(usize, bool)> = None;
    let mut fdt1_rel: Option<(usize, bool)> = None;
    let mut fdt1_size: Option<(usize, usize)> = None;

    while pos + 4 <= struct_end {
        let tok = be32(hdr, pos)?;
        pos += 4;
        match tok {
            1 => {
                let name = cstr_bytes(hdr, pos)?.to_string();
                pos = pos.checked_add((name.len() + 4) & !3)?;
                stack.push(name);
                cur_rel = None;
            }
            2 => {
                if let Some(pair) = cur_rel.take()
                    && stack.len() == 3
                    && stack.get(1).map(String::as_str) == Some("images")
                    && stack.get(2).map(String::as_str) != Some("fdt-1")
                {
                    other_abs_offsets.push(pair);
                }
                stack.pop();
            }
            3 => {
                let len = usize::try_from(be32(hdr, pos)?).ok()?;
                let nameoff = usize::try_from(be32(hdr, pos + 4)?).ok()?;
                let val_off = pos + 8;
                pos = val_off.checked_add((len + 3) & !3)?;
                if pos > struct_end {
                    return None;
                }
                let pname = cstr_bytes(strings, nameoff)?;
                if stack.len() == 3 && stack.get(1).map(String::as_str) == Some("images") && len == 4 {
                    let val = usize::try_from(be32(hdr, val_off)?).ok()?;
                    let is_fdt1 = stack.get(2).map(String::as_str) == Some("fdt-1");
                    match (is_fdt1, pname) {
                        (true, "data-offset") => fdt1_rel = Some((val, false)),
                        (true, "data-position") => fdt1_rel = Some((val, true)),
                        (true, "data-size") => fdt1_size = Some((val, val_off)),
                        (false, "data-offset") => cur_rel = Some((val, false)),
                        (false, "data-position") => cur_rel = Some((val, true)),
                        _ => {}
                    }
                }
            }
            4 => {}
            9 => break,
            _ => return None,
        }
    }

    let (fdt1_data_rel, fdt1_is_pos) = fdt1_rel?;
    let (fdt1_sz, fdt1_size_val_off) = fdt1_size?;
    Some(ParsedFitHeader {
        totalsize,
        fdt1_data_rel,
        fdt1_is_pos,
        fdt1_size: fdt1_sz,
        fdt1_size_val_off,
        other_abs_offsets,
    })
}

fn validate_candidate_slot(
    img: &[u8],
    fit_offset: usize,
    expected_hdr_bytes: usize,
) -> Option<FitFdt1Slot> {
    let hdr = img.get(fit_offset..fit_offset.checked_add(expected_hdr_bytes)?)?;
    let parsed = parse_fit_header_at(hdr, expected_hdr_bytes)?;
    let hdr_aligned = (parsed.totalsize + 3) & !3;
    let abs_from = |rel: usize, is_pos: bool| -> Option<usize> {
        let base = if is_pos { fit_offset } else { fit_offset.checked_add(hdr_aligned)? };
        base.checked_add(rel)
    };
    let data_abs_offset = abs_from(parsed.fdt1_data_rel, parsed.fdt1_is_pos)?;
    let fdt_blob = img.get(data_abs_offset..data_abs_offset.checked_add(parsed.fdt1_size)?)?;
    if fdt_blob.len() < 40 || be32(fdt_blob, 0)? != FDT_MAGIC_BE {
        return None;
    }
    let embedded_size = usize::try_from(be32(fdt_blob, 4)?).ok()?;
    if embedded_size != parsed.fdt1_size {
        return None;
    }
    let next_off = parsed
        .other_abs_offsets
        .iter()
        .filter_map(|&(rel, is_pos)| abs_from(rel, is_pos))
        .filter(|&o| o > data_abs_offset)
        .min();
    let max_slot_bytes = next_off.map(|no| no - data_abs_offset);
    Some(FitFdt1Slot {
        fit_offset,
        header_size: parsed.totalsize,
        data_abs_offset,
        data_size: parsed.fdt1_size,
        data_size_val_offset: parsed.fdt1_size_val_off,
        max_slot_bytes,
    })
}

/// Searches standard U-Boot FIT offsets (`0x800000`, `0x40000`) then 512-byte sectors for `fdt-1`.
#[must_use]
pub fn find_uboot_fit_fdt1(img: &[u8], expected_hdr_bytes: usize) -> Option<FitFdt1Slot> {
    for &off in &[0x0080_0000usize, 0x0004_0000usize] {
        if let Some(slot) = validate_candidate_slot(img, off, expected_hdr_bytes) {
            return Some(slot);
        }
    }
    let limit = img.len().min(32 * 1024 * 1024);
    for off in (0..limit).step_by(512) {
        if be32(img, off) == Some(FDT_MAGIC_BE)
            && let Some(slot) = validate_candidate_slot(img, off, expected_hdr_bytes)
        {
            return Some(slot);
        }
    }
    None
}

/// Validates rebuilt `fdt-1` size constraints and updates `data-size` inside the 1536-byte FIT header.
///
/// # Errors
/// Returns an error if the header length, FDT magic, or byte-size bounds are violated.
pub fn update_fit_header_fdt1_size(
    hdr: &mut [u8],
    slot: &FitFdt1Slot,
    new_fdt1: &[u8],
    expected_hdr_bytes: usize,
    max_fdt_bytes: usize,
) -> Result<(), String> {
    if hdr.len() != expected_hdr_bytes || slot.header_size != expected_hdr_bytes {
        return Err(format!(
            "FIT header length {} does not equal required {expected_hdr_bytes} bytes",
            hdr.len()
        ));
    }
    if be32(new_fdt1, 0) != Some(FDT_MAGIC_BE) {
        return Err("Recompiled U-Boot fdt-1 missing 0xd00dfeed magic".into());
    }
    if new_fdt1.len() > max_fdt_bytes {
        return Err(format!(
            "Recompiled fdt-1 ({} bytes) exceeds maximum allowed {max_fdt_bytes} bytes",
            new_fdt1.len()
        ));
    }
    if let Some(cap) = slot.max_slot_bytes
        && new_fdt1.len() > cap
    {
        return Err(format!(
            "Recompiled fdt-1 ({} bytes) overlaps next FIT entry ({cap} byte gap)",
            new_fdt1.len()
        ));
    }
    let sz_u32 = u32::try_from(new_fdt1.len()).map_err(|e| format!("fdt-1 size overflow: {e}"))?;
    let target = hdr
        .get_mut(slot.data_size_val_offset..slot.data_size_val_offset + 4)
        .ok_or_else(|| "data-size offset out of FIT header bounds".to_string())?;
    target.copy_from_slice(&sz_u32.to_be_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_min_dtb(total_size: u32) -> Vec<u8> {
        let mut blob = vec![0u8; usize::try_from(total_size).unwrap()];
        blob[0..4].copy_from_slice(&FDT_MAGIC_BE.to_be_bytes());
        blob[4..8].copy_from_slice(&total_size.to_be_bytes());
        blob[8..12].copy_from_slice(&40u32.to_be_bytes());
        blob[12..16].copy_from_slice(&44u32.to_be_bytes());
        blob[20..24].copy_from_slice(&17u32.to_be_bytes());
        blob[24..28].copy_from_slice(&16u32.to_be_bytes());
        blob[36..40].copy_from_slice(&4u32.to_be_bytes());
        blob[40..44].copy_from_slice(&9u32.to_be_bytes());
        blob
    }

    fn build_synthetic_fit(hdr_len: usize, data_offset: u32, fdt_size: u32) -> Vec<u8> {
        let strings = b"data-offset\0data-size\0";
        let mut dt = Vec::new();
        for name in ["", "images", "fdt-1"] {
            dt.extend_from_slice(&1u32.to_be_bytes());
            dt.extend_from_slice(name.as_bytes());
            dt.resize((dt.len() + 4) & !3, 0);
        }
        dt.extend_from_slice(&3u32.to_be_bytes());
        dt.extend_from_slice(&4u32.to_be_bytes());
        dt.extend_from_slice(&0u32.to_be_bytes());
        dt.extend_from_slice(&data_offset.to_be_bytes());
        dt.extend_from_slice(&3u32.to_be_bytes());
        dt.extend_from_slice(&4u32.to_be_bytes());
        dt.extend_from_slice(&12u32.to_be_bytes());
        dt.extend_from_slice(&fdt_size.to_be_bytes());
        for _ in 0..3 {
            dt.extend_from_slice(&2u32.to_be_bytes());
        }
        dt.extend_from_slice(&9u32.to_be_bytes());

        let mut hdr = vec![0u8; hdr_len];
        let off_struct = 40usize;
        let off_strings = off_struct + dt.len();
        hdr[0..4].copy_from_slice(&FDT_MAGIC_BE.to_be_bytes());
        hdr[4..8].copy_from_slice(&u32::try_from(hdr_len).unwrap().to_be_bytes());
        hdr[8..12].copy_from_slice(&u32::try_from(off_struct).unwrap().to_be_bytes());
        hdr[12..16].copy_from_slice(&u32::try_from(off_strings).unwrap().to_be_bytes());
        hdr[20..24].copy_from_slice(&17u32.to_be_bytes());
        hdr[24..28].copy_from_slice(&16u32.to_be_bytes());
        hdr[32..36].copy_from_slice(&u32::try_from(strings.len()).unwrap().to_be_bytes());
        hdr[36..40].copy_from_slice(&u32::try_from(dt.len()).unwrap().to_be_bytes());
        hdr[off_struct..off_struct + dt.len()].copy_from_slice(&dt);
        hdr[off_strings..off_strings + strings.len()].copy_from_slice(strings);
        hdr
    }

    #[test]
    fn finds_and_updates_fit_fdt1_preserving_exact_header_size() {
        let fit_off = 0x40000usize;
        let hdr = build_synthetic_fit(1536, 0x1000, 128);
        let fdt1 = build_min_dtb(128);
        let mut img = vec![0u8; fit_off + 1536 + 0x1000 + 256];
        img[fit_off..fit_off + 1536].copy_from_slice(&hdr);
        img[fit_off + 1536 + 0x1000..fit_off + 1536 + 0x1000 + 128].copy_from_slice(&fdt1);

        let slot = find_uboot_fit_fdt1(&img, 1536).expect("slot found");
        assert_eq!(slot.fit_offset, fit_off);
        assert_eq!(slot.data_abs_offset, fit_off + 1536 + 0x1000);
        assert_eq!(slot.data_size, 128);

        let mut hdr_mut = img[fit_off..fit_off + 1536].to_vec();
        let next_fdt1 = build_min_dtb(256);
        update_fit_header_fdt1_size(&mut hdr_mut, &slot, &next_fdt1, 1536, 65536).unwrap();
        assert_eq!(hdr_mut.len(), 1536);
        assert_eq!(be32(&hdr_mut, slot.data_size_val_offset), Some(256));

        let too_big = build_min_dtb(65537);
        assert!(update_fit_header_fdt1_size(&mut hdr_mut, &slot, &too_big, 1536, 65536).is_err());
    }
}
