/* Pure X11/Xft double-buffered graph & fixed-width bar renderer for linuxbox-perf-hud. */
#ifndef LINUXBOX_PERF_HUD_DRAW_H
#define LINUXBOX_PERF_HUD_DRAW_H

#include "linuxbox-perf-hud-json.h"
#include "linuxbox-perf-hud-x11.h"

#define HUD_HIST_MAX 48

typedef struct {
    HudXApi x;
    Display *dpy;
    int scr, xft_ok, mapped, cur_window, hist_n, scale;
    Window root, win;
    GC gc;
    Colormap cmap;
    Atom wm_delete;
    unsigned long px_bg, px_panel, px_bar, px_border, px_track, px_fg, px_muted, px_green, px_cyan, px_amber, px_red;
    void *font, *font_bold;
    HudXftColor xc_fg, xc_muted, xc_green, xc_cyan, xc_amber, xc_red;
    unsigned int w, h;
    unsigned char cpu_hist[HUD_HIST_MAX], ram_hist[HUD_HIST_MAX], rx_hist[HUD_HIST_MAX], tx_hist[HUD_HIST_MAX];
    char pid_file[64];
} HudApp;

static int hud_sc(const HudApp *a, int v) { return (v * a->scale + 50) / 100; }

static void draw_txt(HudApp *a, Drawable target, void *xft_draw, void *font, const HudXftColor *xft_c, unsigned long px, int x, int y, const char *s) {
    if (a->xft_ok && xft_draw && font) {
        a->x.xft_draw_string_utf8(xft_draw, xft_c, font, x, y, (const unsigned char *)s, (int)strlen(s));
    } else {
        char safe[128];
        hud_ascii_sanitize(s, safe, sizeof(safe));
        a->x.set_foreground(a->dpy, a->gc, px);
        a->x.draw_string(a->dpy, target, a->gc, x, y, safe, (int)strlen(safe));
    }
}

static void draw_fixed_bar(HudApp *a, Drawable target, int bx, int by, int bw, int bh, int pct, unsigned long fill_px) {
    int p = (pct < 0) ? 0 : ((pct > 100) ? 100 : pct);
    a->x.set_foreground(a->dpy, a->gc, a->px_track);
    a->x.fill_rectangle(a->dpy, target, a->gc, bx, by, (unsigned int)bw, (unsigned int)bh);
    a->x.set_foreground(a->dpy, a->gc, a->px_border);
    a->x.draw_rectangle(a->dpy, target, a->gc, bx, by, (unsigned int)bw - 1u, (unsigned int)bh - 1u);
    int fw = ((bw - 2) * p) / 100;
    if (fw > 0) {
        a->x.set_foreground(a->dpy, a->gc, fill_px);
        a->x.fill_rectangle(a->dpy, target, a->gc, bx + 1, by + 1, (unsigned int)fw, (unsigned int)(bh - 2));
    }
}

static void draw_graph_box(HudApp *a, Drawable target, int gx, int gy, int gw, int gh) {
    a->x.set_foreground(a->dpy, a->gc, a->px_panel);
    a->x.fill_rectangle(a->dpy, target, a->gc, gx, gy, (unsigned int)gw, (unsigned int)gh);
    a->x.set_foreground(a->dpy, a->gc, a->px_border);
    a->x.draw_rectangle(a->dpy, target, a->gc, gx, gy, (unsigned int)gw - 1u, (unsigned int)gh - 1u);
    a->x.draw_line(a->dpy, target, a->gc, gx + 1, gy + gh / 2, gx + gw - 2, gy + gh / 2);
}

static void draw_graph_series(HudApp *a, Drawable target, const unsigned char *vals, unsigned long px, int gx, int gy, int gw, int gh) {
    if (a->hist_n < 2 || gw < 10 || gh < 8) return;
    a->x.set_foreground(a->dpy, a->gc, px);
    int base_y = gy + gh - 2;
    int span_y = gh - 4;
    for (int i = 1; i < a->hist_n; i++) {
        int x0 = gx + 1 + ((i - 1) * (gw - 2)) / (HUD_HIST_MAX - 1);
        int x1 = gx + 1 + (i * (gw - 2)) / (HUD_HIST_MAX - 1);
        int y0 = base_y - (vals[i - 1] * span_y) / 100;
        int y1 = base_y - (vals[i] * span_y) / 100;
        a->x.draw_line(a->dpy, target, a->gc, x0, y0, x1, y1);
        if (y0 + 1 <= base_y && y1 + 1 <= base_y) a->x.draw_line(a->dpy, target, a->gc, x0, y0 + 1, x1, y1 + 1);
    }
}

static void draw_divider(HudApp *a, Drawable target, int y) {
    a->x.set_foreground(a->dpy, a->gc, a->px_border);
    a->x.draw_line(a->dpy, target, a->gc, hud_sc(a, 12), y, (int)a->w - hud_sc(a, 12), y);
}

static void render_hud(HudApp *a, const HudTelemetry *t) {
    if (!a->win || !a->mapped) return;
    unsigned int depth = (unsigned int)a->x.default_depth(a->dpy, a->scr);
    Pixmap buf = a->x.create_pixmap(a->dpy, a->win, a->w, a->h, depth);
    Drawable target = buf ? buf : a->win;
    void *xd = a->xft_ok ? a->x.xft_draw_create(a->dpy, target, a->x.default_visual(a->dpy, a->scr), a->cmap) : NULL;

    a->x.set_foreground(a->dpy, a->gc, a->px_bg);
    a->x.fill_rectangle(a->dpy, target, a->gc, 0, 0, a->w, a->h);
    a->x.set_foreground(a->dpy, a->gc, a->px_border);
    a->x.draw_rectangle(a->dpy, target, a->gc, 0, 0, a->w - 1u, a->h - 1u);
    a->x.set_foreground(a->dpy, a->gc, a->px_bar);
    a->x.fill_rectangle(a->dpy, target, a->gc, 0, 0, a->w, (unsigned int)hud_sc(a, 4));

    int pad = hud_sc(a, 14);
    int rw = (int)a->w - pad * 2;
    const HudXftColor *tmp_xc = (t->temp_c >= 80) ? &a->xc_red : ((t->temp_c >= 68) ? &a->xc_amber : &a->xc_green);
    unsigned long tmp_px = (t->temp_c >= 80) ? a->px_red : ((t->temp_c >= 68) ? a->px_amber : a->px_green);
    char line[128], rhs[96];

    snprintf(line, sizeof(line), "LINUXBOX MONITOR");
    draw_txt(a, target, xd, a->font_bold, &a->xc_cyan, a->px_cyan, pad, hud_sc(a, 24), line);
    if (t->temp_c >= 0) snprintf(rhs, sizeof(rhs), "%s | %3dC", t->uptime, t->temp_c);
    else snprintf(rhs, sizeof(rhs), "%s | --C", t->uptime);
    draw_txt(a, target, xd, a->font, tmp_xc, tmp_px, (int)a->w - pad - hud_sc(a, 240), hud_sc(a, 24), rhs);
    draw_divider(a, target, hud_sc(a, 34));

    snprintf(line, sizeof(line), "CPU %3d%%  %4dMHz", t->cpu_pct, t->cpu_mhz);
    draw_txt(a, target, xd, a->font_bold, &a->xc_fg, a->px_fg, pad, hud_sc(a, 54), line);
    snprintf(rhs, sizeof(rhs), "GPU %3dMHz %3d%%", t->gpu_mhz, t->gpu_pct);
    draw_txt(a, target, xd, a->font, &a->xc_muted, a->px_muted, (int)a->w - pad - hud_sc(a, 164), hud_sc(a, 54), rhs);
    draw_graph_box(a, target, pad, hud_sc(a, 62), rw, hud_sc(a, 48));
    draw_graph_series(a, target, a->cpu_hist, a->px_cyan, pad, hud_sc(a, 62), rw, hud_sc(a, 48));

    int core_bx = hud_sc(a, 114), core_bw = (int)a->w - core_bx - pad, bar_h = hud_sc(a, 11);
    for (int i = 0; i < 4; i++) {
        int ty = hud_sc(a, 130 + i * 21);
        snprintf(line, sizeof(line), "C%d %3d%%", i, t->core_pcts[i]);
        unsigned long bar_px = (t->core_pcts[i] >= 85) ? a->px_amber : a->px_cyan;
        draw_txt(a, target, xd, a->font, &a->xc_fg, a->px_fg, pad, ty, line);
        draw_fixed_bar(a, target, core_bx, ty - bar_h + hud_sc(a, 1), core_bw, bar_h, t->core_pcts[i], bar_px);
    }
    draw_divider(a, target, hud_sc(a, 206));

    int mem_bx = hud_sc(a, 248), mem_bw = (int)a->w - mem_bx - pad;
    snprintf(line, sizeof(line), "RAM  %3d%% %4d/%4dM", t->ram_pct, t->ram_used_mb, t->ram_total_mb);
    draw_txt(a, target, xd, a->font, &a->xc_green, a->px_green, pad, hud_sc(a, 226), line);
    draw_fixed_bar(a, target, mem_bx, hud_sc(a, 216), mem_bw, bar_h, t->ram_pct, a->px_green);

    snprintf(line, sizeof(line), "zRAM %3d%% %4d/%4dM", t->zram_pct, t->zram_used_mb, t->zram_total_mb);
    draw_txt(a, target, xd, a->font, &a->xc_amber, a->px_amber, pad, hud_sc(a, 247), line);
    draw_fixed_bar(a, target, mem_bx, hud_sc(a, 237), mem_bw, bar_h, t->zram_pct, a->px_amber);

    draw_graph_box(a, target, pad, hud_sc(a, 255), rw, hud_sc(a, 36));
    draw_graph_series(a, target, a->ram_hist, a->px_green, pad, hud_sc(a, 255), rw, hud_sc(a, 36));

    snprintf(line, sizeof(line), "VPU %-6s | CMA %3d/%3dM free", t->vpu_active ? "ACTIVE" : "IDLE", t->cma_free_mb, t->cma_total_mb);
    draw_txt(a, target, xd, a->font, t->vpu_active ? &a->xc_amber : &a->xc_muted, t->vpu_active ? a->px_amber : a->px_muted, pad, hud_sc(a, 311), line);
    draw_divider(a, target, hud_sc(a, 321));

    snprintf(line, sizeof(line), "DISK %3d%% %4d/%4dM", t->disk_pct, t->disk_used_mb, t->disk_total_mb);
    draw_txt(a, target, xd, a->font, &a->xc_fg, a->px_fg, pad, hud_sc(a, 341), line);
    draw_fixed_bar(a, target, mem_bx, hud_sc(a, 331), mem_bw, bar_h, t->disk_pct, a->px_cyan);

    snprintf(line, sizeof(line), "NET %-5s %-14s", t->net_iface[0] ? t->net_iface : "--", t->net_ip[0] ? t->net_ip : "offline");
    draw_txt(a, target, xd, a->font, &a->xc_green, a->px_green, pad, hud_sc(a, 363), line);
    snprintf(rhs, sizeof(rhs), "D:%4dK U:%4dK", t->net_rx_kbs, t->net_tx_kbs);
    draw_txt(a, target, xd, a->font, &a->xc_muted, a->px_muted, (int)a->w - pad - hud_sc(a, 154), hud_sc(a, 363), rhs);
    draw_graph_box(a, target, pad, hud_sc(a, 371), rw, hud_sc(a, 36));
    draw_graph_series(a, target, a->rx_hist, a->px_green, pad, hud_sc(a, 371), rw, hud_sc(a, 36));
    draw_graph_series(a, target, a->tx_hist, a->px_amber, pad, hud_sc(a, 371), rw, hud_sc(a, 36));

    if (xd) a->x.xft_draw_destroy(xd);
    if (buf) { a->x.copy_area(a->dpy, buf, a->win, a->gc, 0, 0, a->w, a->h, 0, 0); a->x.free_pixmap(a->dpy, buf); }
    a->x.flush(a->dpy);
}

#endif
