// Standalone C11 unit tests for the Linux Wayland XDG RemoteDesktop portal bridge
// (run with ASan + UBSan + LSan; no display or audio required).
// Set BLOOD_HEX_TEST_PORTAL_DBUS=1 under a private `dbus-daemon --session` to run
// the end-to-end mock-portal protocol suite as well.
#include "linux_util.h"
#include "portal_linux.h"
#include <assert.h>
#include <dirent.h>
#include <fcntl.h>
#include <limits.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static uint64_t test_mono_ms(void) {
    struct timespec ts = { 0, 0 };
    (void)clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000uLL + (uint64_t)ts.tv_nsec / 1000000uLL;
}

static char *save_env(const char *name) {
    const char *v = getenv(name);
    return v ? strdup(v) : NULL;
}

static void restore_env(const char *name, char *saved) {
    if (saved) {
        assert(setenv(name, saved, 1) == 0);
        free(saved);
    } else {
        assert(unsetenv(name) == 0);
    }
}

static void write_raw_file(const char *path, const void *data, size_t len, mode_t mode) {
    int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW, mode);
    assert(fd >= 0);
    assert(fchmod(fd, mode) == 0);
    if (len > 0) assert(write(fd, data, len) == (ssize_t)len);
    assert(close(fd) == 0);
}

static void test_sender_and_paths(void) {
    char buf[128];
    assert(hx_portal_sanitize_sender(":1.42", buf, sizeof(buf)));
    assert(strcmp(buf, "1_42") == 0);
    assert(hx_portal_sanitize_sender(":1.2.309", buf, sizeof(buf)));
    assert(strcmp(buf, "1_2_309") == 0);
    assert(hx_portal_sanitize_sender(":1.42", buf, 5));
    assert(strcmp(buf, "1_42") == 0);
    // Overflow and invalid unique names.
    assert(!hx_portal_sanitize_sender(":1.42", buf, 4));
    assert(!hx_portal_sanitize_sender(":1.42", buf, 0));
    assert(!hx_portal_sanitize_sender(":1.42", NULL, 16));
    assert(!hx_portal_sanitize_sender(NULL, buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender("", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender("1.42", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":.1", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1.", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1..2", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1.4/2", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1.4'2", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1.4-2", buf, sizeof(buf)));
    assert(!hx_portal_sanitize_sender(":1.4 2", buf, sizeof(buf)));

    assert(hx_portal_request_path("1_42", "hex99_1", buf, sizeof(buf)));
    assert(strcmp(buf, "/org/freedesktop/portal/desktop/request/1_42/hex99_1") == 0);
    size_t exact = strlen(buf) + 1u;
    assert(hx_portal_request_path("1_42", "hex99_1", buf, exact));
    assert(!hx_portal_request_path("1_42", "hex99_1", buf, exact - 1u));
    assert(!hx_portal_request_path("", "hex1", buf, sizeof(buf)));
    assert(!hx_portal_request_path("1_42", "", buf, sizeof(buf)));
    assert(!hx_portal_request_path("1.42", "hex1", buf, sizeof(buf)));
    assert(!hx_portal_request_path("1_42", "a/b", buf, sizeof(buf)));
    assert(!hx_portal_request_path("1_42", "a'b", buf, sizeof(buf)));
    assert(!hx_portal_request_path(NULL, "hex1", buf, sizeof(buf)));
    assert(!hx_portal_request_path("1_42", "hex1", NULL, 64));

    assert(hx_portal_objpath_valid("/org/freedesktop/portal/desktop/session/1_42/s1"));
    assert(!hx_portal_objpath_valid(NULL));
    assert(!hx_portal_objpath_valid(""));
    assert(!hx_portal_objpath_valid("/"));
    assert(!hx_portal_objpath_valid("org/foo"));
    assert(!hx_portal_objpath_valid("/org/foo/"));
    assert(!hx_portal_objpath_valid("/org//foo"));
    assert(!hx_portal_objpath_valid("/org/foo'bar"));
    assert(!hx_portal_objpath_valid("/org/foo-bar"));
}

static void test_token_valid_and_path(void) {
    const char *uuid = "550e8400-e29b-41d4-a716-446655440000";
    assert(hx_portal_token_valid(uuid, strlen(uuid)));
    assert(hx_portal_token_valid("a", 1));
    assert(!hx_portal_token_valid(NULL, 1));
    assert(!hx_portal_token_valid("", 0));
    assert(!hx_portal_token_valid("abc\n", 4));
    assert(!hx_portal_token_valid("ab\nc", 4));
    assert(!hx_portal_token_valid("ab\rc", 4));
    assert(!hx_portal_token_valid("ab\tc", 4));
    assert(!hx_portal_token_valid("ab c", 4));
    assert(!hx_portal_token_valid("ab\0c", 4));
    assert(!hx_portal_token_valid("ab\x01" "c", 4));
    assert(!hx_portal_token_valid("ab\x7f" "c", 4));
    assert(!hx_portal_token_valid("ab\x80" "c", 4));

    char max_tok[HX_PORTAL_TOKEN_MAX + 2u];
    memset(max_tok, 'x', sizeof(max_tok) - 1u);
    max_tok[sizeof(max_tok) - 1u] = '\0';
    assert(hx_portal_token_valid(max_tok, HX_PORTAL_TOKEN_MAX));
    assert(!hx_portal_token_valid(max_tok, HX_PORTAL_TOKEN_MAX + 1u));

    char p[PATH_MAX];
    assert(hx_portal_token_path_from_env("/tmp/bh/", "/tmp/xdg", "/tmp/h", p, sizeof(p)));
    assert(strcmp(p, "/tmp/bh/remote-desktop-token") == 0);
    assert(hx_portal_token_path_from_env("rel/bh", "/tmp/xdg/", "/tmp/h", p, sizeof(p)));
    assert(strcmp(p, "/tmp/xdg/blood-hex/remote-desktop-token") == 0);
    assert(hx_portal_token_path_from_env("", "rel/xdg", "/tmp/h///", p, sizeof(p)));
    assert(strcmp(p, "/tmp/h/.local/state/blood-hex/remote-desktop-token") == 0);
    assert(!hx_portal_token_path_from_env(NULL, NULL, NULL, p, sizeof(p)));
    assert(!hx_portal_token_path_from_env("", "", "rel", p, sizeof(p)));
    assert(!hx_portal_token_path_from_env("/tmp/bh", NULL, NULL, p, 10));
}

static void test_token_save_load_clear(void) {
    char root[] = "/tmp/bh-portal-test-XXXXXX";
    assert(mkdtemp(root) != NULL);

    char sub[256], tok_path[512], out[HX_PORTAL_TOKEN_MAX + 1u];
    snprintf(sub, sizeof(sub), "%s/nested/blood-hex", root);
    snprintf(tok_path, sizeof(tok_path), "%s/remote-desktop-token", sub);

    // Round-trip + 0700 parent dir + 0600 file mode even under permissive umask.
    mode_t old_umask = umask(0022);
    assert(hx_portal_token_save(tok_path, "tok-alpha-123"));
    (void)umask(old_umask);

    struct stat st;
    assert(lstat(sub, &st) == 0 && S_ISDIR(st.st_mode) && (st.st_mode & 0777) == 0700);
    assert(lstat(tok_path, &st) == 0 && S_ISREG(st.st_mode) && (st.st_mode & 0777) == 0600);
    assert(hx_portal_token_load(tok_path, out, sizeof(out)));
    assert(strcmp(out, "tok-alpha-123") == 0);
    assert(!hx_portal_token_load(tok_path, out, 5)); // buffer too small

    // Atomic replace leaves no stray temp files.
    assert(hx_portal_token_save(tok_path, "tok-beta-456"));
    assert(hx_portal_token_load(tok_path, out, sizeof(out)));
    assert(strcmp(out, "tok-beta-456") == 0);
    DIR *d = opendir(sub);
    assert(d != NULL);
    int entries = 0;
    struct dirent *de;
    while ((de = readdir(d)) != NULL) {
        if (strcmp(de->d_name, ".") == 0 || strcmp(de->d_name, "..") == 0) continue;
        entries++;
        assert(strcmp(de->d_name, "remote-desktop-token") == 0);
    }
    closedir(d);
    assert(entries == 1);

    // Reject invalid token on save without clobbering existing file.
    assert(!hx_portal_token_save(tok_path, "bad\ntoken"));
    assert(!hx_portal_token_save(tok_path, ""));
    assert(!hx_portal_token_save("relative/path", "tok-ok"));
    assert(hx_portal_token_load(tok_path, out, sizeof(out)));
    assert(strcmp(out, "tok-beta-456") == 0);

    // Trailing newline is accepted; embedded newline, NUL, 0644, and oversized are rejected.
    write_raw_file(tok_path, "tok-nl\r\n", 8, 0600);
    assert(hx_portal_token_load(tok_path, out, sizeof(out)) && strcmp(out, "tok-nl") == 0);
    write_raw_file(tok_path, "tok\nmid", 7, 0600);
    assert(!hx_portal_token_load(tok_path, out, sizeof(out)));
    write_raw_file(tok_path, "tok\0mid", 7, 0600);
    assert(!hx_portal_token_load(tok_path, out, sizeof(out)));
    write_raw_file(tok_path, "tok-open", 8, 0644);
    assert(!hx_portal_token_load(tok_path, out, sizeof(out)));

    char big[600];
    memset(big, 'z', sizeof(big));
    write_raw_file(tok_path, big, 257, 0600);
    assert(!hx_portal_token_load(tok_path, out, sizeof(out)));
    write_raw_file(tok_path, big, sizeof(big), 0600);
    assert(!hx_portal_token_load(tok_path, out, sizeof(out)));

    // Clear removes regular file.
    assert(hx_portal_token_clear(tok_path));
    assert(lstat(tok_path, &st) != 0);
    assert(!hx_portal_token_load(tok_path, out, sizeof(out)));

    // Symlink target is rejected on load, save, and clear; pointee stays untouched.
    char victim[256], link_path[512];
    snprintf(victim, sizeof(victim), "%s/victim", root);
    snprintf(link_path, sizeof(link_path), "%s/sym-token", sub);
    write_raw_file(victim, "keep-me", 7, 0600);
    assert(symlink(victim, link_path) == 0);
    assert(!hx_portal_token_load(link_path, out, sizeof(out)));
    assert(!hx_portal_token_save(link_path, "overwrite"));
    assert(!hx_portal_token_clear(link_path));
    assert(hx_portal_token_load(victim, out, sizeof(out)) && strcmp(out, "keep-me") == 0);
    assert(unlink(link_path) == 0);

    // Symlinked leaf parent directory is rejected.
    char sym_dir[256], sym_tok[512];
    snprintf(sym_dir, sizeof(sym_dir), "%s/symdir", root);
    snprintf(sym_tok, sizeof(sym_tok), "%s/remote-desktop-token", sym_dir);
    assert(symlink(sub, sym_dir) == 0);
    assert(!hx_portal_token_save(sym_tok, "nope"));
    assert(hx_portal_token_save(tok_path, "real"));
    assert(!hx_portal_token_load(sym_tok, out, sizeof(out)));
    assert(unlink(sym_dir) == 0);

    // Directory / FIFO target rejected.
    char dir_tok[512];
    snprintf(dir_tok, sizeof(dir_tok), "%s/as-dir", sub);
    assert(mkdir(dir_tok, 0700) == 0);
    assert(!hx_portal_token_load(dir_tok, out, sizeof(out)));
    assert(!hx_portal_token_save(dir_tok, "nope"));
    assert(rmdir(dir_tok) == 0);
    assert(mkfifo(dir_tok, 0600) == 0);
    assert(!hx_portal_token_load(dir_tok, out, sizeof(out))); // must not block on FIFO
    assert(!hx_portal_token_save(dir_tok, "nope"));
    assert(unlink(dir_tok) == 0);

    // Clean up temp tree.
    char nested[PATH_MAX];
    snprintf(nested, sizeof(nested), "%s/nested", root);
    assert(unlink(tok_path) == 0);
    assert(unlink(victim) == 0);
    assert(rmdir(sub) == 0);
    assert(rmdir(nested) == 0);
    assert(rmdir(root) == 0);
}

typedef struct {
    HxPortalKeyEvent log[16];
    bool             rec[16];
    size_t           n;
    int              fail_at;
    int              fail_rec_at;
} KeyRec;

static bool rec_notify(void *ud, int32_t key, uint32_t state, bool is_recovery) {
    KeyRec *r = (KeyRec *)ud;
    size_t idx = r->n++;
    assert(idx < 16u);
    r->log[idx] = (HxPortalKeyEvent){ key, state, false };
    r->rec[idx] = is_recovery;
    if (!is_recovery && r->fail_at == (int)idx) return false;
    if (is_recovery && r->fail_rec_at == (int)idx) return false;
    return true;
}

static void test_policy_and_chords(void) {
    assert(hx_portal_keep_session_open("KDE", NULL));
    assert(hx_portal_keep_session_open("kde", NULL));
    assert(hx_portal_keep_session_open("plasma:KDE", NULL));
    assert(hx_portal_keep_session_open("GNOME", "true"));
    assert(!hx_portal_keep_session_open("GNOME", NULL));
    assert(!hx_portal_keep_session_open("ubuntu:GNOME", ""));
    assert(!hx_portal_keep_session_open("sway", NULL));
    assert(!hx_portal_keep_session_open("Hyprland", NULL));
    assert(!hx_portal_keep_session_open("", NULL));
    assert(!hx_portal_keep_session_open(NULL, NULL));

    assert(hx_portal_use_keycode(true, 47, 0x0076));
    assert(!hx_portal_use_keycode(false, 47, 0x0076));
    assert(!hx_portal_use_keycode(true, 0, 0x0076));
    assert(hx_portal_use_keycode(false, 47, 0));

    HxPortalKeyEvent evs[HX_PORTAL_MAX_KEY_EVENTS];
    assert(hx_portal_build_chord(true, true, true, 47, 0x0076, evs) == 6u);
    assert(evs[0].key == 29 && evs[0].state == 1);
    assert(evs[1].key == 42 && evs[1].state == 1);
    assert(evs[2].key == 47 && evs[2].state == 1);
    assert(evs[3].key == 47 && evs[3].state == 0);
    assert(evs[4].key == 42 && evs[4].state == 0);
    assert(evs[5].key == 29 && evs[5].state == 0);

    // Happy path.
    KeyRec r = { .fail_at = -1, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_SENT && r.n == 6u);

    // Failure before main key press (Ctrl at 0, Shift at 1): not sent (0), reverse release.
    r = (KeyRec){ .fail_at = 0, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_NOT_SENT);
    assert(r.n == 2u && r.rec[1] && r.log[1].key == 29 && r.log[1].state == 0);

    r = (KeyRec){ .fail_at = 1, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_NOT_SENT);
    assert(r.n == 4u);
    assert(r.rec[2] && r.log[2].key == 42 && r.log[2].state == 0);
    assert(r.rec[3] && r.log[3].key == 29 && r.log[3].state == 0);

    // Failure pressing V (index 2, not accepted): not sent (0); must release V, Shift, Ctrl
    // in reverse order, even if releasing Shift during recovery also fails.
    r = (KeyRec){ .fail_at = 2, .fail_rec_at = 4 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_NOT_SENT);
    assert(r.n == 6u);
    assert(r.rec[3] && r.log[3].key == 47 && r.log[3].state == 0);
    assert(r.rec[4] && r.log[4].key == 42 && r.log[4].state == 0);
    assert(r.rec[5] && r.log[5].key == 29 && r.log[5].state == 0);

    // Failure releasing V (index 3, after main key press accepted): ambiguous (2).
    r = (KeyRec){ .fail_at = 3, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_AMBIGUOUS);
    assert(r.n == 7u);
    assert(r.rec[4] && r.log[4].key == 47 && r.log[4].state == 0);
    assert(r.rec[5] && r.log[5].key == 42 && r.log[5].state == 0);
    assert(r.rec[6] && r.log[6].key == 29 && r.log[6].state == 0);

    // Failure releasing Shift (index 4): V already accepted & released -> ambiguous (2).
    r = (KeyRec){ .fail_at = 4, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_AMBIGUOUS);
    assert(r.n == 7u);
    assert(r.rec[5] && r.log[5].key == 42 && r.log[5].state == 0);
    assert(r.rec[6] && r.log[6].key == 29 && r.log[6].state == 0);

    // Failure releasing Ctrl (index 5): ambiguous (2), releases Ctrl.
    r = (KeyRec){ .fail_at = 5, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 6u, rec_notify, &r) == HX_PORTAL_CHORD_AMBIGUOUS);
    assert(r.n == 7u && r.rec[6] && r.log[6].key == 29 && r.log[6].state == 0);

    // Return (keysym, no modifiers) and invalid codes.
    assert(hx_portal_build_chord(false, false, false, 28, 0xff0d, evs) == 2u);
    assert(evs[0].key == 0xff0d && evs[0].state == 1 && evs[0].is_main);
    assert(evs[1].key == 0xff0d && evs[1].state == 0 && evs[1].is_main);
    r = (KeyRec){ .fail_at = 0, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 2u, rec_notify, &r) == HX_PORTAL_CHORD_NOT_SENT);
    r = (KeyRec){ .fail_at = 1, .fail_rec_at = -1 };
    assert(hx_portal_run_keys(evs, 2u, rec_notify, &r) == HX_PORTAL_CHORD_AMBIGUOUS);
    assert(hx_portal_run_keys(NULL, 2u, rec_notify, &r) == HX_PORTAL_CHORD_NOT_SENT);
    assert(hx_portal_run_keys(evs, 0u, rec_notify, &r) == HX_PORTAL_CHORD_NOT_SENT);
    assert(hx_portal_build_chord(true, false, true, 0, 0x0076, evs) == 0u);
    assert(hx_portal_build_chord(true, false, false, 47, 0x80000000u, evs) == 0u);

    // Probe TTL classification: definite answers/absences cache 60 s; timeouts/transient cache 3 s.
    assert(HX_PORTAL_PROBE_TTL_NS == 60uLL * 1000000000uLL);
    assert(HX_PORTAL_PROBE_RETRY_NS == 3uLL * 1000000000uLL);
    assert(hx_portal_probe_ttl_ns(true, NULL) == HX_PORTAL_PROBE_TTL_NS);
    assert(hx_portal_probe_ttl_ns(true, "") == HX_PORTAL_PROBE_TTL_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.ServiceUnknown") ==
           HX_PORTAL_PROBE_TTL_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.UnknownInterface") ==
           HX_PORTAL_PROBE_TTL_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.UnknownProperty") ==
           HX_PORTAL_PROBE_TTL_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.UnknownObject") ==
           HX_PORTAL_PROBE_TTL_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.NoReply") ==
           HX_PORTAL_PROBE_RETRY_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.TimedOut") ==
           HX_PORTAL_PROBE_RETRY_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.Timeout") ==
           HX_PORTAL_PROBE_RETRY_NS);
    assert(hx_portal_probe_ttl_ns(false, "org.freedesktop.DBus.Error.Failed") ==
           HX_PORTAL_PROBE_RETRY_NS);
    assert(hx_portal_probe_ttl_ns(false, "") == HX_PORTAL_PROBE_RETRY_NS);
    assert(hx_portal_probe_ttl_ns(false, NULL) == HX_PORTAL_PROBE_RETRY_NS);
}

static void test_dbus_asv_roundtrip(void) {
    void *lib = dlopen("libdbus-1.so.3", RTLD_LAZY | RTLD_LOCAL | RTLD_NODELETE);
    if (!lib) {
        printf("skip: libdbus-1.so.3 not installed; skipping a{sv} round-trip\n");
        return;
    }
    HxPortalDbus db;
    assert(hx_portal_dbus_bind(lib, &db));
    void *(*msg_new_sig)(const char *, const char *, const char *) = NULL;
    uint32_t (*msg_marshal)(void *, char **, int *) = NULL;
    void *(*msg_demarshal)(const char *, int, HxPortalDbusErr *) = NULL;
    void (*msg_set_serial)(void *, uint32_t) = NULL;
    void (*dbus_free_fn)(void *) = NULL;
    assert(hx_portal_load_sym(lib, "dbus_message_new_signal", &msg_new_sig, sizeof(msg_new_sig)));
    assert(hx_portal_load_sym(lib, "dbus_message_set_serial", &msg_set_serial, sizeof(msg_set_serial)));
    assert(hx_portal_load_sym(lib, "dbus_message_marshal", &msg_marshal, sizeof(msg_marshal)));
    assert(hx_portal_load_sym(lib, "dbus_message_demarshal", &msg_demarshal, sizeof(msg_demarshal)));
    assert(hx_portal_load_sym(lib, "dbus_free", &dbus_free_fn, sizeof(dbus_free_fn)));

    // 1. Response(0, { session_handle: s, devices: u(1), restore_token: s }) wire round-trip.
    void *sig = msg_new_sig("/org/freedesktop/portal/desktop/request/1_1/t1",
                            HX_PORTAL_REQ_IFACE, "Response");
    assert(sig != NULL);
    HxPortalDbusIter root, dict;
    uint32_t code = 0u;
    db.iter_init_append(sig, &root);
    assert(db.iter_append_basic(&root, HX_DBUS_TYPE_UINT32, &code));
    assert(db.iter_open(&root, HX_DBUS_TYPE_ARRAY, "{sv}", &dict));
    assert(hx_portal_dict_put_str(&db, &dict, "session_handle",
                                  "/org/freedesktop/portal/desktop/session/1_1/s1"));
    assert(hx_portal_dict_put_u32(&db, &dict, "devices", 3u));
    assert(hx_portal_dict_put_str(&db, &dict, "restore_token", "rt-abc-999"));
    assert(db.iter_close(&root, &dict));

    msg_set_serial(sig, 1u); // D-Bus wire format rejects serial 0 on demarshal.
    char *wire = NULL;
    int wlen = 0;
    assert(msg_marshal(sig, &wire, &wlen) && wire && wlen > 0);
    db.msg_unref(sig);
    HxPortalDbusErr err;
    db.err_init(&err);
    void *dec = msg_demarshal(wire, wlen, &err);
    dbus_free_fn(wire);
    assert(dec != NULL && !db.err_is_set(&err));
    db.err_free(&err);

    HxPortalResponse resp;
    assert(hx_portal_parse_response(&db, dec, &resp));
    assert(resp.code == 0u);
    assert(resp.has_session_handle &&
           strcmp(resp.session_handle, "/org/freedesktop/portal/desktop/session/1_1/s1") == 0);
    assert(resp.has_devices && resp.devices == 3u);
    assert(resp.has_restore_token && strcmp(resp.restore_token, "rt-abc-999") == 0);
    db.msg_unref(dec);

    // 2. session_handle encoded as object path 'o' + oversized restore_token ignored.
    sig = msg_new_sig("/org/freedesktop/portal/desktop/request/1_1/t2",
                      HX_PORTAL_REQ_IFACE, "Response");
    assert(sig != NULL);
    code = 0u;
    const char *op = "/org/freedesktop/portal/desktop/session/1_1/s2";
    char huge[HX_PORTAL_TOKEN_MAX + 16u];
    memset(huge, 'a', sizeof(huge) - 1u);
    huge[sizeof(huge) - 1u] = '\0';
    db.iter_init_append(sig, &root);
    assert(db.iter_append_basic(&root, HX_DBUS_TYPE_UINT32, &code));
    assert(db.iter_open(&root, HX_DBUS_TYPE_ARRAY, "{sv}", &dict));
    assert(hx_portal_dict_put_basic(&db, &dict, "session_handle", "o", HX_DBUS_TYPE_OBJPATH, &op));
    assert(hx_portal_dict_put_str(&db, &dict, "restore_token", huge));
    assert(db.iter_close(&root, &dict));
    assert(hx_portal_parse_response(&db, sig, &resp));
    assert(resp.has_session_handle && strcmp(resp.session_handle, op) == 0);
    assert(!resp.has_restore_token);
    assert(resp.restore_token_len == sizeof(huge) - 1u);
    db.msg_unref(sig);

    // 3. Empty a{sv} succeeds; non-dict `as` is rejected.
    sig = msg_new_sig("/org/freedesktop/portal/desktop/request/1_1/t3",
                      HX_PORTAL_REQ_IFACE, "Response");
    code = 1u;
    db.iter_init_append(sig, &root);
    assert(db.iter_append_basic(&root, HX_DBUS_TYPE_UINT32, &code));
    assert(db.iter_open(&root, HX_DBUS_TYPE_ARRAY, "{sv}", &dict));
    assert(db.iter_close(&root, &dict));
    assert(hx_portal_parse_response(&db, sig, &resp) && resp.code == 1u && !resp.has_devices);
    db.msg_unref(sig);

    sig = msg_new_sig("/org/freedesktop/portal/desktop/request/1_1/t4",
                      HX_PORTAL_REQ_IFACE, "Response");
    const char *elem = "oops";
    db.iter_init_append(sig, &root);
    assert(db.iter_append_basic(&root, HX_DBUS_TYPE_UINT32, &code));
    assert(db.iter_open(&root, HX_DBUS_TYPE_ARRAY, "s", &dict));
    assert(db.iter_append_basic(&dict, HX_DBUS_TYPE_STRING, &elem));
    assert(db.iter_close(&root, &dict));
    assert(!hx_portal_parse_response(&db, sig, &resp));
    db.msg_unref(sig);

    // 4. Variant u32 parser accepts v(u) and rejects v(s) and bare u.
    sig = msg_new_sig("/org/freedesktop/portal/desktop", HX_PORTAL_PROPS_IFACE, "Test");
    HxPortalDbusIter var;
    uint32_t v = 7u, got = 0u;
    db.iter_init_append(sig, &root);
    assert(db.iter_open(&root, HX_DBUS_TYPE_VARIANT, "u", &var));
    assert(db.iter_append_basic(&var, HX_DBUS_TYPE_UINT32, &v));
    assert(db.iter_close(&root, &var));
    assert(hx_portal_parse_variant_u32(&db, sig, &got) && got == 7u);
    db.msg_unref(sig);

    sig = msg_new_sig("/org/freedesktop/portal/desktop", HX_PORTAL_PROPS_IFACE, "Test");
    db.iter_init_append(sig, &root);
    assert(db.iter_open(&root, HX_DBUS_TYPE_VARIANT, "s", &var));
    assert(db.iter_append_basic(&var, HX_DBUS_TYPE_STRING, &elem));
    assert(db.iter_close(&root, &var));
    assert(!hx_portal_parse_variant_u32(&db, sig, &got));
    db.msg_unref(sig);

    sig = msg_new_sig("/org/freedesktop/portal/desktop", HX_PORTAL_PROPS_IFACE, "Test");
    db.iter_init_append(sig, &root);
    assert(db.iter_append_basic(&root, HX_DBUS_TYPE_UINT32, &v));
    assert(!hx_portal_parse_variant_u32(&db, sig, &got));
    db.msg_unref(sig);

    dlclose(lib);
    printf("ok: libdbus-1 a{sv} marshal/demarshal round-trip passed\n");
}

static void assert_invalid_addr_child(const char *addr) {
    // libdbus-1 caches DBUS_SESSION_BUS_ADDRESS on the first dbus_bus_get_private()
    // call in a process, so isolate each invalid address in a fresh child process.
    fflush(NULL);
    pid_t pid = fork();
    assert(pid >= 0);
    if (pid == 0) {
        assert(setenv("WAYLAND_DISPLAY", "wayland-test-0", 1) == 0);
        assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
        assert(setenv("DBUS_SESSION_BUS_ADDRESS", addr, 1) == 0);
        uint64_t t0 = test_mono_ms();
        assert(hex_mac_linux_portal_paste_available() == 0);
        assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
        assert(test_mono_ms() - t0 < 500uLL);
        hx_portal_test_shutdown();
        exit(0);
    }
    int st = 0;
    assert(waitpid(pid, &st, 0) == pid);
    assert(WIFEXITED(st) && WEXITSTATUS(st) == 0);
}

static void test_has_session_bus(void) {
    assert(hx_portal_has_session_bus("unix:path=/run/user/1000/bus", NULL));
    assert(hx_portal_has_session_bus("unix:abstract=/tmp/x", ""));
    assert(hx_portal_has_session_bus("unix:path=/x", "relative"));
    assert(!hx_portal_has_session_bus(NULL, NULL));
    assert(!hx_portal_has_session_bus("", ""));
    assert(!hx_portal_has_session_bus(NULL, "relative/dir"));
    assert(!hx_portal_has_session_bus("", "/nonexistent/bh-xdg-99999"));

    char dir[] = "/tmp/bh-bus-XXXXXX";
    assert(mkdtemp(dir) != NULL);
    assert(!hx_portal_has_session_bus(NULL, dir));
    assert(!hx_portal_has_session_bus("", dir));

    char bus_path[sizeof(((struct sockaddr_un *)0)->sun_path)];
    int n = snprintf(bus_path, sizeof(bus_path), "%s/bus", dir);
    assert(n > 0 && (size_t)n < sizeof(bus_path));

    // Regular file named "bus" is rejected.
    write_raw_file(bus_path, "not-a-socket", 12, 0600);
    assert(!hx_portal_has_session_bus(NULL, dir));
    assert(!hx_portal_has_session_bus("", dir));
    assert(unlink(bus_path) == 0);

    // AF_UNIX socket named "bus" is accepted (including trailing slash on dir).
    int sfd = socket(AF_UNIX, SOCK_STREAM, 0);
    assert(sfd >= 0);
    struct sockaddr_un sun;
    memset(&sun, 0, sizeof(sun));
    sun.sun_family = AF_UNIX;
    memcpy(sun.sun_path, bus_path, (size_t)n + 1u);
    assert(bind(sfd, (struct sockaddr *)&sun, sizeof(sun)) == 0);
    assert(hx_portal_has_session_bus(NULL, dir));
    assert(hx_portal_has_session_bus("", dir));
    char dir_slash[128];
    snprintf(dir_slash, sizeof(dir_slash), "%s/", dir);
    assert(hx_portal_has_session_bus(NULL, dir_slash));

    assert(close(sfd) == 0);
    assert(unlink(bus_path) == 0);
    assert(rmdir(dir) == 0);
}

static void test_fail_closed_env(bool test_invalid_in_parent) {
    char *saved_wd = save_env("WAYLAND_DISPLAY");
    char *saved_st = save_env("XDG_SESSION_TYPE");
    char *saved_db = save_env("DBUS_SESSION_BUS_ADDRESS");
    char *saved_rt = save_env("XDG_RUNTIME_DIR");
    assert(unsetenv("XDG_RUNTIME_DIR") == 0);

    // Unset WAYLAND_DISPLAY (even when XDG_SESSION_TYPE=wayland).
    assert(unsetenv("WAYLAND_DISPLAY") == 0);
    assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
    assert(setenv("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent/bh-portal", 1) == 0);
    uint64_t t0 = test_mono_ms();
    assert(hex_mac_linux_portal_paste_available() == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    assert(unsetenv("XDG_SESSION_TYPE") == 0);
    assert(hex_mac_linux_portal_paste_available() == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);

    // Unset and empty DBUS_SESSION_BUS_ADDRESS.
    assert(setenv("WAYLAND_DISPLAY", "wayland-test-0", 1) == 0);
    assert(unsetenv("DBUS_SESSION_BUS_ADDRESS") == 0);
    assert(hex_mac_linux_portal_paste_available() == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
    assert(setenv("DBUS_SESSION_BUS_ADDRESS", "", 1) == 0);
    assert(hex_mac_linux_portal_paste_available() == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);

    // Invalid chord parameters fail closed before touching D-Bus.
    assert(hex_mac_linux_portal_chord(1, 0, 0, 0) == 0);
    assert(hex_mac_linux_portal_chord(1, 0, (uint64_t)INT32_MAX + 1u, 0x0076) == 0);
    assert(hex_mac_linux_portal_chord(1, 0, 47, (uint64_t)INT32_MAX + 1u) == 0);
    assert(test_mono_ms() - t0 < 200uLL);

    // Invalid DBUS_SESSION_BUS_ADDRESS values.
    assert_invalid_addr_child("not-a-valid-dbus-address");
    if (test_invalid_in_parent) {
        assert(setenv("DBUS_SESSION_BUS_ADDRESS",
                      "unix:path=/nonexistent/blood-hex-portal-99999", 1) == 0);
        t0 = test_mono_ms();
        assert(hex_mac_linux_portal_paste_available() == 0);
        assert(hex_mac_linux_portal_chord(1, 0, 47, 0x0076) == 0);
        assert(test_mono_ms() - t0 < 500uLL);
        hx_portal_test_shutdown();
    } else {
        assert_invalid_addr_child("unix:path=/nonexistent/blood-hex-portal-99999");
    }

    restore_env("WAYLAND_DISPLAY", saved_wd);
    restore_env("XDG_SESSION_TYPE", saved_st);
    restore_env("DBUS_SESSION_BUS_ADDRESS", saved_db);
    restore_env("XDG_RUNTIME_DIR", saved_rt);
}

#include "test_portal_mock_dbus.h"

int main(void) {
    const char *run_dbus = getenv("BLOOD_HEX_TEST_PORTAL_DBUS");
    bool live = (run_dbus && strcmp(run_dbus, "1") == 0);

    test_sender_and_paths();
    test_token_valid_and_path();
    test_token_save_load_clear();
    test_policy_and_chords();
    test_dbus_asv_roundtrip();
    test_has_session_bus();
    test_fail_closed_env(!live);
    if (live) test_portal_mock_live_dbus();

    printf("ok: all Linux RemoteDesktop portal unit tests passed\n");
    return 0;
}
