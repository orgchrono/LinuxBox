//! Pure FCIS QR EC-M Galois Field, Reed-Solomon ECC, and codeword interleaving (Versions 1..10).
#![forbid(unsafe_code)]

const MAX_QR_BYTES: usize = 210;

pub struct QrSpec {
    pub size: usize,
    pub data_cw: usize,
    pub ec_per_blk: usize,
    pub g1_cnt: usize,
    pub g1_len: usize,
    pub g2_cnt: usize,
    pub g2_len: usize,
    pub align: &'static [usize],
}

pub const SPECS: [QrSpec; 10] = [
    QrSpec { size: 21, data_cw: 16, ec_per_blk: 10, g1_cnt: 1, g1_len: 16, g2_cnt: 0, g2_len: 0, align: &[] },
    QrSpec { size: 25, data_cw: 28, ec_per_blk: 16, g1_cnt: 1, g1_len: 28, g2_cnt: 0, g2_len: 0, align: &[6, 18] },
    QrSpec { size: 29, data_cw: 44, ec_per_blk: 26, g1_cnt: 1, g1_len: 44, g2_cnt: 0, g2_len: 0, align: &[6, 22] },
    QrSpec { size: 33, data_cw: 64, ec_per_blk: 18, g1_cnt: 2, g1_len: 32, g2_cnt: 0, g2_len: 0, align: &[6, 26] },
    QrSpec { size: 37, data_cw: 86, ec_per_blk: 24, g1_cnt: 2, g1_len: 43, g2_cnt: 0, g2_len: 0, align: &[6, 30] },
    QrSpec { size: 41, data_cw: 108, ec_per_blk: 16, g1_cnt: 4, g1_len: 27, g2_cnt: 0, g2_len: 0, align: &[6, 34] },
    QrSpec { size: 45, data_cw: 124, ec_per_blk: 18, g1_cnt: 4, g1_len: 31, g2_cnt: 0, g2_len: 0, align: &[6, 22, 38] },
    QrSpec { size: 49, data_cw: 154, ec_per_blk: 22, g1_cnt: 2, g1_len: 38, g2_cnt: 2, g2_len: 39, align: &[6, 24, 42] },
    QrSpec { size: 53, data_cw: 182, ec_per_blk: 22, g1_cnt: 3, g1_len: 36, g2_cnt: 2, g2_len: 37, align: &[6, 26, 46] },
    QrSpec { size: 57, data_cw: 216, ec_per_blk: 26, g1_cnt: 4, g1_len: 43, g2_cnt: 1, g2_len: 44, align: &[6, 28, 50] },
];

fn gf_tables() -> ([u8; 512], [u8; 256]) {
    let mut exp = [0u8; 512];
    let mut log = [0u8; 256];
    let mut v: u16 = 1;
    for (i, slot) in exp.iter_mut().take(255).enumerate() {
        *slot = u8::try_from(v).unwrap_or(0);
        log[usize::from(v)] = u8::try_from(i).unwrap_or(0);
        v <<= 1;
        if (v & 0x100) != 0 {
            v ^= 0x11D;
        }
    }
    for i in 255..512 {
        exp[i] = exp[i - 255];
    }
    (exp, log)
}

fn gf_mul(exp: &[u8; 512], log: &[u8; 256], a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        return 0;
    }
    exp[usize::from(log[usize::from(a)]) + usize::from(log[usize::from(b)])]
}

fn rs_remainder(data: &[u8], ec_cnt: usize, exp: &[u8; 512], log: &[u8; 256]) -> Vec<u8> {
    let mut poly_gen = vec![1u8];
    for i in 0..ec_cnt {
        let mut nxt = vec![0u8; poly_gen.len() + 1];
        let factor = exp[i];
        for (idx, &coeff) in poly_gen.iter().enumerate() {
            nxt[idx] ^= coeff;
            nxt[idx + 1] ^= gf_mul(exp, log, coeff, factor);
        }
        poly_gen = nxt;
    }
    let mut buf = Vec::with_capacity(data.len() + ec_cnt);
    buf.extend_from_slice(data);
    buf.resize(data.len() + ec_cnt, 0);
    for i in 0..data.len() {
        let coeff = buf[i];
        if coeff != 0 {
            for (j, &g) in poly_gen.iter().enumerate().skip(1) {
                buf[i + j] ^= gf_mul(exp, log, g, coeff);
            }
        }
    }
    buf[data.len()..].to_vec()
}

fn select_version(byte_len: usize) -> Result<usize, String> {
    if byte_len == 0 || byte_len > MAX_QR_BYTES {
        return Err(format!("QR payload must be 1..={MAX_QR_BYTES} bytes (got {byte_len})"));
    }
    for (idx, spec) in SPECS.iter().enumerate() {
        let ver = idx + 1;
        let count_bits = if ver <= 9 { 8 } else { 16 };
        if 4 + count_bits + byte_len * 8 <= spec.data_cw * 8 {
            return Ok(ver);
        }
    }
    Err(format!("QR payload too long ({byte_len} bytes)"))
}

fn encode_data_codewords(payload: &[u8], ver: usize) -> Vec<u8> {
    let spec = &SPECS[ver - 1];
    let count_bits = if ver <= 9 { 8 } else { 16 };
    let mut bits = Vec::with_capacity(spec.data_cw * 8);
    let push_bits = |bits: &mut Vec<bool>, val: usize, w: usize| {
        for s in (0..w).rev() {
            bits.push(((val >> s) & 1) != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, payload.len(), count_bits);
    for &b in payload {
        push_bits(&mut bits, usize::from(b), 8);
    }
    let cap = spec.data_cw * 8;
    let term = 4.min(cap - bits.len());
    bits.resize(bits.len() + term, false);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut out = Vec::with_capacity(spec.data_cw);
    let (chunks, _) = bits.as_chunks::<8>();
    for chunk in chunks {
        let byte = chunk.iter().fold(0u8, |acc, &bit| (acc << 1) | u8::from(bit));
        out.push(byte);
    }
    let pads = [0xECu8, 0x11u8];
    let mut p_idx = 0usize;
    while out.len() < spec.data_cw {
        out.push(pads[p_idx]);
        p_idx ^= 1;
    }
    out
}

fn interleave_codewords(data: &[u8], ver: usize) -> Vec<u8> {
    let spec = &SPECS[ver - 1];
    let (exp, log) = gf_tables();
    let mut blk_data = Vec::new();
    let mut blk_ec = Vec::new();
    let mut pos = 0usize;
    for &(cnt, len) in &[(spec.g1_cnt, spec.g1_len), (spec.g2_cnt, spec.g2_len)] {
        for _ in 0..cnt {
            let chunk = &data[pos..pos + len];
            pos += len;
            blk_data.push(chunk);
            blk_ec.push(rs_remainder(chunk, spec.ec_per_blk, &exp, &log));
        }
    }
    let max_len = blk_data.iter().map(|b| b.len()).max().unwrap_or(0);
    let mut out = Vec::with_capacity(data.len() + blk_ec.len() * spec.ec_per_blk);
    for col in 0..max_len {
        for blk in &blk_data {
            if let Some(&b) = blk.get(col) {
                out.push(b);
            }
        }
    }
    for col in 0..spec.ec_per_blk {
        for ec in &blk_ec {
            out.push(ec[col]);
        }
    }
    out
}

pub fn build_qr_stream(payload: &[u8]) -> Result<(usize, Vec<u8>), String> {
    let ver = select_version(payload.len())?;
    let data = encode_data_codewords(payload, ver);
    Ok((ver, interleave_codewords(&data, ver)))
}
