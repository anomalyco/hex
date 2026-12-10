//! Keeps Hex's monitor-sized overlays (Annotate's ink, recording dims, and
//! picker) from counting as full-screen apps. The shell treats any topmost
//! window covering a whole monitor as one, even a click-through layered
//! window: while it shows, the auto-hidden taskbar stops revealing in front
//! and notifications are held back (#3616). The documented `NonRudeHWND`
//! property, set before the window's first show, opts a window out
//! (`ITaskbarList2::MarkFullscreenWindow`'s remarks).

use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM};

/// The property's global atom, added once for the process. Naming the
/// property by atom keeps each window made from adding a reference to it
/// that its destruction would leave behind.
fn non_rude_atom() -> u16 {
    static ATOM: OnceLock<u16> = OnceLock::new();
    *ATOM.get_or_init(|| {
        let name: Vec<u16> = "NonRudeHWND\0".encode_utf16().collect();
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the
        // call.
        unsafe { windows_sys::Win32::System::DataExchange::GlobalAddAtomW(name.as_ptr()) }
    })
}

/// Marks this thread's top-level windows titled `title` as not full-screen.
/// Call it from an overlay's `on_created`, which runs on the thread that made
/// the window, before it first shows.
pub(crate) fn mark_overlay(title: &str) {
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GetWindowTextLengthW, GetWindowTextW, SetPropW,
    };

    struct Search {
        title: Vec<u16>,
        atom: u16,
    }

    unsafe extern "system" fn mark(window: HWND, search: LPARAM) -> i32 {
        // SAFETY: `mark_overlay` passes the address of its own `Search`,
        // which outlives the enumeration.
        let search = unsafe { &*(search as *const Search) };
        // SAFETY: the handle came from EnumThreadWindows; the buffer holds
        // `length + 1` UTF-16 units, the most GetWindowTextW writes.
        let length = unsafe { GetWindowTextLengthW(window) };
        if length <= 0 || length as usize != search.title.len() {
            return 1;
        }
        let mut buffer = vec![0_u16; length as usize + 1];
        // SAFETY: as above.
        let read = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
        if read > 0 && buffer[..read as usize] == search.title[..] {
            // SAFETY: the window belongs to this thread and is alive; the
            // property is named by its global atom (`MAKEINTATOM`) and holds
            // TRUE, not a handle anything frees. Windows drops it with the
            // window.
            unsafe {
                SetPropW(
                    window,
                    std::ptr::without_provenance(usize::from(search.atom)),
                    std::ptr::without_provenance_mut(1),
                );
            }
        }
        1
    }

    let atom = non_rude_atom();
    if atom == 0 {
        return;
    }
    let search = Search {
        title: title.encode_utf16().collect(),
        atom,
    };
    // SAFETY: `mark` only reads `search`, which outlives the call, and sets
    // a property on windows this thread owns.
    unsafe {
        EnumThreadWindows(
            GetCurrentThreadId(),
            Some(mark),
            (&raw const search) as LPARAM,
        );
    }
}
