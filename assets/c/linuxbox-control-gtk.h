/* Dynamic dlopen GTK3 / GObject / GLib bindings and CyberDark widget helpers for linuxbox-control. */
#ifndef LINUXBOX_CONTROL_GTK_H
#define LINUXBOX_CONTROL_GTK_H

#include <dlfcn.h>
#include <stdint.h>
#include <string.h>
#include <sys/types.h>
#include "linuxbox-json-util.h"

typedef void (*LbGCallback)(void);
typedef int (*LbGSourceFn)(void *);

typedef struct {
    void *so_gtk, *so_gobj, *so_glib;
    void (*gtk_init)(int *, char ***);
    void (*gtk_main)(void);
    void (*gtk_main_quit)(void);
    void *(*window_new)(int);
    void (*window_set_title)(void *, const char *);
    void (*window_set_default_size)(void *, int, int);
    void (*window_set_position)(void *, int);
    void (*widget_show_all)(void *);
    void (*widget_set_sensitive)(void *, int);
    void (*widget_set_size_request)(void *, int, int);
    void (*widget_set_halign)(void *, int);
    void *(*widget_get_screen)(void *);
    void (*container_add)(void *, void *);
    void (*container_set_border_width)(void *, unsigned int);
    void *(*box_new)(int, int);
    void (*box_pack_start)(void *, void *, int, int, unsigned int);
    void *(*notebook_new)(void);
    int (*notebook_append_page)(void *, void *, void *);
    void (*notebook_set_current_page)(void *, int);
    void *(*scrolled_new)(void *, void *);
    void *(*frame_new)(const char *);
    void *(*label_new)(const char *);
    void (*label_set_text)(void *, const char *);
    void (*label_set_markup)(void *, const char *);
    void (*label_set_line_wrap)(void *, int);
    void (*label_set_line_wrap_mode)(void *, int);
    void (*label_set_max_width_chars)(void *, int);
    void (*label_set_xalign)(void *, float);
    void (*label_set_selectable)(void *, int);
    void *(*button_new_with_label)(const char *);
    void *(*check_button_new_with_label)(const char *);
    int (*toggle_get_active)(void *);
    void (*toggle_set_active)(void *, int);
    void *(*entry_new)(void);
    void (*entry_set_text)(void *, const char *);
    const char *(*entry_get_text)(void *);
    void (*entry_set_visibility)(void *, int);
    void (*entry_set_placeholder)(void *, const char *);
    void *(*combo_new)(void);
    void (*combo_append)(void *, const char *, const char *);
    void (*combo_remove_all)(void *);
    int (*combo_set_active_id)(void *, const char *);
    const char *(*combo_get_active_id)(void *);
    void (*combo_set_active)(void *, int);
    void *(*scale_new_with_range)(int, double, double, double);
    void (*range_set_value)(void *, double);
    double (*range_get_value)(void *);
    void *(*image_new_from_file)(const char *);
    void (*image_set_from_file)(void *, const char *);
    void *(*css_provider_new)(void);
    int (*css_load_data)(void *, const char *, ssize_t, void **);
    void (*css_add_for_screen)(void *, void *, unsigned int);
    unsigned long (*signal_connect_data)(void *, const char *, LbGCallback, void *, void *, int);
    unsigned int (*idle_add)(LbGSourceFn, void *);
    void (*g_free)(void *);
} GtkApi;

typedef struct {
    const char *name;
    void *slot;
} LbSymEntry;

static int lb_bind_syms(void *lib, const LbSymEntry *entries, size_t n) {
    if (!lib) return 0;
    for (size_t i = 0; i < n; i++) {
        void *s = dlsym(lib, entries[i].name);
        if (!s) return 0;
        memcpy(entries[i].slot, &s, sizeof(s));
    }
    return 1;
}

static int lb_load_gtk(GtkApi *g) {
    memset(g, 0, sizeof(*g));
    g->so_gtk = dlopen("libgtk-3.so.0", RTLD_LAZY | RTLD_GLOBAL);
    g->so_gobj = dlopen("libgobject-2.0.so.0", RTLD_LAZY);
    g->so_glib = dlopen("libglib-2.0.so.0", RTLD_LAZY);
    if (!g->so_gtk || !g->so_gobj || !g->so_glib) return 0;

    const LbSymEntry gtk_syms[] = {
        {"gtk_init", &g->gtk_init}, {"gtk_main", &g->gtk_main}, {"gtk_main_quit", &g->gtk_main_quit},
        {"gtk_window_new", &g->window_new}, {"gtk_window_set_title", &g->window_set_title},
        {"gtk_window_set_default_size", &g->window_set_default_size}, {"gtk_window_set_position", &g->window_set_position},
        {"gtk_widget_show_all", &g->widget_show_all}, {"gtk_widget_set_sensitive", &g->widget_set_sensitive},
        {"gtk_widget_set_size_request", &g->widget_set_size_request}, {"gtk_widget_set_halign", &g->widget_set_halign},
        {"gtk_widget_get_screen", &g->widget_get_screen}, {"gtk_container_add", &g->container_add},
        {"gtk_container_set_border_width", &g->container_set_border_width}, {"gtk_box_new", &g->box_new},
        {"gtk_box_pack_start", &g->box_pack_start}, {"gtk_notebook_new", &g->notebook_new},
        {"gtk_notebook_append_page", &g->notebook_append_page}, {"gtk_notebook_set_current_page", &g->notebook_set_current_page},
        {"gtk_scrolled_window_new", &g->scrolled_new}, {"gtk_frame_new", &g->frame_new},
        {"gtk_label_new", &g->label_new}, {"gtk_label_set_text", &g->label_set_text},
        {"gtk_label_set_markup", &g->label_set_markup}, {"gtk_label_set_line_wrap", &g->label_set_line_wrap},
        {"gtk_label_set_line_wrap_mode", &g->label_set_line_wrap_mode}, {"gtk_label_set_max_width_chars", &g->label_set_max_width_chars},
        {"gtk_label_set_xalign", &g->label_set_xalign}, {"gtk_label_set_selectable", &g->label_set_selectable}, {"gtk_button_new_with_label", &g->button_new_with_label},
        {"gtk_check_button_new_with_label", &g->check_button_new_with_label}, {"gtk_toggle_button_get_active", &g->toggle_get_active},
        {"gtk_toggle_button_set_active", &g->toggle_set_active}, {"gtk_entry_new", &g->entry_new},
        {"gtk_entry_set_text", &g->entry_set_text}, {"gtk_entry_get_text", &g->entry_get_text},
        {"gtk_entry_set_visibility", &g->entry_set_visibility}, {"gtk_entry_set_placeholder_text", &g->entry_set_placeholder},
        {"gtk_combo_box_text_new", &g->combo_new}, {"gtk_combo_box_text_append", &g->combo_append},
        {"gtk_combo_box_text_remove_all", &g->combo_remove_all}, {"gtk_combo_box_set_active_id", &g->combo_set_active_id},
        {"gtk_combo_box_get_active_id", &g->combo_get_active_id}, {"gtk_combo_box_set_active", &g->combo_set_active},
        {"gtk_scale_new_with_range", &g->scale_new_with_range}, {"gtk_range_set_value", &g->range_set_value},
        {"gtk_range_get_value", &g->range_get_value}, {"gtk_image_new_from_file", &g->image_new_from_file},
        {"gtk_image_set_from_file", &g->image_set_from_file}, {"gtk_css_provider_new", &g->css_provider_new},
        {"gtk_css_provider_load_from_data", &g->css_load_data}, {"gtk_style_context_add_provider_for_screen", &g->css_add_for_screen},
    };
    const LbSymEntry gobj_syms[] = {{"g_signal_connect_data", &g->signal_connect_data}};
    const LbSymEntry glib_syms[] = {{"g_idle_add", &g->idle_add}, {"g_free", &g->g_free}};
    return lb_bind_syms(g->so_gtk, gtk_syms, sizeof(gtk_syms) / sizeof(gtk_syms[0]))
        && lb_bind_syms(g->so_gobj, gobj_syms, sizeof(gobj_syms) / sizeof(gobj_syms[0]))
        && lb_bind_syms(g->so_glib, glib_syms, sizeof(glib_syms) / sizeof(glib_syms[0]));
}

static void lb_connect(GtkApi *g, void *inst, const char *sig, uintptr_t fn_addr, void *data) {
    LbGCallback cb;
    memcpy(&cb, &fn_addr, sizeof(cb));
    g->signal_connect_data(inst, sig, cb, data, NULL, 0);
}

static void lb_theme_hex(const char *js, const char *key, const char *fallback, char *dst, size_t cap) {
    lb_json_str(js, key, dst, cap);
    if (dst[0] != '#' || strlen(dst) != 7) snprintf(dst, cap, "%s", fallback);
}

static void lb_apply_cyber_css(GtkApi *g, void *win) {
    char th[1024], bg[16], panel[16], sf[16], sf_f[16], br[16], ac[16], fg[16], mu[16], css[1536];
    th[0] = '\0';
    (void)lb_read_small_file("/etc/linuxbox/theme.json", th, sizeof(th));
    lb_theme_hex(th, "bg", "#070A10", bg, sizeof(bg));
    lb_theme_hex(th, "panel", "#0D1320", panel, sizeof(panel));
    lb_theme_hex(th, "surface", "#121828", sf, sizeof(sf));
    lb_theme_hex(th, "surface_focus", "#1A243C", sf_f, sizeof(sf_f));
    lb_theme_hex(th, "border", "#1E293B", br, sizeof(br));
    lb_theme_hex(th, "accent", "#38BDF8", ac, sizeof(ac));
    lb_theme_hex(th, "fg", "#F4F7FB", fg, sizeof(fg));
    lb_theme_hex(th, "muted", "#9AA7B8", mu, sizeof(mu));
    snprintf(css, sizeof(css),
        "window, scrolledwindow, viewport { background: %s; color: %s; font-size: 12pt; }\n"
        "notebook header { background: %s; border-bottom: 1px solid %s; }\n"
        "notebook tab { padding: 8px 16px; color: %s; font-weight: bold; }\n"
        "notebook tab:checked { color: %s; border-bottom: 2px solid %s; }\n"
        "frame { border: 1px solid %s; border-radius: 8px; padding: 6px; background: %s; }\n"
        "frame > label { color: %s; font-weight: bold; padding: 0 6px; }\n"
        "button { background: %s; color: %s; border: 1px solid %s; border-radius: 6px; padding: 5px 10px; }\n"
        "button:hover { background: %s; border-color: %s; }\n"
        "entry, combobox button { background: %s; color: %s; border: 1px solid %s; border-radius: 5px; }\n",
        bg, fg, panel, br, mu, ac, ac, br, panel, ac, sf, fg, br, sf_f, ac, bg, fg, br);
    void *prov = g->css_provider_new();
    if (prov && g->css_load_data(prov, css, (ssize_t)strlen(css), NULL)) {
        g->css_add_for_screen(g->widget_get_screen(win), prov, 600u);
    }
}

static void *lb_frame_box(GtkApi *g, void *parent_box, const char *title, int spacing) {
    void *fr = g->frame_new(title);
    void *vbox = g->box_new(1, spacing);
    g->container_set_border_width(vbox, 8);
    g->container_add(fr, vbox);
    g->box_pack_start(parent_box, fr, 0, 1, 0);
    return vbox;
}

static void *lb_left_label(GtkApi *g, void *box, const char *txt) {
    void *l = g->label_new(txt);
    g->widget_set_halign(l, 1);
    g->label_set_xalign(l, 0.0f);
    g->label_set_line_wrap(l, 1);
    g->label_set_line_wrap_mode(l, 2);
    g->label_set_max_width_chars(l, 44);
    g->box_pack_start(box, l, 0, 1, 0);
    return l;
}

#endif
