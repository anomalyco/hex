//! iPhone sources: a live cabled capture mirrored through `scrawl-helper`, and recordings made
//! in-app with ScrawlKit. Both become ordinary `.scrawl` bundles whose keyframes are decoded
//! from the phone's own video, never from a screenshot of the mirror window.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::capture::{Event, SharedCaptureTelemetry};
use crate::delivery::{Delivery, Outcome};
use crate::helper::{self, FrameTimes, PhoneDevice};
use crate::log::scrawl_log;
use crate::model::{
    CaptureMode, ContextChange, DeviceInfo, InteractionEvent, RgbaFrame, ScrawlBundle, ScreenSpan,
    Stroke, TargetFrame, TargetInfo,
};

/// Keyframes are decoded from the native video and fit to this long edge (736×1600 for a
/// 1320×2868 phone): every UI point stays resolvable, and agents downsample anything larger.
pub const PHONE_FRAME_EDGE: u32 = 1600;
/// Candidate frames for keyframe selection only need enough detail for scene detection.
const CANDIDATE_EDGE: u32 = 320;
const MAX_CANDIDATES: u64 = 480;

#[derive(Default)]
struct MirrorState {
    device: Option<PhoneDevice>,
    rect: Option<[f32; 4]>,
    recording_epoch_ms: Option<u64>,
    recording_instant: Option<Instant>,
    markers_epoch_ms: Vec<u64>,
    finished: Option<(PathBuf, u64)>,
    ended: bool,
    error: Option<String>,
}

/// A running mirror: the helper's floating window shows the phone, records its native video
/// with the Mac's microphone into the bundle, and reports where the picture is on screen so
/// pointer and pen input normalize into phone-screen coordinates.
pub struct PhoneSession {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    reader: Option<JoinHandle<()>>,
    state: Arc<Mutex<MirrorState>>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    started_at: Instant,
    session_epoch_ms: u64,
    /// Held while the mirror records (not while it only previews).
    busy: Option<crate::retention::Recording>,
}

pub struct PhoneRecording {
    pub movie: PathBuf,
    pub device: PhoneDevice,
    /// How long after Scrawl's session clock started the movie's first frame arrived.
    pub offset_ms: u64,
    /// M presses in the mirror, on the movie's clock.
    pub flags: Vec<u64>,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "lowercase")]
enum MirrorEvent {
    Device(PhoneDevice),
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Recording {
        #[serde(rename = "startedAt")]
        started_at: u64,
    },
    Marker {
        at: u64,
    },
    Finished {
        path: PathBuf,
        #[serde(rename = "durationMs")]
        duration_ms: u64,
    },
    Cancelled,
    Warning {
        message: String,
    },
    Error {
        message: String,
    },
}

impl PhoneSession {
    /// Opens the live iPhone mirror window in preview mode without recording to disk yet.
    pub fn start_preview(
        device_id: Option<&str>,
        hidden: bool,
        telemetry: Option<Arc<SharedCaptureTelemetry>>,
    ) -> Result<Self> {
        Self::spawn_mirror(None, hidden, device_id, telemetry, true)
    }

    /// `telemetry` (when capturing through the app) receives the mirror's on-screen rect as the
    /// capture target, and hears when the helper ends the capture on its own. Without
    /// `narration` the movie has no audio and the mirror never opens a microphone: the host
    /// records the narration itself.
    pub fn start(
        movie: &Path,
        device_id: Option<&str>,
        telemetry: Option<Arc<SharedCaptureTelemetry>>,
        narration: bool,
    ) -> Result<Self> {
        Self::spawn_mirror(Some(movie), false, device_id, telemetry, narration)
    }

    fn spawn_mirror(
        movie: Option<&Path>,
        hidden: bool,
        device_id: Option<&str>,
        telemetry: Option<Arc<SharedCaptureTelemetry>>,
        narration: bool,
    ) -> Result<Self> {
        let session_epoch_ms = crate::pipeline::now_epoch_ms();
        let recording = movie.map(|_| crate::retention::Recording::start());
        let mut command = Command::new(helper::path()?);
        command.arg("mirror");
        if let Some(movie) = movie {
            command.arg("--out").arg(movie);
        } else {
            command.arg("--preview");
            if hidden {
                command.arg("--hidden");
            }
        }
        if let Some(id) = device_id
            && !id.is_empty()
        {
            command.arg("--device").arg(id);
        }
        // Narration comes from the Mac's microphone: the chosen one, if any.
        if !narration {
            command.arg("--no-microphone");
        } else if let Some(choice) = crate::mic::choice() {
            command.args([
                "--microphone",
                &choice.id,
                "--microphone-name",
                &choice.name,
            ]);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("Could not start the iPhone mirror")?;
        if let Some(telemetry) = &telemetry {
            telemetry.set_capture_source_pid(child.id());
        }
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().context("No mirror output")?;
        if let Some(stderr) = child.stderr.take() {
            let _ = std::thread::Builder::new()
                .name("scrawl-phone-stderr".into())
                .spawn(move || {
                    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                        let trimmed = line.trim();
                        if !trimmed.is_empty() {
                            scrawl_log(trimmed);
                        }
                    }
                });
        }
        let state = Arc::new(Mutex::new(MirrorState::default()));
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader_state = Arc::clone(&state);
        let reader_cancelled = Arc::clone(&cancelled);
        let reader = std::thread::Builder::new()
            .name("scrawl-phone".into())
            .spawn(move || {
                for line in BufReader::new(stdout).lines() {
                    let Ok(line) = line else { break };
                    let Ok(event) = serde_json::from_str::<MirrorEvent>(&line) else {
                        continue;
                    };
                    let mut state = reader_state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    match event {
                        MirrorEvent::Device(device) => {
                            state.device = Some(device);
                        }
                        MirrorEvent::Rect {
                            x,
                            y,
                            width,
                            height,
                        } => {
                            let rect = [x as f32, y as f32, width as f32, height as f32];
                            state.rect = Some(rect);
                            if let Some(telemetry) = &telemetry {
                                *telemetry
                                    .target_frame
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                                    TargetFrame {
                                        x,
                                        y,
                                        width,
                                        height,
                                        scale: 2.0,
                                    };
                                if telemetry
                                    .selecting
                                    .load(std::sync::atomic::Ordering::Acquire)
                                {
                                    telemetry.set_picker_rect(Some((rect, 3)));
                                }
                            }
                        }
                        MirrorEvent::Recording { started_at } => {
                            state.recording_epoch_ms = Some(started_at);
                            state.recording_instant = Some(Instant::now());
                            if let Some(telemetry) = &telemetry {
                                telemetry
                                    .active
                                    .store(true, std::sync::atomic::Ordering::Release);
                            }
                        }
                        MirrorEvent::Marker { at } => state.markers_epoch_ms.push(at),
                        MirrorEvent::Finished { path, duration_ms } => {
                            state.finished = Some((path, duration_ms));
                            state.ended = true;
                        }
                        MirrorEvent::Cancelled => {
                            state.ended = true;
                        }
                        MirrorEvent::Warning { message } => {
                            scrawl_log(format!("iPhone mirror: {message}"));
                        }
                        MirrorEvent::Error { message } => {
                            scrawl_log(format!("iPhone mirror: {message}"));
                            state.error = Some(message);
                            state.ended = true;
                        }
                    }
                }
                reader_state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .ended = true;
                // The helper ended; if Scrawl didn't ask (phone unplugged, no phone, denied),
                // let the app finish or cancel the capture.
                if !reader_cancelled.load(std::sync::atomic::Ordering::Acquire)
                    && let Some(telemetry) = &telemetry
                {
                    let _ = telemetry.ui_sender.try_send(Event::PhoneEnded);
                }
            })
            .context("Could not watch the iPhone mirror")?;
        Ok(Self {
            child: Some(child),
            stdin,
            reader: Some(reader),
            state,
            cancelled,
            started_at: Instant::now(),
            session_epoch_ms,
            busy: recording,
        })
    }

    /// Puts the session's clock origin at `epoch_ms` (a host's capture start) rather than when
    /// the mirror was spawned, so the recording's `offset_ms` is measured from there.
    pub fn clock_from(&mut self, epoch_ms: u64) {
        self.session_epoch_ms = epoch_ms;
    }

    /// Transitions an open preview session into active movie recording.
    pub fn begin_recording(&mut self, movie: &Path) {
        self.started_at = Instant::now();
        self.session_epoch_ms = crate::pipeline::now_epoch_ms();
        self.busy
            .get_or_insert_with(crate::retention::Recording::start);
        {
            let mut state = self.lock();
            state.recording_epoch_ms = None;
            state.recording_instant = None;
            state.markers_epoch_ms.clear();
        }
        self.send(&format!("start {}", movie.display()));
    }

    pub fn show_preview(&mut self) {
        self.send("show");
    }

    pub fn hide_preview(&mut self) {
        self.send("hide");
    }

    pub fn device(&self) -> Option<PhoneDevice> {
        self.lock().device.clone()
    }

    pub fn rect(&self) -> Option<[f32; 4]> {
        self.lock().rect
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.lock()
            .recording_instant
            .map_or(0, |t| t.elapsed().as_millis() as u64)
    }

    /// Whether the movie has started (or the capture already ended).
    pub fn has_recording(&self) -> bool {
        let state = self.lock();
        state.recording_epoch_ms.is_some() || state.finished.is_some()
    }

    /// Whether the helper process has finished, cancelled, or exited with an error.
    pub fn has_ended(&self) -> bool {
        let state = self.lock();
        state.ended || state.finished.is_some() || state.error.is_some()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MirrorState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn send(&mut self, command: &str) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{command}");
            let _ = stdin.flush();
        }
    }

    fn wait(&mut self, timeout: Duration) {
        self.stdin.take();
        if let Some(ref mut child) = self.child {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }

    fn cancel_async(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        self.send("cancel");
        self.stdin.take();
        let child = self.child.take();
        let reader = self.reader.take();
        if child.is_some() || reader.is_some() {
            std::thread::spawn(move || {
                if let Some(mut child) = child {
                    let deadline = Instant::now() + Duration::from_secs(2);
                    while Instant::now() < deadline {
                        if matches!(child.try_wait(), Ok(Some(_))) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                }
                if let Some(reader) = reader {
                    let _ = reader.join();
                }
            });
        }
    }

    /// Stops recording and waits for the helper to finalize the movie.
    pub fn stop(mut self) -> Result<PhoneRecording> {
        // Asked to end, so its end is no `PhoneEnded`.
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        self.send("stop");
        self.wait(Duration::from_secs(15));
        let state = std::mem::take(&mut *self.lock());
        let Some((movie, _)) = state.finished else {
            bail!(
                "{}",
                state
                    .error
                    .unwrap_or_else(|| "The iPhone recording did not finish".into())
            );
        };
        let device = state.device.context("No iPhone was attached")?;
        let started = state.recording_epoch_ms.unwrap_or(self.session_epoch_ms);
        Ok(PhoneRecording {
            movie,
            device,
            offset_ms: started.saturating_sub(self.session_epoch_ms),
            flags: state
                .markers_epoch_ms
                .iter()
                .map(|at| at.saturating_sub(started))
                .collect(),
        })
    }

    pub fn cancel(mut self) {
        self.cancel_async();
    }
}

impl Drop for PhoneSession {
    fn drop(&mut self) {
        self.cancel_async();
    }
}

/// Everything a phone movie needs to become a bundle, on the movie's clock.
pub struct MovieCapture {
    pub movie: PathBuf,
    pub target: TargetInfo,
    pub device: DeviceInfo,
    pub events: Vec<InteractionEvent>,
    pub strokes: Vec<Stroke>,
    pub flags: Vec<u64>,
    pub note: Option<String>,
    /// What the app said about itself (ScrawlKit context and screens).
    pub context: BTreeMap<String, String>,
    pub context_changes: Vec<ContextChange>,
    pub screens: Vec<ScreenSpan>,
}

/// Narration the host recorded itself, for a mirror started without it.
pub struct HostNarration<'a> {
    /// On the movie's clock ([`crate::audio::RecordedAudio::since`] its first frame).
    pub audio: Option<crate::audio::RecordedAudio>,
    pub transcriber: Option<&'a dyn crate::transcribe::Transcriber>,
}

/// `app` is the display name and `bundle_id` the identifier; an old timeline without a bundle
/// ID falls back to the name for both.
pub fn phone_target(
    name: &str,
    app: Option<&str>,
    bundle_id: Option<&str>,
    width: u32,
    height: u32,
) -> TargetInfo {
    let bundle_id = bundle_id.filter(|id| !id.is_empty()).or(app);
    TargetInfo {
        mode: CaptureMode::Device,
        app: Some(app.or(bundle_id).unwrap_or(name).to_owned()),
        bundle_id: bundle_id.map(str::to_owned),
        window_title: None,
        window_id: None,
        display_id: 0,
        frame: TargetFrame {
            x: 0.0,
            y: 0.0,
            width: f64::from(width),
            height: f64::from(height),
            scale: 1.0,
        },
    }
}

/// Builds a bundle from a phone movie already inside `bundle_dir`: narration transcribed with
/// word timings, keyframes chosen on small candidate frames and then decoded again from the
/// native video.
pub fn build_movie_bundle(
    bundle_dir: &Path,
    capture: MovieCapture,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    build_movie_bundle_with(bundle_dir, capture, None, None)
}

fn build_movie_bundle_with(
    bundle_dir: &Path,
    mut capture: MovieCapture,
    agent_context: Option<bool>,
    narration: Option<HostNarration<'_>>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    let started_at = Instant::now();
    let wav = bundle_dir.join("audio.wav");
    let mut mark_times: Vec<u64> = crate::sketch::marks_of(&capture.strokes)
        .into_iter()
        .map(|m| m.t1)
        .chain(capture.flags.iter().copied())
        .collect();
    mark_times.sort_unstable();
    mark_times.dedup();
    let hosted = narration.is_some();
    let ((transcript, audio_ms, transcribe_ms, audio_err, audio_stopped_at_ms), joined) =
        std::thread::scope(|scope| {
            let base_target = capture.target.clone();
            let strokes_ref = &capture.strokes;
            let events_ref = &capture.events;
            let flags_ref = &capture.flags;
            let movie_ref = &capture.movie;
            let frames = scope.spawn(move || -> Result<_> {
                let probe = helper::probe(movie_ref)?;
                ensure!(probe.duration_ms > 0, "The recording is empty");
                let mut target = base_target;
                if probe.width > 0 && probe.height > 0 {
                    target.frame.width = f64::from(probe.width);
                    target.frame.height = f64::from(probe.height);
                }
                let every = (probe.duration_ms / MAX_CANDIDATES).max(250);
                let t0 = Instant::now();
                let budget = crate::model::keyframe_budget(probe.duration_ms);
                // With a mark for every slot, only the frames under the marks are needed, unless
                // marks on one screen share a keyframe and leave slots for other moments.
                if mark_times.len() >= budget {
                    let direct =
                        helper::frames(movie_ref, FrameTimes::At(&mark_times), PHONE_FRAME_EDGE);
                    let decode_ms = t0.elapsed().as_millis() as u64;
                    if let Ok(raw_frames) = direct
                        && !raw_frames.is_empty()
                    {
                        let mut preview_marks = crate::sketch::marks_of(strokes_ref);
                        for (i, &t) in flags_ref.iter().enumerate() {
                            preview_marks.push(crate::model::Mark {
                                id: format!("f{}", i + 1),
                                strokes: Vec::new(),
                                t0: t,
                                t1: t,
                                box_norm: [0.0, 0.0, 1.0, 1.0],
                                shape: crate::model::Shape::Flag,
                                from: None,
                                to: None,
                                pin: None,
                                on: None,
                                description: "flagged this moment".into(),
                                frame: None,
                            });
                        }
                        let preview = crate::keyframes::select_keyframes(
                            &raw_frames,
                            strokes_ref,
                            &mut preview_marks,
                            events_ref,
                            &crate::model::TranscriptData::default(),
                            budget,
                        );
                        if preview.len() == budget
                            && preview
                                .iter()
                                .all(|(k, _)| k.reason == crate::model::KeyframeReason::Mark)
                        {
                            let prep = crate::pipeline::prepare_visuals(
                                preview,
                                raw_frames.first(),
                                None,
                                &target,
                                probe.duration_ms,
                                strokes_ref,
                                &preview_marks,
                                events_ref,
                                &crate::windows::ActivityLog::default(),
                            );
                            return Ok((probe, raw_frames, decode_ms, true, prep));
                        }
                    }
                }
                let res = helper::frames(movie_ref, FrameTimes::Every(every), CANDIDATE_EDGE)?;
                Ok((probe, res, t0.elapsed().as_millis() as u64, false, None))
            });
            let audio_started = Instant::now();
            let (transcriber, exported) = match narration {
                Some(HostNarration { audio, transcriber }) => {
                    let written = audio.map(|audio| -> Result<_> {
                        let bytes = audio.wav_bytes_16k()?;
                        crate::routing::undo::write_private(&wav, &bytes)?;
                        Ok(audio)
                    });
                    (transcriber, written.transpose())
                }
                None => (
                    None,
                    helper::export_audio(&capture.movie, &wav)
                        .and_then(|()| crate::audio::recorded_audio_from_wav(std::fs::read(&wav)?))
                        .map(Some),
                ),
            };
            let audio_ms = audio_started.elapsed().as_millis() as u64;
            let (audio, audio_err) = match exported {
                Ok(a) => (a, None),
                Err(e) => (None, Some(e)),
            };
            let audio_stopped_at_ms = audio.as_ref().and_then(|audio| audio.audio_stopped_at_ms());
            let t0 = Instant::now();
            let wav_path = audio.as_ref().map(|_| wav.as_path());
            let transcript = match transcriber {
                Some(transcriber) => {
                    crate::transcribe::transcribe_with(wav_path, audio.as_ref(), transcriber)
                }
                None => crate::transcribe::transcribe(wav_path, audio.as_ref()),
            };
            let transcribe_ms = t0.elapsed().as_millis() as u64;
            (
                (
                    transcript,
                    audio_ms,
                    transcribe_ms,
                    audio_err,
                    audio_stopped_at_ms,
                ),
                frames.join(),
            )
        });
    let (probe, frames, candidates_ms, already_full, prepared) =
        joined.map_err(|_| anyhow::anyhow!("Frame decoding panicked"))??;
    if (hosted || probe.audio_tracks > 0)
        && let Some(error) = audio_err
    {
        scrawl_log(format!("Phone audio export failed: {error:#}"));
    }
    if probe.width > 0 && probe.height > 0 {
        capture.device.width = probe.width;
        capture.device.height = probe.height;
        capture.target.frame.width = f64::from(probe.width);
        capture.target.frame.height = f64::from(probe.height);
    }
    ensure!(!frames.is_empty(), "No frames could be decoded");
    let movie = capture.movie.clone();
    let extras = crate::pipeline::SourceExtras {
        source: Some("iphone".into()),
        device: Some(capture.device),
        context: capture.context,
        context_changes: capture.context_changes,
        screens: capture.screens,
        flags: capture.flags,
        agent_context,
        full_frames: (!already_full).then(|| -> crate::pipeline::FullFrames {
            Box::new(move |times: &[u64]| -> Result<Vec<RgbaFrame>> {
                helper::frames(&movie, FrameTimes::At(times), PHONE_FRAME_EDGE)
            })
        }),
        prepared,
        audio_stopped_at_ms,
        timings: crate::pipeline::StageTimings {
            started_at: Some(started_at),
            audio_ms: Some(audio_ms),
            candidates_ms: Some(candidates_ms),
            transcribe_ms: Some(transcribe_ms),
            ..Default::default()
        },
        ..Default::default()
    };
    crate::pipeline::build_bundle_from_parts(
        bundle_dir,
        capture.target,
        probe.duration_ms,
        frames,
        capture.strokes,
        capture.events,
        transcript,
        Some(capture.movie),
        capture.note,
        extras,
    )
}

/// Finishes a live capture: re-bases Scrawl's pointer and pen input onto the movie's clock.
pub fn finalize_live_capture(
    bundle_dir: &Path,
    recording: PhoneRecording,
    events: Vec<InteractionEvent>,
    strokes: Vec<Stroke>,
    note: Option<String>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    finalize_live_capture_for_config(bundle_dir, recording, events, strokes, note, None, None)
}

pub fn finalize_live_capture_for_config(
    bundle_dir: &Path,
    recording: PhoneRecording,
    mut events: Vec<InteractionEvent>,
    mut strokes: Vec<Stroke>,
    note: Option<String>,
    engine_cfg: Option<&crate::handoff::EngineConfig>,
    narration: Option<HostNarration<'_>>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    events.retain_mut(|event| event.rebase(recording.offset_ms));
    strokes.retain_mut(|stroke| stroke.rebase(recording.offset_ms));
    let device = &recording.device;
    let target = phone_target(&device.name, None, None, device.width, device.height);
    let info = DeviceInfo {
        name: device.name.clone(),
        capture: "mirror".into(),
        id: Some(device.id.clone()),
        model: Some(device.model.clone()),
        width: device.width,
        height: device.height,
        ..Default::default()
    };
    let built = build_movie_bundle_with(
        bundle_dir,
        MovieCapture {
            movie: recording.movie,
            target,
            device: info,
            events,
            strokes,
            flags: recording.flags,
            note,
            context: BTreeMap::new(),
            context_changes: Vec::new(),
            screens: Vec::new(),
        },
        engine_cfg.map(|cfg| cfg.experiment(crate::handoff::AGENT_CONTEXT)),
        narration,
    )?;
    // The native video is ~18 Mbps; re-encode it a minute from now (in the app).
    crate::retention::after_phone_capture(&built.0);
    Ok(built)
}

// MARK: ScrawlKit import

/// The `.json` ScrawlKit writes beside each in-app recording (seconds from the start, points in
/// screen coordinates).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    #[serde(default)]
    pub app: Option<String>,
    #[serde(default)]
    pub bundle_id: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub recorded_at: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub system: Option<String>,
    #[serde(default)]
    pub screen: Option<Screen>,
    #[serde(default)]
    pub markers: Vec<f64>,
    #[serde(default)]
    pub events: Vec<AppEvent>,
    #[serde(default)]
    pub touches: Vec<Touch>,
    #[serde(default)]
    pub strokes: Vec<TimelineStroke>,
    /// `CFBundleShortVersionString`; `version` is the build.
    #[serde(default)]
    pub short_version: Option<String>,
    /// App-defined values when the recording started.
    #[serde(default)]
    pub context: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub context_changes: Vec<TimelineContextChange>,
    /// Screen changes; the first is at 0 when the app named a screen before recording.
    #[serde(default)]
    pub screens: Vec<TimelineScreen>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TimelineContextChange {
    pub t: f64,
    pub key: String,
    #[serde(default)]
    pub value: serde_json::Value,
}

#[derive(Clone, Debug, Deserialize)]
pub struct TimelineScreen {
    pub t: f64,
    /// `null` when the app stopped naming a screen.
    #[serde(default)]
    pub name: Option<String>,
}

/// A context value as text: strings as they are, numbers and booleans spelled out, `null` none.
fn context_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

impl Timeline {
    fn context(&self) -> BTreeMap<String, String> {
        self.context
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), context_text(v)?)))
            .collect()
    }

    fn context_changes(&self) -> Vec<ContextChange> {
        let mut changes: Vec<ContextChange> = self
            .context_changes
            .iter()
            .map(|c| ContextChange {
                t: ms(c.t),
                key: c.key.clone(),
                value: context_text(&c.value),
            })
            .collect();
        changes.sort_by_key(|c| c.t);
        changes
    }

    fn screen_spans(&self, duration_ms: u64) -> Vec<ScreenSpan> {
        let changes: Vec<(u64, Option<String>)> = self
            .screens
            .iter()
            .map(|s| (ms(s.t), s.name.clone()))
            .collect();
        ScreenSpan::from_changes(&changes, duration_ms)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct TimelineStroke {
    pub t0: f64,
    pub t1: f64,
    #[serde(default)]
    pub points: Vec<[f64; 3]>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Screen {
    pub width: f64,
    pub height: f64,
    #[serde(default = "one")]
    pub scale: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Deserialize)]
pub struct AppEvent {
    pub t: f64,
    pub label: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Touch {
    pub t: f64,
    pub id: i64,
    pub x: f64,
    pub y: f64,
    pub phase: String,
    #[serde(default)]
    pub label: Option<String>,
}

fn ms(seconds: f64) -> u64 {
    if seconds.is_finite() && seconds > 0.0 {
        (seconds * 1_000.0).round() as u64
    } else {
        0
    }
}

/// Finger movement under this many points, held under this long, is a tap.
const TAP_SLOP_PT: f64 = 12.0;
const TAP_MS: u64 = 420;

/// Turns raw touch samples into taps and swipes, normalized to the screen.
pub fn touch_events(touches: &[Touch], screen: Screen) -> Vec<InteractionEvent> {
    let mut sorted = touches.to_vec();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));
    let (w, h) = (screen.width.max(1.0), screen.height.max(1.0));
    let norm = |touch: &Touch| {
        [
            (touch.x / w).clamp(0.0, 1.0) as f32,
            (touch.y / h).clamp(0.0, 1.0) as f32,
        ]
    };
    let mut open: Vec<(i64, Vec<Touch>)> = Vec::new();
    let mut out = Vec::new();
    let close = |samples: Vec<Touch>, out: &mut Vec<InteractionEvent>| {
        let (Some(first), Some(last)) = (samples.first(), samples.last()) else {
            return;
        };
        let travel = samples
            .iter()
            .map(|s| (s.x - first.x).hypot(s.y - first.y))
            .fold(0.0, f64::max);
        let (t0, t1) = (ms(first.t), ms(last.t));
        let [x0, y0] = norm(first);
        let hit_label = samples
            .iter()
            .find_map(|s| s.label.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if travel < TAP_SLOP_PT && t1.saturating_sub(t0) < TAP_MS {
            out.push(InteractionEvent::Click {
                t: t0,
                x: x0,
                y: y0,
                button: Some("touch".into()),
                label: hit_label.map(str::to_owned),
                role: None,
            });
        } else {
            let [x1, y1] = norm(last);
            let drag_label = if travel < TAP_SLOP_PT {
                Some(match hit_label {
                    Some(l) => format!("long press: {l}"),
                    None => "long press".into(),
                })
            } else {
                hit_label.map(str::to_owned)
            };
            out.push(InteractionEvent::Drag {
                t: t0,
                t1,
                x0,
                y0,
                x1,
                y1,
                label: drag_label,
                button: Some("touch".into()),
                path: samples.iter().map(norm).collect(),
            });
        }
    };
    for touch in sorted {
        let index = open.iter().position(|(id, _)| *id == touch.id);
        match (touch.phase.as_str(), index) {
            ("down", Some(i)) => {
                let (_, samples) = open.remove(i);
                close(samples, &mut out);
                open.push((touch.id, vec![touch]));
            }
            ("down", None) => open.push((touch.id, vec![touch])),
            ("up" | "cancel", Some(i)) => {
                let (_, mut samples) = open.remove(i);
                samples.push(touch);
                close(samples, &mut out);
            }
            ("up" | "cancel", None) => close(vec![touch], &mut out),
            (_, Some(i)) => open[i].1.push(touch),
            (_, None) => open.push((touch.id, vec![touch])),
        }
    }
    for (_, samples) in open {
        close(samples, &mut out);
    }
    out.sort_by_key(InteractionEvent::timestamp_ms);
    out
}

fn is_movie(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "mov" | "m4v"))
}

fn sibling(path: &Path, want_movie: bool) -> Option<PathBuf> {
    let stem = path.file_stem()?;
    let dir = path.parent()?;
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p != path && p.file_stem() == Some(stem))
        .find(|p| {
            if want_movie {
                is_movie(p)
            } else {
                p.extension().is_some_and(|e| e == "json")
            }
        })
}

/// Resolves what `scrawl import` was given into a movie and its timeline: a movie (timeline
/// beside it), a timeline (movie beside it), or nothing (the newest pair in ~/Downloads, where
/// AirDrop puts them).
pub fn resolve_import(
    path: Option<&Path>,
    timeline: Option<&Path>,
) -> Result<(PathBuf, Option<PathBuf>)> {
    let movie = match path {
        Some(path) if is_movie(path) => path.to_path_buf(),
        Some(path) => sibling(path, true)
            .with_context(|| format!("No .mp4 or .mov beside {}", path.display()))?,
        None => {
            let downloads =
                scrawl_router::user_dirs::download_dir().context("No Downloads folder")?;
            std::fs::read_dir(&downloads)?
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|p| is_movie(p) && sibling(p, false).is_some())
                .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
                .with_context(|| {
                    format!(
                        "No ScrawlKit recording (movie + .json) in {}",
                        downloads.display()
                    )
                })?
        }
    };
    ensure!(movie.is_file(), "{} does not exist", movie.display());
    let timeline = match (timeline, path) {
        (Some(t), _) => Some(t.to_path_buf()),
        (None, Some(p)) if !is_movie(p) => Some(p.to_path_buf()),
        _ => sibling(&movie, false),
    };
    Ok((movie, timeline))
}

/// `scrawl import`: a ScrawlKit recording becomes a bundle. Touches become taps and swipes
/// (ripples and trails on keyframes), markers become flags, app events land in the summary.
pub fn import(
    movie: &Path,
    timeline_path: Option<&Path>,
    bundle_dir: &Path,
    note: Option<String>,
) -> Result<(PathBuf, ScrawlBundle, String)> {
    let timeline: Timeline = match timeline_path {
        Some(path) => serde_json::from_slice(&std::fs::read(path)?)
            .with_context(|| format!("Invalid ScrawlKit timeline {}", path.display()))?,
        None => Timeline::default(),
    };
    std::fs::create_dir_all(bundle_dir)?;
    let ext = movie
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("mp4")
        .to_ascii_lowercase();
    let copied = bundle_dir.join(format!("recording.{ext}"));
    std::fs::copy(movie, &copied).context("Could not copy the recording")?;
    if let Some(path) = timeline_path {
        std::fs::copy(path, bundle_dir.join("timeline.json"))?;
    }

    let probe = helper::probe(&copied)?;
    let screen = timeline.screen.unwrap_or(Screen {
        width: f64::from(probe.width.max(1)),
        height: f64::from(probe.height.max(1)),
        scale: 1.0,
    });
    let mut events = touch_events(&timeline.touches, screen);
    events.extend(timeline.events.iter().map(|e| InteractionEvent::AppEvent {
        t: ms(e.t),
        label: e.label.clone(),
    }));
    events.sort_by_key(InteractionEvent::timestamp_ms);
    let (sw, sh) = (screen.width.max(1.0), screen.height.max(1.0));
    let strokes: Vec<Stroke> = timeline
        .strokes
        .iter()
        .filter_map(|s| {
            let t0 = ms(s.t0);
            let t1 = ms(s.t1).max(t0);
            let mut pts = Vec::with_capacity(s.points.len() * 3);
            for &[x, y, pt_t] in &s.points {
                let nx = ((x / sw).clamp(0.0, 1.0) * f64::from(crate::model::SCALE)).round() as i32;
                let ny = ((y / sh).clamp(0.0, 1.0) * f64::from(crate::model::SCALE)).round() as i32;
                let dt = ms(pt_t).saturating_sub(t0) as i32;
                pts.extend_from_slice(&[nx, ny, dt]);
            }
            (!pts.is_empty()).then_some(Stroke {
                t0,
                t1,
                fw: probe.width,
                fh: probe.height,
                on: None,
                pin: None,
                laser: false,
                pts,
            })
        })
        .collect();
    let name = timeline.device.clone().unwrap_or_else(|| "iPhone".into());
    let app = timeline.app.clone().filter(|a| !a.is_empty());
    let nonempty = |s: &Option<String>| s.clone().filter(|s| !s.is_empty());
    let device = DeviceInfo {
        name: name.clone(),
        capture: "scrawlkit".into(),
        system: timeline.system.clone(),
        width: probe.width,
        height: probe.height,
        screen: timeline.screen.map(|s| [s.width, s.height, s.scale]),
        app: app.clone(),
        app_version: nonempty(&timeline.version),
        app_short_version: nonempty(&timeline.short_version),
        ..Default::default()
    };
    let target = phone_target(
        &name,
        app.as_deref(),
        timeline.bundle_id.as_deref(),
        probe.width,
        probe.height,
    );
    build_movie_bundle(
        bundle_dir,
        MovieCapture {
            movie: copied,
            target,
            device,
            events,
            strokes,
            flags: timeline.markers.iter().map(|&t| ms(t)).collect(),
            note,
            context: timeline.context(),
            context_changes: timeline.context_changes(),
            screens: timeline.screen_spans(probe.duration_ms),
        },
    )
}

mod ingest;
pub use ingest::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(t: f64, id: i64, x: f64, y: f64, phase: &str) -> Touch {
        Touch {
            t,
            id,
            x,
            y,
            phase: phase.into(),
            label: None,
        }
    }

    #[test]
    fn touches_become_taps_swipes_and_long_presses() {
        let screen = Screen {
            width: 400.0,
            height: 800.0,
            scale: 3.0,
        };
        let events = touch_events(
            &[
                touch(1.0, 1, 200.0, 400.0, "down"),
                touch(1.08, 1, 202.0, 401.0, "up"),
                touch(2.0, 2, 200.0, 700.0, "down"),
                touch(2.1, 2, 200.0, 500.0, "move"),
                touch(2.2, 2, 200.0, 200.0, "up"),
                touch(3.0, 3, 100.0, 100.0, "down"),
                touch(3.9, 3, 101.0, 100.0, "up"),
                // A touch the system took over still ends.
                touch(5.0, 4, 300.0, 400.0, "down"),
                touch(5.1, 4, 380.0, 400.0, "cancel"),
            ],
            screen,
        );
        assert_eq!(events.len(), 4);
        assert!(matches!(
            &events[0],
            InteractionEvent::Click { t: 1000, x, y, button: Some(b), .. }
                if *x == 0.5 && *y == 0.5 && b == "touch"
        ));
        match &events[1] {
            InteractionEvent::Drag {
                t,
                t1,
                y0,
                y1,
                path,
                ..
            } => {
                assert_eq!((*t, *t1), (2000, 2200));
                assert!(*y0 > 0.85 && *y1 < 0.3);
                assert_eq!(path.len(), 3);
            }
            other => panic!("expected a swipe, got {other:?}"),
        }
        assert!(matches!(
            &events[2],
            InteractionEvent::Drag { label: Some(l), .. } if l == "long press"
        ));
        assert!(matches!(
            &events[3],
            InteractionEvent::Drag { t1: 5100, .. }
        ));
    }

    #[test]
    fn timeline_parses_scrawlkit_output() {
        let json = r#"{"app":"com.example.UpDown","version":"42","device":"iPhone","system":"27.0",
            "screen":{"width":440,"height":956,"scale":3},"recordedAt":"2026-10-13T16:40:00Z",
            "duration":12.5,"markers":[3.2],"events":[{"t":4.1,"label":"Done tapped"}],
            "touches":[{"t":4.0,"id":7,"x":220,"y":900,"phase":"down"},{"t":4.05,"id":7,"x":220,"y":900,"phase":"up"}]}"#;
        let timeline: Timeline = serde_json::from_str(json).unwrap();
        assert_eq!(timeline.markers, vec![3.2]);
        assert_eq!(timeline.events[0].label, "Done tapped");
        let events = touch_events(&timeline.touches, timeline.screen.unwrap());
        assert!(matches!(events[0], InteractionEvent::Click { t: 4000, .. }));
        // Timelines from before app context still parse, with none.
        assert!(timeline.short_version.is_none());
        assert!(timeline.context().is_empty() && timeline.context_changes().is_empty());
        assert!(timeline.screen_spans(12_500).is_empty());
    }

    #[test]
    fn timeline_parses_app_context_and_screens() {
        let json = r#"{"app":"OpenCode","bundleId":"ai.opencode.mobilecode","version":"354",
            "shortVersion":"1.4","duration":20,
            "context":{"server":"studio","session":"ses_1","build":7,"gone":null},
            "contextChanges":[{"t":9.5,"key":"session","value":null},{"t":4.25,"key":"session","value":"ses_2"}],
            "screens":[{"t":0,"name":"Sessions"},{"t":4.2,"name":"Settings › Experimental"},
                {"t":12,"name":null},{"t":15,"name":"Sessions"}]}"#;
        let timeline: Timeline = serde_json::from_str(json).unwrap();
        assert_eq!(timeline.short_version.as_deref(), Some("1.4"));
        assert_eq!(
            timeline.context(),
            BTreeMap::from([
                ("build".to_owned(), "7".to_owned()),
                ("server".to_owned(), "studio".to_owned()),
                ("session".to_owned(), "ses_1".to_owned()),
            ])
        );
        assert_eq!(
            timeline.context_changes(),
            vec![
                ContextChange {
                    t: 4_250,
                    key: "session".into(),
                    value: Some("ses_2".into()),
                },
                ContextChange {
                    t: 9_500,
                    key: "session".into(),
                    value: None,
                },
            ]
        );
        let span = |t0, t1, name: &str| ScreenSpan {
            t0,
            t1,
            name: name.into(),
        };
        assert_eq!(
            timeline.screen_spans(20_000),
            vec![
                span(0, 4_200, "Sessions"),
                span(4_200, 12_000, "Settings › Experimental"),
                span(15_000, 20_000, "Sessions"),
            ]
        );
    }

    #[test]
    fn phone_target_keeps_the_bundle_id_apart_from_the_display_name() {
        let target = phone_target(
            "iPhone",
            Some("OpenCode"),
            Some("ai.opencode.mobilecode"),
            10,
            20,
        );
        assert_eq!(target.app.as_deref(), Some("OpenCode"));
        assert_eq!(target.bundle_id.as_deref(), Some("ai.opencode.mobilecode"));
        // Older timelines only had the name.
        let old = phone_target("iPhone", Some("UpDown"), Some(""), 10, 20);
        assert_eq!(old.app.as_deref(), Some("UpDown"));
        assert_eq!(old.bundle_id.as_deref(), Some("UpDown"));
        let mirror = phone_target("Example iPhone", None, None, 10, 20);
        assert_eq!(mirror.app.as_deref(), Some("Example iPhone"));
        assert_eq!(mirror.bundle_id, None);
    }

    #[test]
    fn import_pairs_movie_and_timeline_by_name() {
        let dir = std::env::temp_dir().join(crate::pipeline::make_bundle_id());
        std::fs::create_dir_all(&dir).unwrap();
        let movie = dir.join("20261013T164000.mp4");
        let json = dir.join("20261013T164000.json");
        std::fs::write(&movie, b"x").unwrap();
        std::fs::write(&json, b"{}").unwrap();
        assert_eq!(
            resolve_import(Some(&movie), None).unwrap(),
            (movie.clone(), Some(json.clone()))
        );
        assert_eq!(
            resolve_import(Some(&json), None).unwrap(),
            (movie.clone(), Some(json.clone()))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn constant_time_compare_rejects_mismatches_and_empty_secrets() {
        let token = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
        assert!(constant_time_eq(token, token));
        assert!(!constant_time_eq("", token));
        assert!(!constant_time_eq(token, ""));
        assert!(!constant_time_eq("", ""));
        assert!(!constant_time_eq("short", token));
        assert!(!constant_time_eq(
            "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f91",
            token
        ));
        assert!(!constant_time_eq(&format!("{token}extra"), token));
    }

    #[test]
    fn setup_link_formats_and_escapes_urls_token_and_session() {
        let urls = vec![
            "http://100.64.0.12:47777/".to_owned(),
            "http://192.168.1.20:47777".to_owned(),
            "http://100.64.0.12:47777".to_owned(),
        ];
        let link =
            format_setup_link("updown://", &urls, "deadbeef0123", Some("ses_abc123")).unwrap();
        assert_eq!(
            link,
            "updown://scrawl?url=http%3A%2F%2F100.64.0.12%3A47777&url=http%3A%2F%2F192.168.1.20%3A47777&token=deadbeef0123&session=ses_abc123"
        );

        assert!(format_setup_link("updown", &[], "tok", None).is_err());
        assert!(format_setup_link("updown", &["ftp://1.2.3.4:47777".into()], "tok", None).is_err());
        assert!(format_setup_link("updown", &["http://1.2.3.4:47777".into()], "", None).is_err());
        assert!(format_setup_link("", &["http://1.2.3.4:47777".into()], "tok", None).is_err());
    }
}
