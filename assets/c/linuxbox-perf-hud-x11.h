/* Dynamic dlopen X11/Xft bindings and strict C11 ABI definitions for linuxbox-perf-hud. */
#ifndef LINUXBOX_PERF_HUD_X11_H
#define LINUXBOX_PERF_HUD_X11_H

#include <dlfcn.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

typedef struct _XDisplay Display;
typedef unsigned long XID;
typedef XID Window;
typedef XID Drawable;
typedef XID Pixmap;
typedef XID Colormap;
typedef XID Atom;
typedef void *GC;
typedef void Visual;

enum {
    HUD_EV_BUTTON_PRESS = 4,
    HUD_EV_EXPOSE = 12,
    HUD_EV_MAP_NOTIFY = 19,
    HUD_EV_REPARENT_NOTIFY = 21,
    HUD_EV_CONFIGURE = 22,
    HUD_EV_CLIENT_MESSAGE = 33
};

#define HUD_MASK_BTN (1L << 2)
#define HUD_MASK_EXP (1L << 15)
#define HUD_MASK_CFG (1L << 17)

typedef struct {
    unsigned long pixel;
    unsigned short red, green, blue;
    char flags, pad;
} HudXColor;

typedef struct {
    unsigned short red, green, blue, alpha;
} HudRenderColor;

typedef struct {
    unsigned long pixel;
    HudRenderColor color;
} HudXftColor;

typedef struct {
    unsigned short width, height;
    short x, y;
    short xOff, yOff;
} HudGlyphInfo;

typedef struct {
    char *res_name;
    char *res_class;
} HudClassHint;

typedef struct {
    long flags;
    int input;
    int initial_state;
    XID icon_pixmap;
    Window icon_window;
    int icon_x, icon_y;
    XID icon_mask;
    XID window_group;
} HudWMHints;

typedef struct {
    int type;
    unsigned long serial;
    int send_event;
    Display *display;
    Window window, root, subwindow;
    unsigned long time;
    int x, y, x_root, y_root;
    unsigned int state, button;
    int same_screen;
} HudButtonEvent;

typedef struct {
    int type;
    unsigned long serial;
    int send_event;
    Display *display;
    Window event, window;
    int x, y, width, height, border_width;
    Window above;
    int override_redirect;
} HudConfigureEvent;

typedef struct {
    int type;
    unsigned long serial;
    int send_event;
    Display *display;
    Window window;
    Atom message_type;
    int format;
    union {
        char b[20];
        short s[10];
        long l[5];
    } data;
} HudClientMsgEvent;

typedef struct {
    long flags;
    int x, y;
    int width, height;
    int min_width, min_height;
    int max_width, max_height;
    int width_inc, height_inc;
    struct { int x, y; } min_aspect, max_aspect;
    int base_width, base_height;
    int win_gravity;
} HudSizeHints;

typedef union {
    int type;
    HudButtonEvent xbutton;
    HudConfigureEvent xconfigure;
    HudClientMsgEvent xclient;
    long pad[24];
} HudXEvent;

typedef struct {
    void *so_x11;
    void *so_xft;
    Display *(*open_display)(const char *);
    int (*close_display)(Display *);
    int (*default_screen)(Display *);
    int (*display_width)(Display *, int);
    int (*display_height)(Display *, int);
    Window (*root_window)(Display *, int);
    Visual *(*default_visual)(Display *, int);
    int (*default_depth)(Display *, int);
    Colormap (*default_colormap)(Display *, int);
    int (*connection_number)(Display *);
    Window (*create_simple_window)(
        Display *, Window, int, int, unsigned int, unsigned int,
        unsigned int, unsigned long, unsigned long);
    int (*destroy_window)(Display *, Window);
    int (*map_window)(Display *, Window);
    int (*unmap_window)(Display *, Window);
    int (*move_resize_window)(Display *, Window, int, int, unsigned int, unsigned int);
    int (*select_input)(Display *, Window, long);
    int (*store_name)(Display *, Window, const char *);
    int (*set_class_hint)(Display *, Window, HudClassHint *);
    HudWMHints *(*alloc_wm_hints)(void);
    int (*set_wm_hints)(Display *, Window, HudWMHints *);
    void (*set_wm_normal_hints)(Display *, Window, HudSizeHints *);
    Atom (*intern_atom)(Display *, const char *, int);
    int (*change_property)(
        Display *, Window, Atom, Atom, int, int, const unsigned char *, int);
    int (*set_wm_protocols)(Display *, Window, Atom *, int);
    GC (*create_gc)(Display *, Drawable, unsigned long, void *);
    int (*free_gc)(Display *, GC);
    int (*set_foreground)(Display *, GC, unsigned long);
    int (*fill_rectangle)(Display *, Drawable, GC, int, int, unsigned int, unsigned int);
    int (*draw_rectangle)(Display *, Drawable, GC, int, int, unsigned int, unsigned int);
    int (*draw_line)(Display *, Drawable, GC, int, int, int, int);
    int (*draw_string)(Display *, Drawable, GC, int, int, const char *, int);
    Pixmap (*create_pixmap)(Display *, Drawable, unsigned int, unsigned int, unsigned int);
    int (*free_pixmap)(Display *, Pixmap);
    int (*copy_area)(Display *, Drawable, Drawable, GC, int, int, unsigned int, unsigned int, int, int);
    int (*parse_color)(Display *, Colormap, const char *, HudXColor *);
    int (*alloc_color)(Display *, Colormap, HudXColor *);
    int (*pending)(Display *);
    int (*next_event)(Display *, HudXEvent *);
    int (*flush)(Display *);
    int (*xfree)(void *);

    void *(*xft_font_open_name)(Display *, int, const char *);
    void (*xft_font_close)(Display *, void *);
    void *(*xft_draw_create)(Display *, Drawable, Visual *, Colormap);
    void (*xft_draw_destroy)(void *);
    int (*xft_color_alloc_value)(Display *, Visual *, Colormap, const HudRenderColor *, HudXftColor *);
    void (*xft_text_extents_utf8)(Display *, void *, const unsigned char *, int, HudGlyphInfo *);
    void (*xft_draw_string_utf8)(void *, const HudXftColor *, void *, int, int, const unsigned char *, int);
} HudXApi;

typedef struct {
    const char *name;
    void *slot;
} HudSymEntry;

static int hud_bind_table(void *lib, const HudSymEntry *entries, size_t count) {
    if (!lib) return 0;
    for (size_t i = 0; i < count; i++) {
        void *sym = dlsym(lib, entries[i].name);
        if (!sym) return 0;
        memcpy(entries[i].slot, &sym, sizeof(sym));
    }
    return 1;
}

static int hud_load_xapi(HudXApi *x) {
    memset(x, 0, sizeof(*x));
    x->so_x11 = dlopen("libX11.so.6", RTLD_LAZY);
    if (!x->so_x11) return 0;

    const HudSymEntry core[] = {
        {"XOpenDisplay", &x->open_display},
        {"XCloseDisplay", &x->close_display},
        {"XDefaultScreen", &x->default_screen},
        {"XDisplayWidth", &x->display_width},
        {"XDisplayHeight", &x->display_height},
        {"XRootWindow", &x->root_window},
        {"XDefaultVisual", &x->default_visual},
        {"XDefaultDepth", &x->default_depth},
        {"XDefaultColormap", &x->default_colormap},
        {"XConnectionNumber", &x->connection_number},
        {"XCreateSimpleWindow", &x->create_simple_window},
        {"XDestroyWindow", &x->destroy_window},
        {"XMapWindow", &x->map_window},
        {"XUnmapWindow", &x->unmap_window},
        {"XMoveResizeWindow", &x->move_resize_window},
        {"XSelectInput", &x->select_input},
        {"XStoreName", &x->store_name},
        {"XSetClassHint", &x->set_class_hint},
        {"XAllocWMHints", &x->alloc_wm_hints},
        {"XSetWMHints", &x->set_wm_hints},
        {"XSetWMNormalHints", &x->set_wm_normal_hints},
        {"XInternAtom", &x->intern_atom},
        {"XChangeProperty", &x->change_property},
        {"XSetWMProtocols", &x->set_wm_protocols},
        {"XCreateGC", &x->create_gc},
        {"XFreeGC", &x->free_gc},
        {"XSetForeground", &x->set_foreground},
        {"XFillRectangle", &x->fill_rectangle},
        {"XDrawRectangle", &x->draw_rectangle},
        {"XDrawLine", &x->draw_line},
        {"XDrawString", &x->draw_string},
        {"XCreatePixmap", &x->create_pixmap},
        {"XFreePixmap", &x->free_pixmap},
        {"XCopyArea", &x->copy_area},
        {"XParseColor", &x->parse_color},
        {"XAllocColor", &x->alloc_color},
        {"XPending", &x->pending},
        {"XNextEvent", &x->next_event},
        {"XFlush", &x->flush},
        {"XFree", &x->xfree},
    };
    if (!hud_bind_table(x->so_x11, core, sizeof(core) / sizeof(core[0]))) {
        dlclose(x->so_x11);
        x->so_x11 = NULL;
        return 0;
    }

    x->so_xft = dlopen("libXft.so.2", RTLD_LAZY);
    if (x->so_xft) {
        const HudSymEntry xft[] = {
            {"XftFontOpenName", &x->xft_font_open_name},
            {"XftFontClose", &x->xft_font_close},
            {"XftDrawCreate", &x->xft_draw_create},
            {"XftDrawDestroy", &x->xft_draw_destroy},
            {"XftColorAllocValue", &x->xft_color_alloc_value},
            {"XftTextExtentsUtf8", &x->xft_text_extents_utf8},
            {"XftDrawStringUtf8", &x->xft_draw_string_utf8},
        };
        if (!hud_bind_table(x->so_xft, xft, sizeof(xft) / sizeof(xft[0]))) {
            dlclose(x->so_xft);
            x->so_xft = NULL;
        }
    }
    return 1;
}

#endif
