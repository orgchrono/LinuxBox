/* LinuxBox C11 atomic PPM CyberDark ambient wallpaper generator for PCBox. */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static int clamp_dim(const char *arg, int fallback) {
    if (!arg || !arg[0]) return fallback;
    char *end = NULL;
    long val = strtol(arg, &end, 10);
    if (end == arg || *end != '\0') return fallback;
    if (val < 64) return 64;
    if (val > 3840) return 3840;
    return (int)val;
}

int main(int argc, char **argv) {
    if (argc < 2 || !argv[1] || !argv[1][0]) {
        fprintf(stderr, "Usage: %s <output.ppm> [width] [height]\n", argc > 0 ? argv[0] : "linuxbox-wallpaper");
        return 2;
    }

    const char *out_path = argv[1];
    int width = argc >= 3 ? clamp_dim(argv[2], 1280) : 1280;
    int height = argc >= 4 ? clamp_dim(argv[3], 720) : 720;
    size_t row_bytes = (size_t)width * 3u;
    unsigned char *row = malloc(row_bytes);
    if (!row) {
        fprintf(stderr, "Out of memory allocating %zu bytes\n", row_bytes);
        return 1;
    }

    size_t tmp_cap = strlen(out_path) + 32u;
    char *tmp_path = malloc(tmp_cap);
    if (!tmp_path) { free(row); return 1; }
    snprintf(tmp_path, tmp_cap, "%s.tmp.%ld", out_path, (long)getpid());

    FILE *fp = fopen(tmp_path, "wb");
    if (!fp) {
        perror("fopen");
        free(tmp_path); free(row); return 1;
    }

    int err = (fprintf(fp, "P6\n%d %d\n255\n", width, height) < 0);
    for (int y = 0; y < height && !err; y++) {
        int dy = y - height / 3;
        for (int x = 0; x < width; x++) {
            int dx = x - (width * 3) / 5;
            long dist_sq = (long)dx * dx + (long)dy * dy;
            long norm_sq = ((long)width * width + (long)height * height) / 3L;
            int glow = dist_sq < norm_sq ? (int)(((norm_sq - dist_sq) * 24L) / norm_sq) : 0;
            int r = 7 + (y * 7) / height + glow / 3;
            int g = 12 + (x * 16) / width + (y * 12) / height + glow;
            int b = 22 + (x * 26) / width + (y * 22) / height + (glow * 3) / 2;
            if ((x % 48) == 0 || (y % 48) == 0) {
                r += 4; g += 8; b += 13;
            }
            if (r > 255) r = 255;
            if (g > 255) g = 255;
            if (b > 255) b = 255;
            size_t idx = (size_t)x * 3u;
            row[idx] = (unsigned char)r;
            row[idx + 1u] = (unsigned char)g;
            row[idx + 2u] = (unsigned char)b;
        }
        if (fwrite(row, 1u, row_bytes, fp) != row_bytes) err = 1;
    }

    free(row);
    if (fclose(fp) != 0) err = 1;
    if (!err && rename(tmp_path, out_path) != 0) { perror("rename"); err = 1; }
    if (err) unlink(tmp_path);
    free(tmp_path);
    return err ? 1 : 0;
}
