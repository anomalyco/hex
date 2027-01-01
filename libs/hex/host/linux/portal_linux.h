// Internal declarations and a{sv} helpers for libs/hex/host/linux/portal_linux.c
// (and its unit tests). Shared libdbus-1 dlopen ABI lives in dbus_linux.h.
#ifndef HEX_LINUX_PORTAL_H
#define HEX_LINUX_PORTAL_H

#include "dbus_linux.h"
#include <dlfcn.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

#define HX_PORTAL_BUS_NAME      "org.freedesktop.portal.Desktop"
#define HX_PORTAL_OBJ_PATH      "/org/freedesktop/portal/desktop"
#define HX_PORTAL_RD_IFACE      "org.freedesktop.portal.RemoteDesktop"
#define HX_PORTAL_REQ_IFACE     "org.freedesktop.portal.Request"
#define HX_PORTAL_SESS_IFACE    "org.freedesktop.portal.Session"
#define HX_PORTAL_PROPS_IFACE   "org.freedesktop.DBus.Properties"

#define HX_PORTAL_DEV_KEYBOARD          1u
#define HX_PORTAL_PERSIST_UNTIL_REVOKED 2u
#define HX_PORTAL_KEY_RELEASED          0u
#define HX_PORTAL_KEY_PRESSED           1u

#define HX_PORTAL_CHORD_NOT_SENT  0u
#define HX_PORTAL_CHORD_SENT      1u
#define HX_PORTAL_CHORD_AMBIGUOUS 2u

#define HX_PORTAL_EVDEV_LEFTCTRL  29
#define HX_PORTAL_EVDEV_LEFTSHIFT 42
#define HX_PORTAL_EVDEV_V         47
#define HX_PORTAL_XK_CONTROL_L    0xffe3
#define HX_PORTAL_XK_SHIFT_L      0xffe1
#define HX_PORTAL_XK_V            0x0076

#define HX_PORTAL_TOKEN_MAX      256u
#define HX_PORTAL_TOKEN_FILE_MAX 512u
#define HX_PORTAL_OBJPATH_CAP    512u
#define HX_PORTAL_SENDER_CAP     128u
#define HX_PORTAL_MAX_KEY_EVENTS 6u

#define HX_PORTAL_PROBE_TIMEOUT_MS  150
#define HX_PORTAL_CALL_TIMEOUT_MS   5000
#define HX_PORTAL_START_TIMEOUT_MS  60000
#define HX_PORTAL_KEY_TIMEOUT_MS    1000
#define HX_PORTAL_REL_TIMEOUT_MS    250
#define HX_PORTAL_CLOSE_TIMEOUT_MS  500

#define HX_PORTAL_PROBE_TTL_NS        (60uLL * 1000000000uLL)
#define HX_PORTAL_PROBE_RETRY_NS      (3uLL * 1000000000uLL)
#define HX_PORTAL_DENY_COOLDOWN_NS    (60uLL * 1000000000uLL)
#define HX_PORTAL_ERR_COOLDOWN_NS     (5uLL * 1000000000uLL)
#define HX_PORTAL_IDLE_NS             (15uLL * 1000000000uLL)
#define HX_PORTAL_CALLER_WAIT_NS      (600uLL * 1000000uLL)
#define HX_PORTAL_INFLIGHT_GRACE_NS   (50uLL * 1000000uLL)
#define HX_PORTAL_CLIPBOARD_SETTLE_NS (150uLL * 1000000uLL)
#define HX_PORTAL_FOCUS_SETTLE_NS     (250uLL * 1000000uLL)
#define HX_PORTAL_DIALOG_THRESHOLD_NS (500uLL * 1000000uLL)

typedef struct {
    uint32_t code;
    bool     has_session_handle;
    char     session_handle[HX_PORTAL_OBJPATH_CAP];
    bool     has_devices;
    uint32_t devices;
    bool     has_restore_token;
    size_t   restore_token_len;
    char     restore_token[HX_PORTAL_TOKEN_MAX + 1u];
} HxPortalResponse;

typedef struct {
    int32_t  key;
    uint32_t state;
    bool     is_main;
} HxPortalKeyEvent;

typedef bool (*HxPortalNotifyFn)(void *ud, int32_t key, uint32_t state, bool is_recovery);

static inline bool hx_portal_dict_put_basic(const HxDbusApi *db, HxDbusIter *dict,
                                            const char *key, const char *sig, int type,
                                            const void *val) {
    HxDbusIter entry, var;
    if (!db->iter_open(dict, HX_DBUS_TYPE_DICT, NULL, &entry)) return false;
    if (!db->iter_append_basic(&entry, HX_DBUS_TYPE_STRING, &key)) {
        db->iter_abandon(dict, &entry);
        return false;
    }
    if (!db->iter_open(&entry, HX_DBUS_TYPE_VARIANT, sig, &var)) {
        db->iter_abandon(dict, &entry);
        return false;
    }
    if (!db->iter_append_basic(&var, type, val)) {
        db->iter_abandon(&entry, &var);
        db->iter_abandon(dict, &entry);
        return false;
    }
    if (!db->iter_close(&entry, &var)) {
        db->iter_abandon(dict, &entry);
        return false;
    }
    return db->iter_close(dict, &entry) != 0;
}

static inline bool hx_portal_dict_put_str(const HxDbusApi *db, HxDbusIter *dict,
                                          const char *key, const char *val) {
    return hx_portal_dict_put_basic(db, dict, key, "s", HX_DBUS_TYPE_STRING, &val);
}

static inline bool hx_portal_dict_put_u32(const HxDbusApi *db, HxDbusIter *dict,
                                          const char *key, uint32_t val) {
    return hx_portal_dict_put_basic(db, dict, key, "u", HX_DBUS_TYPE_UINT32, &val);
}

static inline bool hx_portal_parse_variant_u32(const HxDbusApi *db, void *msg, uint32_t *out) {
    HxDbusIter it, var;
    if (!db || !msg || !out || !db->iter_init(msg, &it)) return false;
    if (db->iter_arg_type(&it) != HX_DBUS_TYPE_VARIANT) return false;
    db->iter_recurse(&it, &var);
    if (db->iter_arg_type(&var) != HX_DBUS_TYPE_UINT32) return false;
    db->iter_get_basic(&var, out);
    return true;
}

static inline bool hx_portal_parse_response(const HxDbusApi *db, void *msg,
                                            HxPortalResponse *out) {
    if (!db || !msg || !out) return false;
    memset(out, 0, sizeof(*out));
    HxDbusIter it, arr;
    if (!db->iter_init(msg, &it)) return false;
    if (db->iter_arg_type(&it) != HX_DBUS_TYPE_UINT32) return false;
    db->iter_get_basic(&it, &out->code);
    if (!db->iter_next(&it) || db->iter_arg_type(&it) != HX_DBUS_TYPE_ARRAY) return false;
    db->iter_recurse(&it, &arr);
    while (db->iter_arg_type(&arr) == HX_DBUS_TYPE_DICT) {
        HxDbusIter entry, var;
        db->iter_recurse(&arr, &entry);
        if (db->iter_arg_type(&entry) == HX_DBUS_TYPE_STRING) {
            const char *k = NULL;
            db->iter_get_basic(&entry, &k);
            if (k && db->iter_next(&entry) && db->iter_arg_type(&entry) == HX_DBUS_TYPE_VARIANT) {
                db->iter_recurse(&entry, &var);
                int vt = db->iter_arg_type(&var);
                if (strcmp(k, "session_handle") == 0 &&
                    (vt == HX_DBUS_TYPE_STRING || vt == HX_DBUS_TYPE_OBJPATH)) {
                    const char *s = NULL;
                    db->iter_get_basic(&var, &s);
                    size_t n = s ? strlen(s) : 0;
                    if (s && n > 0 && n < sizeof(out->session_handle)) {
                        memcpy(out->session_handle, s, n + 1u);
                        out->has_session_handle = true;
                    }
                } else if (strcmp(k, "devices") == 0 && vt == HX_DBUS_TYPE_UINT32) {
                    db->iter_get_basic(&var, &out->devices);
                    out->has_devices = true;
                } else if (strcmp(k, "restore_token") == 0 && vt == HX_DBUS_TYPE_STRING) {
                    const char *s = NULL;
                    db->iter_get_basic(&var, &s);
                    size_t n = s ? strlen(s) : 0;
                    out->restore_token_len = n;
                    if (s && n > 0 && n <= HX_PORTAL_TOKEN_MAX) {
                        memcpy(out->restore_token, s, n + 1u);
                        out->has_restore_token = true;
                    }
                }
            }
        }
        (void)db->iter_next(&arr);
    }
    return db->iter_arg_type(&arr) == HX_DBUS_TYPE_INVALID;
}

static inline void *hx_portal_open_bus(const HxDbusApi *db) {
    HxDbusErr err;
    db->err_init(&err);
    void *conn = db->bus_get_private(HX_DBUS_BUS_SESSION, &err);
    db->err_free(&err);
    if (!conn) return NULL;
    db->conn_set_exit(conn, 0u);
    return conn;
}

static inline bool hx_portal_get_u32_prop(const HxDbusApi *db, void *conn,
                                          const char *prop, int timeout_ms, uint32_t *out,
                                          char *err_out, size_t err_cap) {
    if (err_out && err_cap > 0) err_out[0] = '\0';
    void *msg = db->msg_new_call(HX_PORTAL_BUS_NAME, HX_PORTAL_OBJ_PATH,
                                 HX_PORTAL_PROPS_IFACE, "Get");
    if (!msg) return false;
    HxDbusIter it;
    db->iter_init_append(msg, &it);
    const char *iface = HX_PORTAL_RD_IFACE;
    if (!db->iter_append_basic(&it, HX_DBUS_TYPE_STRING, &iface) ||
        !db->iter_append_basic(&it, HX_DBUS_TYPE_STRING, &prop)) {
        db->msg_unref(msg);
        return false;
    }
    HxDbusErr err;
    db->err_init(&err);
    void *reply = db->conn_send_block(conn, msg, timeout_ms, &err);
    db->msg_unref(msg);
    if (!reply && err_out && err_cap > 0 && db->err_is_set(&err) && err.name) {
        size_t n = strlen(err.name);
        if (n >= err_cap) n = err_cap - 1u;
        memcpy(err_out, err.name, n);
        err_out[n] = '\0';
    }
    db->err_free(&err);
    if (!reply) return false;
    bool ok = hx_portal_parse_variant_u32(db, reply, out);
    db->msg_unref(reply);
    return ok;
}

typedef struct {
    const char *key;
    const char *s;
    uint32_t    u;
    bool        is_u32;
} HxPortalOpt;

static inline void *hx_portal_build_rd_call(const HxDbusApi *db, const char *method,
                                     const char *sess, const char *parent_win,
                                     const HxPortalOpt *opts, size_t nopts) {
    void *msg = db->msg_new_call(HX_PORTAL_BUS_NAME, HX_PORTAL_OBJ_PATH,
                                 HX_PORTAL_RD_IFACE, method);
    if (!msg) return NULL;
    HxDbusIter root, dict;
    db->iter_init_append(msg, &root);
    if ((sess && !db->iter_append_basic(&root, HX_DBUS_TYPE_OBJPATH, &sess)) ||
        (parent_win && !db->iter_append_basic(&root, HX_DBUS_TYPE_STRING, &parent_win)) ||
        !db->iter_open(&root, HX_DBUS_TYPE_ARRAY, "{sv}", &dict)) {
        db->msg_unref(msg);
        return NULL;
    }
    for (size_t i = 0; i < nopts; i++) {
        bool ok = opts[i].is_u32
                      ? hx_portal_dict_put_u32(db, &dict, opts[i].key, opts[i].u)
                      : hx_portal_dict_put_str(db, &dict, opts[i].key, opts[i].s);
        if (!ok) {
            db->iter_abandon(&root, &dict);
            db->msg_unref(msg);
            return NULL;
        }
    }
    if (!db->iter_close(&root, &dict)) {
        db->msg_unref(msg);
        return NULL;
    }
    return msg;
}

// Pure and file-I/O helpers exposed for unit tests.
bool   hx_portal_has_session_bus(const char *addr, const char *xdg_runtime_dir);
bool   hx_portal_objpath_valid(const char *path);
bool   hx_portal_sanitize_sender(const char *unique_name, char *out, size_t out_cap);
bool   hx_portal_request_path(const char *sender, const char *token, char *out, size_t out_cap);
bool   hx_portal_token_valid(const char *token, size_t len);
bool   hx_portal_token_path_from_env(const char *bh_home, const char *xdg_state,
                                     const char *home, char *out, size_t out_cap);
bool   hx_portal_token_save(const char *path, const char *token);
bool   hx_portal_token_load(const char *path, char *out, size_t out_cap);
bool   hx_portal_token_clear(const char *path);
bool   hx_portal_keep_session_open(const char *xdg_desktop, const char *kde_full);
bool     hx_portal_use_keycode(bool is_kde, uint64_t evdev_code, uint64_t keysym);
uint64_t hx_portal_probe_ttl_ns(bool got_prop, const char *dbus_err_name);
size_t   hx_portal_build_chord(bool ctrl, bool shift, bool use_keycode,
                               uint32_t evdev_code, uint32_t keysym,
                               HxPortalKeyEvent out[HX_PORTAL_MAX_KEY_EVENTS]);
uint64_t hx_portal_run_keys(const HxPortalKeyEvent *events, size_t count,
                            HxPortalNotifyFn notify, void *ud);

// Stops the lazy worker thread (if started) and clears cached probe/cooldown state (for tests).
void   hx_portal_test_shutdown(void);

#endif
