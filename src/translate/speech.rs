//! macOS speech for translated text through `translate_speech.swift`.
//!
//! The bridge runs AVSpeechSynthesizer on the main queue and reports only
//! completion or failure to `super::speech_finished`.

use std::ffi::{CString, c_char};

unsafe extern "C" {
    fn hex_translate_speech_play(
        id: u64,
        text: *const c_char,
        language: *const c_char,
        finished: extern "C" fn(u64, bool),
    );
    fn hex_translate_speech_stop();
}

extern "C" fn finished(id: u64, success: bool) {
    super::speech_finished(id, success);
}

/// Speaks `text` with the installed voice for `language`, replacing any
/// current speech. Reports the outcome asynchronously through
/// `super::speech_finished`.
pub(super) fn play(id: u64, text: &str, language: &str) {
    let text = CString::new(text).unwrap_or_default();
    let language = CString::new(language).unwrap_or_default();
    // SAFETY: Both strings are valid NUL-terminated C strings for the duration
    // of the call, and `finished` has the C callback ABI the bridge expects.
    unsafe {
        hex_translate_speech_play(id, text.as_ptr(), language.as_ptr(), finished);
    }
}

/// Stops any speech and reports its cancellation asynchronously.
pub(super) fn stop() {
    // SAFETY: The bridge takes no arguments and dispatches its own work.
    unsafe { hex_translate_speech_stop() };
}
