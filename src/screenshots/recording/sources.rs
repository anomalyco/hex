//! Private ownership of raw recording sources (microphone and system audio)
//! with their movie-relative offsets.
//!
//! Sources exist only:
//! - while effective private history retains a durable recording-history row,
//!   owned by the capture-history archive and cleaned by its
//!   retention/remove/clear/disable lifecycle, or
//! - while a Quick Access card, video editor, or export holds an independent
//!   owner-only temporary lease, even when the movie itself is a durable user
//!   export.
//!
//! Clipboard holds only know the movie temporary's `FileLease`; source leases
//! live in a different artifact directory, so a pasted temporary movie never
//! extends raw-source lifetime. Lookup is by the movie's stable file identity.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::history::captures::{
    RecordingIdentity, RecordingOpenedSource, RecordingSourceAccess, RecordingSourceDraft,
    RecordingSourceInput, RecordingSourceKind,
};

use super::super::artifact::{ArtifactId, ArtifactKind, FileLease, TempStore};
use super::super::save;

/// Which raw audio track a source file contains.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceKind {
    Mic,
    System,
}

/// One privately owned recording source and its signed movie-relative offset
/// in milliseconds (positive delays audio, negative starts before the movie).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SourceFile {
    pub(crate) file: PathBuf,
    pub(crate) kind: SourceKind,
    pub(crate) offset_ms: i64,
}

/// Sources together with the lease that keeps their private files alive.
/// Clone the returned `Arc<Sources>` into editor/export work; dropping the
/// last copy releases a temporary source lease immediately.
pub(crate) struct Sources {
    pub(crate) files: Vec<SourceFile>,
    _owner: SourceOwner,
}

impl Sources {
    pub(crate) fn files(&self) -> &[SourceFile] {
        &self.files
    }

    fn from_archive(access: RecordingSourceAccess) -> Self {
        let RecordingSourceAccess { files, lease } = access;
        let files = files
            .into_iter()
            .map(|file: RecordingOpenedSource| SourceFile {
                file: file.path,
                kind: source_kind(file.kind),
                offset_ms: file.offset_ms,
            })
            .collect();
        Self {
            files,
            _owner: SourceOwner::Archived { _lease: lease },
        }
    }
}

enum SourceOwner {
    Temporary {
        _lease: FileLease,
    },
    Archived {
        _lease: crate::history::captures::RecordingSourceLease,
    },
}

/// Outcome of trying to preserve a delivered recording's raw sources.
pub(crate) struct Preserved {
    pub(crate) sources: Option<Arc<Sources>>,
    /// True when private retention or a needed live lease could not be
    /// secured; callers must keep the staging bundle for failure recovery.
    pub(crate) failed: bool,
}

impl Preserved {
    pub(crate) fn none() -> Self {
        Self {
            sources: None,
            failed: false,
        }
    }
}

/// Both effective Labs gates must be active on macOS for source preservation.
pub(crate) fn enabled() -> bool {
    cfg!(all(target_os = "macos", hex_capture))
        && crate::labs::screenshots()
        && crate::labs::screen_recording()
}

/// Looks up privately held sources for the movie at `movie` using its stable
/// file identity. Both effective Labs gates are checked before the in-memory
/// registry or archive, so an off Lab hides even active sources. An in-memory
/// lease (card/editor/export) wins and survives history being disabled while
/// the Labs stay on; when none is live, effective private history may open
/// retained archive sources with an independent reader lease. Never matches a
/// replaced/renamed file.
pub(crate) fn lookup(movie: &Path) -> Option<Arc<Sources>> {
    if !enabled() {
        return None;
    }
    let identity = RecordingIdentity::read(movie)?;
    if let Some(sources) = registered(identity) {
        return Some(sources);
    }
    match crate::history::captures::archive_open_recording(identity) {
        Ok(Some(access)) => {
            let sources = Arc::new(Sources::from_archive(access));
            register(identity, &sources);
            Some(sources)
        }
        Ok(None) => None,
        Err(error) => {
            tracing::warn!(%error, "could not open private recording sources");
            None
        }
    }
}

#[cfg(test)]
pub(crate) fn lookup_registered(movie: &Path) -> Option<Arc<Sources>> {
    let identity = RecordingIdentity::read(movie)?;
    registered(identity)
}

/// Preserves extracted sources for a delivered movie. Only a durable legacy
/// recording-history receipt (`history_key`) may archive an owner-only copy;
/// temporary/other movies never leave private audio in the archive. An
/// independent temporary source lease is created only for a live Quick Access
/// card or editor (`live`), even when the movie backing is a durable export.
#[expect(
    clippy::too_many_arguments,
    reason = "delivery handoff carries the movie, optional durable-history link, and live lease context"
)]
pub(crate) fn preserve(
    temp: Option<&TempStore>,
    capture_id: &str,
    at_ms: u64,
    movie: &Path,
    inputs: &[SourceFile],
    live: bool,
    history_key: Option<&str>,
    archive: impl FnOnce(RecordingSourceDraft) -> anyhow::Result<Option<RecordingSourceAccess>>,
) -> Preserved {
    if inputs.is_empty() || (history_key.is_none() && !live) {
        return Preserved::none();
    }
    let Some(identity) = RecordingIdentity::read(movie) else {
        tracing::warn!(
            code = "recording_sources_movie_missing",
            "could not identify the recording movie for private sources"
        );
        return Preserved {
            sources: None,
            failed: true,
        };
    };
    let mut failed = false;
    if let Some(history_key) = history_key {
        let draft = RecordingSourceDraft {
            capture_id: capture_id.to_owned(),
            history_key: history_key.to_owned(),
            at_ms,
            movie: identity,
            files: inputs
                .iter()
                .map(|source| RecordingSourceInput {
                    path: source.file.clone(),
                    kind: storage_kind(source.kind),
                    offset_ms: source.offset_ms,
                })
                .collect(),
        };
        match archive(draft) {
            Ok(Some(access)) => {
                let sources = Arc::new(Sources::from_archive(access));
                return Preserved {
                    sources: Some(registered_sources(identity, movie, sources)),
                    failed: false,
                };
            }
            Ok(None) => {}
            Err(error) => {
                failed = true;
                tracing::warn!(
                    code = "recording_sources_archive_failed",
                    error = %format!("{error:#}"),
                    "could not retain recording sources privately"
                );
            }
        }
    }
    if !live {
        return Preserved {
            sources: None,
            failed,
        };
    }
    match lease_temp(temp, inputs) {
        Ok((files, lease)) => {
            let sources = Arc::new(Sources {
                files,
                _owner: SourceOwner::Temporary { _lease: lease },
            });
            Preserved {
                sources: Some(registered_sources(identity, movie, sources)),
                failed,
            }
        }
        Err(error) => {
            tracing::warn!(
                code = "recording_sources_lease_failed",
                error = %format!("{error:#}"),
                "could not lease recording sources privately"
            );
            Preserved {
                sources: None,
                failed: true,
            }
        }
    }
}

fn registered_sources(
    identity: RecordingIdentity,
    movie: &Path,
    sources: Arc<Sources>,
) -> Arc<Sources> {
    register(identity, &sources);
    super::lookup(movie).unwrap_or(sources)
}

static REGISTRY: OnceLock<Mutex<HashMap<RecordingIdentity, Weak<Sources>>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<RecordingIdentity, Weak<Sources>>> {
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn register(identity: RecordingIdentity, sources: &Arc<Sources>) {
    let mut entries = registry().lock().unwrap_or_else(|error| error.into_inner());
    entries.retain(|_, weak| weak.upgrade().is_some());
    entries.insert(identity, Arc::downgrade(sources));
}

fn registered(identity: RecordingIdentity) -> Option<Arc<Sources>> {
    let mut entries = registry().lock().unwrap_or_else(|error| error.into_inner());
    let sources = entries.get(&identity).and_then(Weak::upgrade);
    if sources.is_none() {
        entries.remove(&identity);
    }
    sources
}

fn lease_temp(
    temp: Option<&TempStore>,
    inputs: &[SourceFile],
) -> anyhow::Result<(Vec<SourceFile>, FileLease)> {
    let temp = temp.ok_or_else(|| anyhow::anyhow!("no private screenshot folder is available"))?;
    let id = ArtifactId::generate(ArtifactKind::Recording);
    let reservation = temp.reserve(&id)?;
    let mut stored = Vec::with_capacity(inputs.len());
    let mut manifest = Vec::with_capacity(inputs.len());
    for (index, input) in inputs.iter().enumerate() {
        let name = stored_name(index, input.kind, &input.file);
        let destination = reservation.path(&name)?;
        copy_owner_file(&input.file, &destination)?;
        stored.push(SourceFile {
            file: destination,
            kind: input.kind,
            offset_ms: input.offset_ms,
        });
        manifest.push(serde_json::json!({
            "name": name,
            "kind": match input.kind {
                SourceKind::Mic => "mic",
                SourceKind::System => "system",
            },
            "offset_ms": input.offset_ms,
        }));
    }
    let manifest_name = "sources.json";
    let manifest_path = reservation.path(manifest_name)?;
    let bytes = serde_json::to_vec(&serde_json::json!({
        "version": 1,
        "files": manifest,
    }))?;
    save::write_private(&manifest_path, &bytes, false)?;
    let (_manifest_file, lease) =
        reservation.finish(temp, ArtifactKind::Recording, manifest_name)?;
    Ok((stored, lease))
}

fn copy_owner_file(source: &Path, destination: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(source)?;
    if !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "recording source is not a regular file",
        ));
    }
    let mut input = fs::File::open(source)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = options.open(destination)?;
    save::restrict_to_owner(destination)?;
    io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(())
}

fn stored_name(index: usize, kind: SourceKind, source: &Path) -> String {
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 8
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| match kind {
            SourceKind::Mic => "wav".to_owned(),
            SourceKind::System => "m4a".to_owned(),
        });
    let stem = match kind {
        SourceKind::Mic => "mic",
        SourceKind::System => "system",
    };
    format!("{stem}-{index}.{extension}")
}

fn storage_kind(kind: SourceKind) -> RecordingSourceKind {
    match kind {
        SourceKind::Mic => RecordingSourceKind::Mic,
        SourceKind::System => RecordingSourceKind::System,
    }
}

fn source_kind(kind: RecordingSourceKind) -> SourceKind {
    match kind {
        RecordingSourceKind::Mic => SourceKind::Mic,
        RecordingSourceKind::System => SourceKind::System,
    }
}

/// The sound a recording kept, in mux order, with movie-relative offsets:
/// preferred non-silent microphone audio (native `mic.wav`, else the
/// manifest's microphone WAV), then each non-silent system-audio file named by
/// `capture.json`. Kept in staging until delivery hands copies off privately.
pub(super) fn from_bundle(bundle: &Path) -> Vec<SourceFile> {
    from_bundle_with(bundle, computer_audio_heard)
}

/// [`from_bundle`] with a test seam for whether computer audio holds sound.
pub(super) fn from_bundle_with(
    bundle: &Path,
    computer_heard: impl Fn(&Path) -> bool,
) -> Vec<SourceFile> {
    let read = |name: &str| -> Option<serde_json::Value> {
        serde_json::from_slice(&fs::read(bundle.join(name)).ok()?).ok()
    };
    let mut sound = Vec::new();
    let mic = scrawl_capture::bundle::read_manifest(bundle)
        .ok()
        .and_then(|m| Some((m.audio?, m.video_offset_ms as i64)))
        .or_else(|| {
            if bundle.join(scrawl_capture::bundle::MANIFEST).exists() {
                return None;
            }
            let scrawl = read("scrawl.json")?;
            let name = scrawl["audio"].as_str()?.to_owned();
            (!name.is_empty()
                && Path::new(&name)
                    .components()
                    .all(|p| matches!(p, std::path::Component::Normal(_))))
            .then(|| (name, scrawl["videoOffsetMs"].as_i64().unwrap_or(0)))
        });
    if let Some((name, offset)) = mic {
        let native_mic = bundle.join("mic.wav");
        let file = if native_mic.is_file() && heard(&native_mic) {
            Some(native_mic)
        } else {
            let fallback = bundle.join(name);
            heard(&fallback).then_some(fallback)
        };
        if let Some(file) = file {
            sound.push(SourceFile {
                file,
                kind: SourceKind::Mic,
                offset_ms: -offset,
            });
        }
    }
    if let Some(manifest) = read("capture.json")
        && let Some(video) = manifest["sources"][0]["start_ns"].as_i64()
        && let Some(files) = manifest["files"].as_array()
    {
        for entry in files {
            if entry["kind"]["type"] == "system_audio"
                && let (Some(name), Some(start)) =
                    (entry["name"].as_str(), entry["start_ns"].as_i64())
            {
                let file = bundle.join(name);
                if !computer_heard(&file) {
                    tracing::info!("left the computer's silent audio out of the recording");
                    continue;
                }
                sound.push(SourceFile {
                    file,
                    kind: SourceKind::System,
                    offset_ms: (start - video) / 1_000_000,
                });
            }
        }
    }
    sound
}

/// Whether a 16-bit WAV holds anything but silence: a capture with no
/// microphone, or one that delivered nothing, is all zeros.
pub(super) fn heard(wav: &Path) -> bool {
    louder_than(wav, 1)
}

/// The computer's audio with nothing playing, once through AAC: no sample
/// past -75 dBFS (measured takes sat at -91 dB), of 16 bits' 32768.
pub(super) const COMPUTER_SILENCE: u16 = 5;

/// Whether the computer's audio file holds anything but silence, by its
/// loudest sample. One that can't be read is kept: the mix decides.
pub(super) fn computer_audio_heard(file: &Path) -> bool {
    let wav = file.with_extension("level.wav");
    let exported = scrawl_capture::helper::export_audio(file, &wav);
    let heard = match &exported {
        Ok(()) => louder_than(&wav, COMPUTER_SILENCE),
        Err(_) => {
            tracing::warn!(
                code = "audio_level_failed",
                "could not measure the computer's audio; keeping it"
            );
            true
        }
    };
    let _ = fs::remove_file(&wav);
    heard
}

/// Whether any sample of a 16-bit WAV is further from zero than `floor`.
pub(super) fn louder_than(wav: &Path, floor: u16) -> bool {
    hound::WavReader::open(wav).is_ok_and(|mut reader| {
        reader
            .samples::<i16>()
            .any(|sample| sample.is_ok_and(|sample| sample.unsigned_abs() > floor))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "hex-recording-sources-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    fn source_inputs(base: &Path) -> (Vec<SourceFile>, PathBuf) {
        let movie = base.join("movie.mp4");
        fs::write(&movie, b"movie").unwrap();
        let mic = base.join("mic.wav");
        fs::write(&mic, b"mic-data").unwrap();
        let system = base.join("system.m4a");
        fs::write(&system, b"system-data").unwrap();
        (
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
            ],
            movie,
        )
    }

    #[test]
    fn lookup_is_by_movie_identity_and_temp_lease_removes_only_source_files() {
        let base = base("lookup");
        let store = TempStore::open(base.join("private")).unwrap();
        let (inputs, movie) = source_inputs(&base);
        let outcome = preserve(
            Some(&store),
            "rec-1",
            10,
            &movie,
            &inputs,
            true,
            None,
            |_| panic!("no archive without durable history"),
        );
        assert!(!outcome.failed);
        let sources = outcome.sources.expect("temporary source lease");
        assert_eq!(sources.files.len(), 2);
        let mic = sources
            .files
            .iter()
            .find(|file| file.kind == SourceKind::Mic)
            .unwrap();
        assert_eq!(mic.offset_ms, -140);
        let system: Vec<_> = sources
            .files
            .iter()
            .filter(|file| file.kind == SourceKind::System)
            .collect();
        assert_eq!(system.len(), 1);
        assert_eq!(system[0].offset_ms, 25);
        for file in &sources.files {
            assert!(file.file.is_file());
            assert_eq!(file.file.parent().unwrap().parent().unwrap(), store.root());
        }
        assert!(
            sources
                .files
                .iter()
                .all(|file| file.file.as_path() != movie.as_path())
        );
        let found = lookup_registered(&movie).expect("registered by movie identity");
        assert!(Arc::ptr_eq(&sources, &found));
        let source_dir = sources.files[0].file.parent().unwrap().to_path_buf();

        // A different path/identity cannot claim the same sources.
        let other = base.join("other.mp4");
        fs::write(&other, b"other").unwrap();
        assert!(lookup_registered(&other).is_none());

        // Replacing the movie changes its identity, so lookup stops matching.
        fs::remove_file(&movie).unwrap();
        fs::write(&movie, b"replaced movie").unwrap();
        assert!(lookup_registered(&movie).is_none());

        drop(found);
        assert!(lookup_registered(&movie).is_none());
        drop(sources);
        assert!(
            !source_dir.exists(),
            "last source lease removes its own directory"
        );
        assert!(movie.is_file());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn no_live_consumer_means_no_temp_copy_when_history_declines() {
        let base = base("no-live");
        let store = TempStore::open(base.join("private")).unwrap();
        let (inputs, movie) = source_inputs(&base);
        let outcome = preserve(
            Some(&store),
            "rec-2",
            10,
            &movie,
            &inputs,
            false,
            None,
            |_| panic!("no archive without durable history"),
        );
        assert!(!outcome.failed);
        assert!(outcome.sources.is_none());
        assert_eq!(
            fs::read_dir(store.root()).unwrap().count(),
            0,
            "no raw private copies without retention or a live lease"
        );
        assert!(lookup_registered(&movie).is_none());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn archived_sources_stay_without_a_temp_lease_until_archive_clear() {
        use crate::history::captures::{ArchiveRetention, RecordingSourceStore};

        let base = base("archive");
        let temp_store = TempStore::open(base.join("private")).unwrap();
        let (inputs, movie) = source_inputs(&base);
        let archive = std::cell::RefCell::new(RecordingSourceStore::open(base.join("archive")));
        let outcome = preserve(
            Some(&temp_store),
            "rec-4",
            10,
            &movie,
            &inputs,
            true,
            Some("legacy-rec-4"),
            |draft| {
                assert_eq!(draft.history_key, "legacy-rec-4");
                archive
                    .borrow_mut()
                    .put(draft, 10, ArchiveRetention::Week)
                    .map(Some)
                    .map_err(anyhow::Error::from)
            },
        );
        assert!(!outcome.failed);
        let sources = outcome.sources.expect("archive-owned sources");
        assert_eq!(
            fs::read_dir(temp_store.root()).unwrap().count(),
            0,
            "history retention uses no temporary source lease"
        );
        assert!(sources.files.iter().all(|file| file.file.is_file()));
        assert!(lookup_registered(&movie).is_some());
        drop(sources);
        assert!(inputs.iter().all(|input| input.file.is_file()));
        for entry in fs::read_dir(
            base.join("archive")
                .join("recording-sources")
                .join("entries"),
        )
        .unwrap()
        {
            assert!(entry.unwrap().path().is_dir());
        }
        assert_eq!(archive.borrow_mut().clear_all().unwrap(), 1);
        assert_eq!(
            fs::read_dir(
                base.join("archive")
                    .join("recording-sources")
                    .join("entries")
            )
            .unwrap()
            .count(),
            0
        );
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn failed_archive_falls_back_to_temp_lease_for_live_use_and_reports_failure() {
        let base = base("fallback");
        let store = TempStore::open(base.join("private")).unwrap();
        let (inputs, movie) = source_inputs(&base);
        let outcome = preserve(
            Some(&store),
            "rec-3",
            10,
            &movie,
            &inputs,
            true,
            Some("legacy-rec-3"),
            |_| anyhow::bail!("archive unavailable"),
        );
        assert!(outcome.failed, "failure keeps staging recovery available");
        let sources = outcome.sources.expect("live temp fallback");
        assert!(sources.files.iter().all(|file| file.file.is_file()));
        assert!(lookup_registered(&movie).is_some());
        drop(sources);
        assert_eq!(fs::read_dir(store.root()).unwrap().count(), 0);
        let _ = fs::remove_dir_all(base);
    }

    static SOURCE_LABS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn apply_source_labs(screenshots: bool, screen_recording: bool) {
        crate::labs::apply(&crate::app_settings::LabsSettings {
            screenshots,
            screen_recording,
            ..Default::default()
        });
    }

    struct SourceLabsReset;

    impl Drop for SourceLabsReset {
        fn drop(&mut self) {
            crate::labs::apply(&crate::app_settings::LabsSettings::default());
        }
    }

    #[test]
    fn both_labs_gate_lookup_before_the_in_memory_registry() {
        let _lock = SOURCE_LABS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let _reset = SourceLabsReset;
        apply_source_labs(false, false);
        let base = base("labs-gate");
        let store = TempStore::open(base.join("private")).unwrap();
        let (inputs, movie) = source_inputs(&base);
        let outcome = preserve(
            Some(&store),
            "rec-labs",
            10,
            &movie,
            &inputs,
            true,
            None,
            |_| panic!("no archive without durable history"),
        );
        let sources = outcome.sources.expect("temporary source lease");
        assert!(lookup(&movie).is_none(), "labs off hides the registry");
        apply_source_labs(true, false);
        assert!(lookup(&movie).is_none(), "Screenshots alone is not enough");
        apply_source_labs(false, true);
        assert!(
            lookup(&movie).is_none(),
            "Screen recording alone is not enough"
        );
        apply_source_labs(true, true);
        let found = lookup(&movie).expect("both labs expose active sources");
        assert!(Arc::ptr_eq(&sources, &found));
        drop(found);
        drop(sources);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn active_archive_sources_survive_history_disable_until_the_last_reader_drops() {
        use crate::history::captures::{ArchiveRetention, RecordingSourceStore};

        let _lock = SOURCE_LABS
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let _reset = SourceLabsReset;
        apply_source_labs(true, true);
        let base = base("history-off-live");
        let temp_store = TempStore::open(base.join("private")).unwrap();
        let (inputs, movie) = source_inputs(&base);
        let archive = std::cell::RefCell::new(RecordingSourceStore::open(base.join("archive")));
        let outcome = preserve(
            Some(&temp_store),
            "rec-5",
            10,
            &movie,
            &inputs,
            true,
            Some("legacy-rec-5"),
            |draft| {
                archive
                    .borrow_mut()
                    .put(draft, 10, ArchiveRetention::Week)
                    .map(Some)
                    .map_err(anyhow::Error::from)
            },
        );
        let sources = outcome.sources.expect("archive-owned sources");
        let files: Vec<_> = sources.files.iter().map(|file| file.file.clone()).collect();
        let movie_identity = crate::history::captures::RecordingIdentity::read(&movie).unwrap();
        assert!(lookup(&movie).is_some());
        assert_eq!(archive.borrow_mut().clear_all().unwrap(), 1);
        assert!(
            files.iter().all(|file| file.is_file()),
            "active reader keeps private files after history disables"
        );
        let still_live =
            lookup(&movie).expect("in-memory sources remain visible while labs are on");
        assert!(Arc::ptr_eq(&sources, &still_live));
        assert!(
            archive
                .borrow()
                .open_by_identity(movie_identity)
                .unwrap()
                .is_none(),
            "history disabled leaves no archive entry to open"
        );
        drop(still_live);
        drop(sources);
        assert!(
            files.iter().all(|file| !file.exists()),
            "last reader drops the private source copy"
        );
        assert!(lookup_registered(&movie).is_none());
        assert!(movie.is_file(), "user export stays untouched");
        let _ = fs::remove_dir_all(base);
    }
}
