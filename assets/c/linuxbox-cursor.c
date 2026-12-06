/* X11 cursor visibility daemon controlled via SIGUSR1 (hide) / SIGUSR2 (show). */
#define _POSIX_C_SOURCE 200809L

#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/file.h>
#include <time.h>
#include <unistd.h>

typedef struct _XDisplay Display;
typedef unsigned long Window;
typedef int Bool;

typedef Display *(*fn_open_display_t)(const char *);
typedef int (*fn_close_display_t)(Display *);
typedef Window (*fn_default_root_t)(Display *);
typedef int (*fn_flush_t)(Display *);
typedef Bool (*fn_query_pointer_t)(
    Display *, Window, Window *, Window *, int *, int *, int *, int *, unsigned int *);
typedef void (*fn_xfixes_cursor_t)(Display *, Window);

#define RESOLVE_SYM(lib, name, dst)                                               \
    do {                                                                          \
        union {                                                                   \
            void *ptr;                                                            \
            __typeof__(dst) fn;                                                   \
        } u;                                                                      \
        u.ptr = dlsym((lib), (name));                                             \
        (dst) = u.fn;                                                             \
    } while (0)

static volatile sig_atomic_t g_pending = 0;
static volatile sig_atomic_t g_stop = 0;

static void on_sig_hide(int sig) {
    (void)sig;
    g_pending = 1;
}

static void on_sig_show(int sig) {
    (void)sig;
    g_pending = 2;
}

static void on_sig_stop(int sig) {
    (void)sig;
    g_stop = 1;
}

static const char *write_pid_file(void) {
    const char *cands[2] = {"/run/linuxbox-cursor.pid", "/tmp/linuxbox-cursor.pid"};
    for (int i = 0; i < 2; i++) {
        FILE *f = fopen(cands[i], "w");
        if (f) {
            fprintf(f, "%ld\n", (long)getpid());
            fclose(f);
            return cands[i];
        }
    }
    return NULL;
}

static void install_signal(int sig, void (*handler)(int)) {
    struct sigaction sa = {0};
    sa.sa_handler = handler;
    sigemptyset(&sa.sa_mask);
    sigaction(sig, &sa, NULL);
}

int main(void) {
    int lock_fd = open("/tmp/linuxbox-cursor.lock", O_CREAT | O_RDWR, 0600);
    if (lock_fd >= 0 && flock(lock_fd, LOCK_EX | LOCK_NB) != 0) {
        close(lock_fd);
        return 0;
    }

    void *x11 = dlopen("libX11.so.6", RTLD_LAZY);
    void *xfixes = dlopen("libXfixes.so.3", RTLD_LAZY);
    if (!x11 || !xfixes) {
        if (xfixes) dlclose(xfixes);
        if (x11) dlclose(x11);
        return 0;
    }

    fn_open_display_t p_open = NULL;
    fn_close_display_t p_close = NULL;
    fn_default_root_t p_root = NULL;
    fn_flush_t p_flush = NULL;
    fn_query_pointer_t p_qptr = NULL;
    fn_xfixes_cursor_t p_hide = NULL;
    fn_xfixes_cursor_t p_show = NULL;

    RESOLVE_SYM(x11, "XOpenDisplay", p_open);
    RESOLVE_SYM(x11, "XCloseDisplay", p_close);
    RESOLVE_SYM(x11, "XDefaultRootWindow", p_root);
    RESOLVE_SYM(x11, "XFlush", p_flush);
    RESOLVE_SYM(x11, "XQueryPointer", p_qptr);
    RESOLVE_SYM(xfixes, "XFixesHideCursor", p_hide);
    RESOLVE_SYM(xfixes, "XFixesShowCursor", p_show);

    if (!p_open || !p_close || !p_root || !p_flush || !p_qptr || !p_hide || !p_show) {
        dlclose(xfixes);
        dlclose(x11);
        return 0;
    }

    Display *dpy = NULL;
    for (int i = 0; i < 15 && !g_stop; i++) {
        dpy = p_open(NULL);
        if (dpy) break;
        struct timespec ts = {0, 200000000L};
        nanosleep(&ts, NULL);
    }
    if (!dpy) {
        dlclose(xfixes);
        dlclose(x11);
        return 0;
    }

    install_signal(SIGUSR1, on_sig_hide);
    install_signal(SIGUSR2, on_sig_show);
    install_signal(SIGTERM, on_sig_stop);
    install_signal(SIGINT, on_sig_stop);
    install_signal(SIGHUP, on_sig_stop);

    const char *pid_path = write_pid_file();
    Window root = p_root(dpy);
    p_hide(dpy, root);
    p_flush(dpy);
    int hidden = 1;

    Window rw = 0, cw = 0;
    int last_x = 0, last_y = 0, wx = 0, wy = 0;
    unsigned int mask = 0;
    p_qptr(dpy, root, &rw, &cw, &last_x, &last_y, &wx, &wy, &mask);

    while (!g_stop) {
        struct timespec ts = {0, 120000000L};
        nanosleep(&ts, NULL);
        sig_atomic_t req = g_pending;
        if (req == 1) {
            g_pending = 0;
            if (!hidden) {
                p_hide(dpy, root);
                p_flush(dpy);
                hidden = 1;
            }
            p_qptr(dpy, root, &rw, &cw, &last_x, &last_y, &wx, &wy, &mask);
        } else if (req == 2) {
            g_pending = 0;
            if (hidden) {
                p_show(dpy, root);
                p_flush(dpy);
                hidden = 0;
            }
            p_qptr(dpy, root, &rw, &cw, &last_x, &last_y, &wx, &wy, &mask);
        } else if (hidden) {
            int rx = last_x, ry = last_y;
            if (p_qptr(dpy, root, &rw, &cw, &rx, &ry, &wx, &wy, &mask)) {
                int dx = rx - last_x;
                int dy = ry - last_y;
                if (dx < 0) dx = -dx;
                if (dy < 0) dy = -dy;
                if (dx + dy > 6) {
                    p_show(dpy, root);
                    p_flush(dpy);
                    hidden = 0;
                    last_x = rx;
                    last_y = ry;
                }
            }
        } else {
            p_qptr(dpy, root, &rw, &cw, &last_x, &last_y, &wx, &wy, &mask);
        }
    }

    if (hidden) {
        p_show(dpy, root);
        p_flush(dpy);
    }
    if (pid_path) remove(pid_path);
    if (lock_fd >= 0) close(lock_fd);
    p_close(dpy);
    dlclose(xfixes);
    dlclose(x11);
    return 0;
}
