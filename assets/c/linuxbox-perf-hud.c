/* Native C11 PCBox X11 Performance HUD: single unified SSOT graph overlay, event-driven idle. */
#define _DEFAULT_SOURCE
#define _POSIX_C_SOURCE 200809L

#include "linuxbox-perf-hud-draw.h"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <sys/file.h>
#include <sys/select.h>
#include <sys/wait.h>
#include <unistd.h>

static volatile sig_atomic_t g_wakeup = 1;
static volatile sig_atomic_t g_quit = 0;
static void hud_sig_handler(int sig) { if (sig == SIGUSR1) g_wakeup = 1; else g_quit = 1; }

static void spawn_daemon_cmd(const char *arg1, const char *arg2) {
    if (fork() == 0) {
        if (arg2) execl("/usr/local/bin/linuxbox-daemon", "linuxbox-daemon", "perf-hud", arg1, arg2, (char *)NULL);
        else execl("/usr/local/bin/linuxbox-daemon", "linuxbox-daemon", "perf-hud", arg1, (char *)NULL);
        _exit(127);
    }
}

#define HUD_THEME_PATH "/etc/linuxbox/theme.json"

static int hex_nibble(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static unsigned long alloc_theme_hex(HudApp *a, const char *th, const char *key, const char *def_hex, HudXftColor *xft_c) {
    char hex[16];
    lb_json_str(th, key, hex, sizeof(hex));
    const char *src = (hex[0] == '#' && strlen(hex) == 7) ? hex : def_hex;
    int r0 = hex_nibble(src[1]), r1 = hex_nibble(src[2]);
    int g0 = hex_nibble(src[3]), g1 = hex_nibble(src[4]);
    int b0 = hex_nibble(src[5]), b1 = hex_nibble(src[6]);
    unsigned int r8 = (r0 >= 0 && r1 >= 0) ? (unsigned int)(r0 * 16 + r1) : 255u;
    unsigned int g8 = (g0 >= 0 && g1 >= 0) ? (unsigned int)(g0 * 16 + g1) : 255u;
    unsigned int b8 = (b0 >= 0 && b1 >= 0) ? (unsigned int)(b0 * 16 + b1) : 255u;
    HudXColor xc;
    memset(&xc, 0, sizeof(xc));
    if (a->x.parse_color(a->dpy, a->cmap, src, &xc) && a->x.alloc_color(a->dpy, a->cmap, &xc)) {
        if (a->xft_ok && xft_c) {
            HudRenderColor rc = {(unsigned short)(r8 * 257u), (unsigned short)(g8 * 257u), (unsigned short)(b8 * 257u), 65535};
            a->x.xft_color_alloc_value(a->dpy, a->x.default_visual(a->dpy, a->scr), a->cmap, &rc, xft_c);
        }
        return xc.pixel;
    }
    return 0;
}

static void apply_hud_theme(HudApp *a) {
    char th[1024];
    th[0] = '\0';
    (void)lb_read_small_file(HUD_THEME_PATH, th, sizeof(th));
    a->px_bg = alloc_theme_hex(a, th, "bg", "#070A10", NULL);
    a->px_panel = alloc_theme_hex(a, th, "panel", "#0D1320", NULL);
    a->px_track = alloc_theme_hex(a, th, "track", "#111A2C", NULL);
    a->px_bar = alloc_theme_hex(a, th, "accent", "#38BDF8", NULL);
    a->px_border = alloc_theme_hex(a, th, "border", "#1E293B", NULL);
    a->px_fg = alloc_theme_hex(a, th, "fg", "#F8FAFC", &a->xc_fg);
    a->px_muted = alloc_theme_hex(a, th, "muted", "#94A3B8", &a->xc_muted);
    a->px_green = alloc_theme_hex(a, th, "secondary", "#38D399", &a->xc_green);
    a->px_cyan = alloc_theme_hex(a, th, "accent", "#38BDF8", &a->xc_cyan);
    a->px_amber = alloc_theme_hex(a, th, "amber", "#FBBF24", &a->xc_amber);
    a->px_red = alloc_theme_hex(a, th, "red", "#EF4444", &a->xc_red);
}

static unsigned char scale_net_kbs(int kbs) {
    int v = (kbs < 0) ? 0 : (kbs * 100) / 4096;
    if (kbs > 0 && v < 8) v = 8;
    return (unsigned char)(v > 100 ? 100 : v);
}

static void push_sample(unsigned char *buf, int n, int val) {
    int c = (val < 0) ? 0 : (val > 100 ? 100 : val);
    if (n < HUD_HIST_MAX) { buf[n] = (unsigned char)c; return; }
    memmove(buf, buf + 1, HUD_HIST_MAX - 1);
    buf[HUD_HIST_MAX - 1] = (unsigned char)c;
}

static void push_hist(HudApp *a, const HudTelemetry *t) {
    push_sample(a->cpu_hist, a->hist_n, t->cpu_pct);
    push_sample(a->ram_hist, a->hist_n, t->ram_pct);
    push_sample(a->rx_hist, a->hist_n, scale_net_kbs(t->net_rx_kbs));
    push_sample(a->tx_hist, a->hist_n, scale_net_kbs(t->net_tx_kbs));
    if (a->hist_n < HUD_HIST_MAX) a->hist_n++;
}

static void setup_window(HudApp *a, int is_window) {
    if (a->win) { a->x.destroy_window(a->dpy, a->win); a->win = 0; }
    int sw = a->x.display_width(a->dpy, a->scr);
    int sh = a->x.display_height ? a->x.display_height(a->dpy, a->scr) : 720;
    a->scale = (sw >= 1800 && sh >= 1000) ? 125 : 100;
    unsigned int w = (unsigned int)hud_sc(a, 504);
    unsigned int h = (unsigned int)hud_sc(a, 424);
    int x = (sw > (int)w + 32) ? (sw - (int)w - 16) : 12;
    int y = hud_sc(a, is_window ? 44 : 28);
    a->w = w; a->h = h; a->cur_window = is_window;

    a->win = a->x.create_simple_window(a->dpy, a->root, x, y, w, h, 0, a->px_border, a->px_bg);
    a->x.select_input(a->dpy, a->win, HUD_MASK_EXP | HUD_MASK_BTN | HUD_MASK_CFG);
    a->x.store_name(a->dpy, a->win, "LinuxBox Performance HUD");
    HudClassHint ch = {"linuxbox-perf-hud", "LinuxBoxPerfHud"};
    a->x.set_class_hint(a->dpy, a->win, &ch);
    a->wm_delete = a->x.intern_atom(a->dpy, "WM_DELETE_WINDOW", 0);
    a->x.set_wm_protocols(a->dpy, a->win, &a->wm_delete, 1);

    HudSizeHints shints;
    memset(&shints, 0, sizeof(shints));
    shints.flags = (1L << 2) | (1L << 3);
    shints.x = x; shints.y = y; shints.width = (int)w; shints.height = (int)h;
    a->x.set_wm_normal_hints(a->dpy, a->win, &shints);

    Atom a_type = a->x.intern_atom(a->dpy, "_NET_WM_WINDOW_TYPE", 0);
    Atom a_atom = a->x.intern_atom(a->dpy, "ATOM", 0);
    Atom a_val = a->x.intern_atom(a->dpy, is_window ? "_NET_WM_WINDOW_TYPE_NORMAL" : "_NET_WM_WINDOW_TYPE_DESKTOP", 0);
    a->x.change_property(a->dpy, a->win, a_type, a_atom, 32, 0, (const unsigned char *)&a_val, 1);

    if (!is_window) {
        Atom a_motif = a->x.intern_atom(a->dpy, "_MOTIF_WM_HINTS", 0);
        unsigned long motif[5] = {2UL, 0UL, 0UL, 0UL, 0UL};
        a->x.change_property(a->dpy, a->win, a_motif, a_motif, 32, 0, (const unsigned char *)motif, 5);
        Atom a_state = a->x.intern_atom(a->dpy, "_NET_WM_STATE", 0);
        Atom states[4] = {
            a->x.intern_atom(a->dpy, "_NET_WM_STATE_STICKY", 0), a->x.intern_atom(a->dpy, "_NET_WM_STATE_BELOW", 0),
            a->x.intern_atom(a->dpy, "_NET_WM_STATE_SKIP_TASKBAR", 0), a->x.intern_atom(a->dpy, "_NET_WM_STATE_SKIP_PAGER", 0),
        };
        a->x.change_property(a->dpy, a->win, a_state, a_atom, 32, 0, (const unsigned char *)states, 4);
        HudWMHints *wm = a->x.alloc_wm_hints();
        if (wm) { wm->flags = 1L; wm->input = 0; a->x.set_wm_hints(a->dpy, a->win, wm); a->x.xfree(wm); }
    }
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
    int sw = app.x.display_width(app.dpy, app.scr);
    app.scale = (sw >= 1800) ? 125 : 100;
    if (app.x.so_xft) {
        app.font = app.x.xft_font_open_name(app.dpy, app.scr, (sw >= 1800) ? "DejaVu Sans Mono-12" : "DejaVu Sans Mono-10");
        app.font_bold = app.x.xft_font_open_name(app.dpy, app.scr, (sw >= 1800) ? "DejaVu Sans Mono:bold-12" : "DejaVu Sans Mono:bold-10");
        app.xft_ok = (app.font != NULL && app.font_bold != NULL);
    }
    apply_hud_theme(&app);

    HudTelemetry tel;
    memset(&tel, 0, sizeof(tel));
    int xfd = app.x.connection_number(app.dpy);
    time_t last_mtime = 0, last_th_mtime = 0; ino_t last_th_ino = 0; off_t last_size = -1, last_th_size = -1; int last_flag = -1;

    while (!g_quit) {
        while (waitpid(-1, NULL, WNOHANG) > 0) {}
        int dirty = (g_wakeup != 0);
        g_wakeup = 0;
        struct stat fst, jst, tst;
        if (stat(HUD_THEME_PATH, &tst) == 0 && (tst.st_ino != last_th_ino || tst.st_mtime != last_th_mtime || tst.st_size != last_th_size)) {
            last_th_ino = tst.st_ino; last_th_mtime = tst.st_mtime; last_th_size = tst.st_size;
            apply_hud_theme(&app);
            dirty = 1;
        }
        int cur_flag = (stat(HUD_FLAG_PATH, &fst) == 0);
        if (cur_flag != last_flag) { last_flag = cur_flag; dirty = 1; }
        int json_changed = (stat(HUD_JSON_PATH, &jst) == 0 && (jst.st_mtime != last_mtime || jst.st_size != last_size));
        if (json_changed) { last_mtime = jst.st_mtime; last_size = jst.st_size; dirty = 1; }

        if (dirty) {
            hud_refresh_telemetry(&tel);
            if (json_changed && tel.enabled) push_hist(&app, &tel);
            if (tel.enabled) {
                if (!app.win || app.cur_window != tel.is_window) { setup_window(&app, tel.is_window); app.mapped = 0; }
                if (!app.mapped) { app.x.map_window(app.dpy, app.win); app.mapped = 1; }
                render_hud(&app, &tel);
            } else if (app.mapped && app.win) {
                app.x.unmap_window(app.dpy, app.win); app.x.flush(app.dpy); app.mapped = 0;
            }
        }
        while (app.x.pending(app.dpy) > 0) {
            HudXEvent ev;
            app.x.next_event(app.dpy, &ev);
            if (ev.type == HUD_EV_EXPOSE || ev.type == HUD_EV_MAP_NOTIFY || ev.type == HUD_EV_REPARENT_NOTIFY) render_hud(&app, &tel);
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
        struct timeval tv = {1, 0L};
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
