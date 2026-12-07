/* Shared small-file and JSON parsing helpers for C11 LinuxBox helpers. */
#ifndef LINUXBOX_JSON_UTIL_H
#define LINUXBOX_JSON_UTIL_H

#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static inline int lb_read_small_file(const char *path, char *buf, size_t cap) {
    FILE *f = fopen(path, "r");
    if (!f) return 0;
    size_t n = fread(buf, 1, cap - 1, f);
    fclose(f);
    buf[n] = '\0';
    return (int)n;
}

static inline const char *lb_json_find_key(const char *js, const char *key) {
    char pat[64];
    snprintf(pat, sizeof(pat), "\"%s\":", key);
    const char *p = strstr(js, pat);
    if (!p) return NULL;
    p += strlen(pat);
    while (*p == ' ' || *p == '\t') p++;
    return p;
}

static inline void lb_json_str(const char *js, const char *key, char *dst, size_t cap) {
    dst[0] = '\0';
    const char *p = lb_json_find_key(js, key);
    if (!p || *p != '"') return;
    p++;
    size_t i = 0;
    while (*p && *p != '"' && i + 1 < cap) {
        if (*p == '\\' && p[1]) {
            p++;
        }
        dst[i++] = *p++;
    }
    dst[i] = '\0';
}

static inline int lb_json_int(const char *js, const char *key, int fallback) {
    const char *p = lb_json_find_key(js, key);
    if (!p || *p == 'n' || *p == '"') return fallback;
    return atoi(p);
}

static inline int lb_json_bool(const char *js, const char *key, int fallback) {
    const char *p = lb_json_find_key(js, key);
    if (!p) return fallback;
    if (strncmp(p, "true", 4) == 0) return 1;
    if (strncmp(p, "false", 5) == 0) return 0;
    return fallback;
}

#endif
