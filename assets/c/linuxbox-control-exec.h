/* Subprocess execvp/pipe runner & async pthread task dispatcher for linuxbox-control. */
#ifndef LINUXBOX_CONTROL_EXEC_H
#define LINUXBOX_CONTROL_EXEC_H

#include "linuxbox-control-gtk.h"
#include "linuxbox-json-util.h"
#include <errno.h>
#include <pthread.h>
#include <sys/wait.h>
#include <unistd.h>

#define LB_DAEMON_BIN "/usr/local/bin/linuxbox-daemon"

static int lb_run_cmd(const char *const argv[], const char *stdin_str, char *out, size_t cap) {
    int out_p[2] = {-1, -1}, in_p[2] = {-1, -1};
    if (out && cap > 0) out[0] = '\0';
    if (pipe(out_p) != 0) return 1;
    if (stdin_str && pipe(in_p) != 0) { close(out_p[0]); close(out_p[1]); return 1; }

    pid_t pid = fork();
    if (pid < 0) {
        close(out_p[0]); close(out_p[1]);
        if (stdin_str) { close(in_p[0]); close(in_p[1]); }
        return 1;
    }
    if (pid == 0) {
        if (stdin_str) { dup2(in_p[0], STDIN_FILENO); close(in_p[0]); close(in_p[1]); }
        dup2(out_p[1], STDOUT_FILENO);
        dup2(out_p[1], STDERR_FILENO);
        close(out_p[0]); close(out_p[1]);
        execvp(argv[0], (char *const *)(void *)argv);
        _exit(127);
    }
    close(out_p[1]);
    if (stdin_str) {
        close(in_p[0]);
        size_t slen = strlen(stdin_str);
        if (slen > 0) { ssize_t w = write(in_p[1], stdin_str, slen); (void)w; }
        ssize_t nl = write(in_p[1], "\n", 1);
        (void)nl;
        close(in_p[1]);
    }
    size_t pos = 0;
    if (out && cap > 1) {
        while (pos + 1 < cap) {
            ssize_t n = read(out_p[0], out + pos, cap - 1 - pos);
            if (n > 0) pos += (size_t)n;
            else if (n < 0 && errno == EINTR) continue;
            else break;
        }
        out[pos] = '\0';
    }
    char drain[512];
    for (;;) {
        ssize_t d = read(out_p[0], drain, sizeof(drain));
        if (d > 0) continue;
        if (d < 0 && errno == EINTR) continue;
        break;
    }
    close(out_p[0]);
    int st = 0;
    while (waitpid(pid, &st, 0) < 0 && errno == EINTR) {}
    return WIFEXITED(st) ? WEXITSTATUS(st) : 1;
}

typedef void (*LbAsyncDoneFn)(void *ctx, int rc, const char *output);

typedef struct {
    GtkApi *g;
    char *argv_buf[16];
    char *stdin_dup;
    LbAsyncDoneFn done;
    void *ctx;
    int rc;
    char out[8192];
} LbAsyncTask;

static int lb_idle_finish(void *ptr) {
    LbAsyncTask *t = (LbAsyncTask *)ptr;
    t->done(t->ctx, t->rc, t->out);
    for (int i = 0; i < 16 && t->argv_buf[i]; i++) free(t->argv_buf[i]);
    free(t->stdin_dup);
    free(t);
    return 0;
}

static void *lb_async_worker(void *ptr) {
    LbAsyncTask *t = (LbAsyncTask *)ptr;
    t->rc = lb_run_cmd((const char *const *)t->argv_buf, t->stdin_dup, t->out, sizeof(t->out));
    t->g->idle_add(lb_idle_finish, t);
    return NULL;
}

static void lb_run_async(GtkApi *g, const char *const argv[], const char *stdin_str, LbAsyncDoneFn done, void *ctx) {
    LbAsyncTask *t = (LbAsyncTask *)calloc(1, sizeof(LbAsyncTask));
    if (!t) return;
    t->g = g;
    t->done = done;
    t->ctx = ctx;
    for (int i = 0; i < 15 && argv[i]; i++) t->argv_buf[i] = strdup(argv[i]);
    if (stdin_str) t->stdin_dup = strdup(stdin_str);
    pthread_t th;
    pthread_attr_t attr;
    pthread_attr_init(&attr);
    pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED);
    if (pthread_create(&th, &attr, lb_async_worker, t) != 0) {
        t->rc = lb_run_cmd(argv, stdin_str, t->out, sizeof(t->out));
        lb_idle_finish(t);
    }
    pthread_attr_destroy(&attr);
}

static void lb_set_status_markup(GtkApi *g, void *lbl, int ok, const char *msg) {
    char buf[512];
    snprintf(buf, sizeof(buf), "<span foreground=\"%s\"><b>%s</b></span>", ok ? "#34d399" : "#f87171", msg);
    g->label_set_markup(lbl, buf);
}

#endif
