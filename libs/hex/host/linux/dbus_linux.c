// Shared libdbus-1.so.3 dlopen loader (kept resident via RTLD_NODELETE because
// libdbus-1 owns process-global message caches and TLS keys).
#include "dbus_linux.h"
#include <dlfcn.h>
#include <pthread.h>
#include <string.h>

static pthread_once_t g_dbus_once = PTHREAD_ONCE_INIT;
static HxDbusApi      g_dbus;
static bool           g_dbus_ok = false;

bool hx_dbus_load_sym(void *lib, const char *name, void *out, size_t sz) {
    _Static_assert(sizeof(void *) == sizeof(void (*)(void)), "POSIX dlsym pointer width");
    if (!lib || !name || !out || sz != sizeof(void *)) return false;
    void *p = dlsym(lib, name);
    if (!p) return false;
    memcpy(out, &p, sizeof(p));
    return true;
}

bool hx_dbus_bind(void *lib, HxDbusApi *db) {
    if (!lib || !db) return false;
    memset(db, 0, sizeof(*db));
    uint32_t (*threads_init)(void) = NULL;
    if (hx_dbus_load_sym(lib, "dbus_threads_init_default", &threads_init, sizeof(threads_init))) {
        (void)threads_init();
    }
#define HX_DB_BIND(f, n) hx_dbus_load_sym(lib, (n), &db->f, sizeof(db->f))
    bool ok =
        HX_DB_BIND(err_init,          "dbus_error_init") &&
        HX_DB_BIND(err_is_set,        "dbus_error_is_set") &&
        HX_DB_BIND(err_free,          "dbus_error_free") &&
        HX_DB_BIND(bus_get_private,   "dbus_bus_get_private") &&
        HX_DB_BIND(bus_unique_name,   "dbus_bus_get_unique_name") &&
        HX_DB_BIND(bus_request_name,  "dbus_bus_request_name") &&
        HX_DB_BIND(bus_add_match,     "dbus_bus_add_match") &&
        HX_DB_BIND(bus_remove_match,  "dbus_bus_remove_match") &&
        HX_DB_BIND(conn_set_exit,     "dbus_connection_set_exit_on_disconnect") &&
        HX_DB_BIND(conn_is_connected, "dbus_connection_get_is_connected") &&
        HX_DB_BIND(conn_send,         "dbus_connection_send") &&
        HX_DB_BIND(conn_send_block,   "dbus_connection_send_with_reply_and_block") &&
        HX_DB_BIND(conn_flush,        "dbus_connection_flush") &&
        HX_DB_BIND(conn_rw,           "dbus_connection_read_write") &&
        HX_DB_BIND(conn_pop,          "dbus_connection_pop_message") &&
        HX_DB_BIND(conn_close,        "dbus_connection_close") &&
        HX_DB_BIND(conn_unref,        "dbus_connection_unref") &&
        HX_DB_BIND(msg_new_call,      "dbus_message_new_method_call") &&
        HX_DB_BIND(msg_new_ret,       "dbus_message_new_method_return") &&
        HX_DB_BIND(msg_new_err,       "dbus_message_new_error") &&
        HX_DB_BIND(msg_new_sig,       "dbus_message_new_signal") &&
        HX_DB_BIND(msg_append_args,   "dbus_message_append_args") &&
        HX_DB_BIND(msg_get_args,      "dbus_message_get_args") &&
        HX_DB_BIND(msg_is_call,       "dbus_message_is_method_call") &&
        HX_DB_BIND(msg_is_signal,     "dbus_message_is_signal") &&
        HX_DB_BIND(msg_get_type,      "dbus_message_get_type") &&
        HX_DB_BIND(msg_get_path,      "dbus_message_get_path") &&
        HX_DB_BIND(msg_unref,         "dbus_message_unref") &&
        HX_DB_BIND(iter_init,         "dbus_message_iter_init") &&
        HX_DB_BIND(iter_arg_type,     "dbus_message_iter_get_arg_type") &&
        HX_DB_BIND(iter_next,         "dbus_message_iter_next") &&
        HX_DB_BIND(iter_recurse,      "dbus_message_iter_recurse") &&
        HX_DB_BIND(iter_get_basic,    "dbus_message_iter_get_basic") &&
        HX_DB_BIND(iter_init_append,  "dbus_message_iter_init_append") &&
        HX_DB_BIND(iter_append_basic, "dbus_message_iter_append_basic") &&
        HX_DB_BIND(iter_open,         "dbus_message_iter_open_container") &&
        HX_DB_BIND(iter_close,        "dbus_message_iter_close_container") &&
        HX_DB_BIND(iter_abandon,      "dbus_message_iter_abandon_container");
#undef HX_DB_BIND
    return ok;
}

static void hx_dbus_init_once(void) {
    void *lib = dlopen("libdbus-1.so.3", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    if (!lib) return;
    if (hx_dbus_bind(lib, &g_dbus)) {
        g_dbus_ok = true;
    } else {
        dlclose(lib);
    }
}

const HxDbusApi *hx_dbus_get(void) {
    (void)pthread_once(&g_dbus_once, hx_dbus_init_once);
    return g_dbus_ok ? &g_dbus : NULL;
}
