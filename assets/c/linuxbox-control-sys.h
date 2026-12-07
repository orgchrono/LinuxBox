/* System, Locale, IR Mouse Sensitivity, and Developer Mode Tab for GTK3 linuxbox-control. */
#ifndef LINUXBOX_CONTROL_SYS_H
#define LINUXBOX_CONTROL_SYS_H

#include "linuxbox-control-exec.h"

typedef struct {
    GtkApi *g;
    void *win, *cmb_loc, *cmb_km, *cmb_tz, *cmb_sens, *cmb_theme, *chk_ok_right, *chk_dev, *chk_adb, *lbl_msg;
    int syncing;
} SysTabCtx;

static void sys_refresh(SysTabCtx *s) {
    char out[4096], loc[48], km[16], tz[64], sens[24];
    s->syncing = 1;
    const char *s_argv[] = {LB_DAEMON_BIN, "settings-ctl", "status", NULL};
    if (lb_run_cmd(s_argv, NULL, out, sizeof(out)) == 0) {
        lb_json_str(out, "locale", loc, sizeof(loc));
        lb_json_str(out, "keymap", km, sizeof(km));
        lb_json_str(out, "timezone", tz, sizeof(tz));
        lb_json_str(out, "sensitivity", sens, sizeof(sens));
        int ok_r = lb_json_bool(out, "ok_hold_right_click", 1);
        if (loc[0]) s->g->combo_set_active_id(s->cmb_loc, loc);
        if (km[0]) s->g->combo_set_active_id(s->cmb_km, km);
        if (tz[0]) s->g->combo_set_active_id(s->cmb_tz, tz);
        s->g->combo_set_active_id(s->cmb_sens, sens[0] ? sens : "normal");
        s->g->toggle_set_active(s->chk_ok_right, ok_r);
        char th[32];
        lb_json_str(out, "theme", th, sizeof(th));
        if (s->cmb_theme) s->g->combo_set_active_id(s->cmb_theme, th[0] ? th : "cyberdark");
    }
    const char *d_argv[] = {"sudo", "-n", LB_DAEMON_BIN, "hw-probe", "--dev-status", NULL};
    if (lb_run_cmd(d_argv, NULL, out, sizeof(out)) == 0) {
        s->g->toggle_set_active(s->chk_dev, lb_json_bool(out, "enabled", 0));
        s->g->toggle_set_active(s->chk_adb, lb_json_bool(out, "adb_enabled", 0));
    }
    s->syncing = 0;
}

static void on_sys_save_mouse(void *b, void *data) {
    (void)b;
    SysTabCtx *s = (SysTabCtx *)data;
    const char *sens = s->g->combo_get_active_id(s->cmb_sens);
    int hold = s->g->toggle_get_active(s->chk_ok_right);
    char payload[160], out[1024];
    snprintf(payload, sizeof(payload), "{\"mouse\":{\"sensitivity\":\"%s\",\"ok_hold_right_click\":%s}}",
             sens ? sens : "normal", hold ? "true" : "false");
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "settings-ctl", "apply", payload, NULL};
    int rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    lb_set_status_markup(s->g, s->lbl_msg, rc == 0, rc == 0 ? "IR mouse settings applied live." : "Failed applying mouse settings.");
}

static void on_sys_save_locale(void *b, void *data) {
    (void)b;
    SysTabCtx *s = (SysTabCtx *)data;
    const char *loc = s->g->combo_get_active_id(s->cmb_loc);
    const char *km = s->g->combo_get_active_id(s->cmb_km);
    const char *tz = s->g->combo_get_active_id(s->cmb_tz);
    char payload[320], out[1024];
    snprintf(payload, sizeof(payload),
             "{\"locale\":{\"locale\":\"%s\",\"keymap\":\"%s\",\"timezone\":\"%s\"}}",
             loc ? loc : "pt_BR.UTF-8", km ? km : "br", tz ? tz : "America/Sao_Paulo");
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "settings-ctl", "apply", payload, NULL};
    int rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    lb_set_status_markup(s->g, s->lbl_msg, rc == 0, rc == 0 ? "Language & keyboard saved." : "Failed saving language.");
}

static void on_sys_save_theme(void *b, void *data) {
    (void)b;
    SysTabCtx *s = (SysTabCtx *)data;
    const char *th = s->g->combo_get_active_id(s->cmb_theme);
    const char *chosen = th ? th : "cyberdark";
    char out[1024];
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "display-ctl", "set", "--theme", chosen, NULL};
    int rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    if (rc == 0 && s->win) lb_apply_cyber_css(s->g, s->win);
    lb_set_status_markup(s->g, s->lbl_msg, rc == 0, rc == 0 ? "Dark theme applied across PCBox & LinuxTV." : "Failed applying theme.");
}

static void on_dev_toggled(void *b, void *data) {
    (void)b;
    SysTabCtx *s = (SysTabCtx *)data;
    if (s->syncing) return;
    int dev = s->g->toggle_get_active(s->chk_dev);
    int adb = dev && s->g->toggle_get_active(s->chk_adb);
    char payload[96], out[1024];
    snprintf(payload, sizeof(payload), "{\"enabled\":%s,\"adb_enabled\":%s}", dev ? "true" : "false", adb ? "true" : "false");
    const char *argv[] = {"sudo", "-n", LB_DAEMON_BIN, "hw-probe", "--dev-set", payload, NULL};
    int rc = lb_run_cmd(argv, NULL, out, sizeof(out));
    lb_set_status_markup(s->g, s->lbl_msg, rc == 0, rc == 0 ? "Developer / ADB flags updated." : "Dev update failed.");
}

static void sys_power_cmd(const char *arg) {
    const char *argv[] = {"sudo", "-n", arg, NULL};
    char tmp[64];
    lb_run_cmd(argv, NULL, tmp, sizeof(tmp));
}
static void on_sys_reboot(void *b, void *d) { (void)b; (void)d; sys_power_cmd("/sbin/reboot"); }
static void on_sys_poweroff(void *b, void *d) { (void)b; (void)d; sys_power_cmd("/sbin/poweroff"); }

static void *build_sys_tab(GtkApi *g, SysTabCtx *s) {
    s->g = g;
    void *root = g->box_new(1, 10);
    g->container_set_border_width(root, 12);

    void *mf = lb_frame_box(g, root, "IR Remote Virtual Mouse", 6);
    s->cmb_sens = g->combo_new();
    g->combo_append(s->cmb_sens, "slow", "Sensitivity: Slow (0.65x)");
    g->combo_append(s->cmb_sens, "normal", "Sensitivity: Normal (1.0x)");
    g->combo_append(s->cmb_sens, "fast", "Sensitivity: Fast (1.45x)");
    g->combo_append(s->cmb_sens, "turbo", "Sensitivity: Turbo (1.9x)");
    s->chk_ok_right = g->check_button_new_with_label("Hold OK button (480 ms) for Right-Click");
    void *bm = g->button_new_with_label("Apply Mouse Settings");
    lb_connect(g, bm, "clicked", (uintptr_t)on_sys_save_mouse, s);
    void *mrow = g->box_new(0, 8);
    g->box_pack_start(mrow, s->cmb_sens, 1, 1, 0);
    g->box_pack_start(mrow, bm, 0, 0, 0);
    g->box_pack_start(mf, mrow, 0, 1, 0);
    g->box_pack_start(mf, s->chk_ok_right, 0, 0, 0);

    void *lf = lb_frame_box(g, root, "Language, Keyboard & Timezone", 6);
    s->cmb_loc = g->combo_new();
    g->combo_append(s->cmb_loc, "pt_BR.UTF-8", "Portugues (Brasil)");
    g->combo_append(s->cmb_loc, "en_US.UTF-8", "English (US)");
    g->combo_append(s->cmb_loc, "es_ES.UTF-8", "Espanol");
    s->cmb_km = g->combo_new();
    g->combo_append(s->cmb_km, "br", "ABNT2 (BR)");
    g->combo_append(s->cmb_km, "us", "US");
    g->combo_append(s->cmb_km, "es", "ES");
    s->cmb_tz = g->combo_new();
    g->combo_append(s->cmb_tz, "America/Sao_Paulo", "America/Sao_Paulo");
    g->combo_append(s->cmb_tz, "America/Manaus", "America/Manaus");
    g->combo_append(s->cmb_tz, "UTC", "UTC");
    void *bl = g->button_new_with_label("Apply Locale");
    lb_connect(g, bl, "clicked", (uintptr_t)on_sys_save_locale, s);
    void *lrow = g->box_new(0, 6);
    g->box_pack_start(lrow, s->cmb_loc, 1, 1, 0); g->box_pack_start(lrow, s->cmb_km, 0, 1, 0);
    g->box_pack_start(lrow, s->cmb_tz, 1, 1, 0); g->box_pack_start(lrow, bl, 0, 0, 0);
    g->box_pack_start(lf, lrow, 0, 1, 0);

    void *tf = lb_frame_box(g, root, "Appearance & Dark Theme", 6);
    s->cmb_theme = g->combo_new();
    g->combo_append(s->cmb_theme, "cyberdark", "Nura CyberDark");
    g->combo_append(s->cmb_theme, "oled-obsidian", "OLED Obsidian");
    g->combo_append(s->cmb_theme, "midnight-amber", "Cinema Amber");
    g->combo_append(s->cmb_theme, "nord-slate", "Nord Slate");
    void *bt = g->button_new_with_label("Apply Dark Theme");
    lb_connect(g, bt, "clicked", (uintptr_t)on_sys_save_theme, s);
    void *trow = g->box_new(0, 8);
    g->box_pack_start(trow, s->cmb_theme, 1, 1, 0); g->box_pack_start(trow, bt, 0, 0, 0);
    g->box_pack_start(tf, trow, 0, 1, 0);

    void *df = lb_frame_box(g, root, "Developer Mode & Power", 6);
    void *drow = g->box_new(0, 8);
    s->chk_dev = g->check_button_new_with_label("Developer Mode");
    s->chk_adb = g->check_button_new_with_label("ADB TCP Bridge (:5555)");
    lb_connect(g, s->chk_dev, "toggled", (uintptr_t)on_dev_toggled, s);
    lb_connect(g, s->chk_adb, "toggled", (uintptr_t)on_dev_toggled, s);
    void *brb = g->button_new_with_label("Reboot");
    void *bpo = g->button_new_with_label("Power Off");
    lb_connect(g, brb, "clicked", (uintptr_t)on_sys_reboot, s);
    lb_connect(g, bpo, "clicked", (uintptr_t)on_sys_poweroff, s);
    g->box_pack_start(drow, s->chk_dev, 0, 0, 0); g->box_pack_start(drow, s->chk_adb, 0, 0, 0);
    g->box_pack_start(drow, brb, 0, 0, 0); g->box_pack_start(drow, bpo, 0, 0, 0);
    g->box_pack_start(df, drow, 0, 1, 0);

    s->lbl_msg = lb_left_label(g, root, "Ready.");
    sys_refresh(s);
    return root;
}

#endif
