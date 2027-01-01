// Shared libdbus-1.so.3 dlopen ABI and lazy process-lifetime loader for
// runtime_linux.c (StatusNotifierItem) and portal_linux.c (RemoteDesktop).
// Zero compile-time dbus/dbus.h requirement and zero hard link dependency.
#ifndef HEX_LINUX_DBUS_H
#define HEX_LINUX_DBUS_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define HX_DBUS_BUS_SESSION     0
#define HX_DBUS_MSG_METHOD_CALL 1

#define HX_DBUS_TYPE_INVALID 0
#define HX_DBUS_TYPE_BOOLEAN ((int)'b')
#define HX_DBUS_TYPE_INT32   ((int)'i')
#define HX_DBUS_TYPE_UINT32  ((int)'u')
#define HX_DBUS_TYPE_STRING  ((int)'s')
#define HX_DBUS_TYPE_OBJPATH ((int)'o')
#define HX_DBUS_TYPE_ARRAY   ((int)'a')
#define HX_DBUS_TYPE_VARIANT ((int)'v')
#define HX_DBUS_TYPE_DICT    ((int)'e')

// Oversized, pointer-aligned mirrors of libdbus-1's DBusError and DBusMessageIter
// (DBusMessageIter is 72 bytes on LP64).
typedef struct {
    const char *name;
    const char *message;
    unsigned    flags;
    void       *pad[5];
} HxDbusErr;

typedef struct {
    void    *d1;
    void    *d2;
    uint32_t d3;
    int      d4[9];
    void    *pad[4];
} HxDbusIter;

typedef struct {
    void        (*err_init)(HxDbusErr *);
    uint32_t    (*err_is_set)(const HxDbusErr *);
    void        (*err_free)(HxDbusErr *);
    void       *(*bus_get_private)(int, HxDbusErr *);
    const char *(*bus_unique_name)(void *);
    int         (*bus_request_name)(void *, const char *, unsigned, HxDbusErr *);
    void        (*bus_add_match)(void *, const char *, HxDbusErr *);
    void        (*bus_remove_match)(void *, const char *, HxDbusErr *);
    void        (*conn_set_exit)(void *, uint32_t);
    uint32_t    (*conn_is_connected)(void *);
    uint32_t    (*conn_send)(void *, void *, uint32_t *);
    void       *(*conn_send_block)(void *, void *, int, HxDbusErr *);
    void        (*conn_flush)(void *);
    uint32_t    (*conn_rw)(void *, int);
    void       *(*conn_pop)(void *);
    void        (*conn_close)(void *);
    void        (*conn_unref)(void *);
    void       *(*msg_new_call)(const char *, const char *, const char *, const char *);
    void       *(*msg_new_ret)(void *);
    void       *(*msg_new_err)(void *, const char *, const char *);
    void       *(*msg_new_sig)(const char *, const char *, const char *);
    uint32_t    (*msg_append_args)(void *, int, ...);
    uint32_t    (*msg_get_args)(void *, HxDbusErr *, int, ...);
    uint32_t    (*msg_is_call)(void *, const char *, const char *);
    uint32_t    (*msg_is_signal)(void *, const char *, const char *);
    int         (*msg_get_type)(void *);
    const char *(*msg_get_path)(void *);
    void        (*msg_unref)(void *);
    uint32_t    (*iter_init)(void *, HxDbusIter *);
    int         (*iter_arg_type)(HxDbusIter *);
    uint32_t    (*iter_next)(HxDbusIter *);
    void        (*iter_recurse)(HxDbusIter *, HxDbusIter *);
    void        (*iter_get_basic)(HxDbusIter *, void *);
    void        (*iter_init_append)(void *, HxDbusIter *);
    uint32_t    (*iter_append_basic)(HxDbusIter *, int, const void *);
    uint32_t    (*iter_open)(HxDbusIter *, int, const char *, HxDbusIter *);
    uint32_t    (*iter_close)(HxDbusIter *, HxDbusIter *);
    void        (*iter_abandon)(HxDbusIter *, HxDbusIter *);
} HxDbusApi;

bool             hx_dbus_load_sym(void *lib, const char *name, void *out, size_t sz);
bool             hx_dbus_bind(void *lib, HxDbusApi *db);
// Lazily opens libdbus-1.so.3 with RTLD_NODELETE, initializes threading once via
// pthread_once, and returns a process-lifetime symbol table (or NULL if unavailable).
const HxDbusApi *hx_dbus_get(void);

#endif
