//! Pure FCIS ISO/IEC 18004 (EC Level M, Versions 1..10) QR matrix and PNG encoder.
#![forbid(unsafe_code)]

use crate::qr_ecc_core::{SPECS, build_qr_stream};

fn bch_format_bits(mask: usize) -> u16 {
    let data = mask & 0x7;
    let mut rem = data << 10;
    for s in (10..=14).rev() {
        if (rem & (1 << s)) != 0 {
            rem ^= 0x537 << (s - 10);
        }
    }
    u16::try_from(((data << 10) | rem) ^ 0x5412).unwrap_or(0)
}

fn bch_version_bits(ver: usize) -> u32 {
    let mut rem = ver << 12;
    for s in (12..=17).rev() {
        if (rem & (1 << s)) != 0 {
            rem ^= 0x1F25 << (s - 12);
        }
    }
    u32::try_from((ver << 12) | rem).unwrap_or(0)
}

fn init_grid(ver: usize) -> (usize, Vec<bool>, Vec<bool>) {
    let spec = &SPECS[ver - 1];
    let n = spec.size;
    let mut mods = vec![false; n * n];
    let mut func = vec![false; n * n];
    let set_f = |mods: &mut [bool], func: &mut [bool], r: usize, c: usize, dark: bool| {
        mods[r * n + c] = dark;
        func[r * n + c] = true;
    };
    let corner = n.cast_signed() - 7;
    for &(r0, c0) in &[(0isize, 0isize), (0, corner), (corner, 0)] {
        for dr in -1isize..=7 {
            for dc in -1isize..=7 {
                if let (Ok(ru), Ok(cu)) = (usize::try_from(r0 + dr), usize::try_from(c0 + dc))
                    && ru < n
                    && cu < n
                {
                    let outer = (0..=6).contains(&dr) && (0..=6).contains(&dc) && (dr == 0 || dr == 6 || dc == 0 || dc == 6);
                    let core = (2..=4).contains(&dr) && (2..=4).contains(&dc);
                    set_f(&mut mods, &mut func, ru, cu, outer || core);
                }
            }
        }
    }
    for &cy in spec.align {
        for &cx in spec.align {
            if (cy <= 8 && (cx <= 8 || cx >= n - 8)) || (cy >= n - 8 && cx <= 8) {
                continue;
            }
            for dr in -2isize..=2 {
                for dc in -2isize..=2 {
                    let dark = dr.abs().max(dc.abs()) != 1;
                    if let (Ok(ru), Ok(cu)) = (
                        usize::try_from(cy.cast_signed() + dr),
                        usize::try_from(cx.cast_signed() + dc),
                    ) {
                        set_f(&mut mods, &mut func, ru, cu, dark);
                    }
                }
            }
        }
    }
    for i in 8..n - 8 {
        let dark = i.is_multiple_of(2);
        if !func[6 * n + i] {
            set_f(&mut mods, &mut func, 6, i, dark);
        }
        if !func[i * n + 6] {
            set_f(&mut mods, &mut func, i, 6, dark);
        }
    }
    set_f(&mut mods, &mut func, 4 * ver + 9, 8, true);
    for i in 0..9 {
        if i != 6 {
            func[8 * n + i] = true;
            func[i * n + 8] = true;
        }
    }
    for i in n - 8..n {
        func[8 * n + i] = true;
        if i != n - 8 {
            func[i * n + 8] = true;
        }
    }
    if ver >= 7 {
        let vbits = bch_version_bits(ver);
        for k in 0..18usize {
            let bit = ((vbits >> k) & 1) != 0;
            let r = n - 11 + (k % 3);
            let c = k / 3;
            set_f(&mut mods, &mut func, r, c, bit);
            set_f(&mut mods, &mut func, c, r, bit);
        }
    }
    (n, mods, func)
}

fn place_codewords(n: usize, mods: &mut [bool], func: &[bool], codewords: &[u8]) {
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;
    let mut upward = true;
    let mut right = n.cast_signed() - 1;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        let right_u = usize::try_from(right).unwrap_or(0);
        for step in 0..n {
            let r = if upward { n - 1 - step } else { step };
            for dc in 0..=1 {
                let c = right_u - dc;
                if !func[r * n + c] && bit_idx < total_bits {
                    let byte = codewords[bit_idx / 8];
                    mods[r * n + c] = ((byte >> (7 - (bit_idx % 8))) & 1) != 0;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }
}

fn mask_bit(mask: usize, r: usize, c: usize) -> bool {
    match mask {
        0 => (r + c).is_multiple_of(2),
        1 => r.is_multiple_of(2),
        2 => c.is_multiple_of(3),
        3 => (r + c).is_multiple_of(3),
        4 => ((r / 2) + (c / 3)).is_multiple_of(2),
        5 => ((r * c) % 2 + (r * c) % 3) == 0,
        6 => ((r * c) % 2 + (r * c) % 3).is_multiple_of(2),
        _ => ((r + c) % 2 + (r * c) % 3).is_multiple_of(2),
    }
}

fn apply_format_bits(n: usize, mods: &mut [bool], mask: usize) {
    let fbits = bch_format_bits(mask);
    let bit = |sh: usize| ((fbits >> sh) & 1) != 0;
    for i in 0..6 {
        mods[8 * n + i] = bit(14 - i);
        mods[(5 - i) * n + 8] = bit(5 - i);
    }
    mods[8 * n + 7] = bit(8);
    mods[8 * n + 8] = bit(7);
    mods[7 * n + 8] = bit(6);
    for i in 0..7 {
        mods[(n - 1 - i) * n + 8] = bit(14 - i);
    }
    for i in 0..8 {
        mods[8 * n + (n - 8 + i)] = bit(7 - i);
    }
}

fn penalty_score(n: usize, mods: &[bool]) -> usize {
    let mut pen = 0usize;
    let at = |r: usize, c: usize| mods[r * n + c];
    for i in 0..n {
        for horiz in [true, false] {
            let mut run_col = if horiz { at(i, 0) } else { at(0, i) };
            let mut run = 1usize;
            for j in 1..n {
                let cur = if horiz { at(i, j) } else { at(j, i) };
                if cur == run_col {
                    run += 1;
                } else {
                    if run >= 5 {
                        pen += 3 + (run - 5);
                    }
                    run_col = cur;
                    run = 1;
                }
            }
            if run >= 5 {
                pen += 3 + (run - 5);
            }
        }
    }
    for r in 0..n - 1 {
        for c in 0..n - 1 {
            let v = at(r, c);
            if at(r, c + 1) == v && at(r + 1, c) == v && at(r + 1, c + 1) == v {
                pen += 3;
            }
        }
    }
    let p1 = [true, false, true, true, true, false, true, false, false, false, false];
    let p2 = [false, false, false, false, true, false, true, true, true, false, true];
    for r in 0..n {
        for c in 0..=n.saturating_sub(11) {
            if (0..11).all(|k| at(r, c + k) == p1[k]) || (0..11).all(|k| at(r, c + k) == p2[k]) {
                pen += 40;
            }
            if (0..11).all(|k| at(c + k, r) == p1[k]) || (0..11).all(|k| at(c + k, r) == p2[k]) {
                pen += 40;
            }
        }
    }
    let dark = mods.iter().filter(|&&b| b).count();
    let pct_diff = ((dark * 100) / (n * n)).abs_diff(50);
    pen + (pct_diff / 5) * 10
}

pub fn encode_qr_matrix(data: &str) -> Result<(usize, Vec<bool>), String> {
    let (ver, stream) = build_qr_stream(data.as_bytes())?;
    let (n, mut base, func) = init_grid(ver);
    place_codewords(n, &mut base, &func, &stream);
    let mut best_score = usize::MAX;
    let mut best = Vec::new();
    for mask in 0..8usize {
        let mut cand = base.clone();
        for r in 0..n {
            for c in 0..n {
                if !func[r * n + c] && mask_bit(mask, r, c) {
                    cand[r * n + c] = !cand[r * n + c];
                }
            }
        }
        apply_format_bits(n, &mut cand, mask);
        let score = penalty_score(n, &cand);
        if score < best_score {
            best_score = score;
            best = cand;
        }
    }
    Ok((n, best))
}

pub fn render_qr_png(data: &str, box_size: usize, border: usize) -> Result<Vec<u8>, String> {
    let (n, mods) = encode_qr_matrix(data)?;
    let (scale, quiet) = (box_size.max(1), border.max(1));
    let img_sz = (n + 2 * quiet) * scale;
    let row_bytes = 1 + img_sz;
    let mut raw = vec![0xFFu8; row_bytes * img_sz];
    for r_px in 0..img_sz {
        raw[r_px * row_bytes] = 0x00;
    }
    for mr in 0..n {
        let py0 = (quiet + mr) * scale;
        for mc in 0..n {
            if mods[mr * n + mc] {
                let px0 = 1 + (quiet + mc) * scale;
                for dy in 0..scale {
                    let row_off = (py0 + dy) * row_bytes;
                    raw[row_off + px0..row_off + px0 + scale].fill(0x00);
                }
            }
        }
    }
    Ok(crate::png_core::encode_gray8_png(img_sz, img_sz, &raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_short_and_long_urls_to_valid_png_and_rejects_overflow() {
        let magic = b"\x89PNG\r\n\x1a\n";
        let short_png = render_qr_png("https://linuxbox.local", 8, 4).unwrap();
        assert!(short_png.starts_with(magic));
        let dim = u32::from_be_bytes(short_png[16..20].try_into().unwrap());
        assert_eq!(dim, (25 + 8) * 8);
        let long_url = format!("https://accounts.google.com/o/oauth2/device?code={}", "A".repeat(140));
        let long_png = render_qr_png(&long_url, 6, 4).unwrap();
        assert!(long_png.starts_with(magic));
        assert!(long_png.ends_with(b"IEND\xaeB`\x82"));
        assert!(render_qr_png("", 8, 4).is_err());
        assert!(render_qr_png(&"x".repeat(211), 8, 4).is_err());
    }
}
