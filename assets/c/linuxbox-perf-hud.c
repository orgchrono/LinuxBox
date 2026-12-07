/* Native C11 PCBox X11 Performance HUD with live E16 graph window & instant wake. */
#define _POSIX_C_SOURCE 200809L

#include "linuxbox-perf-hud-json.h"
#include "linuxbox-perf-hud-x11.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <sys/file.h>
#include <sys/select.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

#define HUD_HIST_MAX 48

static volatile sig_atomic_t g_wakeup = 1;
static volatile sig_atomic_t g_quit = 0;
static void hud_sig_handler(int sig) { if (sig == SIGUSR1) g_wakeup = 1; else g_quit = 1; }

typedef struct {
    HudXApi x;
    Display *dpy;
    int scr, xft_ok, mapped, cur_window, hist_n;
    Window root, win;
    GC gc;
    Colormap cmap;
    Atom wm_delete;
    unsigned long px_bg, px_bar, px_border, px_fg, px_muted, px_green, px_cyan, px_amber, px_red;
    void *font, *font_bold;
    HudXftColor xc_fg, xc_muted, xc_green, xc_cyan, xc_amber, xc_red;
    unsigned int w, h;
    unsigned char cpu_hist[HUD_HIST_MAX], ram_hist[HUD_HIST_MAX];
    char pid_file[64];
} HudApp;

static void spawn_daemon_cmd(const char *arg1, const char *arg2) {
    if (fork() == 0) {
        if (arg2) execl("/usr/local/bin/linuxbox-daemon", "linuxbox-daemon", "perf-hud", arg1, arg2, (char *)NULL);
        else execl("/usr/local/bin/linuxbox-daemon", "linuxbox-daemon", "perf-hud", arg1, (char *)NULL);
        _exit(127);
    }
}

static unsigned long alloc_hex_color(HudApp *a, const char *hex, unsigned short r, unsigned short g, unsigned short b, HudXftColor *xft_c) {
    HudXColor xc;
    memset(&xc, 0, sizeof(xc));
    if (a->x.parse_color(a->dpy, a->cmap, hex, &xc) && a->x.alloc_color(a->dpy, a->cmap, &xc)) {
        if (a->xft_ok && xft_c) {
            HudRenderColor rc = {r, g, b, 65535};
            a->x.xft_color_alloc_value(a->dpy, a->x.default_visual(a->dpy, a->scr), a->cmap, &rc, xft_c);
        }
        return xc.pixel;
    }
    return 0;
}

static int measure_text(HudApp *a, void *font, const char *s) {
    int len = (int)strlen(s);
    if (a->xft_ok && font) {
        HudGlyphInfo gi;
        memset(&gi, 0, sizeof(gi));
        a->x.xft_text_extents_utf8(a->dpy, font, (const unsigned char *)s, len, &gi);
        return (int)gi.xOff;
    }
    return len * 7;
}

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

static void push_hist(HudApp *a, int cpu_pct, int ram_pct) {
    unsigned char c = (unsigned char)(cpu_pct < 0 ? 0 : (cpu_pct > 100 ? 100 : cpu_pct));
    unsigned char r = (unsigned char)(ram_pct < 0 ? 0 : (ram_pct > 100 ? 100 : ram_pct));
    if (a->hist_n < HUD_HIST_MAX) {
        a->cpu_hist[a->hist_n] = c;
        a->ram_hist[a->hist_n] = r;
        a->hist_n++;
    } else {
        memmove(a->cpu_hist, a->cpu_hist + 1, HUD_HIST_MAX - 1);
        memmove(a->ram_hist, a->ram_hist + 1, HUD_HIST_MAX - 1);
        a->cpu_hist[HUD_HIST_MAX - 1] = c;
        a->ram_hist[HUD_HIST_MAX - 1] = r;
    }
}

static void draw_graph_series(HudApp *a, Drawable target, const unsigned char *vals, unsigned long px, int gx, int gy, int gw, int gh) {
    if (a->hist_n < 2) return;
    a->x.set_foreground(a->dpy, a->gc, px);
    for (int i = 1; i < a->hist_n; i++) {
        int x0 = gx + ((i - 1) * gw) / (HUD_HIST_MAX - 1);
        int x1 = gx + (i * gw) / (HUD_HIST_MAX - 1);
        int y0 = gy + gh - (vals[i - 1] * gh) / 100;
        int y1 = gy + gh - (vals[i] * gh) / 100;
        a->x.draw_line(a->dpy, target, a->gc, x0, y0, x1, y1);
        a->x.draw_line(a->dpy, target, a->gc, x0, y0 + 1, x1, y1 + 1);
    }
}

static void setup_window(HudApp *a, int is_window) {
    if (a->win) { a->x.destroy_window(a->dpy, a->win); a->win = 0; }
    int sw = a->x.display_width(a->dpy, a->scr);
    unsigned int w = is_window ? 460u : ((sw > 1280) ? 1232u : (unsigned int)((sw > 96) ? (sw - 32) : 640));
    unsigned int h = is_window ? 210u : 62u;
    int x = is_window ? (sw > 500 ? sw - 490 : 16) : (sw - (int)w) / 2;
    int y = is_window ? 42 : 4;
    a->w = w; a->h = h; a->cur_window = is_window;

    a->win = a->x.create_simple_window(a->dpy, a->root, x, y, w, h, 0, a->px_border, a->px_bg);
    a->x.select_input(a->dpy, a->win, HUD_MASK_EXP | HUD_MASK_BTN | HUD_MASK_CFG);
    a->x.store_name(a->dpy, a->win, "LinuxBox Performance HUD");
    HudClassHint ch = {"linuxbox-perf-hud", "LinuxBoxPerfHud"};
    a->x.set_class_hint(a->dpy, a->win, &ch);
    a->wm_delete = a->x.intern_atom(a->dpy, "WM_DELETE_WINDOW", 0);
    a->x.set_wm_protocols(a->dpy, a->win, &a->wm_delete, 1);

    HudSizeHints sh;
    memset(&sh, 0, sizeof(sh));
    sh.flags = (1L << 2) | (1L << 3);
    sh.x = x; sh.y = y; sh.width = (int)w; sh.height = (int)h;
    a->x.set_wm_normal_hints(a->dpy, a->win, &sh);

    Atom a_type = a->x.intern_atom(a->dpy, "_NET_WM_WINDOW_TYPE", 0);
    Atom a_atom = a->x.intern_atom(a->dpy, "ATOM", 0);
    Atom a_val = a->x.intern_atom(a->dpy, is_window ? "_NET_WM_WINDOW_TYPE_NORMAL" : "_NET_WM_WINDOW_TYPE_DOCK", 0);
    a->x.change_property(a->dpy, a->win, a_type, a_atom, 32, 0, (const unsigned char *)&a_val, 1);

    if (!is_window) {
        Atom a_card = a->x.intern_atom(a->dpy, "CARDINAL", 0);
        unsigned long strut[12] = {0, 0, 68, 0, 0, 0, 0, 0, (unsigned long)x, (unsigned long)(x + (int)w - 1), 0, 0};
        a->x.change_property(a->dpy, a->win, a->x.intern_atom(a->dpy, "_NET_WM_STRUT_PARTIAL", 0), a_card, 32, 0, (const unsigned char *)strut, 12);
        a->x.change_property(a->dpy, a->win, a->x.intern_atom(a->dpy, "_NET_WM_STRUT", 0), a_card, 32, 0, (const unsigned char *)strut, 4);
        Atom a_motif = a->x.intern_atom(a->dpy, "_MOTIF_WM_HINTS", 0);
        unsigned long motif[5] = {2UL, 0UL, 0UL, 0UL, 0UL};
        a->x.change_property(a->dpy, a->win, a_motif, a_motif, 32, 0, (const unsigned char *)motif, 5);
        Atom a_state = a->x.intern_atom(a->dpy, "_NET_WM_STATE", 0);
        Atom states[4] = {
            a->x.intern_atom(a->dpy, "_NET_WM_STATE_STICKY", 0), a->x.intern_atom(a->dpy, "_NET_WM_STATE_ABOVE", 0),
            a->x.intern_atom(a->dpy, "_NET_WM_STATE_SKIP_TASKBAR", 0), a->x.intern_atom(a->dpy, "_NET_WM_STATE_SKIP_PAGER", 0),
        };
        a->x.change_property(a->dpy, a->win, a_state, a_atom, 32, 0, (const unsigned char *)states, 4);
        HudWMHints *wm = a->x.alloc_wm_hints();
        if (wm) { wm->flags = 1L; wm->input = 0; a->x.set_wm_hints(a->dpy, a->win, wm); a->x.xfree(wm); }
    }
}

static void render_hud(HudApp *a, const HudTelemetry *t) {
    if (!a->win || !a->mapped) return;
    unsigned int depth = (unsigned int)a->x.default_depth(a->dpy, a->scr);
    Pixmap buf = a->x.create_pixmap(a->dpy, a->win, a->w, a->h, depth);
    Drawable target = buf ? buf : a->win;
    void *xft_draw = a->xft_ok ? a->x.xft_draw_create(a->dpy, target, a->x.default_visual(a->dpy, a->scr), a->cmap) : NULL;

    a->x.set_foreground(a->dpy, a->gc, a->px_bg);
    a->x.fill_rectangle(a->dpy, target, a->gc, 0, 0, a->w, a->h);
    a->x.set_foreground(a->dpy, a->gc, a->px_border);
    a->x.draw_rectangle(a->dpy, target, a->gc, 0, 0, a->w - 1, a->h - 1);
    a->x.set_foreground(a->dpy, a->gc, a->px_bar);
    a->x.fill_rectangle(a->dpy, target, a->gc, 0, 0, a->w, 3);

    const HudXftColor *cpu_xc = (t->temp_c >= 80) ? &a->xc_red : ((t->temp_c >= 70) ? &a->xc_amber : &a->xc_fg);
    unsigned long cpu_px = (t->temp_c >= 80) ? a->px_red : ((t->temp_c >= 70) ? a->px_amber : a->px_fg);
    int vpu_hot = strstr(t->vpu, "HW ACTIVE") != NULL;

    if (a->cur_window) {
        draw_txt(a, target, xft_draw, a->font_bold, &a->xc_green, a->px_green, 12, 22, "PCBOX GRAPH HUD  [LMB: Dock | RMB: Hide]");
        draw_txt(a, target, xft_draw, a->font, cpu_xc, cpu_px, 12, 44, t->cpu_meta);
        draw_txt(a, target, xft_draw, a->font, &a->xc_cyan, a->px_cyan, 12, 63, t->cores);
        draw_txt(a, target, xft_draw, a->font, &a->xc_fg, a->px_fg, 12, 82, t->gpu);
        draw_txt(a, target, xft_draw, a->font, vpu_hot ? &a->xc_amber : &a->xc_muted, vpu_hot ? a->px_amber : a->px_muted, 12, 101, t->mem);
        int gx = 12, gy = 116, gw = (int)a->w - 24, gh = (int)a->h - 130;
        if (gw > 60 && gh > 24) {
            a->x.set_foreground(a->dpy, a->gc, a->px_border);
            a->x.draw_rectangle(a->dpy, target, a->gc, gx, gy, (unsigned int)gw, (unsigned int)gh);
            draw_graph_series(a, target, a->cpu_hist, a->px_cyan, gx + 1, gy + 1, gw - 2, gh - 2);
            draw_graph_series(a, target, a->ram_hist, a->px_green, gx + 1, gy + 1, gw - 2, gh - 2);
            draw_txt(a, target, xft_draw, a->font, &a->xc_cyan, a->px_cyan, gx + 6, gy + 15, "CPU%");
            draw_txt(a, target, xft_draw, a->font, &a->xc_green, a->px_green, gx + 54, gy + 15, "RAM%");
            draw_txt(a, target, xft_draw, a->font, &a->xc_muted, a->px_muted, gx + 108, gy + 15, t->net);
        }
    } else {
        draw_txt(a, target, xft_draw, a->font_bold, &a->xc_green, a->px_green, 12, 23, "PCBOX HUD");
        draw_txt(a, target, xft_draw, a->font, cpu_xc, cpu_px, 118, 23, t->cpu_meta);
        draw_txt(a, target, xft_draw, a->font, &a->xc_cyan, a->px_cyan, (int)(a->w * 34 / 100), 23, t->cores);
        int gw = measure_text(a, a->font, t->gpu);
        draw_txt(a, target, xft_draw, a->font, &a->xc_fg, a->px_fg, (int)a->w - gw - 14, 23, t->gpu);
        draw_txt(a, target, xft_draw, a->font, vpu_hot ? &a->xc_amber : &a->xc_cyan, vpu_hot ? a->px_amber : a->px_cyan, 12, 48, t->vpu);
        draw_txt(a, target, xft_draw, a->font, &a->xc_green, a->px_green, (int)(a->w * 34 / 100), 48, t->net);
        int mw = measure_text(a, a->font, t->mem);
        draw_txt(a, target, xft_draw, a->font, &a->xc_muted, a->px_muted, (int)a->w - mw - 14, 48, t->mem);
    }

    if (xft_draw) a->x.xft_draw_destroy(xft_draw);
    if (buf) { a->x.copy_area(a->dpy, buf, a->win, a->gc, 0, 0, a->w, a->h, 0, 0); a->x.free_pixmap(a->dpy, buf); }
    a->x.flush(a->dpy);
}

static void arm_runtime(HudApp *a) {
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = hud_sig_handler;
    int sigs[4] = {SIGUSR1, SIGTERM, SIGINT, SIGHUP};
    for (int i = 0; i < 4; i++) sigaction(sigs[i], &sa, NULL);
    const char *primary = "/run/linuxbox-perf-hud.pid", *fallback = "/tmp/linuxbox-perf-hud.pid", *chosen = primary;
    int fd = open(primary, O_WRONLY | O_CREAT | O_TRUNC, 0644);
    if (fd < 0) { fd = open(fallback, O_WRONLY | O_CREAT | O_TRUNC, 0644); chosen = fallback; }
    if (fd >= 0) {
        char pbuf[32];
        int plen = snprintf(pbuf, sizeof(pbuf), "%ld\n", (long)getpid());
        if (plen > 0 && write(fd, pbuf, (size_t)plen) == plen) snprintf(a->pid_file, sizeof(a->pid_file), "%s", chosen);
        close(fd);
    }
}

int main(void) {
    int lock_fd = open("/tmp/linuxbox-perf-hud.lock", O_CREAT | O_RDWR, 0600);
    if (lock_fd >= 0 && flock(lock_fd, LOCK_EX | LOCK_NB) != 0) { close(lock_fd); return 0; }
    HudApp app;
    memset(&app, 0, sizeof(app));
    if (!hud_load_xapi(&app.x)) { if (lock_fd >= 0) close(lock_fd); return 0; }
    for (int i = 0; i < 15 && !app.dpy; i++) {
        app.dpy = app.x.open_display(NULL);
        if (!app.dpy) { struct timeval retry_tv = {0, 150000L}; select(0, NULL, NULL, NULL, &retry_tv); }
    }
    if (!app.dpy) { if (lock_fd >= 0) close(lock_fd); return 0; }

    arm_runtime(&app);
    app.scr = app.x.default_screen(app.dpy);
    app.root = app.x.root_window(app.dpy, app.scr);
    app.cmap = app.x.default_colormap(app.dpy, app.scr);
    app.gc = app.x.create_gc(app.dpy, app.root, 0, NULL);
    if (app.x.so_xft) {
        app.font = app.x.xft_font_open_name(app.dpy, app.scr, "DejaVu Sans Mono-10");
        app.font_bold = app.x.xft_font_open_name(app.dpy, app.scr, "DejaVu Sans Bold-10");
        app.xft_ok = (app.font != NULL && app.font_bold != NULL);
    }
    app.px_bg = alloc_hex_color(&app, "#070A10", 1799, 2570, 4112, NULL);
    app.px_bar = alloc_hex_color(&app, "#38BDF8", 14392, 48573, 63736, NULL);
    app.px_border = alloc_hex_color(&app, "#1E293B", 7710, 10537, 15163, NULL);
    app.px_fg = alloc_hex_color(&app, "#F8FAFC", 63736, 64250, 64764, &app.xc_fg);
    app.px_muted = alloc_hex_color(&app, "#94A3B8", 38036, 41891, 47288, &app.xc_muted);
    app.px_green = alloc_hex_color(&app, "#38D399", 14392, 54227, 39321, &app.xc_green);
    app.px_cyan = alloc_hex_color(&app, "#38BDF8", 14392, 48573, 63736, &app.xc_cyan);
    app.px_amber = alloc_hex_color(&app, "#FBBF24", 64507, 49087, 9252, &app.xc_amber);
    app.px_red = alloc_hex_color(&app, "#EF4444", 61423, 17476, 17476, &app.xc_red);

    HudTelemetry tel;
    memset(&tel, 0, sizeof(tel));
    int xfd = app.x.connection_number(app.dpy);
    time_t last_mtime = 0; off_t last_size = -1;

    while (!g_quit) {
        while (waitpid(-1, NULL, WNOHANG) > 0) {}
        int dirty = (g_wakeup != 0);
        g_wakeup = 0;
        struct stat jst;
        int json_changed = (stat(HUD_JSON_PATH, &jst) == 0 && (jst.st_mtime != last_mtime || jst.st_size != last_size));
        if (json_changed) { last_mtime = jst.st_mtime; last_size = jst.st_size; dirty = 1; }
        hud_refresh_telemetry(&tel);
        if (json_changed && tel.enabled) push_hist(&app, tel.cpu_pct, tel.ram_pct);
        if (tel.enabled) {
            if (!app.win || app.cur_window != tel.is_window) { setup_window(&app, tel.is_window); app.mapped = 0; dirty = 1; }
            if (!app.mapped) { app.x.map_window(app.dpy, app.win); app.mapped = 1; dirty = 1; }
            if (dirty) render_hud(&app, &tel);
        } else if (app.mapped && app.win) {
            app.x.unmap_window(app.dpy, app.win); app.x.flush(app.dpy); app.mapped = 0;
        }
        while (app.x.pending(app.dpy) > 0) {
            HudXEvent ev;
            app.x.next_event(app.dpy, &ev);
            if (ev.type == HUD_EV_EXPOSE) render_hud(&app, &tel);
            else if (ev.type == HUD_EV_CONFIGURE && ev.xconfigure.width > 120 && ev.xconfigure.height > 20) {
                app.w = (unsigned int)ev.xconfigure.width; app.h = (unsigned int)ev.xconfigure.height; render_hud(&app, &tel);
            } else if (ev.type == HUD_EV_BUTTON_PRESS) {
                if (ev.xbutton.button == 3) spawn_daemon_cmd("off", NULL);
                else if (ev.xbutton.button == 1) spawn_daemon_cmd("mode", "toggle");
            } else if (ev.type == HUD_EV_CLIENT_MESSAGE && (Atom)ev.xclient.data.l[0] == app.wm_delete) {
                spawn_daemon_cmd("off", NULL);
            }
        }
        fd_set fds; FD_ZERO(&fds); FD_SET(xfd, &fds);
        struct timeval tv = {0, 100000L};
        if (select(xfd + 1, &fds, NULL, NULL, &tv) < 0 && errno != EINTR) break;
    }
    if (app.pid_file[0]) remove(app.pid_file);
    if (lock_fd >= 0) close(lock_fd);
    if (app.win) app.x.destroy_window(app.dpy, app.win);
    if (app.font) app.x.xft_font_close(app.dpy, app.font);
    if (app.font_bold) app.x.xft_font_close(app.dpy, app.font_bold);
    app.x.free_gc(app.dpy, app.gc); app.x.close_display(app.dpy);
    if (app.x.so_xft) dlclose(app.x.so_xft);
    if (app.x.so_x11) dlclose(app.x.so_x11);
    return 0;
}
