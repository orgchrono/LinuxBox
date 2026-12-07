/* Phone Control & QR Tab for native GTK3 linuxbox-control. */
#ifndef LINUXBOX_CONTROL_QR_H
#define LINUXBOX_CONTROL_QR_H

#include "linuxbox-control-exec.h"

#define CTRL_QR_PNG_PATH "/tmp/linuxbox-ctrl-qr.png"

typedef struct {
    GtkApi *g;
    void *img;
    void *lbl_url;
    void *lbl_pair;
    void *lbl_mode;
} QrTabCtx;

static void qr_refresh(QrTabCtx *q) {
    char out[1024], url[256], pair[256];
    const char *argv[] = {LB_DAEMON_BIN, "cast-ctl", "qr-png", CTRL_QR_PNG_PATH, "--pair", NULL};
    int rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    if (rc == 0) {
        lb_json_str(out, "url", url, sizeof(url));
        lb_json_str(out, "pair_uri", pair, sizeof(pair));
        q->g->image_set_from_file(q->img, CTRL_QR_PNG_PATH);
        char buf[320];
        snprintf(buf, sizeof(buf), "Native JSON API / LAN: %s/health  |  VNC :5900  |  Kodi RPC :8085", url[0] ? url : "http://linuxbox.local:8080");
        q->g->label_set_text(q->lbl_url, buf);
        snprintf(buf, sizeof(buf), "Native Pair URI (UDP + VNC + ADB + Kodi): %s", pair[0] ? pair : "-");
        q->g->label_set_text(q->lbl_pair, buf);
    } else {
        q->g->label_set_text(q->lbl_url, "Failed generating QR code.");
    }
    char m_out[128];
    const char *m_argv[] = {"/usr/local/bin/mode-switch", "status", NULL};
    lb_run_cmd(m_argv, NULL, m_out, sizeof(m_out));
    char *nl = strchr(m_out, '\n');
    if (nl) *nl = '\0';
    q->g->label_set_text(q->lbl_mode, m_out[0] ? m_out : "active_mode=pcbox");
}

static void on_qr_refresh(void *w, void *data) { (void)w; qr_refresh((QrTabCtx *)data); }

static void on_qr_linuxtv(void *w, void *data) {
    (void)w; (void)data;
    const char *argv[] = {"sudo", "-n", "/usr/local/bin/mode-switch", "linuxtv", NULL};
    char tmp[64];
    lb_run_cmd(argv, NULL, tmp, sizeof(tmp));
}

static void *build_qr_tab(GtkApi *g, QrTabCtx *q) {
    q->g = g;
    void *root = g->box_new(1, 10);
    g->container_set_border_width(root, 12);

    void *card = lb_frame_box(g, root, "Control Box via Phone (Native QR — Zero Browser)", 8);
    void *hbox = g->box_new(0, 14);
    q->img = g->image_new_from_file(CTRL_QR_PNG_PATH);
    g->widget_set_size_request(q->img, 210, 210);
    g->box_pack_start(hbox, q->img, 0, 0, 0);

    void *rcol = g->box_new(1, 8);
    lb_left_label(g, rcol, "Scan with your phone (same LAN/Wi-Fi) for native remote control, VNC screen share, Kodi JSON-RPC, ADB, or SSH/CLI:");
    q->lbl_url = lb_left_label(g, rcol, "Loading URL...");
    g->label_set_selectable(q->lbl_url, 1);
    q->lbl_pair = lb_left_label(g, rcol, "");
    g->label_set_selectable(q->lbl_pair, 1);
    q->lbl_mode = lb_left_label(g, rcol, "");

    void *brow = g->box_new(0, 8);
    void *bref = g->button_new_with_label("Refresh QR & IP");
    void *btv = g->button_new_with_label("Switch to LinuxTV");
    lb_connect(g, bref, "clicked", (uintptr_t)on_qr_refresh, q);
    lb_connect(g, btv, "clicked", (uintptr_t)on_qr_linuxtv, q);
    g->box_pack_start(brow, bref, 0, 0, 0);
    g->box_pack_start(brow, btv, 0, 0, 0);
    g->box_pack_start(rcol, brow, 0, 0, 4);
    g->box_pack_start(hbox, rcol, 1, 1, 0);
    g->box_pack_start(card, hbox, 0, 1, 0);

    qr_refresh(q);
    return root;
}

#endif
