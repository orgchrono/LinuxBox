/* Wi-Fi Manager Tab for native GTK3 linuxbox-control. */
#ifndef LINUXBOX_CONTROL_WIFI_H
#define LINUXBOX_CONTROL_WIFI_H

#include "linuxbox-control-exec.h"

typedef struct {
    GtkApi *g;
    void *lbl_stat, *lbl_msg, *cmb_ssid, *ent_pass, *chk_show;
    void *btn_scan, *btn_conn, *btn_disc, *btn_forget;
} WifiTabCtx;

static void wifi_populate_ssids(WifiTabCtx *w, const char *js) {
    w->g->combo_remove_all(w->cmb_ssid);
    const char *arr = strstr(js, "\"networks\":[");
    if (!arr) return;
    const char *p = arr + 12;
    int idx = 0, active_idx = -1;
    while (*p && *p != ']' && idx < 40) {
        const char *obj = strchr(p, '{');
        if (!obj) break;
        const char *end = strchr(obj, '}');
        if (!end) break;
        char seg[512];
        size_t slen = (size_t)(end - obj);
        if (slen >= sizeof(seg)) slen = sizeof(seg) - 1;
        memcpy(seg, obj, slen);
        seg[slen] = '\0';

        char ssid[96], sec[64], lbl[180];
        lb_json_str(seg, "ssid", ssid, sizeof(ssid));
        lb_json_str(seg, "security", sec, sizeof(sec));
        int sig = lb_json_int(seg, "signal", 0);
        int in_use = lb_json_bool(seg, "in_use", 0);
        int is_open = lb_json_bool(seg, "open", 0);
        if (ssid[0]) {
            snprintf(lbl, sizeof(lbl), "%s%s  (%d%% | %s)", in_use ? "* " : "", ssid, sig, is_open ? "Open" : (sec[0] ? sec : "WPA"));
            w->g->combo_append(w->cmb_ssid, ssid, lbl);
            if (in_use && active_idx < 0) active_idx = idx;
            idx++;
        }
        p = end + 1;
    }
    if (idx > 0) w->g->combo_set_active(w->cmb_ssid, active_idx >= 0 ? active_idx : 0);
}

static void wifi_apply_json(WifiTabCtx *w, const char *js) {
    char wstate[48], ssid[96], wip[48], eip[48], hcode[64], stat[384];
    int hw = lb_json_bool(js, "wifi_hw_present", 0);
    int eth_ok = lb_json_bool(js, "ethernet_connected", 0);
    lb_json_str(js, "wifi_state", wstate, sizeof(wstate));
    lb_json_str(js, "active_ssid", ssid, sizeof(ssid));
    lb_json_str(js, "wifi_ip", wip, sizeof(wip));
    lb_json_str(js, "ethernet_ip", eip, sizeof(eip));
    lb_json_str(js, "hint_code", hcode, sizeof(hcode));
    snprintf(stat, sizeof(stat), "Wi-Fi: %s (%s%s%s)  |  Ethernet: %s%s",
             hw ? (wstate[0] ? wstate : "ready") : hcode,
             ssid[0] ? ssid : "-", wip[0] ? " / " : "", wip,
             eth_ok ? "connected " : "disconnected", eip);
    w->g->label_set_text(w->lbl_stat, stat);
    wifi_populate_ssids(w, js);
}

static void wifi_set_busy(WifiTabCtx *w, int busy) {
    w->g->widget_set_sensitive(w->btn_scan, !busy);
    w->g->widget_set_sensitive(w->btn_conn, !busy);
}

static void on_wifi_done(void *ctx, int rc, const char *out) {
    WifiTabCtx *w = (WifiTabCtx *)ctx;
    wifi_set_busy(w, 0);
    int ok = lb_json_bool(out, "ok", rc == 0 ? 1 : 0);
    if (ok && strstr(out, "\"networks\"")) {
        wifi_apply_json(w, out);
        lb_set_status_markup(w->g, w->lbl_msg, 1, "Wi-Fi connected and synchronized.");
        return;
    }
    char err[256];
    lb_json_str(out, "error", err, sizeof(err));
    if (!err[0]) snprintf(err, sizeof(err), "%.240s", out[0] ? out : "Wi-Fi command failed");
    lb_set_status_markup(w->g, w->lbl_msg, ok, err);
}

static void wifi_refresh(WifiTabCtx *w, int rescan) {
    char out[8192];
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "wifi-ctl", rescan ? "scan" : "status", NULL};
    if (lb_run_cmd(argv, NULL, out, sizeof(out)) == 0) {
        wifi_apply_json(w, out);
    }
}

static void on_wifi_scan(void *btn, void *data) {
    (void)btn;
    WifiTabCtx *w = (WifiTabCtx *)data;
    w->g->label_set_text(w->lbl_msg, "Scanning nearby 2.4 GHz Wi-Fi networks...");
    wifi_refresh(w, 1);
    w->g->label_set_text(w->lbl_msg, "Scan complete.");
}

static void on_wifi_connect(void *btn, void *data) {
    (void)btn;
    WifiTabCtx *w = (WifiTabCtx *)data;
    const char *ssid = w->g->combo_get_active_id(w->cmb_ssid);
    if (!ssid || !ssid[0]) {
        lb_set_status_markup(w->g, w->lbl_msg, 0, "Select a Wi-Fi network first.");
        return;
    }
    const char *pw = w->g->entry_get_text(w->ent_pass);
    int is_open = (!pw || !pw[0]);
    wifi_set_busy(w, 1);
    w->g->label_set_text(w->lbl_msg, "Connecting via NetworkManager (up to 25s)...");
    if (is_open) {
        const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "wifi-ctl", "connect", "--ssid", ssid, "--open", NULL};
        lb_run_async(w->g, argv, NULL, on_wifi_done, w);
    } else {
        const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "wifi-ctl", "connect", "--ssid", ssid, "--password-stdin", NULL};
        lb_run_async(w->g, argv, pw, on_wifi_done, w);
    }
}

static void on_wifi_action(WifiTabCtx *w, const char *sub) {
    const char *ssid = w->g->combo_get_active_id(w->cmb_ssid);
    char out[8192];
    int rc;
    if (strcmp(sub, "forget") == 0) {
        if (!ssid || !ssid[0]) return;
        const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "wifi-ctl", "forget", "--ssid", ssid, NULL};
        rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    } else {
        const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "wifi-ctl", sub, NULL};
        rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    }
    on_wifi_done(w, rc, out);
}

static void on_wifi_disc(void *b, void *d) { (void)b; on_wifi_action((WifiTabCtx *)d, "disconnect"); }
static void on_wifi_forg(void *b, void *d) { (void)b; on_wifi_action((WifiTabCtx *)d, "forget"); }
static void on_wifi_show_pw(void *b, void *d) {
    WifiTabCtx *w = (WifiTabCtx *)d;
    w->g->entry_set_visibility(w->ent_pass, w->g->toggle_get_active(b));
}

static void *build_wifi_tab(GtkApi *g, WifiTabCtx *w) {
    w->g = g;
    void *root = g->box_new(1, 10);
    g->container_set_border_width(root, 12);

    void *box = lb_frame_box(g, root, "Wi-Fi & Ethernet (SSV6051P / NetworkManager)", 8);
    w->lbl_stat = lb_left_label(g, box, "Checking adapters...");
    w->cmb_ssid = g->combo_new();
    g->box_pack_start(box, w->cmb_ssid, 0, 1, 0);

    w->ent_pass = g->entry_new();
    g->entry_set_visibility(w->ent_pass, 0);
    g->entry_set_placeholder(w->ent_pass, "WPA2 Password (leave blank for Open network)");
    g->box_pack_start(box, w->ent_pass, 0, 1, 0);

    w->chk_show = g->check_button_new_with_label("Show password");
    lb_connect(g, w->chk_show, "toggled", (uintptr_t)on_wifi_show_pw, w);
    g->box_pack_start(box, w->chk_show, 0, 0, 0);

    void *row = g->box_new(0, 8);
    w->btn_scan = g->button_new_with_label("Scan Networks");
    w->btn_conn = g->button_new_with_label("Connect");
    w->btn_disc = g->button_new_with_label("Disconnect");
    w->btn_forget = g->button_new_with_label("Forget");
    lb_connect(g, w->btn_scan, "clicked", (uintptr_t)on_wifi_scan, w);
    lb_connect(g, w->btn_conn, "clicked", (uintptr_t)on_wifi_connect, w);
    lb_connect(g, w->btn_disc, "clicked", (uintptr_t)on_wifi_disc, w);
    lb_connect(g, w->btn_forget, "clicked", (uintptr_t)on_wifi_forg, w);
    g->box_pack_start(row, w->btn_scan, 0, 0, 0);
    g->box_pack_start(row, w->btn_conn, 0, 0, 0);
    g->box_pack_start(row, w->btn_disc, 0, 0, 0);
    g->box_pack_start(row, w->btn_forget, 0, 0, 0);
    g->box_pack_start(box, row, 0, 1, 2);

    w->lbl_msg = lb_left_label(g, box, "Ready.");
    wifi_refresh(w, 0);
    return root;
}

#endif
