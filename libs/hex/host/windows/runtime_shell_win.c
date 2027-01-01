// Windows C11 shell, process, security, dialog, and NTFS leaf shims declared in win_util.h.
// Called from pure-Blood win_*.blood via WinShim (all symbols match "hex_mac_*").
// Split from runtime_win.c so both C files stay under 700 lines.
#include "win_util.h"
#include <aclapi.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shobjidl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>

#define HX_SHELL_MAX_PATH_BYTES 4096u
#define HX_SHELL_MAX_ARGS_BYTES 16384u
#define HX_SHELL_MAX_PATH_W     32768u
#define HX_SHELL_EPOCH_DIFF     116444736000000000uLL

static wchar_t *path_arg_to_wide(const uint8_t *path, uint64_t len) {
    if (!path || len == 0 || len > HX_SHELL_MAX_PATH_BYTES) return NULL;
    return hx_utf8_to_wide(path, len);
}

static wchar_t *to_full_path_wide(const wchar_t *wpath) {
    DWORD need = GetFullPathNameW(wpath, 0, NULL, NULL);
    if (need == 0 || need > HX_SHELL_MAX_PATH_W) return NULL;
    wchar_t *full = (wchar_t *)malloc((size_t)need * sizeof(wchar_t));
    if (!full) return NULL;
    DWORD got = GetFullPathNameW(wpath, need, full, NULL);
    if (got == 0 || got >= need) { free(full); return NULL; }
    return full;
}

static const wchar_t *wide_basename(const wchar_t *path) {
    const wchar_t *base = path;
    for (const wchar_t *p = path; *p; p++) {
        if (*p == L'\\' || *p == L'/') base = p + 1;
    }
    return base;
}

static void write_wide_utf8_z(const wchar_t *src, uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return;
    if (!src || src[0] == L'\0' || cap == 1u) { out[0] = '\0'; return; }
    uint64_t n = hx_wide_to_utf8_out(src, out, cap - 1u);
    out[n] = '\0';
}

static bool query_version_string(const wchar_t *exe_path, const wchar_t *key,
                                 wchar_t *dst, size_t dst_cap) {
    if (!exe_path || !key || !dst || dst_cap < 2u) return false;
    dst[0] = L'\0';
    DWORD handle = 0;
    DWORD sz = GetFileVersionInfoSizeW(exe_path, &handle);
    if (sz == 0 || sz > (16u * 1024u * 1024u)) return false;
    void *blob = malloc((size_t)sz);
    if (!blob) return false;
    bool ok = false;
    if (GetFileVersionInfoW(exe_path, 0, sz, blob)) {
        struct { WORD lang; WORD cp; } *trans = NULL;
        UINT tlen = 0;
        WORD lang = 0x0409u, cp = 0x04B0u;
        if (VerQueryValueW(blob, L"\\VarFileInfo\\Translation", (LPVOID *)&trans, &tlen) &&
            trans && tlen >= sizeof(*trans)) {
            lang = trans[0].lang;
            cp = trans[0].cp;
        }
        wchar_t sub[128];
        _snwprintf(sub, 128u, L"\\StringFileInfo\\%04x%04x\\%ls", (unsigned)lang, (unsigned)cp, key);
        sub[127] = L'\0';
        const wchar_t *val = NULL;
        UINT vlen = 0;
        if (VerQueryValueW(blob, sub, (LPVOID *)&val, &vlen) && val && vlen > 0) {
            size_t n = wcsnlen(val, (size_t)vlen);
            while (n > 0 && (*val == L' ' || *val == L'\t')) { val++; n--; }
            while (n > 0 && (val[n - 1u] == L' ' || val[n - 1u] == L'\t')) n--;
            if (n > 0) {
                if (n >= dst_cap) n = dst_cap - 1u;
                memcpy(dst, val, n * sizeof(wchar_t));
                dst[n] = L'\0';
                ok = true;
            }
        }
    }
    free(blob);
    return ok;
}

// ---- Self executable version ----

uint64_t hex_mac_win_exe_version(uint8_t *out, uint64_t cap) {
    if (!out || cap == 0) return 0;
    uint8_t u8[HX_SHELL_MAX_PATH_BYTES];
    uint64_t ulen = hex_mac_win_self_exe(u8, sizeof(u8));
    wchar_t *wexe = ulen > 0 ? hx_utf8_to_wide(u8, ulen) : NULL;
    if (!wexe) return 0;
    wchar_t ver[128];
    if (query_version_string(wexe, L"ProductVersion", ver, 128u) ||
        query_version_string(wexe, L"FileVersion", ver, 128u)) {
        free(wexe);
        return hx_wide_to_utf8_out(ver, out, cap);
    }
    DWORD handle = 0;
    DWORD sz = GetFileVersionInfoSizeW(wexe, &handle);
    uint64_t written = 0;
    if (sz > 0 && sz <= (16u * 1024u * 1024u)) {
        void *blob = malloc((size_t)sz);
        if (blob && GetFileVersionInfoW(wexe, 0, sz, blob)) {
            VS_FIXEDFILEINFO *ffi = NULL;
            UINT flen = 0;
            if (VerQueryValueW(blob, L"\\", (LPVOID *)&ffi, &flen) &&
                ffi && flen >= sizeof(*ffi) && ffi->dwSignature == 0xFEEF04BDu) {
                char buf[64];
                int n = snprintf(buf, sizeof(buf), "%u.%u.%u",
                                 (unsigned)HIWORD(ffi->dwProductVersionMS),
                                 (unsigned)LOWORD(ffi->dwProductVersionMS),
                                 (unsigned)HIWORD(ffi->dwProductVersionLS));
                if (n > 0) written = hx_write_utf8_n(buf, (size_t)n, out, cap);
            }
        }
        free(blob);
    }
    free(wexe);
    return written;
}

// ---- Foreground app & activation ----

static bool query_proc_image(DWORD pid, wchar_t *buf, DWORD cap) {
    buf[0] = L'\0';
    HANDLE proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!proc) return false;
    DWORD n = cap;
    BOOL ok = QueryFullProcessImageNameW(proc, 0, buf, &n);
    CloseHandle(proc);
    if (!ok || n == 0 || n >= cap) { buf[0] = L'\0'; return false; }
    buf[n] = L'\0';
    return true;
}

static bool is_shell_desktop_hwnd(HWND hwnd, const wchar_t *exe_base) {
    if (exe_base && exe_base[0] != L'\0' && _wcsicmp(exe_base, L"explorer.exe") != 0) return false;
    wchar_t cls[128];
    if (GetClassNameW(hwnd, cls, 128) <= 0) return false;
    static const wchar_t *const kShellClasses[] = {
        L"Progman", L"WorkerW", L"Shell_TrayWnd",
        L"Shell_SecondaryTrayWnd", L"TopLevelWindowForOverflowXamlIsland",
    };
    bool match = false;
    for (size_t i = 0; i < sizeof(kShellClasses) / sizeof(kShellClasses[0]); i++) {
        if (_wcsicmp(cls, kShellClasses[i]) == 0) { match = true; break; }
    }
    if (!match) return false;
    // Allow pasting while renaming a desktop icon (focused Edit/RichEdit child).
    GUITHREADINFO gti = { .cbSize = (DWORD)sizeof(GUITHREADINFO) };
    if (GetGUIThreadInfo(0, &gti) && gti.hwndFocus) {
        wchar_t fcls[64];
        if (GetClassNameW(gti.hwndFocus, fcls, 64) > 0 &&
            (_wcsicmp(fcls, L"Edit") == 0 || _wcsnicmp(fcls, L"RichEdit", 8u) == 0)) {
            return false;
        }
    }
    return true;
}

uint64_t hex_mac_win_frontmost(uint8_t *id_out, uint64_t id_cap,
                               uint8_t *name_out, uint64_t name_cap,
                               uint8_t *title_out, uint64_t title_cap,
                               int64_t *meta_out, uint64_t meta_cap) {
    if (id_out && id_cap > 0) id_out[0] = '\0';
    if (name_out && name_cap > 0) name_out[0] = '\0';
    if (title_out && title_cap > 0) title_out[0] = '\0';
    if (meta_out) {
        for (uint64_t i = 0; i < meta_cap && i < 4u; i++) meta_out[i] = 0;
    }
    HWND hwnd = GetForegroundWindow();
    if (!hwnd) return 0;
    DWORD pid = 0;
    (void)GetWindowThreadProcessId(hwnd, &pid);
    if (pid == 0) return 0;

    wchar_t img[2048];
    const wchar_t *base = query_proc_image(pid, img, 2048u) ? wide_basename(img) : L"";
    if (id_out && id_cap > 1u && base[0] != L'\0') write_wide_utf8_z(base, id_out, id_cap);
    if (name_out && name_cap > 1u && base[0] != L'\0') {
        wchar_t desc[256];
        if (!query_version_string(img, L"FileDescription", desc, 256u)) {
            size_t blen = wcslen(base);
            if (blen > 4u && _wcsicmp(base + blen - 4u, L".exe") == 0) blen -= 4u;
            if (blen >= 256u) blen = 255u;
            memcpy(desc, base, blen * sizeof(wchar_t));
            desc[blen] = L'\0';
        }
        write_wide_utf8_z(desc, name_out, name_cap);
    }
    if (title_out && title_cap > 1u) {
        wchar_t title[512];
        title[0] = L'\0';
        DWORD_PTR res = 0;
        if (SendMessageTimeoutW(hwnd, WM_GETTEXT, 512u, (LPARAM)title,
                                SMTO_ABORTIFHUNG | SMTO_BLOCK, 50u, &res)) {
            title[511] = L'\0';
            write_wide_utf8_z(title, title_out, title_cap);
        }
    }
    if (meta_out) {
        if (meta_cap >= 1u) meta_out[0] = (int64_t)pid;
        if (meta_cap >= 2u) meta_out[1] = (int64_t)(intptr_t)hwnd;
        if (meta_cap >= 3u) meta_out[2] = hx_win_is_elevated_hwnd(hwnd) ? 1 : 0;
        if (meta_cap >= 4u) meta_out[3] = is_shell_desktop_hwnd(hwnd, base) ? 1 : 0;
    }
    return 1u;
}

typedef struct {
    const wchar_t *target;
    size_t         target_len;
    HWND           found;
} ActivateCtx;

static BOOL CALLBACK activate_enum_cb(HWND hwnd, LPARAM lp) {
    ActivateCtx *ctx = (ActivateCtx *)lp;
    if (!IsWindowVisible(hwnd) || GetWindow(hwnd, GW_OWNER) != NULL) return TRUE;
    if ((GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW) != 0) return TRUE;
    DWORD pid = 0;
    (void)GetWindowThreadProcessId(hwnd, &pid);
    wchar_t img[1024];
    if (pid == 0 || !query_proc_image(pid, img, 1024u)) return TRUE;
    const wchar_t *base = wide_basename(img);
    size_t blen = wcslen(base);
    bool exact = _wcsicmp(base, ctx->target) == 0;
    bool stem = blen > 4u && _wcsicmp(base + blen - 4u, L".exe") == 0 &&
                blen - 4u == ctx->target_len && _wcsnicmp(base, ctx->target, ctx->target_len) == 0;
    if (exact || stem) { ctx->found = hwnd; return FALSE; }
    return TRUE;
}

uint64_t hex_mac_win_activate_app(const uint8_t *id, uint64_t id_len) {
    if (!id || id_len == 0 || id_len > 260u) return 0;
    wchar_t *wid = hx_utf8_to_wide(id, id_len);
    if (!wid) return 0;
    ActivateCtx ctx = { wid, wcslen(wid), NULL };
    (void)EnumWindows(activate_enum_cb, (LPARAM)&ctx);
    free(wid);
    if (!ctx.found) return 0;
    if (IsIconic(ctx.found)) (void)ShowWindow(ctx.found, SW_RESTORE);
    return (SetForegroundWindow(ctx.found) || GetForegroundWindow() == ctx.found) ? 1u : 0u;
}

// ---- Recycle Bin, Explorer reveal, and private NTFS DACL ----

uint64_t hex_mac_win_trash_path(const uint8_t *path, uint64_t path_len) {
    wchar_t *wpath = path_arg_to_wide(path, path_len);
    if (!wpath) return 0;
    // SHFileOperationW requires a full path for FOF_ALLOWUNDO to use the Recycle Bin.
    wchar_t *full = to_full_path_wide(wpath);
    free(wpath);
    if (!full) return 0;
    size_t flen = wcslen(full);
    if (flen <= 3u || GetFileAttributesW(full) == INVALID_FILE_ATTRIBUTES) { free(full); return 0; }
    wchar_t *dbl = (wchar_t *)calloc(flen + 2u, sizeof(wchar_t));
    if (!dbl) { free(full); return 0; }
    memcpy(dbl, full, flen * sizeof(wchar_t));
    free(full);
    SHFILEOPSTRUCTW op = {
        .wFunc = FO_DELETE,
        .pFrom = dbl,
        .fFlags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI,
    };
    int rc = SHFileOperationW(&op);
    free(dbl);
    return (rc == 0 && !op.fAnyOperationsAborted) ? 1u : 0u;
}

uint64_t hex_mac_win_reveal_path(const uint8_t *path, uint64_t path_len) {
    wchar_t *wpath = path_arg_to_wide(path, path_len);
    if (!wpath) return 0;
    wchar_t *full = to_full_path_wide(wpath);
    free(wpath);
    if (!full) return 0;
    if (GetFileAttributesW(full) == INVALID_FILE_ATTRIBUTES) { free(full); return 0; }
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (FAILED(chr) && chr != RPC_E_CHANGED_MODE) { free(full); return 0; }
    PIDLIST_ABSOLUTE pidl = NULL;
    HRESULT hr = SHParseDisplayName(full, NULL, &pidl, 0, NULL);
    free(full);
    if (SUCCEEDED(hr) && pidl) {
        hr = SHOpenFolderAndSelectItems(pidl, 0, NULL, 0);
        ILFree(pidl);
    }
    if (SUCCEEDED(chr)) CoUninitialize();
    return SUCCEEDED(hr) ? 1u : 0u;
}

static void init_sid_ea(EXPLICIT_ACCESS_W *ea, PSID sid, TRUSTEE_TYPE ttype, DWORD inherit) {
    ea->grfAccessPermissions = FILE_ALL_ACCESS;
    ea->grfAccessMode = SET_ACCESS;
    ea->grfInheritance = inherit;
    ea->Trustee.TrusteeForm = TRUSTEE_IS_SID;
    ea->Trustee.TrusteeType = ttype;
    ea->Trustee.ptstrName = (LPWSTR)sid;
}

uint64_t hex_mac_win_chmod_private(const uint8_t *path, uint64_t path_len) {
    wchar_t *wpath = path_arg_to_wide(path, path_len);
    if (!wpath) return 0;
    DWORD attrs = GetFileAttributesW(wpath);
    if (attrs == INVALID_FILE_ATTRIBUTES ||
        (attrs & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)) != 0) {
        free(wpath);
        return 0;
    }
    HANDLE tok = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &tok)) { free(wpath); return 0; }
    DWORD tu_len = 0;
    (void)GetTokenInformation(tok, TokenUser, NULL, 0, &tu_len);
    TOKEN_USER *tu = tu_len > 0 ? (TOKEN_USER *)malloc((size_t)tu_len) : NULL;
    bool got_user = tu && GetTokenInformation(tok, TokenUser, tu, tu_len, &tu_len) && tu->User.Sid;
    CloseHandle(tok);
    _Alignas(SID) BYTE sys_sid[SECURITY_MAX_SID_SIZE];
    DWORD sys_sz = (DWORD)sizeof(sys_sid);
    if (!got_user || !CreateWellKnownSid(WinLocalSystemSid, NULL, sys_sid, &sys_sz)) {
        free(tu);
        free(wpath);
        return 0;
    }
    DWORD inherit = (attrs & FILE_ATTRIBUTE_DIRECTORY) ? SUB_CONTAINERS_AND_OBJECTS_INHERIT : NO_INHERITANCE;
    EXPLICIT_ACCESS_W ea[2];
    memset(ea, 0, sizeof(ea));
    init_sid_ea(&ea[0], tu->User.Sid, TRUSTEE_IS_USER, inherit);
    ULONG count = 1u;
    if (!EqualSid(tu->User.Sid, (PSID)sys_sid)) {
        init_sid_ea(&ea[1], (PSID)sys_sid, TRUSTEE_IS_WELL_KNOWN_GROUP, inherit);
        count = 2u;
    }
    PACL dacl = NULL;
    DWORD err = SetEntriesInAclW(count, ea, NULL, &dacl);
    if (err == ERROR_SUCCESS && dacl) {
        err = SetNamedSecurityInfoW(wpath, SE_FILE_OBJECT,
                                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                                    NULL, NULL, dacl, NULL);
        LocalFree(dacl);
    }
    free(tu);
    free(wpath);
    return err == ERROR_SUCCESS ? 1u : 0u;
}

// ---- Common Item file dialogs (IFileOpenDialog / IFileSaveDialog, STA-safe) ----

typedef struct {
    uint64_t       mode;
    const wchar_t *title;
    const wchar_t *def_name;
    const wchar_t *filter_spec;
    const wchar_t *first_ext;
    uint8_t       *out;
    uint64_t       out_cap;
    uint64_t       written;
} FileDlgReq;

static void build_ext_filter(const uint8_t *csv, uint64_t csv_len,
                             wchar_t *spec, size_t spec_cap,
                             wchar_t *first_ext, size_t first_cap) {
    spec[0] = L'\0';
    first_ext[0] = L'\0';
    if (!csv || csv_len == 0 || csv_len > 1024u) return;
    size_t pos = 0;
    uint64_t i = 0;
    while (i < csv_len) {
        while (i < csv_len && (csv[i] == ' ' || csv[i] == '\t' || csv[i] == ',' || csv[i] == '.')) i++;
        uint64_t start = i;
        bool valid = true;
        while (i < csv_len && csv[i] != ',' && csv[i] != ' ' && csv[i] != '\t') {
            uint8_t b = csv[i++];
            if (!((b >= 'a' && b <= 'z') || (b >= 'A' && b <= 'Z') ||
                  (b >= '0' && b <= '9') || b == '_' || b == '-')) valid = false;
        }
        uint64_t elen = i - start;
        while (i < csv_len && csv[i] != ',') {
            if (csv[i] != ' ' && csv[i] != '\t') valid = false;
            i++;
        }
        size_t need = (pos > 0 ? 1u : 0u) + 2u + (size_t)elen;
        if (!valid || elen == 0 || elen > 16u || pos + need + 1u > spec_cap) continue;
        if (pos > 0) spec[pos++] = L';';
        spec[pos++] = L'*';
        spec[pos++] = L'.';
        for (uint64_t k = 0; k < elen; k++) spec[pos++] = (wchar_t)csv[start + k];
        spec[pos] = L'\0';
        if (first_ext[0] == L'\0' && (size_t)elen + 1u <= first_cap) {
            for (uint64_t k = 0; k < elen; k++) first_ext[k] = (wchar_t)csv[start + k];
            first_ext[elen] = L'\0';
        }
    }
}

static void run_file_dialog_sta(FileDlgReq *req) {
    const CLSID *clsid = (req->mode == 2u) ? &CLSID_FileSaveDialog : &CLSID_FileOpenDialog;
    IFileDialog *dlg = NULL;
    if (FAILED(CoCreateInstance(clsid, NULL, CLSCTX_INPROC_SERVER, &IID_IFileDialog, (void **)&dlg)) || !dlg) return;

    FILEOPENDIALOGOPTIONS opts = 0;
    if (SUCCEEDED(IFileDialog_GetOptions(dlg, &opts))) {
        opts |= FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST;
        if (req->mode == 0u) opts |= FOS_FILEMUSTEXIST;
        else if (req->mode == 1u) opts |= FOS_PICKFOLDERS;
        else opts |= FOS_OVERWRITEPROMPT;
        (void)IFileDialog_SetOptions(dlg, opts);
    }
    if (req->title && req->title[0] != L'\0') (void)IFileDialog_SetTitle(dlg, req->title);
    if (req->def_name && req->def_name[0] != L'\0') (void)IFileDialog_SetFileName(dlg, req->def_name);
    if (req->mode != 1u && req->filter_spec[0] != L'\0') {
        COMDLG_FILTERSPEC specs[2] = {
            { L"Supported files", req->filter_spec },
            { L"All files", L"*.*" },
        };
        if (SUCCEEDED(IFileDialog_SetFileTypes(dlg, 2u, specs))) (void)IFileDialog_SetFileTypeIndex(dlg, 1u);
        if (req->mode == 2u && req->first_ext[0] != L'\0') (void)IFileDialog_SetDefaultExtension(dlg, req->first_ext);
    }

    // Only parent to an own window on this same thread so the MTA helper thread cannot deadlock.
    HWND owner = hx_win_find_own_hwnd(HX_BLOOD_UI_CLASS, NULL, L"Blood Hex HUD");
    if (owner && GetWindowThreadProcessId(owner, NULL) != GetCurrentThreadId()) owner = NULL;

    IShellItem *item = NULL;
    if (SUCCEEDED(IFileDialog_Show(dlg, owner)) && SUCCEEDED(IFileDialog_GetResult(dlg, &item)) && item) {
        PWSTR wres = NULL;
        if (SUCCEEDED(IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &wres)) && wres) {
            char *u8 = hx_wide_to_utf8(wres);
            CoTaskMemFree(wres);
            size_t len = u8 ? strlen(u8) : 0u;
            if (len > 0 && (uint64_t)len < req->out_cap) {
                memcpy(req->out, u8, len);
                req->out[len] = '\0';
                req->written = (uint64_t)len;
            }
            free(u8);
        }
        IShellItem_Release(item);
    }
    IFileDialog_Release(dlg);
}

static DWORD WINAPI file_dialog_sta_thread(LPVOID param) {
    if (SUCCEEDED(CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE))) {
        run_file_dialog_sta((FileDlgReq *)param);
        CoUninitialize();
    }
    return 0;
}

uint64_t hex_mac_win_file_dialog(uint64_t mode,
                                 const uint8_t *title, uint64_t title_len,
                                 const uint8_t *def_name, uint64_t def_name_len,
                                 const uint8_t *exts_csv, uint64_t exts_len,
                                 uint8_t *out, uint64_t out_cap) {
    if (mode > 2u || !out || out_cap < 2u) return 0;
    if (title_len > 512u || def_name_len > 512u || exts_len > 1024u) return 0;
    wchar_t *wtitle = title_len > 0 ? hx_utf8_to_wide(title, title_len) : NULL;
    wchar_t *wdef = def_name_len > 0 ? hx_utf8_to_wide(def_name, def_name_len) : NULL;
    if ((title_len > 0 && !wtitle) || (def_name_len > 0 && !wdef)) {
        free(wtitle); free(wdef); return 0;
    }
    wchar_t spec[1024], first_ext[32];
    build_ext_filter(exts_csv, exts_len, spec, 1024u, first_ext, 32u);
    FileDlgReq req = { mode, wtitle, wdef, spec, first_ext, out, out_cap, 0 };
    HRESULT chr = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    if (SUCCEEDED(chr)) {
        run_file_dialog_sta(&req);
        CoUninitialize();
    } else if (chr == RPC_E_CHANGED_MODE) {
        HANDLE th = CreateThread(NULL, 0, file_dialog_sta_thread, &req, 0, NULL);
        if (th) { (void)WaitForSingleObject(th, INFINITE); CloseHandle(th); }
    }
    free(wtitle);
    free(wdef);
    return req.written;
}

uint64_t hex_mac_win_show_error_dialog(const uint8_t *title, uint64_t title_len,
                                       const uint8_t *body, uint64_t body_len) {
    if (!title || !body || title_len == 0 || body_len == 0) return 0;
    if (title_len > 4096u || body_len > 4096u) return 0;
    if (memchr(title, 0, (size_t)title_len) || memchr(body, 0, (size_t)body_len)) return 0;
    wchar_t no_dlg[8];
    DWORD env_len = GetEnvironmentVariableW(L"BLOOD_HEX_NO_DIALOG", no_dlg, 8u);
    if (env_len == 1u && no_dlg[0] == L'1') return 0;
    HWINSTA winsta = GetProcessWindowStation();
    USEROBJECTFLAGS uoi;
    memset(&uoi, 0, sizeof(uoi));
    if (!winsta || !GetUserObjectInformationW(winsta, UOI_FLAGS, &uoi, (DWORD)sizeof(uoi), NULL)) {
        return 0;
    }
    if ((uoi.dwFlags & WSF_VISIBLE) == 0) return 0;
    wchar_t *wtitle = hx_utf8_to_wide(title, title_len);
    wchar_t *wbody = hx_utf8_to_wide(body, body_len);
    if (!wtitle || !wbody) {
        free(wtitle);
        free(wbody);
        return 0;
    }
    int rc = MessageBoxW(NULL, wbody, wtitle, MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST);
    free(wtitle);
    free(wbody);
    return rc != 0 ? 1u : 0u;
}

// ---- Detached relaunch, byte-0 LockFileEx, atomic replace, reparse ----

static wchar_t *build_relaunch_cmdline(const wchar_t *wexe, const wchar_t *wargs) {
    size_t elen = wcslen(wexe);
    size_t alen = wargs ? wcslen(wargs) : 0u;
    wchar_t *cmd = (wchar_t *)malloc((elen + 3u + (alen > 0 ? 1u + alen : 0u)) * sizeof(wchar_t));
    if (!cmd) return NULL;
    size_t pos = 0;
    cmd[pos++] = L'"';
    memcpy(cmd + pos, wexe, elen * sizeof(wchar_t));
    pos += elen;
    cmd[pos++] = L'"';
    if (alen > 0) {
        cmd[pos++] = L' ';
        memcpy(cmd + pos, wargs, alen * sizeof(wchar_t));
        pos += alen;
    }
    cmd[pos] = L'\0';
    return cmd;
}

static bool spawn_relaunch_flags(const wchar_t *wexe, const wchar_t *wargs, DWORD flags) {
    wchar_t *cmd = build_relaunch_cmdline(wexe, wargs);
    if (!cmd) return false;
    STARTUPINFOW si = { .cb = (DWORD)sizeof(STARTUPINFOW) };
    PROCESS_INFORMATION pi = { 0 };
    BOOL ok = CreateProcessW(wexe, cmd, NULL, NULL, FALSE, flags, NULL, NULL, &si, &pi);
    free(cmd);
    if (!ok) return false;
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    return true;
}

uint64_t hex_mac_win_relaunch(const uint8_t *exe_path, uint64_t exe_len,
                              const uint8_t *args, uint64_t args_len) {
    if (!exe_path || exe_len == 0 || exe_len > HX_SHELL_MAX_PATH_BYTES) return 0;
    if (args_len > HX_SHELL_MAX_ARGS_BYTES || (args_len > 0 && !args)) return 0;
    wchar_t *wexe = hx_utf8_to_wide(exe_path, exe_len);
    if (!wexe || wcschr(wexe, L'"') != NULL) { free(wexe); return 0; }
    wchar_t *wargs = args_len > 0 ? hx_utf8_to_wide(args, args_len) : NULL;
    if (args_len > 0 && !wargs) { free(wexe); return 0; }
    // Never combine DETACHED_PROCESS with CREATE_NO_WINDOW (Windows ignores CREATE_NO_WINDOW
    // and breaks console-less helpers such as Windows PowerShell 5.1).
    const DWORD base_flags = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
    bool ok = spawn_relaunch_flags(wexe, wargs, base_flags | CREATE_BREAKAWAY_FROM_JOB) ||
              spawn_relaunch_flags(wexe, wargs, base_flags);
    free(wargs);
    free(wexe);
    return ok ? 1u : 0u;
}

uint64_t hex_mac_win_lock_try(const uint8_t *path, uint64_t path_len) {
    wchar_t *wpath = path_arg_to_wide(path, path_len);
    if (!wpath) return UINT64_MAX;
    HANDLE h = CreateFileW(wpath, GENERIC_READ | GENERIC_WRITE,
                           FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                           NULL, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, NULL);
    free(wpath);
    if (h == INVALID_HANDLE_VALUE || h == NULL) return UINT64_MAX;
    OVERLAPPED ov = { 0 };
    if (!LockFileEx(h, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY, 0, 1u, 0, &ov)) {
        DWORD err = GetLastError();
        CloseHandle(h);
        return err == ERROR_LOCK_VIOLATION ? 0u : UINT64_MAX;
    }
    return (uint64_t)(uintptr_t)h;
}

void hex_mac_win_lock_release(uint64_t handle) {
    if (handle == 0 || handle == UINT64_MAX) return;
    HANDLE h = (HANDLE)(uintptr_t)handle;
    OVERLAPPED ov = { 0 };
    (void)UnlockFileEx(h, 0, 1u, 0, &ov);
    (void)CloseHandle(h);
}

static uint64_t unix_epoch_ns(void) {
    FILETIME ft;
    GetSystemTimePreciseAsFileTime(&ft);
    uint64_t ticks = ((uint64_t)ft.dwHighDateTime << 32) | (uint64_t)ft.dwLowDateTime;
    return ticks > HX_SHELL_EPOCH_DIFF ? (ticks - HX_SHELL_EPOCH_DIFF) * 100uLL : hex_mac_now_ns();
}

uint64_t hex_mac_win_replace_file(const uint8_t *src, uint64_t src_len,
                                  const uint8_t *dst, uint64_t dst_len,
                                  uint64_t set_aside_on_busy) {
    wchar_t *wsrc = path_arg_to_wide(src, src_len);
    wchar_t *wdst = path_arg_to_wide(dst, dst_len);
    if (!wsrc || !wdst) { free(wsrc); free(wdst); return 0; }
    static const uint64_t kBackoffMs[7] = { 5u, 10u, 15u, 20u, 30u, 40u, 50u };
    DWORD last_err = 0;
    for (size_t attempt = 0; attempt <= 7u; attempt++) {
        if (MoveFileExW(wsrc, wdst, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
            free(wsrc); free(wdst); return 1u;
        }
        last_err = GetLastError();
        if (last_err != ERROR_ACCESS_DENIED && last_err != ERROR_SHARING_VIOLATION) break;
        if (attempt < 7u) hex_mac_sleep_ms(kBackoffMs[attempt]);
    }
    uint64_t ok = 0;
    if (set_aside_on_busy != 0 &&
        (last_err == ERROR_ACCESS_DENIED || last_err == ERROR_SHARING_VIOLATION)) {
        size_t acap = wcslen(wdst) + 64u;
        wchar_t *aside = (wchar_t *)malloc(acap * sizeof(wchar_t));
        if (aside) {
            int n = _snwprintf(aside, acap, L"%ls.%llu.set-aside", wdst, (unsigned long long)unix_epoch_ns());
            if (n > 0 && (size_t)n < acap && MoveFileExW(wdst, aside, MOVEFILE_WRITE_THROUGH)) {
                if (MoveFileExW(wsrc, wdst, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) ok = 1u;
                else (void)MoveFileExW(aside, wdst, MOVEFILE_REPLACE_EXISTING);
            }
            free(aside);
        }
    }
    free(wsrc);
    free(wdst);
    return ok;
}

uint64_t hex_mac_win_is_reparse(const uint8_t *path, uint64_t path_len) {
    wchar_t *wpath = path_arg_to_wide(path, path_len);
    if (!wpath) return 0;
    DWORD attrs = GetFileAttributesW(wpath);
    free(wpath);
    return (attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0) ? 1u : 0u;
}
