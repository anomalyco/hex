//! What the window and the menu bar ask the macOS runtime, and the shortcut
//! targets they can record, in the Linux service's vocabulary so the shared
//! panes send the same requests on every platform.

use crate::desktop::host::{DesktopAction, DesktopShortcut};
use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

/// What the window asks the runtime, in the Linux service's vocabulary so
/// the shared panes send the same requests on every platform.
#[derive(Clone, Debug)]
pub(crate) enum Request {
    /// Update actions go to the updater from the window (`rune_ui::host`).
    Desktop(#[allow(dead_code)] DesktopAction),
    /// Handled in the window (`rune_ui::host`): an AppKit event monitor.
    CaptureShortcutFor(#[allow(dead_code)] ShortcutTarget),
    CancelShortcut,
    /// Linux's service registers recorded shortcuts; on macOS the window
    /// saves them and the listener follows `settings.json`.
    #[allow(dead_code)]
    SetShortcut {
        target: ShortcutTarget,
        shortcut: DesktopShortcut,
    },
    ChooseModel {
        model: TranscriptionModelId,
        language: String,
    },
    /// The menu bar's model list: only installed models, never a download.
    SelectInstalledModel(TranscriptionModelId),
    /// The menu bar's OpenCode Console row: select Console without touching
    /// the retained local pair or starting a local preparation. Its login and
    /// saved model were checked before this request.
    SelectConsoleModel,
    /// `hex model use`: this exact selection, installed only, never a download.
    UseInstalledSelection(TranscriptionSelection),
    /// Labs › Model switch shortcut, or `hex model switch`: swap the dictation
    /// model with the saved other one, installed only, through preparation.
    SwapModel,
    /// Snapshot from the main-thread TIS observer, not a shortcut event.
    InputSourceChanged(Option<String>),
    CancelModel,
    /// The window saved `settings.json`; adopt it.
    ReloadSettings,
}

/// A shortcut the listener registers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ShortcutTarget {
    #[default]
    Dictation,
    PasteLast,
    #[cfg(hex_capture)]
    Capture,
    /// Labs › Annotate last 15 seconds shortcut.
    #[cfg(hex_capture)]
    CaptureReplay,
    RawDictation,
    Translate,
    /// Labs › Second dictation shortcut.
    SecondDictation,
    /// Labs › Model switch shortcut: swaps the dictation model with the
    /// saved other one.
    ModelSwitch,
    /// Labs › Meeting shortcut: starts or stops recording a meeting.
    Meeting,
    /// Labs › More dictation shortcuts (macOS): row `index`.
    ExtraDictation(usize),
    /// Toggle mode's cancel shortcut.
    Cancel,
    /// Opens the capture toolbar.
    Screenshot,
    /// Captures a selected area directly (dev builds).
    ScreenshotArea,
    /// Labs › Screenshots' window shortcut.
    ScreenshotWindow,
    /// Labs › Screenshots' full screen shortcut.
    ScreenshotScreen,
    /// Labs › Screenshots' history shortcut.
    ScreenshotHistory,
    /// Labs › Screenshots' record shortcut.
    ScreenshotRecord,
    /// Labs › Screenshots' text shortcut (dev builds).
    ScreenshotText,
}
