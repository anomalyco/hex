use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

use crate::audio::RecordedAudio;
use crate::autocrop;
use crate::capture;
use crate::handoff;
use crate::helper;
use crate::keyframes::select_keyframes;
use crate::model::{
    self, CaptureMode, DeviceInfo, InteractionEvent, Mark, RgbaFrame, ScrawlBundle, Shape, Stroke,
    TargetInfo, TranscriptData, keyframe_budget,
};
use crate::render;
use crate::sketch::{marks_of, summary_markdown};
use crate::speech_model;
use crate::transcribe;
use crate::windows;

pub fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn make_bundle_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    // Two IDs in the same millisecond (parallel tests, overlapping ingests) must still differ.
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let ms = now_epoch_ms();
    let pid = std::process::id();
    match COUNT.fetch_add(1, Ordering::Relaxed) {
        0 => format!("scrawl-{ms}-{pid:x}"),
        n => format!("scrawl-{ms}-{pid:x}-{n}"),
    }
}

/// Matches full-resolution decoded frames back to selected keyframes by timestamp (within 250ms),
/// so a single frame decode failure only leaves that one keyframe at candidate resolution.
pub(crate) fn merge_full_keyframes(
    selected: Vec<(model::Keyframe, RgbaFrame)>,
    full: Vec<RgbaFrame>,
) -> (Vec<(model::Keyframe, RgbaFrame)>, usize) {
    let mut pool: Vec<Option<RgbaFrame>> = full.into_iter().map(Some).collect();
    let mut matched = 0;
    let merged = selected
        .into_iter()
        .map(|(key, fallback)| {
            let best = pool
                .iter()
                .enumerate()
                .filter_map(|(idx, f)| f.as_ref().map(|frame| (idx, frame.t_ms.abs_diff(key.t))))
                .filter(|&(_, diff)| diff <= 250)
                .min_by_key(|&(_, diff)| diff)
                .map(|(idx, _)| idx);
            if let Some(idx) = best
                && let Some(mut full_frame) = pool[idx].take()
            {
                full_frame.t_ms = key.t;
                matched += 1;
                (key, full_frame)
            } else {
                (key, fallback)
            }
        })
        .collect();
    (merged, matched)
}

/// Per-stage timing breakdown logged on every finish (`finish timings: ...`).
#[derive(Clone, Copy, Debug, Default)]
pub struct StageTimings {
    pub started_at: Option<std::time::Instant>,
    pub stop_ms: Option<u64>,
    pub audio_ms: Option<u64>,
    pub candidates_ms: Option<u64>,
    pub transcribe_ms: Option<u64>,
}

/// Pre-rendered keyframe PNGs and a WebP sheet computed while transcription is running.
pub struct PreparedVisuals {
    pub keyframes: Vec<model::Keyframe>,
    pub autocrop: Option<model::AutocropInfo>,
    pub contact_sheet_webp: Vec<u8>,
    pub frame_pngs: Vec<(String, Vec<u8>)>,
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_visuals(
    selected: Vec<(model::Keyframe, RgbaFrame)>,
    baseline: Option<&RgbaFrame>,
    crop_settings: Option<&autocrop::Settings>,
    target: &TargetInfo,
    duration_ms: u64,
    strokes: &[Stroke],
    marks: &[Mark],
    events: &[InteractionEvent],
    activity: &windows::ActivityLog,
) -> Option<PreparedVisuals> {
    if selected.is_empty() {
        return None;
    }
    let (annotated_frames, autocrop) = autocrop::annotate_and_crop(
        selected,
        baseline,
        crop_settings,
        target,
        duration_ms,
        strokes,
        marks,
        events,
        &activity.windows,
        &activity.cursor,
    );
    let keyframes: Vec<model::Keyframe> =
        annotated_frames.iter().map(|(kf, _)| kf.clone()).collect();
    let contact_sheet = render::render_contact_sheet_for_duration(duration_ms, &annotated_frames);
    // Overlap single-threaded WebP encoding with per-frame badge stamping and PNG encoding,
    // dropping each frame buffer as soon as its PNG completes.
    let (contact_sheet_webp, frame_pngs) = std::thread::scope(|scope| {
        let workers: Vec<_> = annotated_frames
            .into_iter()
            .map(|(kf, frame)| {
                scope.spawn(move || {
                    render::encode_stamped_keyframe_png(frame, &kf)
                        .ok()
                        .map(|b| (kf.file, b))
                })
            })
            .collect();
        let sheet = crate::contact_sheet::encode(&contact_sheet).ok()?;
        let pngs = workers
            .into_iter()
            .map(|w| w.join().ok().flatten())
            .collect::<Option<Vec<_>>>()?;
        Some((sheet, pngs))
    })?;
    Some(PreparedVisuals {
        keyframes,
        autocrop,
        contact_sheet_webp,
        frame_pngs,
    })
}

/// What a source other than this Mac's screen adds to a bundle.
#[derive(Default)]
pub struct SourceExtras {
    pub source: Option<String>,
    pub device: Option<DeviceInfo>,
    /// What the recorded app said about itself: values at the start, their changes, and screens.
    pub context: std::collections::BTreeMap<String, String>,
    pub context_changes: Vec<model::ContextChange>,
    pub screens: Vec<model::ScreenSpan>,
    /// Screen mode's window and cursor log.
    pub activity: windows::ActivityLog,
    /// Time-only markers (ms); each becomes a `Flag` mark with keyframe priority.
    pub flags: Vec<u64>,
    /// When the video starts on the bundle's clock (ms).
    pub video_offset_ms: u64,
    /// Screen-capture auto-crop: `None` follows the config, `Some(None)` is off.
    pub autocrop: Option<Option<autocrop::Settings>>,
    /// Whether the `agentContext` summary format is enabled (`None` reads `handoff::engine_config()`).
    pub agent_context: Option<bool>,
    /// Why there is no picture of the screen (`ScreenRecording::no_screen`).
    pub no_screen: Option<String>,
    /// Where the capture's audio stops on the bundle's clock (ms), when Hex had to stop
    /// keeping it (a streamed capture's disk guard, or a failed write).
    pub audio_stopped_at_ms: Option<u64>,
    /// Decodes the chosen keyframes again at full quality, for sources that select on small
    /// candidate frames (phone movies).
    pub full_frames: Option<FullFrames>,
    pub prepared: Option<PreparedVisuals>,
    pub timings: StageTimings,
}

/// Decodes frames at these times at full quality.
pub type FullFrames = Box<dyn Fn(&[u64]) -> Result<Vec<RgbaFrame>>>;

/// Keyframes at native size from a Mac screen recording, whose clock starts `offset_ms` into the
/// capture. Each frame comes back stamped with the capture time it was asked for.
pub fn movie_keyframes(movie: PathBuf, offset_ms: u64) -> FullFrames {
    movie_keyframes_with_cache(movie, offset_ms, Vec::new())
}

fn movie_keyframes_with_cache(
    movie: PathBuf,
    offset_ms: u64,
    predecoded: Vec<RgbaFrame>,
) -> FullFrames {
    let cache = std::sync::Mutex::new(predecoded);
    Box::new(move |times: &[u64]| {
        let mut pool = cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = Vec::with_capacity(times.len());
        let mut missing = Vec::new();
        for &t in times {
            if let Some(idx) = pool.iter().position(|f| f.t_ms == t) {
                out.push(pool.swap_remove(idx));
            } else {
                missing.push(t);
            }
        }
        drop(pool);
        if !missing.is_empty() {
            out.extend(movie_frames_at(&movie, &missing, offset_ms, 0)?);
        }
        Ok(out)
    })
}

/// Frames of a movie whose clock starts `offset_ms` into the bundle's, at bundle times.
pub fn movie_frames_at(
    movie: &Path,
    times: &[u64],
    offset_ms: u64,
    max_edge: u32,
) -> Result<Vec<RgbaFrame>> {
    movie_frames_at_with(helper::frames, movie, times, offset_ms, max_edge)
}

fn movie_frames_at_with(
    decode: fn(&Path, helper::FrameTimes, u32) -> Result<Vec<RgbaFrame>>,
    movie: &Path,
    times: &[u64],
    offset_ms: u64,
    max_edge: u32,
) -> Result<Vec<RgbaFrame>> {
    let at: Vec<u64> = times.iter().map(|t| t.saturating_sub(offset_ms)).collect();
    let mut frames = decode(movie, helper::FrameTimes::At(&at), max_edge)?;
    // The helper stamps each frame with the time it was asked for, clamped to the movie (the
    // last keyframe can fall just past its end); map it back to the bundle time. Requests before
    // the movie starts (or past its end) share one movie time, so each request is claimed once,
    // in order: exact stamps first, then the nearest request still free.
    let mut claimed = vec![false; at.len()];
    let mut request = vec![None; frames.len()];
    for (slot, frame) in request.iter_mut().zip(&frames) {
        if let Some(i) = (0..at.len()).find(|&i| !claimed[i] && at[i] == frame.t_ms) {
            claimed[i] = true;
            *slot = Some(i);
        }
    }
    for (slot, frame) in request.iter_mut().zip(&mut frames) {
        let i = slot.or_else(|| {
            let free = (0..at.len()).filter(|&i| !claimed[i]);
            let i = free
                .min_by_key(|&i| at[i].abs_diff(frame.t_ms))
                .or_else(|| (0..at.len()).min_by_key(|&i| at[i].abs_diff(frame.t_ms)))?;
            claimed[i] = true;
            Some(i)
        });
        if let Some(i) = i {
            frame.t_ms = times[i];
        }
    }
    Ok(frames)
}

/// Core pipeline that turns raw frames, strokes, events, and audio/transcript into a complete `.scrawl` bundle on disk.
#[allow(clippy::too_many_arguments)]
///
/// The recording's candidate frames are small; the keyframes are decoded again from its video at
/// full size, falling back to the candidates if that fails.
pub fn finalize_capture_bundle(
    bundle_dir: &Path,
    target: TargetInfo,
    recording: capture::ScreenRecording,
    strokes: Vec<Stroke>,
    events: Vec<InteractionEvent>,
    recorded_audio: Option<RecordedAudio>,
    note: Option<String>,
    activity: windows::ActivityLog,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    finalize_capture_bundle_with(
        bundle_dir,
        target,
        recording,
        strokes,
        events,
        recorded_audio,
        note,
        activity,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_capture_bundle_with(
    bundle_dir: &Path,
    target: TargetInfo,
    recording: capture::ScreenRecording,
    strokes: Vec<Stroke>,
    events: Vec<InteractionEvent>,
    recorded_audio: Option<RecordedAudio>,
    note: Option<String>,
    activity: windows::ActivityLog,
    transcriber: Option<&dyn transcribe::Transcriber>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    finalize_capture_bundle_with_flags(
        bundle_dir,
        target,
        recording,
        strokes,
        events,
        Vec::new(),
        recorded_audio,
        note,
        activity,
        transcriber,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_capture_bundle_with_flags(
    bundle_dir: &Path,
    target: TargetInfo,
    recording: capture::ScreenRecording,
    strokes: Vec<Stroke>,
    events: Vec<InteractionEvent>,
    flags: Vec<u64>,
    recorded_audio: Option<RecordedAudio>,
    note: Option<String>,
    activity: windows::ActivityLog,
    transcriber: Option<&dyn transcribe::Transcriber>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    finalize_capture_bundle_for_config(
        bundle_dir,
        target,
        recording,
        strokes,
        events,
        flags,
        recorded_audio,
        note,
        activity,
        transcriber,
        None,
    )
}

/// What [`finalize_clip_bundle`] wrote, and the transcription still running
/// after its manifest was published, when there is one.
pub struct ClipFinalize {
    pub dir: PathBuf,
    pub bundle: ScrawlBundle,
    pub summary: String,
    pub deferred_transcript: Option<DeferredTranscript>,
}

/// A clip's transcription still running after its manifest was published.
///
/// [`Self::wait`] (or [`Self::wait_movie_words`]) awaits it, updates the
/// bundle's manifest when the bundle is still on disk, and returns the words.
#[derive(Debug)]
pub struct DeferredTranscript {
    rx: std::sync::mpsc::Receiver<TranscriptData>,
    bundle_dir: PathBuf,
    video_offset_ms: u64,
}

impl DeferredTranscript {
    /// When the movie starts on the capture's clock (ms).
    pub fn video_offset_ms(&self) -> u64 {
        self.video_offset_ms
    }

    /// Waits for the background transcription and updates the bundle's
    /// manifest if the bundle still exists on disk.
    pub fn wait(self) -> TranscriptData {
        let transcript = self.rx.recv().unwrap_or_default();
        if let Ok(mut bundle) = crate::bundle::read_manifest(&self.bundle_dir) {
            if bundle.transcript != transcript {
                bundle.transcript = transcript.clone();
                if let Err(error) = capture::publish_manifest(&self.bundle_dir, &bundle) {
                    crate::log::scrawl_log(format!(
                        "clip transcription: could not update {}: {error:#}",
                        self.bundle_dir.display()
                    ));
                } else {
                    mark_transcript_pending(&self.bundle_dir, &bundle);
                }
            }
        }
        transcript
    }

    /// Waits for the background transcription and returns its words on the
    /// movie's clock plus any missing-transcript reason, updating the manifest
    /// when the bundle still exists.
    pub fn wait_movie_transcript(self) -> (Vec<crate::model::WordTiming>, Option<String>) {
        let offset = self.video_offset_ms;
        let transcript = self.wait();
        let words = transcript
            .words
            .into_iter()
            .map(|mut word| {
                word.t0 = word.t0.saturating_sub(offset);
                word.t1 = word.t1.saturating_sub(offset);
                word
            })
            .collect();
        (words, transcript.missing.map(|missing| missing.reason))
    }

    /// Waits for the background transcription and returns its words on the
    /// movie's clock, updating the manifest when the bundle still exists.
    pub fn wait_movie_words(self) -> Vec<crate::model::WordTiming> {
        self.wait_movie_transcript().0
    }
}

/// Owns a private copy of a clip's WAV so background transcription never
/// reads the capture's bundle, which staging cleanup may remove.
struct TempWav(PathBuf);

impl Drop for TempWav {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            crate::log::scrawl_log(format!(
                "clip transcription: could not remove {}: {error}",
                self.0.display()
            ));
        }
    }
}

fn copy_wav_to_temp(wav_path: &Path, bundle_dir: &Path) -> Result<TempWav> {
    let bytes = std::fs::read(wav_path)
        .with_context(|| format!("could not read {}", wav_path.display()))?;
    let directory = bundle_dir
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    let path = directory.join(format!("scrawl-clip-audio-{}.wav", make_bundle_id()));
    crate::routing::undo::write_private(&path, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(&path);
            return Err(error).with_context(|| format!("could not restrict {}", path.display()));
        }
    }
    Ok(TempWav(path))
}

struct ClipTranscriptionJob {
    wav_path: Option<PathBuf>,
    temp_wav: Option<TempWav>,
    recorded_audio: Option<RecordedAudio>,
    transcriber: Option<Arc<dyn transcribe::Transcriber>>,
}

impl ClipTranscriptionJob {
    fn run(self) -> TranscriptData {
        let Self {
            wav_path,
            temp_wav,
            recorded_audio,
            transcriber,
        } = self;
        let transcript = {
            let wav = match &temp_wav {
                Some(temp) => Some(temp.0.as_path()),
                None => wav_path.as_deref(),
            };
            match transcriber {
                Some(transcriber) => {
                    transcribe::transcribe_with(wav, recorded_audio.as_ref(), transcriber.as_ref())
                }
                None => transcribe::transcribe(wav, recorded_audio.as_ref()),
            }
        };
        drop(temp_wav);
        transcript
    }
}

type ClipTranscriptionRx = std::sync::mpsc::Receiver<TranscriptData>;

fn spawn_clip_transcription(job: ClipTranscriptionJob) -> ClipTranscriptionRx {
    let (tx, rx) = std::sync::mpsc::sync_channel::<TranscriptData>(1);
    let pending = Arc::new(Mutex::new(Some(job)));
    let worker_job = Arc::clone(&pending);
    let worker_tx = tx.clone();
    let spawned = std::thread::Builder::new()
        .name("capture-clip-transcribe".into())
        .spawn(move || {
            let job = worker_job
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(job) = job {
                let _ = worker_tx.send(job.run());
            }
        });
    if let Err(error) = spawned {
        crate::log::scrawl_log(format!(
            "clip transcription: could not start background thread ({error}); transcribing on the finishing thread"
        ));
        let job = pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(job) = job {
            let _ = tx.send(job.run());
        }
    }
    drop(tx);
    rx
}

/// Fast-path finalizer for plain video clips (Screenshots `⌘⇧5`): waits for the movie while
/// transcribing narration on a background thread, skipping candidate selection, autocrop,
/// keyframe decoding, and WebP contact-sheet generation. When transcription is still running
/// once the movie finishes, the manifest is published immediately with an empty transcript and
/// the running transcription is returned in [`ClipFinalize::deferred_transcript`]. Returns an
/// error if the movie did not finish cleanly.
pub fn finalize_clip_bundle(
    bundle_dir: &Path,
    target: TargetInfo,
    recording: capture::ScreenRecording,
    recorded_audio: Option<RecordedAudio>,
    note: Option<String>,
    transcriber: Option<Arc<dyn transcribe::Transcriber>>,
) -> Result<ClipFinalize> {
    let capture::ScreenRecording {
        video: movie,
        duration_ms,
        no_screen,
        ..
    } = recording;
    std::fs::create_dir_all(bundle_dir)
        .with_context(|| format!("could not create {}", bundle_dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(bundle_dir, std::fs::Permissions::from_mode(0o700));
    }
    let wav_path = bundle_dir.join("audio.wav");
    if let Some(ref audio) = recorded_audio
        && !audio.is_on_disk()
        && let Ok(wav_bytes) = audio.wav_bytes_16k()
        && !wav_bytes.is_empty()
    {
        if let Err(error) =
            crate::routing::undo::write_private(&wav_path, &wav_bytes).with_context(|| {
                format!(
                    "could not write the capture's audio to {}",
                    wav_path.display()
                )
            })
        {
            let _ = movie.and_then(capture::Movie::wait);
            return Err(error);
        }
    }
    let recorded_audio = settle_streamed_audio(bundle_dir, recorded_audio, &wav_path)?;
    let has_wav = wav_path.exists();
    let audio_stopped_at_ms = recorded_audio
        .as_ref()
        .and_then(RecordedAudio::audio_stopped_at_ms);
    let pending_transcript = if has_wav || recorded_audio.is_some() {
        let memory_audio = recorded_audio
            .as_ref()
            .is_some_and(|audio| !audio.is_on_disk() && audio.sample_count() > 0);
        let temp_wav = if has_wav && !memory_audio {
            match copy_wav_to_temp(&wav_path, bundle_dir) {
                Ok(temp) => Some(temp),
                Err(error) => {
                    crate::log::scrawl_log(format!(
                        "clip transcription: could not snapshot {}: {error:#}",
                        wav_path.display()
                    ));
                    None
                }
            }
        } else {
            None
        };
        Some(spawn_clip_transcription(ClipTranscriptionJob {
            wav_path: has_wav.then(|| wav_path.clone()),
            temp_wav,
            recorded_audio,
            transcriber,
        }))
    } else {
        None
    };
    let finished = movie.and_then(capture::Movie::wait);
    let Some((video_path, video_offset_ms)) = finished else {
        anyhow::bail!(
            "{}",
            no_screen.unwrap_or_else(|| "the screen recording could not be saved".into())
        );
    };
    let (transcript, deferred_transcript) = match pending_transcript {
        None => (TranscriptData::default(), None),
        Some(rx) => match rx.try_recv() {
            Ok(transcript) => (transcript, None),
            Err(std::sync::mpsc::TryRecvError::Empty) => (
                TranscriptData::default(),
                Some(DeferredTranscript {
                    rx,
                    bundle_dir: bundle_dir.to_path_buf(),
                    video_offset_ms,
                }),
            ),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => (TranscriptData::default(), None),
        },
    };
    let id = bundle_dir
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scrawl-bundle")
        .to_string();
    let video_rel = video_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned);
    let audio_rel = has_wav.then(|| "audio.wav".to_string());
    let bundle = ScrawlBundle {
        version: 1,
        id,
        created_at_ms: now_epoch_ms(),
        duration_ms,
        target,
        transcript,
        note,
        strokes: Vec::new(),
        marks: Vec::new(),
        events: Vec::new(),
        keyframes: Vec::new(),
        contact_sheet: String::new(),
        video: video_rel,
        video_offset_ms,
        audio: audio_rel,
        audio_stopped_at_ms,
        source: None,
        device: None,
        context: Default::default(),
        context_changes: Vec::new(),
        screens: Vec::new(),
        windows: Vec::new(),
        cursor: Vec::new(),
        autocrop: None,
        clean_frames: None,
        destination: None,
        no_screen: None,
        extra: Default::default(),
    };
    capture::publish_manifest(bundle_dir, &bundle)?;
    Ok(ClipFinalize {
        dir: bundle_dir.to_path_buf(),
        bundle,
        summary: String::new(),
        deferred_transcript,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_capture_bundle_for_config(
    bundle_dir: &Path,
    target: TargetInfo,
    recording: capture::ScreenRecording,
    strokes: Vec<Stroke>,
    events: Vec<InteractionEvent>,
    flags: Vec<u64>,
    recorded_audio: Option<RecordedAudio>,
    note: Option<String>,
    activity: windows::ActivityLog,
    transcriber: Option<&dyn transcribe::Transcriber>,
    engine_cfg: Option<&handoff::EngineConfig>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    let started_at = activity
        .stop_started
        .unwrap_or_else(std::time::Instant::now);
    let stop_ms = activity.stop_ms;
    let capture::ScreenRecording {
        frames,
        video,
        duration_ms,
        no_screen,
    } = recording;
    let mut movie = video;
    // A capture that streamed its samples to a partial file already has the
    // audio: encoding an empty recording here would replace it with a 44-byte
    // one. `settle_streamed_audio` publishes it after the journal is written.
    if let Some(ref audio) = recorded_audio
        && !audio.is_on_disk()
        && let Ok(wav_bytes) = audio.wav_bytes_16k()
        && !wav_bytes.is_empty()
    {
        let wav_path = bundle_dir.join("audio.wav");
        if let Err(error) = std::fs::create_dir_all(bundle_dir)
            .with_context(|| format!("could not create {}", bundle_dir.display()))
        {
            let _ = movie.and_then(capture::Movie::wait);
            return Err(error);
        }
        if let Err(error) =
            crate::routing::undo::write_private(&wav_path, &wav_bytes).with_context(|| {
                format!(
                    "could not write the capture's audio to {}",
                    wav_path.display()
                )
            })
        {
            let _ = movie.and_then(capture::Movie::wait);
            return Err(error);
        }
    }
    let wav_path = bundle_dir.join("audio.wav");
    let recorded_audio = settle_streamed_audio(bundle_dir, recorded_audio, &wav_path)?;
    let has_wav = wav_path.exists();
    let crop_settings = (target.mode == CaptureMode::Display)
        .then(|| match engine_cfg {
            Some(cfg) => autocrop::Settings::from_engine_config(cfg),
            None => Some(autocrop::Settings::default()),
        })
        .flatten();
    let agent_context = engine_cfg.map(|cfg| cfg.experiment(handoff::AGENT_CONTEXT));
    let wants_context =
        transcriber.is_some_and(|transcriber| transcriber.wants_annotation_context());
    let mut finished = None;
    let mut context_predecoded = Vec::new();
    let annotation_context = if wants_context {
        finished = movie.take().and_then(capture::Movie::wait);
        let rendered = crate::annotated_context::render(
            &frames,
            &strokes,
            &events,
            &flags,
            &target,
            duration_ms,
            crop_settings.as_ref(),
            &activity,
            finished
                .as_ref()
                .map(|(path, offset_ms)| (path.as_path(), *offset_ms)),
        );
        context_predecoded = rendered.predecoded;
        Some(transcribe::AnnotationContext {
            duration_ms,
            frames: rendered.frames,
        })
    } else {
        None
    };
    let ((transcript, transcribe_ms), (predecoded, prepared)) = std::thread::scope(|scope| {
        let transcribe_handle = scope.spawn(|| {
            let t0 = std::time::Instant::now();
            let tr = match transcriber {
                Some(transcriber) if wants_context => transcribe::transcribe_with_context(
                    has_wav.then_some(wav_path.as_path()),
                    recorded_audio.as_ref(),
                    transcriber,
                    annotation_context.as_ref(),
                ),
                Some(transcriber) => transcribe::transcribe_with(
                    has_wav.then_some(wav_path.as_path()),
                    recorded_audio.as_ref(),
                    transcriber,
                ),
                None => transcribe::transcribe(
                    has_wav.then_some(wav_path.as_path()),
                    recorded_audio.as_ref(),
                ),
            };
            (tr, t0.elapsed().as_millis() as u64)
        });
        // Only what reads the movie waits for it to finish.
        if finished.is_none() {
            finished = movie.take().and_then(capture::Movie::wait);
        }
        let pre = if wants_context {
            (std::mem::take(&mut context_predecoded), None)
        } else if let Some((ref movie, video_offset_ms)) = finished
            && !frames.is_empty()
        {
            let mut preview_marks = marks_of(&strokes);
            for (i, &t) in flags.iter().enumerate() {
                preview_marks.push(model::Mark {
                    id: format!("f{}", i + 1),
                    strokes: Vec::new(),
                    t0: t,
                    t1: t,
                    box_norm: [0.0, 0.0, 1.0, 1.0],
                    shape: Shape::Flag,
                    from: None,
                    to: None,
                    pin: None,
                    on: None,
                    description: "flagged this moment".into(),
                    frame: None,
                });
            }
            let budget = keyframe_budget(duration_ms);
            let preview = select_keyframes(
                &frames,
                &strokes,
                &mut preview_marks,
                &events,
                &TranscriptData::default(),
                budget,
            );
            // Marks alone filled the budget, so speech can't change the selection.
            let marks_fill = preview.len() == budget
                && preview
                    .iter()
                    .all(|(k, _)| k.reason == model::KeyframeReason::Mark);
            let times: Vec<u64> = preview.iter().map(|(k, _)| k.t).collect();
            let decoded = movie_frames_at(movie, &times, video_offset_ms, 0).unwrap_or_default();
            if duration_ms >= 20_000 {
                // `RgbaFrame::rgba` is `Arc<Vec<u8>>`, so caching decoded frames shares pixel
                // storage with zero upfront copy while speculative visuals render.
                let cache = if marks_fill {
                    Vec::new()
                } else {
                    decoded.clone()
                };
                let (merged, _) = merge_full_keyframes(preview, decoded);
                let vis = prepare_visuals(
                    merged,
                    frames.first(),
                    crop_settings.as_ref(),
                    &target,
                    duration_ms,
                    &strokes,
                    &preview_marks,
                    &events,
                    &activity,
                );
                (cache, vis)
            } else {
                (decoded, None)
            }
        } else {
            (Vec::new(), None)
        };
        (transcribe_handle.join().unwrap(), pre)
    });
    let (video_path, video_offset_ms) = match finished {
        Some((path, offset_ms)) => (Some(path), offset_ms),
        None => (None, 0),
    };

    let built = build_bundle_from_parts(
        bundle_dir,
        target,
        duration_ms,
        frames,
        strokes,
        events,
        transcript,
        video_path.clone(),
        note,
        SourceExtras {
            activity,
            flags,
            video_offset_ms,
            autocrop: Some(crop_settings),
            agent_context,
            no_screen,
            audio_stopped_at_ms: recorded_audio
                .as_ref()
                .and_then(RecordedAudio::audio_stopped_at_ms),
            full_frames: video_path
                .map(|movie| movie_keyframes_with_cache(movie, video_offset_ms, predecoded)),
            prepared,
            timings: StageTimings {
                started_at: Some(started_at),
                stop_ms,
                transcribe_ms: Some(transcribe_ms),
                ..StageTimings::default()
            },
            ..SourceExtras::default()
        },
    );
    built
}

/// Gives a streamed capture's audio its final `audio.wav` name, now that the
/// journal which recovery reads exists. When the file cannot take the name,
/// its samples are read without consuming it and written by this build; only a
/// write that lands removes the partial. If the audio cannot be published or
/// written, the build fails with the journal left in place, so recovery adopts
/// the partial on the next launch rather than the audio being lost.
fn settle_streamed_audio(
    bundle_dir: &Path,
    recorded: Option<RecordedAudio>,
    wav_path: &Path,
) -> Result<Option<RecordedAudio>> {
    let Some(mut audio) = recorded else {
        return Ok(None);
    };
    if !audio.is_on_disk() {
        return Ok(Some(audio));
    }
    if audio.publish_audio(bundle_dir) {
        return Ok(Some(audio));
    }
    crate::log::scrawl_log(format!(
        "audio: could not give {} its final name; writing it from memory",
        wav_path.display()
    ));
    // Read it without consuming the partial: only a write that lands lets the
    // partial go, so the audio is never nowhere on disk.
    let memory = match audio.read_streamed() {
        Ok(memory) => memory,
        Err(error) => {
            let _ = std::fs::remove_file(wav_path);
            return Err(anyhow::anyhow!(
                "could not read the capture's audio {}: {error:#}",
                wav_path.display()
            ));
        }
    };
    let written = memory
        .wav_bytes_16k()
        .map_err(|error| anyhow::anyhow!("could not encode the capture's audio: {error:#}"))
        .and_then(|bytes| {
            if bytes.is_empty() {
                anyhow::bail!("the capture's audio is empty");
            }
            std::fs::create_dir_all(bundle_dir)?;
            crate::routing::undo::write_private(wav_path, &bytes).map_err(anyhow::Error::from)
        });
    match written {
        Ok(()) => {
            audio.discard_streamed();
            Ok(Some(memory))
        }
        Err(error) => {
            // Leave the journal and the partial for recovery to adopt.
            let _ = std::fs::remove_file(wav_path);
            Err(anyhow::anyhow!(
                "could not write the capture's audio to {}: {error:#}",
                wav_path.display()
            ))
        }
    }
}

/// A bundle without its transcript yet (the speech model was still downloading) gets it later.
fn mark_transcript_pending(bundle_dir: &Path, bundle: &ScrawlBundle) {
    if bundle.transcript.missing.as_ref().is_some_and(|m| m.retry) {
        speech_model::mark_pending(bundle_dir);
    }
}

/// A mark or click placed on a display capture, and when: its box in capture points, or a point
/// (a zero-size box).
struct Ink {
    t: u64,
    bounds: [f64; 4],
}

/// Where the ink on a display capture landed: the topmost app window in the nearest window
/// snapshot at or before it. `None` for a dock, menu bar or nameless window.
fn ink_window<'a>(
    ink: &Ink,
    windows: &'a [crate::model::WindowSnapshot],
) -> Option<&'a crate::model::WindowEntry> {
    let snapshot = windows.iter().rev().find(|s| s.t <= ink.t)?;
    let [x0, y0, x1, y1] = ink.bounds;
    let center_x = (x0 + x1) / 2.0;
    let center_y = (y0 + y1) / 2.0;
    snapshot.windows.iter().find(|w| {
        let [wx, wy, ww, wh] = w.bounds;
        let app_layer = w.layer == 0 || (1..=crate::windows::PANEL_LAYER_MAX).contains(&w.layer);
        app_layer
            && w.layer != 20
            && w.layer != 24
            && !w.app.is_empty()
            && center_x >= f64::from(wx)
            && center_x <= f64::from(wx + ww)
            && center_y >= f64::from(wy)
            && center_y <= f64::from(wy + wh)
    })
}

/// The window most of a display capture's ink landed in, when that's at least [`INK_SHARE`] of it:
/// drawing on Deadbolt's floating card makes the capture about Deadbolt, not whatever app was
/// frontmost. Captures with no marks or clicks are left alone.
fn ink_target(
    target: &TargetInfo,
    marks: &[Mark],
    events: &[InteractionEvent],
    windows: &[crate::model::WindowSnapshot],
) -> Option<crate::model::WindowEntry> {
    if target.mode != CaptureMode::Display || windows.is_empty() {
        return None;
    }
    let width = target.frame.width.max(1.0);
    let height = target.frame.height.max(1.0);
    let mut ink: Vec<Ink> = Vec::new();
    for mark in marks {
        // A flag is a moment, not ink on anything.
        if mark.shape == Shape::Flag {
            continue;
        }
        let [x0, y0, x1, y1] = mark.box_norm;
        ink.push(Ink {
            t: mark.t0,
            bounds: [
                f64::from(x0) * width,
                f64::from(y0) * height,
                f64::from(x1) * width,
                f64::from(y1) * height,
            ],
        });
    }
    for event in events {
        let (t, x, y) = match event {
            InteractionEvent::Click { t, x, y, .. }
            | InteractionEvent::Point { t, x, y, .. }
            | InteractionEvent::Scroll { t, x, y, .. } => (*t, *x, *y),
            InteractionEvent::Drag { t, x0, y0, .. } => (*t, *x0, *y0),
            _ => continue,
        };
        let (x, y) = (f64::from(x) * width, f64::from(y) * height);
        ink.push(Ink {
            t,
            bounds: [x, y, x, y],
        });
    }
    if ink.is_empty() {
        return None;
    }
    let mut landed: Vec<(u32, usize, crate::model::WindowEntry)> = Vec::new();
    for item in &ink {
        let Some(window) = ink_window(item, windows) else {
            continue;
        };
        match landed.iter_mut().find(|(id, _, _)| *id == window.id) {
            Some((_, count, _)) => *count += 1,
            None => landed.push((window.id, 1, window.clone())),
        }
    }
    let (_, count, window) = landed
        .into_iter()
        .max_by_key(|(id, count, _)| (*count, *id))?;
    (count * 100 >= ink.len() * INK_SHARE).then_some(window)
}

/// The share of a display capture's ink that makes a window its subject, in percent.
const INK_SHARE: usize = 70;

/// Names the window most of a display capture's ink landed in, when there is one (see
/// [`ink_target`]).
fn promote_display_target(
    target: &mut TargetInfo,
    marks: &[Mark],
    events: &[InteractionEvent],
    windows: &[crate::model::WindowSnapshot],
) {
    let Some(window) = ink_target(target, marks, events, windows) else {
        return;
    };
    target.app = Some(window.app);
    target.bundle_id = window.bundle_id;
    if !window.title.is_empty() {
        target.window_title = Some(window.title);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_bundle_from_parts(
    bundle_dir: &Path,
    mut target: TargetInfo,
    duration_ms: u64,
    frames: Vec<RgbaFrame>,
    strokes: Vec<Stroke>,
    events: Vec<InteractionEvent>,
    transcript: TranscriptData,
    video_path: Option<PathBuf>,
    note: Option<String>,
    extras: SourceExtras,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    let total_started = extras
        .timings
        .started_at
        .unwrap_or_else(std::time::Instant::now);
    let mut marks = marks_of(&strokes);
    for (i, &t) in extras.flags.iter().enumerate() {
        marks.push(Mark {
            id: format!("f{}", i + 1),
            strokes: Vec::new(),
            t0: t,
            t1: t,
            box_norm: [0.0, 0.0, 1.0, 1.0],
            shape: Shape::Flag,
            from: None,
            to: None,
            pin: None,
            on: None,
            description: "flagged this moment".into(),
            frame: None,
        });
    }
    // Ink drawn on a floating panel names that panel's app (Deadbolt's card), not whatever app
    // was frontmost when the display capture began.
    promote_display_target(&mut target, &marks, &events, &extras.activity.windows);
    let bench = std::env::var_os("SCRAWL_BENCH").is_some();
    let started = std::time::Instant::now();
    let selected = select_keyframes(
        &frames,
        &strokes,
        &mut marks,
        &events,
        &transcript,
        keyframe_budget(duration_ms),
    );
    let select_only_at = std::time::Instant::now();
    let matches_prepared = extras.prepared.as_ref().is_some_and(|prep| {
        prep.keyframes.len() == selected.len()
            && prep.keyframes.iter().zip(&selected).all(|(a, (b, _))| {
                a.index == b.index
                    && a.t == b.t
                    && a.mark_id == b.mark_id
                    && a.cursor == b.cursor
                    && a.file == b.file
            })
    });
    enum BundleOutput {
        Prepared(PreparedVisuals),
        Rendered {
            annotated: Vec<(model::Keyframe, RgbaFrame)>,
            contact_sheet: RgbaFrame,
        },
    }

    let mut extras = extras;
    let (keyframes, autocrop, selected_at, annotated_at, rendered_at, output) = if matches_prepared
    {
        drop(frames);
        extras.full_frames = None;
        let mut prep = extras.prepared.take().unwrap();
        let keyframes: Vec<model::Keyframe> = selected.into_iter().map(|(kf, _)| kf).collect();
        let selected_at = std::time::Instant::now();
        let autocrop = prep.autocrop.take();
        (
            keyframes,
            autocrop,
            selected_at,
            selected_at,
            selected_at,
            BundleOutput::Prepared(prep),
        )
    } else {
        // Only the first candidate is needed from here on (auto-crop's baseline); free the rest
        // before the full-size keyframes arrive.
        let baseline = {
            let mut frames = frames;
            frames.truncate(1);
            frames.pop()
        };
        let selected = match extras.full_frames.take() {
            Some(decode) if !selected.is_empty() => {
                let times: Vec<u64> = selected.iter().map(|(k, _)| k.t).collect();
                match decode(&times) {
                    Ok(full) => {
                        let total = selected.len();
                        let (merged, matched) = merge_full_keyframes(selected, full);
                        if matched < total {
                            crate::log::scrawl_log(format!(
                                "Full-quality keyframes: decoded {matched} of {total}"
                            ));
                        }
                        merged
                    }
                    Err(error) => {
                        crate::log::scrawl_log(format!("Full-quality keyframes failed: {error:#}"));
                        selected
                    }
                }
            }
            _ => selected,
        };
        let selected_at = std::time::Instant::now();

        let crop_settings = match extras.autocrop {
            Some(settings) => settings,
            None if target.mode == CaptureMode::Display => Some(autocrop::Settings::default()),
            None => None,
        };
        let (mut annotated_frames, autocrop) = autocrop::annotate_and_crop(
            selected,
            baseline.as_ref(),
            crop_settings.as_ref(),
            &target,
            duration_ms,
            &strokes,
            &marks,
            &events,
            &extras.activity.windows,
            &extras.activity.cursor,
        );
        let keyframes: Vec<model::Keyframe> =
            annotated_frames.iter().map(|(kf, _)| kf.clone()).collect();
        let annotated_at = std::time::Instant::now();

        let contact_sheet =
            render::render_contact_sheet_for_duration(duration_ms, &annotated_frames);
        render::stamp_keyframe_badges(&mut annotated_frames);
        let rendered_at = std::time::Instant::now();
        (
            keyframes,
            autocrop,
            selected_at,
            annotated_at,
            rendered_at,
            BundleOutput::Rendered {
                annotated: annotated_frames,
                contact_sheet,
            },
        )
    };

    let id = bundle_dir
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("scrawl-bundle")
        .to_string();
    let video_rel = video_path.and_then(|p| {
        p.exists()
            .then(|| p.file_name()?.to_str().map(str::to_owned))
            .flatten()
    });
    let audio_rel = bundle_dir
        .join("audio.wav")
        .exists()
        .then(|| "audio.wav".to_string());

    let bundle = ScrawlBundle {
        version: 1,
        id,
        created_at_ms: now_epoch_ms(),
        duration_ms,
        target,
        transcript,
        note,
        strokes,
        marks,
        events,
        keyframes,
        contact_sheet: "contact-sheet.webp".into(),
        video: video_rel,
        video_offset_ms: extras.video_offset_ms,
        audio: audio_rel,
        audio_stopped_at_ms: extras.audio_stopped_at_ms,
        source: extras.source,
        device: extras.device,
        context: extras.context,
        context_changes: extras.context_changes,
        screens: extras.screens,
        windows: extras.activity.windows,
        cursor: extras.activity.cursor,
        autocrop,
        clean_frames: None,
        destination: None,
        no_screen: extras.no_screen,
        extra: Default::default(),
    };
    let summary = match extras.agent_context {
        Some(agent_context) => {
            crate::sketch::summary_markdown_with(&bundle, bundle_dir, agent_context)
        }
        None => summary_markdown(&bundle, bundle_dir),
    };

    match output {
        BundleOutput::Prepared(prep) => {
            std::fs::create_dir_all(bundle_dir.join("frames"))
                .with_context(|| format!("could not create {}", bundle_dir.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ =
                    std::fs::set_permissions(bundle_dir, std::fs::Permissions::from_mode(0o700));
            }
            crate::routing::undo::write_private(
                &bundle_dir.join(&bundle.contact_sheet),
                &prep.contact_sheet_webp,
            )?;
            for (rel, bytes) in &prep.frame_pngs {
                crate::routing::undo::write_private(&bundle_dir.join(rel), bytes)?;
            }
            crate::routing::undo::write_private(
                &bundle_dir.join("summary.md"),
                summary.as_bytes(),
            )?;
            capture::publish_manifest(bundle_dir, &bundle)?;
        }
        BundleOutput::Rendered {
            annotated,
            contact_sheet,
        } => {
            capture::write_bundle_files(bundle_dir, &bundle, &annotated, &contact_sheet, &summary)?;
            // Last, once everything else is on disk: a bundle with a manifest is complete.
            capture::publish_manifest(bundle_dir, &bundle)?;
        }
    }

    let finished = std::time::Instant::now();
    let select_ms = (select_only_at - started).as_millis() as u64;
    let decode_ms = (selected_at - select_only_at).as_millis() as u64;
    let autocrop_ms = (annotated_at - selected_at).as_millis() as u64;
    let sheet_ms = (rendered_at - annotated_at).as_millis() as u64;
    let write_ms = (finished - rendered_at).as_millis() as u64;
    let total_ms = (finished - total_started).as_millis() as u64;
    let mut parts = Vec::with_capacity(10);
    if let Some(ms) = extras.timings.stop_ms {
        parts.push(format!("stop {ms}ms"));
    }
    if let Some(ms) = extras.timings.audio_ms {
        parts.push(format!("audio {ms}ms"));
    }
    if let Some(ms) = extras.timings.candidates_ms {
        parts.push(format!("candidates {ms}ms"));
    }
    if let Some(ms) = extras.timings.transcribe_ms {
        parts.push(format!("transcribe {ms}ms"));
    }
    parts.extend([
        format!("select {select_ms}ms"),
        format!("decode {decode_ms}ms"),
        format!("autocrop {autocrop_ms}ms"),
        format!("sheet {sheet_ms}ms"),
        format!("write {write_ms}ms"),
        format!("total {total_ms}ms"),
    ]);
    crate::log::scrawl_log(format!("finish timings: {}", parts.join(" · ")));
    if bench && !matches_prepared {
        for (name, elapsed) in [
            ("selection_ms", selected_at - started),
            ("annotation_ms", annotated_at - selected_at),
            ("contact_sheet_ms", rendered_at - annotated_at),
            ("artifacts_ms", finished - rendered_at),
            ("pipeline_ms", finished - started),
        ] {
            eprintln!("BENCH {name}={:.3}", elapsed.as_secs_f64() * 1000.0);
        }
    }

    mark_transcript_pending(bundle_dir, &bundle);
    Ok((bundle_dir.to_path_buf(), bundle, summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::write_bundle_artifacts;

    #[test]
    fn a_streamed_audio_takes_its_final_name_only_when_its_build_settles_it() {
        let dir = std::env::temp_dir().join(format!("hex-pipeline-publish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let partial = dir.join(crate::recover::PARTIAL_AUDIO);
        let samples = vec![0.25_f32; 1_600];
        std::fs::write(&partial, crate::audio::encode_wav_16k(&samples).unwrap()).unwrap();
        let wav = dir.join("audio.wav");
        // Before the build settles it, the audio waits under its partial name.
        assert!(!wav.exists() && partial.is_file());

        let audio = RecordedAudio::on_disk(&partial, samples.len(), 16_000, 0, Vec::new());
        let settled = settle_streamed_audio(&dir, Some(audio), &wav)
            .expect("published")
            .expect("audio kept");
        assert!(settled.is_on_disk());
        assert!(
            wav.is_file() && !partial.exists(),
            "the partial took its final name"
        );

        // A rename that cannot happen (a non-empty directory holds the name)
        // cannot be written either: the partial stays, and the build fails so
        // recovery adopts it on the next launch.
        std::fs::remove_file(&wav).unwrap();
        std::fs::create_dir_all(wav.join("occupied")).unwrap();
        std::fs::write(&partial, crate::audio::encode_wav_16k(&samples).unwrap()).unwrap();
        let audio = RecordedAudio::on_disk(&partial, samples.len(), 16_000, 0, Vec::new());
        settle_streamed_audio(&dir, Some(audio), &wav).expect_err("the write cannot land");
        assert!(partial.is_file(), "the only copy is kept");
        assert!(wav.is_dir(), "and no half-written audio.wav appears");

        // When the build's own write does land (here the bundle folder does not
        // exist yet, so the rename cannot), the partial goes.
        let bundle = dir.join("bundle");
        let nested = dir.join("streamed");
        std::fs::create_dir_all(&nested).unwrap();
        let nested_partial = nested.join(crate::recover::PARTIAL_AUDIO);
        std::fs::write(
            &nested_partial,
            crate::audio::encode_wav_16k(&samples).unwrap(),
        )
        .unwrap();
        let nested_wav = bundle.join("audio.wav");
        let audio = RecordedAudio::on_disk(&nested_partial, samples.len(), 16_000, 0, Vec::new());
        let settled = settle_streamed_audio(&bundle, Some(audio), &nested_wav)
            .expect("written")
            .expect("audio kept");
        assert!(!settled.is_on_disk(), "written back from memory");
        assert!(!nested_partial.exists(), "the partial was consumed");
        assert!(nested_wav.is_file(), "audio.wav took the samples");

        // A partial that cannot be read is kept too: it is the only copy left.
        std::fs::write(&partial, b"not a wav").unwrap();
        let audio = RecordedAudio::on_disk(&partial, 1_600, 16_000, 0, Vec::new());
        settle_streamed_audio(&dir, Some(audio), &wav).expect_err("an unreadable partial fails");
        assert!(partial.is_file(), "kept, and not deleted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_clip_transcription_snapshot_is_private_beside_the_bundle_and_cleaned_up() {
        let root =
            std::env::temp_dir().join(format!("hex-pipeline-tempwav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let bundle = root.join("bundle.scrawl");
        std::fs::create_dir_all(&bundle).unwrap();
        let wav = bundle.join("audio.wav");
        std::fs::write(&wav, b"wav-bytes").unwrap();

        let temp = copy_wav_to_temp(&wav, &bundle).unwrap();
        assert_eq!(temp.0.parent(), Some(root.as_path()));
        assert_eq!(std::fs::read(&temp.0).unwrap(), b"wav-bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&temp.0).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let path = temp.0.clone();
        drop(temp);
        assert!(!path.exists());

        // A bundle with no parent falls back to the system temp dir, still 0600.
        let temp = copy_wav_to_temp(&wav, Path::new("bundle.scrawl")).unwrap();
        assert_eq!(temp.0.parent(), Some(std::env::temp_dir().as_path()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&temp.0).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        drop(temp);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn artifact_failures_do_not_publish_a_manifest() {
        let root = std::env::temp_dir().join(make_bundle_id());
        std::fs::create_dir_all(&root).unwrap();
        let mut bundle: ScrawlBundle = serde_json::from_slice(include_bytes!(
            "../../../tests/fixtures/annotations/marked-v1.json"
        ))
        .unwrap();
        let frame = RgbaFrame::new(0, 1, 1, vec![20, 30, 40, 255]);
        let mut key = bundle.keyframes[0].clone();
        key.file = "frames/missing/frame.png".into();
        let frame_failure = root.join("frame-failure.scrawl");
        assert!(
            write_bundle_artifacts(
                &frame_failure,
                &bundle,
                &[(key, frame.clone())],
                &frame,
                "summary"
            )
            .is_err()
        );
        assert!(!frame_failure.join("scrawl.json").exists());

        bundle.contact_sheet = "missing/contact-sheet.png".into();
        let sheet_failure = root.join("sheet-failure.scrawl");
        assert!(write_bundle_artifacts(&sheet_failure, &bundle, &[], &frame, "summary").is_err());
        assert!(!sheet_failure.join("scrawl.json").exists());

        bundle.contact_sheet = "contact-sheet.png".into();
        let empty_frames = root.join("empty-frames.scrawl");
        write_bundle_artifacts(&empty_frames, &bundle, &[], &frame, "summary").unwrap();
        assert!(empty_frames.join("scrawl.json").exists());
        assert!(empty_frames.join("contact-sheet.png").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for name in ["scrawl.json", "summary.md", "contact-sheet.png"] {
                let mode = std::fs::metadata(empty_frames.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "{name} should be created 0600");
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn movie_frames_before_the_movie_starts_keep_their_own_times() {
        // Stamps each frame with its request, clamped to a 1 s movie; skips 250 and reverses.
        fn decode(_: &Path, times: helper::FrameTimes, _: u32) -> Result<Vec<RgbaFrame>> {
            let helper::FrameTimes::At(at) = times else {
                unreachable!()
            };
            let mut out: Vec<RgbaFrame> = at
                .iter()
                .filter(|&&t| t != 250)
                .map(|&t| RgbaFrame::new(t.min(999), 1, 1, vec![0; 4]))
                .collect();
            out.reverse();
            Ok(out)
        }
        let times = [0, 250, 500, 750, 1_500, 1_750];
        let frames = movie_frames_at_with(decode, Path::new("m.mp4"), &times, 500, 0).unwrap();
        let mut got: Vec<u64> = frames.iter().map(|f| f.t_ms).collect();
        got.sort_unstable();
        assert_eq!(got, [0, 250, 500, 1_500, 1_750]);
    }

    #[test]
    fn full_keyframes_match_by_time_and_preserve_partial_decodes() {
        let kf = |index: usize, t: u64| model::Keyframe {
            index,
            t,
            reason: model::KeyframeReason::Click,
            file: format!("frames/frame-{index:02}.png"),
            event: "tap".into(),
            said: None,
            mark_id: None,
            cursor: None,
        };
        let small = |t: u64| RgbaFrame::new(t, 32, 32, vec![10; 32 * 32 * 4]);
        let large = |t: u64| RgbaFrame::new(t, 160, 160, vec![200; 160 * 160 * 4]);

        let selected = vec![
            (kf(1, 1_000), small(1_000)),
            (kf(2, 2_000), small(2_000)),
            (kf(3, 3_000), small(3_000)),
        ];
        // Frame at 2_000 failed to decode and frames arrived out of order (3_000 clamped to 2_999).
        let full = vec![large(2_999), large(1_000)];
        let (merged, matched) = merge_full_keyframes(selected, full);
        assert_eq!(matched, 2);
        assert_eq!(merged[0].1.width, 160);
        assert_eq!(merged[0].1.t_ms, 1_000);
        assert_eq!(merged[1].1.width, 32);
        assert_eq!(merged[1].1.t_ms, 2_000);
        assert_eq!(merged[2].1.width, 160);
        assert_eq!(merged[2].1.t_ms, 3_000);
    }

    #[test]
    fn prepare_visuals_shares_decoded_rgba_without_duplicating_and_matches_serial() {
        let kf = |index: usize, t: u64| model::Keyframe {
            index,
            t,
            reason: model::KeyframeReason::Click,
            file: format!("frames/frame-{index:02}.png"),
            event: "tap".into(),
            said: None,
            mark_id: None,
            cursor: None,
        };
        let make_frame = |t: u64, seed: u8| {
            let pixels: Vec<u8> = (0..(240 * 180 * 4))
                .map(|i| seed.wrapping_add((i % 211) as u8))
                .collect();
            RgbaFrame::new(t, 240, 180, pixels)
        };
        let decoded = vec![
            make_frame(1_000, 10),
            make_frame(10_000, 90),
            make_frame(20_000, 170),
        ];
        let snapshots: Vec<Vec<u8>> = decoded.iter().map(|f| (*f.rgba).clone()).collect();
        let cache = decoded.clone();
        for (a, b) in cache.iter().zip(&decoded) {
            assert!(std::sync::Arc::ptr_eq(&a.rgba, &b.rgba));
            assert_eq!(std::sync::Arc::strong_count(&a.rgba), 2);
        }
        let preview: Vec<_> = [1_000_u64, 10_000, 20_000]
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    kf(i + 1, t),
                    RgbaFrame::new(t, 16, 12, vec![0; 16 * 12 * 4]),
                )
            })
            .collect();
        let (merged, matched) = merge_full_keyframes(preview, decoded);
        assert_eq!(matched, 3);
        for (cached, (_, frame)) in cache.iter().zip(&merged) {
            assert!(std::sync::Arc::ptr_eq(&cached.rgba, &frame.rgba));
            assert_eq!(std::sync::Arc::strong_count(&cached.rgba), 2);
        }
        let target = TargetInfo {
            mode: CaptureMode::Window,
            display_id: 1,
            window_id: Some(7),
            app: Some("App".into()),
            bundle_id: None,
            window_title: None,
            frame: model::TargetFrame {
                x: 0.0,
                y: 0.0,
                width: 240.0,
                height: 180.0,
                scale: 1.0,
            },
        };
        let cached_ptrs: Vec<_> = cache
            .iter()
            .map(|f| std::sync::Arc::as_ptr(&f.rgba))
            .collect();
        let prepared = prepare_visuals(
            merged,
            None,
            None,
            &target,
            25_000,
            &[],
            &[],
            &[],
            &windows::ActivityLog::default(),
        )
        .expect("prepared visuals");

        // Cached decoded frames remain untouched and return to unique ownership.
        for ((cached, &orig_ptr), orig_bytes) in cache.iter().zip(&cached_ptrs).zip(&snapshots) {
            assert_eq!(std::sync::Arc::as_ptr(&cached.rgba), orig_ptr);
            assert_eq!(std::sync::Arc::strong_count(&cached.rgba), 1);
            assert_eq!(cached.rgba.as_slice(), orig_bytes.as_slice());
        }

        // Order and bytes match serial contact-sheet + stamped PNG rendering.
        let mut reference: Vec<_> = cache
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (
                    kf(i + 1, f.t_ms),
                    RgbaFrame::new(f.t_ms, f.width, f.height, (*f.rgba).clone()),
                )
            })
            .collect();
        let expected_sheet = crate::contact_sheet::encode(
            &render::render_contact_sheet_for_duration(25_000, &reference),
        )
        .unwrap();
        assert_eq!(prepared.contact_sheet_webp, expected_sheet);
        render::stamp_keyframe_badges(&mut reference);
        let expected_pngs: Vec<_> = reference
            .iter()
            .map(|(k, f)| (k.file.clone(), render::encode_png(f).unwrap()))
            .collect();
        assert_eq!(prepared.frame_pngs.len(), expected_pngs.len());
        for ((got_file, got_png), (exp_file, exp_png)) in
            prepared.frame_pngs.iter().zip(&expected_pngs)
        {
            assert_eq!(got_file, exp_file);
            let got_rgba = render::decode_png(std::io::Cursor::new(got_png)).unwrap();
            let exp_rgba = render::decode_png(std::io::Cursor::new(exp_png)).unwrap();
            assert_eq!(
                (got_rgba.width, got_rgba.height),
                (exp_rgba.width, exp_rgba.height)
            );
            assert_eq!(got_rgba.rgba.as_slice(), exp_rgba.rgba.as_slice());
        }

        // Uniquely owned frames match serial encoding byte-for-byte (both WebP and PNGs).
        let unique_selected: Vec<_> = cache
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (
                    kf(i + 1, f.t_ms),
                    RgbaFrame::new(f.t_ms, f.width, f.height, (*f.rgba).clone()),
                )
            })
            .collect();
        let unique_prepared = prepare_visuals(
            unique_selected,
            None,
            None,
            &target,
            25_000,
            &[],
            &[],
            &[],
            &windows::ActivityLog::default(),
        )
        .expect("unique prepared visuals");
        assert_eq!(unique_prepared.contact_sheet_webp, expected_sheet);
        assert_eq!(unique_prepared.frame_pngs, expected_pngs);

        // Cache lookup returns the original Arc allocation without copying.
        let lookup = movie_keyframes_with_cache(PathBuf::from("unused.mp4"), 0, cache);
        let fetched = lookup(&[20_000, 1_000]).unwrap();
        assert_eq!(fetched.len(), 2);
        assert_eq!(std::sync::Arc::as_ptr(&fetched[0].rgba), cached_ptrs[2]);
        assert_eq!(std::sync::Arc::as_ptr(&fetched[1].rgba), cached_ptrs[0]);
        assert_eq!(std::sync::Arc::strong_count(&fetched[0].rgba), 1);
    }

    fn display() -> TargetInfo {
        TargetInfo {
            mode: CaptureMode::Display,
            app: Some("OpenCode".into()),
            bundle_id: Some("anomaly.opencode-rune".into()),
            window_title: Some("OpenCode".into()),
            window_id: None,
            display_id: 1,
            frame: crate::model::TargetFrame {
                x: 0.0,
                y: 0.0,
                width: 1000.0,
                height: 500.0,
                scale: 2.0,
            },
        }
    }

    fn window(
        id: u32,
        app: &str,
        bundle: &str,
        bounds: [i32; 4],
        layer: i32,
    ) -> crate::model::WindowEntry {
        crate::model::WindowEntry {
            id,
            app: app.into(),
            bundle_id: Some(bundle.into()),
            regular: layer == 0,
            title: format!("{app} window"),
            bounds,
            layer,
            frontmost: false,
        }
    }

    fn ink_mark(id: &str, t0: u64, box_norm: [f32; 4]) -> Mark {
        Mark {
            id: id.into(),
            strokes: Vec::new(),
            t0,
            t1: t0 + 200,
            box_norm,
            shape: Shape::Circle,
            from: None,
            to: None,
            pin: None,
            on: None,
            description: String::new(),
            frame: None,
        }
    }

    #[test]
    fn ink_on_an_accessory_apps_card_names_that_app() {
        let deadbolt = window(
            2,
            "Deadbolt",
            "com.thoughtbot.deadbolt",
            [520, 120, 450, 340],
            26,
        );
        let opencode = window(1, "OpenCode", "anomaly.opencode-rune", [0, 0, 1000, 500], 0);
        let windows = vec![
            crate::model::WindowSnapshot {
                t: 0,
                windows: vec![deadbolt.clone(), opencode.clone()],
            },
            // Deadbolt's card was dismissed at 5.437 s.
            crate::model::WindowSnapshot {
                t: 5_437,
                windows: vec![opencode.clone()],
            },
        ];
        // Four marks on the card (centres inside 520..970 × 120..460), one on the editor behind.
        let marks = vec![
            ink_mark("m1", 581, [0.60, 0.40, 0.62, 0.42]),
            ink_mark("m2", 900, [0.70, 0.50, 0.72, 0.52]),
            ink_mark("m3", 1_400, [0.80, 0.60, 0.82, 0.62]),
            ink_mark("m4", 1_804, [0.55, 0.30, 0.57, 0.32]),
            ink_mark("m5", 2_000, [0.10, 0.10, 0.12, 0.12]),
        ];
        let mut target = display();
        promote_display_target(&mut target, &marks, &[], &windows);
        assert_eq!(target.app.as_deref(), Some("Deadbolt"));
        assert_eq!(target.bundle_id.as_deref(), Some("com.thoughtbot.deadbolt"));
        assert_eq!(target.window_title.as_deref(), Some("Deadbolt window"));
        assert_eq!(target.mode, CaptureMode::Display, "still a display capture");
        // A click is ink too, and a click on the card after it closed lands on the editor.
        let clicks = vec![crate::model::InteractionEvent::Click {
            t: 6_000,
            x: 0.6,
            y: 0.2,
            button: None,
            label: None,
            role: None,
        }];
        let mut later = display();
        promote_display_target(&mut later, &[], &clicks, &windows);
        assert_eq!(later.bundle_id.as_deref(), Some("anomaly.opencode-rune"));
    }

    #[test]
    fn ink_split_between_windows_promotes_neither() {
        let card = window(
            2,
            "Deadbolt",
            "com.thoughtbot.deadbolt",
            [520, 120, 450, 340],
            26,
        );
        let editor = window(1, "OpenCode", "anomaly.opencode-rune", [0, 0, 1000, 500], 0);
        let windows = [crate::model::WindowSnapshot {
            t: 0,
            windows: vec![card, editor],
        }];
        let marks = vec![
            ink_mark("m1", 100, [0.60, 0.40, 0.62, 0.42]),
            ink_mark("m2", 200, [0.10, 0.10, 0.12, 0.12]),
            ink_mark("m3", 300, [0.20, 0.20, 0.22, 0.22]),
        ];
        let mut target = display();
        promote_display_target(&mut target, &marks, &[], &windows);
        assert_eq!(
            target.app.as_deref(),
            Some("OpenCode"),
            "one of three is not most"
        );
        // A window capture, or ink with no snapshot at all, is left alone.
        let mut window_capture = display();
        window_capture.mode = CaptureMode::Window;
        promote_display_target(&mut window_capture, &marks, &[], &windows);
        assert_eq!(window_capture.app.as_deref(), Some("OpenCode"));
        let mut never = display();
        promote_display_target(&mut never, &[], &[], &windows);
        assert_eq!(never.app.as_deref(), Some("OpenCode"));
    }

    #[test]
    fn a_flag_is_a_moment_not_ink() {
        let card = window(
            2,
            "Deadbolt",
            "com.thoughtbot.deadbolt",
            [520, 120, 450, 340],
            26,
        );
        let windows = [crate::model::WindowSnapshot {
            t: 0,
            windows: vec![card],
        }];
        let mut flag = ink_mark("f1", 100, [0.0, 0.0, 1.0, 1.0]);
        flag.shape = Shape::Flag;
        let mut target = display();
        promote_display_target(&mut target, &[flag], &[], &windows);
        assert_eq!(target.app.as_deref(), Some("OpenCode"));
    }

    struct GatedTranscriber {
        started: std::sync::mpsc::Sender<()>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl transcribe::Transcriber for GatedTranscriber {
        fn transcribe(&self, _audio: &RecordedAudio) -> Result<Option<TranscriptData>> {
            let _ = self.started.send(());
            let _ = self
                .release
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv();
            Ok(Some(TranscriptData {
                source: "test".into(),
                text: "hello world".into(),
                words: vec![
                    crate::model::WordTiming {
                        t0: 500,
                        t1: 700,
                        text: "hello".into(),
                    },
                    crate::model::WordTiming {
                        t0: 800,
                        t1: 1_100,
                        text: "world".into(),
                    },
                ],
                ..Default::default()
            }))
        }
    }

    #[test]
    fn a_slow_clip_transcript_publishes_the_bundle_and_delivers_words_later() {
        let root = std::env::temp_dir().join(make_bundle_id());
        let bundle_dir = root.join("clip.scrawl");
        std::fs::create_dir_all(&root).unwrap();
        let movie = root.join("recording.mp4");
        std::fs::write(&movie, b"movie").unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let transcriber = Arc::new(GatedTranscriber {
            started: started_tx,
            release: Mutex::new(release_rx),
        });
        let recording = capture::ScreenRecording {
            frames: Vec::new(),
            video: Some(capture::Movie::written(movie, 250)),
            duration_ms: 12_000,
            no_screen: None,
        };
        let audio = RecordedAudio::new(vec![0.25; 1_600], 16_000, 0, Vec::new());
        let dir = bundle_dir.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let result = finalize_clip_bundle(
                &dir,
                display(),
                recording,
                Some(audio),
                None,
                Some(transcriber),
            );
            let _ = done_tx.send(result);
        });
        let result = match done_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(result) => result,
            Err(error) => {
                let _ = release_tx.send(());
                let _ = worker.join();
                let _ = std::fs::remove_dir_all(&root);
                panic!("clip finalizer waited for slow transcription: {error}");
            }
        };
        let finalized = result.expect("clip finalized");
        assert!(
            started_rx
                .recv_timeout(std::time::Duration::from_secs(2))
                .is_ok(),
            "background transcription started"
        );
        assert!(finalized.deferred_transcript.is_some());
        assert!(finalized.bundle.transcript.words.is_empty());
        let manifest = crate::bundle::read_manifest(&finalized.dir).unwrap();
        assert!(manifest.transcript.words.is_empty());
        assert_eq!(manifest.video_offset_ms, 250);
        release_tx.send(()).unwrap();
        let deferred = finalized.deferred_transcript.unwrap();
        let words = deferred.wait_movie_words();
        assert_eq!(
            words
                .iter()
                .map(|word| (word.t0, word.t1, word.text.as_str()))
                .collect::<Vec<_>>(),
            vec![(250, 450, "hello"), (550, 850, "world")]
        );
        let manifest = crate::bundle::read_manifest(&finalized.dir).unwrap();
        assert_eq!(manifest.transcript.text, "hello world");
        assert_eq!(manifest.transcript.words.len(), 2);
        assert_eq!(
            (
                manifest.transcript.words[0].t0,
                manifest.transcript.words[0].t1
            ),
            (500, 700)
        );
        worker.join().unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_deferred_transcript_skips_a_removed_bundle() {
        let root = std::env::temp_dir().join(make_bundle_id());
        let bundle_dir = root.join("gone.scrawl");
        std::fs::create_dir_all(&bundle_dir).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        tx.send(TranscriptData {
            source: "test".into(),
            text: "late words".into(),
            words: vec![crate::model::WordTiming {
                t0: 600,
                t1: 900,
                text: "late".into(),
            }],
            ..Default::default()
        })
        .unwrap();
        drop(tx);
        let deferred = DeferredTranscript {
            rx,
            bundle_dir: bundle_dir.clone(),
            video_offset_ms: 300,
        };
        assert_eq!(deferred.video_offset_ms(), 300);
        std::fs::remove_dir_all(&bundle_dir).unwrap();
        let words = deferred.wait_movie_words();
        assert_eq!(words.len(), 1);
        assert_eq!((words[0].t0, words[0].t1), (300, 600));
        assert!(!bundle_dir.exists(), "a removed bundle stays removed");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn memory_backed_audio_write_failure_fails_bundle_finalization() {
        let root = std::env::temp_dir().join(make_bundle_id());
        let bundle_dir = root.join("clip.scrawl");
        std::fs::create_dir_all(bundle_dir.join("audio.wav")).unwrap();
        let movie = root.join("recording.mp4");
        std::fs::write(&movie, b"movie").unwrap();
        let audio = RecordedAudio::new(vec![0.25; 1_600], 16_000, 0, Vec::new());

        let recording = capture::ScreenRecording {
            frames: Vec::new(),
            video: Some(capture::Movie::written(movie.clone(), 0)),
            duration_ms: 1_000,
            no_screen: None,
        };
        let clip = match finalize_clip_bundle(
            &bundle_dir,
            display(),
            recording,
            Some(audio.clone()),
            None,
            None,
        ) {
            Ok(_) => panic!("clip finalization must not drop memory-backed audio"),
            Err(error) => error,
        };
        assert!(
            clip.to_string()
                .contains("could not write the capture's audio"),
            "unexpected error: {clip:#}"
        );

        let recording = capture::ScreenRecording {
            frames: Vec::new(),
            video: Some(capture::Movie::written(movie, 0)),
            duration_ms: 1_000,
            no_screen: None,
        };
        let capture = match finalize_capture_bundle_for_config(
            &bundle_dir,
            display(),
            recording,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Some(audio),
            None,
            windows::ActivityLog::default(),
            None,
            None,
        ) {
            Ok(_) => panic!("capture finalization must not drop memory-backed audio"),
            Err(error) => error,
        };
        assert!(
            capture
                .to_string()
                .contains("could not write the capture's audio"),
            "unexpected error: {capture:#}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
