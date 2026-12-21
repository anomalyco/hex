//! Plans, events, adapters traits and the delivery report.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::artifact::{ArtifactId, ArtifactKind, FileLease, TempStore};
use super::super::recording::sources::Sources;
use crate::app_settings::{ScreenshotDestination, ScreenshotSettings};
use crate::capture_host::ClipPresented;
use crate::history::captures::{
    CaptureKind, CaptureWord, RecordingSourceAccess, RecordingSourceDraft,
};
use crate::rune_ui::screenshot_thumbnail::editor::clip::{DirectRecordingPreview, Word};
use crate::rune_ui::screenshot_thumbnail::{Recording, Taken};

/// What a still capture does after it has been taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StillPlan {
    /// Legacy dev Copy only: image bytes alone, no file, card or archive.
    pub(crate) legacy_copy_only: bool,
    pub(crate) save: bool,
    pub(crate) copy: bool,
    pub(crate) quick_access: bool,
    pub(crate) destination: DestinationChoice,
    pub(crate) history: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DestinationChoice {
    None,
    Markup,
    Pin,
}

impl StillPlan {
    pub(crate) fn from_settings(settings: &ScreenshotSettings) -> Self {
        if settings.copy_only {
            return Self {
                legacy_copy_only: true,
                save: false,
                copy: true,
                quick_access: false,
                destination: DestinationChoice::None,
                history: false,
            };
        }
        Self {
            legacy_copy_only: false,
            save: settings.save_file,
            copy: settings.copy_file,
            quick_access: settings.quick_access,
            destination: match settings.destination {
                ScreenshotDestination::None => DestinationChoice::None,
                ScreenshotDestination::Markup => DestinationChoice::Markup,
                ScreenshotDestination::Pin => DestinationChoice::Pin,
            },
            history: settings.history_enabled,
        }
    }

    pub(crate) fn any_action(&self) -> bool {
        self.save
            || self.copy
            || self.quick_access
            || self.destination != DestinationChoice::None
            || self.history
    }

    /// Whether any requested action needs a file URL after export failed or
    /// was not asked for.
    pub(crate) fn needs_backing_after_save(&self) -> bool {
        !self.legacy_copy_only
            && (self.copy
                || self.quick_access
                || matches!(self.destination, DestinationChoice::Pin))
    }

    pub(crate) fn needs_preview(&self) -> bool {
        self.quick_access || self.history || self.save
    }
}

/// What a recording does after it has been muxed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MoviePlan {
    pub(crate) save: bool,
    pub(crate) copy: bool,
    pub(crate) quick_access: bool,
    pub(crate) open_editor: bool,
}

impl MoviePlan {
    pub(crate) fn from_settings(settings: &ScreenshotSettings) -> Self {
        Self {
            save: settings.record_save_file,
            copy: settings.record_copy_file,
            quick_access: settings.record_quick_access,
            open_editor: settings.record_open_editor,
        }
    }

    pub(crate) fn any_action(&self) -> bool {
        self.save || self.copy || self.quick_access || self.open_editor
    }
}

/// Where a still card flies from and rests on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct StillPlacement {
    pub(crate) display_id: Option<u32>,
    pub(crate) screen: (f32, f32),
    pub(crate) capture: Option<[f32; 4]>,
}

/// Where a still or movie can be put on the clipboard.
pub(crate) trait Clipboard {
    fn change_count(&self) -> i64;
    fn copy_still(&self, bytes: &[u8], file: Option<&Path>) -> anyhow::Result<()>;
    fn copy_file(&self, path: &Path) -> anyhow::Result<()>;
}

/// Presentation side effects. Every event carries the artifact ID so pin,
/// editor, card and history can never create a second capture.
pub(crate) trait Presenter {
    fn show_card(&self, event: CardEvent) -> bool;
    fn open_markup(&self, id: &ArtifactId, bytes: &[u8]) -> anyhow::Result<()>;
    fn open_pin(&self, id: &ArtifactId, path: PathBuf, lease: Option<FileLease>) -> bool;
    #[allow(
        clippy::too_many_arguments,
        reason = "the presenter handoff carries the movie, preview, leases and completion"
    )]
    fn open_movie_editor(
        &self,
        id: &ArtifactId,
        path: PathBuf,
        words: Vec<Word>,
        preview: Option<DirectRecordingPreview>,
        lease: Option<FileLease>,
        sources: Option<Arc<Sources>>,
        on_presented: Option<ClipPresented>,
    ) -> bool;
    fn notice(&self, _text: &'static str) {}
    fn error_tone(&self) {}
}

/// Card payload handed to the quick-access overlay. `lease` is Some only
/// when the backing is a private temporary; J stores it in the card guard
/// (covering card, drag, copy and editor overflow). `sources` is an
/// independent private source lease for recordings, passed through the
/// existing opaque card/editor guard even when the movie itself is durable.
pub(crate) struct CardEvent {
    pub(crate) id: ArtifactId,
    pub(crate) kind: ArtifactKind,
    pub(crate) taken: Taken,
    pub(crate) recording: Option<Recording>,
    pub(crate) lease: Option<FileLease>,
    pub(crate) sources: Option<Arc<Sources>>,
}

#[derive(Clone, Debug)]
pub(crate) struct Preview {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

pub(crate) struct LegacyRecord {
    pub(crate) kind: CaptureKind,
    pub(crate) file: PathBuf,
    pub(crate) size: [u32; 2],
    pub(crate) duration_ms: u64,
    pub(crate) timed: Vec<CaptureWord>,
    pub(crate) preview: Preview,
}

/// Durable legacy history creation receipt. Private recording sources are
/// retained only after this succeeds, linked by the non-reversible key.
pub(crate) struct LegacyReceipt {
    pub(crate) history_key: String,
}

/// Private opt-in archive request. F owns the archive writer; recordings
/// are excluded from this archive. The original bytes are the same encoded
/// bytes used for export/copy, never a second encode.
#[derive(Clone, Debug)]
pub(crate) struct ArchiveRecord {
    pub(crate) id: ArtifactId,
    pub(crate) at_ms: u64,
    pub(crate) bytes: Vec<u8>,
    pub(crate) extension: &'static str,
    pub(crate) preview: Preview,
}

/// History events. Legacy registration runs only for durable user exports
/// (never private temporaries or archive paths). The private archive runs
/// whenever history is enabled, independent of whether a card is shown.
pub(crate) trait HistorySink {
    /// Records durable legacy history. Recordings return a receipt once the
    /// row exists so private audio is archived only for durable recordings.
    fn record_legacy(&self, record: LegacyRecord) -> Option<LegacyReceipt>;
    fn archive_private(&self, record: ArchiveRecord) -> anyhow::Result<()>;
    /// Retains raw recording sources through the same effective opt-in
    /// history policy as private stills. Returns `None` when history is off.
    fn archive_recording(
        &self,
        draft: RecordingSourceDraft,
    ) -> anyhow::Result<Option<RecordingSourceAccess>>;
}

/// Everything the runner needs, injectable for tests.
pub(crate) struct Runtime<'a> {
    pub(crate) temp: Option<&'a TempStore>,
    pub(crate) clipboard: &'a dyn Clipboard,
    pub(crate) presenter: &'a dyn Presenter,
    pub(crate) history: &'a dyn HistorySink,
    pub(crate) watch_clipboard: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum DeliveryAction {
    Save,
    Copy,
    QuickAccess,
    History,
    Markup,
    Pin,
    MovieEditor,
}

impl DeliveryAction {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Copy => "copy",
            Self::QuickAccess => "quick_access",
            Self::History => "history",
            Self::Markup => "markup",
            Self::Pin => "pin",
            Self::MovieEditor => "movie_editor",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActionFailure {
    pub(crate) action: DeliveryAction,
}

#[derive(Clone, Debug)]
pub(crate) struct DeliveryReport {
    pub(crate) artifact_id: ArtifactId,
    pub(crate) kind: ArtifactKind,
    /// The user export, when saving succeeded.
    pub(crate) export: Option<PathBuf>,
    /// The file copy, card and pin used: the export, or a private temporary.
    pub(crate) backing: Option<PathBuf>,
    pub(crate) attempted: Vec<DeliveryAction>,
    pub(crate) succeeded: Vec<DeliveryAction>,
    pub(crate) failures: Vec<ActionFailure>,
    pub(crate) mux_failed: bool,
    /// A required private source handoff failed; keep staging for recovery.
    pub(crate) source_handoff_failed: bool,
    /// A durable legacy recording history row exists for `export`.
    pub(crate) history_recorded: bool,
}

impl DeliveryReport {
    pub(crate) fn new(artifact_id: ArtifactId, kind: ArtifactKind) -> Self {
        Self {
            artifact_id,
            kind,
            export: None,
            backing: None,
            attempted: Vec::new(),
            succeeded: Vec::new(),
            failures: Vec::new(),
            mux_failed: false,
            source_handoff_failed: false,
            history_recorded: false,
        }
    }

    pub(crate) fn attempt(&mut self, action: DeliveryAction) {
        self.attempted.push(action);
    }

    pub(crate) fn succeed(&mut self, action: DeliveryAction) {
        self.succeeded.push(action);
    }

    pub(crate) fn fail(&mut self, action: DeliveryAction) {
        self.failures.push(ActionFailure { action });
    }

    /// True when at least one action was requested and none succeeded.
    pub(crate) fn all_failed(&self) -> bool {
        !self.attempted.is_empty() && self.succeeded.is_empty()
    }

    pub(crate) fn succeeded(&self, action: DeliveryAction) -> bool {
        self.succeeded.contains(&action)
    }

    #[cfg(test)]
    pub(crate) fn failure(&self, action: DeliveryAction) -> Option<DeliveryAction> {
        self.failures
            .iter()
            .find(|failure| failure.action == action)
            .map(|failure| failure.action)
    }

    /// Comma-separated static action codes only; safe for logs and errors.
    pub(crate) fn failed_actions(&self) -> String {
        self.failures
            .iter()
            .map(|failure| failure.action.id())
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// What the movie producer reports after writing the final movie.
/// `mux_failed` means the silent fallback was written. `audible_inputs` is
/// `Some` when the audio mux ran and reports which candidate indices it laid
/// in; silent candidates not listed are dropped from retained sources.
#[derive(Clone, Debug, Default)]
pub(crate) struct MovieWrite {
    pub(crate) mux_failed: bool,
    pub(crate) audible_inputs: Option<Vec<usize>>,
}

/// The first-frame card data for a delivered movie.
pub(crate) struct MoviePoster {
    pub(crate) taken: Taken,
    pub(crate) duration_ms: u64,
    /// Final file length in bytes, when it is a readable regular file.
    pub(crate) bytes: Option<u64>,
    /// Audio tracks the media probe found in the final file.
    pub(crate) audio_tracks: u32,
}
