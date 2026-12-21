#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::super::artifact::{ArtifactId, ArtifactKind, ClipboardSnapshot, FileLease, TempStore};
use super::super::recording::sources::{SourceFile, SourceKind, Sources, lookup_registered};
use super::runner::{deliver_movie, deliver_movie_presenting, deliver_still};
use super::types::*;
use crate::app_settings::{ScreenshotDestination, ScreenshotSettings};
use crate::capture_host::ClipPresented;
use crate::history::captures::{CaptureKind, RecordingSourceAccess, RecordingSourceDraft};
use crate::rune_ui::screenshot_thumbnail::Taken;
use crate::rune_ui::screenshot_thumbnail::editor::clip::{DirectRecordingPreview, Word};

mod movie;
mod movie_visual;
mod still;

static NEXT: AtomicU64 = AtomicU64::new(0);

fn base(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hex-after-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup(name: &str) -> (TempStore, PathBuf) {
    let base = base(name);
    let store = TempStore::open(base.join("private")).unwrap();
    (store, base)
}

fn settings(base: &Path) -> ScreenshotSettings {
    ScreenshotSettings {
        folder: Some(base.join("exports")),
        save_file: false,
        copy_file: false,
        quick_access: false,
        destination: ScreenshotDestination::None,
        history_enabled: false,
        copy_only: false,
        record_save_file: false,
        record_copy_file: false,
        record_quick_access: false,
        record_open_editor: false,
        ..Default::default()
    }
}

fn image() -> capture_core::Image {
    let (width, height) = (8u32, 4u32);
    let rgba = (0..width * height * 4)
        .map(|n| ((n * 13 + n / 3) % 255) as u8)
        .collect();
    capture_core::Image {
        width,
        height,
        rgba,
    }
}

fn placement() -> StillPlacement {
    StillPlacement {
        display_id: Some(7),
        screen: (1440.0, 900.0),
        capture: Some([10.0, 20.0, 80.0, 40.0]),
    }
}

#[derive(Debug, PartialEq)]
enum ClipboardWrite {
    Still {
        bytes: Vec<u8>,
        file: Option<PathBuf>,
    },
    File(PathBuf),
}

struct ClipboardState {
    change_count: i64,
    writes: Vec<ClipboardWrite>,
    fail_still: bool,
    fail_file: bool,
}

impl Default for ClipboardState {
    fn default() -> Self {
        Self {
            change_count: 1,
            writes: Vec::new(),
            fail_still: false,
            fail_file: false,
        }
    }
}

#[derive(Default)]
struct FakeClipboard {
    state: Mutex<ClipboardState>,
}

impl FakeClipboard {
    fn failing_still() -> Self {
        let clipboard = Self::default();
        clipboard.lock().fail_still = true;
        clipboard
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ClipboardState> {
        self.state.lock().unwrap()
    }
}

impl Clipboard for FakeClipboard {
    fn change_count(&self) -> i64 {
        self.lock().change_count
    }

    fn copy_still(&self, bytes: &[u8], file: Option<&Path>) -> anyhow::Result<()> {
        let mut state = self.lock();
        if state.fail_still {
            anyhow::bail!("pasteboard refused the image");
        }
        state.change_count += 1;
        let file = file.map(|path| path.to_path_buf());
        state.writes.push(ClipboardWrite::Still {
            bytes: bytes.to_vec(),
            file,
        });
        Ok(())
    }

    fn copy_file(&self, path: &Path) -> anyhow::Result<()> {
        let mut state = self.lock();
        if state.fail_file {
            anyhow::bail!("pasteboard refused the file");
        }
        state.change_count += 1;
        state.writes.push(ClipboardWrite::File(path.to_path_buf()));
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
struct PinObservation {
    id: String,
    path: PathBuf,
    existed: bool,
    leased: bool,
}

struct EditorObservation {
    id: String,
    path: PathBuf,
    existed: bool,
    words: Vec<Word>,
    preview: Option<([u32; 2], f32)>,
    sources: bool,
}

#[derive(Default)]
struct PresenterState {
    cards: Vec<CardEvent>,
    markup: Vec<(String, Vec<u8>)>,
    pins: Vec<PinObservation>,
    editors: Vec<EditorObservation>,
    notices: Vec<&'static str>,
    error_tones: usize,
    held: Vec<FileLease>,
    held_sources: Vec<Arc<Sources>>,
    fail_card: bool,
    fail_markup: bool,
    fail_pin: bool,
    fail_editor: bool,
    keep_pin_leases: bool,
    keep_editor_leases: bool,
}

#[derive(Default)]
struct FakePresenter {
    state: Mutex<PresenterState>,
}

impl FakePresenter {
    fn lock(&self) -> std::sync::MutexGuard<'_, PresenterState> {
        self.state.lock().unwrap()
    }

    fn dismiss_cards(&self) {
        self.lock().cards.clear();
    }

    fn release_held(&self) {
        let mut state = self.lock();
        state.held.clear();
        state.held_sources.clear();
        state.editors.clear();
    }
}

impl Presenter for FakePresenter {
    fn show_card(&self, event: CardEvent) -> bool {
        let mut state = self.lock();
        if state.fail_card {
            return false;
        }
        state.cards.push(event);
        true
    }

    fn open_markup(&self, id: &ArtifactId, bytes: &[u8]) -> anyhow::Result<()> {
        let mut state = self.lock();
        if state.fail_markup {
            anyhow::bail!("markup editor refused the image");
        }
        state.markup.push((id.as_str().to_owned(), bytes.to_vec()));
        Ok(())
    }

    fn open_pin(&self, id: &ArtifactId, path: PathBuf, lease: Option<FileLease>) -> bool {
        let existed = path.is_file();
        let mut state = self.lock();
        if state.fail_pin {
            return false;
        }
        let leased = lease.is_some();
        let keep = state.keep_pin_leases;
        state.pins.push(PinObservation {
            id: id.as_str().to_owned(),
            path,
            existed,
            leased,
        });
        if keep && let Some(lease) = lease {
            state.held.push(lease);
        }
        true
    }

    fn open_movie_editor(
        &self,
        id: &ArtifactId,
        path: PathBuf,
        words: Vec<Word>,
        preview: Option<DirectRecordingPreview>,
        lease: Option<FileLease>,
        sources: Option<Arc<Sources>>,
        on_presented: Option<ClipPresented>,
    ) -> bool {
        let existed = path.is_file();
        let preview = preview.map(|preview| ([preview.width, preview.height], preview.scale));
        let mut state = self.lock();
        if state.fail_editor {
            drop(state);
            if let Some(on_presented) = on_presented {
                on_presented(Err("editor refused the recording".into()));
            }
            return false;
        }
        let keep = state.keep_editor_leases;
        state.editors.push(EditorObservation {
            id: id.as_str().to_owned(),
            path,
            existed,
            words,
            preview,
            sources: sources.is_some(),
        });
        if keep && let Some(lease) = lease {
            state.held.push(lease);
        }
        if keep && let Some(sources) = sources {
            state.held_sources.push(sources);
        }
        drop(state);
        if let Some(on_presented) = on_presented {
            on_presented(Ok(()));
        }
        true
    }

    fn notice(&self, text: &'static str) {
        self.lock().notices.push(text);
    }

    fn error_tone(&self) {
        self.lock().error_tones += 1;
    }
}

#[derive(Default)]
struct HistoryState {
    legacy: Vec<LegacyRecord>,
    archives: Vec<ArchiveRecord>,
    recording_drafts: Vec<RecordingSourceDraft>,
    issue_recording_receipt: bool,
    fail_legacy_recording: bool,
    fail_archive: bool,
    fail_recording: bool,
}

#[derive(Default)]
struct FakeHistory {
    state: Mutex<HistoryState>,
}

impl FakeHistory {
    fn lock(&self) -> std::sync::MutexGuard<'_, HistoryState> {
        self.state.lock().unwrap()
    }
}

impl HistorySink for FakeHistory {
    fn record_legacy(&self, record: LegacyRecord) -> Option<LegacyReceipt> {
        let mut state = self.lock();
        let legacy_id = state.legacy.len() + 1;
        let recording = record.kind == CaptureKind::Recording;
        state.legacy.push(record);
        if recording && state.issue_recording_receipt && !state.fail_legacy_recording {
            Some(LegacyReceipt {
                history_key: format!("legacy-test-{legacy_id}"),
            })
        } else {
            None
        }
    }

    fn archive_private(&self, record: ArchiveRecord) -> anyhow::Result<()> {
        let mut state = self.lock();
        if state.fail_archive {
            anyhow::bail!("archive writer refused the image");
        }
        state.archives.push(record);
        Ok(())
    }

    fn archive_recording(
        &self,
        draft: RecordingSourceDraft,
    ) -> anyhow::Result<Option<RecordingSourceAccess>> {
        let mut state = self.lock();
        state.recording_drafts.push(draft);
        if state.fail_recording {
            anyhow::bail!("archive writer refused recording sources");
        }
        Ok(None)
    }
}

fn run_still(
    temp: &TempStore,
    clipboard: &FakeClipboard,
    presenter: &FakePresenter,
    history: &FakeHistory,
    settings: &ScreenshotSettings,
) -> anyhow::Result<DeliveryReport> {
    let runtime = Runtime {
        temp: Some(temp),
        clipboard,
        presenter,
        history,
        watch_clipboard: false,
    };
    deliver_still(&runtime, &image(), 2.0, settings, placement())
}

fn words() -> Vec<Word> {
    vec![
        Word {
            t0: 0,
            t1: 120,
            text: "hello".into(),
        },
        Word {
            t0: 120,
            t1: 240,
            text: "world".into(),
        },
    ]
}

fn sample_poster(path: &Path, duration_ms: u64) -> MoviePoster {
    let bytes = std::fs::symlink_metadata(path)
        .ok()
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len());
    sample_poster_with(path, duration_ms, bytes, 0)
}

fn sample_poster_with(
    path: &Path,
    duration_ms: u64,
    bytes: Option<u64>,
    audio_tracks: u32,
) -> MoviePoster {
    MoviePoster {
        taken: Taken {
            path: path.to_path_buf(),
            width: 2,
            height: 1,
            rgba: vec![10, 20, 30, 255, 40, 50, 60, 255],
            sharp: None,
            full_size: Some([4, 2]),
            scale: 2.0,
            display_id: Some(3),
            screen: (1440.0, 900.0),
            capture: Some([1.0, 2.0, 4.0, 2.0]),
        },
        duration_ms,
        bytes,
        audio_tracks,
    }
}

fn temp_dirs(store: &TempStore) -> usize {
    std::fs::read_dir(store.root())
        .map(|entries| entries.flatten().count())
        .unwrap_or(0)
}

fn source_files(base: &Path) -> Vec<SourceFile> {
    let mic = base.join("staging-mic.wav");
    std::fs::write(&mic, b"mic").unwrap();
    let system = base.join("staging-system.m4a");
    std::fs::write(&system, b"system").unwrap();
    vec![
        SourceFile {
            file: mic,
            kind: SourceKind::Mic,
            offset_ms: -140,
        },
        SourceFile {
            file: system,
            kind: SourceKind::System,
            offset_ms: 25,
        },
    ]
}
