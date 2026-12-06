//! Labs › Screenshots: talking over a shot. Normal dictation shortcuts always
//! paste where the person is typing, even while a shot's editor is open; only
//! a dictation explicitly started from the editor's own microphone button
//! routes its words onto the shot.
//!
//! The listener calls [`started`], [`claim`], and [`ended`] from its own
//! thread at the dictation's start, finish, and discard or cancel.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::control::{CaptureAction, PrintReply, PrintedTranscript};
use crate::rune_ui::screenshot_thumbnail::editor;
use editor::{Listen, Talk};

/// Whether the dictation now recording talks over the open shot.
static OVER: Mutex<Option<Arc<editor::Narration>>> = Mutex::new(None);
/// Set only when the user explicitly presses the editor's microphone button,
/// so global dictation hotkeys (e.g. Option) are never hijacked.
static ARMED: AtomicBool = AtomicBool::new(false);

/// A dictation started: only claim it for the screenshot editor when the user
/// explicitly armed it from the editor's microphone button.
pub(crate) fn started() {
    if !ARMED.swap(false, Ordering::AcqRel) {
        *OVER.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return;
    }
    let request = crate::labs::screenshots().then(editor::narration).flatten();
    *OVER.lock().unwrap_or_else(|e| e.into_inner()) = request.clone();
    if let Some(request) = request {
        editor::listen(request, Listen::Recording);
    }
}

/// The dictation was discarded or cancelled: nothing lands.
pub(crate) fn ended() {
    ARMED.store(false, Ordering::Release);
    if let Some(request) = OVER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        editor::listen(request, Listen::Idle);
    }
}

/// The dictation finished: the reply that carries its words to the open
/// shot, or `None` to paste them as usual. A dropped reply (a short, silent,
/// cancelled, or failed clip) lands nothing.
pub(crate) fn claim() -> Option<PrintReply> {
    let request = OVER.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    if !editor::can_claim(&request) {
        return None;
    }
    editor::listen(request.clone(), Listen::Transcribing);
    let (reply, printed) = PrintReply::channel();
    let receiving = request.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-narration".into())
        .spawn(move || {
            let words = match printed.recv_timeout(crate::control::PRINT_WAIT) {
                Ok(PrintedTranscript::Text(words)) => Some(words),
                Ok(PrintedTranscript::Failed(error)) => {
                    tracing::warn!(%error, "the words over the screenshot failed");
                    None
                }
                _ => None,
            };
            editor::heard(receiving, words);
        });
    match spawned {
        Ok(_) => Some(reply),
        Err(error) => {
            tracing::warn!(%error, "could not wait for the words over the screenshot");
            editor::listen(request, Listen::Idle);
            None
        }
    }
}

/// The editor's microphone and Escape, through the listener as `hex
/// dictation` goes. Arms screenshot-narration capture only when starting
/// from the editor's button.
pub(crate) fn talk(talk: Talk) {
    let Some(runtime) = crate::macos_rune::runtime() else {
        return;
    };
    let action = match talk {
        Talk::Toggle => {
            let active = OVER.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            if !active {
                ARMED.store(true, Ordering::Release);
            }
            CaptureAction::Toggle
        }
        Talk::Cancel => {
            ARMED.store(false, Ordering::Release);
            CaptureAction::Cancel
        }
    };
    // The listener answers a reply nobody waits for.
    let (reply, _) = std::sync::mpsc::sync_channel(1);
    if let Err(error) = runtime.recognition(crate::recognition::RecognitionControl::Capture {
        action,
        print: None,
        raw: false,
        reply,
    }) {
        ARMED.store(false, Ordering::Release);
        tracing::warn!(%error, "could not reach the listener for the screenshot");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unarmed_global_dictation_never_hijacks_into_screenshot_editor() {
        ARMED.store(false, Ordering::Release);
        *OVER.lock().unwrap_or_else(|e| e.into_inner()) = None;
        started();
        assert!(OVER.lock().unwrap_or_else(|e| e.into_inner()).is_none());
        assert!(claim().is_none());
    }
}
