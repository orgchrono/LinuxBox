/* Smooth dirty-rect C11 splash for LinuxBox (/dev/fb0 primary, /dev/tty1 fallback). */
#define _XOPEN_SOURCE 700

#include <linux/fb.h>
#include <linux/kd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/prctl.h>

#include "linuxbox-splash-util.h"

enum {
    CARD_W = 540, CARD_H = 204, SPIN_S = 68, GLYPH_W = 5, GLYPH_H = 7,
    GLYPH_SCALE = 3, TEXT_STEP = 18, BAR_W = 300, BAR_H = 6,
    BAR_Y = 158, SPIN_Y = 26,
    FB_NS = 33333333L, TTY_NS = 33333333L, POLL_FB = 6, POLL_TTY = 6,
    MIN_FB = 15, MIN_TTY = 15, MAX_FB = 600, MAX_TTY = 600
};

static volatile sig_atomic_t g_stop = 0;
static void on_sig(int s) { (void)s; g_stop = 1; }

typedef struct {
    int fd; uint8_t *map; size_t map_len;
    struct fb_var_screeninfo vi; struct fb_fix_screeninfo fi;
    uint8_t sp_edge[SPIN_S][SPIN_S], sp_ang[SPIN_S][SPIN_S];
    uint32_t cbg, trk, pill, pill_hi, sp_lut[184], card[CARD_W * CARD_H];
    uint32_t *bg_row32;
    size_t bg_row_bytes;
    uint32_t bg;
    int ox, oy, max_fill;
    uint64_t t0_ms;
} FbCtx;
static FbCtx g_fb;

static inline uint32_t pack_px(const struct fb_var_screeninfo *vi, uint8_t r, uint8_t g, uint8_t b) {
    if (vi->bits_per_pixel == 16) {
        return ((uint32_t)(r >> (8 - vi->red.length)) << vi->red.offset) |
               ((uint32_t)(g >> (8 - vi->green.length)) << vi->green.offset) |
               ((uint32_t)(b >> (8 - vi->blue.length)) << vi->blue.offset);
    }
    return ((uint32_t)r << vi->red.offset) | ((uint32_t)g << vi->green.offset) | ((uint32_t)b << vi->blue.offset) | (0xFFu << 24);
}

static inline uint32_t mix_px(const struct fb_var_screeninfo *vi, uint8_t r0, uint8_t g0, uint8_t b0,
                              uint8_t r1, uint8_t g1, uint8_t b1, uint8_t a) {
    uint8_t ia = (uint8_t)(255 - a);
    return pack_px(vi, (uint8_t)((r0 * ia + r1 * a) >> 8), (uint8_t)((g0 * ia + g1 * a) >> 8), (uint8_t)((b0 * ia + b1 * a) >> 8));
}

static void init_card(FbCtx *ctx, const char *label) {
    ctx->cbg = pack_px(&ctx->vi, 12, 18, 30);
    ctx->trk = pack_px(&ctx->vi, 24, 34, 54);
    ctx->pill = pack_px(&ctx->vi, 34, 211, 153);
    ctx->pill_hi = pack_px(&ctx->vi, 125, 249, 210);
    uint32_t bdr = pack_px(&ctx->vi, 28, 49, 76), txt = pack_px(&ctx->vi, 241, 245, 249);
    for (int d = 0; d < 184; d++) {
        uint8_t a = (uint8_t)(((184 - d) * 255) / 184);
        uint8_t cr = (d < 92) ? (uint8_t)(34 + (d * 22) / 92) : (uint8_t)(56 + ((d - 92) * 194) / 92);
        uint8_t cg = (d < 92) ? (uint8_t)(211 - (d * 22) / 92) : (uint8_t)(189 + ((d - 92) * 15) / 92);
        uint8_t cb = (d < 92) ? (uint8_t)(153 + (d * 95) / 92) : (uint8_t)(248 - ((d - 92) * 227) / 92);
        ctx->sp_lut[d] = mix_px(&ctx->vi, 12, 18, 30, cr, cg, cb, a);
    }
    for (int y = 0; y < CARD_H; y++) {
        uint32_t *row = &ctx->card[y * CARD_W], fill = (y == 0 || y == CARD_H - 1) ? bdr : ctx->cbg;
        for (int x = 0; x < CARD_W; x++) row[x] = fill;
        row[0] = bdr; row[CARD_W - 1] = bdr;
    }
    int len = (int)strlen(label);
    if (len * TEXT_STEP > CARD_W - 24) len = (CARD_W - 24) / TEXT_STEP;
    int tx0 = (CARD_W - len * TEXT_STEP) / 2;
    for (int i = 0; i < len; i++) {
        const uint8_t *cols = kFont[0].c;
        for (size_t k = 0; k < sizeof(kFont) / sizeof(kFont[0]); k++) {
            if (kFont[k].ch == label[i]) { cols = kFont[k].c; break; }
        }
        for (int cx = 0; cx < GLYPH_W; cx++) {
            for (int cy = 0; cy < GLYPH_H; cy++) if ((cols[cx] >> cy) & 1u) {
                for (int sy = 0; sy < GLYPH_SCALE; sy++) {
                    uint32_t *r = &ctx->card[(112 + cy * GLYPH_SCALE + sy) * CARD_W + tx0 + i * TEXT_STEP + cx * GLYPH_SCALE];
                    for (int sx = 0; sx < GLYPH_SCALE; sx++) r[sx] = txt;
                }
            }
        }
    }
}

static void fill_fb_bg(const FbCtx *ctx) {
    size_t bpp = ctx->vi.bits_per_pixel / 8u;
    for (uint32_t y = 0; y < ctx->vi.yres; y++) {
        uint8_t *row = ctx->map + ((size_t)(y + ctx->vi.yoffset) * ctx->fi.line_length) + ((size_t)ctx->vi.xoffset * bpp);
        if (ctx->bg_row32) {
            memcpy(row, ctx->bg_row32, ctx->bg_row_bytes);
        } else if (bpp == 4u) {
            uint32_t *p = (uint32_t *)(void *)row;
            for (uint32_t x = 0; x < ctx->vi.xres; x++) p[x] = ctx->bg;
        } else {
            uint16_t *p = (uint16_t *)(void *)row;
            for (uint32_t x = 0; x < ctx->vi.xres; x++) p[x] = (uint16_t)ctx->bg;
        }
    }
}

static int open_fb(FbCtx *ctx, const char *label) {
    const char *dev = getenv("LINUXBOX_SPLASH_FB");
    memset(ctx, 0, sizeof(*ctx));
    ctx->fd = open((dev && dev[0]) ? dev : "/dev/fb0", O_RDWR | O_CLOEXEC);
    if (ctx->fd < 0) return 0;
    if (ioctl(ctx->fd, FBIOGET_VSCREENINFO, &ctx->vi) < 0 || ioctl(ctx->fd, FBIOGET_FSCREENINFO, &ctx->fi) < 0
        || (ctx->vi.bits_per_pixel != 32 && ctx->vi.bits_per_pixel != 16)
        || ctx->vi.xres < CARD_W || ctx->vi.yres < CARD_H
        || ctx->fi.line_length < (ctx->vi.xoffset + ctx->vi.xres) * (ctx->vi.bits_per_pixel / 8u)) {
        close(ctx->fd); return 0;
    }
    size_t yv = ctx->vi.yres_virtual >= ctx->vi.yres ? (size_t)ctx->vi.yres_virtual : (size_t)ctx->vi.yres;
    ctx->map_len = ctx->fi.smem_len ? ctx->fi.smem_len : (size_t)ctx->fi.line_length * yv;
    if (((size_t)ctx->vi.yoffset + ctx->vi.yres) * ctx->fi.line_length > ctx->map_len) { close(ctx->fd); return 0; }
    ctx->map = mmap(NULL, ctx->map_len, PROT_READ | PROT_WRITE, MAP_SHARED, ctx->fd, 0);
    if (ctx->map == MAP_FAILED) { close(ctx->fd); return 0; }
    ctx->ox = ((int)ctx->vi.xres - CARD_W) / 2;
    ctx->oy = ((int)ctx->vi.yres - CARD_H) / 2;
    for (int y = 0, half = SPIN_S / 2; y < SPIN_S; y++) {
        for (int x = 0; x < SPIN_S; x++) {
            int dx = x - half, dy = y - half, d2 = dx * dx + dy * dy, r = 0;
            while ((r + 1) * (r + 1) <= d2 * 16 && r < 255) r++;
            if (r >= 84 && r <= 118) {
                int e = (r < 88) ? (r - 84) * 64 : (r > 114) ? (118 - r) * 64 : 255;
                ctx->sp_edge[y][x] = (uint8_t)e;
            }
            if (!dx && !dy) continue;
            int ax = dx < 0 ? -dx : dx, ay = dy < 0 ? -dy : dy;
            int oct = (ax >= ay) ? (ay * 32) / (ax ? ax : 1) : 64 - (ax * 32) / (ay ? ay : 1);
            int ang = (dx >= 0 && dy >= 0) ? oct : (dx < 0 && dy >= 0) ? 128 - oct : (dx < 0 && dy < 0) ? 128 + oct : 256 - oct;
            ctx->sp_ang[y][x] = (uint8_t)(ang & 255);
        }
    }
    ctx->bg = pack_px(&ctx->vi, 8, 12, 21);
    size_t bpp = ctx->vi.bits_per_pixel / 8u;
    ctx->bg_row_bytes = (size_t)ctx->vi.xres * bpp;
    ctx->bg_row32 = (bpp == 4u) ? (uint32_t *)malloc(ctx->bg_row_bytes) : NULL;
    if (ctx->bg_row32) {
        for (uint32_t x = 0; x < ctx->vi.xres; x++) ctx->bg_row32[x] = ctx->bg;
    }
    init_card(ctx, label);
    fill_fb_bg(ctx);
    return 1;
}

static void blit_rect(const FbCtx *ctx, int rx, int ry, int rw, int rh) {
    size_t bpp = ctx->vi.bits_per_pixel / 8u;
    for (int y = 0; y < rh; y++) {
        int cy = ry + y;
        uint8_t *dst = ctx->map + ((size_t)(ctx->oy + cy + (int)ctx->vi.yoffset) * ctx->fi.line_length)
            + ((size_t)(ctx->ox + rx + (int)ctx->vi.xoffset) * bpp);
        const uint32_t *src = &ctx->card[cy * CARD_W + rx];
        if (bpp == 4u) memcpy(dst, src, (size_t)rw * 4u);
        else { uint16_t *d16 = (uint16_t *)(void *)dst; for (int x = 0; x < rw; x++) d16[x] = (uint16_t)src[x]; }
    }
}

static void render_fb_frame(FbCtx *ctx, uint32_t frame, int kd_gfx, int force_full) {
    int sp_x0 = (CARD_W - SPIN_S) / 2, bx0 = (CARD_W - BAR_W) / 2;
    uint8_t head = (uint8_t)((frame * 8u) & 255u);
    uint32_t sp_trk = mix_px(&ctx->vi, 12, 18, 30, 26, 40, 64, 220);
    for (int y = 0; y < SPIN_S; y++) {
        uint32_t *dst = &ctx->card[(SPIN_Y + y) * CARD_W + sp_x0];
        for (int x = 0; x < SPIN_S; x++) {
            uint8_t e = ctx->sp_edge[y][x];
            if (!e) continue;
            uint8_t d = (uint8_t)((head - ctx->sp_ang[y][x]) & 255u);
            if (d < 184u) {
                dst[x] = (e >= 200u)
                    ? ctx->sp_lut[d]
                    : mix_px(&ctx->vi, 12, 18, 30, 34, 211, 153, (uint8_t)((e * (((184 - d) * 255) / 184)) >> 8));
            } else {
                dst[x] = sp_trk;
            }
        }
    }
    uint64_t now_ms = now_ns() / 1000000ULL;
    uint64_t elapsed = (now_ms >= ctx->t0_ms) ? (now_ms - ctx->t0_ms) : 0ULL;
    int cap = force_full ? BAR_W : (BAR_W * 92) / 100;
    int fill_w = force_full ? BAR_W : (int)(((uint64_t)BAR_W * 92ULL * elapsed) / ((elapsed + 3800ULL) * 100ULL));
    if (fill_w < 12) fill_w = 12;
    if (fill_w > cap) fill_w = cap;
    if (fill_w < ctx->max_fill) fill_w = ctx->max_fill;
    else ctx->max_fill = fill_w;
    int sheen_x = (int)((frame * 8u) % (uint32_t)(BAR_W + 72)) - 36;
    for (int y = 0; y < BAR_H; y++) {
        uint32_t *row = &ctx->card[(BAR_Y + y) * CARD_W + bx0];
        for (int x = 0; x < BAR_W; x++) {
            row[x] = (x < fill_w) ? ((!force_full && x >= sheen_x && x < sheen_x + 36) ? ctx->pill_hi : ctx->pill) : ctx->trk;
        }
    }
    int full_bg = (frame == 0u || frame == 2u || frame == 5u || frame == 10u || (!kd_gfx && (frame % 15u) == 0u));
    if (full_bg) fill_fb_bg(ctx);
    if (full_bg || force_full || frame <= 8u) blit_rect(ctx, 0, 0, CARD_W, CARD_H);
    else { blit_rect(ctx, sp_x0, SPIN_Y, SPIN_S, SPIN_S); blit_rect(ctx, bx0, BAR_Y, BAR_W, BAR_H); }
}

static void render_tty_frame(int tty_fd, const char *label, uint32_t frame, uint64_t t0_ms, int *max_fill) {
    static const char *const kSpin[] = {"/", "-", "\\", "|"};
    char bar[25], out[256];
    uint64_t now_ms = now_ns() / 1000000ULL;
    uint64_t elapsed = (now_ms >= t0_ms) ? (now_ms - t0_ms) : 0ULL;
    int fill = (int)((24ULL * 92ULL * elapsed) / ((elapsed + 3800ULL) * 100ULL));
    if (fill < 1) fill = 1;
    if (fill > 22) fill = 22;
    if (fill < *max_fill) fill = *max_fill;
    else *max_fill = fill;
    int sheen = (int)(frame % 26u);
    for (int i = 0; i < 24; i++) bar[i] = (i < fill) ? ((i == sheen) ? '>' : '=') : '-';
    bar[24] = '\0';
    int n = snprintf(out, sizeof(out), "\033[12;24H\033[36m[%.2s]\033[0m \033[1;37m%.95s...\033[0m   \033[14;26H\033[32m[%.24s]\033[0m",
                     kSpin[(frame / 3u) & 3u], label, bar);
    if (n > 0) wr_str(tty_fd, out, (size_t)n);
}

int main(int argc, char **argv) {
    if (cmdline_has_token("linuxbox.verbose=1") || !flag_absent("/etc/linuxbox/no-splash")) return 0;
    (void)prctl(PR_SET_TIMERSLACK, 50000UL, 0UL, 0UL, 0UL);
    const char *mode = (argc > 1 && (!strcmp(argv[1], "pcbox") || !strcmp(argv[1], "desktop"))) ? "pcbox" : "linuxtv";
    int is_linuxtv = strcmp(mode, "pcbox") != 0;
    struct sigaction sa = {0}; sa.sa_handler = on_sig; sigaction(SIGTERM, &sa, NULL); sigaction(SIGINT, &sa, NULL); sigaction(SIGHUP, &sa, NULL);
    const char *pid_p = getenv("LINUXBOX_SPLASH_PID");
    if (!pid_p || !pid_p[0]) pid_p = "/tmp/linuxbox-splash.pid";
    claim_pid(pid_p);

    char raw[96], folded[96], label[104];
    load_label(resolve_lang(), is_linuxtv ? "loading_linuxtv" : "loading_pcbox",
               is_linuxtv ? "Loading LinuxTV" : "Loading PCBox", raw, sizeof(raw));
    fold_utf8_ascii(raw, folded, sizeof(folded));
    snprintf(label, sizeof(label), "%.95s...", folded);

    const char *tty_p = getenv("LINUXBOX_SPLASH_TTY");
    const char *tty_dev = (tty_p && tty_p[0]) ? tty_p : "/dev/tty1";
    int tty_fd = open(tty_dev, O_RDWR | O_NOCTTY | O_NONBLOCK | O_CLOEXEC);
    if (tty_fd < 0) tty_fd = open(tty_dev, O_WRONLY | O_NONBLOCK | O_CLOEXEC);
    wr_str(tty_fd, "\033[?25l\033[2J\033[H", 13);

    int kd_gfx = 0;
    if (is_linuxtv && tty_fd >= 0 && ioctl(tty_fd, KDSETMODE, KD_GRAPHICS) == 0) kd_gfx = 1;
    int use_fb = open_fb(&g_fb, label);
    if (!use_fb && kd_gfx && tty_fd >= 0) { ioctl(tty_fd, KDSETMODE, KD_TEXT); kd_gfx = 0; }
    static const char kSplashT0[] = "/run/linuxbox-splash.t0";
    uint64_t t0_ms = load_or_init_splash_t0_ms(kSplashT0);
    g_fb.t0_ms = t0_ms;
    int tty_max_fill = 0;
    long f_ns = use_fb ? FB_NS : TTY_NS;
    uint32_t poll_n = use_fb ? POLL_FB : POLL_TTY, min_f = use_fb ? MIN_FB : MIN_TTY, max_f = use_fb ? MAX_FB : MAX_TTY;
    uint16_t kodi_port = is_linuxtv ? load_kodi_rpc_port() : 0;
    const char *mx = getenv("LINUXBOX_SPLASH_MAX_FRAMES");
    if (mx && mx[0]) { long p = strtol(mx, NULL, 10); if (p > 0 && p < 36000) max_f = (uint32_t)p; }
    int stats = getenv("LINUXBOX_SPLASH_STATS") && getenv("LINUXBOX_SPLASH_STATS")[0] == '1';

    struct timespec next_ts; clock_gettime(CLOCK_MONOTONIC, &next_ts);
    uint64_t t_prev = now_ns(), dt_max = 0, dt_sum = 0; uint32_t frame = 0, x_ready_frames = 0;
    int esc_exit = 0;
    while (!g_stop && frame < max_f) {
        if (use_fb) render_fb_frame(&g_fb, frame, kd_gfx, 0); else render_tty_frame(tty_fd, folded, frame, t0_ms, &tty_max_fill);
        frame++;
        if ((frame % poll_n) == 0) {
            if (read_esc_pressed(tty_fd)) { esc_exit = 1; break; }
            if (frame >= min_f) {
                if (flag_absent("/run/linuxbox-loading")) break;
                if (is_linuxtv) {
                    if (kodi_port > 0 && tcp_port_ready(kodi_port)) break;
                } else if (!flag_absent("/tmp/.X11-unix/X0") && frame >= 45u) {
                    x_ready_frames += poll_n;
                    if (x_ready_frames >= 120u) break;
                }
            }
        }
        next_ts.tv_nsec += f_ns;
        if (next_ts.tv_nsec >= 1000000000L) { next_ts.tv_sec += next_ts.tv_nsec / 1000000000L; next_ts.tv_nsec %= 1000000000L; }
        while (!g_stop && clock_nanosleep(CLOCK_MONOTONIC, TIMER_ABSTIME, &next_ts, NULL) == EINTR) {}
        uint64_t t_cur = now_ns(), dt = t_cur - t_prev;
        if (dt > dt_max) dt_max = dt;
        dt_sum += dt; t_prev = t_cur;
        if (dt > (uint64_t)f_ns * 3ULL) clock_gettime(CLOCK_MONOTONIC, &next_ts);
    }
    if (use_fb && !esc_exit && !g_stop) render_fb_frame(&g_fb, frame, kd_gfx, 1);
    if (kd_gfx && tty_fd >= 0) ioctl(tty_fd, KDSETMODE, KD_TEXT);
    if (esc_exit && tty_fd >= 0) wr_str(tty_fd, "\033[?25h\033[2J\033[H", 13);
    if (stats && frame > 0)
        printf("backend=%s kd_gfx=%d frames=%u avg_ms=%.2f max_ms=%.2f\n", use_fb ? "fb0" : "tty", kd_gfx, frame, (double)dt_sum / ((double)frame * 1e6), (double)dt_max / 1e6);
    if (use_fb) { free(g_fb.bg_row32); munmap(g_fb.map, g_fb.map_len); close(g_fb.fd); }
    if (tty_fd >= 0) close(tty_fd);
    if (flag_absent("/run/linuxbox-loading") || esc_exit) unlink(kSplashT0);
    unlink(pid_p);
    return 0;
}
