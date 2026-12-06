use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

const FDT_MAGIC: [u8; 4] = [0xd0, 0x0d, 0xfe, 0xed];
const FDT_BEGIN_NODE: u32 = 1;
const FDT_END_NODE: u32 = 2;
const FDT_PROP: u32 = 3;
const FDT_NOP: u32 = 4;
const FDT_END: u32 = 9;
const CHUNK_SIZE: usize = 4 * 1024 * 1024;
const OVERLAP: usize = 1024;

#[derive(Debug, Clone)]
pub struct ExtractedDtb {
    pub offset: u64,
    pub size: usize,
    pub file_path: PathBuf,
    pub model: Option<String>,
    pub compatible: Option<String>,
    pub interesting_nodes: Vec<String>,
}

fn read_be_u32(slice: &[u8], off: usize) -> Option<u32> {
    let b = slice.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn read_cstr(buf: &[u8], off: usize) -> String {
    if off >= buf.len() {
        return String::new();
    }
    let slice = &buf[off..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn is_printable_cstrs(val: &[u8]) -> Option<String> {
    if val.is_empty() || !val.ends_with(&[0]) {
        return None;
    }
    let parts: Vec<&[u8]> = val[..val.len() - 1].split(|&b| b == 0).collect();
    if parts.is_empty() {
        return None;
    }
    for p in &parts {
        if p.is_empty() || !p.iter().all(|&b| (0x20..=0x7e).contains(&b)) {
            return None;
        }
    }
    let joined: Vec<String> = parts
        .into_iter()
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    Some(joined.join(", "))
}

#[must_use]
pub fn summarize_fdt(dtb: &[u8]) -> (Option<String>, Option<String>, Vec<String>) {
    let Some(off_struct) = read_be_u32(dtb, 8).map(|v| v as usize) else {
        return (None, None, Vec::new());
    };
    let Some(off_strings) = read_be_u32(dtb, 12).map(|v| v as usize) else {
        return (None, None, Vec::new());
    };
    let Some(size_struct) = read_be_u32(dtb, 36).map(|v| v as usize) else {
        return (None, None, Vec::new());
    };

    if off_struct >= dtb.len() || off_strings >= dtb.len() {
        return (None, None, Vec::new());
    }
    let struct_end = off_struct.saturating_add(size_struct).min(dtb.len());
    let strings = &dtb[off_strings..];

    let mut pos = off_struct;
    let mut stack: Vec<String> = Vec::new();
    let mut model = None;
    let mut compatible = None;
    let mut interesting = Vec::new();

    while pos + 4 <= struct_end {
        let token = read_be_u32(dtb, pos).unwrap_or(FDT_END);
        pos += 4;
        match token {
            FDT_BEGIN_NODE => {
                let name = read_cstr(dtb, pos);
                let step = align4(name.len() + 1);
                pos = pos.saturating_add(step);
                stack.push(name);
            }
            FDT_END_NODE => {
                stack.pop();
            }
            FDT_PROP => {
                let Some(len) = read_be_u32(dtb, pos).map(|v| v as usize) else {
                    break;
                };
                let Some(nameoff) = read_be_u32(dtb, pos + 4).map(|v| v as usize) else {
                    break;
                };
                pos += 8;
                let Some(val) = dtb.get(pos..pos.saturating_add(len)) else {
                    break;
                };
                pos = pos.saturating_add(align4(len));
                let prop_name = read_cstr(strings, nameoff);
                let path = stack.join("/");
                let is_root = stack.len() == 1;

                if is_root && prop_name == "model" {
                    model = is_printable_cstrs(val);
                } else if is_root && prop_name == "compatible" {
                    compatible = is_printable_cstrs(val);
                }

                let low_path = path.to_lowercase();
                if low_path.contains("led")
                    || low_path.contains("remotectl")
                    || low_path.contains("ir-receiver")
                    || low_path.contains("wireless-wlan")
                    || low_path.contains("sdio-pwrseq")
                {
                    let formatted = if prop_name.contains("gpio") && val.len() == 12 {
                        let ph = read_be_u32(val, 0).unwrap_or(0);
                        let pin = read_be_u32(val, 4).unwrap_or(0);
                        let flg = read_be_u32(val, 8).unwrap_or(0);
                        format!("<phandle=0x{ph:x} pin={pin} flags={flg}>")
                    } else if let Some(s) = is_printable_cstrs(val) {
                        format!("\"{s}\"")
                    } else if val.len() == 4 {
                        format!("0x{:08x}", read_be_u32(val, 0).unwrap_or(0))
                    } else {
                        format!("({} bytes)", val.len())
                    };
                    interesting.push(format!("{path}/{prop_name} = {formatted}"));
                }
            }
            FDT_NOP => {}
            _ => break,
        }
    }

    (model, compatible, interesting)
}

/// Scans a raw firmware image stream for embedded FDT blobs and writes them + report to `out_dir`.
///
/// # Errors
/// Returns an error if opening the image fails or writing extracted DTBs fails.
pub fn extract_dtbs_from_image(
    img_path: &Path,
    out_dir: &Path,
    max_dtbs: usize,
) -> Result<(Vec<ExtractedDtb>, PathBuf)> {
    fs::create_dir_all(out_dir)?;
    let mut file = File::open(img_path)
        .with_context(|| format!("Failed to open image '{}'", img_path.display()))?;

    let mut extracted = Vec::new();
    let mut offset: u64 = 0;
    let mut buf = vec![0u8; CHUNK_SIZE + OVERLAP];

    loop {
        file.seek(SeekFrom::Start(offset))?;
        let mut read_total = 0usize;
        while read_total < buf.len() {
            let n = file.read(&mut buf[read_total..])?;
            if n == 0 {
                break;
            }
            read_total += n;
        }
        if read_total == 0 {
            break;
        }

        let scan_limit = read_total.min(CHUNK_SIZE);
        let mut pos = 0usize;
        while pos + 4 <= scan_limit {
            if let Some(rel_idx) = buf[pos..scan_limit].windows(4).position(|w| w == FDT_MAGIC) {
                let idx = pos + rel_idx;
                let abs_off = offset + idx as u64;
                if idx + 40 <= read_total {
                    let totalsize = read_be_u32(&buf, idx + 4).unwrap_or(0) as usize;
                    let off_struct = read_be_u32(&buf, idx + 8).unwrap_or(0) as usize;
                    let off_strings = read_be_u32(&buf, idx + 12).unwrap_or(0) as usize;
                    let version = read_be_u32(&buf, idx + 20).unwrap_or(0);
                    if (128..=524_288).contains(&totalsize)
                        && (version == 16 || version == 17)
                        && off_struct >= 40
                        && off_struct < totalsize
                        && off_strings >= 40
                        && off_strings < totalsize
                    {
                        let mut dtb_bytes = vec![0u8; totalsize];
                        file.seek(SeekFrom::Start(abs_off))?;
                        if file.read_exact(&mut dtb_bytes).is_ok() {
                            let out_file = out_dir.join(format!(
                                "extracted_{:02}_0x{:x}.dtb",
                                extracted.len(),
                                abs_off
                            ));
                            fs::write(&out_file, &dtb_bytes)?;
                            let (model, compatible, interesting_nodes) = summarize_fdt(&dtb_bytes);
                            extracted.push(ExtractedDtb {
                                offset: abs_off,
                                size: totalsize,
                                file_path: out_file,
                                model,
                                compatible,
                                interesting_nodes,
                            });
                            if extracted.len() >= max_dtbs {
                                break;
                            }
                        }
                    }
                }
                pos = idx + 4;
            } else {
                break;
            }
        }

        if extracted.len() >= max_dtbs || read_total < CHUNK_SIZE {
            break;
        }
        offset += CHUNK_SIZE as u64;
    }

    let report_path = out_dir.join("dtb_electronics_report.txt");
    let mut rep = String::new();
    let _ = writeln!(rep, "============================================================");
    let _ = writeln!(rep, " LinuxBox Native FDT Extractor Report");
    let _ = writeln!(rep, " Image: {}", img_path.display());
    let _ = writeln!(rep, " Found DTBs: {}", extracted.len());
    let _ = writeln!(rep, "============================================================");

    for (i, d) in extracted.iter().enumerate() {
        let _ = writeln!(
            rep,
            "\n[DTB #{}] offset=0x{:x} size={}B file={}",
            i + 1,
            d.offset,
            d.size,
            d.file_path.display()
        );
        let _ = writeln!(rep, "  model      : {}", d.model.as_deref().unwrap_or("N/A"));
        let _ = writeln!(
            rep,
            "  compatible : {}",
            d.compatible.as_deref().unwrap_or("N/A")
        );
        for line in d.interesting_nodes.iter().take(40) {
            let _ = writeln!(rep, "    {line}");
        }
    }
    fs::write(&report_path, rep)?;
    Ok((extracted, report_path))
}
