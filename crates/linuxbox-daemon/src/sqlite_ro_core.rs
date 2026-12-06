//! Pure FCIS read-only `SQLite3` B-tree and committed-WAL file parser.
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};

use crate::sqlite_wal_core::{be_u32, collect_wal_pages, decode_record, read_varint};

#[derive(Default)]
struct SqlScanState {
    depth: usize,
    in_single: bool,
    in_double: bool,
}

impl SqlScanState {
    fn step(&mut self, ch: char) -> bool {
        match ch {
            '\'' if !self.in_double => self.in_single = !self.in_single,
            '"' if !self.in_single => self.in_double = !self.in_double,
            '(' if !self.in_single && !self.in_double => self.depth += 1,
            ')' if !self.in_single && !self.in_double => {
                self.depth = self.depth.saturating_sub(1);
                return self.depth == 0;
            }
            _ => {}
        }
        false
    }

    fn is_top_comma(&self, ch: char) -> bool {
        ch == ',' && self.depth == 0 && !self.in_single && !self.in_double
    }
}

pub fn parse_create_table_columns(sql: &str) -> Vec<String> {
    let Some(open) = sql.find('(') else { return Vec::new() };
    let mut scan = SqlScanState::default();
    let end = sql[open..]
        .char_indices()
        .find_map(|(idx, ch)| scan.step(ch).then_some(open + idx));
    let Some(close) = end else { return Vec::new() };
    let body = &sql[open + 1..close];
    let mut cols = Vec::new();
    let mut start = 0usize;
    let mut top_scan = SqlScanState::default();
    for (idx, ch) in body.char_indices() {
        if top_scan.is_top_comma(ch) {
            push_col_name(&body[start..idx], &mut cols);
            start = idx + 1;
        } else {
            let _ = top_scan.step(ch);
        }
    }
    push_col_name(&body[start..], &mut cols);
    cols
}

fn push_col_name(clause: &str, out: &mut Vec<String>) {
    let trimmed = clause.trim();
    if trimmed.is_empty() {
        return;
    }
    let upper = trimmed.to_ascii_uppercase();
    for kw in ["PRIMARY ", "UNIQUE ", "CHECK ", "FOREIGN ", "CONSTRAINT "] {
        if upper.starts_with(kw) {
            return;
        }
    }
    let first = trimmed.as_bytes()[0];
    let name = match first {
        b'"' | b'`' => trimmed[1..].split(first as char).next().unwrap_or(""),
        b'[' => trimmed[1..].split(']').next().unwrap_or(""),
        _ => trimmed.split_whitespace().next().unwrap_or(""),
    };
    if !name.is_empty() {
        out.push(name.to_string());
    }
}

pub fn read_table_rows(
    db_bytes: &[u8],
    wal_bytes: Option<&[u8]>,
    table_name: &str,
) -> Vec<BTreeMap<String, String>> {
    let Some(ctx) = DbContext::new(db_bytes, wal_bytes) else {
        return Vec::new();
    };
    let mut master_rows = Vec::new();
    let mut visited = BTreeSet::new();
    ctx.walk_btree(1, &mut visited, &mut master_rows);

    let mut rootpage = 0u32;
    let mut columns = Vec::new();
    for (_, vals) in master_rows {
        let typ = vals.first().map_or("", String::as_str);
        let name = vals.get(1).map_or("", String::as_str);
        let rpage = vals.get(3).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let sql = vals.get(4).map_or("", String::as_str);
        if typ.eq_ignore_ascii_case("table") && name.eq_ignore_ascii_case(table_name) && rpage > 0 {
            rootpage = rpage;
            columns = parse_create_table_columns(sql);
            break;
        }
    }
    if rootpage == 0 || columns.is_empty() {
        return Vec::new();
    }

    let mut raw_rows = Vec::new();
    let mut t_visited = BTreeSet::new();
    ctx.walk_btree(rootpage, &mut t_visited, &mut raw_rows);
    raw_rows
        .into_iter()
        .map(|(_, vals)| {
            columns
                .iter()
                .enumerate()
                .map(|(i, c)| (c.clone(), vals.get(i).cloned().unwrap_or_default()))
                .collect()
        })
        .collect()
}

struct DbContext<'a> {
    db: &'a [u8],
    page_size: usize,
    usable: usize,
    wal_pages: BTreeMap<u32, &'a [u8]>,
}

impl<'a> DbContext<'a> {
    fn new(db: &'a [u8], wal: Option<&'a [u8]>) -> Option<Self> {
        if db.len() < 100 || &db[..16] != b"SQLite format 3\0" {
            return None;
        }
        let raw_ps = u16::from_be_bytes([db[16], db[17]]);
        let page_size = if raw_ps == 1 { 65536 } else { usize::from(raw_ps) };
        if !page_size.is_power_of_two() || !(512..=65536).contains(&page_size) {
            return None;
        }
        let usable = page_size.saturating_sub(usize::from(db[20]));
        if usable < 480 {
            return None;
        }
        let wal_pages = wal.map_or_default(|w| collect_wal_pages(w, page_size));
        Some(Self { db, page_size, usable, wal_pages })
    }

    fn page(&self, pno: u32) -> Option<&'a [u8]> {
        if pno == 0 {
            return None;
        }
        if let Some(p) = self.wal_pages.get(&pno) {
            return Some(p);
        }
        let off = usize::try_from(pno - 1).ok()?.checked_mul(self.page_size)?;
        self.db.get(off..off + self.page_size)
    }

    fn walk_btree(&self, pno: u32, visited: &mut BTreeSet<u32>, out: &mut Vec<(Option<i64>, Vec<String>)>) {
        if !visited.insert(pno) {
            return;
        }
        let Some(pg) = self.page(pno) else { return };
        let hdr = if pno == 1 { 100 } else { 0 };
        if hdr + 8 > pg.len() {
            return;
        }
        let ptype = pg[hdr];
        let cell_count = usize::from(u16::from_be_bytes([pg[hdr + 3], pg[hdr + 4]]));
        let is_interior = matches!(ptype, 0x02 | 0x05);
        let ptr_off = hdr + if is_interior { 12 } else { 8 };
        if is_interior && hdr + 12 > pg.len() {
            return;
        }

        for i in 0..cell_count {
            let p_idx = ptr_off + i * 2;
            if p_idx + 2 > pg.len() {
                break;
            }
            let c_off = usize::from(u16::from_be_bytes([pg[p_idx], pg[p_idx + 1]]));
            if c_off + 4 > pg.len() {
                continue;
            }
            match ptype {
                0x05 => {
                    let child = be_u32(&pg[c_off..c_off + 4]);
                    self.walk_btree(child, visited, out);
                }
                0x02 | 0x0a => {
                    let mut p = c_off;
                    if ptype == 0x02 {
                        self.walk_btree(be_u32(&pg[c_off..c_off + 4]), visited, out);
                        p += 4;
                    }
                    if let Some(psize) = read_varint(pg, &mut p)
                        && let Ok(psize_usize) = usize::try_from(psize)
                        && let Some(payload) = self.read_cell_payload(pg, p, psize_usize, false)
                    {
                        out.push((None, decode_record(&payload)));
                    }
                }
                0x0d => {
                    let mut p = c_off;
                    if let (Some(psize), Some(rowid)) = (read_varint(pg, &mut p), read_varint(pg, &mut p))
                        && let Ok(psize_usize) = usize::try_from(psize)
                        && let Some(payload) = self.read_cell_payload(pg, p, psize_usize, true)
                    {
                        out.push((Some(rowid), decode_record(&payload)));
                    }
                }
                _ => return,
            }
        }
        if is_interior {
            self.walk_btree(be_u32(&pg[hdr + 8..hdr + 12]), visited, out);
        }
    }

    fn read_cell_payload(&self, pg: &[u8], start: usize, psize: usize, table_leaf: bool) -> Option<Vec<u8>> {
        if psize > 4 * 1024 * 1024 {
            return None;
        }
        let u = self.usable;
        let max_local = if table_leaf { u - 35 } else { ((u - 12) * 64 / 255) - 23 };
        let min_local = ((u - 12) * 32 / 255) - 23;
        let local = if psize <= max_local {
            psize
        } else {
            let k = min_local + ((psize - min_local) % (u - 4));
            if k <= max_local { k } else { min_local }
        };
        let end = start.checked_add(local)?;
        if end > pg.len() {
            return None;
        }
        let mut out = Vec::with_capacity(psize);
        out.extend_from_slice(&pg[start..end]);
        if local < psize {
            if end + 4 > pg.len() {
                return None;
            }
            let mut ov = be_u32(&pg[end..end + 4]);
            let mut hops = 0usize;
            while ov != 0 && out.len() < psize && hops < 512 {
                let op = self.page(ov)?;
                let chunk = (u - 4).min(psize - out.len());
                out.extend_from_slice(op.get(4..4 + chunk)?);
                ov = be_u32(&op[..4]);
                hops += 1;
            }
        }
        Some(out)
    }
}
