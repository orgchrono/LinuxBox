//! Pure FCIS graphical PNG card renderer for the unified `LINUXBOX MONITOR` HUD on `LinuxTV`.
#![forbid(unsafe_code)]

use crate::perf_hud_font_core::glyph_5x7;
use crate::png_core::encode_indexed4_png;
use crate::theme_core::{ThemePalette, parse_hex_rgb};

pub const HUD_IMG_W: usize = 540;
pub const HUD_IMG_H: usize = 448;
pub const HUD_HIST_LEN: usize = 48;

const C_BG: u8 = 0;
const C_PANEL: u8 = 1;
const C_TRACK: u8 = 2;
const C_BORDER: u8 = 3;
const C_BAR: u8 = 4;
const C_FG: u8 = 5;
const C_MUTED: u8 = 6;
const C_GREEN: u8 = 7;
const C_CYAN: u8 = 8;
const C_AMBER: u8 = 9;
const C_RED: u8 = 10;

/// Rolling 48-sample telemetry history shared by graphical PNG HUD renders.
#[derive(Debug, Clone)]
pub struct HudHistory {
    pub len: usize,
    pub cpu: [u8; HUD_HIST_LEN],
    pub ram: [u8; HUD_HIST_LEN],
    pub rx: [u8; HUD_HIST_LEN],
    pub tx: [u8; HUD_HIST_LEN],
}

impl Default for HudHistory {
    fn default() -> Self {
        Self {
            len: 0,
            cpu: [0; HUD_HIST_LEN],
            ram: [0; HUD_HIST_LEN],
            rx: [0; HUD_HIST_LEN],
            tx: [0; HUD_HIST_LEN],
        }
    }
}

fn push_slot(buf: &mut [u8; HUD_HIST_LEN], len: usize, val: u8) {
    let clamped = val.min(100);
    if len < HUD_HIST_LEN {
        buf[len] = clamped;
    } else {
        buf.copy_within(1.., 0);
        buf[HUD_HIST_LEN - 1] = clamped;
    }
}

fn scale_net_kbs(kbs: u64) -> u8 {
    let pct = ((kbs.min(8192) * 100) / 4096).min(100);
    let out = u8::try_from(pct).unwrap_or(100);
    if kbs > 0 && out < 8 { 8 } else { out }
}

impl HudHistory {
    pub fn push(&mut self, cpu_pct: u8, ram_pct: u8, rx_kbs: u64, tx_kbs: u64) {
        push_slot(&mut self.cpu, self.len, cpu_pct);
        push_slot(&mut self.ram, self.len, ram_pct);
        push_slot(&mut self.rx, self.len, scale_net_kbs(rx_kbs));
        push_slot(&mut self.tx, self.len, scale_net_kbs(tx_kbs));
        if self.len < HUD_HIST_LEN {
            self.len += 1;
        }
    }
}

/// Telemetry inputs rendered into the graphical `LINUXBOX MONITOR` PNG card.
pub struct HudImgFrame<'a> {
    pub uptime: &'a str,
    pub temp_c: Option<i64>,
    pub cpu_pct: u8,
    pub cpu_mhz: u64,
    pub gpu_mhz: u64,
    pub gpu_pct: u8,
    pub core_pcts: [u8; 4],
    pub ram_pct: u8,
    pub ram_used_mb: u64,
    pub ram_total_mb: u64,
    pub zram_pct: u8,
    pub zram_used_mb: u64,
    pub zram_total_mb: u64,
    pub vpu_active: bool,
    pub cma_free_mb: u64,
    pub cma_total_mb: u64,
    pub disk_pct: u8,
    pub disk_used_mb: u64,
    pub disk_total_mb: u64,
    pub net_iface: &'a str,
    pub net_ip: &'a str,
    pub net_rx_kbs: u64,
    pub net_tx_kbs: u64,
}

struct Canvas {
    px: Vec<u8>,
}

impl Canvas {
    fn new() -> Self { Self { px: vec![C_BG; HUD_IMG_W * HUD_IMG_H] } }

    fn put(&mut self, x: isize, y: isize, col: u8) {
        if x >= 0 && y >= 0 {
            let (ux, uy) = (x.cast_unsigned(), y.cast_unsigned());
            if ux < HUD_IMG_W && uy < HUD_IMG_H {
                self.px[uy * HUD_IMG_W + ux] = col;
            }
        }
    }

    fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, col: u8) {
        let y_end = y.saturating_add(h).min(HUD_IMG_H);
        let x_end = x.saturating_add(w).min(HUD_IMG_W);
        for yy in y..y_end {
            self.px[yy * HUD_IMG_W + x..yy * HUD_IMG_W + x_end].fill(col);
        }
    }

    fn stroke_rect(&mut self, x: usize, y: usize, w: usize, h: usize, col: u8) {
        if w == 0 || h == 0 { return; }
        self.fill_rect(x, y, w, 1, col);
        self.fill_rect(x, y + h - 1, w, 1, col);
        self.fill_rect(x, y, 1, h, col);
        self.fill_rect(x + w - 1, y, 1, h, col);
    }

    fn draw_line(&mut self, x0: isize, y0: isize, x1: isize, y1: isize, col: u8) {
        let (mut cx, mut cy) = (x0, y0);
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.put(cx, cy, col);
            if cx == x1 && cy == y1 { break; }
            let e2 = 2 * err;
            if e2 >= dy { err += dy; cx += sx; }
            if e2 <= dx { err += dx; cy += sy; }
        }
    }

    fn draw_text(&mut self, x: usize, y: usize, text: &str, col: u8, bold: bool) {
        let mut cursor = x;
        for ch in text.chars() {
            let rows = glyph_5x7(ch);
            for (ry, &mask) in rows.iter().enumerate() {
                for rx in 0..5usize {
                    if (mask >> (4 - rx)) & 1 != 0 {
                        self.fill_rect(cursor + rx * 2, y + ry * 2, 2, 2, col);
                        if bold {
                            self.fill_rect(cursor + rx * 2 + 1, y + ry * 2, 2, 2, col);
                        }
                    }
                }
            }
            cursor = cursor.saturating_add(11);
        }
    }

    fn draw_bar(&mut self, bx: usize, by: usize, bw: usize, bh: usize, pct: u8, fill: u8) {
        self.fill_rect(bx, by, bw, bh, C_TRACK);
        self.stroke_rect(bx, by, bw, bh, C_BORDER);
        let fw = ((bw.saturating_sub(2)) * usize::from(pct.min(100))) / 100;
        if fw > 0 {
            self.fill_rect(bx + 1, by + 1, fw, bh.saturating_sub(2), fill);
        }
    }

    fn draw_graph_box(&mut self, gx: usize, gy: usize, gw: usize, gh: usize) {
        self.fill_rect(gx, gy, gw, gh, C_PANEL);
        self.stroke_rect(gx, gy, gw, gh, C_BORDER);
        self.fill_rect(gx + 1, gy + gh / 2, gw.saturating_sub(2), 1, C_BORDER);
    }

    fn draw_series(&mut self, vals: &[u8; HUD_HIST_LEN], len: usize, col: u8, rect: [usize; 4]) {
        let [gx, gy, gw, gh] = rect;
        if len < 2 || gw < 10 || gh < 8 { return; }
        let base_y = isize::try_from(gy + gh - 3).unwrap_or(0);
        let span_y = isize::try_from(gh - 5).unwrap_or(1);
        let gxi = isize::try_from(gx + 1).unwrap_or(0);
        let gwi = isize::try_from(gw - 2).unwrap_or(1);
        let max_i = isize::try_from(HUD_HIST_LEN - 1).unwrap_or(47);
        for i in 1..len {
            let ii = isize::try_from(i).unwrap_or(1);
            let x0 = gxi + ((ii - 1) * gwi) / max_i;
            let x1 = gxi + (ii * gwi) / max_i;
            let y0 = base_y - (isize::from(vals[i - 1].min(100)) * span_y) / 100;
            let y1 = base_y - (isize::from(vals[i].min(100)) * span_y) / 100;
            self.draw_line(x0, y0, x1, y1, col);
            self.draw_line(x0, (y0 + 1).min(base_y), x1, (y1 + 1).min(base_y), col);
        }
    }
}

/// Renders a 4-bit indexed transparent dark-glass HUD PNG matching `PCBox` `linuxbox-perf-hud`.
#[must_use]
pub fn render_perf_hud_png(f: &HudImgFrame<'_>, h: &HudHistory, theme: &ThemePalette) -> Vec<u8> {
    let mut c = Canvas::new();
    let pad = 14usize;
    let rw = HUD_IMG_W - pad * 2;
    c.stroke_rect(0, 0, HUD_IMG_W, HUD_IMG_H, C_BORDER);
    c.fill_rect(0, 0, HUD_IMG_W, 4, C_BAR);

    let (t_col, rhs) = match f.temp_c {
        Some(t) if t >= 80 => (C_RED, format!("{} | {:>3}C", f.uptime, t)),
        Some(t) if t >= 68 => (C_AMBER, format!("{} | {:>3}C", f.uptime, t)),
        Some(t) => (C_GREEN, format!("{} | {:>3}C", f.uptime, t)),
        None => (C_GREEN, format!("{} | --C", f.uptime)),
    };
    c.draw_text(pad, 13, "LINUXBOX MONITOR", C_CYAN, true);
    let rhs_x = HUD_IMG_W - pad - rhs.len() * 11;
    c.draw_text(rhs_x, 13, &rhs, t_col, false);
    c.fill_rect(pad, 34, rw, 1, C_BORDER);

    let cpu_l = format!("CPU {:>3}% {:>4}MHz", f.cpu_pct, f.cpu_mhz);
    let gpu_r = format!("GPU {:>3}MHz {:>3}%", f.gpu_mhz, f.gpu_pct);
    c.draw_text(pad, 43, &cpu_l, C_FG, true);
    c.draw_text(HUD_IMG_W - pad - gpu_r.len() * 11, 43, &gpu_r, C_MUTED, false);
    c.draw_graph_box(pad, 62, rw, 50);
    c.draw_series(&h.cpu, h.len, C_CYAN, [pad, 62, rw, 50]);

    let core_bar_x = 104usize;
    let core_bar_w = HUD_IMG_W - core_bar_x - pad;
    for (i, &pct) in f.core_pcts.iter().enumerate() {
        let ty = 122 + i * 22;
        let lbl = format!("C{i} {pct:>3}%");
        c.draw_text(pad, ty, &lbl, C_FG, false);
        c.draw_bar(core_bar_x, ty + 1, core_bar_w, 12, pct, if pct >= 85 { C_AMBER } else { C_CYAN });
    }
    c.fill_rect(pad, 212, rw, 1, C_BORDER);

    let mem_bar_x = 250usize;
    let mem_bar_w = HUD_IMG_W - mem_bar_x - pad;
    let ram_l = format!("RAM  {:>3}% {:>4}/{:>4}M", f.ram_pct, f.ram_used_mb, f.ram_total_mb);
    c.draw_text(pad, 222, &ram_l, C_GREEN, false);
    c.draw_bar(mem_bar_x, 223, mem_bar_w, 12, f.ram_pct, C_GREEN);

    let z_l = format!("zRAM {:>3}% {:>4}/{:>4}M", f.zram_pct, f.zram_used_mb, f.zram_total_mb);
    c.draw_text(pad, 244, &z_l, C_AMBER, false);
    c.draw_bar(mem_bar_x, 245, mem_bar_w, 12, f.zram_pct, C_AMBER);
    c.draw_graph_box(pad, 264, rw, 38);
    c.draw_series(&h.ram, h.len, C_GREEN, [pad, 264, rw, 38]);

    let vpu_l = format!(
        "VPU {:<6} | CMA {:>3}/{:>3}M free",
        if f.vpu_active { "ACTIVE" } else { "IDLE" },
        f.cma_free_mb,
        f.cma_total_mb
    );
    c.draw_text(pad, 310, &vpu_l, if f.vpu_active { C_AMBER } else { C_MUTED }, false);
    c.fill_rect(pad, 330, rw, 1, C_BORDER);

    let disk_l = format!("DISK {:>3}% {:>4}/{:>4}M", f.disk_pct, f.disk_used_mb, f.disk_total_mb);
    c.draw_text(pad, 340, &disk_l, C_FG, false);
    c.draw_bar(mem_bar_x, 341, mem_bar_w, 12, f.disk_pct, C_CYAN);

    let iface = if f.net_iface.is_empty() { "--" } else { f.net_iface };
    let ip = if f.net_ip.is_empty() { "offline" } else { f.net_ip };
    let net_l = format!("NET {iface} {ip}");
    let net_r = format!("D:{:>4}K U:{:>4}K", f.net_rx_kbs, f.net_tx_kbs);
    c.draw_text(pad, 362, &net_l, C_GREEN, false);
    c.draw_text(HUD_IMG_W - pad - net_r.len() * 11, 362, &net_r, C_MUTED, false);
    c.draw_graph_box(pad, 382, rw, 48);
    c.draw_series(&h.rx, h.len, C_GREEN, [pad, 382, rw, 48]);
    c.draw_series(&h.tx, h.len, C_AMBER, [pad, 382, rw, 48]);

    let (s, tok) = (&theme.surfaces, &theme.tokens);
    let pal = [
        parse_hex_rgb(&s.bg),
        parse_hex_rgb(&s.panel),
        parse_hex_rgb(&s.track),
        parse_hex_rgb(&s.border),
        parse_hex_rgb(&tok.accent),
        parse_hex_rgb(&tok.fg),
        parse_hex_rgb(&tok.muted),
        parse_hex_rgb(&tok.secondary),
        parse_hex_rgb(&tok.accent),
        parse_hex_rgb(&tok.amber),
        parse_hex_rgb(&tok.red),
    ];
    let alpha = [235, 240, 245, 255, 255, 255, 255, 255, 255, 255, 255];
    encode_indexed4_png(HUD_IMG_W, HUD_IMG_H, &pal, &alpha, &c.px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_unified_graphical_hud_png_within_compact_budget() {
        let mut hist = HudHistory::default();
        for i in 0..16u8 {
            hist.push(10 + i * 3, 25 + i, u64::from(i) * 120, u64::from(i) * 20);
        }
        let frame = HudImgFrame {
            uptime: "UP 04:36 LD 0.70",
            temp_c: Some(64),
            cpu_pct: 28,
            cpu_mhz: 1200,
            gpu_mhz: 200,
            gpu_pct: 0,
            core_pcts: [100, 1, 10, 4],
            ram_pct: 28,
            ram_used_mb: 275,
            ram_total_mb: 970,
            zram_pct: 5,
            zram_used_mb: 24,
            zram_total_mb: 512,
            vpu_active: false,
            cma_free_mb: 96,
            cma_total_mb: 128,
            disk_pct: 46,
            disk_used_mb: 3386,
            disk_total_mb: 7300,
            net_iface: "eth0",
            net_ip: "192.168.100.21",
            net_rx_kbs: 512,
            net_tx_kbs: 32,
        };
        let png = render_perf_hud_png(&frame, &hist, &ThemePalette::default());
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 50_000 && png.len() < 150_000);
    }
}
