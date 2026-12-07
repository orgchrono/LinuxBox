/* Shared JSON & runtime file reader for linuxbox-perf-hud. */
#ifndef LINUXBOX_PERF_HUD_JSON_H
#define LINUXBOX_PERF_HUD_JSON_H

#include "linuxbox-json-util.h"
#include <sys/stat.h>

#define HUD_FLAG_PATH "/run/linuxbox-perf-hud.on"
#define HUD_MODE_PATH "/run/linuxbox-perf-hud.mode"
#define HUD_JSON_PATH "/run/linuxbox-perf-hud.json"

typedef struct {
    char cpu_meta[96], cores[96], gpu[96], vpu[96], net[96], mem[96], mode[24];
    int temp_c, cpu_pct, ram_pct, is_window, enabled;
} HudTelemetry;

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
    t->is_window = lb_read_small_file(HUD_MODE_PATH, mbuf, sizeof(mbuf)) && strstr(mbuf, "window") != NULL;

    char js[2048];
    if (!lb_read_small_file(HUD_JSON_PATH, js, sizeof(js))) {
        snprintf(t->cpu_meta, sizeof(t->cpu_meta), "CPU  waiting for sampler...");
        snprintf(t->cores, sizeof(t->cores), "C0: --%%  C1: --%%  C2: --%%  C3: --%%");
        snprintf(t->gpu, sizeof(t->gpu), "GPU  --");
        snprintf(t->vpu, sizeof(t->vpu), "VPU  IDLE");
        snprintf(t->net, sizeof(t->net), "NET  --");
        snprintf(t->mem, sizeof(t->mem), "RAM  --");
        t->temp_c = -1;
        t->cpu_pct = 0;
        t->ram_pct = 0;
        return;
    }
    lb_json_str(js, "cpu_meta", t->cpu_meta, sizeof(t->cpu_meta));
    hud_extract_cores(js, t->cores, sizeof(t->cores));
    lb_json_str(js, "gpu", t->gpu, sizeof(t->gpu));
    lb_json_str(js, "vpu", t->vpu, sizeof(t->vpu));
    lb_json_str(js, "net", t->net, sizeof(t->net));
    lb_json_str(js, "mem", t->mem, sizeof(t->mem));
    t->temp_c = lb_json_int(js, "temp_c", -1);
    t->cpu_pct = lb_json_int(js, "cpu_pct", 0);
    t->ram_pct = lb_json_int(js, "ram_pct", 0);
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
