/* Shared JSON & runtime file reader for linuxbox-perf-hud. */
#ifndef LINUXBOX_PERF_HUD_JSON_H
#define LINUXBOX_PERF_HUD_JSON_H

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#define HUD_FLAG_PATH "/run/linuxbox-perf-hud.on"
#define HUD_MODE_PATH "/run/linuxbox-perf-hud.mode"
#define HUD_JSON_PATH "/run/linuxbox-perf-hud.json"

typedef struct {
    char cpu_meta[96], cores[96], gpu[96], vpu[96], net[96], mem[96], mode[24];
    int temp_c, cpu_pct, is_window, enabled;
} HudTelemetry;

static int hud_read_small_file(const char *path, char *buf, size_t cap) {
    FILE *f = fopen(path, "r");
    if (!f) return 0;
    size_t n = fread(buf, 1, cap - 1, f);
    fclose(f);
    buf[n] = '\0';
    return (int)n;
}

static void hud_json_str(const char *js, const char *key, char *dst, size_t cap) {
    char pat[48];
    dst[0] = '\0';
    snprintf(pat, sizeof(pat), "\"%s\":\"", key);
    const char *p = strstr(js, pat);
    if (!p) return;
    p += strlen(pat);
    size_t i = 0;
    while (*p && *p != '"' && i + 1 < cap) {
        if (*p == '\\' && p[1]) {
            p++;
        }
        dst[i++] = *p++;
    }
    dst[i] = '\0';
}

static int hud_json_int(const char *js, const char *key, int fallback) {
    char pat[48];
    snprintf(pat, sizeof(pat), "\"%s\":", key);
    const char *p = strstr(js, pat);
    if (!p) return fallback;
    p += strlen(pat);
    while (*p == ' ') p++;
    if (*p == 'n') return fallback;
    return atoi(p);
}

static void hud_extract_cores(const char *js, char *dst, size_t cap) {
    dst[0] = '\0';
    const char *p = strstr(js, "\"cores\":[");
    if (!p) return;
    p += 9;
    size_t out = 0;
    int idx = 0;
    while (*p && *p != ']' && idx < 4) {
        while (*p && *p != '"' && *p != ']') p++;
        if (*p != '"') break;
        p++;
        if (idx > 0 && out + 2 < cap) {
            dst[out++] = ' ';
            dst[out++] = ' ';
        }
        while (*p && *p != '"' && out + 1 < cap) dst[out++] = *p++;
        if (*p == '"') p++;
        idx++;
    }
    dst[out] = '\0';
}

static void hud_refresh_telemetry(HudTelemetry *t) {
    struct stat st;
    t->enabled = (stat(HUD_FLAG_PATH, &st) == 0);
    char mbuf[32];
    t->is_window = hud_read_small_file(HUD_MODE_PATH, mbuf, sizeof(mbuf)) && strstr(mbuf, "window") != NULL;

    char js[2048];
    if (!hud_read_small_file(HUD_JSON_PATH, js, sizeof(js))) {
        snprintf(t->cpu_meta, sizeof(t->cpu_meta), "CPU  waiting for sampler...");
        snprintf(t->cores, sizeof(t->cores), "C0: --%%  C1: --%%  C2: --%%  C3: --%%");
        snprintf(t->gpu, sizeof(t->gpu), "GPU  --");
        snprintf(t->vpu, sizeof(t->vpu), "VPU  IDLE");
        snprintf(t->net, sizeof(t->net), "NET  --");
        snprintf(t->mem, sizeof(t->mem), "RAM  --");
        t->temp_c = -1;
        t->cpu_pct = 0;
        return;
    }
    hud_json_str(js, "cpu_meta", t->cpu_meta, sizeof(t->cpu_meta));
    hud_extract_cores(js, t->cores, sizeof(t->cores));
    hud_json_str(js, "gpu", t->gpu, sizeof(t->gpu));
    hud_json_str(js, "vpu", t->vpu, sizeof(t->vpu));
    hud_json_str(js, "net", t->net, sizeof(t->net));
    hud_json_str(js, "mem", t->mem, sizeof(t->mem));
    t->temp_c = hud_json_int(js, "temp_c", -1);
    t->cpu_pct = hud_json_int(js, "cpu_pct", 0);
}

static void hud_ascii_sanitize(const char *in, char *out, size_t cap) {
    size_t i = 0;
    const unsigned char *p = (const unsigned char *)in;
    while (*p && i + 1 < cap) {
        if (p[0] == 0xE2 && p[1] == 0x86 && p[2] == 0x93) {
            out[i++] = 'v';
            p += 3;
        } else if (p[0] == 0xE2 && p[1] == 0x86 && p[2] == 0x91) {
            out[i++] = '^';
            p += 3;
        } else if (p[0] < 0x80) {
            out[i++] = (char)*p++;
        } else {
            p++;
        }
    }
    out[i] = '\0';
}

#endif
