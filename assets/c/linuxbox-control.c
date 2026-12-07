/* Native C11 + GTK3 (dlopen) LinuxBox Control Center (zero browser overhead). */
#define _POSIX_C_SOURCE 200809L

#include "linuxbox-control-cast.h"
#include "linuxbox-control-gtk.h"
#include "linuxbox-control-leds.h"
#include "linuxbox-control-qr.h"
#include "linuxbox-control-sys.h"
#include "linuxbox-control-wifi.h"

static GtkApi *g_main_gtk = NULL;

static void on_win_destroy(void *w, void *d) {
    (void)w; (void)d;
    if (g_main_gtk) g_main_gtk->gtk_main_quit();
}

static int parse_tab_index(int argc, char **argv) {
    const char *tab = "qr";
    for (int i = 1; i + 1 < argc; i++) {
        if (strcmp(argv[i], "--tab") == 0) tab = argv[i + 1];
    }
    if (strcmp(tab, "wifi") == 0 || strcmp(tab, "network") == 0) return 1;
    if (strcmp(tab, "cast") == 0 || strcmp(tab, "mirror") == 0) return 2;
    if (strcmp(tab, "leds") == 0) return 3;
    if (strcmp(tab, "sys") == 0 || strcmp(tab, "mouse") == 0 || strcmp(tab, "dev") == 0) return 4;
    return 0;
}

int main(int argc, char **argv) {
    GtkApi gtk;
    if (!lb_load_gtk(&gtk)) {
        fprintf(stderr, "ERR: libgtk-3.so.0 unavailable\n");
        return 1;
    }
    g_main_gtk = &gtk;
    gtk.gtk_init(&argc, &argv);

    void *win = gtk.window_new(0);
    gtk.window_set_title(win, "LinuxBox Control Center");
    gtk.window_set_default_size(win, 840, 540);
    gtk.window_set_position(win, 1);
    lb_apply_cyber_css(&gtk, win);
    lb_connect(&gtk, win, "destroy", (uintptr_t)on_win_destroy, NULL);

    void *nb = gtk.notebook_new();
    QrTabCtx qr; WifiTabCtx wf; CastTabCtx cs; LedsTabCtx ld; SysTabCtx sy;
    memset(&qr, 0, sizeof(qr)); memset(&wf, 0, sizeof(wf));
    memset(&cs, 0, sizeof(cs)); memset(&ld, 0, sizeof(ld)); memset(&sy, 0, sizeof(sy));
    sy.win = win;

    const char *titles[5] = {"Phone & QR", "Wi-Fi", "Mirror & Cast", "LEDs", "System & Mouse"};
    void *pages[5] = {
        build_qr_tab(&gtk, &qr),
        build_wifi_tab(&gtk, &wf),
        build_cast_tab(&gtk, &cs),
        build_leds_tab(&gtk, &ld),
        build_sys_tab(&gtk, &sy),
    };
    for (int i = 0; i < 5; i++) {
        void *sc = gtk.scrolled_new(NULL, NULL);
        gtk.container_add(sc, pages[i]);
        gtk.notebook_append_page(nb, sc, gtk.label_new(titles[i]));
    }
    gtk.container_add(win, nb);
    gtk.widget_show_all(win);
    gtk.notebook_set_current_page(nb, parse_tab_index(argc, argv));
    gtk.gtk_main();
    return 0;
}
