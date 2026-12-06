//! Pure FCIS minimal 8-bit grayscale PNG encoder using stored DEFLATE blocks.
#![forbid(unsafe_code)]

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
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

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = Vec::with_capacity(raw.len() + (raw.len() / 65_535 + 1) * 5 + 6);
    z.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0usize;
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in raw {
        s1 = (s1 + u32::from(b)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    loop {
        let remain = raw.len() - offset;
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
    z.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    z
}

pub fn encode_gray8_png(width: usize, height: usize, scanlines: &[u8]) -> Vec<u8> {
    let idat = zlib_stored(scanlines);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&u32::try_from(width).unwrap_or(u32::MAX).to_be_bytes());
    ihdr.extend_from_slice(&u32::try_from(height).unwrap_or(u32::MAX).to_be_bytes());
    ihdr.extend_from_slice(&[8, 0, 0, 0, 0]);
    let mut png = Vec::with_capacity(PNG_MAGIC.len() + 45 + idat.len());
    png.extend_from_slice(PNG_MAGIC);
    png_chunk(&mut png, *b"IHDR", &ihdr);
    png_chunk(&mut png, *b"IDAT", &idat);
    png_chunk(&mut png, *b"IEND", &[]);
    png
}
