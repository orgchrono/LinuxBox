/* Screen Mirroring (Phone -> Box via scrcpy/AirPlay, Box -> Phone via x11vnc) Tab for linuxbox-control. */
#ifndef LINUXBOX_CONTROL_CAST_H
#define LINUXBOX_CONTROL_CAST_H

#include "linuxbox-control-exec.h"

typedef struct {
    GtkApi *g;
    void *lbl_box_stat, *lbl_phone_stat, *ent_addr, *ent_code;
} CastTabCtx;

static void cast_refresh(CastTabCtx *c) {
    char out[2048], vuri[128], vpin[32], msg[384];
    const char *argv[] = {LB_DAEMON_BIN, "cast-ctl", "status", NULL};
    if (lb_run_cmd(argv, NULL, out, sizeof(out)) != 0) return;
    int vnc = lb_json_bool(out, "vnc_running", 0);
    int air = lb_json_bool(out, "airplay_running", 0);
    int scr = lb_json_bool(out, "scrcpy_running", 0);
    int has_scr = lb_json_bool(out, "has_scrcpy", 0);
    int has_air = lb_json_bool(out, "has_uxplay", 0);
    lb_json_str(out, "vnc_uri", vuri, sizeof(vuri));
    lb_json_str(out, "vnc_pin", vpin, sizeof(vpin));
    snprintf(msg, sizeof(msg), "VNC Share: %s%s%s%s  |  AirPlay: %s (%s)",
             vnc ? "ON " : "OFF", vnc ? vuri : "", vpin[0] ? " PIN=" : "", vpin,
             air ? "RUNNING" : "stopped", has_air ? "ready" : "uxplay missing");
    c->g->label_set_text(c->lbl_box_stat, msg);
    snprintf(msg, sizeof(msg), "Phone Mirror (scrcpy): %s (%s)",
             scr ? "ACTIVE" : "stopped", has_scr ? "ready" : "scrcpy package missing");
    c->g->label_set_text(c->lbl_phone_stat, msg);
}

static void cast_exec_msg(CastTabCtx *c, const char *const argv[], void *lbl) {
    char out[1024], err[256];
    int rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    int ok = lb_json_bool(out, "ok", rc == 0 ? 1 : 0);
    lb_json_str(out, ok ? "message" : "error", err, sizeof(err));
    if (!err[0]) lb_json_str(out, "pin", err, sizeof(err));
    if (!err[0]) snprintf(err, sizeof(err), "%.240s", out[0] ? out : (ok ? "Done" : "Failed"));
    lb_set_status_markup(c->g, lbl, ok, err);
    cast_refresh(c);
}

static void on_vnc_start(void *b, void *d) {
    (void)b;
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "vnc-start", NULL};
    cast_exec_msg((CastTabCtx *)d, a, ((CastTabCtx *)d)->lbl_box_stat);
}
static void on_vnc_stop(void *b, void *d) {
    (void)b;
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "vnc-stop", NULL};
    cast_exec_msg((CastTabCtx *)d, a, ((CastTabCtx *)d)->lbl_box_stat);
}
static void on_air_start(void *b, void *d) {
    (void)b;
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "airplay-start", NULL};
    cast_exec_msg((CastTabCtx *)d, a, ((CastTabCtx *)d)->lbl_box_stat);
}
static void on_air_stop(void *b, void *d) {
    (void)b;
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "airplay-stop", NULL};
    cast_exec_msg((CastTabCtx *)d, a, ((CastTabCtx *)d)->lbl_box_stat);
}
static void on_adb_pair(void *b, void *d) {
    (void)b;
    CastTabCtx *c = (CastTabCtx *)d;
    const char *addr = c->g->entry_get_text(c->ent_addr);
    const char *code = c->g->entry_get_text(c->ent_code);
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "adb-pair", addr, code, NULL};
    cast_exec_msg(c, a, c->lbl_phone_stat);
}
static void on_adb_conn(void *b, void *d) {
    (void)b;
    CastTabCtx *c = (CastTabCtx *)d;
    const char *addr = c->g->entry_get_text(c->ent_addr);
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "adb-connect", addr, NULL};
    cast_exec_msg(c, a, c->lbl_phone_stat);
}
static void on_scr_start(void *b, void *d) {
    (void)b;
    CastTabCtx *c = (CastTabCtx *)d;
    const char *addr = c->g->entry_get_text(c->ent_addr);
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "scrcpy-start", addr, NULL};
    cast_exec_msg(c, a, c->lbl_phone_stat);
}
static void on_scr_stop(void *b, void *d) {
    (void)b;
    CastTabCtx *c = (CastTabCtx *)d;
    const char *a[] = {"sudo", "-n", LB_DAEMON_BIN, "cast-ctl", "scrcpy-stop", NULL};
    cast_exec_msg(c, a, c->lbl_phone_stat);
}

static void *build_cast_tab(GtkApi *g, CastTabCtx *c) {
    c->g = g;
    void *root = g->box_new(1, 10);
    g->container_set_border_width(root, 12);

    void *b1 = lb_frame_box(g, root, "Control Box Desktop from Phone (AnyDesk-style VNC) & AirPlay", 8);
    lb_left_label(g, b1, "Start VNC to control PCBox from any phone/PC client (e.g. bVNC / RealVNC Viewer) with a 6-digit PIN:");
    c->lbl_box_stat = lb_left_label(g, b1, "Loading...");
    void *r1 = g->box_new(0, 8);
    void *bv1 = g->button_new_with_label("Start VNC Share");
    void *bv0 = g->button_new_with_label("Stop VNC");
    void *ba1 = g->button_new_with_label("Start AirPlay");
    void *ba0 = g->button_new_with_label("Stop AirPlay");
    lb_connect(g, bv1, "clicked", (uintptr_t)on_vnc_start, c);
    lb_connect(g, bv0, "clicked", (uintptr_t)on_vnc_stop, c);
    lb_connect(g, ba1, "clicked", (uintptr_t)on_air_start, c);
    lb_connect(g, ba0, "clicked", (uintptr_t)on_air_stop, c);
    g->box_pack_start(r1, bv1, 0, 0, 0); g->box_pack_start(r1, bv0, 0, 0, 0);
    g->box_pack_start(r1, ba1, 0, 0, 0); g->box_pack_start(r1, ba0, 0, 0, 0);
    g->box_pack_start(b1, r1, 0, 1, 0);

    void *b2 = lb_frame_box(g, root, "Mirror Android Phone onto Box (ADB Wireless / scrcpy)", 8);
    c->lbl_phone_stat = lb_left_label(g, b2, "Ready.");
    void *rin = g->box_new(0, 8);
    c->ent_addr = g->entry_new();
    g->entry_set_placeholder(c->ent_addr, "Phone IP:Port (e.g. 192.168.100.50:5555)");
    c->ent_code = g->entry_new();
    g->entry_set_placeholder(c->ent_code, "6-digit pair code");
    g->box_pack_start(rin, c->ent_addr, 1, 1, 0);
    g->box_pack_start(rin, c->ent_code, 0, 1, 0);
    g->box_pack_start(b2, rin, 0, 1, 0);

    void *r2 = g->box_new(0, 8);
    void *bp = g->button_new_with_label("ADB Pair");
    void *bc = g->button_new_with_label("ADB Connect");
    void *bs1 = g->button_new_with_label("Mirror Phone");
    void *bs0 = g->button_new_with_label("Stop Mirror");
    lb_connect(g, bp, "clicked", (uintptr_t)on_adb_pair, c);
    lb_connect(g, bc, "clicked", (uintptr_t)on_adb_conn, c);
    lb_connect(g, bs1, "clicked", (uintptr_t)on_scr_start, c);
    lb_connect(g, bs0, "clicked", (uintptr_t)on_scr_stop, c);
    g->box_pack_start(r2, bp, 0, 0, 0); g->box_pack_start(r2, bc, 0, 0, 0);
    g->box_pack_start(r2, bs1, 0, 0, 0); g->box_pack_start(r2, bs0, 0, 0, 0);
    g->box_pack_start(b2, r2, 0, 1, 0);

    cast_refresh(c);
    return root;
}

#endif
