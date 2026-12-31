//! Labs › Transcribe meetings again: a finished meeting's saved WAV tracks
//! run through the final pass once more, in a language the person picks,
//! and the transcript it replaces is kept in one Previous slot they can
//! restore (#1153, #1593).
//!
//! The run borrows the dictation engine's loaded model between dictations,
//! as the final pass does, and passes the language for each chunk, so it
//! never loads a second copy. Nothing on disk changes until it succeeds:
//! a cancel, a failure, or quitting leaves the meeting as it was. It holds
//! the notes claim for the whole run, so summaries, line deletions, renames,
//! Delete, and both expiries wait for it.
//!
//! The swap clears what was generated from the old lines, as deleting lines
//! does (notes, provisional title, chapters), keeps them with the old
//! transcript in `previous/`, and rewrites the exported Markdown only while
//! it is still the copy Hex wrote. Restoring swaps the two back.
//!
//! A meeting whose final pass failed has no transcript to replace: a run
//! publishes its first one, exports the Markdown, and marks it finished,
//! keeping the live chapters and title (#3817).

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use color_eyre::eyre::{Result, eyre};
use serde::{Deserialize, Serialize};

use super::delete::plausible_id;
use super::notes::InProgress;
use super::transcript::Counters;
use super::{
    Chapter, FINAL_PENDING_FILE, MeetingManifest, MeetingNotes, MeetingStatus, Speakers,
    TranscriptEntry, display_title, final_transcript_exists, has_recorded_audio, meeting_is_active,
    notes_file, read_manifest, read_ndjson, root, set_owner_only, sync_directory, write_manifest,
};

/// The folder beside the transcript that keeps the one it replaced.
const PREVIOUS: &str = "previous";
/// What `previous/` keeps besides the transcript files.
const STATE: &str = "state.json";

/// Why a run or a restore did not start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refusal {
    /// Labs › Transcribe meetings again is off, or Meetings is.
    Off,
    Unknown,
    /// A meeting is recording; the live call keeps the model.
    Recording,
    /// Another meeting is being transcribed again.
    Running,
    /// Hex is writing notes, editing, or finishing this meeting.
    Busy,
    /// Only a finished or failed meeting can be transcribed again, and
    /// only a finished one restored.
    NotFinished,
    /// Its WAV tracks are gone (Keep audio, or never recorded).
    NoAudio,
    /// The speech model does not take that language.
    Language,
    /// The speech model is not installed.
    Model,
    /// Restore: nothing was replaced yet.
    NoPrevious,
    /// Cancel: no run for this meeting.
    NotRunning,
}

impl Refusal {
    /// The `/control` error code.
    pub fn code(self) -> &'static str {
        match self {
            Self::Off => "disabled",
            Self::Unknown => "not-found",
            Self::Recording | Self::Running | Self::Busy => "busy",
            Self::NotFinished => "meeting-not-finished",
            Self::NoAudio => "meeting-audio-gone",
            Self::Language => "invalid-value",
            Self::Model => "not-installed",
            Self::NoPrevious => "no-previous-transcript",
            Self::NotRunning => "not-running",
        }
    }

    /// What the person reads in the Meetings pane and the CLI.
    pub fn message(self) -> &'static str {
        match self {
            Self::Off => "Turn on Labs › Transcribe meetings again first",
            Self::Unknown => "No meeting has that id",
            Self::Recording => "Stop the recording before transcribing a meeting again",
            Self::Running => "Another meeting is being transcribed again",
            Self::Busy => "Hex is still working on this meeting",
            Self::NotFinished => {
                "Only a finished or failed meeting can be transcribed again, and only a finished one restored"
            }
            Self::NoAudio => {
                "This meeting's audio is gone. Keep audio in Meetings › Settings decides how long it stays"
            }
            Self::Language => "The speech model doesn't take that language",
            Self::Model => "The speech model isn't installed",
            Self::NoPrevious => "This meeting has no previous transcript",
            Self::NotRunning => "This meeting isn't being transcribed again",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for Refusal {}

/// A run under way, or how the last one for a meeting failed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Progress {
    /// Milliseconds of audio transcribed, and in all; 0 total until known.
    Running {
        done_ms: u64,
        total_ms: u64,
    },
    Failed(String),
}

struct Job {
    id: String,
    cancel: Arc<AtomicBool>,
    counters: Arc<Counters>,
}

/// The one run at a time, so a long call never doubles the engine's queue.
static JOB: Mutex<Option<Job>> = Mutex::new(None);
/// The last failure for each meeting, until it is run again or dismissed.
static FAILED: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// What the Meetings pane asks of this module.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Request {
    Start {
        id: String,
        language: Option<String>,
    },
    Cancel(String),
    Restore(String),
    Dismiss(String),
}

/// Performs `request` for the Meetings pane, answering a refusal in the
/// person's words. A Cancel that came too late is no refusal there.
pub fn perform(request: Request) -> Result<(), String> {
    match perform_typed(request) {
        Ok(()) | Err(Refusal::NotRunning) => Ok(()),
        Err(refusal) => Err(refusal.message().to_string()),
    }
}

/// Performs `request`, answering its refusal.
pub fn perform_typed(request: Request) -> Result<(), Refusal> {
    match request {
        Request::Start { id, language } => start(&id, language),
        Request::Cancel(id) => cancel(&id).then_some(()).ok_or(Refusal::NotRunning),
        Request::Restore(id) => restore(&id).map(|_| ()),
        Request::Dismiss(id) => {
            dismiss(&id);
            Ok(())
        }
    }
}

/// Whether the lab is on and Meetings can run.
pub fn available() -> bool {
    crate::labs::meeting_retranscribe() && crate::app_settings::meetings_enabled()
}

/// The languages a run can choose for `model`, dictation's: Auto when it
/// detects the language, then the ones it supports. `None` when it takes no
/// hint, so it hears the language itself.
pub fn choices_for(
    model: crate::transcription::models::TranscriptionModelId,
) -> Option<Vec<&'static str>> {
    let model = crate::transcription::models::definition(model);
    let choices = model.language_choices();
    (model.accepts_language_hint && choices.len() > 1).then_some(choices)
}

/// Meeting `id`'s run, or its last failure.
pub fn progress(id: &str) -> Option<Progress> {
    if let Some(job) = lock(&JOB).as_ref().filter(|job| job.id == id) {
        let (done_ms, total_ms) = job.counters.snapshot().unwrap_or_default();
        return Some(Progress::Running { done_ms, total_ms });
    }
    lock(&FAILED).get(id).cloned().map(Progress::Failed)
}

/// Forgets meeting `id`'s last failure once it was read.
pub fn dismiss(id: &str) {
    lock(&FAILED).remove(id);
}

/// Stops meeting `id`'s run at its next chunk. Returns whether one ran.
pub fn cancel(id: &str) -> bool {
    lock(&JOB)
        .as_ref()
        .filter(|job| job.id == id)
        .inspect(|job| job.cancel.store(true, Ordering::Release))
        .is_some()
}

/// Whether meeting `id` keeps a transcript it can restore.
pub fn has_previous(directory: &Path) -> bool {
    directory.join(PREVIOUS).join(STATE).is_file()
}

/// Starts transcribing finished or failed meeting `id` again on a worker, in
/// `language` (a code from [`choices_for`]) or dictation's own.
/// Returns once it is under way; [`progress`] follows it.
pub fn start(id: &str, language: Option<String>) -> Result<(), Refusal> {
    if !available() {
        return Err(Refusal::Off);
    }
    let (_, mut selection) = crate::app_settings::transcription_selection();
    if let Some(language) = &language {
        if !choices_for(selection.model).is_some_and(|choices| choices.contains(&language.as_str()))
        {
            return Err(Refusal::Language);
        }
        selection.language.clone_from(language);
    }
    let model = crate::transcription::models::validate(&selection).map_err(|_| Refusal::Model)?;
    if !crate::transcription::models::is_installed(&model, &selection.language) {
        return Err(Refusal::Model);
    }
    if super::recording() {
        return Err(Refusal::Recording);
    }
    let root = root().map_err(|_| Refusal::Unknown)?;
    let mut job = lock(&JOB);
    if job.is_some() {
        return Err(Refusal::Running);
    }
    let (held, manifest) = claim(&root, id, Claim::Run)?;
    if manifest.audio_removed_at_ms.is_some() || !has_recorded_audio(&manifest) {
        return Err(Refusal::NoAudio);
    }
    let directory = root.join(id);
    if [&manifest.system, &manifest.microphone]
        .iter()
        .any(|track| track.samples > 0 && !directory.join(&track.file).is_file())
    {
        return Err(Refusal::NoAudio);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let counters = Arc::new(Counters::default());
    let worker = (cancel.clone(), counters.clone(), id.to_string());
    lock(&FAILED).remove(id);
    // Published before the worker exists: it clears the slot when it ends,
    // which waits for this guard.
    *job = Some(Job {
        id: id.to_string(),
        cancel,
        counters,
    });
    let spawned = std::thread::Builder::new()
        .name("meeting-transcribe-again".into())
        .spawn(move || {
            let (cancel, counters, id) = worker;
            let summarize = manifest.notes.is_some() || manifest.status == MeetingStatus::Failed;
            let result = run(&directory, &selection, language, counters, &cancel);
            drop(held);
            *lock(&JOB) = None;
            match result {
                Ok(_) => {
                    tracing::info!(meeting = id, "transcribed a meeting again");
                    if summarize && super::notes_wanted() {
                        super::spawn_summary(id, |_| {});
                    }
                }
                Err(_) if cancel.load(Ordering::Acquire) => {
                    tracing::info!(meeting = id, "cancelled transcribing a meeting again");
                }
                Err(error) => {
                    tracing::warn!(%error, meeting = id, "could not transcribe a meeting again");
                    lock(&FAILED).insert(id, format!("{error:#}"));
                }
            }
        });
    if spawned.is_err() {
        *job = None;
        return Err(Refusal::Busy);
    }
    Ok(())
}

/// Swaps meeting `id`'s transcript with the one it replaced, so the one
/// shown now becomes Previous.
pub fn restore(id: &str) -> Result<MeetingManifest, Refusal> {
    if !available() {
        return Err(Refusal::Off);
    }
    let root = root().map_err(|_| Refusal::Unknown)?;
    if lock(&JOB).as_ref().is_some_and(|job| job.id == id) {
        return Err(Refusal::Busy);
    }
    let (_claim, mut manifest) = claim(&root, id, Claim::Restore)?;
    let directory = root.join(id);
    if !has_previous(&directory) {
        return Err(Refusal::NoPrevious);
    }
    match restore_in(&directory, &mut manifest) {
        Ok(()) => Ok(manifest),
        Err(error) => {
            tracing::warn!(%error, meeting = id, "could not restore a previous transcript");
            Err(Refusal::Busy)
        }
    }
}

/// Swaps `previous/` back in, keeping the transcript shown now there.
fn restore_in(directory: &Path, manifest: &mut MeetingManifest) -> Result<()> {
    let previous = directory.join(PREVIOUS);
    let state: TranscriptState = serde_json::from_slice(&fs::read(previous.join(STATE))?)?;
    let entries = read_ndjson::<TranscriptEntry>(&previous.join("transcript.ndjson"))?;
    swap(directory, manifest, &entries, state)
}

/// What a claim is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Claim {
    /// Transcribing again: a finished meeting, or one whose final pass
    /// failed.
    Run,
    /// Restoring the previous transcript: only a finished meeting.
    Restore,
}

/// The notes claim and the manifest of finished (or, for a run, failed)
/// meeting `id`, idle in every process.
fn claim(root: &Path, id: &str, purpose: Claim) -> Result<(InProgress, MeetingManifest), Refusal> {
    if !plausible_id(id) {
        return Err(Refusal::Unknown);
    }
    let directory = root.join(id);
    if !directory.join("manifest.json").is_file() {
        return Err(Refusal::Unknown);
    }
    let claim = InProgress::claim(id).ok_or(Refusal::Busy)?;
    let manifest = read_manifest(&directory).map_err(|_| Refusal::Unknown)?;
    match meeting_is_active(&directory) {
        Some(false) => {}
        Some(true) if manifest.status.is_active() => return Err(Refusal::NotFinished),
        _ => return Err(Refusal::Busy),
    }
    if directory.join(FINAL_PENDING_FILE).exists() {
        return Err(Refusal::NotFinished);
    }
    let finished =
        manifest.status == MeetingStatus::Complete && final_transcript_exists(&directory);
    let failed = purpose == Claim::Run && manifest.status == MeetingStatus::Failed;
    if !finished && !failed {
        return Err(Refusal::NotFinished);
    }
    Ok((claim, manifest))
}

fn run(
    directory: &Path,
    selection: &crate::transcription::models::TranscriptionSelection,
    language: Option<String>,
    counters: Arc<Counters>,
    cancel: &AtomicBool,
) -> Result<MeetingManifest> {
    let manifest = read_manifest(directory)?;
    let fresh = super::transcript::transcribe_again(
        directory,
        &manifest,
        selection,
        language.clone(),
        counters,
        cancel,
    )?;
    if cancel.load(Ordering::Acquire) {
        return Err(eyre!("cancelled"));
    }
    let mut manifest = read_manifest(directory)?;
    let mut named = manifest.clone();
    // Naming adds its own warning to the new transcript's.
    named.warnings = fresh.warnings;
    let entries = super::speakers::name_transcript_timed(
        directory,
        &mut named,
        fresh.entries,
        &fresh.words,
        None,
    );
    if manifest.status == MeetingStatus::Failed {
        manifest.transcript_language = language;
        manifest.speakers = named.speakers;
        manifest.warnings = named.warnings;
        manifest.echo_suppressed_utterances = fresh.echo_suppressed;
        recover(directory, &mut manifest, &entries)?;
        return Ok(manifest);
    }
    let state = TranscriptState {
        language,
        speakers: named.speakers,
        diarizer_version: named.diarizer_version,
        warnings: named.warnings,
        echo_suppressed_utterances: fresh.echo_suppressed,
        ..TranscriptState::default()
    };
    swap(directory, &mut manifest, &entries, state)?;
    Ok(manifest)
}

/// What belongs to one transcript besides its lines: what was generated
/// from them, and how they were made.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct TranscriptState {
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    notes: Option<MeetingNotes>,
    #[serde(default)]
    notes_error: Option<String>,
    #[serde(default)]
    provisional_title: Option<String>,
    #[serde(default)]
    chapters: Vec<Chapter>,
    #[serde(default)]
    chapters_refined: bool,
    #[serde(default)]
    speakers: Speakers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    diarizer_version: Option<u8>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default)]
    echo_suppressed_utterances: u64,
}

impl TranscriptState {
    fn of(manifest: &MeetingManifest) -> Self {
        Self {
            language: manifest.transcript_language.clone(),
            notes: manifest.notes.clone(),
            notes_error: manifest.notes_error.clone(),
            provisional_title: manifest.provisional_title.clone(),
            chapters: manifest.chapters.clone(),
            chapters_refined: manifest.chapters_refined,
            speakers: manifest.speakers.clone(),
            diarizer_version: manifest.diarizer_version,
            warnings: manifest.warnings.clone(),
            echo_suppressed_utterances: manifest.echo_suppressed_utterances,
        }
    }

    fn apply(self, manifest: &mut MeetingManifest) {
        manifest.transcript_language = self.language;
        manifest.notes = self.notes;
        manifest.notes_error = self.notes_error;
        manifest.provisional_title = self.provisional_title;
        manifest.chapters = self.chapters;
        manifest.chapters_refined = self.chapters_refined;
        manifest.speakers = self.speakers;
        manifest.diarizer_version = self.diarizer_version;
        manifest.warnings = self.warnings;
        manifest.echo_suppressed_utterances = self.echo_suppressed_utterances;
    }
}

/// Keeps the published transcript in `previous/`, then publishes `entries`
/// with `incoming`, refreshing the exported Markdown and notes file.
fn swap(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: &[TranscriptEntry],
    incoming: TranscriptState,
) -> Result<()> {
    keep_previous(directory, &TranscriptState::of(manifest))?;
    let previous_title = display_title(manifest);
    incoming.apply(manifest);
    // As a line deletion does: the cleared manifest goes down first, so a
    // crash never leaves notes that describe lines no longer shown.
    write_manifest(directory, manifest)?;
    super::publish_transcript_files(directory, manifest, entries)?;
    let had_export = manifest
        .export_path
        .as_ref()
        .is_some_and(|path| path.exists());
    match super::notes::rewrite_export_transcript(manifest, entries) {
        Ok(()) if had_export => manifest.export_error = None,
        Ok(()) => {}
        Err(error) => {
            tracing::warn!(%error, meeting = manifest.id, "could not update meeting Markdown");
            manifest.export_error = Some(error.to_string());
        }
    }
    let title = display_title(manifest);
    if title != previous_title {
        super::export_name::rename_to_title(
            manifest,
            &title,
            crate::app_settings::meeting_descriptive_filenames(),
        );
    }
    notes_file::refresh(manifest);
    write_manifest(directory, manifest)
}

/// Publishes the first transcript of a meeting whose final pass failed, as
/// a successful final pass would, marks it finished, and tells
/// `GET /meetings/events` so. Its live chapters and title stay: they came
/// from the call, not from a transcript. A retry with no speech is kept: the
/// person asked for it, so it never goes to the Trash.
fn recover(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: &[TranscriptEntry],
) -> Result<()> {
    recover_to(
        &crate::app_settings::meeting_output_folder(),
        directory,
        manifest,
        entries,
        super::finished_events::publish,
    )
}

/// [`recover`], exporting into `folder` and announcing through `finished`.
fn recover_to(
    folder: &Path,
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: &[TranscriptEntry],
    finished: impl FnOnce(&str),
) -> Result<()> {
    super::publish_transcript_files(directory, manifest, entries)?;
    super::export_final_markdown_to(folder, manifest, entries);
    manifest.status = MeetingStatus::Complete;
    manifest.error = None;
    notes_file::refresh(manifest);
    write_manifest(directory, manifest)?;
    finished(&manifest.id);
    Ok(())
}

/// Copies the published transcript and `state` into `previous/`, replacing
/// what it held only once the new copy is complete.
fn keep_previous(directory: &Path, state: &TranscriptState) -> Result<()> {
    let staging = directory.join("previous.tmp");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir(&staging)?;
    set_owner_only(&staging, true)?;
    for file in ["transcript.ndjson", "transcript.md"] {
        let source = directory.join(file);
        if source.exists() {
            fs::copy(&source, staging.join(file))?;
            set_owner_only(&staging.join(file), false)?;
        }
    }
    crate::durable::write_private(&staging.join(STATE), &serde_json::to_vec_pretty(state)?)?;
    sync_directory(&staging)?;
    let previous = directory.join(PREVIOUS);
    if previous.exists() {
        fs::remove_dir_all(&previous)?;
    }
    fs::rename(&staging, &previous)?;
    sync_directory(directory)?;
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
#[path = "retranscribe_tests.rs"]
mod tests;
