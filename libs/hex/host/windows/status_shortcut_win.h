// Updates the icon location on user-pinned taskbar and Start Menu .lnk shortcuts
// that target the running blood-hex.exe, keeping pinned buttons in sync with the
// chosen App icon without touching unrelated shortcuts or user-chosen custom icons.
#ifndef HEX_STATUS_SHORTCUT_WIN_H
#define HEX_STATUS_SHORTCUT_WIN_H

#include <shobjidl.h>
#include <shlobj_core.h>

#define HX_SC_MAX_SCAN 256u

// Local GUIDs avoid INITGUID and <shlobj.h> selectany bloat.
static const GUID kHxSc_CLSID_ShellLink = {
    0x00021401, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 }
};
static const GUID kHxSc_IID_IShellLinkW = {
    0x000214F9, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 }
};
static const GUID kHxSc_IID_IPersistFile = {
    0x0000010B, 0x0000, 0x0000, { 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46 }
};

#ifdef HEX_WIN_STATUS_TEST
static wchar_t g_test_shortcut_dir[MAX_PATH] = { 0 };
static int g_test_shortcut_notifies = 0;
static int g_test_shortcut_assoc_notifies = 0;
#else
static const GUID kHxSc_FOLDERID_RoamingAppData = {
    0x3EB685DB, 0x65F9, 0x4CF6, { 0xA0, 0x3A, 0xE3, 0xEF, 0x65, 0x72, 0x9F, 0x3D }
};
#endif

static bool hx_sc_has_ext(const wchar_t *name, const wchar_t *ext) {
    size_t nl = wcslen(name), el = wcslen(ext);
    return nl > el && _wcsicmp(name + (nl - el), ext) == 0;
}

static bool hx_sc_join(const wchar_t *dir, const wchar_t *leaf, wchar_t out[MAX_PATH]) {
    size_t dl = wcslen(dir), ll = wcslen(leaf);
    if (!dl || !ll) return false;
    bool need_sep = (dir[dl - 1u] != L'\\' && dir[dl - 1u] != L'/');
    size_t total = dl + (need_sep ? 1u : 0u) + ll;
    if (total >= MAX_PATH) return false;
    memcpy(out, dir, dl * sizeof(wchar_t));
    size_t pos = dl;
    if (need_sep) out[pos++] = L'\\';
    memcpy(out + pos, leaf, ll * sizeof(wchar_t));
    out[total] = L'\0';
    return true;
}

static bool hx_sc_norm_path(const wchar_t *in, wchar_t out[MAX_PATH]) {
    if (!in || !in[0]) return false;
    wchar_t exp[MAX_PATH];
    DWORD en = ExpandEnvironmentStringsW(in, exp, MAX_PATH);
    if (en == 0 || en > MAX_PATH) return false;
    DWORD fn = GetFullPathNameW(exp, MAX_PATH, out, NULL);
    return fn > 0 && fn < MAX_PATH;
}

static bool hx_sc_dirname(const wchar_t *full, wchar_t out[MAX_PATH]) {
    const wchar_t *slash = wcsrchr(full, L'\\');
    if (!slash || slash == full) return false;
    size_t len = (size_t)(slash - full);
    if (len >= MAX_PATH || (len == 2u && full[1] == L':')) return false;
    memcpy(out, full, len * sizeof(wchar_t));
    out[len] = L'\0';
    return true;
}

// Only rewrite shortcuts with no custom icon, the EXE itself, or a bundled .ico
// inside the app's resources\windows directory so user-chosen external icons stay.
static bool hx_sc_icon_is_managed(const wchar_t *cur_raw, const wchar_t *self_full,
                                  const wchar_t *ico_dir_full, wchar_t cur_full[MAX_PATH]) {
    cur_full[0] = L'\0';
    if (!cur_raw || !cur_raw[0]) return true;
    if (!hx_sc_norm_path(cur_raw, cur_full)) return false;
    if (_wcsicmp(cur_full, self_full) == 0) return true;
    if (!ico_dir_full || !ico_dir_full[0]) return false;
    size_t dlen = wcslen(ico_dir_full);
    if (_wcsnicmp(cur_full, ico_dir_full, dlen) != 0 || cur_full[dlen] != L'\\') return false;
    const wchar_t *base = cur_full + dlen + 1u;
    if (!base[0] || wcschr(base, L'\\') || wcschr(base, L'/')) return false;
    return hx_sc_has_ext(base, L".ico");
}

static bool hx_sc_update_one(const wchar_t *lnk_path, const wchar_t *self_full,
                             const wchar_t *ico_full, const wchar_t *ico_dir_full,
                             bool is_default) {
    IShellLinkW *sl = NULL;
    IPersistFile *pf = NULL;
    bool changed = false;
    if (FAILED(CoCreateInstance(&kHxSc_CLSID_ShellLink, NULL, CLSCTX_INPROC_SERVER,
                                &kHxSc_IID_IShellLinkW, (void **)&sl)) || !sl)
        return false;
    if (FAILED(sl->lpVtbl->QueryInterface(sl, &kHxSc_IID_IPersistFile, (void **)&pf)) || !pf) {
        sl->lpVtbl->Release(sl);
        return false;
    }
    wchar_t target_raw[MAX_PATH] = { 0 }, target_full[MAX_PATH] = { 0 };
    wchar_t cur_raw[MAX_PATH] = { 0 }, cur_full[MAX_PATH] = { 0 };
    int cur_idx = 0;
    if (SUCCEEDED(pf->lpVtbl->Load(pf, lnk_path, STGM_READ | STGM_SHARE_DENY_NONE)) &&
        sl->lpVtbl->GetPath(sl, target_raw, MAX_PATH, NULL, SLGP_RAWPATH) == S_OK &&
        hx_sc_norm_path(target_raw, target_full) &&
        _wcsicmp(target_full, self_full) == 0 &&
        SUCCEEDED(sl->lpVtbl->GetIconLocation(sl, cur_raw, MAX_PATH, &cur_idx)) &&
        hx_sc_icon_is_managed(cur_raw, self_full, ico_dir_full, cur_full)) {
        bool already = is_default
            ? (cur_idx == 0 && (!cur_full[0] || _wcsicmp(cur_full, self_full) == 0))
            : (cur_idx == 0 && cur_full[0] && _wcsicmp(cur_full, ico_full) == 0);
        if (!already) {
            const wchar_t *want = is_default ? L"" : ico_full;
            if (SUCCEEDED(sl->lpVtbl->SetIconLocation(sl, want, 0)) &&
                SUCCEEDED(pf->lpVtbl->Save(pf, lnk_path, TRUE))) {
                changed = true;
            }
        }
    }
    pf->lpVtbl->Release(pf);
    sl->lpVtbl->Release(sl);
    if (changed) {
#ifdef HEX_WIN_STATUS_TEST
        g_test_shortcut_notifies++;
#else
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSHNOWAIT, lnk_path, NULL);
#endif
    }
    return changed;
}

static uint32_t hx_sc_sync_dir(const wchar_t *dir, const wchar_t *self_full,
                               const wchar_t *ico_full, const wchar_t *ico_dir_full,
                               bool is_default, unsigned depth, unsigned *scanned) {
    if (!dir || !dir[0] || *scanned >= HX_SC_MAX_SCAN) return 0u;
    DWORD dattr = GetFileAttributesW(dir);
    if (dattr == INVALID_FILE_ATTRIBUTES || !(dattr & FILE_ATTRIBUTE_DIRECTORY) ||
        (dattr & FILE_ATTRIBUTE_REPARSE_POINT))
        return 0u;
    wchar_t pat[MAX_PATH];
    if (!hx_sc_join(dir, L"*", pat)) return 0u;
    WIN32_FIND_DATAW fd;
    HANDLE fh = FindFirstFileW(pat, &fd);
    if (fh == INVALID_HANDLE_VALUE) return 0u;
    uint32_t updated = 0u, direct = 0u;
    do {
        if (fd.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) continue;
        if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
        wchar_t child[MAX_PATH];
        if (!hx_sc_join(dir, fd.cFileName, child)) continue;
        if (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) {
            if (depth > 0u)
                updated += hx_sc_sync_dir(child, self_full, ico_full, ico_dir_full,
                                          is_default, depth - 1u, scanned);
        } else if (hx_sc_has_ext(fd.cFileName, L".lnk")) {
            (*scanned)++;
            if (hx_sc_update_one(child, self_full, ico_full, ico_dir_full, is_default)) {
                updated++;
                direct++;
            }
        }
    } while (*scanned < HX_SC_MAX_SCAN && FindNextFileW(fh, &fd));
    FindClose(fh);
#ifndef HEX_WIN_STATUS_TEST
    if (direct > 0u)
        SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW | SHCNF_FLUSHNOWAIT, dir, NULL);
#else
    (void)direct;
#endif
    return updated;
}

static void hx_sync_pinned_shortcut_icons(const wchar_t *ico_path, bool is_default) {
    wchar_t self_raw[MAX_PATH], self_full[MAX_PATH];
    DWORD sn = GetModuleFileNameW(NULL, self_raw, MAX_PATH);
    if (sn == 0 || sn >= MAX_PATH || !hx_sc_norm_path(self_raw, self_full)) return;

    wchar_t ico_full[MAX_PATH] = { 0 }, ico_dir[MAX_PATH] = { 0 };
    if (ico_path && ico_path[0]) {
        if (!hx_sc_norm_path(ico_path, ico_full)) return;
        (void)hx_sc_dirname(ico_full, ico_dir);
    } else if (is_default) {
        wchar_t exe_dir[MAX_PATH];
        if (!hx_sc_dirname(self_full, exe_dir) ||
            !hx_sc_join(exe_dir, L"resources\\windows", ico_dir))
            return;
    } else {
        return; // PNG-only fallback has no .ico for a shell shortcut.
    }

    HRESULT co = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    bool uninit = (co == S_OK || co == S_FALSE);
    if (FAILED(co) && co != RPC_E_CHANGED_MODE) return;

    unsigned scanned = 0u;
    uint32_t updated = 0u;
#ifdef HEX_WIN_STATUS_TEST
    if (g_test_shortcut_dir[0])
        updated += hx_sc_sync_dir(g_test_shortcut_dir, self_full, ico_full, ico_dir,
                                  is_default, 1u, &scanned);
#else
    PWSTR appdata = NULL;
    if (SUCCEEDED(SHGetKnownFolderPath(&kHxSc_FOLDERID_RoamingAppData, KF_FLAG_DONT_VERIFY,
                                       NULL, &appdata)) && appdata) {
        static const struct { const wchar_t *rel; unsigned depth; } k_roots[3] = {
            { L"Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar", 0u },
            { L"Microsoft\\Windows\\Start Menu", 0u },
            { L"Microsoft\\Windows\\Start Menu\\Programs", 1u },
        };
        for (size_t i = 0; i < 3u; i++) {
            wchar_t dir[MAX_PATH];
            if (hx_sc_join(appdata, k_roots[i].rel, dir))
                updated += hx_sc_sync_dir(dir, self_full, ico_full, ico_dir,
                                          is_default, k_roots[i].depth, &scanned);
        }
        CoTaskMemFree(appdata);
    }
#endif
    if (updated > 0u) {
#ifdef HEX_WIN_STATUS_TEST
        g_test_shortcut_assoc_notifies++;
#else
        // Windows 11's taskbar can keep a cached pinned-shortcut icon after SHCNE_UPDATEITEM
        // alone; send one non-blocking shell icon-cache refresh once all shortcut writes finish.
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSHNOWAIT, NULL, NULL);
#endif
    }
    if (uninit) CoUninitialize();
}

#endif // HEX_STATUS_SHORTCUT_WIN_H
