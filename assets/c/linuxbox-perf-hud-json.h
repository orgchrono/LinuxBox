/* Shared JSON & runtime file reader for unified SSOT linuxbox-perf-hud. */
#ifndef LINUXBOX_PERF_HUD_JSON_H
#define LINUXBOX_PERF_HUD_JSON_H

#include "linuxbox-json-util.h"
#include <sys/stat.h>

#define HUD_FLAG_PATH "/run/linuxbox-perf-hud.on"
#define HUD_MODE_PATH "/run/linuxbox-perf-hud.mode"
#define HUD_JSON_PATH "/run/linuxbox-perf-hud.json"

typedef struct {
    char uptime[48], net_iface[24], net_ip[32];
    int temp_c, cpu_pct, cpu_mhz, ram_pct, zram_pct, gpu_mhz, gpu_pct, vpu_active, disk_pct;
    int core_pcts[4];
    int ram_used_mb, ram_total_mb, zram_used_mb, zram_total_mb;
    int cma_free_mb, cma_total_mb, disk_used_mb, disk_total_mb;
    int net_rx_kbs, net_tx_kbs;
    int is_window, enabled;
} HudTelemetry;

static void hud_parse_core_pcts(const char *js, int out[4]) {
    for (int i = 0; i < 4; i++) out[i] = 0;
    const char *p = lb_json_find_key(js, "core_pcts");
    if (!p || *p != '[') return;
    p++;
    for (int i = 0; i < 4 && *p && *p != ']'; i++) {
        while (*p && (*p == ' ' || *p == ',')) p++;
        if (*p < '0' || *p > '9') break;
        out[i] = atoi(p);
        if (out[i] < 0) out[i] = 0;
        if (out[i] > 100) out[i] = 100;
        while (*p >= '0' && *p <= '9') p++;
    }
}

static void hud_refresh_telemetry(HudTelemetry *t) {
    struct stat st;
    t->enabled = (stat(HUD_FLAG_PATH, &st) == 0);
    char mbuf[32];
    int mode_file_win = lb_read_small_file(HUD_MODE_PATH, mbuf, sizeof(mbuf)) && strstr(mbuf, "window") != NULL;

    char js[2048];
    if (!lb_read_small_file(HUD_JSON_PATH, js, sizeof(js))) {
        t->is_window = mode_file_win;
        snprintf(t->uptime, sizeof(t->uptime), "waiting...");
        snprintf(t->net_iface, sizeof(t->net_iface), "--");
        t->net_ip[0] = '\0';
        t->temp_c = -1;
        return;
    }

    char hmode[24];
    lb_json_str(js, "hud_mode", hmode, sizeof(hmode));
    t->is_window = hmode[0] ? (strcmp(hmode, "window") == 0) : mode_file_win;
    lb_json_str(js, "uptime", t->uptime, sizeof(t->uptime));
    lb_json_str(js, "net_iface", t->net_iface, sizeof(t->net_iface));
    lb_json_str(js, "net_ip", t->net_ip, sizeof(t->net_ip));
    hud_parse_core_pcts(js, t->core_pcts);

    t->temp_c = lb_json_int(js, "temp_c", -1);
    t->cpu_pct = lb_json_int(js, "cpu_pct", 0);
    t->cpu_mhz = lb_json_int(js, "cpu_mhz", 0);
    t->ram_pct = lb_json_int(js, "ram_pct", 0);
    t->ram_used_mb = lb_json_int(js, "ram_used_mb", 0);
    t->ram_total_mb = lb_json_int(js, "ram_total_mb", 0);
    t->zram_pct = lb_json_int(js, "zram_pct", 0);
    t->zram_used_mb = lb_json_int(js, "zram_used_mb", 0);
    t->zram_total_mb = lb_json_int(js, "zram_total_mb", 0);
    t->cma_free_mb = lb_json_int(js, "cma_free_mb", 0);
    t->cma_total_mb = lb_json_int(js, "cma_total_mb", 0);
    t->gpu_mhz = lb_json_int(js, "gpu_mhz", 0);
    t->gpu_pct = lb_json_int(js, "gpu_pct", 0);
    t->vpu_active = lb_json_bool(js, "vpu_active", 0);
    t->disk_pct = lb_json_int(js, "disk_pct", 0);
    t->disk_used_mb = lb_json_int(js, "disk_used_mb", 0);
    t->disk_total_mb = lb_json_int(js, "disk_total_mb", 0);
    t->net_rx_kbs = lb_json_int(js, "net_rx_kbs", 0);
    t->net_tx_kbs = lb_json_int(js, "net_tx_kbs", 0);
}

static inline void hud_ascii_sanitize(const char *in, char *out, size_t cap) {
    size_t i = 0;
    const unsigned char *p = (const unsigned char *)in;
    while (*p && i + 1 < cap) {
        if (*p < 0x80) out[i++] = (char)*p++;
        else p++;
    }
    out[i] = '\0';
}

#endif
