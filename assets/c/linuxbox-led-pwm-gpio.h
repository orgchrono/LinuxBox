/* GPIO handle lifecycle, Hi-Z release, and timing helpers for linuxbox-led-pwm. */
#ifndef LINUXBOX_LED_PWM_GPIO_H
#define LINUXBOX_LED_PWM_GPIO_H

#include <fcntl.h>
#include <linux/gpio.h>
#include <sched.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#define MAX_PWM_PINS 8

typedef struct {
    char chip[48];
    unsigned int line;
    int duty;
    int hfd;
} pwm_pin_t;

typedef struct {
    double freq_hz;
    long period_ns;
    int count;
    pwm_pin_t pins[MAX_PWM_PINS];
} pwm_cfg_t;

static void add_ns(struct timespec *out, const struct timespec *base, long delta_ns) {
    long long ns = (long long)base->tv_nsec + delta_ns;
    out->tv_sec = base->tv_sec + (time_t)(ns / 1000000000LL);
    out->tv_nsec = (long)(ns % 1000000000LL);
    if (out->tv_nsec < 0) {
        out->tv_sec -= 1;
        out->tv_nsec += 1000000000L;
    }
}

static long long diff_ns(const struct timespec *a, const struct timespec *b) {
    return ((long long)a->tv_sec - (long long)b->tv_sec) * 1000000000LL
         + ((long long)a->tv_nsec - (long long)b->tv_nsec);
}

static void release_pin_hiz(const pwm_pin_t *pin) {
    int cfd;
    struct gpiohandle_request req;

    if (pin->hfd >= 0) {
        close(pin->hfd);
    }
    cfd = open(pin->chip, O_RDONLY | O_CLOEXEC);
    if (cfd < 0) {
        return;
    }
    memset(&req, 0, sizeof(req));
    req.lineoffsets[0] = pin->line;
    req.flags = GPIOHANDLE_REQUEST_INPUT;
    snprintf(req.consumer_label, sizeof(req.consumer_label), "linuxbox-led-hiz");
    req.lines = 1;
    if (ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL, &req) == 0 && req.fd >= 0) {
        close(req.fd);
    }
    close(cfd);
}

static void close_active_pins(pwm_cfg_t *cfg) {
    for (int i = 0; i < cfg->count; i++) {
        release_pin_hiz(&cfg->pins[i]);
        cfg->pins[i].hfd = -1;
    }
    cfg->count = 0;
}

static int cmp_pin_duty(const void *a, const void *b) {
    const pwm_pin_t *pa = (const pwm_pin_t *)a;
    const pwm_pin_t *pb = (const pwm_pin_t *)b;
    return (pa->duty > pb->duty) - (pa->duty < pb->duty);
}

static int find_pin_idx(const pwm_cfg_t *cfg, const pwm_pin_t *pin) {
    for (int i = 0; i < cfg->count; i++) {
        if (cfg->pins[i].line == pin->line && strcmp(cfg->pins[i].chip, pin->chip) == 0) {
            return i;
        }
    }
    return -1;
}

/* Reuses open GPIO handles across duty updates to avoid LED flicker during transitions. */
static void open_active_pins(pwm_cfg_t *active, const pwm_cfg_t *next_cfg) {
    for (int i = 0; i < active->count; i++) {
        if (find_pin_idx(next_cfg, &active->pins[i]) < 0) {
            release_pin_hiz(&active->pins[i]);
            active->pins[i].hfd = -1;
        }
    }
    pwm_cfg_t rebuilt;
    memset(&rebuilt, 0, sizeof(rebuilt));
    rebuilt.freq_hz = next_cfg->freq_hz;
    rebuilt.period_ns = next_cfg->period_ns;
    for (int i = 0; i < MAX_PWM_PINS; i++) {
        rebuilt.pins[i].hfd = -1;
    }

    for (int i = 0; i < next_cfg->count; i++) {
        pwm_pin_t p = next_cfg->pins[i];
        int old_i = find_pin_idx(active, &p);
        if (old_i >= 0 && active->pins[old_i].hfd >= 0) {
            p.hfd = active->pins[old_i].hfd;
            active->pins[old_i].hfd = -1;
            rebuilt.pins[rebuilt.count++] = p;
            continue;
        }
        int cfd = open(p.chip, O_RDONLY | O_CLOEXEC);
        if (cfd < 0) {
            continue;
        }
        struct gpiohandle_request req;
        memset(&req, 0, sizeof(req));
        req.lineoffsets[0] = p.line;
        req.flags = GPIOHANDLE_REQUEST_OUTPUT;
        req.default_values[0] = 0;
        snprintf(req.consumer_label, sizeof(req.consumer_label), "linuxbox-led-pwm");
        req.lines = 1;
        if (ioctl(cfd, GPIO_GET_LINEHANDLE_IOCTL, &req) == 0 && req.fd >= 0) {
            p.hfd = req.fd;
            rebuilt.pins[rebuilt.count++] = p;
        }
        close(cfd);
    }
    *active = rebuilt;
    if (active->count > 1) {
        qsort(active->pins, (size_t)active->count, sizeof(pwm_pin_t), cmp_pin_duty);
    }
}

static void set_pin_val(int hfd, uint8_t val) {
    struct gpiohandle_data data;
    memset(&data, 0, sizeof(data));
    data.values[0] = val;
    (void)ioctl(hfd, GPIOHANDLE_SET_LINE_VALUES_IOCTL, &data);
}

static void init_pwm_realtime(void) {
    int cgfd = open("/sys/fs/cgroup/cgroup.procs", O_WRONLY | O_CLOEXEC);
    if (cgfd >= 0) {
        char pid_buf[32];
        int pn = snprintf(pid_buf, sizeof(pid_buf), "%ld\n", (long)getpid());
        if (pn > 0) {
            ssize_t wr = write(cgfd, pid_buf, (size_t)pn);
            (void)wr;
        }
        close(cgfd);
    }
    long ncpu = sysconf(_SC_NPROCESSORS_ONLN);
    if (ncpu > 1) {
        long target = (ncpu < CPU_SETSIZE) ? (ncpu - 1) : (CPU_SETSIZE - 1);
        cpu_set_t cpus;
        CPU_ZERO(&cpus);
        CPU_SET((int)target, &cpus);
        (void)sched_setaffinity(0, sizeof(cpus), &cpus);
    }
    (void)mlockall(MCL_CURRENT | MCL_FUTURE);
    (void)prctl(PR_SET_TIMERSLACK, 1UL, 0UL, 0UL, 0UL);
    struct sched_param sp;
    memset(&sp, 0, sizeof(sp));
    sp.sched_priority = 20;
    if (syscall(SYS_sched_setscheduler, 0, SCHED_FIFO, &sp) != 0) {
        (void)setpriority(PRIO_PROCESS, (id_t)syscall(SYS_gettid), -15);
    }
}

#endif /* LINUXBOX_LED_PWM_GPIO_H */
