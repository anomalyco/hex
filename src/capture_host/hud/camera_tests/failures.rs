#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn unsafe_enable_error_disposes_backend_and_drops_stale_track() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-unsafe-enable");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    let frame = CameraPreviewFrame::new(100, 2, 2, vec![1, 2, 3]).unwrap();
    setup.shared.set_latest_frame(Some(frame));
    wait_preview(&setup.events, 9, 4, true).expect("preview before disable");
    set_camera(&mut host, &audio, 3, 9, 4, false);
    wait_preview(&setup.events, 9, 4, false);
    let ack = wait_ack(&setup.events, 3);
    assert!(matches!(
        ack.result,
        Ok(HudAckBody::Input { on: false, .. })
    ));
    assert!(bundle.join("camera.mov").exists());

    setup.shared.set_enable_outcome(CameraErrorCode::Timeout);
    set_camera(&mut host, &audio, 4, 9, 4, true);
    let ack = wait_ack(&setup.events, 4);
    assert_eq!(
        ack.result,
        Err(HudError::new("camera_timeout", "Camera unavailable"))
    );
    wait_until(|| setup.shared.dropped_calls() > 0);
    wait_until(|| !bundle.join("camera.mov").exists());
    assert!(host.active.is_some());
    finish_take(&mut host, &audio, &bundle, 5, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn safe_enable_error_preserves_previous_spans_for_finish() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-safe-enable");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    set_camera(&mut host, &audio, 3, 9, 4, false);
    wait_preview(&setup.events, 9, 4, false);
    let ack = wait_ack(&setup.events, 3);
    assert!(matches!(
        ack.result,
        Ok(HudAckBody::Input { on: false, .. })
    ));
    setup
        .shared
        .set_enable_outcome(CameraErrorCode::DeviceUnavailable);
    set_camera(&mut host, &audio, 4, 9, 4, true);
    let ack = wait_ack(&setup.events, 4);
    assert_eq!(
        ack.result,
        Err(HudError::new(
            "camera_unavailable",
            "The camera is not available"
        ))
    );
    assert_eq!(setup.shared.dropped_calls(), 0);
    assert!(bundle.join("camera.mov").exists());
    let stop_ns = 7_000_000_123;
    finish_take(&mut host, &audio, &bundle, 5, 9, 4, stop_ns);
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(bundle.join("effects.json")).unwrap()).unwrap();
    timeline.validate().unwrap();
    let camera = timeline.camera.expect("previous spans preserved");
    assert_eq!(
        camera.spans,
        vec![MetaSpan {
            start_ns: 5_000_000_200,
            end_ns: stop_ns,
        }]
    );
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn unsafe_disable_error_disposes_backend_and_never_bakes_stale_track() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-unsafe-disable");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    let frame = CameraPreviewFrame::new(200, 2, 2, vec![4, 5, 6]).unwrap();
    setup.shared.set_latest_frame(Some(frame));
    wait_preview(&setup.events, 9, 4, true).expect("preview before failed disable");
    setup.shared.set_disable_outcome(CameraErrorCode::Protocol);
    set_camera(&mut host, &audio, 3, 9, 4, false);
    wait_preview(&setup.events, 9, 4, false);
    let ack = wait_ack(&setup.events, 3);
    assert_eq!(
        ack.result,
        Err(HudError::new("camera_failed", "Camera unavailable"))
    );
    wait_until(|| setup.shared.dropped_calls() > 0);
    wait_until(|| !bundle.join("camera.mov").exists());
    assert!(host.active.is_some());
    finish_take(&mut host, &audio, &bundle, 4, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn failed_disable_disposes_even_safe_rejection_to_avoid_active_camera() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-failed-disable");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    let frame = CameraPreviewFrame::new(300, 2, 2, vec![7, 8, 9]).unwrap();
    setup.shared.set_latest_frame(Some(frame));
    wait_preview(&setup.events, 9, 4, true).expect("preview before safe disable failure");
    setup
        .shared
        .set_disable_outcome(CameraErrorCode::DeviceUnavailable);
    set_camera(&mut host, &audio, 3, 9, 4, false);
    wait_preview(&setup.events, 9, 4, false);
    let ack = wait_ack(&setup.events, 3);
    assert_eq!(
        ack.result,
        Err(HudError::new(
            "camera_unavailable",
            "The camera is not available"
        ))
    );
    wait_until(|| setup.shared.dropped_calls() > 0);
    wait_until(|| !bundle.join("camera.mov").exists());
    assert!(host.active.is_some());
    finish_take(&mut host, &audio, &bundle, 4, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn live_writer_failure_drops_camera_layer_and_delivers_effects_cleanly() {
    let _seam = effects_seam();
    super::super::finish::set_test_effects_expected(Some(true));
    super::super::finish::set_test_effects_finalizer(|session_id, stop_ns, _| {
        let mut data = effects_data(true);
        data.session_id = session_id;
        data.stop_host_ns = stop_ns;
        Some(data)
    });
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-writer-live");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    let frame = CameraPreviewFrame::new(400, 2, 2, vec![10, 11, 12]).unwrap();
    setup.shared.set_latest_frame(Some(frame));
    wait_preview(&setup.events, 9, 4, true).expect("preview before writer failure");
    setup.shared.simulate_writer_failure(6_000_000_000);
    wait_preview(&setup.events, 9, 4, false);
    let status = wait_notice(&setup.events, 9, 4, false, Some("camera_failed"));
    let HudStatus::Input {
        reason: Some(error),
        ..
    } = status
    else {
        unreachable!()
    };
    assert_eq!(error, HudError::new("camera_failed", "Camera unavailable"));
    wait_until(|| !bundle.join("camera.mov").exists());
    assert!(host.active.is_some());
    finish_take(&mut host, &audio, &bundle, 3, 9, 4, 7_000_000_123);
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(bundle.join("effects.json")).unwrap()).unwrap();
    timeline.validate().unwrap();
    assert!(timeline.camera.is_none());
    assert_eq!(timeline.effects.clicks.len(), 1);
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn finish_writer_failure_without_live_notice_delivers_clean_and_notifies() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-writer-finish");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    setup
        .shared
        .set_finish_outcome(Some(CameraErrorCode::WriteFailed));
    finish_take(&mut host, &audio, &bundle, 3, 9, 4, 7_000_000_123);
    let status = wait_notice(&setup.events, 9, 4, false, Some("camera_failed"));
    assert!(matches!(
        status,
        HudStatus::Input {
            reason: Some(_),
            ..
        }
    ));
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn discard_supersedes_pending_set_input_with_terminal_ack_and_cleanup() {
    let setup = fake_setup();
    setup.shared.block_enable();
    let dir = temp_dir("hud-camera-pending-discard-input");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    setup.shared.wait_until_waiting();
    let called = Instant::now();
    discard_take(&mut host, &audio, 3, 9, 4, 7_000_000_123);
    assert!(called.elapsed() < Duration::from_millis(500));
    wait_until(|| setup.shared.is_aborted());
    wait_until(|| !bundle.exists());
    let ack = wait_ack(&setup.events, 2);
    assert_eq!(
        ack.result,
        Err(HudError::new("camera_failed", "Camera unavailable"))
    );
    assert!(setup.shared.dropped_calls() > 0);
    assert!(host.hud.active.is_none());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn finish_abort_after_previous_spans_never_bakes_stale_track() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-abort-stale");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    set_camera(&mut host, &audio, 3, 9, 4, false);
    let ack = wait_ack(&setup.events, 3);
    assert!(matches!(
        ack.result,
        Ok(HudAckBody::Input { on: false, .. })
    ));
    assert!(bundle.join("camera.mov").exists());
    setup.shared.block_enable();
    set_camera(&mut host, &audio, 4, 9, 4, true);
    setup.shared.wait_until_waiting();
    finish_take(&mut host, &audio, &bundle, 5, 9, 4, 7_000_000_123);
    wait_until(|| setup.shared.is_aborted());
    let ack = wait_ack(&setup.events, 4);
    assert_eq!(
        ack.result,
        Err(HudError::new("camera_failed", "Camera unavailable"))
    );
    assert!(setup.shared.dropped_calls() > 0);
    assert!(!bundle.join("camera.mov").exists());
    assert!(!bundle.join("effects.json").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn writer_failure_retry_finish_preserves_new_valid_track() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-writer-retry-track");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    setup.shared.simulate_writer_failure(6_000_000_000);
    wait_preview(&setup.events, 9, 4, false);
    let status = wait_notice(&setup.events, 9, 4, false, Some("camera_failed"));
    assert!(matches!(
        status,
        HudStatus::Input {
            reason: Some(_),
            ..
        }
    ));
    wait_until(|| !bundle.join("camera.mov").exists());

    setup.shared.set_finish_outcome(None);
    setup.shared.set_latest_frame(None);
    set_camera(&mut host, &audio, 3, 9, 4, true);
    let ack = wait_ack(&setup.events, 3);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    let stop_ns = 7_000_000_123;
    finish_take(&mut host, &audio, &bundle, 4, 9, 4, stop_ns);
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(bundle.join("effects.json")).unwrap()).unwrap();
    timeline.validate().unwrap();
    let camera = timeline.camera.expect("new retry track must be baked");
    assert_eq!(
        camera.spans,
        vec![MetaSpan {
            start_ns: 5_000_000_200,
            end_ns: stop_ns,
        }]
    );
    assert!(bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn writer_failure_after_retry_repeats_notice_and_drops_layer() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-writer-repeat");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    setup.shared.simulate_writer_failure(6_000_000_000);
    wait_preview(&setup.events, 9, 4, false);
    let first = wait_notice(&setup.events, 9, 4, false, Some("camera_failed"));
    assert!(matches!(
        first,
        HudStatus::Input {
            reason: Some(_),
            ..
        }
    ));
    wait_until(|| !bundle.join("camera.mov").exists());

    setup.shared.set_finish_outcome(None);
    setup.shared.set_latest_frame(None);
    set_camera(&mut host, &audio, 3, 9, 4, true);
    let ack = wait_ack(&setup.events, 3);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    wait_until(|| bundle.join("camera.mov").exists());
    setup.shared.simulate_writer_failure(6_500_000_000);
    wait_preview(&setup.events, 9, 4, false);
    let second = wait_notice(&setup.events, 9, 4, false, Some("camera_failed"));
    assert!(matches!(
        second,
        HudStatus::Input {
            reason: Some(_),
            ..
        }
    ));
    wait_until(|| setup.shared.dropped_calls() >= 2);
    wait_until(|| !bundle.join("camera.mov").exists());
    finish_take(&mut host, &audio, &bundle, 4, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}
