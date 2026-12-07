/* Shared text, proc, PID, and i18n helpers for linuxbox-splash. */
#ifndef LINUXBOX_SPLASH_UTIL_H
#define LINUXBOX_SPLASH_UTIL_H

#include <arpa/inet.h>
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

typedef struct {
    char ch;
    uint8_t c[5];
} Glyph;

static const Glyph kFont[] = {
    {' ',{0,0,0,0,0}},{'.',{0,96,96,0,0}},{'-',{8,8,8,8,8}},{'/',{32,16,8,4,2}},
    {'A',{126,17,17,17,126}},{'B',{127,73,73,73,54}},{'C',{62,65,65,65,34}},{'D',{127,65,65,34,28}},
    {'E',{127,73,73,73,65}},{'F',{127,9,9,9,1}},{'G',{62,65,73,73,122}},{'H',{127,8,8,8,127}},
    {'I',{0,65,127,65,0}},{'J',{32,64,65,63,1}},{'K',{127,8,20,34,65}},{'L',{127,64,64,64,64}},
    {'M',{127,2,12,2,127}},{'N',{127,4,8,16,127}},{'O',{62,65,65,65,62}},{'P',{127,9,9,9,6}},
    {'Q',{62,65,81,33,94}},{'R',{127,9,25,41,70}},{'S',{70,73,73,73,49}},{'T',{1,1,127,1,1}},
    {'U',{63,64,64,64,63}},{'V',{31,32,64,32,31}},{'W',{127,32,24,32,127}},{'X',{99,20,8,20,99}},
    {'Y',{7,8,112,8,7}},{'Z',{97,81,73,69,67}},{'a',{32,84,84,84,120}},{'b',{127,72,68,68,56}},
    {'c',{56,68,68,68,32}},{'d',{56,68,68,72,127}},{'e',{56,84,84,84,24}},{'f',{8,126,9,1,2}},
    {'g',{12,82,82,82,62}},{'h',{127,8,4,4,120}},{'i',{0,68,125,64,0}},{'j',{32,64,68,61,0}},
    {'k',{127,16,40,68,0}},{'l',{0,65,127,64,0}},{'m',{124,4,24,4,120}},{'n',{124,8,4,4,120}},
    {'o',{56,68,68,68,56}},{'p',{124,20,20,20,8}},{'q',{8,20,20,24,124}},{'r',{124,8,4,4,8}},
    {'s',{72,84,84,84,32}},{'t',{4,63,68,64,32}},{'u',{60,64,64,32,124}},{'v',{28,32,64,32,28}},
    {'w',{60,64,48,64,60}},{'x',{68,40,16,40,68}},{'y',{12,80,80,80,60}},{'z',{68,100,84,76,68}},
    {'0',{62,81,73,69,62}},{'1',{0,66,127,64,0}},{'2',{66,97,81,73,70}},{'3',{33,65,69,75,49}},
    {'4',{24,20,18,127,16}},{'5',{39,69,69,69,57}},{'6',{60,74,73,73,48}},{'7',{1,113,9,5,3}},
    {'8',{54,73,73,73,54}},{'9',{6,73,73,41,30}},
};

static void wr_str(int fd, const char *s, size_t n) {
    size_t off = 0;
    while (fd >= 0 && off < n) {
        ssize_t w = write(fd, s + off, n - off);
        if (w < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (w == 0) break;
        off += (size_t)w;
    }
}

static uint64_t now_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ULL + (uint64_t)ts.tv_nsec;
}

static const char *env_or_rt(const char *key, char *buf, size_t n) {
    const char *v = getenv(key);
    if (v && v[0]) return v;
    FILE *f = fopen("/etc/linuxbox/runtime.env", "r");
    if (!f) return NULL;
    char line[256];
    size_t kl = strlen(key);
    while (fgets(line, sizeof(line), f)) {
        const char *p = line;
        while (*p == ' ' || *p == '\t') p++;
        if (!strncmp(p, "export ", 7)) p += 7;
        if (!strncmp(p, key, kl) && p[kl] == '=') {
            const char *val = p + kl + 1;
            size_t l = strlen(val);
            while (l > 0 && strchr("\n\r'\"", val[l - 1])) l--;
            if (*val == '\'' || *val == '"') {
                val++;
                if (l > 0) l--;
            }
            if (l > 0 && l < n) {
                memcpy(buf, val, l);
                buf[l] = '\0';
                fclose(f);
                return buf;
            }
        }
    }
    fclose(f);
    return NULL;
}

static const char *resolve_lang(void) {
    char tmp[64];
    const char *keys[] = {"LINUXBOX_LANG", "LINUXBOX_LOCALE", "LC_ALL", "LANG"};
    for (size_t i = 0; i < 4; i++) {
        const char *v = env_or_rt(keys[i], tmp, sizeof(tmp));
        if (!v) continue;
        char a = (char)tolower((unsigned char)v[0]);
        char b = (char)tolower((unsigned char)v[1]);
        if (a == 'p' && b == 't') return "pt-BR";
        if (a == 'e' && b == 's') return "es-ES";
        if (a == 'e' && b == 'n') return "en-US";
    }
    return "en-US";
}

static void fold_utf8_ascii(const char *src, char *dst, size_t n) {
    size_t i = 0;
    const unsigned char *p = (const unsigned char *)src;
    while (*p && i + 1 < n) {
        if (*p < 0x80u) {
            dst[i++] = (char)*p++;
        } else if (*p == 0xC3u && p[1] >= 0x80u) {
            unsigned char b = p[1];
            char ch = ' ';
            if (b <= 0x85u) ch = 'A'; else if (b == 0x87u) ch = 'C'; else if (b <= 0x8Bu) ch = 'E';
            else if (b <= 0x8Fu) ch = 'I'; else if (b == 0x91u) ch = 'N'; else if (b <= 0x96u) ch = 'O';
            else if (b >= 0x99u && b <= 0x9Cu) ch = 'U'; else if (b >= 0xA0u && b <= 0xA5u) ch = 'a';
            else if (b == 0xA7u) ch = 'c'; else if (b >= 0xA8u && b <= 0xABu) ch = 'e';
            else if (b >= 0xACu && b <= 0xAFu) ch = 'i'; else if (b == 0xB1u) ch = 'n';
            else if (b >= 0xB2u && b <= 0xB6u) ch = 'o'; else if (b >= 0xB9u && b <= 0xBCu) ch = 'u';
            dst[i++] = ch;
            p += 2;
        } else if ((*p & 0xE0u) == 0xC0u && p[1]) {
            p += 2;
        } else if ((*p & 0xF0u) == 0xE0u && p[1] && p[2]) {
            p += 3;
        } else if ((*p & 0xF8u) == 0xF0u && p[1] && p[2] && p[3]) {
            p += 4;
        } else {
            p++;
        }
    }
    dst[i] = '\0';
}

static int json_str(const char *hay, const char *end, const char *key, char *out, size_t n) {
    char pat[64];
    snprintf(pat, sizeof(pat), "\"%.60s\"", key);
    size_t pl = strlen(pat);
    for (const char *p = hay; (p = strstr(p, pat)) && p < end; p += pl) {
        const char *q = p + pl;
        while (q < end && strchr(" \t\n\r", *q)) q++;
        if (q >= end || *q++ != ':') continue;
        while (q < end && strchr(" \t\n\r", *q)) q++;
        if (q < end && *q == '"') {
            q++;
            size_t i = 0;
            while (q < end && *q != '"' && i + 1 < n) {
                if (*q == '\\' && q + 1 < end) q++;
                out[i++] = *q++;
            }
            out[i] = '\0';
            return i > 0;
        }
    }
    return 0;
}

static void load_label(const char *lang, const char *key, const char *fb, char *out, size_t n) {
    const char *path = getenv("LINUXBOX_I18N_JSON");
    FILE *f = fopen((path && path[0]) ? path : "/etc/linuxbox/i18n.json", "rb");
    if (f) {
        char buf[65536];
        size_t rd = fread(buf, 1, sizeof(buf) - 1, f);
        fclose(f);
        buf[rd] = '\0';
        const char *langs[2] = {lang, "en-US"};
        for (int li = 0; li < 2; li++) {
            char lp[32];
            snprintf(lp, sizeof(lp), "\"%.28s\"", langs[li]);
            const char *p = strstr(buf, lp);
            const char *sp = p ? strstr(p, "\"splash\"") : NULL;
            if (sp && json_str(sp, buf + rd, key, out, n)) return;
        }
    }
    snprintf(out, n, "%s", fb);
}

static int flag_absent(const char *path) {
    return access(path, F_OK) != 0;
}

static int cmdline_has_token(const char *tok) {
    FILE *f = fopen("/proc/cmdline", "r");
    if (!f) return 0;
    char buf[1024];
    size_t rd = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[rd] = '\0';
    size_t tl = strlen(tok);
    for (const char *p = buf; (p = strstr(p, tok)) != NULL; p += tl) {
        int left_ok = (p == buf) || p[-1] == ' ' || p[-1] == '\t';
        int right_ok = p[tl] == '\0' || p[tl] == ' ' || p[tl] == '\t' || p[tl] == '\n';
        if (left_ok && right_ok) return 1;
    }
    return 0;
}

static int read_esc_pressed(int tty_fd) {
    if (tty_fd < 0) return 0;
    unsigned char ch[16];
    ssize_t n = read(tty_fd, ch, sizeof(ch));
    if (n <= 0) return 0;
    for (ssize_t i = 0; i < n; i++) {
        if (ch[i] == 0x1bu) return 1;
    }
    return 0;
}

static uint16_t load_kodi_rpc_port(void) {
    const char *env_p = getenv("LINUXBOX_KODI_RPC_PORT");
    if (env_p && env_p[0]) {
        long pv = strtol(env_p, NULL, 10);
        if (pv > 0 && pv <= 65535) return (uint16_t)pv;
    }
    FILE *f = fopen("/etc/linuxbox/constants.json", "rb");
    if (!f) return 0;
    char buf[16384];
    size_t rd = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[rd] = '\0';
    const char *p = strstr(buf, "\"kodi_jsonrpc_port\"");
    if (!p) return 0;
    const char *col = strchr(p + 19, ':');
    if (!col) return 0;
    long pv = strtol(col + 1, NULL, 10);
    return (pv > 0 && pv <= 65535) ? (uint16_t)pv : 0;
}

static int tcp_port_ready(uint16_t port) {
    if (port == 0) return 0;
    int fd = socket(AF_INET, SOCK_STREAM | SOCK_NONBLOCK | SOCK_CLOEXEC, 0);
    if (fd < 0) return 0;
    struct sockaddr_in sa;
    memset(&sa, 0, sizeof(sa));
    sa.sin_family = AF_INET;
    sa.sin_port = htons(port);
    sa.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int rc = connect(fd, (const struct sockaddr *)&sa, sizeof(sa));
    if (rc == 0) {
        close(fd);
        return 1;
    }
    if (errno == EINPROGRESS) {
        struct pollfd pfd = {fd, POLLOUT, 0};
        if (poll(&pfd, 1, 10) > 0 && (pfd.revents & POLLOUT)) {
            int err = 1;
            socklen_t elen = sizeof(err);
            if (getsockopt(fd, SOL_SOCKET, SO_ERROR, &err, &elen) == 0 && err == 0) {
                close(fd);
                return 1;
            }
        }
    }
    close(fd);
    return 0;
}

static void claim_pid(const char *pid_path) {
    FILE *f = fopen(pid_path, "r");
    if (f) {
        long old_pid = 0;
        if (fscanf(f, "%ld", &old_pid) == 1 && old_pid > 1 && old_pid != (long)getpid()) {
            kill((pid_t)old_pid, SIGTERM);
            struct timespec ts = {0, 40000000L};
            nanosleep(&ts, NULL);
        }
        fclose(f);
    }
    int fd = open(pid_path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
    if (fd >= 0) {
        char tmp[32];
        int n = snprintf(tmp, sizeof(tmp), "%ld\n", (long)getpid());
        wr_str(fd, tmp, n > 0 ? (size_t)n : 0);
        close(fd);
    }
}

static uint64_t load_or_init_splash_t0_ms(const char *t0_path) {
    uint64_t now_ms = now_ns() / 1000000ULL;
    if (t0_path && t0_path[0] && !flag_absent("/run/linuxbox-loading")) {
        FILE *f = fopen(t0_path, "r");
        if (f) {
            unsigned long long saved = 0ULL;
            int ok = fscanf(f, "%llu", &saved);
            fclose(f);
            if (ok == 1 && (uint64_t)saved <= now_ms && (now_ms - (uint64_t)saved) < 120000ULL) {
                return (uint64_t)saved;
            }
        }
    }
    if (t0_path && t0_path[0]) {
        int fd = open(t0_path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0644);
        if (fd >= 0) {
            char tmp[32];
            int n = snprintf(tmp, sizeof(tmp), "%llu\n", (unsigned long long)now_ms);
            if (n > 0) wr_str(fd, tmp, (size_t)n);
            close(fd);
        }
    }
    return now_ms;
}

#endif /* LINUXBOX_SPLASH_UTIL_H */
