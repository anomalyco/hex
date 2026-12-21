//! Off-listener HUD finalization: effects stop/finish at the exact stop
//! instant, pending acknowledgements, live-audio drain, and the validated
//! `effects.json` write before delivery.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;

use scrawl_capture::capture::{MovieCodec, MovieQuality, MovieSize};
use scrawl_capture::hud_fx::{
    CameraFrame, Codec, DEFAULT_CAMERA_TOP_PT, Effects as HudFxEffects, Rgb, TIMELINE_VERSION,
    Theme, Timeline, TimelineSpec,
};

use super::super::CaptureTarget;
use super::{CameraCancel, CameraStop, HudFailure};
use crate::app_settings::{RecordKind, RecordingCodec};
use crate::capture_host::staging::DeliveryLive;
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAck, HudCameraFrame, HudError, HudOptions, HudStartSpec,
};
use crate::screenshots::hud_audio::LiveAudioStop;
use crate::screenshots::hud_effects::EffectsData;

#[cfg(test)]
use std::sync::atomic::{AtomicU8, Ordering};

/// The listener hands one of these off-listener to the collector.
pub(crate) enum HudPendingEnd {
    Finish(Box<HudFinishPending>),
    Cancel(Box<HudCancelPending>),
}

impl HudPendingEnd {
    /// Runs on the collector after the screen stops. Finish finalizes effects
    /// and returns the data for the capture-finish thread; cancel/discard
    /// stops effects and drains the worker off-listener.
    pub(crate) fn finish(self) -> Option<HudFinish> {
        match self {
            Self::Finish(pending) => Some(pending.finalize()),
            Self::Cancel(pending) => {
                pending.finalize();
                None
            }
        }
    }

    pub(crate) fn cancel(self) {
        match self {
            Self::Finish(pending) => pending.abandon(HudError::new(
                "finish_failed",
                "Could not finish the recording",
            )),
            Self::Cancel(pending) => pending.finalize(),
        }
    }

    pub(crate) fn abandon(self, failure: HudError) {
        match self {
            Self::Finish(pending) => pending.abandon(failure),
            Self::Cancel(pending) => pending.abandon(failure),
        }
    }
}

/// A stopped HUD take whose effects session and acknowledgement are finalized
/// on the collector with the listener's exact stop instant; the audio worker
/// moves on to the capture-finish thread.
pub(crate) struct HudFinishPending {
    session_id: u64,
    stop_ns: u64,
    spec: HudStartSpec,
    live_audio: Option<LiveAudioStop>,
    effects_expected: bool,
    reply: Option<HudAck>,
    guard: Option<DeliveryLive>,
    camera: Option<CameraStop>,
}

impl HudFinishPending {
    #[expect(clippy::too_many_arguments, reason = "one HUD stop's whole context")]
    pub(crate) fn new(
        bundle: PathBuf,
        session_id: u64,
        stop_ns: u64,
        spec: HudStartSpec,
        live_audio: Option<LiveAudioStop>,
        effects_expected: bool,
        reply: Option<HudAck>,
        camera: CameraStop,
    ) -> Self {
        Self {
            session_id,
            stop_ns,
            spec,
            live_audio,
            effects_expected,
            reply,
            guard: Some(DeliveryLive::protect(bundle)),
            camera: Some(camera),
        }
    }

    /// Runs on the collector after the screen stops: finalizes effects at the
    /// exact stop instant and only then sends the terminal Finished ack, so
    /// the controller cannot auto-finish effects at a later time. The audio
    /// and camera workers are drained later by the finisher.
    pub(crate) fn finalize(self) -> HudFinish {
        let effects = finalize_effects(self.session_id, self.stop_ns, self.effects_expected);
        if let Some(ack) = self.reply {
            crate::screenshots::hud::ack(ack);
        }
        HudFinish {
            inner: Box::new(HudFinishData {
                effects,
                spec: self.spec,
                audio: self.live_audio,
                camera: self.camera,
                _guard: self.guard,
            }),
        }
    }

    fn abandon(mut self, failure: HudError) {
        let _ = finalize_effects(self.session_id, self.stop_ns, self.effects_expected);
        if let Some(camera) = self.camera.take() {
            camera.discard();
        }
        if let Some(mut ack) = self.reply {
            ack.result = Err(failure);
            crate::screenshots::hud::ack(ack);
        }
        if let Some(worker) = self.live_audio {
            discard_worker(worker);
        }
    }
}

/// A cancelled or discarded HUD take: stops effects at the exact instant,
/// acknowledges, and drains/removes the audio worker off-listener.
pub(crate) struct HudCancelPending {
    bundle: PathBuf,
    session_id: u64,
    stop_ns: u64,
    live_audio: Option<LiveAudioStop>,
    effects_stop: bool,
    reply: Option<HudAck>,
    remove_bundle: bool,
    camera: Option<CameraCancel>,
    _guard: DeliveryLive,
}

impl HudCancelPending {
    #[expect(clippy::too_many_arguments, reason = "one HUD stop's whole context")]
    pub(crate) fn new(
        bundle: PathBuf,
        session_id: u64,
        stop_ns: u64,
        live_audio: Option<LiveAudioStop>,
        effects_stop: bool,
        reply: Option<HudAck>,
        remove_bundle: bool,
        camera: Option<CameraCancel>,
    ) -> Self {
        Self {
            bundle: bundle.clone(),
            session_id,
            stop_ns,
            live_audio,
            effects_stop,
            reply,
            remove_bundle,
            camera,
            _guard: DeliveryLive::protect(bundle),
        }
    }

    pub(crate) fn finalize(mut self) {
        if self.effects_stop {
            let _ = finalize_effects(self.session_id, self.stop_ns, true);
        }
        if let Some(camera) = self.camera.take() {
            camera.wait();
        }
        if let Some(ack) = self.reply {
            crate::screenshots::hud::ack(ack);
        }
        if let Some(worker) = self.live_audio {
            discard_worker(worker);
        }
        if self.remove_bundle {
            super::super::remove_bundle(&self.bundle);
        }
    }

    fn abandon(mut self, failure: HudError) {
        if self.effects_stop {
            let _ = finalize_effects(self.session_id, self.stop_ns, true);
        }
        if let Some(camera) = self.camera.take() {
            camera.wait();
        }
        if let Some(mut ack) = self.reply {
            ack.result = Err(failure);
            crate::screenshots::hud::ack(ack);
        }
        if let Some(worker) = self.live_audio {
            discard_worker(worker);
        }
        if self.remove_bundle {
            super::super::remove_bundle(&self.bundle);
        }
    }
}

fn discard_worker(worker: LiveAudioStop) {
    if let Err(error) = worker.discard() {
        tracing::warn!(
            code = "hud_audio_discard_failed",
            hud_code = error.code,
            "could not discard recording HUD audio"
        );
    }
}

pub(crate) fn spawn_cancel(pending: HudCancelPending) {
    spawn_task("hex-hud-cancel", "hud_cancel_spawn_failed", move || {
        pending.finalize()
    });
}

pub(crate) fn spawn_abandon(pending: HudPendingEnd) {
    spawn_task("hex-hud-abandon", "hud_abandon_spawn_failed", move || {
        let failure = match &pending {
            HudPendingEnd::Finish(_) => {
                HudError::new("finish_failed", "Could not finish the recording")
            }
            HudPendingEnd::Cancel(_) => HudError::new("discard_failed", "The recording stopped"),
        };
        pending.abandon(failure);
    });
}

type OffListenerTask = Box<dyn FnOnce() + Send>;

fn spawn_task(name: &'static str, spawn_code: &'static str, task: impl FnOnce() + Send + 'static) {
    let task: Arc<Mutex<Option<OffListenerTask>>> = Arc::new(Mutex::new(Some(Box::new(task))));
    let worker_task = Arc::clone(&task);
    let spawned = thread::Builder::new().name(name.into()).spawn(move || {
        if let Some(task) = worker_task
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            task();
        }
    });
    if let Err(error) = spawned {
        tracing::warn!(
            %error,
            code = spawn_code,
            "could not spawn recording HUD cleanup worker"
        );
        if let Some(task) = task
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
        {
            task();
        }
    }
}

/// Effects data and start spec carried from stop to the finisher thread so
/// `effects.json` is written after the clean movie exists and before
/// delivery.
pub(crate) struct HudFinish {
    inner: Box<HudFinishData>,
}

struct HudFinishData {
    effects: HudEffects,
    spec: HudStartSpec,
    audio: Option<LiveAudioStop>,
    camera: Option<CameraStop>,
    _guard: Option<DeliveryLive>,
}

enum HudEffects {
    None,
    Data(EffectsData),
    Unavailable,
}

impl HudFinish {
    /// Stops, drains, and joins the live audio worker on the capture-finish
    /// thread before delivery.
    pub(crate) fn finish_audio(&mut self) -> Result<(), HudFailure> {
        let Some(worker) = self.inner.audio.take() else {
            return Ok(());
        };
        worker.finish().map_err(|error| {
            tracing::warn!(
                code = "hud_audio_finish_failed",
                hud_code = error.code,
                "could not finish recording HUD audio"
            );
            HudFailure {
                code: "hud_audio_finish_failed",
                message: "could not finish recording audio",
            }
        })
    }

    /// Releases the camera helper/source when the capture itself failed and
    /// the take will not reach effects finalization.
    pub(crate) fn discard_camera(mut self) {
        if let Some(camera) = self.inner.camera.take() {
            camera.discard();
        }
    }
}

#[cfg(test)]
static TEST_EXPECTED: AtomicU8 = AtomicU8::new(0);
#[cfg(test)]
static TEST_FINALIZER: Mutex<
    Option<Box<dyn FnOnce(u64, u64, bool) -> Option<EffectsData> + Send>>,
> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn set_test_effects_expected(expected: Option<bool>) {
    TEST_EXPECTED.store(
        match expected {
            Some(true) => 2,
            Some(false) => 1,
            None => 0,
        },
        Ordering::Release,
    );
}

#[cfg(test)]
pub(crate) fn set_test_effects_finalizer(
    finalizer: impl FnOnce(u64, u64, bool) -> Option<EffectsData> + Send + 'static,
) {
    *TEST_FINALIZER
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some(Box::new(finalizer));
}

#[cfg(test)]
pub(crate) fn reset_test_effects() {
    TEST_EXPECTED.store(0, Ordering::Release);
    TEST_FINALIZER
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take();
}

pub(super) fn effects_expected_for_stop(session_id: u64) -> bool {
    #[cfg(test)]
    match TEST_EXPECTED.load(Ordering::Acquire) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    crate::screenshots::hud_effects::owns_session(session_id)
}

fn finalize_effects(session_id: u64, stop_ns: u64, expected: bool) -> HudEffects {
    #[cfg(test)]
    if let Some(finalizer) = TEST_FINALIZER
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .take()
    {
        return effects_from_data(finalizer(session_id, stop_ns, expected), expected);
    }
    if !expected {
        return HudEffects::None;
    }
    effects_from_data(
        crate::screenshots::hud::finish_effects(session_id, stop_ns)
            .or_else(|| crate::screenshots::hud::take_effects(session_id)),
        expected,
    )
}

fn effects_from_data(data: Option<EffectsData>, expected: bool) -> HudEffects {
    match data {
        Some(data) if has_visual_events(&data) => HudEffects::Data(data),
        Some(_) => HudEffects::None,
        None if expected => HudEffects::Unavailable,
        None => HudEffects::None,
    }
}

fn has_visual_events(data: &EffectsData) -> bool {
    !data.clicks.is_empty() || !data.keys.is_empty() || !data.strokes.is_empty()
}

#[cfg(test)]
pub(crate) fn hud_finish_from(data: Option<EffectsData>, spec: HudStartSpec) -> Option<HudFinish> {
    hud_finish_with_camera(data, spec, None)
}

#[cfg(test)]
pub(crate) fn hud_finish_with_camera(
    data: Option<EffectsData>,
    spec: HudStartSpec,
    camera: Option<CameraStop>,
) -> Option<HudFinish> {
    let effects = match data {
        Some(data) if has_visual_events(&data) => HudEffects::Data(data),
        _ => HudEffects::None,
    };
    if matches!(effects, HudEffects::None) && camera.is_none() {
        return None;
    }
    Some(HudFinish {
        inner: Box::new(HudFinishData {
            effects,
            spec,
            audio: None,
            camera,
            _guard: None,
        }),
    })
}

/// Writes the validated effects timeline as `effects.json` in the clean bundle.
/// Called on the `capture-finish` thread after the movie is written and
/// before delivery starts. Busy/lost effects fail visibly instead of
/// delivering unbaked. Camera-only takes still write a valid timeline with
/// their clipped camera metadata; no camera file exists when the camera was
/// never enabled.
pub(crate) fn finish_recording_effects(
    bundle: &Path,
    mut finish: HudFinish,
) -> Result<(), HudFailure> {
    finish.finish_audio()?;
    let HudFinish { inner } = finish;
    let HudFinishData {
        effects,
        spec,
        audio: _,
        camera,
        _guard,
    } = *inner;
    let camera = match camera {
        Some(camera) => camera.finish_track()?,
        None => None,
    };
    let data = match effects {
        HudEffects::None => None,
        HudEffects::Unavailable => {
            return Err(HudFailure {
                code: "hud_effects_unavailable",
                message: "could not capture recording effects",
            });
        }
        HudEffects::Data(data) => Some(data),
    };
    if data.is_none() && camera.is_none() {
        return Ok(());
    }
    let manifest = capture_core::Manifest::read(bundle).map_err(|_| HudFailure {
        code: "hud_effects_write_failed",
        message: "could not write recording effects",
    })?;
    let source = manifest.sources.first().ok_or(HudFailure {
        code: "hud_effects_write_failed",
        message: "could not write recording effects",
    })?;
    let spec = timeline_spec(source, &spec).map_err(|_| HudFailure {
        code: "hud_effects_write_failed",
        message: "could not write recording effects",
    })?;
    let theme = resolved_theme();
    let path = bundle.join("effects.json");
    let written = match data {
        Some(data) => data.write_hud_fx_timeline(&path, source.start_ns, spec, theme, camera),
        None => {
            let timeline = Timeline {
                version: TIMELINE_VERSION,
                clean_start_ns: source.start_ns,
                spec,
                theme,
                camera,
                effects: HudFxEffects::default(),
            };
            write_timeline_private(&path, &timeline)
        }
    };
    written.map_err(|_| {
        let _ = std::fs::remove_file(&path);
        HudFailure {
            code: "hud_effects_write_failed",
            message: "could not write recording effects",
        }
    })?;
    Ok(())
}

fn write_timeline_private(path: &Path, timeline: &Timeline) -> std::io::Result<()> {
    timeline
        .validate()
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
    let bytes = serde_json::to_vec(timeline)
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error.to_string()))?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

pub(crate) fn hud_capture_target(
    spec: &HudStartSpec,
) -> std::result::Result<CaptureTarget, HudError> {
    let [x, y, width, height] = spec.selection.frame;
    let finite = [x, y, width, height].iter().all(|value| value.is_finite());
    match spec.target {
        RecordKind::Screen => {
            if !finite || width <= 0.0 || height <= 0.0 {
                return Err(HudError::new(
                    "invalid_selection",
                    "The display is not available to record",
                ));
            }
            Ok(CaptureTarget::Display {
                at: [f64::from(x + width * 0.5), f64::from(y + height * 0.5)],
            })
        }
        RecordKind::Window => {
            let id = spec
                .selection
                .window
                .as_ref()
                .map(|window| window.id)
                .filter(|id| *id != 0)
                .ok_or_else(|| {
                    HudError::new("invalid_selection", "Choose a valid window to record")
                })?;
            Ok(CaptureTarget::Window { id })
        }
        RecordKind::Area => {
            if !finite || width <= 0.0 || height <= 0.0 {
                return Err(HudError::new(
                    "invalid_selection",
                    "Choose a valid area to record",
                ));
            }
            Ok(CaptureTarget::Area {
                rect: [
                    f64::from(x),
                    f64::from(y),
                    f64::from(width),
                    f64::from(height),
                ],
            })
        }
    }
}

pub(crate) fn clean_movie(options: &HudOptions) -> MovieQuality {
    MovieQuality::Full(MovieSize {
        one_x: options.scale_to_1x,
        long_edge: options.max_resolution.long_edge(),
        fps: options.fps.clamp(1, 60),
        quality: options.quality.hundredths(),
        codec: match options.codec {
            RecordingCodec::H264 => MovieCodec::H264,
            RecordingCodec::Hevc => MovieCodec::Hevc,
        },
        system_audio: false,
    })
}

pub(crate) fn timeline_spec(
    source: &capture_core::SourceEntry,
    start: &HudStartSpec,
) -> color_eyre::Result<TimelineSpec> {
    let camera_frame = match start.camera_frame {
        HudCameraFrame::Circle => CameraFrame::Circle,
        HudCameraFrame::Square => CameraFrame::Square,
        HudCameraFrame::Portrait => CameraFrame::Portrait,
    };
    let codec = match start.options.codec {
        RecordingCodec::H264 => Codec::H264,
        RecordingCodec::Hevc => Codec::Hevc,
    };
    Ok(TimelineSpec {
        width: source.width,
        height: source.height,
        scale: encoded_scale(source, start),
        fps: start.options.fps.clamp(1, 60),
        codec,
        quality: f64::from(start.options.quality.hundredths()) / 100.0,
        camera_frame,
        camera_top_pt: DEFAULT_CAMERA_TOP_PT,
    })
}

fn encoded_scale(source: &capture_core::SourceEntry, start: &HudStartSpec) -> f64 {
    if source.frame.width.is_finite() && source.frame.width > 0.0 && source.width > 0 {
        let ratio = f64::from(source.width) / source.frame.width;
        if ratio.is_finite() && ratio > 0.0 {
            return ratio;
        }
    }
    if let Some(scale) = source
        .scale
        .filter(|scale| scale.is_finite() && *scale > 0.0)
    {
        return scale;
    }
    let display = f64::from(start.selection.display.scale);
    if display.is_finite() && display > 0.0 {
        display
    } else {
        1.0
    }
}

pub(crate) fn resolved_theme() -> Theme {
    let dark = crate::labs::window_dark(
        &crate::app_settings::AppSettings::saved_labs(),
        system_dark(),
    );
    theme_for_dark(dark)
}

pub(crate) fn theme_for_dark(dark: bool) -> Theme {
    let colors = rune_theme_opencode::kit(dark).c;
    Theme {
        base: rgb(colors.bg_base),
        ink: rgb(colors.text_base),
        danger: rgb(colors.danger.fg),
        layer: rgb(colors.layer_02),
    }
}

fn rgb(color: rune::Color) -> Rgb {
    let channel = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        (rune::color::srgb_encode(value) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgb::new(channel(color.r), channel(color.g), channel(color.b))
}

fn system_dark() -> bool {
    use objc2_foundation::{NSString, NSUserDefaults};
    let style = NSUserDefaults::standardUserDefaults()
        .stringForKey(&NSString::from_str("AppleInterfaceStyle"));
    style.is_some_and(|style| style.to_string().trim().eq_ignore_ascii_case("dark"))
}

#[allow(dead_code, reason = "keeps the hud_fx timeline error type reachable")]
fn _timeline_error_type(_: color_eyre::Report) {}
