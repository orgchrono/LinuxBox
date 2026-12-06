/* LinuxBox low-CPU C11 GPIO PWM helper using standard <linux/gpio.h> ABI.
 * Protocol on stdin:
 *   SET <freq_hz> /dev/gpiochipN:<line>:<duty> ...
 *   CLEAR
 */
#define _GNU_SOURCE

#include <errno.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>

#include "linuxbox-led-pwm-gpio.h"

static volatile sig_atomic_t g_stop = 0;
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_wake_cond;
static pthread_cond_t g_done_cond = PTHREAD_COND_INITIALIZER;
static pwm_cfg_t g_pending;
static unsigned long g_pending_seq = 0;
static unsigned long g_applied_seq = 0;

static void on_signal(int sig) {
    (void)sig;
    g_stop = 1;
}

static void *pwm_worker(void *arg) {
    (void)arg;
    init_pwm_realtime();

    pwm_cfg_t active;
    memset(&active, 0, sizeof(active));
    for (int i = 0; i < MAX_PWM_PINS; i++) {
        active.pins[i].hfd = -1;
    }

    pthread_mutex_lock(&g_lock);
    for (;;) {
        while (!g_stop && (g_pending_seq != g_applied_seq || active.count == 0)) {
            if (g_pending_seq != g_applied_seq) {
                pwm_cfg_t next_cfg = g_pending;
                unsigned long seq = g_pending_seq;
                pthread_mutex_unlock(&g_lock);
                open_active_pins(&active, &next_cfg);
                pthread_mutex_lock(&g_lock);
                g_applied_seq = seq;
                pthread_cond_broadcast(&g_done_cond);
                continue;
            }
            pthread_cond_wait(&g_wake_cond, &g_lock);
        }
        if (g_stop) {
            break;
        }

        long period_ns = active.period_ns;
        int n = active.count;
        pthread_mutex_unlock(&g_lock);
        struct timespec t0 = {0, 0}, edge_now, target;
        for (int i = 0; i < n; i++) {
            set_pin_val(active.pins[i].hfd, 1);
        }
        clock_gettime(CLOCK_MONOTONIC, &t0);

        pthread_mutex_lock(&g_lock);
        int aborted = 0;
        long long worst_over = 0;
        int i = 0;
        while (i < n && !g_stop && g_pending_seq == g_applied_seq) {
            int d = active.pins[i].duty;
            long off_ns = (long)(((double)period_ns) * ((double)d / 100.0));
            add_ns(&target, &t0, off_ns);
            while (!g_stop && g_pending_seq == g_applied_seq) {
                if (pthread_cond_timedwait(&g_wake_cond, &g_lock, &target) == ETIMEDOUT) {
                    break;
                }
            }
            clock_gettime(CLOCK_MONOTONIC, &edge_now);
            long long over = diff_ns(&edge_now, &target);
            if (over > worst_over) worst_over = over;
            while (i < n && active.pins[i].duty == d) {
                set_pin_val(active.pins[i].hfd, 0);
                i++;
            }
            if (g_stop || g_pending_seq != g_applied_seq) {
                aborted = 1;
                break;
            }
        }
        if (!aborted && !g_stop && g_pending_seq == g_applied_seq) {
            long extra_off = (worst_over > period_ns) ? period_ns : (long)(worst_over > 0 ? worst_over : 0);
            add_ns(&target, &t0, period_ns + extra_off);
            while (!g_stop && g_pending_seq == g_applied_seq) {
                if (pthread_cond_timedwait(&g_wake_cond, &g_lock, &target) == ETIMEDOUT) {
                    break;
                }
            }
        }
    }
    pthread_cond_broadcast(&g_done_cond);
    pthread_mutex_unlock(&g_lock);
    close_active_pins(&active);
    return NULL;
}

static void apply_command_line(char *line) {
    pwm_cfg_t next_cfg;
    memset(&next_cfg, 0, sizeof(next_cfg));
    for (int i = 0; i < MAX_PWM_PINS; i++) {
        next_cfg.pins[i].hfd = -1;
    }
    next_cfg.freq_hz = 125.0;
    next_cfg.period_ns = 8000000L;

    char *saveptr = NULL;
    char *cmd = strtok_r(line, " \t\r\n", &saveptr);
    if (!cmd) {
        return;
    }
    if (strcmp(cmd, "CLEAR") == 0) {
        next_cfg.count = 0;
    } else if (strcmp(cmd, "SET") == 0) {
        char *freq_tok = strtok_r(NULL, " \t\r\n", &saveptr);
        if (freq_tok) {
            double f = strtod(freq_tok, NULL);
            if (f < 20.0) f = 20.0;
            if (f > 250.0) f = 250.0;
            next_cfg.freq_hz = f;
            next_cfg.period_ns = (long)(1000000000.0 / f);
        }
        char *tok;
        while (next_cfg.count < MAX_PWM_PINS && (tok = strtok_r(NULL, " \t\r\n", &saveptr)) != NULL) {
            char chip[48];
            unsigned int pin_line = 0;
            int duty = 0;
            if (sscanf(tok, "%47[^:]:%u:%d", chip, &pin_line, &duty) == 3
                && strncmp(chip, "/dev/gpiochip", 13) == 0 && pin_line < 32 && duty >= 1 && duty <= 99) {
                pwm_pin_t *dst = &next_cfg.pins[next_cfg.count++];
                snprintf(dst->chip, sizeof(dst->chip), "%s", chip);
                dst->line = pin_line;
                dst->duty = duty;
                dst->hfd = -1;
            }
        }
    } else {
        return;
    }

    pthread_mutex_lock(&g_lock);
    g_pending = next_cfg;
    g_pending_seq++;
    unsigned long target_seq = g_pending_seq;
    pthread_cond_broadcast(&g_wake_cond);
    while (!g_stop && g_applied_seq < target_seq) {
        pthread_cond_wait(&g_done_cond, &g_lock);
    }
    int stopped = g_stop;
    pthread_mutex_unlock(&g_lock);
    if (!stopped) {
        printf("OK\n");
        fflush(stdout);
    }
}

int main(void) {
    struct sigaction sa;
    memset(&sa, 0, sizeof(sa));
    sa.sa_handler = on_signal;
    sigaction(SIGTERM, &sa, NULL);
    sigaction(SIGINT, &sa, NULL);

    pthread_condattr_t cattr;
    pthread_condattr_init(&cattr);
    pthread_condattr_setclock(&cattr, CLOCK_MONOTONIC);
    pthread_cond_init(&g_wake_cond, &cattr);
    pthread_condattr_destroy(&cattr);

    pthread_t th;
    if (pthread_create(&th, NULL, pwm_worker, NULL) != 0) {
        return 1;
    }

    char buf[1024];
    size_t used = 0;
    while (!g_stop) {
        struct pollfd pfd = { .fd = STDIN_FILENO, .events = POLLIN };
        int prc = poll(&pfd, 1, 250);
        if (prc < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (prc == 0) continue;
        if (pfd.revents & (POLLIN | POLLHUP)) {
            ssize_t nread = read(STDIN_FILENO, buf + used, sizeof(buf) - 1 - used);
            if (nread <= 0) {
                if (nread < 0 && errno == EINTR) continue;
                break;
            }
            used += (size_t)nread;
            buf[used] = '\0';
            char *start = buf, *nl;
            while ((nl = strchr(start, '\n')) != NULL) {
                *nl = '\0';
                apply_command_line(start);
                start = nl + 1;
            }
            size_t rem = used - (size_t)(start - buf);
            if (rem > 0 && start != buf) memmove(buf, start, rem);
            used = (rem < sizeof(buf) - 1) ? rem : 0;
        }
    }

    g_stop = 1;
    pthread_mutex_lock(&g_lock);
    pthread_cond_broadcast(&g_wake_cond);
    pthread_cond_broadcast(&g_done_cond);
    pthread_mutex_unlock(&g_lock);
    pthread_join(th, NULL);
    pthread_cond_destroy(&g_wake_cond);
    pthread_cond_destroy(&g_done_cond);
    return 0;
}
