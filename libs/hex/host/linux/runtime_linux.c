// Thin Linux C11 leaf shim: clocks/sleep/UI wake (shared with audio_linux.c and hotkey_linux.c),
// the process-lifetime Blood state anchor, and optional dlopen bridges (libX11, libXtst, and
// variadic libdbus-1 StatusNotifierItem tray). All POSIX/CLI/XDG/file/paste/download/UI logic
// lives in pure Blood under libs/hex/host/linux_*.blood.
#include "linux_util.h"
#include <dlfcn.h>
#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

// ---- Clocks, sleep & coalesced UI wakeup ----

static atomic_uint_fast64_t g_wake_seq = 0;

uint64_t hex_mac_now_ns(void) {
    struct timespec ts = { 0, 0 };
    if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0) return 0;
    return (uint64_t)ts.tv_sec * 1000000000uLL + (uint64_t)ts.tv_nsec;
}

uint64_t hex_mac_epoch_ms(void) {
    struct timespec ts = { 0, 0 };
    if (clock_gettime(CLOCK_REALTIME, &ts) != 0) return 0;
    return (uint64_t)ts.tv_sec * 1000uLL + (uint64_t)(ts.tv_nsec / 1000000L);
}

int64_t hex_mac_local_tz_offset_secs(int64_t epoch_secs) {
    time_t t = (time_t)epoch_secs;
    struct tm local_tm;
    if (!localtime_r(&t, &local_tm)) return 0;
    return (int64_t)local_tm.tm_gmtoff;
}

void hex_mac_sleep_ms(uint64_t ms) {
    struct timespec req = {
        .tv_sec = (time_t)(ms / 1000uLL),
        .tv_nsec = (long)((ms % 1000uLL) * 1000000uLL),
    };
    struct timespec rem;
    while (nanosleep(&req, &rem) != 0 && errno == EINTR) req = rem;
}

// Exported by pkg/ui/linux/shell_linux.c (process-global eventfd). Weak so standalone
// C unit tests that do not link pkg/ui resolve it to NULL, while the app binary binds
// it directly at link time without needing -rdynamic.
extern void blood_linux_wake_ui(void) __attribute__((weak));

void hex_mac_wake_ui(void) {
    (void)atomic_fetch_add_explicit(&g_wake_seq, 1u, memory_order_release);
    if (blood_linux_wake_ui != NULL) {
        blood_linux_wake_ui();
    }
}

// ---- Process-lifetime anchor for libs/hex/host/linux_*.blood (matches asr_shim.c) ----

static pthread_mutex_t      g_linux_anchor_mu = PTHREAD_MUTEX_INITIALIZER;
static atomic_uint_fast64_t g_linux_anchor_box = 0;

void hex_mac_linux_anchor_lock(void) { pthread_mutex_lock(&g_linux_anchor_mu); }
void hex_mac_linux_anchor_unlock(void) { pthread_mutex_unlock(&g_linux_anchor_mu); }
uint64_t hex_mac_linux_anchor_get(void) { return atomic_load_explicit(&g_linux_anchor_box, memory_order_acquire); }
void hex_mac_linux_anchor_set(uint64_t id) { atomic_store_explicit(&g_linux_anchor_box, id, memory_order_release); }

// ---- Optional libX11 / libXtst dlopen helpers ----

static pthread_mutex_t g_x11_mu = PTHREAD_MUTEX_INITIALIZER;
static bool            g_x11_threads_init = false;

typedef int (*HxXErrFn)(void *, void *);
typedef HxXErrFn (*HxXSetErrFn)(HxXErrFn);

static int hx_x11_ignore_error(void *dpy, void *ev) {
    (void)dpy;
    (void)ev;
    return 0;
}

static void *hx_x11_open_lib(void) {
    // Keep libX11 resident (RTLD_NODELETE) so XInitThreads() state outlives individual calls.
    void *lib = dlopen("libX11.so.6", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    if (!lib) return NULL;
    pthread_mutex_lock(&g_x11_mu);
    if (!g_x11_threads_init) {
        int (*xinit)(void) = dlsym(lib, "XInitThreads");
        if (xinit) (void)xinit();
        g_x11_threads_init = true;
    }
    pthread_mutex_unlock(&g_x11_mu);
    return lib;
}

uint64_t hex_mac_linux_x11_active_window(uint8_t *app_out, uint64_t app_cap,
                                         uint8_t *title_out, uint64_t title_cap,
                                         int64_t *meta_out, uint64_t meta_cap) {
    if (meta_out && meta_cap >= 3) {
        meta_out[0] = 0;
        meta_out[1] = 0;
        meta_out[2] = 0;
    }
    if (!hx_is_x11()) return 0;
    void *lib = hx_x11_open_lib();
    if (!lib) return 0;
    typedef void *(*OpenFn)(const char *);
    typedef int (*CloseFn)(void *);
    typedef unsigned long (*RootFn)(void *);
    typedef unsigned long (*InternFn)(void *, const char *, int);
    typedef int (*GetPropFn)(void *, unsigned long, unsigned long, long, long, int, unsigned long,
                             unsigned long *, int *, unsigned long *, unsigned long *, unsigned char **);
    typedef int (*FreeFn)(void *);
    typedef int (*SyncFn)(void *, int);
    OpenFn xopen = (OpenFn)dlsym(lib, "XOpenDisplay");
    CloseFn xclose = (CloseFn)dlsym(lib, "XCloseDisplay");
    RootFn xroot = (RootFn)dlsym(lib, "XDefaultRootWindow");
    InternFn xintern = (InternFn)dlsym(lib, "XInternAtom");
    GetPropFn xget = (GetPropFn)dlsym(lib, "XGetWindowProperty");
    FreeFn xfree = (FreeFn)dlsym(lib, "XFree");
    HxXSetErrFn xseterr = (HxXSetErrFn)dlsym(lib, "XSetErrorHandler");
    SyncFn xsync = (SyncFn)dlsym(lib, "XSync");
    if (!xopen || !xclose || !xroot || !xintern || !xget || !xfree) { dlclose(lib); return 0; }

    void *dpy = xopen(NULL);
    if (!dpy) { dlclose(lib); return 0; }
    // Guard XGetWindowProperty against BadWindow when the focused window closes mid-query.
    // XSetErrorHandler is process-wide; g_x11_mu only serializes calls in runtime_linux.c,
    // not unrelated libX11 callers in other threads or libraries.
    pthread_mutex_lock(&g_x11_mu);
    HxXErrFn prev_err = xseterr ? xseterr(hx_x11_ignore_error) : NULL;
    unsigned long root = xroot(dpy);
    unsigned long a_active = xintern(dpy, "_NET_ACTIVE_WINDOW", 1);
    unsigned long type = 0, nitems = 0, after = 0;
    int fmt = 0;
    unsigned char *prop = NULL;
    unsigned long win = 0;
    if (a_active && xget(dpy, root, a_active, 0, 1, 0, 0, &type, &fmt, &nitems, &after, &prop) == 0 && prop) {
        if (nitems >= 1 && fmt == 32) memcpy(&win, prop, sizeof(win));
        xfree(prop);
    }
    uint64_t ok = 0;
    if (win) {
        unsigned long a_cls = xintern(dpy, "WM_CLASS", 1);
        prop = NULL;
        if (a_cls && xget(dpy, win, a_cls, 0, 64, 0, 0, &type, &fmt, &nitems, &after, &prop) == 0 && prop) {
            if (nitems > 0 && app_out && app_cap > 0) {
                const char *inst = (const char *)prop;
                size_t ilen = strnlen(inst, nitems);
                const char *cls = (ilen + 1 < nitems && prop[ilen + 1]) ? (inst + ilen + 1) : inst;
                size_t rem = (size_t)(nitems - (size_t)(cls - inst));
                size_t clen = strnlen(cls, rem);
                uint64_t copy = hex_utf8_safe_prefix(cls, (uint64_t)clen, app_cap);
                if (copy > 0) memcpy(app_out, cls, (size_t)copy);
                if (meta_out && meta_cap >= 3) meta_out[0] = (int64_t)copy;
                ok = 1u;
            }
            xfree(prop);
        }
        if (title_out && title_cap > 0) {
            unsigned long a_name = xintern(dpy, "_NET_WM_NAME", 1);
            prop = NULL;
            if (a_name && xget(dpy, win, a_name, 0, 256, 0, 0, &type, &fmt, &nitems, &after, &prop) == 0 && prop) {
                size_t tlen = strnlen((const char *)prop, nitems);
                uint64_t copy = hex_utf8_safe_prefix((const char *)prop, (uint64_t)tlen, title_cap);
                if (copy > 0) memcpy(title_out, prop, (size_t)copy);
                if (meta_out && meta_cap >= 3) meta_out[1] = (int64_t)copy;
                xfree(prop);
            }
        }
        if (meta_out && meta_cap >= 3) {
            unsigned long a_pid = xintern(dpy, "_NET_WM_PID", 1);
            prop = NULL;
            if (a_pid && xget(dpy, win, a_pid, 0, 1, 0, 0, &type, &fmt, &nitems, &after, &prop) == 0 && prop) {
                if (nitems >= 1 && fmt == 32) {
                    unsigned long pid_val = 0;
                    memcpy(&pid_val, prop, sizeof(pid_val));
                    meta_out[2] = (int64_t)pid_val;
                }
                xfree(prop);
            }
        }
    }
    if (xsync) (void)xsync(dpy, 0);
    if (xseterr) (void)xseterr(prev_err);
    pthread_mutex_unlock(&g_x11_mu);
    xclose(dpy);
    dlclose(lib);
    return ok;
}

uint64_t hex_mac_linux_xtest_chord(uint64_t ctrl, uint64_t shift, uint64_t keysym) {
    if (!hx_is_x11()) return 0;
    void *x11 = hx_x11_open_lib();
    void *xtst = dlopen("libXtst.so.6", RTLD_LAZY | RTLD_LOCAL);
    if (!x11 || !xtst) {
        if (x11) dlclose(x11);
        if (xtst) dlclose(xtst);
        return 0;
    }
    void *(*xopen)(const char *) = dlsym(x11, "XOpenDisplay");
    int (*xclose)(void *) = dlsym(x11, "XCloseDisplay");
    int (*xflush)(void *) = dlsym(x11, "XFlush");
    unsigned char (*ks2kc)(void *, unsigned long) = dlsym(x11, "XKeysymToKeycode");
    int (*fake)(void *, unsigned int, int, unsigned long) = dlsym(xtst, "XTestFakeKeyEvent");
    uint64_t ok = 0;
    if (xopen && xclose && xflush && ks2kc && fake) {
        void *dpy = xopen(NULL);
        if (dpy) {
            unsigned char kc_ctrl  = ks2kc(dpy, 0xffe3uL); // XK_Control_L
            unsigned char kc_shift = ks2kc(dpy, 0xffe1uL); // XK_Shift_L
            unsigned char kc_key   = ks2kc(dpy, (unsigned long)keysym);
            if (kc_key && (!ctrl || kc_ctrl) && (!shift || kc_shift)) {
                if (ctrl)  fake(dpy, kc_ctrl, 1, 0);
                if (shift) fake(dpy, kc_shift, 1, 0);
                fake(dpy, kc_key, 1, 0);
                fake(dpy, kc_key, 0, 0);
                if (shift) fake(dpy, kc_shift, 0, 0);
                if (ctrl)  fake(dpy, kc_ctrl, 0, 0);
                xflush(dpy);
                ok = 1u;
            }
            xclose(dpy);
        }
    }
    dlclose(xtst);
    dlclose(x11);
    return ok;
}

uint64_t hex_mac_display_rect(uint64_t did, double *out_xywh, uint64_t rect_cap) {
    (void)did;
    if (!out_xywh || rect_cap < 4 || hx_is_wayland() || !hx_is_x11()) return 0;
    void *x11 = hx_x11_open_lib();
    if (!x11) return 0;
    void *(*xopen)(const char *) = dlsym(x11, "XOpenDisplay");
    int (*xclose)(void *) = dlsym(x11, "XCloseDisplay");
    int (*xscr)(void *) = dlsym(x11, "XDefaultScreen");
    int (*xw)(void *, int) = dlsym(x11, "XDisplayWidth");
    int (*xh)(void *, int) = dlsym(x11, "XDisplayHeight");
    uint64_t ok = 0;
    if (xopen && xclose && xscr && xw && xh) {
        void *dpy = xopen(NULL);
        if (dpy) {
            int sc = xscr(dpy);
            out_xywh[0] = 0.0; out_xywh[1] = 0.0;
            out_xywh[2] = (double)xw(dpy, sc); out_xywh[3] = (double)xh(dpy, sc);
            xclose(dpy);
            ok = 1u;
        }
    }
    dlclose(x11);
    return ok;
}

uint64_t hex_mac_cursor_display_rect(uint64_t *out_did, uint64_t did_cap, double *out_xywh, uint64_t rect_cap) {
    uint64_t ok = hex_mac_display_rect(1u, out_xywh, rect_cap);
    if (out_did && did_cap >= 1) out_did[0] = ok ? 1u : 0u;
    return ok;
}

// ---- StatusNotifierItem tray (optional libdbus-1.so.3 via dlopen; variadic append_args) ----

#define ST_RING_CAP 32u

typedef struct {
    uint32_t             ring[ST_RING_CAP];
    atomic_uint_fast32_t r, w;
    atomic_uint_fast64_t mode;
    char                 title[128];
    char                 icon[64];
    pthread_mutex_t      mu;
    pthread_t            dbus_th;
    bool                 dbus_started;
    atomic_bool          stop;
} HexStatus;

static void status_push(HexStatus *s, uint32_t cmd) {
    uint32_t w = atomic_load_explicit(&s->w, memory_order_relaxed);
    uint32_t r = atomic_load_explicit(&s->r, memory_order_acquire);
    if (w - r < ST_RING_CAP) {
        s->ring[w & (ST_RING_CAP - 1u)] = cmd;
        atomic_store_explicit(&s->w, w + 1u, memory_order_release);
        hex_mac_wake_ui();
    }
}

typedef struct { const char *name; const char *message; unsigned flags; void *pad[5]; } HxDbusErr;
// Oversized, pointer-aligned mirror of libdbus-1's DBusMessageIter (72 bytes on LP64).
typedef struct { void *d1; void *d2; uint32_t d3; int d4[9]; void *pad[4]; } HxDbusIter;

#define HX_DBUS_MSG_METHOD_CALL 1
#define HX_SNI_PATH    "/StatusNotifierItem"
#define HX_SNI_IFACE   "org.kde.StatusNotifierItem"
#define HX_PROPS_IFACE "org.freedesktop.DBus.Properties"
#define HX_INTRO_IFACE "org.freedesktop.DBus.Introspectable"
#define HX_PEER_IFACE  "org.freedesktop.DBus.Peer"

typedef struct {
    void        (*err_init)(HxDbusErr *);
    void        (*err_free)(HxDbusErr *);
    void       *(*bus_get)(int, HxDbusErr *);
    int         (*req_name)(void *, const char *, unsigned, HxDbusErr *);
    void       *(*msg_call)(const char *, const char *, const char *, const char *);
    void       *(*msg_ret)(void *);
    void       *(*msg_err)(void *, const char *, const char *);
    void       *(*msg_sig)(const char *, const char *, const char *);
    uint32_t    (*msg_append)(void *, int, ...);
    uint32_t    (*msg_get_args)(void *, HxDbusErr *, int, ...);
    uint32_t    (*msg_is_call)(void *, const char *, const char *);
    int         (*msg_get_type)(void *);
    const char *(*msg_get_path)(void *);
    void        (*msg_unref)(void *);
    void        (*iter_init_append)(void *, HxDbusIter *);
    uint32_t    (*iter_append)(HxDbusIter *, int, const void *);
    uint32_t    (*iter_open)(HxDbusIter *, int, const char *, HxDbusIter *);
    uint32_t    (*iter_close)(HxDbusIter *, HxDbusIter *);
    void        (*iter_abandon)(HxDbusIter *, HxDbusIter *);
    uint32_t    (*conn_send)(void *, void *, uint32_t *);
    void        (*conn_flush)(void *);
    uint32_t    (*conn_rw)(void *, int);
    void       *(*conn_pop)(void *);
    void        (*conn_close)(void *);
    void        (*conn_unref)(void *);
} HxDbusApi;

typedef struct { const char *name; const char *val; } HxSniStrProp;

// Maps StatusHost.set_mode codes (src/host/mac.blood: 0=Hidden, 1=Listening, 2=Processing,
// 3=Error, 4=MeetingRecording, 5=CallDetected, 6=ScreenRecording) to freedesktop icon names.
const char *hx_sni_mode_icon(uint64_t mode) {
    switch (mode) {
        case 1u:
        case 4u:
        case 6u: return "media-record";
        case 2u: return "emblem-synchronizing";
        case 3u: return "dialog-error";
        case 5u: return "call-start";
        default: return "audio-input-microphone";
    }
}

const char *hx_sni_mode_title(uint64_t mode) {
    switch (mode) {
        case 1u: return "Blood Hex (Listening)";
        case 2u: return "Blood Hex (Processing)";
        case 3u: return "Blood Hex (Error)";
        case 4u: return "Blood Hex (Recording)";
        case 5u: return "Blood Hex (Call Detected)";
        case 6u: return "Blood Hex (Recording Screen)";
        default: return "Blood Hex";
    }
}

#define HX_SNI_STR_PROP_COUNT 5u

static void sni_fill_str_props(uint64_t mode, HxSniStrProp out[HX_SNI_STR_PROP_COUNT]) {
    out[0] = (HxSniStrProp){ "Category", "ApplicationStatus" };
    out[1] = (HxSniStrProp){ "Id",       "blood-hex" };
    out[2] = (HxSniStrProp){ "Title",    hx_sni_mode_title(mode) };
    out[3] = (HxSniStrProp){ "Status",   "Active" };
    out[4] = (HxSniStrProp){ "IconName", hx_sni_mode_icon(mode) };
}

static const char k_sni_root_xml[] =
    "<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" "
    "\"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">"
    "<node><node name=\"StatusNotifierItem\"/></node>";

static const char k_sni_introspect_xml[] =
    "<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" "
    "\"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">"
    "<node>"
    "<interface name=\"org.kde.StatusNotifierItem\">"
    "<property name=\"Category\" type=\"s\" access=\"read\"/>"
    "<property name=\"Id\" type=\"s\" access=\"read\"/>"
    "<property name=\"Title\" type=\"s\" access=\"read\"/>"
    "<property name=\"Status\" type=\"s\" access=\"read\"/>"
    "<property name=\"IconName\" type=\"s\" access=\"read\"/>"
    "<property name=\"ItemIsMenu\" type=\"b\" access=\"read\"/>"
    "<method name=\"ContextMenu\"><arg name=\"x\" type=\"i\" direction=\"in\"/>"
    "<arg name=\"y\" type=\"i\" direction=\"in\"/></method>"
    "<method name=\"Activate\"><arg name=\"x\" type=\"i\" direction=\"in\"/>"
    "<arg name=\"y\" type=\"i\" direction=\"in\"/></method>"
    "<method name=\"SecondaryActivate\"><arg name=\"x\" type=\"i\" direction=\"in\"/>"
    "<arg name=\"y\" type=\"i\" direction=\"in\"/></method>"
    "<method name=\"Scroll\"><arg name=\"delta\" type=\"i\" direction=\"in\"/>"
    "<arg name=\"orientation\" type=\"s\" direction=\"in\"/></method>"
    "<signal name=\"NewTitle\"/>"
    "<signal name=\"NewIcon\"/>"
    "</interface>"
    "<interface name=\"org.freedesktop.DBus.Properties\">"
    "<method name=\"Get\"><arg name=\"interface_name\" type=\"s\" direction=\"in\"/>"
    "<arg name=\"property_name\" type=\"s\" direction=\"in\"/>"
    "<arg name=\"value\" type=\"v\" direction=\"out\"/></method>"
    "<method name=\"GetAll\"><arg name=\"interface_name\" type=\"s\" direction=\"in\"/>"
    "<arg name=\"properties\" type=\"a{sv}\" direction=\"out\"/></method>"
    "</interface>"
    "<interface name=\"org.freedesktop.DBus.Introspectable\">"
    "<method name=\"Introspect\"><arg name=\"xml_data\" type=\"s\" direction=\"out\"/></method>"
    "</interface>"
    "</node>";

static bool sni_send_and_unref(const HxDbusApi *db, void *conn, void *reply) {
    if (!reply) return false;
    bool ok = db->conn_send(conn, reply, NULL) != 0;
    db->msg_unref(reply);
    return ok;
}

static bool sni_send_empty(const HxDbusApi *db, void *conn, void *call) {
    return db->msg_ret ? sni_send_and_unref(db, conn, db->msg_ret(call)) : false;
}

static bool sni_send_error(const HxDbusApi *db, void *conn, void *call, const char *name, const char *msg) {
    return db->msg_err ? sni_send_and_unref(db, conn, db->msg_err(call, name, msg)) : false;
}

static bool sni_emit_signal(const HxDbusApi *db, void *conn, const char *name) {
    return db->msg_sig ? sni_send_and_unref(db, conn, db->msg_sig("/StatusNotifierItem", HX_SNI_IFACE, name)) : false;
}

static void sni_sync_mode(const HxDbusApi *db, void *conn, const HexStatus *s, uint64_t *last_mode) {
    uint64_t cur = atomic_load_explicit(&s->mode, memory_order_acquire);
    if (cur == *last_mode) return;
    bool sent = false;
    if (strcmp(hx_sni_mode_icon(cur), hx_sni_mode_icon(*last_mode)) != 0) {
        if (sni_emit_signal(db, conn, "NewIcon")) sent = true;
    }
    if (strcmp(hx_sni_mode_title(cur), hx_sni_mode_title(*last_mode)) != 0) {
        if (sni_emit_signal(db, conn, "NewTitle")) sent = true;
    }
    *last_mode = cur;
    if (sent && db->conn_flush) db->conn_flush(conn);
}

static bool sni_append_variant(const HxDbusApi *db, HxDbusIter *it, int type, const char *sig, const void *val) {
    HxDbusIter var;
    memset(&var, 0, sizeof(var));
    if (!db->iter_open(it, 'v', sig, &var)) return false;
    if (!db->iter_append(&var, type, val)) {
        if (db->iter_abandon) db->iter_abandon(it, &var);
        return false;
    }
    return db->iter_close(it, &var) != 0;
}

static bool sni_append_dict_entry(const HxDbusApi *db, HxDbusIter *arr, const char *key,
                                  int type, const char *sig, const void *val) {
    HxDbusIter ent;
    memset(&ent, 0, sizeof(ent));
    if (!db->iter_open(arr, 'e', NULL, &ent)) return false;
    if (!db->iter_append(&ent, 's', &key) || !sni_append_variant(db, &ent, type, sig, val)) {
        if (db->iter_abandon) db->iter_abandon(arr, &ent);
        return false;
    }
    return db->iter_close(arr, &ent) != 0;
}

static bool sni_has_iter(const HxDbusApi *db) {
    return db->msg_ret && db->msg_get_args && db->iter_init_append &&
           db->iter_append && db->iter_open && db->iter_close;
}

static bool sni_handle_prop_get(const HxDbusApi *db, void *conn, void *m, uint64_t mode) {
    if (!sni_has_iter(db)) return false;
    HxDbusErr err;
    db->err_init(&err);
    const char *iface = NULL, *prop = NULL;
    if (!db->msg_get_args(m, &err, 's', &iface, 's', &prop, 0) || !iface || !prop) {
        if (db->err_free) db->err_free(&err);
        return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.InvalidArgs", "expected (ss)");
    }
    if (iface[0] != '\0' && strcmp(iface, HX_SNI_IFACE) != 0) {
        return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.UnknownInterface", iface);
    }
    int type = 0;
    const char *sig = NULL;
    const char *sval = NULL;
    uint32_t bval = 0u; // dbus_bool_t is 32-bit unsigned.
    const void *val = NULL;
    HxSniStrProp props[HX_SNI_STR_PROP_COUNT];
    sni_fill_str_props(mode, props);
    for (size_t i = 0; i < HX_SNI_STR_PROP_COUNT; i++) {
        if (strcmp(prop, props[i].name) == 0) {
            type = 's'; sig = "s"; sval = props[i].val; val = &sval;
            break;
        }
    }
    if (!val && strcmp(prop, "ItemIsMenu") == 0) {
        type = 'b'; sig = "b"; val = &bval;
    }
    if (!val) {
        return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.UnknownProperty", prop);
    }
    void *reply = db->msg_ret(m);
    if (!reply) return false;
    HxDbusIter it;
    memset(&it, 0, sizeof(it));
    db->iter_init_append(reply, &it);
    if (!sni_append_variant(db, &it, type, sig, val)) {
        db->msg_unref(reply);
        return false;
    }
    return sni_send_and_unref(db, conn, reply);
}

static bool sni_handle_prop_get_all(const HxDbusApi *db, void *conn, void *m, uint64_t mode) {
    if (!sni_has_iter(db)) return false;
    HxDbusErr err;
    db->err_init(&err);
    const char *iface = NULL;
    if (!db->msg_get_args(m, &err, 's', &iface, 0) || !iface) {
        if (db->err_free) db->err_free(&err);
        return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.InvalidArgs", "expected (s)");
    }
    bool is_sni = (iface[0] == '\0' || strcmp(iface, HX_SNI_IFACE) == 0);
    bool is_std = (strcmp(iface, HX_PROPS_IFACE) == 0 || strcmp(iface, HX_INTRO_IFACE) == 0);
    if (!is_sni && !is_std) {
        return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.UnknownInterface", iface);
    }
    void *reply = db->msg_ret(m);
    if (!reply) return false;
    HxDbusIter it, arr;
    memset(&it, 0, sizeof(it));
    memset(&arr, 0, sizeof(arr));
    db->iter_init_append(reply, &it);
    if (!db->iter_open(&it, 'a', "{sv}", &arr)) { db->msg_unref(reply); return false; }
    bool ok = true;
    if (is_sni) {
        HxSniStrProp props[HX_SNI_STR_PROP_COUNT];
        sni_fill_str_props(mode, props);
        for (size_t i = 0; i < HX_SNI_STR_PROP_COUNT && ok; i++) {
            const char *sval = props[i].val;
            ok = sni_append_dict_entry(db, &arr, props[i].name, 's', "s", &sval);
        }
        uint32_t is_menu = 0u; // dbus_bool_t is 32-bit unsigned.
        if (ok) ok = sni_append_dict_entry(db, &arr, "ItemIsMenu", 'b', "b", &is_menu);
    }
    if (!ok) {
        if (db->iter_abandon) db->iter_abandon(&it, &arr);
        db->msg_unref(reply);
        return false;
    }
    if (!db->iter_close(&it, &arr)) { db->msg_unref(reply); return false; }
    return sni_send_and_unref(db, conn, reply);
}

static bool sni_handle_message(const HxDbusApi *db, void *conn, HexStatus *s, void *m) {
    if (!db->msg_get_type || db->msg_get_type(m) != HX_DBUS_MSG_METHOD_CALL) return false;
    if (db->msg_is_call(m, HX_PEER_IFACE, "Ping")) {
        return sni_send_empty(db, conn, m);
    }
    const char *path = db->msg_get_path ? db->msg_get_path(m) : NULL;
    bool is_root = (path && strcmp(path, "/") == 0);
    bool is_item = (path && strcmp(path, HX_SNI_PATH) == 0);
    if (db->msg_is_call(m, HX_INTRO_IFACE, "Introspect") && (is_root || is_item)) {
        if (!db->msg_ret) return false;
        const char *xml = is_root ? k_sni_root_xml : k_sni_introspect_xml;
        void *reply = db->msg_ret(m);
        if (!reply) return false;
        if (!db->msg_append(reply, 's', &xml, 0)) { db->msg_unref(reply); return false; }
        return sni_send_and_unref(db, conn, reply);
    }
    if (!is_item) {
        return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.UnknownObject",
                              path ? path : "unknown object");
    }
    if (db->msg_is_call(m, HX_SNI_IFACE, "Activate")) {
        status_push(s, 1u);
        return sni_send_empty(db, conn, m);
    }
    if (db->msg_is_call(m, HX_SNI_IFACE, "SecondaryActivate")) {
        status_push(s, 3u);
        return sni_send_empty(db, conn, m);
    }
    if (db->msg_is_call(m, HX_SNI_IFACE, "ContextMenu") ||
        db->msg_is_call(m, HX_SNI_IFACE, "Scroll")) {
        return sni_send_empty(db, conn, m);
    }
    if (db->msg_is_call(m, HX_PROPS_IFACE, "Get")) {
        return sni_handle_prop_get(db, conn, m, atomic_load_explicit(&s->mode, memory_order_acquire));
    }
    if (db->msg_is_call(m, HX_PROPS_IFACE, "GetAll")) {
        return sni_handle_prop_get_all(db, conn, m, atomic_load_explicit(&s->mode, memory_order_acquire));
    }
    return sni_send_error(db, conn, m, "org.freedesktop.DBus.Error.UnknownMethod", "unknown method");
}

static void *sni_thread(void *arg) {
    HexStatus *s = (HexStatus *)arg;
    if (!getenv("DBUS_SESSION_BUS_ADDRESS")) return NULL;
    // Keep libdbus-1 resident (RTLD_NODELETE): it holds process-global message caches and TLS keys.
    void *lib = dlopen("libdbus-1.so.3", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    if (!lib) return NULL;
    uint32_t (*threads_init)(void) = dlsym(lib, "dbus_threads_init_default");
    if (threads_init) (void)threads_init();
    HxDbusApi db = {
        .err_init         = dlsym(lib, "dbus_error_init"),
        .err_free         = dlsym(lib, "dbus_error_free"),
        .bus_get          = dlsym(lib, "dbus_bus_get_private"),
        .req_name         = dlsym(lib, "dbus_bus_request_name"),
        .msg_call         = dlsym(lib, "dbus_message_new_method_call"),
        .msg_ret          = dlsym(lib, "dbus_message_new_method_return"),
        .msg_err          = dlsym(lib, "dbus_message_new_error"),
        .msg_sig          = dlsym(lib, "dbus_message_new_signal"),
        .msg_append       = dlsym(lib, "dbus_message_append_args"),
        .msg_get_args     = dlsym(lib, "dbus_message_get_args"),
        .msg_is_call      = dlsym(lib, "dbus_message_is_method_call"),
        .msg_get_type     = dlsym(lib, "dbus_message_get_type"),
        .msg_get_path     = dlsym(lib, "dbus_message_get_path"),
        .msg_unref        = dlsym(lib, "dbus_message_unref"),
        .iter_init_append = dlsym(lib, "dbus_message_iter_init_append"),
        .iter_append      = dlsym(lib, "dbus_message_iter_append_basic"),
        .iter_open        = dlsym(lib, "dbus_message_iter_open_container"),
        .iter_close       = dlsym(lib, "dbus_message_iter_close_container"),
        .iter_abandon     = dlsym(lib, "dbus_message_iter_abandon_container"),
        .conn_send        = dlsym(lib, "dbus_connection_send"),
        .conn_flush       = dlsym(lib, "dbus_connection_flush"),
        .conn_rw          = dlsym(lib, "dbus_connection_read_write"),
        .conn_pop         = dlsym(lib, "dbus_connection_pop_message"),
        .conn_close       = dlsym(lib, "dbus_connection_close"),
        .conn_unref       = dlsym(lib, "dbus_connection_unref"),
    };
    if (!db.err_init || !db.bus_get || !db.req_name || !db.msg_call || !db.msg_append ||
        !db.conn_send || !db.conn_rw || !db.conn_pop || !db.msg_is_call ||
        !db.msg_get_type || !db.msg_get_path || !db.msg_unref ||
        !db.conn_close || !db.conn_unref) {
        dlclose(lib);
        return NULL;
    }
    HxDbusErr err;
    db.err_init(&err);
    void (*set_exit)(void *, uint32_t) = dlsym(lib, "dbus_connection_set_exit_on_disconnect");
    void *conn = db.bus_get(0 /* DBUS_BUS_SESSION */, &err);
    if (!conn) { if (db.err_free) db.err_free(&err); dlclose(lib); return NULL; }
    if (set_exit) set_exit(conn, 0u);
    char bus_name[96];
    snprintf(bus_name, sizeof(bus_name), "org.kde.StatusNotifierItem-%d-1", (int)getpid());
    (void)db.req_name(conn, bus_name, 0, &err);
    if (db.err_free) db.err_free(&err);

    uint64_t last_mode = atomic_load_explicit(&s->mode, memory_order_acquire);
    void *reg = db.msg_call("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
                            "org.kde.StatusNotifierWatcher", "RegisterStatusNotifierItem");
    if (reg) {
        const char *svc = bus_name;
        (void)db.msg_append(reg, 's', &svc, 0);
        (void)db.conn_send(conn, reg, NULL);
        if (db.conn_flush) db.conn_flush(conn);
        db.msg_unref(reg);
    }
    while (!atomic_load_explicit(&s->stop, memory_order_acquire)) {
        sni_sync_mode(&db, conn, s, &last_mode);
        if (!db.conn_rw(conn, 100)) break;
        bool sent = false;
        void *m;
        while ((m = db.conn_pop(conn)) != NULL) {
            if (sni_handle_message(&db, conn, s, m)) sent = true;
            db.msg_unref(m);
        }
        if (sent && db.conn_flush) db.conn_flush(conn);
    }
    db.conn_close(conn);
    db.conn_unref(conn);
    dlclose(lib);
    return NULL;
}

uint64_t hex_mac_status_open(void) {
    HexStatus *s = (HexStatus *)calloc(1, sizeof(*s));
    if (!s) return 0;
    pthread_mutex_init(&s->mu, NULL);
    atomic_init(&s->r, 0); atomic_init(&s->w, 0);
    atomic_init(&s->mode, 0); atomic_init(&s->stop, false);
    hx_strlcpy(s->title, "Blood Hex", sizeof(s->title));
    hx_strlcpy(s->icon, "audio-input-microphone", sizeof(s->icon));
    if (getenv("DBUS_SESSION_BUS_ADDRESS") &&
        pthread_create(&s->dbus_th, NULL, sni_thread, s) == 0) {
        s->dbus_started = true;
    }
    return (uint64_t)(uintptr_t)s;
}

uint64_t hex_mac_status_set_icon(uint64_t h, const uint8_t *name, uint64_t len) {
    HexStatus *s = (HexStatus *)(uintptr_t)h;
    if (!s) return 0;
    pthread_mutex_lock(&s->mu);
    bool ok = hx_copy_cstr(name, len, s->icon, sizeof(s->icon));
    pthread_mutex_unlock(&s->mu);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_status_set_mode(uint64_t h, uint64_t mode) {
    HexStatus *s = (HexStatus *)(uintptr_t)h;
    if (!s) return 0;
    atomic_store_explicit(&s->mode, mode, memory_order_release);
    return 1u;
}

uint64_t hex_mac_status_set_visible(uint64_t h, uint64_t visible) {
    (void)h; (void)visible;
    return 0;
}

uint64_t hex_mac_status_set_title(uint64_t h, const uint8_t *title, uint64_t len) {
    HexStatus *s = (HexStatus *)(uintptr_t)h;
    if (!s) return 0;
    pthread_mutex_lock(&s->mu);
    bool ok = hx_copy_cstr(title, len, s->title, sizeof(s->title));
    pthread_mutex_unlock(&s->mu);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_status_set_menu(uint64_t h, const uint8_t *spec, uint64_t len) {
    // Return 1 so src/live/status.blood caches last_spec instead of resending every tick.
    (void)spec; (void)len;
    return h ? 1u : 0u;
}

uint64_t hex_mac_status_poll(uint64_t h) {
    HexStatus *s = (HexStatus *)(uintptr_t)h;
    if (!s) return 0;
    uint32_t r = atomic_load_explicit(&s->r, memory_order_relaxed);
    uint32_t w = atomic_load_explicit(&s->w, memory_order_acquire);
    if (r == w) return 0;
    uint32_t cmd = s->ring[r & (ST_RING_CAP - 1u)];
    atomic_store_explicit(&s->r, r + 1u, memory_order_release);
    return (uint64_t)cmd;
}

uint64_t hex_mac_status_close(uint64_t h) {
    HexStatus *s = (HexStatus *)(uintptr_t)h;
    if (!s) return 0;
    atomic_store_explicit(&s->stop, true, memory_order_release);
    if (s->dbus_started) pthread_join(s->dbus_th, NULL);
    pthread_mutex_destroy(&s->mu);
    free(s);
    return 1u;
}
