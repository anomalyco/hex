//! Apple Translation on macOS 26 and later, through `translate_apple.swift`.

use std::ffi::{CStr, CString, c_char};
use std::ptr;

type Completion = extern "C" fn(u64, *const c_char, i32, *const c_char);

unsafe extern "C" {
    fn hex_translate_apple_available() -> i32;
    fn hex_translate_apple_start(
        id: u64,
        text: *const c_char,
        source: *const c_char,
        target: *const c_char,
        completed: Completion,
    );
    fn hex_translate_apple_cancel();
}

pub(super) fn available() -> bool {
    // SAFETY: The bridge takes no arguments and only checks availability.
    unsafe { hex_translate_apple_available() != 0 }
}

pub(super) fn start(id: u64, text: &str, source: Option<&str>, target: &str) {
    let text = c_string_arg(text);
    let source = source.map(c_string_arg);
    let target = c_string_arg(target);
    let source = source
        .as_ref()
        .map_or(ptr::null(), |source| source.as_ptr());
    // SAFETY: All strings outlive the call, which copies them before returning,
    // and `completed` has the C callback ABI the bridge calls.
    unsafe {
        hex_translate_apple_start(id, text.as_ptr(), source, target.as_ptr(), completed);
    }
}

pub(super) fn cancel() {
    // SAFETY: The bridge takes no arguments and cancels its current task.
    unsafe { hex_translate_apple_cancel() };
}

fn c_string_arg(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}

/// The bridge always dispatches asynchronously, never on `start`'s stack.
extern "C" fn completed(id: u64, source: *const c_char, status: i32, text: *const c_char) {
    let source = string(source).unwrap_or_default();
    let result = match status {
        0 => match string(text) {
            Some(text) if !text.is_empty() => Ok(text),
            _ => Err(super::Failure::Failed),
        },
        1 => Err(super::Failure::Missing),
        2 => Err(super::Failure::Unsupported),
        3 => Err(super::Failure::UnknownLanguage),
        4 => Err(super::Failure::SameLanguage),
        _ => Err(super::Failure::Failed),
    };
    super::translated(id, source, result);
}

fn string(pointer: *const c_char) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: The bridge passes NUL-terminated UTF-8 strings valid for this call.
    Some(
        unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned(),
    )
}
