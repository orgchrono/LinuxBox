//! Pure FCIS `SQLite3` WAL overlay, varint, and record decoder helpers.
#![forbid(unsafe_code)]

use std::collections::BTreeMap;

pub(crate) fn collect_wal_pages<'a>(wal: &'a [u8], page_size: usize) -> BTreeMap<u32, &'a [u8]> {
    let mut committed = BTreeMap::new();
    if wal.len() < 32 {
        return committed;
    }
    let le_words = match be_u32(&wal[0..4]) {
        0x377f_0682 => true,
        0x377f_0683 => false,
        _ => return committed,
    };
    if be_u32(&wal[8..12]) as usize != page_size {
        return committed;
    }
    let (mut c0, mut c1) = wal_cksum(0, 0, &wal[..24], le_words);
    if (c0, c1) != (be_u32(&wal[24..28]), be_u32(&wal[28..32])) {
        return committed;
    }
    let frame_len = 24 + page_size;
    let mut off = 32usize;
    let mut pending: Vec<(u32, &'a [u8])> = Vec::new();
    while off + frame_len <= wal.len() {
        let fh = &wal[off..off + 24];
        let fp = &wal[off + 24..off + frame_len];
        if fh[8..16] != wal[16..24] {
            break;
        }
        (c0, c1) = wal_cksum(c0, c1, &fh[..8], le_words);
        (c0, c1) = wal_cksum(c0, c1, fp, le_words);
        if (c0, c1) != (be_u32(&fh[16..20]), be_u32(&fh[20..24])) {
            break;
        }
        pending.push((be_u32(&fh[0..4]), fp));
        let commit_sz = be_u32(&fh[4..8]);
        if commit_sz > 0 {
            for (pno, pbytes) in pending.drain(..) {
                committed.insert(pno, pbytes);
            }
            committed.retain(|&p, _| p <= commit_sz);
        }
        off += frame_len;
    }
    committed
}

pub(crate) fn wal_cksum(mut s0: u32, mut s1: u32, data: &[u8], le: bool) -> (u32, u32) {
    for c in data.as_chunks::<8>().0 {
        let x0 = if le { u32::from_le_bytes([c[0], c[1], c[2], c[3]]) } else { be_u32(&c[..4]) };
        let x1 = if le { u32::from_le_bytes([c[4], c[5], c[6], c[7]]) } else { be_u32(&c[4..8]) };
        s0 = s0.wrapping_add(x0).wrapping_add(s1);
        s1 = s1.wrapping_add(x1).wrapping_add(s0);
    }
    (s0, s1)
}

pub(crate) fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

pub(crate) fn read_varint(buf: &[u8], pos: &mut usize) -> Option<i64> {
    let mut val = 0u64;
    for i in 0..9 {
        let b = *buf.get(*pos)?;
        *pos += 1;
        if i == 8 {
            val = (val << 8) | u64::from(b);
            return Some(val.cast_signed());
        }
        val = (val << 7) | u64::from(b & 0x7f);
        if (b & 0x80) == 0 {
            return Some(val.cast_signed());
        }
    }
    None
}

pub(crate) fn decode_record(payload: &[u8]) -> Vec<String> {
    let mut p = 0usize;
    let Some(hdr_raw) = read_varint(payload, &mut p) else { return Vec::new() };
    let hdr_len = usize::try_from(hdr_raw).unwrap_or(0).min(payload.len());
    let mut stypes = Vec::new();
    while p < hdr_len {
        let Some(st) = read_varint(payload, &mut p) else { break };
        stypes.push(st.cast_unsigned());
    }
    let mut d = hdr_len;
    let mut vals = Vec::with_capacity(stypes.len());
    for st in stypes {
        let val = match st {
            0 | 10 | 11 => String::new(),
            8 => "0".into(),
            9 => "1".into(),
            1..=6 => {
                let sz = match st { 1 => 1, 2 => 2, 3 => 3, 4 => 4, 5 => 6, _ => 8 };
                let Some(s) = payload.get(d..d + sz) else { break };
                d += sz;
                let mut acc = if (s[0] & 0x80) != 0 { -1i64 } else { 0i64 };
                for &b in s {
                    acc = (acc << 8) | i64::from(b);
                }
                acc.to_string()
            }
            7 => {
                let Some(s) = payload.get(d..d + 8) else { break };
                d += 8;
                f64::from_be_bytes(s.try_into().unwrap_or([0; 8])).to_string()
            }
            s if s >= 12 => {
                let sz = ((s - 12) / 2) as usize;
                let Some(s) = payload.get(d..d + sz) else { break };
                d += sz;
                String::from_utf8_lossy(s).into_owned()
            }
            _ => String::new(),
        };
        vals.push(val);
    }
    vals
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite_ro_core::{parse_create_table_columns, read_table_rows};

    fn mk_varint(mut v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        loop {
            out.push((v & 0x7f) as u8 | if out.is_empty() { 0 } else { 0x80 });
            v >>= 7;
            if v == 0 { break; }
        }
        out.reverse();
        out
    }

    fn mk_leaf_page(hdr_off: usize, cells: &[Vec<u8>]) -> Vec<u8> {
        let mut pg = vec![0u8; 512];
        let mut top = 512usize;
        pg[hdr_off] = 0x0d;
        pg[hdr_off + 3..hdr_off + 5].copy_from_slice(&u16::try_from(cells.len()).unwrap().to_be_bytes());
        for (i, c) in cells.iter().enumerate() {
            top -= c.len();
            pg[top..top + c.len()].copy_from_slice(c);
            pg[hdr_off + 8 + i * 2..hdr_off + 10 + i * 2].copy_from_slice(&u16::try_from(top).unwrap().to_be_bytes());
        }
        pg[hdr_off + 5..hdr_off + 7].copy_from_slice(&u16::try_from(top).unwrap().to_be_bytes());
        pg
    }

    fn mk_cell(rowid: u64, cols: &[(&str, u64)]) -> Vec<u8> {
        let mut hdr = Vec::new();
        let mut data = Vec::new();
        for (val, st_base) in cols {
            if *st_base == 4 {
                hdr.extend(mk_varint(4));
                data.extend_from_slice(&(val.parse::<i32>().unwrap()).to_be_bytes());
            } else {
                hdr.extend(mk_varint(val.len() as u64 * 2 + 13));
                data.extend_from_slice(val.as_bytes());
            }
        }
        let htot = hdr.len() + 1;
        let mut rec = vec![u8::try_from(htot).unwrap()];
        rec.extend(hdr);
        rec.extend(data);
        let mut cell = mk_varint(rec.len() as u64);
        cell.extend(mk_varint(rowid));
        cell.extend(rec);
        cell
    }

    #[test]
    fn parses_columns_and_reads_table_and_wal_overlay() {
        let cols = parse_create_table_columns("CREATE TABLE \"settings\" (`addon_id` TEXT, [key] TEXT, value TEXT, PRIMARY KEY (addon_id, key))");
        assert_eq!(cols, vec!["addon_id", "key", "value"]);
        let m_cell = mk_cell(1, &[("table", 13), ("settings", 13), ("settings", 13), ("2", 4), ("CREATE TABLE settings (addon_id TEXT, key TEXT, value TEXT)", 13)]);
        let mut p1 = mk_leaf_page(100, &[m_cell]);
        p1[..16].copy_from_slice(b"SQLite format 3\0");
        p1[16..18].copy_from_slice(&512u16.to_be_bytes());
        let p2 = mk_leaf_page(0, &[mk_cell(1, &[("slyguy.disney.plus", 13), ("userdata_profile", 13), ("\"Daniel\"", 13)])]);
        let mut db = Vec::new();
        db.extend(p1);
        db.extend(p2);
        assert_eq!(read_table_rows(&db, None, "settings")[0].get("value").map(String::as_str), Some("\"Daniel\""));

        let p2_wal = mk_leaf_page(0, &[mk_cell(1, &[("slyguy.disney.plus", 13), ("userdata_profile", 13), ("\"Familia\"", 13)])]);
        let mut wal = vec![0u8; 32];
        wal[0..4].copy_from_slice(&0x377f_0682u32.to_be_bytes());
        wal[8..12].copy_from_slice(&512u32.to_be_bytes());
        wal[16..24].copy_from_slice(b"SALTSALT");
        let (hc0, hc1) = wal_cksum(0, 0, &wal[..24], true);
        wal[24..28].copy_from_slice(&hc0.to_be_bytes());
        wal[28..32].copy_from_slice(&hc1.to_be_bytes());
        let mut fh = vec![0u8; 24];
        fh[0..4].copy_from_slice(&2u32.to_be_bytes());
        fh[4..8].copy_from_slice(&2u32.to_be_bytes());
        fh[8..16].copy_from_slice(b"SALTSALT");
        let (fc0, fc1) = wal_cksum(hc0, hc1, &fh[..8], true);
        let (fc0, fc1) = wal_cksum(fc0, fc1, &p2_wal, true);
        fh[16..20].copy_from_slice(&fc0.to_be_bytes());
        fh[20..24].copy_from_slice(&fc1.to_be_bytes());
        wal.extend(fh);
        wal.extend(p2_wal);
        assert_eq!(read_table_rows(&db, Some(&wal), "settings")[0].get("value").map(String::as_str), Some("\"Familia\""));
    }
}
