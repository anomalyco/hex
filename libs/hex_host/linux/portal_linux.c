// Optional libdbus-1.so.3 dlopen bridge for Linux Wayland key-chord injection
// via XDG org.freedesktop.portal.RemoteDesktop (v1/v2).
//
// Zero hard link dependency and zero compile-time dbus/dbus.h requirement.
// Encoding policy (until wl_keyboard.keymap + libxkbcommon resolution is added):
//   - KDE Plasma (KWin): NotifyKeyboardKeycode (raw evdev codes) so QWERTY and
//     non-Latin layouts (e.g. Russian) keep the held Ctrl modifier.
//   - Other Wayland desktops (GNOME/Mutter, etc.): NotifyKeyboardKeysym so
//     active-group layouts such as AZERTY/Dvorak and ctrl:swapcaps resolve.
//   - A single chord never mixes keycodes and keysyms.
#include "linux_util.h"
#include "portal_linux.h"
#include <errno.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

static uint64_t hx_portal_mono_ns(void) {
    struct timespec ts = { 0, 0 };
    (void)clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}

static struct timespec hx_portal_ns_to_ts(uint64_t ns) {
    return (struct timespec){
        .tv_sec = (time_t)(ns / 1000000000uLL),
        .tv_nsec = (long)(ns % 1000000000uLL),
    };
}

// ---- Lazy libdbus-1.so.3 loader (kept resident via RTLD_NODELETE) ----

static pthread_once_t g_dbus_once = PTHREAD_ONCE_INIT;
static HxPortalDbus   g_dbus;
static bool           g_dbus_ok = false;

static void hx_portal_dbus_init_once(void) {
    void *lib = dlopen("libdbus-1.so.3", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    if (!lib) return;
    if (hx_portal_dbus_bind(lib, &g_dbus)) {
        g_dbus_ok = true;
    } else {
        dlclose(lib);
    }
}

static const HxPortalDbus *hx_portal_dbus(void) {
    (void)pthread_once(&g_dbus_once, hx_portal_dbus_init_once);
    return g_dbus_ok ? &g_dbus : NULL;
}

static bool hx_portal_env_ready(void) {
    if (!hx_is_wayland()) return false;
    const char *wd = getenv("WAYLAND_DISPLAY");
    if (!wd || !wd[0]) return false;
    return hx_portal_has_session_bus(getenv("DBUS_SESSION_BUS_ADDRESS"),
                                     getenv("XDG_RUNTIME_DIR"));
}

static void hx_portal_copy_err(const HxPortalDbus *db, const HxPortalDbusErr *err,
                               const char *fallback, char *out, size_t cap) {
    const char *name = (db->err_is_set(err) && err->name && err->name[0]) ? err->name : fallback;
    hx_strlcpy(out, name, cap);
}

// ---- Shared probe / cooldown / stop state ----

static pthread_mutex_t      g_probe_mu = PTHREAD_MUTEX_INITIALIZER;
static bool                 g_probe_ok = false;
static bool                 g_probe_logged_fail = false;
static char                 g_probe_last_diag[160] = { 0 };
static uint64_t             g_probe_expires_ns = 0;
static atomic_uint_fast64_t g_cooldown_until_ns = 0;
static atomic_bool          g_session_open_flag = false;
static atomic_bool          g_stop_flag = false;

static void hx_portal_set_cooldown(uint64_t dur_ns) {
    atomic_store_explicit(&g_cooldown_until_ns, hx_portal_mono_ns() + dur_ns,
                          memory_order_release);
}

static bool hx_portal_in_cooldown(uint64_t now_ns) {
    uint64_t until = atomic_load_explicit(&g_cooldown_until_ns, memory_order_acquire);
    return until != 0 && now_ns < until;
}

// ---- RemoteDesktop session (owned exclusively by the worker thread) ----

typedef struct {
    const HxPortalDbus *db;
    void               *conn;
    char                sender[HX_PORTAL_SENDER_CAP];
    char                handle[HX_PORTAL_OBJPATH_CAP];
    uint32_t            next_tok;
    bool                open;
    bool                keep_open;
    bool                prompted;
    uint64_t            last_used_ns;
    uint64_t            focus_ready_ns;
} HxPortalSession;

static void hx_portal_next_token(HxPortalSession *s, char *out, size_t cap) {
    s->next_tok++;
    (void)snprintf(out, cap, "hex%ld_%u", (long)getpid(), s->next_tok);
}

static void hx_portal_close_handle(const HxPortalDbus *db, void *conn, const char *handle) {
    if (!db || !conn || !handle[0] || !db->conn_is_connected(conn)) return;
    void *msg = db->msg_new_call(HX_PORTAL_BUS_NAME, handle, HX_PORTAL_SESS_IFACE, "Close");
    if (!msg) return;
    HxPortalDbusErr err;
    db->err_init(&err);
    void *reply = db->conn_send_block(conn, msg, HX_PORTAL_CLOSE_TIMEOUT_MS, &err);
    db->msg_unref(msg);
    db->err_free(&err);
    if (reply) db->msg_unref(reply);
}

static void hx_portal_session_teardown(HxPortalSession *s, bool send_close) {
    if (s->db && s->conn) {
        if (send_close && s->open && s->handle[0]) {
            hx_portal_close_handle(s->db, s->conn, s->handle);
        }
        s->db->conn_close(s->conn);
        s->db->conn_unref(s->conn);
    }
    s->conn = NULL;
    s->handle[0] = '\0';
    s->sender[0] = '\0';
    s->open = false;
    s->keep_open = false;
    s->prompted = false;
    s->focus_ready_ns = 0;
    atomic_store_explicit(&g_session_open_flag, false, memory_order_release);
}

static void hx_portal_check_closed_sig(HxPortalSession *s, void *msg) {
    if (!s->open || !s->handle[0]) return;
    if (s->db->msg_is_signal(msg, HX_PORTAL_SESS_IFACE, "Closed")) {
        const char *p = s->db->msg_get_path(msg);
        if (p && strcmp(p, s->handle) == 0) {
            s->open = false;
            atomic_store_explicit(&g_session_open_flag, false, memory_order_release);
        }
    }
}

static void hx_portal_session_drain(HxPortalSession *s) {
    if (!s->open || !s->conn) return;
    if (!s->db->conn_rw(s->conn, 0)) {
        hx_portal_session_teardown(s, false);
        return;
    }
    void *m;
    while ((m = s->db->conn_pop(s->conn)) != NULL) {
        hx_portal_check_closed_sig(s, m);
        s->db->msg_unref(m);
    }
    if (!s->open || !s->db->conn_is_connected(s->conn)) {
        hx_portal_session_teardown(s, false);
    }
}

static bool hx_portal_match_rule(const char *path, char *out, size_t cap) {
    if (!hx_portal_objpath_valid(path)) return false;
    int n = snprintf(out, cap,
                     "type='signal',sender='%s',interface='%s',member='Response',path='%s'",
                     HX_PORTAL_BUS_NAME, HX_PORTAL_REQ_IFACE, path);
    return n > 0 && (size_t)n < cap;
}

// Sends `msg` (taking ownership) and waits for its Request::Response signal.
static bool hx_portal_request(HxPortalSession *s, const char *method, void *msg,
                              const char *handle_tok, int timeout_ms, HxPortalResponse *resp) {
    if (!msg) {
        fprintf(stderr, "blood-hex: portal: step=%s err=build_failed\n", method);
        return false;
    }
    const HxPortalDbus *db = s->db;
    char predicted[HX_PORTAL_OBJPATH_CAP];
    char rule1[HX_PORTAL_OBJPATH_CAP + 160u];
    char rule2[HX_PORTAL_OBJPATH_CAP + 160u];
    char fail_err[128] = { 0 };
    bool has_rule2 = false;
    if (!hx_portal_request_path(s->sender, handle_tok, predicted, sizeof(predicted)) ||
        !hx_portal_match_rule(predicted, rule1, sizeof(rule1))) {
        db->msg_unref(msg);
        fprintf(stderr, "blood-hex: portal: step=%s err=bad_path\n", method);
        return false;
    }
    // Subscribe synchronously before sending so a fast Response cannot be missed.
    HxPortalDbusErr err;
    db->err_init(&err);
    db->bus_add_match(s->conn, rule1, &err);
    bool sub_ok = !db->err_is_set(&err);
    if (!sub_ok) hx_portal_copy_err(db, &err, "add_match", fail_err, sizeof(fail_err));
    db->err_free(&err);
    if (!sub_ok) {
        db->msg_unref(msg);
        fprintf(stderr, "blood-hex: portal: step=%s err=%s\n", method, fail_err);
        return false;
    }

    uint64_t deadline_ns = hx_portal_mono_ns() + (uint64_t)timeout_ms * 1000000uLL;
    int call_ms = timeout_ms < HX_PORTAL_CALL_TIMEOUT_MS ? timeout_ms : HX_PORTAL_CALL_TIMEOUT_MS;
    db->err_init(&err);
    void *reply = db->conn_send_block(s->conn, msg, call_ms, &err);
    db->msg_unref(msg);
    if (!reply) hx_portal_copy_err(db, &err, "no_reply", fail_err, sizeof(fail_err));
    db->err_free(&err);

    char expected[HX_PORTAL_OBJPATH_CAP];
    bool ok = false;
    if (reply) {
        HxPortalDbusIter it;
        const char *ret_path = NULL;
        if (db->iter_init(reply, &it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_OBJPATH) {
            db->iter_get_basic(&it, &ret_path);
        }
        if (ret_path && hx_portal_objpath_valid(ret_path)) {
            hx_strlcpy(expected, ret_path, sizeof(expected));
            ok = true;
        } else {
            hx_strlcpy(fail_err, "bad_reply", sizeof(fail_err));
        }
        db->msg_unref(reply);
    }
    if (ok && strcmp(expected, predicted) != 0) {
        if (hx_portal_match_rule(expected, rule2, sizeof(rule2))) {
            db->err_init(&err);
            db->bus_add_match(s->conn, rule2, &err);
            has_rule2 = !db->err_is_set(&err);
            if (!has_rule2) hx_portal_copy_err(db, &err, "add_match", fail_err, sizeof(fail_err));
            db->err_free(&err);
            ok = has_rule2;
        } else {
            hx_strlcpy(fail_err, "bad_reply", sizeof(fail_err));
            ok = false;
        }
    }

    bool got = false;
    while (ok && !got && !atomic_load_explicit(&g_stop_flag, memory_order_acquire)) {
        // Drain queued messages first: send_with_reply_and_block queues incoming signals.
        void *m;
        while ((m = db->conn_pop(s->conn)) != NULL) {
            if (db->msg_is_signal(m, HX_PORTAL_REQ_IFACE, "Response")) {
                const char *p = db->msg_get_path(m);
                if (p && strcmp(p, expected) == 0) {
                    got = hx_portal_parse_response(db, m, resp);
                    db->msg_unref(m);
                    if (!got) { hx_strlcpy(fail_err, "bad_response", sizeof(fail_err)); ok = false; }
                    break;
                }
            } else {
                hx_portal_check_closed_sig(s, m);
            }
            db->msg_unref(m);
        }
        if (got || !ok) break;
        uint64_t now = hx_portal_mono_ns();
        if (now >= deadline_ns) { hx_strlcpy(fail_err, "timeout", sizeof(fail_err)); break; }
        uint64_t rem_ms = (deadline_ns - now + 999999uLL) / 1000000uLL;
        int slice_ms = rem_ms > 100uLL ? 100 : (int)rem_ms;
        if (!db->conn_rw(s->conn, slice_ms)) {
            hx_strlcpy(fail_err, "disconnected", sizeof(fail_err));
            break;
        }
    }

    if (db->conn_is_connected(s->conn)) {
        db->bus_remove_match(s->conn, rule1, NULL);
        if (has_rule2) db->bus_remove_match(s->conn, rule2, NULL);
        db->conn_flush(s->conn);
    }
    if (!got && !atomic_load_explicit(&g_stop_flag, memory_order_acquire)) {
        fprintf(stderr, "blood-hex: portal: step=%s err=%s\n", method,
                fail_err[0] ? fail_err : "failed");
    }
    return got;
}

typedef enum {
    HX_OPEN_OK = 0,
    HX_OPEN_DENIED,
    HX_OPEN_RETRY_NO_TOKEN,
    HX_OPEN_ERR,
} HxOpenStatus;

static HxOpenStatus hx_portal_open_attempt(HxPortalSession *s, uint32_t version,
                                           const char *tok_path, const char *restore_tok) {
    const HxPortalDbus *db = s->db;
    char htok[64], stok[64], sess[HX_PORTAL_OBJPATH_CAP];
    HxPortalResponse resp;
    uint64_t began_ns = hx_portal_mono_ns();

    // 1. CreateSession
    hx_portal_next_token(s, htok, sizeof(htok));
    hx_portal_next_token(s, stok, sizeof(stok));
    HxPortalOpt create_opts[2] = {
        { "handle_token", htok, 0, false },
        { "session_handle_token", stok, 0, false },
    };
    void *msg = hx_portal_build_rd_call(db, "CreateSession", NULL, NULL, create_opts, 2u);
    if (!hx_portal_request(s, "CreateSession", msg, htok, HX_PORTAL_CALL_TIMEOUT_MS, &resp)) {
        return HX_OPEN_ERR;
    }
    if (resp.code != 0 || !resp.has_session_handle ||
        !hx_portal_objpath_valid(resp.session_handle)) {
        fprintf(stderr, "blood-hex: portal: step=CreateSession code=%u has_session=%d version=%u\n",
                resp.code, resp.has_session_handle ? 1 : 0, version);
        return resp.code == 1u ? HX_OPEN_DENIED : HX_OPEN_ERR;
    }
    hx_strlcpy(sess, resp.session_handle, sizeof(sess));

    // 2. SelectDevices (persist_mode and restore_token only on portal version >= 2)
    hx_portal_next_token(s, htok, sizeof(htok));
    HxPortalOpt sel_opts[4] = {
        { "handle_token", htok, 0, false },
        { "types", NULL, HX_PORTAL_DEV_KEYBOARD, true },
    };
    size_t nsel = 2u;
    if (version >= 2u) {
        sel_opts[nsel++] = (HxPortalOpt){ "persist_mode", NULL, HX_PORTAL_PERSIST_UNTIL_REVOKED, true };
        if (restore_tok) {
            sel_opts[nsel++] = (HxPortalOpt){ "restore_token", restore_tok, 0, false };
        }
    }
    msg = hx_portal_build_rd_call(db, "SelectDevices", sess, NULL, sel_opts, nsel);
    if (!hx_portal_request(s, "SelectDevices", msg, htok, HX_PORTAL_CALL_TIMEOUT_MS, &resp)) {
        hx_portal_close_handle(db, s->conn, sess);
        return HX_OPEN_ERR;
    }
    if (resp.code != 0) {
        fprintf(stderr, "blood-hex: portal: step=SelectDevices code=%u has_restore_tok=%d version=%u\n",
                resp.code, restore_tok ? 1 : 0, version);
        hx_portal_close_handle(db, s->conn, sess);
        if (resp.code == 1u) return HX_OPEN_DENIED;
        return (resp.code == 2u && restore_tok) ? HX_OPEN_RETRY_NO_TOKEN : HX_OPEN_ERR;
    }

    // 3. Start (up to 60 s for first-time interactive user approval)
    hx_portal_next_token(s, htok, sizeof(htok));
    HxPortalOpt start_opts[1] = { { "handle_token", htok, 0, false } };
    msg = hx_portal_build_rd_call(db, "Start", sess, "", start_opts, 1u);
    if (!hx_portal_request(s, "Start", msg, htok, HX_PORTAL_START_TIMEOUT_MS, &resp)) {
        hx_portal_close_handle(db, s->conn, sess);
        return HX_OPEN_ERR;
    }
    if (resp.code != 0 || (resp.has_devices && (resp.devices & HX_PORTAL_DEV_KEYBOARD) == 0u)) {
        fprintf(stderr,
                "blood-hex: portal: step=Start code=%u has_devices=%d devices=0x%x version=%u\n",
                resp.code, resp.has_devices ? 1 : 0, resp.devices, version);
        uint32_t code = resp.code;
        explicit_bzero(resp.restore_token, sizeof(resp.restore_token));
        hx_portal_close_handle(db, s->conn, sess);
        if (code == 0u || code == 1u) return HX_OPEN_DENIED;
        return (code == 2u && restore_tok) ? HX_OPEN_RETRY_NO_TOKEN : HX_OPEN_ERR;
    }

    // Restore tokens are single-use: persist the fresh token, or clear a spent one.
    bool restorable = false;
    int save_errno = 0;
    if (version >= 2u && resp.has_restore_token && tok_path[0]) {
        errno = 0;
        restorable = hx_portal_token_save(tok_path, resp.restore_token);
        if (!restorable) save_errno = errno;
    }
    if (!restorable && restore_tok && tok_path[0]) {
        (void)hx_portal_token_clear(tok_path);
    }
    explicit_bzero(resp.restore_token, sizeof(resp.restore_token));

    uint64_t now = hx_portal_mono_ns();
    hx_strlcpy(s->handle, sess, sizeof(s->handle));
    s->open = true;
    // Keep non-restorable grants and KDE sessions open (KDE notifies on every start, #2508).
    s->keep_open = !restorable ||
                   hx_portal_keep_session_open(getenv("XDG_CURRENT_DESKTOP"),
                                               getenv("KDE_FULL_SESSION"));
    char extra[96] = { 0 };
    size_t ep = 0;
    if (resp.has_restore_token && !restorable) {
        int n = snprintf(extra + ep, sizeof(extra) - ep, " save_errno=%d", save_errno);
        if (n > 0) ep += (size_t)n;
    }
    if (!tok_path[0] && ep < sizeof(extra)) {
        int n = snprintf(extra + ep, sizeof(extra) - ep, " has_path=0");
        if (n > 0) ep += (size_t)n;
    }
    if (resp.restore_token_len > HX_PORTAL_TOKEN_MAX && ep < sizeof(extra)) {
        (void)snprintf(extra + ep, sizeof(extra) - ep, " token_len=%zu", resp.restore_token_len);
    }
    fprintf(stderr,
            "blood-hex: portal: session started version=%u has_devices=%d devices=0x%x "
            "has_token=%d token_saved=%d keep_open=%d%s\n",
            version, resp.has_devices ? 1 : 0, resp.devices,
            resp.has_restore_token ? 1 : 0, restorable ? 1 : 0, s->keep_open ? 1 : 0, extra);
    s->prompted = (restore_tok == NULL) || (now - began_ns >= HX_PORTAL_DIALOG_THRESHOLD_NS);
    s->last_used_ns = now;
    s->focus_ready_ns = s->prompted ? (now + HX_PORTAL_FOCUS_SETTLE_NS) : 0;
    atomic_store_explicit(&g_session_open_flag, true, memory_order_release);
    return HX_OPEN_OK;
}

static bool hx_portal_session_open(HxPortalSession *s) {
    if (hx_portal_in_cooldown(hx_portal_mono_ns())) return false;
    const HxPortalDbus *db = hx_portal_dbus();
    if (!db) { hx_portal_set_cooldown(HX_PORTAL_ERR_COOLDOWN_NS); return false; }
    s->db = db;
    s->conn = hx_portal_open_bus(db);
    if (!s->conn) {
        fprintf(stderr, "blood-hex: portal: step=open_bus err=no_bus\n");
        hx_portal_set_cooldown(HX_PORTAL_ERR_COOLDOWN_NS);
        return false;
    }
    if (!hx_portal_sanitize_sender(db->bus_unique_name(s->conn), s->sender, sizeof(s->sender))) {
        hx_portal_session_teardown(s, false);
        hx_portal_set_cooldown(HX_PORTAL_ERR_COOLDOWN_NS);
        return false;
    }
    HxPortalDbusErr err;
    db->err_init(&err);
    db->bus_add_match(s->conn,
                      "type='signal',sender='" HX_PORTAL_BUS_NAME "',"
                      "interface='" HX_PORTAL_SESS_IFACE "',member='Closed'",
                      &err);
    db->err_free(&err);

    uint32_t version = 0;
    char ver_err[128] = { 0 };
    if (!hx_portal_get_u32_prop(db, s->conn, "version", 1000, &version,
                                ver_err, sizeof(ver_err)) || version == 0) {
        fprintf(stderr, "blood-hex: portal: step=Get.version err=%s version=%u\n",
                ver_err[0] ? ver_err : "bad_reply", version);
        hx_portal_session_teardown(s, false);
        hx_portal_set_cooldown(HX_PORTAL_ERR_COOLDOWN_NS);
        return false;
    }

    char tok_path[PATH_MAX];
    char tok[HX_PORTAL_TOKEN_MAX + 1u] = { 0 };
    bool has_path = hx_portal_token_path_from_env(getenv("BLOOD_HEX_HOME"),
                                                  getenv("XDG_STATE_HOME"),
                                                  getenv("HOME"), tok_path, sizeof(tok_path));
    bool has_tok = (version >= 2u && has_path && hx_portal_token_load(tok_path, tok, sizeof(tok)));

    HxOpenStatus st = hx_portal_open_attempt(s, version, tok_path, has_tok ? tok : NULL);
    explicit_bzero(tok, sizeof(tok));
    if (st == HX_OPEN_RETRY_NO_TOKEN) {
        if (has_path) (void)hx_portal_token_clear(tok_path);
        has_tok = false;
        st = hx_portal_open_attempt(s, version, tok_path, NULL);
    }
    if (st == HX_OPEN_OK) return true;
    if (st == HX_OPEN_DENIED) {
        if (has_tok && has_path) (void)hx_portal_token_clear(tok_path);
        hx_portal_set_cooldown(HX_PORTAL_DENY_COOLDOWN_NS);
    } else if (!atomic_load_explicit(&g_stop_flag, memory_order_acquire)) {
        hx_portal_set_cooldown(HX_PORTAL_ERR_COOLDOWN_NS);
    }
    hx_portal_session_teardown(s, false);
    return false;
}

typedef struct {
    HxPortalSession *s;
    const char      *method;
} HxPortalNotifyCtx;

static bool hx_portal_notify_cb(void *ud, int32_t key, uint32_t state, bool is_recovery) {
    HxPortalNotifyCtx *ctx = (HxPortalNotifyCtx *)ud;
    const HxPortalDbus *db = ctx->s->db;
    void *msg = hx_portal_build_rd_call(db, ctx->method, ctx->s->handle, NULL, NULL, 0);
    if (!msg) return false;
    HxPortalDbusIter it;
    db->iter_init_append(msg, &it);
    if (!db->iter_append_basic(&it, HX_DBUS_TYPE_INT32, &key) ||
        !db->iter_append_basic(&it, HX_DBUS_TYPE_UINT32, &state)) {
        db->msg_unref(msg);
        return false;
    }
    HxPortalDbusErr err;
    db->err_init(&err);
    int tmo = is_recovery ? HX_PORTAL_REL_TIMEOUT_MS : HX_PORTAL_KEY_TIMEOUT_MS;
    void *reply = db->conn_send_block(ctx->s->conn, msg, tmo, &err);
    db->msg_unref(msg);
    if (!reply && !is_recovery) {
        char ename[128];
        hx_portal_copy_err(db, &err, "no_reply", ename, sizeof(ename));
        fprintf(stderr, "blood-hex: portal: %s failed err=%s\n", ctx->method, ename);
    }
    db->err_free(&err);
    if (!reply) return false;
    db->msg_unref(reply);
    return true;
}

// ---- Lazy background worker & public LinuxShim entry points ----

typedef struct {
    uint64_t id;
    bool     ctrl;
    bool     shift;
    uint32_t evdev_code;
    uint32_t keysym;
    bool     is_paste;
    bool     in_flight;
    bool     done;
    uint64_t result;
    uint64_t deadline_ns;
} HxPortalReq;

static pthread_once_t  g_sync_once = PTHREAD_ONCE_INIT;
static pthread_mutex_t g_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t  g_cond;
static pthread_t       g_worker_th;
static bool            g_worker_started = false;
static uint64_t        g_next_req_id = 0;
static HxPortalReq     g_req;

static void hx_portal_sync_init_once(void) {
    pthread_condattr_t attr;
    (void)pthread_condattr_init(&attr);
    (void)pthread_condattr_setclock(&attr, CLOCK_MONOTONIC);
    (void)pthread_cond_init(&g_cond, &attr);
    (void)pthread_condattr_destroy(&attr);
}

static void hx_portal_finish_req_locked(uint64_t id, uint64_t result) {
    if (g_req.id == id && !g_req.done) {
        g_req.result = result;
        g_req.in_flight = false;
        g_req.done = true;
        (void)pthread_cond_broadcast(&g_cond);
    }
}

static void *hx_portal_worker(void *arg) {
    (void)arg;
    HxPortalSession sess;
    memset(&sess, 0, sizeof(sess));

    pthread_mutex_lock(&g_mu);
    for (;;) {
        if (atomic_load_explicit(&g_stop_flag, memory_order_acquire)) break;
        if (g_req.id == 0 || g_req.done) {
            if (sess.open && !sess.keep_open) {
                uint64_t idle_at = sess.last_used_ns + HX_PORTAL_IDLE_NS;
                if (hx_portal_mono_ns() >= idle_at) {
                    pthread_mutex_unlock(&g_mu);
                    hx_portal_session_drain(&sess);
                    hx_portal_session_teardown(&sess, true);
                    pthread_mutex_lock(&g_mu);
                    continue;
                }
                struct timespec ts = hx_portal_ns_to_ts(idle_at);
                (void)pthread_cond_timedwait(&g_cond, &g_mu, &ts);
            } else {
                (void)pthread_cond_wait(&g_cond, &g_mu);
            }
            continue;
        }

        HxPortalReq req = g_req;
        pthread_mutex_unlock(&g_mu);

        if (sess.open) hx_portal_session_drain(&sess);
        uint64_t settle_ns = req.is_paste ? HX_PORTAL_CLIPBOARD_SETTLE_NS : 0;
        if (!sess.open) {
            uint64_t began_ns = hx_portal_mono_ns();
            if (!hx_portal_session_open(&sess)) {
                pthread_mutex_lock(&g_mu);
                hx_portal_finish_req_locked(req.id, HX_PORTAL_CHORD_NOT_SENT);
                continue;
            }
            uint64_t elapsed = hx_portal_mono_ns() - began_ns;
            if (sess.prompted) {
                settle_ns = HX_PORTAL_FOCUS_SETTLE_NS;
            } else if (req.is_paste) {
                settle_ns = elapsed < HX_PORTAL_CLIPBOARD_SETTLE_NS
                                ? (HX_PORTAL_CLIPBOARD_SETTLE_NS - elapsed) : 0;
            } else {
                settle_ns = 0;
            }
        } else if (sess.focus_ready_ns != 0) {
            uint64_t now = hx_portal_mono_ns();
            if (now < sess.focus_ready_ns && sess.focus_ready_ns - now > settle_ns) {
                settle_ns = sess.focus_ready_ns - now;
            }
        }

        // Wait out clipboard/focus settle while honoring caller cancellation so a stale
        // chord is never injected after the 600 ms caller budget expired during Start.
        pthread_mutex_lock(&g_mu);
        uint64_t settle_until = hx_portal_mono_ns() + settle_ns;
        bool cancelled = false;
        for (;;) {
            if (atomic_load_explicit(&g_stop_flag, memory_order_acquire) ||
                g_req.id != req.id || g_req.done) {
                cancelled = true;
                break;
            }
            uint64_t now = hx_portal_mono_ns();
            if (now >= req.deadline_ns) { cancelled = true; break; }
            if (now >= settle_until) break;
            uint64_t wake_ns = settle_until < req.deadline_ns ? settle_until : req.deadline_ns;
            struct timespec ts = hx_portal_ns_to_ts(wake_ns);
            (void)pthread_cond_timedwait(&g_cond, &g_mu, &ts);
        }
        if (cancelled) {
            hx_portal_finish_req_locked(req.id, HX_PORTAL_CHORD_NOT_SENT);
            continue;
        }
        g_req.in_flight = true;
        pthread_mutex_unlock(&g_mu);

        bool is_kde = hx_linux_is_kde_desktop(getenv("XDG_CURRENT_DESKTOP"),
                                              getenv("KDE_FULL_SESSION"));
        bool use_kc = hx_portal_use_keycode(is_kde, req.evdev_code, req.keysym);
        HxPortalKeyEvent evs[HX_PORTAL_MAX_KEY_EVENTS];
        size_t nev = hx_portal_build_chord(req.ctrl, req.shift, use_kc,
                                           req.evdev_code, req.keysym, evs);
        HxPortalNotifyCtx ctx = {
            .s = &sess,
            .method = use_kc ? "NotifyKeyboardKeycode" : "NotifyKeyboardKeysym",
        };
        uint64_t res = nev > 0 ? hx_portal_run_keys(evs, nev, hx_portal_notify_cb, &ctx)
                               : HX_PORTAL_CHORD_NOT_SENT;
        sess.last_used_ns = hx_portal_mono_ns();
        if (res != HX_PORTAL_CHORD_SENT) hx_portal_session_teardown(&sess, true);

        pthread_mutex_lock(&g_mu);
        hx_portal_finish_req_locked(req.id, res);
    }
    pthread_mutex_unlock(&g_mu);
    hx_portal_session_teardown(&sess, true);
    return NULL;
}

uint64_t hex_mac_linux_portal_paste_available(void) {
    if (!hx_portal_env_ready()) return 0;
    uint64_t now = hx_portal_mono_ns();
    if (hx_portal_in_cooldown(now)) return 0;
    if (atomic_load_explicit(&g_session_open_flag, memory_order_acquire)) return 1;

    pthread_mutex_lock(&g_probe_mu);
    now = hx_portal_mono_ns();
    if (g_probe_expires_ns != 0 && now < g_probe_expires_ns) {
        bool cached = g_probe_ok;
        pthread_mutex_unlock(&g_probe_mu);
        return cached ? 1u : 0u;
    }
    bool ok = false;
    uint64_t ttl_ns = HX_PORTAL_PROBE_TTL_NS;
    char diag[160] = "available=0 reason=no_libdbus";
    const HxPortalDbus *db = hx_portal_dbus();
    if (db) {
        ttl_ns = HX_PORTAL_PROBE_RETRY_NS;
        hx_strlcpy(diag, "available=0 reason=no_bus", sizeof(diag));
        void *conn = hx_portal_open_bus(db);
        if (conn) {
            uint32_t devs = 0;
            char err_name[128] = { 0 };
            bool got = hx_portal_get_u32_prop(db, conn, "AvailableDeviceTypes",
                                              HX_PORTAL_PROBE_TIMEOUT_MS, &devs,
                                              err_name, sizeof(err_name));
            if (got) {
                ok = (devs & HX_PORTAL_DEV_KEYBOARD) != 0u;
                (void)snprintf(diag, sizeof(diag), "available=%d devices=0x%x", ok ? 1 : 0, devs);
            } else {
                (void)snprintf(diag, sizeof(diag), "available=0 err=%s",
                               err_name[0] ? err_name : "bad_reply");
            }
            ttl_ns = hx_portal_probe_ttl_ns(got, err_name);
            db->conn_close(conn);
            db->conn_unref(conn);
        }
    }
    if ((!ok && strcmp(diag, g_probe_last_diag) != 0) || (ok && g_probe_logged_fail)) {
        fprintf(stderr, "blood-hex: portal: %s\n", diag);
        g_probe_logged_fail = !ok;
    }
    hx_strlcpy(g_probe_last_diag, diag, sizeof(g_probe_last_diag));
    g_probe_ok = ok;
    g_probe_expires_ns = hx_portal_mono_ns() + ttl_ns;
    pthread_mutex_unlock(&g_probe_mu);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_linux_portal_chord(uint64_t ctrl, uint64_t shift,
                                    uint64_t evdev_code, uint64_t keysym) {
    if ((evdev_code == 0 && keysym == 0) ||
        evdev_code > (uint64_t)INT32_MAX || keysym > (uint64_t)INT32_MAX) {
        return 0;
    }
    uint64_t deadline_ns = hx_portal_mono_ns() + HX_PORTAL_CALLER_WAIT_NS;
    if (hex_mac_linux_portal_paste_available() == 0) return 0;
    if (hx_portal_mono_ns() >= deadline_ns) return 0;

    (void)pthread_once(&g_sync_once, hx_portal_sync_init_once);
    pthread_mutex_lock(&g_mu);
    if (!g_worker_started) {
        atomic_store_explicit(&g_stop_flag, false, memory_order_release);
        if (pthread_create(&g_worker_th, NULL, hx_portal_worker, NULL) != 0) {
            pthread_mutex_unlock(&g_mu);
            return 0;
        }
        g_worker_started = true;
    }

    struct timespec abs_dl = hx_portal_ns_to_ts(deadline_ns);
    while (g_req.id != 0) {
        if (hx_portal_mono_ns() >= deadline_ns ||
            pthread_cond_timedwait(&g_cond, &g_mu, &abs_dl) == ETIMEDOUT) {
            pthread_mutex_unlock(&g_mu);
            return 0;
        }
    }

    uint64_t my_id = ++g_next_req_id;
    if (my_id == 0) my_id = ++g_next_req_id;
    g_req = (HxPortalReq){
        .id = my_id,
        .ctrl = ctrl != 0,
        .shift = shift != 0,
        .evdev_code = (uint32_t)evdev_code,
        .keysym = (uint32_t)keysym,
        .is_paste = (ctrl != 0) &&
                    (evdev_code == HX_PORTAL_EVDEV_V || keysym == HX_PORTAL_XK_V),
        .deadline_ns = deadline_ns,
    };
    (void)pthread_cond_broadcast(&g_cond);

    bool grace_used = false;
    uint64_t wait_ns = deadline_ns;
    while (g_req.id == my_id && !g_req.done) {
        struct timespec ts = hx_portal_ns_to_ts(wait_ns);
        int rc = pthread_cond_timedwait(&g_cond, &g_mu, &ts);
        if ((rc == ETIMEDOUT || hx_portal_mono_ns() >= wait_ns) && !g_req.done) {
            if (g_req.in_flight && !grace_used) {
                grace_used = true;
                wait_ns = hx_portal_mono_ns() + HX_PORTAL_INFLIGHT_GRACE_NS;
                continue;
            }
            // Cancel the pending chord; the worker still finishes an in-progress Start
            // to persist the restore token and keep the session ready for next time.
            // If NotifyKeyboard* is already in flight, return ambiguous so callers do
            // not fall back to ydotool and risk a duplicate chord.
            uint64_t timed_out_res = g_req.in_flight ? HX_PORTAL_CHORD_AMBIGUOUS
                                                     : HX_PORTAL_CHORD_NOT_SENT;
            g_req.id = 0;
            (void)pthread_cond_broadcast(&g_cond);
            pthread_mutex_unlock(&g_mu);
            return timed_out_res;
        }
    }
    uint64_t res = (g_req.id == my_id) ? g_req.result : HX_PORTAL_CHORD_NOT_SENT;
    if (g_req.id == my_id) g_req.id = 0;
    (void)pthread_cond_broadcast(&g_cond);
    pthread_mutex_unlock(&g_mu);
    return res;
}

void hx_portal_test_shutdown(void) {
    (void)pthread_once(&g_sync_once, hx_portal_sync_init_once);
    pthread_t th;
    bool join = false;
    pthread_mutex_lock(&g_mu);
    if (g_worker_started) {
        atomic_store_explicit(&g_stop_flag, true, memory_order_release);
        g_req.id = 0;
        (void)pthread_cond_broadcast(&g_cond);
        th = g_worker_th;
        g_worker_started = false;
        join = true;
    }
    pthread_mutex_unlock(&g_mu);
    if (join) (void)pthread_join(th, NULL);

    pthread_mutex_lock(&g_mu);
    memset(&g_req, 0, sizeof(g_req));
    atomic_store_explicit(&g_stop_flag, false, memory_order_release);
    pthread_mutex_unlock(&g_mu);

    pthread_mutex_lock(&g_probe_mu);
    g_probe_ok = false;
    g_probe_logged_fail = false;
    g_probe_last_diag[0] = '\0';
    g_probe_expires_ns = 0;
    pthread_mutex_unlock(&g_probe_mu);
    atomic_store_explicit(&g_cooldown_until_ns, 0, memory_order_release);
    atomic_store_explicit(&g_session_open_flag, false, memory_order_release);
}
