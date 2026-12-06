/* LinuxBox C11 Kodi/SQLite helper loaded dynamically against libsqlite3. */
#define _POSIX_C_SOURCE 200809L
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct sqlite3 sqlite3;
typedef struct sqlite3_stmt sqlite3_stmt;
typedef void (*sqlite3_destructor_t)(void *);

enum {
    LB_SQLITE_OK = 0,
    LB_SQLITE_ROW = 100,
    LB_SQLITE_DONE = 101,
    LB_SQLITE_OPEN_READONLY = 1,
    LB_SQLITE_OPEN_READWRITE = 2
};

#define LB_SQLITE_STATIC ((sqlite3_destructor_t)0)

typedef int (*fn_open_v2)(const char *, sqlite3 **, int, const char *);
typedef int (*fn_close)(sqlite3 *);
typedef int (*fn_busy_timeout)(sqlite3 *, int);
typedef int (*fn_exec)(sqlite3 *, const char *, int (*)(void *, int, char **, char **), void *, char **);
typedef void (*fn_free)(void *);
typedef int (*fn_prepare_v2)(sqlite3 *, const char *, int, sqlite3_stmt **, const char **);
typedef int (*fn_bind_text)(sqlite3_stmt *, int, const char *, int, sqlite3_destructor_t);
typedef int (*fn_step)(sqlite3_stmt *);
typedef int (*fn_column_int)(sqlite3_stmt *, int);
typedef int (*fn_finalize)(sqlite3_stmt *);
typedef int (*fn_changes)(sqlite3 *);

typedef struct {
    void *dl;
    fn_open_v2 open_v2;
    fn_close close;
    fn_busy_timeout busy_timeout;
    fn_exec exec;
    fn_free free_mem;
    fn_prepare_v2 prepare_v2;
    fn_bind_text bind_text;
    fn_step step;
    fn_column_int column_int;
    fn_finalize finalize;
    fn_changes changes;
} SqlApi;

#define LOAD_SYM(api, field, type, sym) \
    do { \
        dlerror(); \
        void *raw_sym_ = dlsym((api)->dl, (sym)); \
        if (!raw_sym_ || dlerror()) { \
            fprintf(stderr, "Missing SQLite symbol: %s\n", (sym)); \
            dlclose((api)->dl); \
            return 0; \
        } \
        union { void *obj; type fn; } cast_u_; \
        cast_u_.obj = raw_sym_; \
        (api)->field = cast_u_.fn; \
    } while (0)

static int load_sqlite_api(SqlApi *api) {
    memset(api, 0, sizeof(*api));
    api->dl = dlopen("libsqlite3.so.0", RTLD_NOW | RTLD_LOCAL);
    if (!api->dl) api->dl = dlopen("libsqlite3.so", RTLD_NOW | RTLD_LOCAL);
    if (!api->dl) {
        const char *err = dlerror();
        fprintf(stderr, "Failed loading libsqlite3: %s\n", err ? err : "unknown error");
        return 0;
    }
    LOAD_SYM(api, open_v2, fn_open_v2, "sqlite3_open_v2");
    LOAD_SYM(api, close, fn_close, "sqlite3_close");
    LOAD_SYM(api, busy_timeout, fn_busy_timeout, "sqlite3_busy_timeout");
    LOAD_SYM(api, exec, fn_exec, "sqlite3_exec");
    LOAD_SYM(api, free_mem, fn_free, "sqlite3_free");
    LOAD_SYM(api, prepare_v2, fn_prepare_v2, "sqlite3_prepare_v2");
    LOAD_SYM(api, bind_text, fn_bind_text, "sqlite3_bind_text");
    LOAD_SYM(api, step, fn_step, "sqlite3_step");
    LOAD_SYM(api, column_int, fn_column_int, "sqlite3_column_int");
    LOAD_SYM(api, finalize, fn_finalize, "sqlite3_finalize");
    LOAD_SYM(api, changes, fn_changes, "sqlite3_changes");
    return 1;
}

static int exec_simple(const SqlApi *api, sqlite3 *db, const char *sql) {
    char *err = NULL;
    int rc = api->exec(db, sql, NULL, NULL, &err);
    if (err) api->free_mem(err);
    return rc == LB_SQLITE_OK;
}

static int rollback_close(const SqlApi *api, sqlite3 *db) {
    exec_simple(api, db, "ROLLBACK;");
    api->close(db);
    return 1;
}

static int run_stmt_bindv(const SqlApi *api, sqlite3 *db, const char *sql, int n, const char *const *vals) {
    sqlite3_stmt *st = NULL;
    if (api->prepare_v2(db, sql, -1, &st, NULL) != LB_SQLITE_OK || !st) return 0;
    int ok = 1;
    for (int i = 0; i < n && ok; i++) {
        ok = api->bind_text(st, i + 1, vals[i], -1, LB_SQLITE_STATIC) == LB_SQLITE_OK;
    }
    if (ok) ok = api->step(st) == LB_SQLITE_DONE;
    api->finalize(st);
    return ok;
}

static int table_exists(const SqlApi *api, sqlite3 *db, const char *name) {
    sqlite3_stmt *chk = NULL;
    if (api->prepare_v2(db, "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?", -1, &chk, NULL) != LB_SQLITE_OK || !chk) {
        return -1;
    }
    int has_tbl = 0;
    if (api->bind_text(chk, 1, name, -1, LB_SQLITE_STATIC) == LB_SQLITE_OK) {
        has_tbl = (api->step(chk) == LB_SQLITE_ROW);
    }
    api->finalize(chk);
    return has_tbl;
}

static int cmd_wal(const SqlApi *api, int count, char **paths) {
    for (int i = 0; i < count; i++) {
        if (access(paths[i], F_OK) != 0) continue;
        sqlite3 *db = NULL;
        if (api->open_v2(paths[i], &db, LB_SQLITE_OPEN_READWRITE, NULL) == LB_SQLITE_OK && db) {
            api->busy_timeout(db, 2000);
            exec_simple(api, db, "PRAGMA journal_mode=WAL;");
            exec_simple(api, db, "PRAGMA synchronous=NORMAL;");
        }
        if (db) api->close(db);
    }
    return 0;
}

static int cmd_has_netflix_session(const SqlApi *api, const char *db_path) {
    if (access(db_path, F_OK) != 0) { puts("0"); return 0; }
    sqlite3 *db = NULL;
    if (api->open_v2(db_path, &db, LB_SQLITE_OPEN_READONLY, NULL) != LB_SQLITE_OK || !db) {
        if (db) api->close(db);
        puts("0");
        return 0;
    }
    api->busy_timeout(db, 1000);
    int has_rows = 0;
    if (table_exists(api, db, "session") == 1) {
        sqlite3_stmt *st = NULL;
        if (api->prepare_v2(db, "SELECT count(*) FROM session", -1, &st, NULL) == LB_SQLITE_OK && st) {
            if (api->step(st) == LB_SQLITE_ROW) has_rows = api->column_int(st, 0) > 0;
            api->finalize(st);
        }
    }
    api->close(db);
    puts(has_rows ? "1" : "0");
    return 0;
}

static int open_rw_db(const SqlApi *api, const char *db_path, const char *label, sqlite3 **out_db) {
    *out_db = NULL;
    if (access(db_path, F_OK) != 0) { puts("absent"); return 1; }
    sqlite3 *db = NULL;
    if (api->open_v2(db_path, &db, LB_SQLITE_OPEN_READWRITE, NULL) != LB_SQLITE_OK || !db) {
        if (db) api->close(db);
        fprintf(stderr, "Failed opening %s %s\n", label, db_path);
        return -1;
    }
    api->busy_timeout(db, 2000);
    *out_db = db;
    return 0;
}

static int cmd_slyguy(const SqlApi *api, const char *db_path, int vpu_ready) {
    sqlite3 *db = NULL;
    int rc = open_rw_db(api, db_path, "SlyGuy DB", &db);
    if (rc != 0) return rc > 0 ? 0 : 1;
    if (table_exists(api, db, "settings") != 1) {
        api->close(db); puts("no_table"); return 0;
    }

    const char *keys[7] = {
        "max_height", "h265", "vp9", "hdr10",
        "ignore_display_resolution", "quality_mode", "video_view_menus"
    };
    const char *vals[7] = {
        vpu_ready ? "2160" : "720", vpu_ready ? "true" : "false",
        vpu_ready ? "true" : "false", vpu_ready ? "true" : "false",
        "true", "-2", "false"
    };
    const char *dkeys[5] = {"play_next_episode", "skip_intros", "skip_recaps", "skip_credits", "sync_playback"};
    int inserted = 0, updated = 0;

    if (!exec_simple(api, db, "BEGIN IMMEDIATE;")) {
        api->close(db); fprintf(stderr, "Failed starting transaction on %s\n", db_path); return 1;
    }
    for (int i = 0; i < 7; i++) {
        const char *p[2] = {keys[i], vals[i]};
        if (!run_stmt_bindv(api, db, "INSERT OR IGNORE INTO settings (addon_id, key, value) VALUES ('script.module.slyguy', ?, ?)", 2, p)) {
            return rollback_close(api, db);
        }
        inserted += api->changes(db);
    }
    for (int i = 0; i < 5; i++) {
        const char *p[2] = {dkeys[i], "true"};
        if (!run_stmt_bindv(api, db, "INSERT OR IGNORE INTO settings (addon_id, key, value) VALUES ('slyguy.disney.plus', ?, ?)", 2, p)) {
            return rollback_close(api, db);
        }
        inserted += api->changes(db);
    }
    if (vpu_ready) {
        static const char *const up_sql[4] = {
            "UPDATE settings SET value='2160' WHERE addon_id='script.module.slyguy' AND key='max_height' AND value IN ('720','1080')",
            "UPDATE settings SET value='true' WHERE addon_id='script.module.slyguy' AND key='h265' AND value='false'",
            "UPDATE settings SET value='true' WHERE addon_id='script.module.slyguy' AND key='vp9' AND value='false'",
            "UPDATE settings SET value='true' WHERE addon_id='script.module.slyguy' AND key='hdr10' AND value='false'",
        };
        for (int i = 0; i < 4; i++) {
            if (!exec_simple(api, db, up_sql[i])) return rollback_close(api, db);
            updated += api->changes(db);
        }
    }
    /* Menus keep empty Kodi content type so the skin renders compact hub tiles; media lists stay card walls. */
    static const char *const tail_sql[2] = {
        "UPDATE settings SET value='1' WHERE addon_id='script.module.slyguy' AND key='pagination_multiplier' AND value='2'",
        "UPDATE settings SET value='false' WHERE addon_id='script.module.slyguy' AND key='video_view_menus' AND value='true'",
    };
    for (int i = 0; i < 2; i++) {
        if (!exec_simple(api, db, tail_sql[i])) return rollback_close(api, db);
        updated += api->changes(db);
    }
    if (!exec_simple(api, db, "COMMIT;")) return rollback_close(api, db);
    api->close(db);
    if (inserted == 0 && updated == 0) puts("kept");
    else if (updated > 0) printf("ok(ins=%d,upd=%d)\n", inserted, updated);
    else printf("ok(ins=%d)\n", inserted);
    return 0;
}

static int cmd_addons(const SqlApi *api, const char *db_path, const char *now_utc, int count, char **addon_ids) {
    if (access(db_path, F_OK) != 0) { puts("absent"); return 0; }
    if (count <= 0) { puts("none"); return 0; }
    sqlite3 *db = NULL;
    if (api->open_v2(db_path, &db, LB_SQLITE_OPEN_READWRITE, NULL) != LB_SQLITE_OK || !db) {
        if (db) api->close(db);
        fprintf(stderr, "Failed opening Addons33.db %s\n", db_path);
        return 1;
    }
    api->busy_timeout(db, 2000);
    if (!exec_simple(api, db, "BEGIN IMMEDIATE;")
        || !exec_simple(api, db, "DELETE FROM installed WHERE addonID IN ('skin.alpinebox','service.alpinebox.accounts','plugin.video.alpinebox.ytfree')")) {
        return rollback_close(api, db);
    }

    int updated = 0, inserted = 0, disabling = 0;
    for (int i = 0; i < count; i++) {
        const char *aid = addon_ids[i];
        if (strcmp(aid, "--disable") == 0) { disabling = 1; continue; }
        if (disabling) {
            if (!run_stmt_bindv(api, db, "UPDATE installed SET enabled=0, disabledReason=1 WHERE addonID=? AND (enabled != 0 OR disabledReason != 1)", 1, &aid)) {
                return rollback_close(api, db);
            }
            updated += api->changes(db);
            continue;
        }
        sqlite3_stmt *sel = NULL;
        if (api->prepare_v2(db, "SELECT enabled, disabledReason FROM installed WHERE addonID=?", -1, &sel, NULL) != LB_SQLITE_OK || !sel) {
            return rollback_close(api, db);
        }
        api->bind_text(sel, 1, aid, -1, LB_SQLITE_STATIC);
        int step_rc = api->step(sel);
        if (step_rc == LB_SQLITE_ROW) {
            int enabled = api->column_int(sel, 0), reason = api->column_int(sel, 1);
            api->finalize(sel);
            if (enabled != 1 || reason != 0) {
                if (!run_stmt_bindv(api, db, "UPDATE installed SET enabled=1, disabledReason=0 WHERE addonID=?", 1, &aid)) {
                    return rollback_close(api, db);
                }
                updated++;
            }
        } else {
            api->finalize(sel);
            const char *ins[3] = {aid, now_utc, now_utc};
            if (!run_stmt_bindv(api, db, "INSERT INTO installed (addonID, enabled, installDate, lastUpdated, lastUsed, origin, disabledReason) VALUES (?, 1, ?, ?, '', '', 0)", 3, ins)) {
                return rollback_close(api, db);
            }
            inserted++;
        }
    }
    if (!exec_simple(api, db, "UPDATE installed SET enabled=0, disabledReason=1 WHERE addonID='service.xbmc.versioncheck' AND (enabled != 0 OR disabledReason != 1)")
        || !exec_simple(api, db, "COMMIT;")) {
        return rollback_close(api, db);
    }
    api->close(db);
    printf("enabled(upd=%d,ins=%d)\n", updated, inserted);
    return 0;
}

static int cmd_clean_sd_flags(const SqlApi *api, const char *db_path) {
    sqlite3 *db = NULL;
    int rc = open_rw_db(api, db_path, "MyVideos db", &db);
    if (rc != 0) return rc > 0 ? 0 : 1;
    if (!exec_simple(api, db, "DELETE FROM streamdetails WHERE iStreamType=0 AND iVideoHeight<=540 AND idFile IN (SELECT idFile FROM files WHERE strFilename LIKE 'plugin://%');")) {
        api->close(db);
        return 1;
    }
    int n = api->changes(db);
    api->close(db);
    printf("cleaned(%d)\n", n);
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 2) {
        fprintf(stderr, "Usage: %s <wal|slyguy|addons|clean-sd-flags|has-netflix-session> [args]\n", argc > 0 ? argv[0] : "linuxbox-kodi-db");
        return 2;
    }
    SqlApi api;
    if (!load_sqlite_api(&api)) return 1;
    int rc = 2;
    if (strcmp(argv[1], "wal") == 0) rc = cmd_wal(&api, argc - 2, argv + 2);
    else if (strcmp(argv[1], "slyguy") == 0 && argc >= 4) rc = cmd_slyguy(&api, argv[2], strcmp(argv[3], "1") == 0);
    else if (strcmp(argv[1], "addons") == 0 && argc >= 4) rc = cmd_addons(&api, argv[2], argv[3], argc - 4, argv + 4);
    else if (strcmp(argv[1], "clean-sd-flags") == 0 && argc >= 3) rc = cmd_clean_sd_flags(&api, argv[2]);
    else if (strcmp(argv[1], "has-netflix-session") == 0 && argc >= 3) rc = cmd_has_netflix_session(&api, argv[2]);
    else fprintf(stderr, "Invalid arguments for %s\n", argv[1]);
    dlclose(api.dl);
    return rc;
}
