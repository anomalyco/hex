//! A Screenshots recording once written: the recorded movie and its sound
//! tracks live in Annotate's staging bundle, separate from the delivery
//! pipeline's private owner-only backing. The pipeline muxes once into that
//! backing, exports it as "Hex Recording … .mp4" when asked, copies the movie
//! URL, shows a card from the first frame, and opens the video editor when
//! selected. If muxing or a requested save fails, the staging bundle is kept
//! as the only recoverable original with audio; when Save is off it is kept
//! too if muxing failed, otherwise cleaned after a successful delivery. Kept
//! staging bundles are bounded by the 24 hour recovery sweep in `staging`,
//! and live or finishing bundles are protected from it.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

mod poster;
pub(crate) mod sources;
pub(crate) use sources::{
    MovieSources, SourceKind, Sources, ValidatedEffects, ValidatedVisuals, VisualKind,
    VisualSourceFile, VisualSources, lookup,
};

use super::after_capture::{self, MoviePlan, MovieWrite};
use super::mark_intro_seen;
use super::save;
use crate::capture_host::{ClipHandoff, ClipPresented, staging};
use crate::rune_ui::screenshot_thumbnail::editor::clip;
use poster::build_poster;
use scrawl_capture::helper::{FrameTimes, MuxInfo};
use scrawl_capture::hud_fx::{Timeline, Visibility};

/// Startup cleanup hook for `screenshots.rs` (next to
/// `artifact::reconcile_startup()`): bounds abandoned failed recording
/// bundles to the 24 hour recovery window without creating the staging root
/// or starting a worker when none exist.
pub(super) fn cleanup_abandoned_startup() {
    staging::startup();
}

/// The capture host's hook for each written recording, on its finishing
/// thread: the movie is delivered and the card read on a thread of its own.
pub(super) fn written(handoff: ClipHandoff) {
    let ClipHandoff {
        bundle,
        hud_session,
        deferred_transcript,
        on_presented,
    } = handoff;
    let _ = hud_session;
    let live = staging::DeliveryLive::protect(bundle.clone());
    let completion = CompletionTicket::new(on_presented);
    let spawned = std::thread::Builder::new()
        .name("hex-recording-card".into())
        .spawn(move || {
            let _live = live;
            let delivered = show(&bundle, completion, deferred_transcript);
            if delivered.is_err() {
                tracing::warn!(
                    code = "recording_delivery_failed",
                    "could not deliver the recording"
                );
                crate::feedback::play(crate::feedback::Tone::Error);
            }
            staging::after_delivery(&bundle);
        });
    if spawned.is_err() {
        tracing::warn!(
            code = "recording_worker_failed",
            "could not deliver the recording"
        );
        staging::ensure_sweeper();
    }
}

/// Completes one recording handoff exactly once: explicitly with the
/// delivery result, or with an error if dropped before presentation or
/// delivery finished (thread spawn failure, early return, or panic).
struct CompletionTicket {
    callback: Option<ClipPresented>,
}

impl CompletionTicket {
    fn new(callback: Option<ClipPresented>) -> Self {
        Self { callback }
    }

    fn complete(mut self, result: Result<(), String>) {
        if let Some(callback) = self.callback.take() {
            callback(result);
        }
    }

    fn into_callback(self) -> Option<ClipPresented> {
        self.callback.as_ref()?;
        Some(Box::new(move |result| self.complete(result)))
    }
}

impl Drop for CompletionTicket {
    fn drop(&mut self) {
        if let Some(callback) = self.callback.take() {
            callback(Err("could not deliver the recording".into()));
        }
    }
}

/// The final backing's length in bytes. A missing or unreadable size is left
/// unknown, and symlinks and non-files never count as the recording.
fn final_file_bytes(path: &Path) -> Option<u64> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    metadata.is_file().then_some(metadata.len())
}

/// The clean staging bundle keeps the clean movie, an optional separate camera
/// track, and sanitized effects on the host clock. Its timeline stays in
/// `effects.json`; Clean and Effects sit at zero on the clean-movie clock.
///
/// Legacy bundles without `effects.json`, and valid timelines with no visual
/// events, return no visual sources and no bake plan: no clean copies are
/// retained for them. A present but invalid timeline is an error, never a
/// silent fallback.
fn visuals_from_bundle(
    bundle: &Path,
) -> anyhow::Result<(VisualSources, Option<ValidatedVisuals>, Option<u64>)> {
    let effects = bundle.join("effects.json");
    match std::fs::symlink_metadata(&effects) {
        Ok(meta) if !meta.file_type().is_file() => {
            return Err(anyhow::anyhow!("recording effects timeline is invalid"));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((VisualSources::default(), None, None));
        }
        Err(_) => {
            return Err(anyhow::anyhow!("recording effects timeline is unavailable"));
        }
    }
    let mut files = Vec::new();
    let clean = bundle.join("recording.mp4");
    if is_regular_file(&clean) {
        files.push(VisualSourceFile {
            file: clean,
            kind: VisualKind::Clean,
            offset_ms: 0,
        });
    }
    let camera = bundle.join("camera.mov");
    if is_regular_file(&camera) {
        files.push(VisualSourceFile {
            file: camera,
            kind: VisualKind::Camera,
            offset_ms: 0,
        });
    }
    files.push(VisualSourceFile {
        file: effects,
        kind: VisualKind::Effects,
        offset_ms: 0,
    });
    let candidates = VisualSources::from_files(files);
    let validated: Option<ValidatedEffects> = candidates.validated()?;
    let Some(validated) = validated else {
        return Ok((VisualSources::default(), None, None));
    };
    let clean_start_ns = Some(validated.clean_start_ns);
    let Some(validated) = validated.visuals else {
        return Ok((VisualSources::default(), None, clean_start_ns));
    };
    let mut kept = vec![VisualSourceFile {
        file: validated.clean.clone(),
        kind: VisualKind::Clean,
        offset_ms: 0,
    }];
    if validated.camera.is_some() {
        let camera = validated
            .camera
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("recording camera source is unavailable"))?;
        let offset_ms = validated
            .camera_offset_ms()
            .ok_or_else(|| anyhow::anyhow!("recording camera source is unavailable"))?;
        kept.push(VisualSourceFile {
            file: camera.clone(),
            kind: VisualKind::Camera,
            offset_ms,
        });
    }
    kept.push(VisualSourceFile {
        file: validated.effects.clone(),
        kind: VisualKind::Effects,
        offset_ms: 0,
    });
    Ok((
        VisualSources::from_files(kept),
        Some(validated),
        clean_start_ns,
    ))
}

fn is_regular_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

fn is_hud_bundle(bundle: &Path) -> bool {
    std::fs::symlink_metadata(bundle.join("effects.json")).is_ok()
        || std::fs::symlink_metadata(bundle.join("hud_audio.json")).is_ok()
}

fn prepare_visuals(
    bundle: &Path,
    on_error: impl FnOnce(),
) -> anyhow::Result<(VisualSources, Option<ValidatedVisuals>, Option<u64>)> {
    match visuals_from_bundle(bundle) {
        Ok(prepared) => Ok(prepared),
        Err(error) => {
            tracing::warn!(
                code = "recording_visual_sources_invalid",
                "could not validate recording visual sources"
            );
            on_error();
            Err(error)
        }
    }
}

fn show_finish_failure_notice() {
    crate::rune_ui::live_text::show_notice(
        crate::desktop::i18n::tr("Could not finish the recording").to_owned(),
        std::time::Duration::from_millis(950),
    );
}

/// A first frame and media metadata captured while the movie was written.
#[derive(Default)]
struct CapturedPoster {
    frame: Option<scrawl_capture::model::RgbaFrame>,
    duration_ms: Option<u64>,
    pixels: Option<[u32; 2]>,
    audio_tracks: Option<u32>,
}

fn show(
    bundle: &Path,
    completion: CompletionTicket,
    deferred_transcript: Option<scrawl_capture::pipeline::DeferredTranscript>,
) -> anyhow::Result<()> {
    let (recorded, words) = clip::recorded(bundle)?;
    let settings = crate::app_settings::screenshot_settings();
    let folder = settings.folder();
    let plan = MoviePlan::from_settings(&settings);
    anyhow::ensure!(plan.any_action(), "no recording output is enabled");
    let save_requested = plan.save;
    let poster_needed = plan.quick_access || plan.save || plan.open_editor;
    let in_staging = staging::is_clip_staging(bundle);
    let hud_recording = is_hud_bundle(bundle);
    let (visuals, bake, clean_start_ns) = prepare_visuals(bundle, || {
        if hud_recording {
            show_finish_failure_notice();
        }
    })?;
    let sound = sources::from_bundle(bundle, clean_start_ns);
    let source_inputs = if sources::enabled() {
        MovieSources {
            audio: sound.clone(),
            visuals,
            notify_failure: hud_recording,
        }
    } else {
        MovieSources {
            notify_failure: hud_recording,
            ..MovieSources::default()
        }
    };
    // Read the recorded area before possibly cleaning up the staging bundle.
    let (display_id, screen, capture) = recorded_area(bundle);
    let runtime = after_capture::system_runtime()?;
    let scratch_root = runtime.temp.map(|temp| temp.root().to_path_buf());
    let poster_cache = Mutex::new(None);
    // Bake captured visual effects from the clean staging movie before the
    // single audio mux; frame-0 decode runs in parallel with that mux. A bake
    // or validation failure returns an error so the delivery hook reports it
    // and staging stays recoverable.
    let report = after_capture::deliver_movie_presenting(
        &runtime,
        plan,
        &folder,
        words.clone(),
        source_inputs,
        completion.into_callback(),
        |path| {
            if poster_needed {
                write_movie_capturing(
                    &recorded,
                    &sound,
                    bake.as_ref(),
                    path,
                    scratch_root.as_deref(),
                    &poster_cache,
                )
            } else {
                write_movie(
                    &recorded,
                    &sound,
                    bake.as_ref(),
                    path,
                    scratch_root.as_deref(),
                )
            }
        },
        |path| {
            let captured = poster_cache
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .take()
                .unwrap_or_default();
            build_poster(path, captured, display_id, screen, capture)
        },
    )?;
    if report.all_failed() {
        anyhow::bail!("recording was not delivered ({})", report.failed_actions());
    }
    mark_intro_seen();
    for failure in &report.failures {
        tracing::warn!(
            artifact = %report.artifact_id,
            action = failure.action.id(),
            "recording action failed"
        );
    }
    if !report.failures.is_empty() {
        crate::feedback::play(crate::feedback::Tone::Error);
    }
    if let Some(deferred) = deferred_transcript
        && let Some(movie) = report.backing.clone()
    {
        let history = report.export.clone().filter(|_| report.history_recorded);
        spawn_transcript_update(deferred, bundle.to_path_buf(), movie, history);
    }
    let remove_staging = staging_can_be_removed(
        in_staging,
        save_requested,
        report.export.is_some(),
        report.mux_failed,
    ) && !report.source_handoff_failed;
    if remove_staging && staging::remove_staging_bundle(bundle).is_err() {
        tracing::warn!(
            artifact = %report.artifact_id,
            code = "staging_cleanup_failed",
            "could not clean up recording staging"
        );
    }
    tracing::info!(
        artifact = %report.artifact_id,
        saved = report.export.is_some(),
        mux_failed = report.mux_failed,
        source_handoff_failed = report.source_handoff_failed,
        staging_kept = in_staging && !remove_staging,
        "recording delivered"
    );
    Ok(())
}

/// Waits for a clip's deferred transcription off the delivery path and
/// pushes its words to the capture outcome, any live recording card, the open
/// editor, and the durable history row.
fn spawn_transcript_update(
    deferred: scrawl_capture::pipeline::DeferredTranscript,
    bundle: PathBuf,
    movie: PathBuf,
    history: Option<PathBuf>,
) {
    let bundle_for_failure = bundle.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-recording-transcript".into())
        .spawn(move || {
            let (raw, missing) = deferred.wait_movie_transcript();
            if raw.is_empty() {
                tracing::info!(
                    code = "recording_transcript_empty",
                    missing = missing.as_deref(),
                    "recording transcript finished with no words"
                );
                crate::capture_host::update_clip_transcript(&bundle, 0, missing);
                return;
            }
            let words: Vec<clip::Word> = raw
                .into_iter()
                .map(|word| clip::Word {
                    t0: word.t0,
                    t1: word.t1,
                    text: word.text,
                })
                .collect();
            crate::capture_host::update_clip_transcript(&bundle, words.len(), missing);
            crate::rune_ui::screenshot_thumbnail::update_recording_words(&movie, words.clone());
            if let Some(export) = history {
                let timed: Vec<crate::history::captures::CaptureWord> = words
                    .iter()
                    .map(|word| crate::history::captures::CaptureWord {
                        t0: word.t0,
                        t1: word.t1,
                        text: word.text.clone(),
                    })
                    .collect();
                crate::history::captures::update_recording_words(&export, &timed);
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(
            code = "recording_transcript_worker_failed",
            %error,
            "could not start the recording's background transcript update"
        );
        crate::capture_host::update_clip_transcript(
            &bundle_for_failure,
            0,
            Some("transcript_worker_failed".into()),
        );
    }
}

/// The staging bundle holds the original movie and its separate audio tracks.
/// It may be deleted only after delivery succeeded with the audio included and,
/// when saving was requested, the export exists, and any required private
/// source handoff succeeded. Save off still cleans up a successful silent-free
/// delivery; mux failure always keeps the audio source.
fn staging_can_be_removed(
    staging: bool,
    save_requested: bool,
    exported: bool,
    mux_failed: bool,
) -> bool {
    staging && !mux_failed && (!save_requested || exported)
}

/// How many of the poster's pixels make a point, so the editor opens the
/// recording at the size it was on screen: the pixels across the area it
/// recorded, where the manifest gives one. A small Retina area is then as
/// sharp as it was, rather than twice its size and soft. Without the area, a
/// poster past the strip's frames is taken to be the display's own pixels.
fn poster_scale([width, height]: [u32; 2], area: Option<[f32; 4]>, display_scale: f32) -> f32 {
    match area {
        Some([_, _, points, _]) if points >= 1.0 => (width as f32 / points).clamp(1.0, 3.0),
        _ if width.max(height) > clip::FRAME_PX => display_scale,
        _ => 1.0,
    }
}

/// The display a recording was made on (its id and point size), and the area
/// it recorded there, from its bundle's manifest: where its card flies in
/// from. The display under the pointer, and no area, when the manifest
/// doesn't say.
fn recorded_area(bundle: &Path) -> (Option<u32>, (f32, f32), Option<[f32; 4]>) {
    use scrawl_capture::screens;
    let frame = capture_core::Manifest::read(bundle)
        .ok()
        .and_then(|manifest| {
            manifest
                .sources
                .iter()
                .find(|source| source.error.is_none())
                .map(|source| source.frame)
        });
    let displays = screens::displays();
    let placed = frame.and_then(|frame| {
        let centre = [frame.x + frame.width * 0.5, frame.y + frame.height * 0.5];
        let display = &displays[screens::index_at(&displays, centre)?];
        let [x, y] = screens::to_local(display.frame, [frame.x, frame.y]);
        let screen = (display.frame[2] as f32, display.frame[3] as f32);
        Some((
            display.id,
            screen,
            [x as f32, y as f32, frame.width as f32, frame.height as f32],
        ))
    });
    match placed {
        Some((id, screen, area)) => (Some(id), screen, Some(area)),
        None => {
            let (id, screen) = super::display_under_pointer();
            (id, screen, None)
        }
    }
}

fn bake_scrawl(
    clean: &Path,
    camera: Option<&Path>,
    timeline: &Timeline,
    visibility: Visibility,
    output: &Path,
) -> anyhow::Result<()> {
    scrawl_capture::hud_fx::bake(clean, camera, timeline, visibility, output)
}

fn mux_scrawl(
    source: &Path,
    audio: &[sources::SourceFile],
    output: &Path,
) -> anyhow::Result<MuxInfo> {
    let audio: Vec<_> = audio
        .iter()
        .map(|audio| scrawl_capture::helper::MuxAudio {
            file: &audio.file,
            offset_ms: audio.offset_ms,
        })
        .collect();
    scrawl_capture::helper::mux_with_info(source, &audio, output, true)
}

/// Writes the movie into the delivery's path, baking validated visual layers
/// first when present, then mixing `sound` once. A mix failure falls back to
/// the baked silent movie and reports `mux_failed` so the delivery runner can
/// sound the error tone while still delivering the silent movie. A bake
/// failure is never replaced by an unbaked copy.
fn write_movie(
    movie: &Path,
    sound: &[sources::SourceFile],
    bake: Option<&ValidatedVisuals>,
    path: &Path,
    scratch_root: Option<&Path>,
) -> anyhow::Result<MovieWrite> {
    let poster_cache = Mutex::new(None);
    write_movie_with_poster(
        movie,
        sound,
        bake,
        path,
        scratch_root,
        false,
        &poster_cache,
        bake_scrawl,
        mux_scrawl,
    )
}

/// [`write_movie`] that also decodes frame zero while the mux runs, leaving
/// it in `poster_cache` for the final poster and the direct editor preview.
fn write_movie_capturing(
    movie: &Path,
    sound: &[sources::SourceFile],
    bake: Option<&ValidatedVisuals>,
    path: &Path,
    scratch_root: Option<&Path>,
    poster_cache: &Mutex<Option<CapturedPoster>>,
) -> anyhow::Result<MovieWrite> {
    write_movie_with_poster(
        movie,
        sound,
        bake,
        path,
        scratch_root,
        true,
        poster_cache,
        bake_scrawl,
        mux_scrawl,
    )
}

#[cfg(test)]
fn write_movie_with(
    movie: &Path,
    sound: &[sources::SourceFile],
    bake: Option<&ValidatedVisuals>,
    path: &Path,
    scratch_root: &Path,
    bake_video: impl FnOnce(&Path, Option<&Path>, &Timeline, Visibility, &Path) -> anyhow::Result<()>,
    mux_audio: impl FnOnce(&Path, &[sources::SourceFile], &Path) -> anyhow::Result<MuxInfo>,
) -> anyhow::Result<MovieWrite> {
    let poster_cache = Mutex::new(None);
    write_movie_with_poster(
        movie,
        sound,
        bake,
        path,
        Some(scratch_root),
        false,
        &poster_cache,
        bake_video,
        mux_audio,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the writer carries its media, bake plan, scratch root, poster sink and two test seams"
)]
fn write_movie_with_poster(
    movie: &Path,
    sound: &[sources::SourceFile],
    bake: Option<&ValidatedVisuals>,
    path: &Path,
    scratch_root: Option<&Path>,
    poster_needed: bool,
    poster_cache: &Mutex<Option<CapturedPoster>>,
    bake_video: impl FnOnce(&Path, Option<&Path>, &Timeline, Visibility, &Path) -> anyhow::Result<()>,
    mux_audio: impl FnOnce(&Path, &[sources::SourceFile], &Path) -> anyhow::Result<MuxInfo>,
) -> anyhow::Result<MovieWrite> {
    let (scratch, baked) = match bake {
        Some(validated) => {
            let root = match scratch_root {
                Some(root) => root.to_path_buf(),
                None => private_bake_root()?,
            };
            let (scratch, baked) = new_bake_scratch(&root)?;
            if let Err(error) = bake_video(
                &validated.clean,
                validated.camera.as_deref(),
                &validated.timeline,
                validated.visibility,
                &baked,
            ) {
                tracing::warn!(
                    code = "recording_bake_failed",
                    "could not bake recording effects"
                );
                return Err(error);
            }
            if !is_regular_file(&baked) {
                tracing::warn!(
                    code = "recording_bake_failed",
                    "could not bake recording effects"
                );
                anyhow::bail!("recording compositor output is missing");
            }
            save::restrict_to_owner(&baked)?;
            (Some(scratch), Some(baked))
        }
        None => (None, None),
    };
    let source = baked.as_deref().unwrap_or(movie);
    let mut captured = CapturedPoster::default();
    let mut mux_failed = false;
    let mut audible_inputs = None;
    if !sound.is_empty() {
        let (mux_result, frame) = std::thread::scope(|scope| {
            let frame_handle = poster_needed.then(|| {
                scope.spawn(|| {
                    scrawl_capture::helper::frames(source, FrameTimes::At(&[0]), super::SHARP_PX)
                })
            });
            let mux_result = mux_audio(source, sound, path);
            let frame = frame_handle
                .and_then(|handle| handle.join().ok())
                .and_then(|result| result.ok())
                .and_then(|mut frames| frames.pop());
            (mux_result, frame)
        });
        captured.frame = frame;
        match mux_result {
            Ok(info) => {
                captured.duration_ms = info.duration_ms;
                captured.pixels = info.pixels();
                captured.audio_tracks = Some(u32::try_from(info.audio_tracks).unwrap_or(u32::MAX));
                audible_inputs = Some(info.audible_inputs);
            }
            Err(_) => {
                tracing::warn!(
                    code = "recording_mux_failed",
                    "could not mix the recording's sound in; saving it silent"
                );
                let _ = std::fs::remove_file(path);
                mux_failed = true;
                std::fs::copy(source, path)?;
            }
        }
    } else if poster_needed {
        let (frame, probe) = std::thread::scope(|scope| {
            let frame_handle = scope.spawn(|| {
                scrawl_capture::helper::frames(source, FrameTimes::At(&[0]), super::SHARP_PX)
            });
            let probe_handle = scope.spawn(|| scrawl_capture::helper::probe(source));
            let frame = frame_handle
                .join()
                .ok()
                .and_then(|result| result.ok())
                .and_then(|mut frames| frames.pop());
            let probe = probe_handle.join().ok().and_then(|result| result.ok());
            (frame, probe)
        });
        captured.frame = frame;
        if let Some(probe) = probe {
            captured.duration_ms = Some(probe.duration_ms);
            captured.pixels =
                (probe.width > 0 && probe.height > 0).then_some([probe.width, probe.height]);
            captured.audio_tracks = Some(probe.audio_tracks);
        }
        std::fs::copy(source, path)?;
    } else {
        std::fs::copy(source, path)?;
    }
    drop(scratch);
    if poster_needed {
        *poster_cache
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(captured);
    }
    Ok(MovieWrite {
        mux_failed,
        audible_inputs,
    })
}

struct BakeScratch(PathBuf);

impl Drop for BakeScratch {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(
                code = "recording_bake_scratch_cleanup_failed",
                "could not remove recording compositor scratch"
            );
        }
    }
}

/// The owner-only root for private bake scratch: the same temporary store
/// delivery uses, never the user's export folder.
fn private_bake_root() -> anyhow::Result<PathBuf> {
    if let Some(store) = super::artifact::temp_store() {
        return Ok(store.root().to_path_buf());
    }
    let root = crate::app_paths::support_dir()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .join("screenshots")
        .join("tmp");
    crate::app_paths::create_private_dir(&root)?;
    Ok(root)
}

fn new_bake_scratch(root: &Path) -> anyhow::Result<(BakeScratch, PathBuf)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..64 {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = root.join(format!(".hud-fx-bake-{}-{serial}", std::process::id()));
        match create_private_bake_dir(&dir) {
            Ok(()) => return Ok((BakeScratch(dir.clone()), dir.join("baked.mp4"))),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    anyhow::bail!("could not create recording compositor scratch")
}

fn create_private_bake_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        let mut builder = std::fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(path)?;
        if let Err(error) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)) {
            let _ = std::fs::remove_dir(path);
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_completion_fires_exactly_once_on_success_or_drop() {
        use std::sync::{Arc, Mutex};

        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let ticket = CompletionTicket::new(Some(Box::new(move |result| {
            sink.lock().unwrap().push(result);
        })));
        drop(ticket);
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(matches!(
            seen.lock().unwrap().as_slice(),
            [Err(message)] if !message.is_empty()
        ));

        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let ticket = CompletionTicket::new(Some(Box::new(move |result| {
            sink.lock().unwrap().push(result);
        })));
        let callback = ticket.into_callback().unwrap();
        callback(Ok(()));
        assert_eq!(seen.lock().unwrap().as_slice(), [Ok::<(), String>(())]);

        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let ticket = CompletionTicket::new(Some(Box::new(move |result| {
            sink.lock().unwrap().push(result);
        })));
        let callback = ticket.into_callback().unwrap();
        drop(callback);
        assert!(matches!(
            seen.lock().unwrap().as_slice(),
            [Err(message)] if !message.is_empty()
        ));
    }

    #[test]
    fn staging_cleanup_respects_save_off_and_keeps_failed_mux_or_save_original() {
        assert!(!staging_can_be_removed(true, true, true, true));
        assert!(!staging_can_be_removed(true, true, false, false));
        assert!(!staging_can_be_removed(true, false, false, true));
        assert!(staging_can_be_removed(true, false, false, false));
        assert!(staging_can_be_removed(true, true, true, false));
        assert!(!staging_can_be_removed(false, true, true, false));
    }

    #[test]
    fn write_movie_copies_the_silent_source_and_exports_never_overwrite() {
        let root = std::env::temp_dir().join(format!("hex-recording-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("exports");
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("recorded.mp4");
        std::fs::write(&source, b"movie").unwrap();
        let private = root.join("private.mp4");
        let write = write_movie(&source, &[], None, &private, None).unwrap();
        assert!(!write.mux_failed);
        assert_eq!(std::fs::read(&private).unwrap(), b"movie");
        let first = crate::screenshots::save::copy_recording(&folder, &private).unwrap();
        let second = crate::screenshots::save::copy_recording(&folder, &private).unwrap();
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("Hex Recording ") && name.ends_with(".mp4"),
            "{name}"
        );
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&second).unwrap(), b"movie");
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn wav(path: &Path, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in samples {
            writer.write_sample(*sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn stereo_wav(path: &Path, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for sample in samples {
            writer.write_sample(*sample).unwrap();
        }
        writer.finalize().unwrap();
    }

    fn fx_timeline(
        clean_start_ns: u64,
        clicks: bool,
        keys: bool,
        strokes: bool,
        camera: Option<scrawl_capture::hud_fx::CameraTrack>,
    ) -> Timeline {
        use scrawl_capture::hud_fx::{
            CameraFrame, ClickEvent, Codec, Effects, KeyEvent, Rgb, Shortcut, ShortcutKey,
            StrokeEvent, TIMELINE_VERSION, Theme, TimelineSpec,
        };
        Timeline {
            version: TIMELINE_VERSION,
            clean_start_ns,
            spec: TimelineSpec {
                width: 320,
                height: 200,
                scale: 1.0,
                fps: 30,
                codec: Codec::H264,
                quality: 0.7,
                camera_frame: CameraFrame::Circle,
                camera_top_pt: 48.0,
            },
            theme: Theme {
                base: Rgb::new(255, 255, 255),
                ink: Rgb::new(22, 22, 22),
                danger: Rgb::new(184, 45, 53),
                layer: Rgb::new(242, 242, 242),
            },
            camera,
            effects: Effects {
                clicks: if clicks {
                    vec![ClickEvent {
                        x: 80.0,
                        y: 60.0,
                        host_ns: clean_start_ns + 10_000,
                    }]
                } else {
                    Vec::new()
                },
                keys: if keys {
                    vec![KeyEvent {
                        shortcut: Shortcut::special(ShortcutKey::Escape),
                        host_ns: clean_start_ns + 20_000,
                    }]
                } else {
                    Vec::new()
                },
                strokes: if strokes {
                    vec![StrokeEvent {
                        points: vec![[20.0, 20.0], [40.0, 40.0]],
                        host_ns: clean_start_ns + 30_000,
                        ttl_ms: 0,
                    }]
                } else {
                    Vec::new()
                },
            },
        }
    }

    fn fx_camera(start_ns: u64) -> scrawl_capture::hud_fx::CameraTrack {
        use scrawl_capture::hud_fx::{CameraSpan, CameraTrack};
        CameraTrack {
            start_ns,
            spans: vec![CameraSpan {
                start_ns,
                end_ns: start_ns + 1_000_000_000,
            }],
        }
    }

    fn visual_bundle_fixture(root: &Path) -> (PathBuf, ValidatedVisuals) {
        let bundle = root.join("bundle");
        std::fs::create_dir_all(&bundle).unwrap();
        let clean = bundle.join("recording.mp4");
        std::fs::write(&clean, b"clean-video").unwrap();
        let effects = bundle.join("effects.json");
        let timeline = fx_timeline(5_000_000_000, true, false, false, None);
        std::fs::write(&effects, serde_json::to_vec(&timeline).unwrap()).unwrap();
        let (_, validated, _) = visuals_from_bundle(&bundle).unwrap();
        (clean, validated.expect("validated visual bundle"))
    }

    #[test]
    fn final_size_is_read_only_from_regular_files() {
        let dir = std::env::temp_dir().join(format!("hex-recording-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let movie = dir.join("recording.mp4");
        std::fs::write(&movie, b"final").unwrap();
        assert_eq!(final_file_bytes(&movie), Some(5));
        assert_eq!(final_file_bytes(&dir), None);
        assert_eq!(final_file_bytes(&dir.join("missing.mp4")), None);
        #[cfg(unix)]
        {
            let link = dir.join("link.mp4");
            std::os::unix::fs::symlink(&movie, &link).unwrap();
            assert_eq!(final_file_bytes(&link), None);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recording_opens_at_the_size_it_was_on_screen() {
        // A small Retina area: two pixels a point, not one.
        let area = Some([40.0, 60.0, 400.0, 300.0]);
        assert_eq!(poster_scale([800, 600], area, 2.0), 2.0);
        // The same area at 1×, and a large one shrunk to a max resolution.
        assert_eq!(poster_scale([400, 300], area, 2.0), 1.0);
        assert_eq!(
            poster_scale([1280, 720], Some([0.0, 0.0, 2560.0, 1440.0]), 2.0),
            1.0
        );
        // A 5K display's poster is shrunk to 2560 pixels: one a point.
        assert_eq!(
            poster_scale([2560, 1440], Some([0.0, 0.0, 2560.0, 1440.0]), 2.0),
            1.0
        );
        // No area in the manifest: the display's scale past the strip's frames.
        assert_eq!(poster_scale([2452, 1326], None, 2.0), 2.0);
        assert_eq!(poster_scale([800, 600], None, 2.0), 1.0);
    }

    #[test]
    fn computer_audio_under_minus_75_dbfs_is_silence() {
        use super::sources::{COMPUTER_SILENCE, heard, louder_than};
        let dir = std::env::temp_dir().join(format!("hex-recording-level-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let level = dir.join("level.wav");
        // -75 dBFS is 5.8 of 32768: what AAC leaves of digital silence stays under it.
        assert!((32_768.0 * 10f64.powf(-75.0 / 20.0) - 5.8).abs() < 0.1);
        wav(&level, &[0, 1, -2, 5, -5, 0]);
        assert!(!louder_than(&level, COMPUTER_SILENCE));
        // The microphone's floor is lower: its WAV never went through a codec.
        assert!(heard(&level));
        wav(&level, &[0, 1, -6, 0]);
        assert!(
            louder_than(&level, COMPUTER_SILENCE),
            "a quiet -74 dBFS tone"
        );
        assert!(!louder_than(&dir.join("missing.wav"), COMPUTER_SILENCE));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recording_keeps_the_microphone_it_heard_and_the_computer_audio_on_its_clock() {
        use super::sources::{SourceFile, from_bundle_with};
        let bundle =
            std::env::temp_dir().join(format!("hex-recording-sound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bundle);
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(
            bundle.join("scrawl.json"),
            r#"{"video":"recording.mp4","videoOffsetMs":142,"audio":"audio.wav"}"#,
        )
        .unwrap();
        std::fs::write(
            bundle.join("capture.json"),
            r#"{"sources":[{"start_ns":5000000000}],"files":[
                {"name":"recording.mp4","kind":{"type":"video","source":0},"start_ns":5000000000},
                {"name":"system.m4a","kind":{"type":"system_audio"},"start_ns":4980000000}]}"#,
        )
        .unwrap();
        // No microphone: the timeline padded it with silence.
        wav(&bundle.join("audio.wav"), &[0; 1600]);
        let computer = SourceFile {
            file: bundle.join("system.m4a"),
            kind: SourceKind::System,
            offset_ms: -20,
        };
        let sound = |bundle: &Path| from_bundle_with(bundle, |_| true);
        assert_eq!(sound(&bundle), [computer]);
        // Nothing played and no microphone: no sound, so the save is a copy
        // rather than a pass over the whole movie to mix silence in.
        assert_eq!(from_bundle_with(&bundle, |_| false), []);
        wav(&bundle.join("audio.wav"), &[0, 40, -40, 0]);
        // The microphone it heard still goes in, without the silent track.
        assert_eq!(
            from_bundle_with(&bundle, |_| false),
            [SourceFile {
                file: bundle.join("audio.wav"),
                kind: SourceKind::Mic,
                offset_ms: -142,
            }]
        );
        let heard = sound(&bundle);
        assert_eq!(
            heard[0],
            SourceFile {
                file: bundle.join("audio.wav"),
                kind: SourceKind::Mic,
                offset_ms: -142,
            }
        );
        assert_eq!(heard.len(), 2);
        // When a native-rate mic.wav sidecar exists and isn't silence, prefer it over 16 kHz audio.wav.
        let spec_48k = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w48 = hound::WavWriter::create(bundle.join("mic.wav"), spec_48k).unwrap();
        for s in [0_i16, 120, -120, 0] {
            w48.write_sample(s).unwrap();
        }
        w48.finalize().unwrap();
        let heard_hq = sound(&bundle);
        assert_eq!(
            heard_hq[0],
            SourceFile {
                file: bundle.join("mic.wav"),
                kind: SourceKind::Mic,
                offset_ms: -142,
            }
        );
        let hex_bundle = bundle.with_extension(scrawl_capture::bundle::EXTENSION);
        let _ = std::fs::remove_dir_all(&hex_bundle);
        std::fs::create_dir_all(&hex_bundle).unwrap();
        let fixture: scrawl_capture::model::ScrawlBundle = serde_json::from_slice(include_bytes!(
            "../../tests/fixtures/annotations/marked-v1.json"
        ))
        .unwrap();
        scrawl_capture::bundle::publish(&hex_bundle, &fixture).unwrap();
        wav(&hex_bundle.join("audio.wav"), &[0, 60, -60, 0]);
        assert_eq!(
            sound(&hex_bundle),
            [SourceFile {
                file: hex_bundle.join("audio.wav"),
                kind: SourceKind::Mic,
                offset_ms: -(fixture.video_offset_ms as i64),
            }]
        );
        std::fs::remove_dir_all(&hex_bundle).unwrap();
        std::fs::remove_dir_all(&bundle).unwrap();
    }

    #[test]
    fn hud_audio_sidecar_discovers_mic_and_system_without_duplicates() {
        use super::sources::{SourceFile, from_bundle_with};
        let bundle =
            std::env::temp_dir().join(format!("hex-recording-hud-audio-{}", std::process::id()));
        let hex_bundle = bundle.with_extension("hexannotation");
        let _ = std::fs::remove_dir_all(&hex_bundle);
        std::fs::create_dir_all(&hex_bundle).unwrap();
        let mut fixture: scrawl_capture::model::ScrawlBundle = serde_json::from_slice(
            include_bytes!("../../tests/fixtures/annotations/marked-v1.json"),
        )
        .unwrap();
        fixture.audio = None;
        fixture.video_offset_ms = 142;
        scrawl_capture::bundle::publish(&hex_bundle, &fixture).unwrap();
        wav(&hex_bundle.join("mic.wav"), &[0, 40, -40, 0]);
        stereo_wav(&hex_bundle.join("system.wav"), &[0, 0, 120, -120, 0, 0]);
        std::fs::write(
            hex_bundle.join("hud_audio.json"),
            r#"{"version":1,"anchor_ns":5000000000,"files":[
                {"name":"mic.wav","kind":"mic","sample_rate":16000,"channels":1,"anchor_ns":5000000000,"frames":4,"duration_ms":0,"gaps_ms":[]},
                {"name":"system.wav","kind":"system","sample_rate":48000,"channels":2,"anchor_ns":5000000000,"frames":3,"duration_ms":0,"gaps_ms":[]}]}"#,
        )
        .unwrap();
        let expected = vec![
            SourceFile {
                file: hex_bundle.join("mic.wav"),
                kind: SourceKind::Mic,
                offset_ms: -142,
            },
            SourceFile {
                file: hex_bundle.join("system.wav"),
                kind: SourceKind::System,
                offset_ms: -142,
            },
        ];
        assert_eq!(from_bundle_with(&hex_bundle, |_| true), expected);
        // A manifest audio field plus the sidecar still yields one mic track.
        fixture.audio = Some("audio.wav".into());
        scrawl_capture::bundle::publish(&hex_bundle, &fixture).unwrap();
        wav(&hex_bundle.join("audio.wav"), &[0, 40, -40, 0]);
        assert_eq!(from_bundle_with(&hex_bundle, |_| true), expected);
        // Legacy system audio wins over the sidecar/system.wav; the HUD mic
        // now takes the signed sidecar anchor against capture's video start (0 ms).
        std::fs::write(
            hex_bundle.join("capture.json"),
            r#"{"sources":[{"start_ns":5000000000}],"files":[
                {"name":"recording.mp4","kind":{"type":"video","source":0},"start_ns":5000000000},
                {"name":"system.m4a","kind":{"type":"system_audio"},"start_ns":4980000000}]}"#,
        )
        .unwrap();
        assert_eq!(
            from_bundle_with(&hex_bundle, |_| true),
            vec![
                SourceFile {
                    file: hex_bundle.join("mic.wav"),
                    kind: SourceKind::Mic,
                    offset_ms: 0,
                },
                SourceFile {
                    file: hex_bundle.join("system.m4a"),
                    kind: SourceKind::System,
                    offset_ms: -20,
                },
            ]
        );
        std::fs::remove_dir_all(&hex_bundle).unwrap();
    }

    #[test]
    fn hud_audio_tracks_use_signed_host_clock_offsets() {
        use super::sources::{SourceFile, from_bundle_with, from_bundle_with_clean_start};

        let root =
            std::env::temp_dir().join(format!("hex-recording-signed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let make_bundle = |name: &str| {
            let bundle = root.join(format!("{name}.{}", scrawl_capture::bundle::EXTENSION));
            std::fs::create_dir_all(&bundle).unwrap();
            wav(&bundle.join("mic.wav"), &[0, 40, -40, 0]);
            stereo_wav(&bundle.join("system.wav"), &[0, 0, 120, -120, 0, 0]);
            bundle
        };
        let write_sidecar = |bundle: &Path, anchor_ns: u64| {
            std::fs::write(
                bundle.join("hud_audio.json"),
                format!(
                    r#"{{"version":1,"anchor_ns":{anchor_ns},"files":[
                    {{"name":"mic.wav","kind":"mic","sample_rate":16000,"channels":1,"anchor_ns":{anchor_ns},"frames":4,"duration_ms":0,"gaps_ms":[]}},
                    {{"name":"system.wav","kind":"system","sample_rate":48000,"channels":2,"anchor_ns":{anchor_ns},"frames":3,"duration_ms":0,"gaps_ms":[]}}]}}"#
                ),
            )
            .unwrap();
        };
        let write_annotation = |bundle: &Path, video_offset_ms: u64, audio: Option<&str>| {
            let mut fixture: scrawl_capture::model::ScrawlBundle = serde_json::from_slice(
                include_bytes!("../../tests/fixtures/annotations/marked-v1.json"),
            )
            .unwrap();
            fixture.audio = audio.map(str::to_owned);
            fixture.video_offset_ms = video_offset_ms;
            scrawl_capture::bundle::publish(bundle, &fixture).unwrap();
        };
        let write_timeline = |bundle: &Path, clean_start_ns: u64, events: bool| {
            let timeline = fx_timeline(clean_start_ns, events, false, false, None);
            std::fs::write(
                bundle.join("effects.json"),
                serde_json::to_vec(&timeline).unwrap(),
            )
            .unwrap();
        };
        let audio_offsets = |bundle: &Path, offsets: [i64; 2]| {
            vec![
                SourceFile {
                    file: bundle.join("mic.wav"),
                    kind: SourceKind::Mic,
                    offset_ms: offsets[0],
                },
                SourceFile {
                    file: bundle.join("system.wav"),
                    kind: SourceKind::System,
                    offset_ms: offsets[1],
                },
            ]
        };

        let anchor_ns = 5_000_000_000_u64;

        // Validated timeline clean start beats the unsigned annotation offset
        // for both negative and positive signed offsets.
        let timeline_bundle = make_bundle("timeline");
        std::fs::write(timeline_bundle.join("recording.mp4"), b"clean").unwrap();
        write_annotation(&timeline_bundle, 142, None);
        write_sidecar(&timeline_bundle, anchor_ns);
        write_timeline(&timeline_bundle, anchor_ns + 60_000_000, true);
        let (_, _, clean_start_ns) = visuals_from_bundle(&timeline_bundle).unwrap();
        assert_eq!(clean_start_ns, Some(anchor_ns + 60_000_000));
        assert_eq!(
            from_bundle_with_clean_start(&timeline_bundle, clean_start_ns, |_| true),
            audio_offsets(&timeline_bundle, [-60, -60])
        );
        write_timeline(&timeline_bundle, anchor_ns - 50_000_000, true);
        let (_, _, clean_start_ns) = visuals_from_bundle(&timeline_bundle).unwrap();
        assert_eq!(clean_start_ns, Some(anchor_ns - 50_000_000));
        assert_eq!(
            from_bundle_with_clean_start(&timeline_bundle, clean_start_ns, |_| true),
            audio_offsets(&timeline_bundle, [50, 50])
        );

        // Missing annotation falls back to capture.json's video start for both signs.
        let capture_bundle = make_bundle("capture");
        write_sidecar(&capture_bundle, anchor_ns);
        for (video_start, offset) in [
            (anchor_ns + 60_000_000, -60_i64),
            (anchor_ns - 50_000_000, 50_i64),
        ] {
            std::fs::write(
                capture_bundle.join("capture.json"),
                format!(
                    r#"{{"sources":[{{"start_ns":{video_start}}}],"files":[
                    {{"name":"recording.mp4","kind":{{"type":"video","source":0}},"start_ns":{video_start}}}]}}"#
                ),
            )
            .unwrap();
            assert_eq!(
                from_bundle_with_clean_start(&capture_bundle, None, |_| true),
                audio_offsets(&capture_bundle, [offset, offset])
            );
        }

        // A zero signed offset stays zero instead of falling back to annotation.
        let zero_bundle = make_bundle("zero");
        write_annotation(&zero_bundle, 142, None);
        write_sidecar(&zero_bundle, anchor_ns);
        write_timeline(&zero_bundle, anchor_ns, false);
        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&zero_bundle).unwrap();
        assert!(visuals.files().is_empty());
        assert!(validated.is_none());
        assert_eq!(clean_start_ns, Some(anchor_ns));
        assert_eq!(
            from_bundle_with_clean_start(&zero_bundle, clean_start_ns, |_| true),
            audio_offsets(&zero_bundle, [0, 0])
        );

        // Legacy bundles keep the existing unsigned annotation offset.
        let legacy_bundle = root.join(format!("legacy.{}", scrawl_capture::bundle::EXTENSION));
        std::fs::create_dir_all(&legacy_bundle).unwrap();
        write_annotation(&legacy_bundle, 142, Some("audio.wav"));
        wav(&legacy_bundle.join("audio.wav"), &[0, 40, -40, 0]);
        assert_eq!(
            from_bundle_with(&legacy_bundle, |_| true),
            vec![SourceFile {
                file: legacy_bundle.join("audio.wav"),
                kind: SourceKind::Mic,
                offset_ms: -142,
            }]
        );

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn hud_audio_discovery_rejects_wrong_channels_names_and_legacy_bundles() {
        use super::sources::{SourceFile, from_bundle_with};
        let root =
            std::env::temp_dir().join(format!("hex-recording-audio-scope-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("legacy");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(
            legacy.join("scrawl.json"),
            r#"{"video":"recording.mp4","videoOffsetMs":142}"#,
        )
        .unwrap();
        wav(&legacy.join("mic.wav"), &[0, 40, -40, 0]);
        stereo_wav(&legacy.join("system.wav"), &[0, 0, 120, -120, 0, 0]);
        assert!(from_bundle_with(&legacy, |_| true).is_empty());

        let hud = root.join("hud");
        std::fs::create_dir_all(&hud).unwrap();
        wav(&hud.join("mic.wav"), &[0, 40, -40, 0]);
        stereo_wav(&hud.join("system.wav"), &[0, 0, 120, -120, 0, 0]);
        wav(&hud.join("other.wav"), &[0, 40, -40, 0]);
        std::fs::write(
            hud.join("hud_audio.json"),
            r#"{"version":1,"anchor_ns":5000000000,"files":[
                {"name":"mic.wav","kind":"system"},
                {"name":"system.wav","kind":"mic"},
                {"name":"other.wav","kind":"mic"}]}"#,
        )
        .unwrap();
        assert!(from_bundle_with(&hud, |_| true).is_empty());
        // A malformed sidecar is not trusted either.
        std::fs::write(hud.join("hud_audio.json"), b"{not json").unwrap();
        assert!(from_bundle_with(&hud, |_| true).is_empty());
        // A HUD bundle without a sidecar may still use its exact WAV names.
        std::fs::remove_file(hud.join("hud_audio.json")).unwrap();
        std::fs::write(hud.join("effects.json"), b"{}").unwrap();
        assert_eq!(
            from_bundle_with(&hud, |_| true),
            vec![
                SourceFile {
                    file: hud.join("mic.wav"),
                    kind: SourceKind::Mic,
                    offset_ms: 0,
                },
                SourceFile {
                    file: hud.join("system.wav"),
                    kind: SourceKind::System,
                    offset_ms: 0,
                },
            ]
        );
        assert_eq!(
            from_bundle_with(&hud, |_| false),
            vec![SourceFile {
                file: hud.join("mic.wav"),
                kind: SourceKind::Mic,
                offset_ms: 0,
            }]
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn visual_sources_require_validated_events_and_no_clean_copy_otherwise() {
        let bundle =
            std::env::temp_dir().join(format!("hex-recording-visuals-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bundle);
        std::fs::create_dir_all(&bundle).unwrap();
        let clean = bundle.join("recording.mp4");
        let camera = bundle.join("camera.mov");
        let effects = bundle.join("effects.json");
        std::fs::write(&clean, b"clean").unwrap();
        std::fs::write(&camera, b"camera").unwrap();
        let timeline = fx_timeline(
            5_000_000_000,
            true,
            false,
            true,
            Some(fx_camera(4_940_000_000)),
        );
        std::fs::write(&effects, serde_json::to_vec(&timeline).unwrap()).unwrap();
        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&bundle).unwrap();
        assert_eq!(clean_start_ns, Some(5_000_000_000));
        assert_eq!(
            visuals.files().to_vec(),
            vec![
                VisualSourceFile {
                    file: clean.clone(),
                    kind: VisualKind::Clean,
                    offset_ms: 0,
                },
                VisualSourceFile {
                    file: camera.clone(),
                    kind: VisualKind::Camera,
                    offset_ms: -60,
                },
                VisualSourceFile {
                    file: effects.clone(),
                    kind: VisualKind::Effects,
                    offset_ms: 0,
                },
            ]
        );
        let validated = validated.expect("validated visuals");
        assert_eq!(validated.clean, clean);
        assert_eq!(validated.camera.as_deref(), Some(camera.as_path()));
        assert_eq!(validated.effects, effects);
        assert_eq!(validated.timeline, timeline);
        assert_eq!(
            validated.visibility,
            Visibility::new(true, true, true, false)
        );

        // A valid timeline with no visual events keeps no clean copy and no bake plan,
        // but still carries its clean start from the single validation.
        let empty = fx_timeline(5_000_000_000, false, false, false, None);
        std::fs::write(&effects, serde_json::to_vec(&empty).unwrap()).unwrap();
        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&bundle).unwrap();
        assert!(visuals.files().is_empty());
        assert!(validated.is_none());
        assert_eq!(clean_start_ns, Some(5_000_000_000));

        // A legacy bundle without effects.json keeps no clean copy and no bake plan.
        std::fs::remove_file(&effects).unwrap();
        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&bundle).unwrap();
        assert!(visuals.files().is_empty());
        assert!(validated.is_none());
        assert_eq!(clean_start_ns, None);

        // Unknown fields and malformed JSON fail strictly.
        let mut bad =
            serde_json::to_value(fx_timeline(5_000_000_000, true, false, false, None)).unwrap();
        bad.as_object_mut()
            .unwrap()
            .insert("path".into(), serde_json::json!("clean.mp4"));
        std::fs::write(&effects, serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(visuals_from_bundle(&bundle).is_err());
        std::fs::write(&effects, b"{not json").unwrap();
        assert!(visuals_from_bundle(&bundle).is_err());

        // Visual events without the clean movie are an error, not a copy fallback.
        std::fs::write(
            &effects,
            serde_json::to_vec(&fx_timeline(5_000_000_000, true, false, false, None)).unwrap(),
        )
        .unwrap();
        std::fs::remove_file(&clean).unwrap();
        assert!(visuals_from_bundle(&bundle).is_err());
        std::fs::remove_dir_all(&bundle).unwrap();
    }

    #[test]
    fn camera_only_spans_validate_bake_once_and_round_worker_offset() {
        use super::sources::SourceFile;
        use std::cell::Cell;

        let root =
            std::env::temp_dir().join(format!("hex-recording-camera-only-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let bundle = root.join("bundle");
        std::fs::create_dir_all(&bundle).unwrap();
        let clean = bundle.join("recording.mp4");
        let camera = bundle.join("camera.mov");
        let effects = bundle.join("effects.json");
        std::fs::write(&clean, b"clean").unwrap();
        std::fs::write(&camera, b"camera").unwrap();
        let timeline = fx_timeline(
            5_000_000_000,
            false,
            false,
            false,
            Some(fx_camera(4_999_500_000)),
        );
        std::fs::write(&effects, serde_json::to_vec(&timeline).unwrap()).unwrap();

        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&bundle).unwrap();
        assert_eq!(clean_start_ns, Some(5_000_000_000));
        assert_eq!(
            visuals.files().to_vec(),
            vec![
                VisualSourceFile {
                    file: clean.clone(),
                    kind: VisualKind::Clean,
                    offset_ms: 0,
                },
                VisualSourceFile {
                    file: camera.clone(),
                    kind: VisualKind::Camera,
                    offset_ms: -1,
                },
                VisualSourceFile {
                    file: effects.clone(),
                    kind: VisualKind::Effects,
                    offset_ms: 0,
                },
            ]
        );
        let validated = validated.expect("camera-only visuals");
        assert_eq!(validated.camera.as_deref(), Some(camera.as_path()));
        assert_eq!(
            validated.visibility,
            Visibility::new(true, false, false, false)
        );
        assert_eq!(validated.timeline, timeline);
        assert_eq!(sources::offset_ms_rounded(5_000_500_000, 5_000_000_000), 1);
        assert_eq!(sources::offset_ms_rounded(4_999_500_000, 5_000_000_000), -1);
        assert_eq!(sources::offset_ms_rounded(5_000_499_999, 5_000_000_000), 0);

        let final_path = root.join("final.mp4");
        let bake_calls = Cell::new(0);
        let sound: [SourceFile; 0] = [];
        let written = write_movie_with(
            &clean,
            &sound,
            Some(&validated),
            &final_path,
            &root,
            |clean_path, camera_path, baked_timeline, visibility, output| {
                bake_calls.set(bake_calls.get() + 1);
                assert_eq!(clean_path, clean.as_path());
                assert_eq!(camera_path, Some(camera.as_path()));
                assert_eq!(baked_timeline, &timeline);
                assert_eq!(visibility, Visibility::new(true, false, false, false));
                assert!(!output.exists());
                std::fs::write(output, b"baked-camera")?;
                Ok(())
            },
            |_, _, _| -> anyhow::Result<MuxInfo> {
                panic!("camera-only delivery must not run an audio mux")
            },
        )
        .unwrap();
        assert!(!written.mux_failed);
        assert_eq!(bake_calls.get(), 1);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"baked-camera");
        assert!(!root.read_dir().unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".hud-fx-bake-")
        }));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn empty_or_absent_camera_is_not_required_retained_or_composited() {
        let root = std::env::temp_dir().join(format!(
            "hex-recording-camera-absent-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let bundle = root.join("bundle");
        std::fs::create_dir_all(&bundle).unwrap();
        let clean = bundle.join("recording.mp4");
        let camera = bundle.join("camera.mov");
        let effects = bundle.join("effects.json");
        std::fs::write(&clean, b"clean").unwrap();
        std::fs::write(&camera, b"camera").unwrap();
        let write_timeline = |timeline: &Timeline| {
            std::fs::write(&effects, serde_json::to_vec(timeline).unwrap()).unwrap();
        };

        // A stray camera file with no timeline camera is not retained or baked.
        let clicks = fx_timeline(5_000_000_000, true, false, false, None);
        write_timeline(&clicks);
        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&bundle).unwrap();
        assert_eq!(clean_start_ns, Some(5_000_000_000));
        assert_eq!(
            visuals
                .files()
                .iter()
                .map(|file| file.kind)
                .collect::<Vec<_>>(),
            vec![VisualKind::Clean, VisualKind::Effects]
        );
        let validated = validated.expect("click visuals");
        assert_eq!(validated.camera, None);
        assert_eq!(
            validated.visibility,
            Visibility::new(false, false, true, false)
        );

        // An empty camera track is normalized to no camera layer even when a
        // camera file is present, and does not require one when absent.
        let empty_camera = || scrawl_capture::hud_fx::CameraTrack {
            start_ns: 4_950_000_000,
            spans: Vec::new(),
        };
        let empty_only = fx_timeline(5_000_000_000, false, false, false, Some(empty_camera()));
        write_timeline(&empty_only);
        let (visuals, validated, clean_start_ns) = visuals_from_bundle(&bundle).unwrap();
        assert!(visuals.files().is_empty());
        assert!(validated.is_none());
        assert_eq!(clean_start_ns, Some(5_000_000_000));

        std::fs::remove_file(&camera).unwrap();
        let clicks_with_empty_camera =
            fx_timeline(5_000_000_000, true, false, false, Some(empty_camera()));
        write_timeline(&clicks_with_empty_camera);
        let (visuals, validated, _) = visuals_from_bundle(&bundle).unwrap();
        assert_eq!(
            visuals
                .files()
                .iter()
                .map(|file| file.kind)
                .collect::<Vec<_>>(),
            vec![VisualKind::Clean, VisualKind::Effects]
        );
        let validated = validated.expect("click visuals");
        assert_eq!(validated.camera, None);
        assert_eq!(validated.timeline.camera, None);
        assert_eq!(
            validated.visibility,
            Visibility::new(false, false, true, false)
        );

        // A nonempty camera track without its source fails, never silently
        // falling back to an uncomposited camera image.
        let camera_only = fx_timeline(
            5_000_000_000,
            false,
            false,
            false,
            Some(fx_camera(5_000_000_000)),
        );
        write_timeline(&camera_only);
        assert!(visuals_from_bundle(&bundle).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn visual_validation_failure_invokes_hud_failure_notice() {
        use std::cell::Cell;

        let bundle =
            std::env::temp_dir().join(format!("hex-recording-notify-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bundle);
        std::fs::create_dir_all(&bundle).unwrap();
        let clean = bundle.join("recording.mp4");
        std::fs::write(&clean, b"clean").unwrap();
        std::fs::write(bundle.join("effects.json"), b"{not json").unwrap();
        let notified = Cell::new(0);
        assert_eq!(
            sources::FINISH_FAILURE_NOTICE,
            "Could not finish the recording"
        );
        assert!(
            prepare_visuals(&bundle, || notified.set(notified.get() + 1)).is_err(),
            "invalid effects timeline must fail"
        );
        assert_eq!(notified.get(), 1);
        assert!(is_hud_bundle(&bundle));

        std::fs::remove_file(bundle.join("effects.json")).unwrap();
        let (visuals, validated, clean_start_ns) =
            prepare_visuals(&bundle, || notified.set(notified.get() + 1)).unwrap();
        assert!(visuals.files().is_empty());
        assert!(validated.is_none());
        assert_eq!(clean_start_ns, None);
        assert_eq!(notified.get(), 1, "legacy bundles keep legacy behavior");
        assert!(!is_hud_bundle(&bundle));
        std::fs::remove_dir_all(&bundle).unwrap();
    }

    #[test]
    fn write_movie_bakes_before_one_audio_mux_and_cleans_scratch() {
        use super::sources::{SourceFile, SourceKind};
        use std::cell::{Cell, RefCell};

        let root = std::env::temp_dir().join(format!("hex-recording-bake-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (clean, validated) = visual_bundle_fixture(&root);
        let final_path = root.join("final.mp4");
        let mic = root.join("mic.wav");
        std::fs::write(&mic, b"mic").unwrap();
        let sound = [SourceFile {
            file: mic,
            kind: SourceKind::Mic,
            offset_ms: -140,
        }];
        let bake_calls = Cell::new(0);
        let mux_calls = Cell::new(0);
        let scratch = RefCell::new(None);
        let private = root.join("private");
        std::fs::create_dir_all(&private).unwrap();
        let written = write_movie_with(
            &clean,
            &sound,
            Some(&validated),
            &final_path,
            &private,
            |clean, camera, timeline, visibility, output| {
                bake_calls.set(bake_calls.get() + 1);
                assert_eq!(clean, validated.clean.as_path());
                assert!(camera.is_none());
                assert_eq!(timeline, &validated.timeline);
                assert_eq!(visibility, validated.visibility);
                assert!(!output.exists());
                assert_ne!(
                    output.parent(),
                    final_path.parent(),
                    "bake scratch stays out of the export folder"
                );
                assert!(output.starts_with(&private));
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = std::fs::metadata(output.parent().unwrap())
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777;
                    assert_eq!(mode, 0o700);
                }
                *scratch.borrow_mut() = output.parent().map(|path| path.to_path_buf());
                std::fs::write(output, b"baked-video")?;
                Ok(())
            },
            |source, audio, output| {
                mux_calls.set(mux_calls.get() + 1);
                assert_eq!(audio.len(), 1);
                let bytes = std::fs::read(source).unwrap();
                assert_eq!(bytes, b"baked-video");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let mode = std::fs::metadata(source).unwrap().permissions().mode() & 0o777;
                    assert_eq!(mode, 0o600);
                }
                let mut mixed = b"muxed:".to_vec();
                mixed.extend_from_slice(&bytes);
                std::fs::write(output, mixed)?;
                Ok(MuxInfo {
                    audio_tracks: 1,
                    duration_ms: Some(1_000),
                    width: Some(320),
                    height: Some(200),
                    audible_inputs: vec![0],
                })
            },
        )
        .unwrap();
        assert!(!written.mux_failed);
        assert_eq!(bake_calls.get(), 1);
        assert_eq!(mux_calls.get(), 1);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"muxed:baked-video");
        let scratch = scratch.borrow().clone().expect("scratch path");
        assert_eq!(scratch.parent(), Some(private.as_path()));
        assert!(!scratch.exists());
        assert_eq!(std::fs::read_dir(&private).unwrap().count(), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn write_movie_bake_failure_never_falls_back_to_unbaked_movie() {
        use super::sources::{SourceFile, SourceKind};
        use std::cell::Cell;

        let root =
            std::env::temp_dir().join(format!("hex-recording-bake-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (clean, validated) = visual_bundle_fixture(&root);
        let final_path = root.join("final.mp4");
        let mic = root.join("mic.wav");
        std::fs::write(&mic, b"mic").unwrap();
        let sound = [SourceFile {
            file: mic,
            kind: SourceKind::Mic,
            offset_ms: -140,
        }];
        let muxed = Cell::new(false);
        let error = write_movie_with(
            &clean,
            &sound,
            Some(&validated),
            &final_path,
            &root,
            |_, _, _, _, _| anyhow::bail!("synthetic bake failure"),
            |_, _, _| {
                muxed.set(true);
                Ok(MuxInfo {
                    audio_tracks: 0,
                    duration_ms: None,
                    width: None,
                    height: None,
                    audible_inputs: Vec::new(),
                })
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("synthetic bake failure"));
        assert!(!muxed.get(), "a failed bake never reaches the audio mux");
        assert!(!final_path.exists(), "no unbaked fallback movie is written");
        assert!(clean.is_file());
        assert!(!root.read_dir().unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".hud-fx-bake-")
        }));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn write_movie_mux_failure_keeps_baked_movie_without_a_second_mux() {
        use super::sources::{SourceFile, SourceKind};
        use std::cell::Cell;

        let root =
            std::env::temp_dir().join(format!("hex-recording-mux-fail-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (clean, validated) = visual_bundle_fixture(&root);
        let final_path = root.join("final.mp4");
        let mic = root.join("mic.wav");
        std::fs::write(&mic, b"mic").unwrap();
        let sound = [SourceFile {
            file: mic,
            kind: SourceKind::Mic,
            offset_ms: -140,
        }];
        let mux_calls = Cell::new(0);
        let written = write_movie_with(
            &clean,
            &sound,
            Some(&validated),
            &final_path,
            &root,
            |_, _, _, _, output| {
                std::fs::write(output, b"baked-video")?;
                Ok(())
            },
            |_, _, _| {
                mux_calls.set(mux_calls.get() + 1);
                anyhow::bail!("synthetic mux failure")
            },
        )
        .unwrap();
        assert!(written.mux_failed);
        assert_eq!(mux_calls.get(), 1);
        assert_eq!(std::fs::read(&final_path).unwrap(), b"baked-video");
        assert!(!root.read_dir().unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".hud-fx-bake-")
        }));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
