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

void hx_sni_effective_title(uint64_t h, char *out, size_t cap);

static void test_sni_title_and_icon_setters(void) {
    char buf[192];
    hx_sni_effective_title(0, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex") == 0);
    assert(hex_mac_status_set_title(0, (const uint8_t *)"hi", 2) == 0u);
    assert(hex_mac_status_set_icon(0, (const uint8_t *)"ruby", 4) == 0u);

    // Avoid spawning a live D-Bus thread during the offline unit check.
    const char *raw_addr = getenv("DBUS_SESSION_BUS_ADDRESS");
    char *saved_addr = raw_addr ? strdup(raw_addr) : NULL;
    assert(unsetenv("DBUS_SESSION_BUS_ADDRESS") == 0);

    uint64_t tray = hex_mac_status_open();
    assert(tray != 0);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex") == 0);

    // Mode change alone updates the base title.
    assert(hex_mac_status_set_mode(tray, 4u) == 1u);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex (Recording)") == 0);

    // Non-empty suffix is trimmed and appended, matching status_win.c.
    assert(hex_mac_status_set_title(tray, (const uint8_t *)" 01:23\t ", 8) == 1u);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex (Recording) - 01:23") == 0);

    // Invalid inputs are rejected and leave the prior title intact.
    assert(hex_mac_status_set_title(tray, NULL, 3) == 0u);
    assert(hex_mac_status_set_title(tray, (const uint8_t *)"a\0b", 3) == 0u);
    uint8_t too_long[128];
    memset(too_long, 'x', sizeof(too_long));
    assert(hex_mac_status_set_title(tray, too_long, sizeof(too_long)) == 0u);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex (Recording) - 01:23") == 0);

    // Whitespace-only, empty, and (NULL, 0) fall back to the mode title.
    assert(hex_mac_status_set_title(tray, (const uint8_t *)"  \t ", 4) == 1u);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex (Recording)") == 0);
    assert(hex_mac_status_set_title(tray, (const uint8_t *)"02:00", 5) == 1u);
    assert(hex_mac_status_set_title(tray, NULL, 0) == 1u);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex (Recording)") == 0);
    assert(hex_mac_status_set_mode(tray, 0u) == 1u);
    assert(hex_mac_status_set_title(tray, (const uint8_t *)"", 0) == 1u);
    hx_sni_effective_title(tray, buf, sizeof(buf));
    assert(strcmp(buf, "Blood Hex") == 0);

    // set_icon validates app-icon slugs without overriding mode-driven SNI IconName.
    assert(hex_mac_status_set_icon(tray, (const uint8_t *)"ruby", 4) == 1u);
    assert(hex_mac_status_set_icon(tray, NULL, 4) == 0u);
    assert(hex_mac_status_set_icon(tray, (const uint8_t *)"", 0) == 0u);
    assert(hex_mac_status_set_icon(tray, (const uint8_t *)"ru\0by", 5) == 0u);
    assert(hex_mac_status_set_icon(tray, too_long, 64) == 0u);

    assert(hex_mac_status_close(tray) == 1u);
    if (saved_addr) { assert(setenv("DBUS_SESSION_BUS_ADDRESS", saved_addr, 1) == 0); free(saved_addr); }
}

static void test_sni_live_title_and_icon(void *obs, const char *dest, uint64_t tray,
                                         uint32_t (*conn_rw)(void *, int),
                                         void *(*conn_pop)(void *),
                                         uint32_t (*is_sig)(void *, const char *, const char *),
                                         void (*msg_unref)(void *),
                                         int *new_icon, int *new_title) {
    char buf[4096];
    int want_icon = *new_icon;
    int want_title = *new_title + 1;

    // App-icon slug must not replace the freedesktop tray IconName or emit NewIcon.
    assert(hex_mac_status_set_icon(tray, (const uint8_t *)"ruby", 4) == 1u);
    assert(hex_mac_status_set_title(tray, (const uint8_t *)" 01:23", 6) == 1u);
    for (int i = 0; i < 40 && *new_title < want_title; i++) {
        assert(conn_rw(obs, 50));
        void *m;
        while ((m = conn_pop(obs)) != NULL) {
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewIcon")) (*new_icon)++;
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewTitle")) (*new_title)++;
            msg_unref(m);
        }
    }
    assert(*new_icon == want_icon && *new_title == want_title);
    assert(sni_dbus_call(dest, "org.freedesktop.DBus.Properties.Get",
                         "string:org.kde.StatusNotifierItem", "string:Title", buf, sizeof(buf)));
    assert(strstr(buf, "Blood Hex - 01:23") != NULL);
    assert(sni_dbus_call(dest, "org.freedesktop.DBus.Properties.Get",
                         "string:org.kde.StatusNotifierItem", "string:IconName", buf, sizeof(buf)));
    assert(strstr(buf, "audio-input-microphone") != NULL);

    // Clearing title restores the mode default and emits NewTitle again.
    want_title++;
    assert(hex_mac_status_set_title(tray, (const uint8_t *)"", 0) == 1u);
    for (int i = 0; i < 40 && *new_title < want_title; i++) {
        assert(conn_rw(obs, 50));
        void *m;
        while ((m = conn_pop(obs)) != NULL) {
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewIcon")) (*new_icon)++;
            if (is_sig(m, "org.kde.StatusNotifierItem", "NewTitle")) (*new_title)++;
            msg_unref(m);
        }
    }
    assert(*new_icon == want_icon && *new_title == want_title);
    assert(sni_dbus_call(dest, "org.freedesktop.DBus.Properties.Get",
                         "string:org.kde.StatusNotifierItem", "string:Title", buf, sizeof(buf)));
    assert(strstr(buf, "Blood Hex") != NULL && strstr(buf, "01:23") == NULL);
}
