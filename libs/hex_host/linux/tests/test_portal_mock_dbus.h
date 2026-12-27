// Included exclusively by test_portal_linux.c.
// End-to-end mock org.freedesktop.portal.RemoteDesktop server over a caller-supplied
// private `dbus-daemon --session` (enabled when BLOOD_HEX_TEST_PORTAL_DBUS=1).
#ifndef HEX_TEST_PORTAL_MOCK_DBUS_H
#define HEX_TEST_PORTAL_MOCK_DBUS_H

typedef struct {
    bool     is_keycode;
    int32_t  key;
    uint32_t state;
} MockKey;

typedef struct {
    pthread_mutex_t mu;
    atomic_bool     stop;
    atomic_bool     ready;
    atomic_bool     emit_closed;
    uint32_t        avail_devices;
    uint32_t        version;
    uint32_t        start_code;
    uint32_t        start_devices;
    bool            start_fail_if_token;
    int             start_delay_ms;
    bool            alt_create_req_path;
    bool            sess_handle_as_objpath;
    char            next_restore_token[128];
    int             fail_notify_index; // -1 = never

    // Recorded observations.
    int             prop_avail_calls;
    int             create_calls;
    int             select_calls;
    int             start_calls;
    int             close_calls;
    bool            last_saw_persist;
    uint32_t        last_persist_mode;
    bool            last_saw_restore;
    char            last_restore[128];
    char            first_restore[128];
    char            active_sess[256];
    MockKey         keys[32];
    int             nkeys;
} MockPortal;

typedef struct {
    HxPortalDbus db;
    int         (*req_name)(void *, const char *, unsigned, HxPortalDbusErr *);
    uint32_t    (*msg_is_call)(void *, const char *, const char *);
    const char *(*msg_get_sender)(void *);
    void       *(*msg_new_ret)(void *);
    void       *(*msg_new_err)(void *, const char *, const char *);
    void       *(*msg_new_sig)(const char *, const char *, const char *);
    uint32_t    (*conn_send)(void *, void *, uint32_t *);
} MockDbus;

static void mock_sleep_ms(int ms) {
    struct timespec ts = { ms / 1000, (long)(ms % 1000) * 1000000L };
    while (nanosleep(&ts, &ts) != 0) {}
}

static void mock_read_opts(const HxPortalDbus *db, HxPortalDbusIter *arr_it,
                           char *htok, size_t hcap, bool *saw_persist, uint32_t *persist,
                           bool *saw_restore, char *restore, size_t rcap, uint32_t *types) {
    htok[0] = '\0';
    if (saw_persist) *saw_persist = false;
    if (saw_restore) *saw_restore = false;
    if (restore && rcap > 0) restore[0] = '\0';
    if (types) *types = 0;
    HxPortalDbusIter arr;
    db->iter_recurse(arr_it, &arr);
    while (db->iter_arg_type(&arr) == HX_DBUS_TYPE_DICT) {
        HxPortalDbusIter e, v;
        db->iter_recurse(&arr, &e);
        const char *k = NULL;
        db->iter_get_basic(&e, &k);
        assert(db->iter_next(&e) && db->iter_arg_type(&e) == HX_DBUS_TYPE_VARIANT);
        db->iter_recurse(&e, &v);
        if (strcmp(k, "handle_token") == 0) {
            const char *s = NULL;
            db->iter_get_basic(&v, &s);
            hx_strlcpy(htok, s, hcap);
        } else if (strcmp(k, "persist_mode") == 0 && saw_persist) {
            *saw_persist = true;
            db->iter_get_basic(&v, persist);
        } else if (strcmp(k, "restore_token") == 0 && saw_restore) {
            const char *s = NULL;
            db->iter_get_basic(&v, &s);
            *saw_restore = true;
            hx_strlcpy(restore, s, rcap);
        } else if (strcmp(k, "types") == 0 && types) {
            db->iter_get_basic(&v, types);
        }
        (void)db->iter_next(&arr);
    }
}

static void mock_reply_objpath(const MockDbus *m, void *conn, void *call, const char *path) {
    void *ret = m->msg_new_ret(call);
    assert(ret != NULL);
    HxPortalDbusIter it;
    m->db.iter_init_append(ret, &it);
    assert(m->db.iter_append_basic(&it, HX_DBUS_TYPE_OBJPATH, &path));
    assert(m->conn_send(conn, ret, NULL));
    m->db.msg_unref(ret);
    m->db.conn_flush(conn);
}

static void mock_send_response(const MockDbus *m, void *conn, const char *req_path,
                               uint32_t code, const char *sess, bool sess_as_obj,
                               bool has_devs, uint32_t devs, const char *rtok) {
    void *sig = m->msg_new_sig(req_path, HX_PORTAL_REQ_IFACE, "Response");
    assert(sig != NULL);
    HxPortalDbusIter root, dict;
    m->db.iter_init_append(sig, &root);
    assert(m->db.iter_append_basic(&root, HX_DBUS_TYPE_UINT32, &code));
    assert(m->db.iter_open(&root, HX_DBUS_TYPE_ARRAY, "{sv}", &dict));
    if (sess) {
        if (sess_as_obj) {
            assert(hx_portal_dict_put_basic(&m->db, &dict, "session_handle", "o",
                                            HX_DBUS_TYPE_OBJPATH, &sess));
        } else {
            assert(hx_portal_dict_put_str(&m->db, &dict, "session_handle", sess));
        }
    }
    if (has_devs) assert(hx_portal_dict_put_u32(&m->db, &dict, "devices", devs));
    if (rtok && rtok[0]) assert(hx_portal_dict_put_str(&m->db, &dict, "restore_token", rtok));
    assert(m->db.iter_close(&root, &dict));
    assert(m->conn_send(conn, sig, NULL));
    m->db.msg_unref(sig);
    m->db.conn_flush(conn);
}

static void mock_handle_msg(MockPortal *mp, const MockDbus *m, void *conn, void *msg, int *seq) {
    const HxPortalDbus *db = &m->db;
    if (m->msg_is_call(msg, HX_PORTAL_PROPS_IFACE, "Get")) {
        HxPortalDbusIter it;
        const char *iface = NULL, *prop = NULL;
        assert(db->iter_init(msg, &it));
        db->iter_get_basic(&it, &iface);
        assert(db->iter_next(&it));
        db->iter_get_basic(&it, &prop);
        assert(strcmp(iface, HX_PORTAL_RD_IFACE) == 0);
        pthread_mutex_lock(&mp->mu);
        uint32_t val = 0;
        if (strcmp(prop, "AvailableDeviceTypes") == 0) {
            val = mp->avail_devices;
            mp->prop_avail_calls++;
        } else if (strcmp(prop, "version") == 0) {
            val = mp->version;
        }
        pthread_mutex_unlock(&mp->mu);
        void *ret = m->msg_new_ret(msg);
        HxPortalDbusIter r, v;
        db->iter_init_append(ret, &r);
        assert(db->iter_open(&r, HX_DBUS_TYPE_VARIANT, "u", &v));
        assert(db->iter_append_basic(&v, HX_DBUS_TYPE_UINT32, &val));
        assert(db->iter_close(&r, &v));
        assert(m->conn_send(conn, ret, NULL));
        db->msg_unref(ret);
        db->conn_flush(conn);
        return;
    }

    char sender[HX_PORTAL_SENDER_CAP], htok[64], req_path[HX_PORTAL_OBJPATH_CAP];
    if (m->msg_is_call(msg, HX_PORTAL_RD_IFACE, "CreateSession")) {
        HxPortalDbusIter it;
        assert(db->iter_init(msg, &it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_ARRAY);
        mock_read_opts(db, &it, htok, sizeof(htok), NULL, NULL, NULL, NULL, 0, NULL);
        assert(hx_portal_sanitize_sender(m->msg_get_sender(msg), sender, sizeof(sender)));
        pthread_mutex_lock(&mp->mu);
        mp->create_calls++;
        bool alt = mp->alt_create_req_path;
        bool as_obj = mp->sess_handle_as_objpath;
        snprintf(mp->active_sess, sizeof(mp->active_sess),
                 "/org/freedesktop/portal/desktop/session/%s/s%d", sender, ++(*seq));
        char sess[256];
        hx_strlcpy(sess, mp->active_sess, sizeof(sess));
        pthread_mutex_unlock(&mp->mu);
        if (alt) {
            snprintf(req_path, sizeof(req_path),
                     "/org/freedesktop/portal/desktop/request/alt_%d", *seq);
        } else {
            assert(hx_portal_request_path(sender, htok, req_path, sizeof(req_path)));
        }
        mock_reply_objpath(m, conn, msg, req_path);
        if (alt) mock_sleep_ms(30);
        mock_send_response(m, conn, req_path, 0, sess, as_obj, false, 0, NULL);
    } else if (m->msg_is_call(msg, HX_PORTAL_RD_IFACE, "SelectDevices")) {
        HxPortalDbusIter it;
        assert(db->iter_init(msg, &it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_OBJPATH);
        assert(db->iter_next(&it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_ARRAY);
        bool sp = false, sr = false;
        uint32_t pm = 0, types = 0;
        char rtok[128] = { 0 };
        mock_read_opts(db, &it, htok, sizeof(htok), &sp, &pm, &sr, rtok, sizeof(rtok), &types);
        assert(types == HX_PORTAL_DEV_KEYBOARD);
        pthread_mutex_lock(&mp->mu);
        if (mp->select_calls == 0 && sr) hx_strlcpy(mp->first_restore, rtok, sizeof(mp->first_restore));
        mp->select_calls++;
        mp->last_saw_persist = sp;
        mp->last_persist_mode = pm;
        mp->last_saw_restore = sr;
        hx_strlcpy(mp->last_restore, rtok, sizeof(mp->last_restore));
        pthread_mutex_unlock(&mp->mu);
        assert(hx_portal_sanitize_sender(m->msg_get_sender(msg), sender, sizeof(sender)));
        assert(hx_portal_request_path(sender, htok, req_path, sizeof(req_path)));
        mock_reply_objpath(m, conn, msg, req_path);
        mock_send_response(m, conn, req_path, 0, NULL, false, false, 0, NULL);
    } else if (m->msg_is_call(msg, HX_PORTAL_RD_IFACE, "Start")) {
        HxPortalDbusIter it;
        assert(db->iter_init(msg, &it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_OBJPATH);
        assert(db->iter_next(&it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_STRING);
        assert(db->iter_next(&it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_ARRAY);
        mock_read_opts(db, &it, htok, sizeof(htok), NULL, NULL, NULL, NULL, 0, NULL);
        assert(hx_portal_sanitize_sender(m->msg_get_sender(msg), sender, sizeof(sender)));
        assert(hx_portal_request_path(sender, htok, req_path, sizeof(req_path)));
        mock_reply_objpath(m, conn, msg, req_path);
        pthread_mutex_lock(&mp->mu);
        mp->start_calls++;
        int delay = mp->start_delay_ms;
        uint32_t code = (mp->start_fail_if_token && mp->last_saw_restore) ? 2u : mp->start_code;
        uint32_t devs = mp->start_devices;
        char rtok[128];
        hx_strlcpy(rtok, mp->next_restore_token, sizeof(rtok));
        pthread_mutex_unlock(&mp->mu);
        if (delay > 0) mock_sleep_ms(delay);
        mock_send_response(m, conn, req_path, code, NULL, false, code == 0, devs,
                           code == 0 ? rtok : NULL);
    } else if (m->msg_is_call(msg, HX_PORTAL_RD_IFACE, "NotifyKeyboardKeycode") ||
               m->msg_is_call(msg, HX_PORTAL_RD_IFACE, "NotifyKeyboardKeysym")) {
        bool is_kc = m->msg_is_call(msg, HX_PORTAL_RD_IFACE, "NotifyKeyboardKeycode") != 0;
        HxPortalDbusIter it;
        int32_t key = 0;
        uint32_t state = 0;
        assert(db->iter_init(msg, &it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_OBJPATH);
        assert(db->iter_next(&it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_ARRAY);
        assert(db->iter_next(&it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_INT32);
        db->iter_get_basic(&it, &key);
        assert(db->iter_next(&it) && db->iter_arg_type(&it) == HX_DBUS_TYPE_UINT32);
        db->iter_get_basic(&it, &state);
        pthread_mutex_lock(&mp->mu);
        int idx = mp->nkeys++;
        assert(idx < 32);
        mp->keys[idx] = (MockKey){ is_kc, key, state };
        bool fail = (mp->fail_notify_index == idx);
        pthread_mutex_unlock(&mp->mu);
        void *ret = fail ? m->msg_new_err(msg, "org.freedesktop.DBus.Error.Failed", "boom")
                         : m->msg_new_ret(msg);
        assert(m->conn_send(conn, ret, NULL));
        db->msg_unref(ret);
        db->conn_flush(conn);
    } else if (m->msg_is_call(msg, HX_PORTAL_SESS_IFACE, "Close")) {
        pthread_mutex_lock(&mp->mu);
        mp->close_calls++;
        pthread_mutex_unlock(&mp->mu);
        void *ret = m->msg_new_ret(msg);
        assert(m->conn_send(conn, ret, NULL));
        db->msg_unref(ret);
        db->conn_flush(conn);
    }
}

static void *mock_portal_thread(void *arg) {
    MockPortal *mp = (MockPortal *)arg;
    void *lib = dlopen("libdbus-1.so.3", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    assert(lib != NULL);
    MockDbus m;
    assert(hx_portal_dbus_bind(lib, &m.db));
    assert(hx_portal_load_sym(lib, "dbus_bus_request_name", &m.req_name, sizeof(m.req_name)));
    assert(hx_portal_load_sym(lib, "dbus_message_is_method_call", &m.msg_is_call, sizeof(m.msg_is_call)));
    assert(hx_portal_load_sym(lib, "dbus_message_get_sender", &m.msg_get_sender, sizeof(m.msg_get_sender)));
    assert(hx_portal_load_sym(lib, "dbus_message_new_method_return", &m.msg_new_ret, sizeof(m.msg_new_ret)));
    assert(hx_portal_load_sym(lib, "dbus_message_new_error", &m.msg_new_err, sizeof(m.msg_new_err)));
    assert(hx_portal_load_sym(lib, "dbus_message_new_signal", &m.msg_new_sig, sizeof(m.msg_new_sig)));
    assert(hx_portal_load_sym(lib, "dbus_connection_send", &m.conn_send, sizeof(m.conn_send)));

    HxPortalDbusErr err;
    m.db.err_init(&err);
    void *conn = m.db.bus_get_private(HX_DBUS_BUS_SESSION, &err);
    assert(conn && !m.db.err_is_set(&err));
    m.db.conn_set_exit(conn, 0u);
    assert(m.req_name(conn, HX_PORTAL_BUS_NAME, 0u, &err) == 1);
    m.db.err_free(&err);
    atomic_store(&mp->ready, true);

    int seq = 0;
    while (!atomic_load(&mp->stop)) {
        if (atomic_exchange(&mp->emit_closed, false)) {
            pthread_mutex_lock(&mp->mu);
            char sess[256];
            hx_strlcpy(sess, mp->active_sess, sizeof(sess));
            pthread_mutex_unlock(&mp->mu);
            void *sig = m.msg_new_sig(sess, HX_PORTAL_SESS_IFACE, "Closed");
            assert(m.conn_send(conn, sig, NULL));
            m.db.msg_unref(sig);
            m.db.conn_flush(conn);
        }
        if (!m.db.conn_rw(conn, 10)) break;
        void *msg;
        while ((msg = m.db.conn_pop(conn)) != NULL) {
            mock_handle_msg(mp, &m, conn, msg, &seq);
            m.db.msg_unref(msg);
        }
    }
    m.db.conn_close(conn);
    m.db.conn_unref(conn);
    dlclose(lib);
    return NULL;
}

static void mock_reset_cfg(MockPortal *mp) {
    pthread_mutex_lock(&mp->mu);
    mp->avail_devices = 3u;
    mp->version = 2u;
    mp->start_code = 0u;
    mp->start_devices = 1u;
    mp->start_fail_if_token = false;
    mp->start_delay_ms = 0;
    mp->alt_create_req_path = false;
    mp->sess_handle_as_objpath = false;
    mp->next_restore_token[0] = '\0';
    mp->fail_notify_index = -1;
    mp->prop_avail_calls = mp->create_calls = mp->select_calls = 0;
    mp->start_calls = mp->close_calls = mp->nkeys = 0;
    mp->last_saw_persist = mp->last_saw_restore = false;
    mp->last_persist_mode = 0;
    mp->last_restore[0] = mp->first_restore[0] = '\0';
    pthread_mutex_unlock(&mp->mu);
}

static void test_portal_mock_live_dbus(void) {
    assert(getenv("DBUS_SESSION_BUS_ADDRESS") != NULL);
    char home[] = "/tmp/bh-portal-dbus-XXXXXX";
    assert(mkdtemp(home) != NULL);
    char tok_path[PATH_MAX], tok[HX_PORTAL_TOKEN_MAX + 1u];
    snprintf(tok_path, sizeof(tok_path), "%s/remote-desktop-token", home);

    assert(setenv("BLOOD_HEX_HOME", home, 1) == 0);
    assert(setenv("WAYLAND_DISPLAY", "wayland-mock-0", 1) == 0);
    assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
    assert(setenv("XDG_CURRENT_DESKTOP", "GNOME", 1) == 0);
    assert(unsetenv("KDE_FULL_SESSION") == 0);

    MockPortal mp;
    memset(&mp, 0, sizeof(mp));
    pthread_mutex_init(&mp.mu, NULL);
    mock_reset_cfg(&mp);

    pthread_t th;
    assert(pthread_create(&th, NULL, mock_portal_thread, &mp) == 0);
    for (int i = 0; i < 200 && !atomic_load(&mp.ready); i++) mock_sleep_ms(5);
    assert(atomic_load(&mp.ready));

    // 1. Pointer-only backend (AvailableDeviceTypes = 2) -> unavailable.
    mp.avail_devices = 2u;
    assert(hex_mac_linux_portal_paste_available() == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    assert(mp.prop_avail_calls == 1 && mp.create_calls == 0);
    hx_portal_test_shutdown();

    // 2. GNOME v2: probe cache + slow first-time Start cancels stale chord & saves token.
    mock_reset_cfg(&mp);
    mp.start_delay_ms = 850;
    hx_strlcpy(mp.next_restore_token, "tok-first-123", sizeof(mp.next_restore_token));
    assert(hex_mac_linux_portal_paste_available() == 1);
    assert(hex_mac_linux_portal_paste_available() == 1);
    assert(mp.prop_avail_calls == 1);

    uint64_t t0 = test_mono_ms();
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    uint64_t dt = test_mono_ms() - t0;
    assert(dt >= 550uLL && dt < 800uLL);
    for (int i = 0; i < 100 && !hx_portal_token_load(tok_path, tok, sizeof(tok)); i++) {
        mock_sleep_ms(20);
    }
    assert(strcmp(tok, "tok-first-123") == 0);
    mock_sleep_ms(50);
    assert(mp.nkeys == 0); // No stale Ctrl+V injected after caller timeout!

    // Reuse open session for Ctrl+Shift+V (GNOME -> NotifyKeyboardKeysym).
    mp.start_delay_ms = 0;
    assert(hex_mac_linux_portal_chord(1, 1, 47, 0x0076) == 1);
    assert(mp.create_calls == 1 && mp.nkeys == 6);
    const int32_t want_ks[6] = { 0xffe3, 0xffe1, 0x0076, 0x0076, 0xffe1, 0xffe3 };
    const uint32_t want_st[6] = { 1, 1, 1, 0, 0, 0 };
    for (int i = 0; i < 6; i++) {
        assert(!mp.keys[i].is_keycode && mp.keys[i].key == want_ks[i] && mp.keys[i].state == want_st[i]);
    }

    // Session::Closed triggers clean reopen with saved restore_token & rotates token.
    pthread_mutex_lock(&mp.mu);
    mp.nkeys = 0;
    hx_strlcpy(mp.next_restore_token, "tok-second-456", sizeof(mp.next_restore_token));
    pthread_mutex_unlock(&mp.mu);
    atomic_store(&mp.emit_closed, true);
    mock_sleep_ms(40);
    assert(hex_mac_linux_portal_chord(0, 0, 28, 0xff0d) == 1);
    assert(mp.create_calls == 2 && mp.last_saw_persist && mp.last_persist_mode == 2u);
    assert(mp.last_saw_restore && strcmp(mp.last_restore, "tok-first-123") == 0);
    assert(mp.nkeys == 2 && mp.keys[0].key == 0xff0d && mp.keys[1].state == 0);
    assert(hx_portal_token_load(tok_path, tok, sizeof(tok)) && strcmp(tok, "tok-second-456") == 0);

    // NotifyKeyboard failure on V press releases V, Shift, Ctrl in reverse and closes session.
    pthread_mutex_lock(&mp.mu);
    mp.nkeys = 0;
    mp.fail_notify_index = 2;
    int closes_before = mp.close_calls;
    pthread_mutex_unlock(&mp.mu);
    assert(hex_mac_linux_portal_chord(1, 1, 47, 0x0076) == HX_PORTAL_CHORD_NOT_SENT);
    assert(mp.nkeys == 6 && mp.close_calls == closes_before + 1);
    for (int i = 0; i < 6; i++) {
        assert(mp.keys[i].key == want_ks[i] && mp.keys[i].state == want_st[i]);
    }

    // NotifyKeyboard failure after V press was accepted returns ambiguous (2) and closes session.
    pthread_mutex_lock(&mp.mu);
    mp.nkeys = 0;
    mp.fail_notify_index = 4;
    closes_before = mp.close_calls;
    pthread_mutex_unlock(&mp.mu);
    assert(hex_mac_linux_portal_chord(1, 1, 47, 0x0076) == HX_PORTAL_CHORD_AMBIGUOUS);
    assert(mp.nkeys == 7 && mp.close_calls == closes_before + 1);
    hx_portal_test_shutdown();

    // 3. KDE v2: differing request_handle + object-path session_handle + NotifyKeyboardKeycode.
    assert(setenv("XDG_CURRENT_DESKTOP", "KDE", 1) == 0);
    mock_reset_cfg(&mp);
    mp.alt_create_req_path = true;
    mp.sess_handle_as_objpath = true;
    hx_strlcpy(mp.next_restore_token, "tok-kde-1", sizeof(mp.next_restore_token));
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 1);
    assert(mp.nkeys == 4 && mp.keys[0].is_keycode && mp.keys[0].key == 29 &&
           mp.keys[1].key == 47 && mp.keys[2].key == 47 && mp.keys[3].key == 29);
    hx_portal_test_shutdown();

    // 4. Stale restore_token (Start code 2) clears token and retries once without it.
    mock_reset_cfg(&mp);
    mp.start_fail_if_token = true;
    hx_strlcpy(mp.next_restore_token, "tok-fresh-789", sizeof(mp.next_restore_token));
    assert(hex_mac_linux_portal_chord(1, 0, 44, 0x007a) == 1);
    assert(mp.start_calls == 2 && strcmp(mp.first_restore, "tok-kde-1") == 0);
    assert(!mp.last_saw_restore);
    assert(hx_portal_token_load(tok_path, tok, sizeof(tok)) && strcmp(tok, "tok-fresh-789") == 0);
    hx_portal_test_shutdown();

    // 5. User cancel (code 1): no retry, clears token, 60 s cooldown blocks probe & chord.
    mock_reset_cfg(&mp);
    mp.start_code = 1u;
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    assert(mp.start_calls == 1 && mp.close_calls == 1);
    assert(!hx_portal_token_load(tok_path, tok, sizeof(tok)));
    assert(hex_mac_linux_portal_paste_available() == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    assert(mp.create_calls == 1);
    hx_portal_test_shutdown();

    // 6. Portal v1 omits persist_mode and restore_token even when a token file exists.
    assert(hx_portal_token_save(tok_path, "tok-ignored-v1"));
    mock_reset_cfg(&mp);
    mp.version = 1u;
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 1);
    assert(!mp.last_saw_persist && !mp.last_saw_restore);
    hx_portal_test_shutdown();

    // 7. Start succeeds with devices=2 (no keyboard): denied + cooldown + session closed.
    mock_reset_cfg(&mp);
    mp.start_devices = 2u;
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    assert(mp.close_calls == 1 && hex_mac_linux_portal_paste_available() == 0);
    hx_portal_test_shutdown();

    atomic_store(&mp.stop, true);
    assert(pthread_join(th, NULL) == 0);
    pthread_mutex_destroy(&mp.mu);
    (void)unlink(tok_path);
    assert(rmdir(home) == 0);
    printf("ok: live dbus-daemon mock RemoteDesktop portal suite passed (7 scenarios)\n");
}

#endif
