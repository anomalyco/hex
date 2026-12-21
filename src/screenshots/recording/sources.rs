//! Private ownership of raw recording sources: microphone/system audio with
//! their signed movie-relative offsets, plus separate visual assets (clean
//! video, camera, sanitized effects) under the same lease/archive entry.
//! `Sources::files()` and its `files` field stay audio-only for existing
//! editor/mux consumers; visual consumers use `Sources::visual()`.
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
    RecordingIdentity, RecordingSourceAccess, RecordingSourceDraft, RecordingSourceInput,
    RecordingSourceKind,
};

use super::super::artifact::{ArtifactId, ArtifactKind, FileLease, TempStore};
use super::super::save;

mod visual;
pub(crate) use visual::{
    ValidatedVisuals, VisualKind, VisualSourceFile, VisualSources, normalize_empty_camera,
    offset_ms_rounded,
};

/// Result of validating `effects.json` once: the clean movie's host clock
/// origin is kept even when the timeline has no visual events to bake, so
/// audio offset calculation never reparses the timeline.
#[derive(Clone, Debug)]
pub(crate) struct ValidatedEffects {
    pub(crate) clean_start_ns: u64,
    pub(crate) visuals: Option<ValidatedVisuals>,
}

/// Which raw audio track a source file contains.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceKind {
    Mic,
    System,
}

impl SourceKind {
    fn stem(self) -> &'static str {
        match self {
            Self::Mic => "mic",
            Self::System => "system",
        }
    }

    fn default_extension(self) -> &'static str {
        match self {
            Self::Mic => "wav",
            Self::System => "m4a",
        }
    }
}

/// One privately owned recording source and its signed movie-relative offset
/// in milliseconds (positive delays audio, negative starts before the movie).
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SourceFile {
    pub(crate) file: PathBuf,
    pub(crate) kind: SourceKind,
    pub(crate) offset_ms: i64,
}

/// English key for the localized finish-failure toast (`desktop::i18n::tr`).
pub(crate) const FINISH_FAILURE_NOTICE: &str = "Could not finish the recording";

/// Audio and visual sources forwarded together from recording delivery.
#[derive(Clone, Debug, Default)]
pub(crate) struct MovieSources {
    pub(crate) audio: Vec<SourceFile>,
    pub(crate) visuals: VisualSources,
    /// True for a recording HUD bundle; failed writes show the existing
    /// finish-failure toast even after the HUD has closed.
    pub(crate) notify_failure: bool,
}

/// Conversion for delivery: legacy callers pass only `Option<Vec<SourceFile>>`,
/// while recording delivery passes audio and visual sources together.
pub(crate) trait MovieSourceInputs {
    fn into_movie_sources(self) -> MovieSources;
}

impl MovieSourceInputs for Option<Vec<SourceFile>> {
    fn into_movie_sources(self) -> MovieSources {
        MovieSources {
            audio: self.unwrap_or_default(),
            visuals: VisualSources::default(),
            notify_failure: false,
        }
    }
}

impl MovieSourceInputs for MovieSources {
    fn into_movie_sources(self) -> MovieSources {
        self
    }
}

/// Sources together with the lease that keeps their private files alive.
/// Clone the returned `Arc<Sources>` into editor/export work; dropping the
/// last copy releases a temporary source lease immediately. `files` and
/// `files()` contain audio only; visual assets live in `VisualSources`.
pub(crate) struct Sources {
    pub(crate) files: Vec<SourceFile>,
    visual: VisualSources,
    _owner: SourceOwner,
}

impl Sources {
    pub(crate) fn files(&self) -> &[SourceFile] {
        &self.files
    }

    /// The recording editor/compositor reads visual layers through this,
    /// using [`VisualSources::file`] or [`VisualSources::validated`].
    pub(crate) fn visual(&self) -> &VisualSources {
        &self.visual
    }

    fn from_archive(access: RecordingSourceAccess) -> Self {
        let RecordingSourceAccess { files, lease } = access;
        let mut audio = Vec::new();
        let mut visual = Vec::new();
        for file in files {
            match file.kind {
                RecordingSourceKind::Mic => audio.push(SourceFile {
                    file: file.path,
                    kind: SourceKind::Mic,
                    offset_ms: file.offset_ms,
                }),
                RecordingSourceKind::System => audio.push(SourceFile {
                    file: file.path,
                    kind: SourceKind::System,
                    offset_ms: file.offset_ms,
                }),
                RecordingSourceKind::Clean => visual.push(VisualSourceFile {
                    file: file.path,
                    kind: VisualKind::Clean,
                    offset_ms: file.offset_ms,
                }),
                RecordingSourceKind::Camera => visual.push(VisualSourceFile {
                    file: file.path,
                    kind: VisualKind::Camera,
                    offset_ms: file.offset_ms,
                }),
                RecordingSourceKind::Effects => visual.push(VisualSourceFile {
                    file: file.path,
                    kind: VisualKind::Effects,
                    offset_ms: file.offset_ms,
                }),
            }
        }
        Self {
            files: audio,
            visual: VisualSources::from_files(visual),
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

/// Preserves extracted audio sources for a delivered movie. Only a durable
/// legacy recording-history receipt (`history_key`) may archive an owner-only
/// copy; temporary/other movies never leave private sources in the archive.
/// An independent temporary source lease is created only for a live Quick
/// Access card or editor (`live`), even when the movie backing is a durable
/// export.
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
    preserve_with_visuals(
        temp,
        capture_id,
        at_ms,
        movie,
        inputs,
        &[],
        live,
        history_key,
        archive,
    )
}

/// Preserves audio and visual sources together in one existing archive/temp
/// entry. Visual kinds share the per-entry file/byte limits and lease.
#[expect(
    clippy::too_many_arguments,
    reason = "delivery handoff carries audio and visual layers beside the movie and retention context"
)]
pub(crate) fn preserve_with_visuals(
    temp: Option<&TempStore>,
    capture_id: &str,
    at_ms: u64,
    movie: &Path,
    inputs: &[SourceFile],
    visuals: &[VisualSourceFile],
    live: bool,
    history_key: Option<&str>,
    archive: impl FnOnce(RecordingSourceDraft) -> anyhow::Result<Option<RecordingSourceAccess>>,
) -> Preserved {
    if (inputs.is_empty() && visuals.is_empty()) || (history_key.is_none() && !live) {
        return Preserved::none();
    }
    if let Err(error) = visual::validate_inputs(inputs.len(), visuals) {
        tracing::warn!(
            code = "recording_sources_invalid",
            %error,
            "refused invalid private recording sources"
        );
        return Preserved {
            sources: None,
            failed: true,
        };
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
        let files = inputs
            .iter()
            .map(|source| RecordingSourceInput {
                path: source.file.clone(),
                kind: storage_kind(source.kind),
                offset_ms: source.offset_ms,
            })
            .chain(visuals.iter().map(|source| RecordingSourceInput {
                path: source.file.clone(),
                kind: source.kind.storage_kind(),
                offset_ms: source.offset_ms,
            }))
            .collect();
        let draft = RecordingSourceDraft {
            capture_id: capture_id.to_owned(),
            history_key: history_key.to_owned(),
            at_ms,
            movie: identity,
            files,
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
    match lease_temp(temp, inputs, visuals) {
        Ok((files, stored_visuals, lease)) => {
            let sources = Arc::new(Sources {
                files,
                visual: VisualSources::from_files(stored_visuals),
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
    visuals: &[VisualSourceFile],
) -> anyhow::Result<(Vec<SourceFile>, Vec<VisualSourceFile>, FileLease)> {
    let temp = temp.ok_or_else(|| anyhow::anyhow!("no private screenshot folder is available"))?;
    let id = ArtifactId::generate(ArtifactKind::Recording);
    let reservation = temp.reserve(&id)?;
    let mut stored = Vec::with_capacity(inputs.len());
    let mut stored_visuals = Vec::with_capacity(visuals.len());
    let mut manifest = Vec::with_capacity(inputs.len() + visuals.len());
    for (index, input) in inputs.iter().enumerate() {
        let name = stored_name(
            index,
            input.kind.stem(),
            input.kind.default_extension(),
            &input.file,
        );
        let destination = reservation.path(&name)?;
        copy_owner_file(&input.file, &destination)?;
        stored.push(SourceFile {
            file: destination,
            kind: input.kind,
            offset_ms: input.offset_ms,
        });
        manifest.push(manifest_entry(&name, input.kind.stem(), input.offset_ms));
    }
    for (offset, input) in visuals.iter().enumerate() {
        let index = inputs.len() + offset;
        let name = stored_name(
            index,
            input.kind.stem(),
            input.kind.default_extension(),
            &input.file,
        );
        let destination = reservation.path(&name)?;
        copy_owner_file(&input.file, &destination)?;
        stored_visuals.push(VisualSourceFile {
            file: destination,
            kind: input.kind,
            offset_ms: input.offset_ms,
        });
        manifest.push(manifest_entry(&name, input.kind.stem(), input.offset_ms));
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
    Ok((stored, stored_visuals, lease))
}

fn manifest_entry(name: &str, kind: &str, offset_ms: i64) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "kind": kind,
        "offset_ms": offset_ms,
    })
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

fn stored_name(index: usize, stem: &str, default_extension: &str, source: &Path) -> String {
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 8
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| default_extension.to_owned());
    format!("{stem}-{index}.{extension}")
}

fn storage_kind(kind: SourceKind) -> RecordingSourceKind {
    match kind {
        SourceKind::Mic => RecordingSourceKind::Mic,
        SourceKind::System => RecordingSourceKind::System,
    }
}

/// The sound a recording kept, in mux order, with movie-relative offsets:
/// preferred non-silent microphone audio (native `mic.wav`, the manifest's
/// microphone WAV, or a recording HUD bundle's `mic.wav` when no annotation
/// microphone is kept), then each non-silent legacy system-audio file named by
/// `capture.json`, or a recording HUD bundle's single padded stereo
/// `system.wav` anchored at the capture start when no legacy system file is
/// listed. HUD sidecar discovery accepts only `mic.wav` for the mic and
/// `system.wav` for the system channel, and only in a HUD bundle carrying
/// `effects.json` or `hud_audio.json`. Their signed offset prefers the HUD
/// sidecar anchor against the validated timeline's clean start (or the
/// capture video start), falling back to the existing annotation offset.
/// Kept in staging until delivery hands copies off privately.
pub(super) fn from_bundle(bundle: &Path, clean_start_ns: Option<u64>) -> Vec<SourceFile> {
    // System candidates stay for `mux_with_info(..., skip_silent = true)`:
    // the mux checks audibility in memory and reports which inputs it laid
    // in, so no `scrawl-helper audio` WAV dump is needed before muxing.
    from_bundle_impl(bundle, clean_start_ns, system_candidate, heard)
}

/// Keeps only the audio sources the mux actually laid into the movie.
/// `audible_inputs` holds the indices into the candidate list that were
/// audible; silent candidates are dropped from retained private sources.
pub(crate) fn retain_audible(audio: &mut Vec<SourceFile>, audible_inputs: &[usize]) {
    let mut index = 0;
    audio.retain(|_| {
        let keep = audible_inputs.contains(&index);
        index += 1;
        keep
    });
}

/// [`from_bundle`] with a test seam for whether computer audio holds sound.
#[cfg(test)]
pub(super) fn from_bundle_with(
    bundle: &Path,
    computer_heard: impl Fn(&Path) -> bool,
) -> Vec<SourceFile> {
    from_bundle_impl(bundle, None, &computer_heard, &computer_heard)
}

/// [`from_bundle_with`] carrying the clean movie start already validated from
/// `effects.json`, so HUD tracks keep their signed host-clock offset without
/// parsing the timeline again.
#[cfg(test)]
pub(super) fn from_bundle_with_clean_start(
    bundle: &Path,
    clean_start_ns: Option<u64>,
    computer_heard: impl Fn(&Path) -> bool,
) -> Vec<SourceFile> {
    from_bundle_impl(bundle, clean_start_ns, &computer_heard, &computer_heard)
}

fn from_bundle_impl(
    bundle: &Path,
    clean_start_ns: Option<u64>,
    computer_heard: impl Fn(&Path) -> bool,
    system_wav_heard: impl Fn(&Path) -> bool,
) -> Vec<SourceFile> {
    let read = |name: &str| -> Option<serde_json::Value> {
        serde_json::from_slice(&fs::read(bundle.join(name)).ok()?).ok()
    };
    let mut sound = Vec::new();
    let annotation = scrawl_capture::bundle::read_manifest(bundle).ok();
    let legacy = if bundle.join(scrawl_capture::bundle::MANIFEST).exists() {
        None
    } else {
        read("scrawl.json")
    };
    let capture = read("capture.json");
    let hud_audio_present = is_regular_file(&bundle.join("hud_audio.json"));
    let hud_audio = if hud_audio_present {
        read("hud_audio.json").filter(|manifest| {
            manifest["version"].as_u64() == Some(1) && manifest["files"].is_array()
        })
    } else {
        None
    };
    let hud_effects = is_regular_file(&bundle.join("effects.json"));
    let hud_bundle = hud_audio_present || hud_effects;
    let hud_track = |kind: &str, expected: &str| -> Option<PathBuf> {
        if hud_audio_present {
            let manifest = hud_audio.as_ref()?;
            let listed = manifest["files"].as_array()?.iter().any(|entry| {
                entry["kind"].as_str() == Some(kind) && entry["name"].as_str() == Some(expected)
            });
            listed.then(|| bundle.join(expected))
        } else if hud_effects {
            Some(bundle.join(expected))
        } else {
            None
        }
    };
    let video_offset = annotation
        .as_ref()
        .map(|manifest| manifest.video_offset_ms as i64)
        .or_else(|| {
            legacy
                .as_ref()
                .and_then(|scrawl| scrawl["videoOffsetMs"].as_i64())
        })
        .unwrap_or(0);
    let hud_clean_start_ns =
        clean_start_ns.or_else(|| capture.as_ref().and_then(recording_video_start_ns));
    let hud_offset_ms = hud_audio
        .as_ref()
        .and_then(|manifest| manifest["anchor_ns"].as_u64())
        .zip(hud_clean_start_ns)
        .map(|(anchor_ns, clean_start_ns)| signed_offset_ms(anchor_ns, clean_start_ns))
        .unwrap_or_else(|| video_offset.saturating_neg());

    let mut mic_added = false;
    if hud_bundle
        && let Some(file) = hud_track("mic", "mic.wav")
        && is_regular_file(&file)
        && heard(&file)
    {
        sound.push(SourceFile {
            file,
            kind: SourceKind::Mic,
            offset_ms: hud_offset_ms,
        });
        mic_added = true;
    }
    if !mic_added {
        let mic = annotation
            .as_ref()
            .and_then(|manifest| {
                manifest
                    .audio
                    .as_ref()
                    .map(|name| (name.clone(), video_offset))
            })
            .or_else(|| {
                let scrawl = legacy.as_ref()?;
                let name = scrawl["audio"].as_str()?.to_owned();
                safe_bundle_name(&name)
                    .then(|| (name, scrawl["videoOffsetMs"].as_i64().unwrap_or(0)))
            });
        if let Some((name, offset)) = mic {
            let native_mic = bundle.join("mic.wav");
            let file = if !hud_bundle && native_mic.is_file() && heard(&native_mic) {
                Some(native_mic)
            } else if hud_bundle && name == "mic.wav" {
                None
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
    }
    let mut has_legacy_system = false;
    if let Some(manifest) = capture.as_ref()
        && let Some(files) = manifest["files"].as_array()
    {
        let video = manifest["sources"][0]["start_ns"].as_i64();
        for entry in files {
            if entry["kind"]["type"] != "system_audio" {
                continue;
            }
            has_legacy_system = true;
            let (Some(name), Some(start), Some(video)) =
                (entry["name"].as_str(), entry["start_ns"].as_i64(), video)
            else {
                continue;
            };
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
    if !has_legacy_system
        && hud_bundle
        && let Some(system) = hud_track("system", "system.wav")
        && is_regular_file(&system)
        && system_wav_heard(&system)
    {
        sound.push(SourceFile {
            file: system,
            kind: SourceKind::System,
            offset_ms: hud_offset_ms,
        });
    }
    sound
}

fn recording_video_start_ns(manifest: &serde_json::Value) -> Option<u64> {
    manifest["sources"][0]["start_ns"].as_u64().or_else(|| {
        manifest["files"].as_array()?.iter().find_map(|entry| {
            if entry["name"].as_str() == Some("recording.mp4") {
                entry["start_ns"].as_u64()
            } else {
                None
            }
        })
    })
}

fn signed_offset_ms(start_ns: u64, origin_ns: u64) -> i64 {
    let millis = (i128::from(start_ns) - i128::from(origin_ns)) / 1_000_000;
    i64::try_from(millis).unwrap_or(if millis < 0 { i64::MIN } else { i64::MAX })
}

fn safe_bundle_name(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

/// Whether a 16-bit WAV holds anything but silence: a capture with no
/// microphone, or one that delivered nothing, is all zeros.
pub(super) fn heard(wav: &Path) -> bool {
    louder_than(wav, 1)
}

/// The computer's audio with nothing playing, once through AAC: no sample
/// past -75 dBFS (measured takes sat at -91 dB), of 16 bits' 32768.
#[cfg(test)]
pub(super) const COMPUTER_SILENCE: u16 = 5;

/// A regular, non-empty system-audio candidate. Whether it actually holds
/// sound is decided in memory by the mux's `skip_silent` scan and reported
/// through [`retain_audible`].
fn system_candidate(file: &Path) -> bool {
    fs::symlink_metadata(file).is_ok_and(|meta| meta.file_type().is_file() && meta.len() > 0)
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

    fn visual_inputs(base: &Path) -> Vec<VisualSourceFile> {
        let clean = base.join("clean.mp4");
        fs::write(&clean, b"clean-data").unwrap();
        let camera = base.join("camera.mov");
        fs::write(&camera, b"camera-data").unwrap();
        let effects = base.join("effects.json");
        fs::write(&effects, b"effects-data").unwrap();
        vec![
            VisualSourceFile {
                file: clean,
                kind: VisualKind::Clean,
                offset_ms: 0,
            },
            VisualSourceFile {
                file: camera,
                kind: VisualKind::Camera,
                offset_ms: -45,
            },
            VisualSourceFile {
                file: effects,
                kind: VisualKind::Effects,
                offset_ms: 0,
            },
        ]
    }

    #[test]
    fn visual_sources_share_the_temp_lease_without_entering_audio_files() {
        let base = base("visual-temp");
        let store = TempStore::open(base.join("private")).unwrap();
        let (audio, movie) = source_inputs(&base);
        let visuals = visual_inputs(&base);
        let outcome = preserve_with_visuals(
            Some(&store),
            "rec-visual-1",
            10,
            &movie,
            &audio,
            &visuals,
            true,
            None,
            |_| panic!("no archive without durable history"),
        );
        assert!(!outcome.failed);
        let sources = outcome.sources.expect("temporary source lease");
        assert_eq!(sources.files.len(), 2);
        assert!(
            sources
                .files()
                .iter()
                .all(|file| matches!(file.kind, SourceKind::Mic | SourceKind::System))
        );
        assert_eq!(sources.files[0].offset_ms, -140);
        assert_eq!(sources.files[1].offset_ms, 25);
        let stored = sources.visual().files();
        assert_eq!(stored.len(), 3);
        assert_eq!(
            stored.iter().map(|file| file.kind).collect::<Vec<_>>(),
            [VisualKind::Clean, VisualKind::Camera, VisualKind::Effects]
        );
        assert_eq!(
            stored.iter().map(|file| file.offset_ms).collect::<Vec<_>>(),
            [0, -45, 0]
        );
        assert_eq!(fs::read(&stored[0].file).unwrap(), b"clean-data");
        assert_eq!(fs::read(&stored[1].file).unwrap(), b"camera-data");
        assert_eq!(fs::read(&stored[2].file).unwrap(), b"effects-data");
        assert!(stored.iter().all(|file| file.file.is_file()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in sources
                .files
                .iter()
                .map(|file| file.file.as_path())
                .chain(stored.iter().map(|file| file.file.as_path()))
            {
                let mode = fs::metadata(file).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        }
        let directory = stored[0].file.parent().unwrap().to_path_buf();
        assert!(
            sources
                .files
                .iter()
                .all(|file| file.file.parent() == Some(directory.as_path()))
        );
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join("sources.json")).unwrap()).unwrap();
        let manifest_files = manifest["files"].as_array().unwrap();
        assert_eq!(manifest_files.len(), 5);
        assert_eq!(
            manifest_files
                .iter()
                .map(|entry| entry["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            vec!["mic", "system", "clean", "camera", "effects"]
        );
        let found = lookup_registered(&movie).expect("registered by movie identity");
        assert!(Arc::ptr_eq(&sources, &found));
        assert_eq!(found.visual().files().len(), 3);
        drop(found);
        drop(sources);
        assert!(!directory.exists());
        assert!(movie.is_file());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn invalid_visual_sources_are_rejected_before_any_copy_or_archive() {
        let base = base("visual-invalid");
        let store = TempStore::open(base.join("private")).unwrap();
        let (audio, movie) = source_inputs(&base);

        let mut duplicate = visual_inputs(&base);
        let extra = base.join("clean-2.mp4");
        fs::write(&extra, b"clean-again").unwrap();
        duplicate.push(VisualSourceFile {
            file: extra,
            kind: VisualKind::Clean,
            offset_ms: 0,
        });
        let outcome = preserve_with_visuals(
            Some(&store),
            "rec-visual-dup",
            10,
            &movie,
            &audio,
            &duplicate,
            true,
            None,
            |_| panic!("invalid visuals must not archive"),
        );
        assert!(outcome.failed);
        assert!(outcome.sources.is_none());
        assert_eq!(fs::read_dir(store.root()).unwrap().count(), 0);

        let mut bad_offset = visual_inputs(&base);
        bad_offset[0].offset_ms = 1;
        let outcome = preserve_with_visuals(
            Some(&store),
            "rec-visual-offset",
            10,
            &movie,
            &audio,
            &bad_offset,
            true,
            None,
            |_| panic!("invalid visuals must not archive"),
        );
        assert!(outcome.failed);
        assert!(outcome.sources.is_none());
        assert_eq!(fs::read_dir(store.root()).unwrap().count(), 0);

        let mut too_many = audio.clone();
        too_many.resize(14, audio[0].clone());
        let visuals = visual_inputs(&base);
        let outcome = preserve_with_visuals(
            Some(&store),
            "rec-visual-cap",
            10,
            &movie,
            &too_many,
            &visuals,
            true,
            None,
            |_| panic!("over-cap inputs must not archive"),
        );
        assert!(outcome.failed);
        assert!(outcome.sources.is_none());
        assert_eq!(fs::read_dir(store.root()).unwrap().count(), 0);
        assert!(lookup_registered(&movie).is_none());
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn visual_sources_archive_with_audio_and_keep_lease_after_clear() {
        use crate::history::captures::{ArchiveRetention, RecordingSourceStore};

        let base = base("visual-archive");
        let temp_store = TempStore::open(base.join("private")).unwrap();
        let (audio, movie) = source_inputs(&base);
        let visuals = visual_inputs(&base);
        let archive = std::cell::RefCell::new(RecordingSourceStore::open(base.join("archive")));
        let outcome = preserve_with_visuals(
            Some(&temp_store),
            "rec-visual-archive",
            10,
            &movie,
            &audio,
            &visuals,
            true,
            Some("legacy-rec-visual-archive"),
            |draft| {
                assert_eq!(draft.files.len(), 5);
                archive
                    .borrow_mut()
                    .put(draft, 10, ArchiveRetention::Week)
                    .map(Some)
                    .map_err(anyhow::Error::from)
            },
        );
        assert!(!outcome.failed);
        assert_eq!(fs::read_dir(temp_store.root()).unwrap().count(), 0);
        let sources = outcome.sources.expect("archive-owned sources");
        assert_eq!(sources.files.len(), 2);
        assert!(sources.files.iter().all(|file| file.file.is_file()));
        let stored = sources.visual().files();
        assert_eq!(stored.len(), 3);
        let files: Vec<_> = sources
            .files
            .iter()
            .map(|file| file.file.clone())
            .chain(stored.iter().map(|file| file.file.clone()))
            .collect();
        assert!(files.iter().all(|file| file.is_file()));
        assert!(lookup_registered(&movie).is_some());
        assert_eq!(archive.borrow_mut().clear_all().unwrap(), 1);
        assert!(
            files.iter().all(|file| file.is_file()),
            "active reader lease keeps archive visual and audio files alive"
        );
        assert!(
            archive
                .borrow()
                .open_by_identity(RecordingIdentity::read(&movie).unwrap())
                .unwrap()
                .is_none()
        );
        drop(sources);
        assert!(files.iter().all(|file| !file.exists()));
        assert!(movie.is_file());
        assert!(audio.iter().all(|file| file.file.is_file()));
        assert!(visuals.iter().all(|file| file.file.is_file()));
        let _ = fs::remove_dir_all(base);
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

    #[test]
    fn system_candidates_skip_empty_files_without_dumping_audio_and_filter_by_mux() {
        let base = base("system-candidates");
        let bundle = base.join("bundle");
        fs::create_dir_all(&bundle).unwrap();
        fs::write(bundle.join("empty.m4a"), b"").unwrap();
        fs::write(bundle.join("sound.m4a"), b"aac-ish").unwrap();
        fs::write(
            bundle.join("capture.json"),
            r#"{"sources":[{"start_ns":5000000000}],"files":[
                {"name":"empty.m4a","kind":{"type":"system_audio"},"start_ns":4990000000},
                {"name":"sound.m4a","kind":{"type":"system_audio"},"start_ns":4980000000}]}"#,
        )
        .unwrap();
        assert_eq!(
            from_bundle(&bundle, None),
            vec![SourceFile {
                file: bundle.join("sound.m4a"),
                kind: SourceKind::System,
                offset_ms: -20,
            }]
        );

        let mut audio = vec![
            SourceFile {
                file: bundle.join("mic.wav"),
                kind: SourceKind::Mic,
                offset_ms: 0,
            },
            SourceFile {
                file: bundle.join("sound.m4a"),
                kind: SourceKind::System,
                offset_ms: -20,
            },
        ];
        retain_audible(&mut audio, &[0]);
        assert_eq!(audio.len(), 1);
        assert_eq!(audio[0].kind, SourceKind::Mic);
        retain_audible(&mut audio, &[]);
        assert!(audio.is_empty());
        let _ = fs::remove_dir_all(base);
    }
}
