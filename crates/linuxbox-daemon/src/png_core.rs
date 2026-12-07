//! Pure FCIS minimal PNG encoders (8-bit grayscale and 4-bit indexed RGBA) using stored DEFLATE.
#![forbid(unsafe_code)]

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    let mut seed = 0u32;
    while i < 256 {
        let mut c = seed;
        let mut k = 0;
        while k < 8 {
            c = if (c & 1) != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
        seed += 1;
    }
    table
};

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = CRC32_TABLE[((crc ^ u32::from(b)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

fn png_chunk(out: &mut Vec<u8>, tag: [u8; 4], data: &[u8]) {
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(&tag);
    out.extend_from_slice(data);
    let c = crc32(&out[crc_start..]);
    out.extend_from_slice(&c.to_be_bytes());
}

fn adler32(raw: &[u8]) -> u32 {
    let (mut s1, mut s2) = (1u32, 0u32);
    for chunk in raw.chunks(5552) {
        for &b in chunk {
            s1 += u32::from(b);
            s2 += s1;
        }
        s1 %= 65_521;
        s2 %= 65_521;
    }
    (s2 << 16) | s1
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = Vec::with_capacity(raw.len() + (raw.len() / 65_535 + 1) * 5 + 6);
    z.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0usize;
    loop {
        let remain = raw.len().saturating_sub(offset);
        let len = remain.min(65_535);
        let len16 = u16::try_from(len).unwrap_or(u16::MAX);
        let is_last = offset + len >= raw.len();
        z.push(u8::from(is_last));
        z.extend_from_slice(&len16.to_le_bytes());
        z.extend_from_slice(&(!len16).to_le_bytes());
        z.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
        if is_last {
            break;
        }
    }
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

fn assemble_png(width: usize, height: usize, bit_depth: u8, color_type: u8, extra: &[([u8; 4], &[u8])], scanlines: &[u8]) -> Vec<u8> {
    let idat = zlib_stored(scanlines);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&u32::try_from(width).unwrap_or(u32::MAX).to_be_bytes());
    ihdr.extend_from_slice(&u32::try_from(height).unwrap_or(u32::MAX).to_be_bytes());
    ihdr.extend_from_slice(&[bit_depth, color_type, 0, 0, 0]);
    let extra_bytes: usize = extra.iter().map(|(_, d)| 12 + d.len()).sum();
    let mut png = Vec::with_capacity(PNG_MAGIC.len() + 45 + extra_bytes + idat.len());
    png.extend_from_slice(PNG_MAGIC);
    png_chunk(&mut png, *b"IHDR", &ihdr);
    for &(tag, data) in extra {
        png_chunk(&mut png, tag, data);
    }
    png_chunk(&mut png, *b"IDAT", &idat);
    png_chunk(&mut png, *b"IEND", &[]);
    png
}

/// Encodes an 8-bit grayscale PNG from uncompressed `[filter=0 | row...]` scanlines.
#[must_use]
pub fn encode_gray8_png(width: usize, height: usize, scanlines: &[u8]) -> Vec<u8> {
    assemble_png(width, height, 8, 0, &[], scanlines)
}

/// Encodes a 4-bit indexed PNG (`color_type=3`, up to 16 RGBA palette entries) from `width * height` palette indices.
#[must_use]
pub fn encode_indexed4_png(
    width: usize,
    height: usize,
    palette_rgb: &[[u8; 3]],
    palette_alpha: &[u8],
    indices: &[u8],
) -> Vec<u8> {
    let pal_len = palette_rgb.len().clamp(1, 16);
    let mut plte = Vec::with_capacity(pal_len * 3);
    for c in palette_rgb.iter().take(pal_len) {
        plte.extend_from_slice(c);
    }
    let trns_len = palette_alpha.len().min(pal_len);
    let row_packed = width.div_ceil(2);
    let mut raw = vec![0u8; height.saturating_mul(row_packed + 1)];
    for y in 0..height {
        let dst_row = y * (row_packed + 1) + 1;
        let src_row = y * width;
        for x in 0..row_packed {
            let i0 = src_row + x * 2;
            let i1 = i0 + 1;
            let p0 = indices.get(i0).copied().unwrap_or(0) & 0x0F;
            let p1 = if (x * 2 + 1) < width {
                indices.get(i1).copied().unwrap_or(0) & 0x0F
            } else {
                0
            };
            raw[dst_row + x] = (p0 << 4) | p1;
        }
    }
    if trns_len > 0 {
        assemble_png(width, height, 4, 3, &[(*b"PLTE", &plte), (*b"tRNS", &palette_alpha[..trns_len])], &raw)
    } else {
        assemble_png(width, height, 4, 3, &[(*b"PLTE", &plte)], &raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_gray8_and_indexed4_png_with_odd_width() {
        let g = encode_gray8_png(2, 1, &[0, 10, 200]);
        assert!(g.starts_with(PNG_MAGIC));
        assert!(g.windows(4).any(|w| w == b"IHDR"));
        assert!(g.windows(4).any(|w| w == b"IDAT"));
        assert!(g.windows(4).any(|w| w == b"IEND"));

        let pal = [[0, 0, 0], [56, 189, 248]];
        let alpha = [235, 255];
        let idx = encode_indexed4_png(3, 2, &pal, &alpha, &[0, 1, 0, 1, 0, 1]);
        assert!(idx.starts_with(PNG_MAGIC));
        assert!(idx.windows(4).any(|w| w == b"PLTE"));
        assert!(idx.windows(4).any(|w| w == b"tRNS"));
        assert_eq!(idx[24], 4); // bit_depth = 4
        assert_eq!(idx[25], 3); // indexed color type
    }
}
