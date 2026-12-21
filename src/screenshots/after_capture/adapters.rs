//! Production adapters: system pasteboard, Rune overlays, editor, pin and
//! the history sinks.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use objc2_app_kit::NSPasteboard;

use super::super::artifact::{self, ArtifactId, FileLease};
use super::super::recording::sources::Sources;
use super::super::{history, save};
use super::runner::deliver_still;
use super::types::{
    ArchiveRecord, CardEvent, Clipboard, DeliveryReport, HistorySink, LegacyReceipt, LegacyRecord,
    Presenter, Runtime, StillPlacement,
};
use crate::app_settings::ScreenshotSettings;
use crate::capture_host::ClipPresented;
use crate::history::captures::{
    ArchiveDraft, ArchiveFormat, CaptureDraft, CaptureKind, RecordingSourceAccess,
    RecordingSourceDraft,
};
use crate::rune_ui::screenshot_thumbnail::editor::clip::{DirectRecordingPreview, Word};

/// System pasteboard adapter.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn change_count(&self) -> i64 {
        NSPasteboard::generalPasteboard().changeCount() as i64
    }

    fn copy_still(&self, bytes: &[u8], file: Option<&Path>) -> anyhow::Result<()> {
        save::copy_to(&NSPasteboard::generalPasteboard(), bytes, file)
    }

    fn copy_file(&self, path: &Path) -> anyhow::Result<()> {
        scrawl_capture::handoff::copy_file_to_clipboard(path)
    }
}

/// A specific pasteboard (a private unique one in take's tests).
pub(crate) struct BoardClipboard<'a> {
    board: &'a NSPasteboard,
}

impl<'a> BoardClipboard<'a> {
    pub(crate) fn new(board: &'a NSPasteboard) -> Self {
        Self { board }
    }
}

impl Clipboard for BoardClipboard<'_> {
    fn change_count(&self) -> i64 {
        self.board.changeCount() as i64
    }

    fn copy_still(&self, bytes: &[u8], file: Option<&Path>) -> anyhow::Result<()> {
        save::copy_to(self.board, bytes, file)
    }

    fn copy_file(&self, path: &Path) -> anyhow::Result<()> {
        save::copy_file_to(self.board, path)
    }
}

/// Combined opaque guard for the existing card/editor APIs: holds the movie
/// temporary lease, if any, plus an independent private source lease.
struct DeliveryGuard {
    _lease: Option<FileLease>,
    _sources: Option<Arc<Sources>>,
}

fn delivery_guard(
    lease: Option<FileLease>,
    sources: Option<Arc<Sources>>,
) -> Option<Arc<dyn Send + Sync>> {
    match (lease, sources) {
        (None, None) => None,
        (Some(lease), None) => Some(lease.into_guard()),
        (None, Some(sources)) => {
            let guard: Arc<dyn Send + Sync> = sources;
            Some(guard)
        }
        (Some(lease), Some(sources)) => {
            let guard: Arc<dyn Send + Sync> = Arc::new(DeliveryGuard {
                _lease: Some(lease),
                _sources: Some(sources),
            });
            Some(guard)
        }
    }
}

/// Production presenter wired to the Rune overlays, editor and pin.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SystemPresenter;

impl Presenter for SystemPresenter {
    fn show_card(&self, event: CardEvent) -> bool {
        let Some(overlays) = super::super::OVERLAYS.get() else {
            return false;
        };
        let CardEvent {
            id,
            kind,
            taken,
            recording,
            lease,
            sources,
        } = event;
        tracing::debug!(artifact = %id, kind = kind.id(), "showing screenshot card");
        match recording {
            Some(recording) => match (lease, sources) {
                (None, Some(sources)) => {
                    let guard: Arc<dyn Send + Sync> = sources;
                    overlays
                        .thumbnail
                        .show_recording_with_sources(taken, recording, guard);
                }
                (lease, sources) => match delivery_guard(lease, sources) {
                    Some(guard) => overlays
                        .thumbnail
                        .show_leased(taken, Some(recording), guard),
                    None => overlays.thumbnail.show_recording(taken, recording),
                },
            },
            None => match delivery_guard(lease, sources) {
                Some(guard) => overlays.thumbnail.show_leased(taken, None, guard),
                None => overlays.thumbnail.show(taken),
            },
        }
        true
    }

    fn open_markup(&self, _id: &ArtifactId, bytes: &[u8]) -> anyhow::Result<()> {
        // Called on the capture/recording worker, never the main thread.
        crate::rune_ui::screenshot_thumbnail::editor::open_markup(bytes)
    }

    fn open_pin(&self, _id: &ArtifactId, path: PathBuf, _lease: Option<FileLease>) -> bool {
        if !path.is_file() {
            return false;
        }
        // Pin opens the descriptor synchronously before spawning decode, so
        // the temporary may be released after this call returns.
        crate::rune_ui::screenshot_pin::open(path);
        true
    }

    fn open_movie_editor(
        &self,
        _id: &ArtifactId,
        path: PathBuf,
        words: Vec<Word>,
        preview: Option<DirectRecordingPreview>,
        lease: Option<FileLease>,
        sources: Option<Arc<Sources>>,
        on_presented: Option<ClipPresented>,
    ) -> bool {
        if !path.is_file() {
            return false;
        }
        crate::rune_ui::screenshot_thumbnail::editor::open_recording_progressive(
            path,
            words,
            preview,
            delivery_guard(lease, sources),
            on_presented,
        );
        true
    }

    fn notice(&self, text: &'static str) {
        crate::rune_ui::live_text::show_notice(
            crate::desktop::i18n::tr(text).to_owned(),
            std::time::Duration::from_millis(950),
        );
    }

    fn error_tone(&self) {
        crate::feedback::play(crate::feedback::Tone::Error);
    }
}

/// Legacy history writes through the existing bounded capture writer.
/// Private history enqueues F's worker directly with `history::enqueue_private`
/// (no card/show gate); disabling history is checked at enqueue and again by
/// the archive writer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SystemHistory;

impl HistorySink for SystemHistory {
    fn record_legacy(&self, record: LegacyRecord) -> Option<LegacyReceipt> {
        let LegacyRecord {
            kind,
            file,
            size,
            duration_ms,
            timed,
            preview,
        } = record;
        if kind == CaptureKind::Recording {
            let (width, height, small) = super::super::shrink(
                preview.width,
                preview.height,
                &preview.rgba,
                crate::history::captures::THUMB_PX,
            );
            let preview_png = save::encode(width, height, &small, 1.0).ok()?;
            let words = timed
                .iter()
                .map(|word| word.text.trim())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let draft = CaptureDraft {
                kind,
                file: file.clone(),
                size,
                duration_ms,
                words,
                timed,
                thumbnail_png: preview_png,
            };
            let id = crate::history::captures::record_durable(draft).ok()?;
            Some(LegacyReceipt {
                history_key: crate::history::captures::legacy_history_key(id, &file),
            })
        } else {
            let remembered = history::Remembered {
                kind,
                file: &file,
                size,
                duration_ms,
                timed,
            };
            history::remember(remembered, (preview.width, preview.height, &preview.rgba));
            None
        }
    }

    /// Encodes the 240 px preview and enqueues F's private archive job. The
    /// job has no card/show gate; disabling history is checked by
    /// enqueue_private at enqueue and again by the archive writer.
    fn archive_private(&self, record: ArchiveRecord) -> anyhow::Result<()> {
        let preview_png = save::encode(
            record.preview.width,
            record.preview.height,
            &record.preview.rgba,
            1.0,
        )?;
        let format = match record.extension {
            "jpg" | "jpeg" => ArchiveFormat::Jpeg,
            _ => ArchiveFormat::Png,
        };
        history::enqueue_private(ArchiveDraft {
            capture_id: record.id.as_str().to_owned(),
            at_ms: record.at_ms,
            format,
            original: record.bytes,
            preview_png,
        });
        Ok(())
    }

    fn archive_recording(
        &self,
        draft: RecordingSourceDraft,
    ) -> anyhow::Result<Option<RecordingSourceAccess>> {
        Ok(crate::history::captures::archive_put_recording(draft)?)
    }
}

static SYSTEM_CLIPBOARD: SystemClipboard = SystemClipboard;
static SYSTEM_PRESENTER: SystemPresenter = SystemPresenter;
static SYSTEM_HISTORY: SystemHistory = SystemHistory;

/// The production runtime on this thread's system pasteboard.
pub(crate) fn system_runtime() -> anyhow::Result<Runtime<'static>> {
    Ok(Runtime {
        temp: artifact::temp_store(),
        clipboard: &SYSTEM_CLIPBOARD,
        presenter: &SYSTEM_PRESENTER,
        history: &SYSTEM_HISTORY,
        watch_clipboard: true,
    })
}

/// Delivers a still to a specific pasteboard (the general board in take, a
/// private board in take's tests). A non-general board does not start the
/// system clipboard watcher; its caller reconciles it directly.
pub(crate) fn deliver_still_to_board(
    image: &capture_core::Image,
    scale: f64,
    settings: &ScreenshotSettings,
    placement: StillPlacement,
    board: &NSPasteboard,
    watch_clipboard: bool,
) -> anyhow::Result<DeliveryReport> {
    let clipboard = BoardClipboard::new(board);
    let runtime = Runtime {
        temp: artifact::temp_store(),
        clipboard: &clipboard,
        presenter: &SYSTEM_PRESENTER,
        history: &SYSTEM_HISTORY,
        watch_clipboard,
    };
    deliver_still(&runtime, image, scale, settings, placement)
}
