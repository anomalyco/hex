use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use scrawl_capture::audio::RecordedAudio;
use scrawl_capture::capture::{MovieCodec, MovieQuality, MovieSize, Target};
use scrawl_capture::hud_fx::{CameraFrame, Codec, Rgb, Timeline};

use super::super::tests::{FakeEngine, FakeTimeline, FakeTranscriber, temp_dir, wait_for_last};
use super::super::{CaptureCommand, CaptureEngine, CaptureHost, Recording, Sealed, Written};
use super::{
    clean_movie, finish_recording_effects, hud_capture_target, hud_finish_from, resolved_theme,
    theme_for_dark, timeline_spec,
};
use crate::app_settings::{MaxResolution, RecordKind, RecordingCodec, RecordingQuality};
use crate::audio::CaptureInstant;
use crate::rune_ui::capture_capsule::hud::contract::{
    CAMERA_NONE, HudAckBody, HudCameraFrame, HudCommand, HudCommandBody, HudDisplay,
    HudInputChannel, HudOptions, HudSelection, HudStartSpec,
};
use crate::screenshots::hud_effects::{
    ClickEvent, EFFECTS_SCHEMA_VERSION, EffectMask, EffectsData, SelectionRect,
};

fn display(scale: f32) -> HudDisplay {
    HudDisplay {
        id: 1,
        frame: [0.0, 0.0, 1280.0, 800.0],
        visible_frame: [0.0, 24.0, 1280.0, 776.0],
        scale,
        safe_top: 24.0,
    }
}

fn start_spec(options: HudOptions, camera_frame: HudCameraFrame) -> HudStartSpec {
    let display = display(2.0);
    HudStartSpec {
        target: RecordKind::Area,
        selection: HudSelection::area(display, [10.0, 20.0, 400.0, 300.0]),
        options,
        clicks: false,
        keys: false,
        microphone: CAMERA_NONE.to_owned(),
        microphone_on: false,
        system_audio_on: false,
        camera: CAMERA_NONE.to_owned(),
        camera_on: false,
        camera_frame,
    }
}

fn effects_data(with_click: bool) -> EffectsData {
    EffectsData {
        version: EFFECTS_SCHEMA_VERSION,
        session_id: 9,
        generation: 4,
        start_host_ns: 5_000_000_000,
        stop_host_ns: 6_000_000_000,
        target: SelectionRect {
            x: 10.0,
            y: 20.0,
            width: 400.0,
            height: 300.0,
        },
        enabled: EffectMask {
            clicks: with_click,
            keys: false,
            drawing: true,
        },
        captured: EffectMask {
            clicks: with_click,
            keys: false,
            drawing: false,
        },
        dropped: Default::default(),
        clicks: if with_click {
            vec![ClickEvent {
                x: 12.0,
                y: 30.0,
                host_ns: 5_500_000_000,
            }]
        } else {
            Vec::new()
        },
        keys: Vec::new(),
        strokes: Vec::new(),
    }
}

fn expected_rgb(color: rune::Color) -> Rgb {
    let channel = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        (rune::color::srgb_encode(value) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgb::new(channel(color.r), channel(color.g), channel(color.b))
}

#[test]
fn themes_resolve_native_kit_tokens_through_srgb_encode() {
    for dark in [false, true] {
        let kit = rune_theme_opencode::kit(dark).c;
        let theme = theme_for_dark(dark);
        assert_eq!(theme.base, expected_rgb(kit.bg_base));
        assert_eq!(theme.ink, expected_rgb(kit.text_base));
        assert_eq!(theme.danger, expected_rgb(kit.danger.fg));
        assert_eq!(theme.layer, expected_rgb(kit.layer_02));
    }
    assert_ne!(theme_for_dark(true).base, theme_for_dark(false).base);
}

#[test]
fn clean_movie_options_are_video_only_and_never_enable_system_audio() {
    let options = HudOptions {
        scale_to_1x: true,
        max_resolution: MaxResolution::P1080,
        fps: 30,
        codec: RecordingCodec::Hevc,
        quality: RecordingQuality::Low,
    };
    assert_eq!(
        clean_movie(&options),
        MovieQuality::Full(MovieSize {
            one_x: true,
            long_edge: Some(1920),
            fps: 30,
            quality: 30,
            codec: MovieCodec::Hevc,
            system_audio: false,
        })
    );
}

#[test]
fn timeline_spec_uses_encoded_size_scale_and_hud_options() {
    let source = capture_core::SourceEntry {
        source: capture_core::Source::Display(1),
        label: None,
        file: "recording.mp4".into(),
        start_ns: 5_000_000_100,
        duration_ms: 1_000,
        width: 2560,
        height: 1440,
        scale: Some(2.0),
        frame: capture_core::Rect {
            x: 10.0,
            y: 20.0,
            width: 1512.0,
            height: 850.0,
        },
        audio_tracks: Vec::new(),
        error: None,
    };
    let options = HudOptions {
        scale_to_1x: true,
        max_resolution: MaxResolution::P1080,
        fps: 30,
        codec: RecordingCodec::Hevc,
        quality: RecordingQuality::Low,
    };
    let spec = timeline_spec(&source, &start_spec(options, HudCameraFrame::Portrait)).unwrap();
    assert_eq!(spec.width, 2560);
    assert_eq!(spec.height, 1440);
    assert!((spec.scale - 2560.0 / 1512.0).abs() < 1e-9);
    assert_eq!(spec.fps, 30);
    assert_eq!(spec.codec, Codec::Hevc);
    assert!((spec.quality - 0.3).abs() < 1e-9);
    assert_eq!(spec.camera_frame, CameraFrame::Portrait);
    assert!((spec.camera_top_pt - 48.0).abs() < 1e-9);
}

#[test]
fn hud_finish_is_omitted_without_visual_events() {
    let spec = start_spec(HudOptions::default(), HudCameraFrame::Circle);
    assert!(hud_finish_from(None, spec.clone()).is_none());
    assert!(hud_finish_from(Some(effects_data(false)), spec).is_none());
}

#[test]
fn finish_writes_a_valid_timeline_before_delivery_and_keeps_camera_absent() {
    let dir = temp_dir("hud-effects");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("capture.json"),
        r#"{
            "version": 1,
            "clock": "mach_host_ns",
            "anchor_ns": 5000000000,
            "sources": [{
                "source": { "kind": "display", "id": 1 },
                "file": "recording.mp4",
                "start_ns": 5000000100,
                "duration_ms": 1000,
                "width": 640,
                "height": 360,
                "scale": 2.0,
                "frame": { "x": 10.0, "y": 20.0, "width": 320.0, "height": 180.0 },
                "audio_tracks": []
            }],
            "files": [],
            "audio_gaps": [],
            "missing_permissions": []
        }"#,
    )
    .unwrap();
    let finish = hud_finish_from(
        Some(effects_data(true)),
        start_spec(HudOptions::default(), HudCameraFrame::Circle),
    )
    .unwrap();
    finish_recording_effects(&dir, finish).unwrap();
    let path = dir.join("effects.json");
    let bytes = std::fs::read(&path).unwrap();
    let timeline: Timeline = serde_json::from_slice(&bytes).unwrap();
    timeline.validate().unwrap();
    assert_eq!(timeline.clean_start_ns, 5_000_000_100);
    assert_eq!(timeline.spec.width, 640);
    assert_eq!(timeline.spec.height, 360);
    assert!((timeline.spec.scale - 2.0).abs() < 1e-9);
    assert_eq!(timeline.spec.fps, 60);
    assert_eq!(timeline.spec.codec, Codec::H264);
    assert!((timeline.spec.quality - 0.7).abs() < 1e-9);
    assert_eq!(timeline.spec.camera_frame, CameraFrame::Circle);
    assert!(timeline.camera.is_none());
    assert_eq!(timeline.theme, resolved_theme());
    assert_eq!(timeline.effects.clicks.len(), 1);
    assert_eq!(timeline.effects.clicks[0].x, 12.0);
    assert_eq!(timeline.effects.clicks[0].y, 30.0);
    assert_eq!(timeline.effects.clicks[0].host_ns, 5_500_000_000);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn finish_without_a_manifest_fails_without_leaving_effects_json() {
    let dir = temp_dir("hud-effects-missing");
    std::fs::create_dir_all(&dir).unwrap();
    let finish = hud_finish_from(
        Some(effects_data(true)),
        start_spec(HudOptions::default(), HudCameraFrame::Circle),
    )
    .unwrap();
    assert!(finish_recording_effects(&dir, finish).is_err());
    assert!(!dir.join("effects.json").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hud_targets_map_selection_and_reject_invalid_frames() {
    let spec = start_spec(HudOptions::default(), HudCameraFrame::Circle);
    assert!(matches!(
        hud_capture_target(&spec).unwrap(),
        crate::capture_host::CaptureTarget::Area { rect } if rect == [10.0, 20.0, 400.0, 300.0]
    ));
    let mut tiny = start_spec(HudOptions::default(), HudCameraFrame::Circle);
    tiny.selection.frame = [100.0, 120.0, 36.0, 36.0];
    assert!(matches!(
        hud_capture_target(&tiny).unwrap(),
        crate::capture_host::CaptureTarget::Area { rect } if rect == [100.0, 120.0, 36.0, 36.0]
    ));
    let mut screen = spec.clone();
    screen.target = RecordKind::Screen;
    screen.selection.frame = [0.0, 0.0, 1280.0, 800.0];
    assert!(matches!(
        hud_capture_target(&screen).unwrap(),
        crate::capture_host::CaptureTarget::Display { at } if at == [640.0, 400.0]
    ));
    let mut window = spec.clone();
    window.target = RecordKind::Window;
    assert!(hud_capture_target(&window).is_err());
    window.selection.window = Some(crate::rune_ui::capture_capsule::hud::contract::HudWindow {
        id: 42,
        label: "Window".into(),
        frame: window.selection.frame,
    });
    assert!(matches!(
        hud_capture_target(&window).unwrap(),
        crate::capture_host::CaptureTarget::Window { id: 42 }
    ));
    let mut invalid = spec;
    invalid.target = RecordKind::Area;
    invalid.selection.frame = [0.0, 0.0, 0.0, 100.0];
    assert!(hud_capture_target(&invalid).is_err());
}

#[test]
fn hud_command_starts_clean_video_and_allows_live_camera_toggle() {
    let dir = temp_dir("hud-start");
    let audio = FakeTimeline::default();
    let engine = FakeEngine::new(Arc::new(FakeTranscriber));
    let mut host = CaptureHost::with(engine.clone(), Some(dir.clone())).unwrap();
    let spec = start_spec(HudOptions::default(), HudCameraFrame::Circle);
    let start = HudCommand::new(1, 9, 4, HudCommandBody::Start(spec.clone()));
    host.command(CaptureCommand::Hud(start), &audio);
    for _ in 0..400 {
        host.reap(CaptureInstant::now(), &audio);
        if host
            .hud
            .active
            .as_ref()
            .is_some_and(|take| take.start_acknowledged)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let take = host.hud.active.as_ref().expect("HUD take active");
    assert!(take.start_acknowledged);
    assert_eq!(take.session_id, 9);
    assert_eq!(take.generation, 4);
    let bundle = host
        .active
        .as_ref()
        .expect("HUD capture active")
        .bundle
        .clone();
    assert!(super::owns_bundle(&bundle));
    assert!(!super::owns_bundle(&bundle.join("other")));
    let starts = engine.starts.lock().unwrap();
    assert_eq!(starts.len(), 1);
    assert!(starts[0].clip);
    assert_eq!(starts[0].movie, clean_movie(&spec.options));
    assert_eq!(starts[0].audio, scrawl_capture::capture::AudioIn::External);
    drop(starts);

    let camera = HudCommand::new(
        2,
        9,
        4,
        HudCommandBody::SetInput {
            channel: HudInputChannel::Camera,
            on: true,
        },
    );
    host.command(CaptureCommand::Hud(camera), &audio);
    let take = host.hud.active.as_ref().expect("camera leaves the take");
    assert_eq!(take.session_id, 9);
    assert!(host.active.is_some());

    let finish = HudCommand::new(3, 9, 4, HudCommandBody::Finish);
    host.command(CaptureCommand::Hud(finish), &audio);
    assert!(host.active.is_none());
    assert!(host.hud.active.is_none());
    for _ in 0..400 {
        if let crate::control::ControlReply::ScrawlCapture(report) =
            host.control(crate::control::ScrawlCaptureAction::Status, &audio)
            && report.state == crate::control::ScrawlCaptureState::Idle
            && report.finishing.is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

const HUD_CAPTURE_MANIFEST: &str = r#"{
    "version": 1,
    "clock": "mach_host_ns",
    "anchor_ns": 5000000000,
    "sources": [{
        "source": { "kind": "display", "id": 1 },
        "file": "recording.mp4",
        "start_ns": 5000000100,
        "duration_ms": 1000,
        "width": 640,
        "height": 360,
        "scale": 2.0,
        "frame": { "x": 10.0, "y": 20.0, "width": 320.0, "height": 180.0 },
        "audio_tracks": []
    }],
    "files": [],
    "audio_gaps": [],
    "missing_permissions": []
}"#;

pub(super) struct ManifestEngine;

struct ManifestRecording {
    dir: PathBuf,
}

struct ManifestSealed {
    dir: PathBuf,
}

impl CaptureEngine for ManifestEngine {
    fn start(&self, start: scrawl_capture::capture::Start) -> anyhow::Result<Box<dyn Recording>> {
        let dir = start
            .bundle_dir
            .ok_or_else(|| anyhow::anyhow!("missing bundle dir"))?;
        Ok(Box::new(ManifestRecording { dir }))
    }

    fn target(&self, _target: crate::capture_host::CaptureTarget) -> anyhow::Result<Target> {
        Ok(Target::ActiveDisplay)
    }
}

impl Recording for ManifestRecording {
    fn cancel(self: Box<Self>) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    fn stop(self: Box<Self>) -> Box<dyn Sealed> {
        Box::new(ManifestSealed { dir: self.dir })
    }
}

impl Sealed for ManifestSealed {
    fn cancel(self: Box<Self>) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    fn finish(self: Box<Self>, _audio: Option<RecordedAudio>) -> anyhow::Result<Written> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.dir.join("capture.json"), HUD_CAPTURE_MANIFEST)?;
        std::fs::write(self.dir.join("recording.mp4"), b"movie")?;
        Ok(Written {
            words: 0,
            gaps: 0,
            audio_stopped_at_ms: None,
            missing_transcript: None,
            transcript_pending: false,
            deferred_transcript: None,
        })
    }
}

struct EffectsSeam;

impl Drop for EffectsSeam {
    fn drop(&mut self) {
        super::finish::reset_test_effects();
    }
}

fn effects_seam() -> EffectsSeam {
    super::finish::reset_test_effects();
    EffectsSeam
}

fn start_hud_take(host: &mut CaptureHost, audio: &FakeTimeline) -> PathBuf {
    let spec = start_spec(HudOptions::default(), HudCameraFrame::Circle);
    let start = HudCommand::new(1, 9, 4, HudCommandBody::Start(spec));
    host.command(CaptureCommand::Hud(start), audio);
    for _ in 0..400 {
        host.reap(CaptureInstant::now(), audio);
        if host
            .hud
            .active
            .as_ref()
            .is_some_and(|take| take.start_acknowledged)
        {
            return host
                .active
                .as_ref()
                .expect("HUD capture active")
                .bundle
                .clone();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("HUD take never started");
}

#[test]
fn hud_discard_cancels_a_pending_start_before_it_is_acknowledged() {
    let dir = temp_dir("hud-start-discard");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let _ = super::engine::take_test_acks();
    let spec = start_spec(HudOptions::default(), HudCameraFrame::Circle);
    host.hud_command(
        HudCommand::new(1, 9, 4, HudCommandBody::Start(spec)),
        CaptureInstant::now(),
        &audio,
    )
    .unwrap();
    assert!(host.hud.active.is_some());
    assert!(host.hud.start_rx.is_some());
    host.hud_command(
        HudCommand::new(2, 9, 4, HudCommandBody::Discard),
        CaptureInstant::now(),
        &audio,
    )
    .unwrap();
    assert!(host.hud.active.is_none());
    assert!(host.hud.start_rx.is_none());
    assert!(host.active.is_none());
    host.reap(CaptureInstant::now(), &audio);
    let acks = super::engine::take_test_acks();
    assert!(
        !acks
            .iter()
            .any(|ack| matches!(ack.result, Ok(HudAckBody::Started { .. }))),
        "cancelled Start must not acknowledge Started: {acks:?}"
    );
    for _ in 0..400 {
        if let crate::control::ControlReply::ScrawlCapture(report) =
            host.control(crate::control::ScrawlCaptureAction::Status, &audio)
            && report.state == crate::control::ScrawlCaptureState::Idle
            && report.finishing.is_empty()
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hud_finish_without_an_active_take_replies_error_not_finished() {
    let dir = temp_dir("hud-finish-missing");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let _ = super::engine::take_test_acks();
    host.hud_command(
        HudCommand::new(900_003, 9, 4, HudCommandBody::Finish),
        CaptureInstant::now(),
        &audio,
    )
    .unwrap();
    let acks = super::engine::take_test_acks();
    let finish = acks
        .into_iter()
        .find(|ack| ack.cmd_id == 900_003)
        .expect("Finish command acknowledgment");
    assert!(
        matches!(finish.result, Err(ref error) if error.code == "finish_failed"),
        "missing take must not report Ok(Finished): {:?}",
        finish.result
    );
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hud_finish_is_async_and_finalizes_effects_at_the_exact_stop_instant() {
    let _seam = effects_seam();
    let dir = temp_dir("hud-async-finish");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_hud_take(&mut host, &audio);
    let (seen_tx, seen_rx) = mpsc::sync_channel::<(u64, u64, bool)>(1);
    let (release, wait) = mpsc::sync_channel(1);
    super::finish::set_test_effects_expected(Some(true));
    super::finish::set_test_effects_finalizer(move |session_id, stop_ns, expected| {
        let _ = seen_tx.send((session_id, stop_ns, expected));
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        let mut data = effects_data(true);
        data.session_id = session_id;
        data.stop_host_ns = stop_ns;
        Some(data)
    });
    let stop = CaptureInstant::from_nanos(7_000_000_123);
    host.hud_command(
        HudCommand::new(3, 9, 4, HudCommandBody::Finish),
        stop,
        &audio,
    )
    .unwrap();
    let (session_id, stop_ns, expected) = seen_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    release.send(()).unwrap();
    assert_eq!(session_id, 9);
    assert_eq!(stop_ns, stop.as_nanos());
    assert!(expected);
    assert!(host.active.is_none());
    assert!(host.hud.active.is_none());
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "done");
    let bytes = std::fs::read(bundle.join("effects.json")).expect("effects.json before delivery");
    let timeline: Timeline = serde_json::from_slice(&bytes).unwrap();
    timeline.validate().unwrap();
    assert_eq!(timeline.effects.clicks.len(), 1);
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hud_finish_unavailable_effects_fails_visibly_and_keeps_staging_undelivered() {
    let _seam = effects_seam();
    let dir = temp_dir("hud-unavailable-effects");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_hud_take(&mut host, &audio);
    super::finish::set_test_effects_expected(Some(true));
    super::finish::set_test_effects_finalizer(|_, _, _| None);
    host.hud_command(
        HudCommand::new(3, 9, 4, HudCommandBody::Finish),
        CaptureInstant::from_nanos(7_000_000_123),
        &audio,
    )
    .unwrap();
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "failed");
    assert_eq!(last.bundle, bundle);
    assert!(
        bundle.is_dir(),
        "failed HUD staging bundle stays recoverable"
    );
    assert!(!bundle.join("effects.json").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hud_discard_is_async_and_stops_effects_at_the_exact_stop_instant() {
    let _seam = effects_seam();
    let dir = temp_dir("hud-async-discard");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_hud_take(&mut host, &audio);
    let (seen_tx, seen_rx) = mpsc::sync_channel::<(u64, u64, bool)>(1);
    let (release, wait) = mpsc::sync_channel(1);
    super::finish::set_test_effects_expected(Some(true));
    super::finish::set_test_effects_finalizer(move |session_id, stop_ns, expected| {
        let _ = seen_tx.send((session_id, stop_ns, expected));
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        Some(effects_data(true))
    });
    let stop = CaptureInstant::from_nanos(7_000_000_456);
    host.hud_command(
        HudCommand::new(4, 9, 4, HudCommandBody::Discard),
        stop,
        &audio,
    )
    .unwrap();
    let (session_id, stop_ns, expected) = seen_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    release.send(()).unwrap();
    assert_eq!(session_id, 9);
    assert_eq!(stop_ns, stop.as_nanos());
    assert!(expected);
    host.shutdown(&audio);
    assert!(!bundle.exists(), "discard removes the staging bundle");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn hud_toggle_runs_before_the_recording_gate() {
    let mut legacy_called = false;
    let stopped = super::toggle_first(
        || false,
        || Some(true),
        || {
            legacy_called = true;
            false
        },
    );
    assert!(
        stopped,
        "an active HUD take stops even when recording is off"
    );
    assert!(!legacy_called);
    let mut legacy_called = false;
    assert!(
        !super::toggle_first(
            || false,
            || None,
            || {
                legacy_called = true;
                true
            },
        ),
        "the legacy gate still refuses a new start when recording is off"
    );
    assert!(!legacy_called);
    assert!(super::toggle_first(|| true, || None, || true));
}
