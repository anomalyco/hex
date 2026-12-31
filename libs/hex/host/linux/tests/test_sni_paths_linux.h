// D-Bus object-path checks for the Linux StatusNotifierItem tray (#4916).
// Included from test_linux_host.c to keep test_linux_host.c under the 800-line budget.

static bool sni_dbus_call_path(const char *dest, const char *path, const char *method,
                               const char *a1, const char *a2, char *out, size_t cap) {
    char dest_arg[128];
    snprintf(dest_arg, sizeof(dest_arg), "--dest=%s", dest);
    char *argv[10] = {
        "dbus-send", "--session", "--print-reply", dest_arg,
        (char *)path, (char *)method, (char *)a1, (char *)a2, NULL, NULL
    };
    ssize_t n = hx_spawn_capture(argv, out, cap, 2000);
    return n > 0;
}

static bool sni_dbus_call(const char *dest, const char *method, const char *a1, const char *a2,
                          char *out, size_t cap) {
    return sni_dbus_call_path(dest, "/StatusNotifierItem", method, a1, a2, out, cap);
}

static void sni_assert_unknown_object(void *lib, void *obs, const char *dest,
                                      const char *path, const char *iface, const char *member,
                                      const char *s1, const char *s2) {
    typedef struct { const char *name; const char *message; unsigned flags; void *pad[5]; } DbErr;
    void (*err_init)(DbErr *) = dlsym(lib, "dbus_error_init");
    uint32_t (*err_is_set)(const DbErr *) = dlsym(lib, "dbus_error_is_set");
    void (*err_free)(DbErr *) = dlsym(lib, "dbus_error_free");
    void *(*msg_call)(const char *, const char *, const char *, const char *) =
        dlsym(lib, "dbus_message_new_method_call");
    uint32_t (*msg_append)(void *, int, ...) = dlsym(lib, "dbus_message_append_args");
    void *(*send_block)(void *, void *, int, DbErr *) =
        dlsym(lib, "dbus_connection_send_with_reply_and_block");
    void (*msg_unref)(void *) = dlsym(lib, "dbus_message_unref");
    assert(err_init && err_is_set && err_free && msg_call && msg_append && send_block && msg_unref);

    void *call = msg_call(dest, path, iface, member);
    assert(call != NULL);
    if (s1 && s2) assert(msg_append(call, 's', &s1, 's', &s2, 0));
    else if (s1) assert(msg_append(call, 's', &s1, 0));
    DbErr err;
    err_init(&err);
    void *reply = send_block(obs, call, 2000, &err);
    msg_unref(call);
    assert(reply == NULL);
    assert(err_is_set(&err) && err.name != NULL);
    assert(strcmp(err.name, "org.freedesktop.DBus.Error.UnknownObject") == 0);
    err_free(&err);
}

static void test_sni_object_paths(void *lib, void *obs, const char *dest, uint64_t tray) {
    char buf[4096];
    // Root path still advertises only the StatusNotifierItem child node.
    assert(sni_dbus_call_path(dest, "/", "org.freedesktop.DBus.Introspectable.Introspect",
                              NULL, NULL, buf, sizeof(buf)));
    assert(strstr(buf, "StatusNotifierItem") != NULL && strstr(buf, "NewIcon") == NULL);

    // Non-item paths (including Ayatana's probe path used by Noctalia) must return UnknownObject.
    const char *bad_paths[] = { "/org/ayatana/NotificationItem", "/any/other/path", "/" };
    for (size_t i = 0; i < sizeof(bad_paths) / sizeof(bad_paths[0]); i++) {
        const char *p = bad_paths[i];
        sni_assert_unknown_object(lib, obs, dest, p, "org.freedesktop.DBus.Properties", "Get",
                                  "org.kde.StatusNotifierItem", "Id");
        sni_assert_unknown_object(lib, obs, dest, p, "org.freedesktop.DBus.Properties", "GetAll",
                                  "org.kde.StatusNotifierItem", NULL);
        sni_assert_unknown_object(lib, obs, dest, p, "org.kde.StatusNotifierItem", "Activate", NULL, NULL);
        sni_assert_unknown_object(lib, obs, dest, p, "org.kde.StatusNotifierItem", "SecondaryActivate", NULL, NULL);
        sni_assert_unknown_object(lib, obs, dest, p, "org.kde.StatusNotifierItem", "ContextMenu", NULL, NULL);
        sni_assert_unknown_object(lib, obs, dest, p, "org.kde.StatusNotifierItem", "Scroll", NULL, NULL);
        if (strcmp(p, "/") != 0) {
            sni_assert_unknown_object(lib, obs, dest, p, "org.freedesktop.DBus.Introspectable", "Introspect", NULL, NULL);
        }
    }
    // Rejected Activate/SecondaryActivate calls must not enqueue tray actions.
    assert(hex_mac_status_poll(tray) == 0u);
    // Peer.Ping remains valid on any path per the D-Bus specification.
    assert(sni_dbus_call_path(dest, "/", "org.freedesktop.DBus.Peer.Ping", NULL, NULL, buf, sizeof(buf)));
}