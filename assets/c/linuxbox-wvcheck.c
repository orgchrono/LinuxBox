/* LinuxBox C11 Widevine CDM symbol/ABI probe loaded dynamically via dlopen. */
#define _POSIX_C_SOURCE 200809L
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>

typedef const char *(*wv_version_fn)(void);
typedef int (*wv_init4_fn)(void);

#define LOAD_WV_SYM(handle, out, fn_type, sym, required) \
    do { \
        dlerror(); \
        void *raw_ = dlsym((handle), (sym)); \
        const char *err_ = dlerror(); \
        if (err_ || !(raw_)) { \
            if (required) { \
                fprintf(stderr, "Missing %s: %s\n", (sym), err_ ? err_ : "null symbol"); \
                dlclose((handle)); \
                return 1; \
            } \
            (out) = NULL; \
        } else { \
            union { void *obj; fn_type fn; } u_; \
            u_.obj = raw_; \
            (out) = u_.fn; \
        } \
    } while (0)

int main(int argc, char **argv) {
    if (argc < 2 || !argv[1] || !argv[1][0]) {
        fprintf(stderr, "Usage: %s <path/to/libwidevinecdm.so>\n", argc > 0 ? argv[0] : "linuxbox-wvcheck");
        return 2;
    }

    dlerror();
    void *handle = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!handle) {
        const char *err = dlerror();
        fprintf(stderr, "dlopen failed for %s: %s\n", argv[1], err ? err : "unknown error");
        return 1;
    }

    wv_version_fn get_ver = NULL;
    wv_init4_fn create_inst = NULL;
    wv_init4_fn init4 = NULL;
    LOAD_WV_SYM(handle, get_ver, wv_version_fn, "GetCdmVersion", 1);
    const char *ver = get_ver();
    if (!ver || !ver[0]) {
        fprintf(stderr, "GetCdmVersion returned empty string\n");
        dlclose(handle);
        return 1;
    }

    LOAD_WV_SYM(handle, create_inst, wv_init4_fn, "CreateCdmInstance", 1);
    (void)create_inst;
    LOAD_WV_SYM(handle, init4, wv_init4_fn, "InitializeCdmModule_4", 0);
    if (init4) {
        printf("CDM_VER=%s|INIT_4=%d\n", ver, init4());
    } else {
        printf("CDM_VER=%s|INIT_4=None\n", ver);
    }

    fflush(stdout);
    dlclose(handle);
    return 0;
}
