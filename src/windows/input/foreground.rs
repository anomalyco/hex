//! What the watchdog needs to know about the window in front when input
//! reaches the session but not Hex's low-level hooks.
//!
//! Windows does not call a low-level hook for input going to a window of a
//! higher integrity level than the hook's own (UIPI): an app run as
//! administrator, Task Manager, an installer. `GetLastInputInfo` still
//! counts that input, so to the watchdog it looks like a dead hook, and a
//! fresh install cannot help. The hooks start hearing input again once a
//! window Hex can see comes to the front, and that foreground change
//! re-arms them anyway (`rearm`).
//!
//! Only a token Hex can read and that says elevated, with Hex itself known
//! not to be, counts as such a window. A token Windows will not show Hex
//! proves nothing: anti-cheat handle stripping, protected processes, and
//! another account's windows at Hex's own level refuse it too, and a
//! raw-input game behind one may have silenced the hooks (#1901), which
//! only the watchdog's re-arm recovers.
//!
//! The log keeps only the executable's file name, never its path or the
//! window's title.

use std::ffi::c_void;
use std::ptr;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Whether a process runs elevated, as far as Hex can tell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Elevation {
    Elevated,
    NotElevated,
    /// Windows refused to show Hex the process's token. Logged, but no
    /// evidence of more rights (see the module docs).
    Refused,
    /// The process could not be inspected at all.
    Unknown,
}

impl Elevation {
    /// The log field's value.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Elevated => "yes",
            Self::NotElevated => "no",
            Self::Refused => "refused",
            Self::Unknown => "unknown",
        }
    }
}

/// The window in front, for the watchdog's log and its re-arm decision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Foreground {
    /// The executable's file name, or `None` with no foreground window (a
    /// secure desktop, say) or an unreadable process.
    pub app: Option<String>,
    pub elevation: Elevation,
}

impl Foreground {
    /// Reads the window in front now, opening its process once for both
    /// the name and the elevation.
    pub(super) fn read() -> Self {
        let unknown = Self {
            app: None,
            elevation: Elevation::Unknown,
        };
        let window = unsafe { GetForegroundWindow() };
        if window.is_null() {
            return unknown;
        }
        let mut pid = 0_u32;
        // SAFETY: `window` is a window handle and `pid` a live u32.
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
        }
        if pid == 0 {
            return unknown;
        }
        // SAFETY: a plain query; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return unknown;
        }
        // SAFETY: `process` is live with query access until it is closed.
        let read = unsafe {
            Self {
                app: image_name(process),
                elevation: process_elevation(process),
            }
        };
        unsafe {
            CloseHandle(process);
        }
        read
    }
}

/// Whether Hex itself runs elevated, read once: it cannot change while the
/// process runs.
pub(super) fn hex_elevation() -> Elevation {
    static HEX: OnceLock<Elevation> = OnceLock::new();
    // SAFETY: the pseudo-handle of the current process needs no closing.
    *HEX.get_or_init(|| unsafe { process_elevation(GetCurrentProcess()) })
}

/// Whether Windows surely keeps the foreground's input from Hex's hooks:
/// its token says elevated and Hex's says not. Anything less certain
/// re-arms, since a needless re-arm is cheap and a wrong skip leaves the
/// shortcut dead.
pub(super) fn blocks_hooks(foreground: Elevation, hex: Elevation) -> bool {
    foreground == Elevation::Elevated && hex == Elevation::NotElevated
}

/// The file name of `process`'s executable.
///
/// # Safety
///
/// `process` must be a live process handle with query access.
unsafe fn image_name(process: HANDLE) -> Option<String> {
    let mut buffer = [0_u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the caller's live handle; `buffer` holds `length` units.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length) };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buffer[..length as usize]);
    let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Reads `process`'s elevation from its token.
///
/// # Safety
///
/// `process` must be a live process handle with query access.
unsafe fn process_elevation(process: HANDLE) -> Elevation {
    let mut token: HANDLE = ptr::null_mut();
    // SAFETY: the caller's live handle, and `token` is a live out pointer.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return if unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
            Elevation::Refused
        } else {
            Elevation::Unknown
        };
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut length = 0_u32;
    // SAFETY: `elevation` is a live TOKEN_ELEVATION of the size given, and
    // `token` is closed right after.
    let read = unsafe {
        let read = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        CloseHandle(token);
        read
    };
    if read == 0 {
        Elevation::Unknown
    } else if elevation.TokenIsElevated != 0 {
        Elevation::Elevated
    } else {
        Elevation::NotElevated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_readable_elevated_window_over_a_plain_hex_skips_the_rearm() {
        use Elevation::*;
        assert!(blocks_hooks(Elevated, NotElevated));
        // A refused token proves no extra rights: an anti-cheat game behind
        // one may have silenced the hooks, and only a re-arm recovers them.
        assert!(!blocks_hooks(Refused, NotElevated));
        assert!(!blocks_hooks(Unknown, NotElevated));
        assert!(!blocks_hooks(NotElevated, NotElevated));
        // Hex's own elevation must be known to be plain.
        assert!(!blocks_hooks(Elevated, Unknown));
        assert!(!blocks_hooks(Elevated, Refused));
        // An elevated Hex hears elevated windows too.
        assert!(!blocks_hooks(Elevated, Elevated));
    }
}
