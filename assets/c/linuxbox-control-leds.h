/* Native Front-Panel LED Control Tab for GTK3 linuxbox-control. */
#ifndef LINUXBOX_CONTROL_LEDS_H
#define LINUXBOX_CONTROL_LEDS_H

#include "linuxbox-control-exec.h"

typedef struct {
    GtkApi *g;
    void *lbl_stat, *scl_int;
    int syncing;
} LedsTabCtx;

typedef struct {
    LedsTabCtx *ctx;
    const char *json_payload;
} LedBtnAction;

static LedBtnAction g_led_acts[24];
static int g_led_act_n = 0;

static void leds_refresh(LedsTabCtx *l) {
    char out[8192], eff[48], spd[32], pm[48], nm[48], pre[32], msg[384];
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "led-ctl", "--status-json", NULL};
    if (lb_run_cmd(argv, NULL, out, sizeof(out)) != 0) return;
    int pct = lb_json_int(out, "intensity_pct", 100);
    lb_json_str(out, "effect", eff, sizeof(eff));
    lb_json_str(out, "effect_speed", spd, sizeof(spd));
    lb_json_str(out, "power_mode", pm, sizeof(pm));
    lb_json_str(out, "net_mode", nm, sizeof(nm));
    lb_json_str(out, "preset", pre, sizeof(pre));
    snprintf(msg, sizeof(msg), "Preset: %s | Effect: %s (%s) | Brightness: %d%% | Power: %s | Net: %s",
             pre, eff, spd, pct, pm, nm);
    l->g->label_set_text(l->lbl_stat, msg);
    l->syncing = 1;
    l->g->range_set_value(l->scl_int, (double)pct);
    l->syncing = 0;
}

static void on_led_btn(void *w, void *data) {
    (void)w;
    LedBtnAction *a = (LedBtnAction *)data;
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "led-ctl", "--apply-json", a->json_payload, NULL};
    char out[1024];
    lb_run_cmd(argv, NULL, out, sizeof(out));
    leds_refresh(a->ctx);
}

static void on_led_scale_changed(void *w, void *data) {
    (void)w;
    LedsTabCtx *l = (LedsTabCtx *)data;
    if (l->syncing) return;
    int pct = (int)(l->g->range_get_value(l->scl_int) + 0.5);
    char pbuf[16], out[1024];
    snprintf(pbuf, sizeof(pbuf), "%d", pct);
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "led-ctl", "--intensity", pbuf, NULL};
    lb_run_cmd(argv, NULL, out, sizeof(out));
}

static void add_led_btn_row(GtkApi *g, LedsTabCtx *l, void *vbox, const char *const items[][2], int count) {
    void *row = g->box_new(0, 6);
    for (int i = 0; i < count && g_led_act_n < 24; i++) {
        LedBtnAction *a = &g_led_acts[g_led_act_n++];
        a->ctx = l; a->json_payload = items[i][1];
        void *btn = g->button_new_with_label(items[i][0]);
        lb_connect(g, btn, "clicked", (uintptr_t)on_led_btn, a);
        g->box_pack_start(row, btn, 1, 1, 0);
    }
    g->box_pack_start(vbox, row, 0, 1, 0);
}

static void *build_leds_tab(GtkApi *g, LedsTabCtx *l) {
    g_led_act_n = 0;
    l->g = g;
    void *root = g->box_new(1, 10);
    g->container_set_border_width(root, 12);
    l->lbl_stat = lb_left_label(g, root, "Loading LED status...");

    void *bf = lb_frame_box(g, root, "Brightness (Gamma 2.0) & Speed", 6);
    l->scl_int = g->scale_new_with_range(0, 5.0, 100.0, 5.0);
    lb_connect(g, l->scl_int, "value-changed", (uintptr_t)on_led_scale_changed, l);
    g->box_pack_start(bf, l->scl_int, 0, 1, 0);
    static const char *const kSpd[][2] = {
        {"Slow", "{\"effect_speed\":\"slow\"}"},
        {"Normal", "{\"effect_speed\":\"normal\"}"},
        {"Fast", "{\"effect_speed\":\"fast\"}"},
        {"Preset: Standard", "{\"preset\":\"standard\"}"},
        {"Cinema", "{\"preset\":\"cinema\"}"},
        {"Stealth", "{\"preset\":\"stealth\"}"},
    };
    add_led_btn_row(g, l, bf, kSpd, 6);

    void *ef = lb_frame_box(g, root, "Visual Effects (Schema-Driven Zero-Hardcode)", 6);
    static const char *const kFx1[][2] = {
        {"Solid", "{\"effect\":\"solid\"}"},
        {"Breathe", "{\"effect\":\"breathe\"}"},
        {"Heartbeat", "{\"effect\":\"heartbeat\"}"},
        {"Warm Shift", "{\"effect\":\"warm_shift\"}"},
    };
    static const char *const kFx2[][2] = {
        {"Candle", "{\"effect\":\"candle\"}"},
        {"Semaphore", "{\"effect\":\"semaphore\"}"},
        {"Mali Flag", "{\"effect\":\"mali_flag\",\"net_mode\":\"solid_yellow\"}"},
        {"Xmas (Natal)", "{\"effect\":\"xmas\"}"},
    };
    add_led_btn_row(g, l, ef, kFx1, 4);
    add_led_btn_row(g, l, ef, kFx2, 4);

    void *cf = lb_frame_box(g, root, "POWER Window Color", 6);
    static const char *const kPow[][2] = {
        {"Green", "{\"power_mode\":\"green_pure\"}"},
        {"Lime", "{\"power_mode\":\"lime\"}"},
        {"Orange", "{\"power_mode\":\"orange\"}"},
        {"Red Dim", "{\"power_mode\":\"red_weak\"}"},
        {"Red", "{\"power_mode\":\"red_strong\"}"},
    };
    add_led_btn_row(g, l, cf, kPow, 5);

    leds_refresh(l);
    return root;
}

#endif
