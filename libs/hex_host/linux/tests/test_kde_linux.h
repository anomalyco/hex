// Included exclusively by test_linux_host.c.
// Unit tests for KDE Plasma desktop gating and headless org_kde_plasma_window_management probes.
#ifndef HEX_TEST_KDE_LINUX_H
#define HEX_TEST_KDE_LINUX_H

static char *hx_test_save_env(const char *name) {
    const char *v = getenv(name);
    return v ? strdup(v) : NULL;
}

static void hx_test_restore_env(const char *name, char *saved) {
    if (saved) {
        assert(setenv(name, saved, 1) == 0);
        free(saved);
    } else {
        assert(unsetenv(name) == 0);
    }
}

static void test_kde_active_window_headless(void) {
    // Pure desktop-token matcher.
    assert(hx_linux_is_kde_desktop("KDE", NULL));
    assert(hx_linux_is_kde_desktop("plasma:KDE", NULL));
    assert(hx_linux_is_kde_desktop("KDE:plasma", NULL));
    assert(hx_linux_is_kde_desktop("kde", NULL));
    assert(hx_linux_is_kde_desktop("Kde", ""));
    assert(!hx_linux_is_kde_desktop("GNOME", NULL));
    assert(!hx_linux_is_kde_desktop("Hyprland", NULL));
    assert(!hx_linux_is_kde_desktop("KDE2", NULL));
    assert(!hx_linux_is_kde_desktop("X-KDE", NULL));
    assert(!hx_linux_is_kde_desktop(NULL, NULL));
    assert(!hx_linux_is_kde_desktop("", NULL));
    assert(!hx_linux_is_kde_desktop("::", ""));
    assert(hx_linux_is_kde_desktop(NULL, "true"));
    assert(hx_linux_is_kde_desktop("GNOME", "1"));
    assert(!hx_linux_is_kde_desktop("GNOME", ""));

    char *saved_wd = hx_test_save_env("WAYLAND_DISPLAY");
    char *saved_st = hx_test_save_env("XDG_SESSION_TYPE");
    char *saved_rt = hx_test_save_env("XDG_RUNTIME_DIR");
    char *saved_desk = hx_test_save_env("XDG_CURRENT_DESKTOP");
    char *saved_full = hx_test_save_env("KDE_FULL_SESSION");

    uint8_t app[256] = { 0 };
    uint8_t title[512] = { 0 };
    int64_t meta[3] = { 7, 8, 9 };

    // NULL / zero-cap buffers always return 0 and clear meta_out when meta_cap >= 3.
    assert(hex_mac_linux_kde_active_window(NULL, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    meta[0] = 1; meta[1] = 2; meta[2] = 3;
    assert(hex_mac_linux_kde_active_window(app, 0, title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    assert(hex_mac_linux_kde_active_window(NULL, 0, NULL, 0, NULL, 0) == 0);

    // Non-KDE desktop returns 0 without attempting a Wayland connection.
    assert(setenv("XDG_RUNTIME_DIR", "/tmp", 1) == 0);
    assert(setenv("WAYLAND_DISPLAY", "blood-hex-missing-wayland-99999", 1) == 0);
    assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
    assert(setenv("XDG_CURRENT_DESKTOP", "GNOME", 1) == 0);
    assert(unsetenv("KDE_FULL_SESSION") == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);

    // Unset WAYLAND_DISPLAY returns 0 even when KDE and XDG_SESSION_TYPE=wayland are set.
    assert(setenv("XDG_CURRENT_DESKTOP", "KDE", 1) == 0);
    assert(unsetenv("WAYLAND_DISPLAY") == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(unsetenv("XDG_SESSION_TYPE") == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);

    // Invalid WAYLAND_DISPLAY on KDE returns 0 cleanly (and repeated call hits TTL cache).
    assert(setenv("WAYLAND_DISPLAY", "blood-hex-missing-wayland-99999", 1) == 0);
    assert(setenv("XDG_SESSION_TYPE", "wayland", 1) == 0);
    meta[0] = 4; meta[1] = 5; meta[2] = 6;
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), title, sizeof(title), meta, 3) == 0);
    assert(meta[0] == 0 && meta[1] == 0 && meta[2] == 0);
    assert(hex_mac_linux_kde_active_window(app, sizeof(app), NULL, 0, NULL, 0) == 0);

    hx_test_restore_env("WAYLAND_DISPLAY", saved_wd);
    hx_test_restore_env("XDG_SESSION_TYPE", saved_st);
    hx_test_restore_env("XDG_RUNTIME_DIR", saved_rt);
    hx_test_restore_env("XDG_CURRENT_DESKTOP", saved_desk);
    hx_test_restore_env("KDE_FULL_SESSION", saved_full);
}

#endif
