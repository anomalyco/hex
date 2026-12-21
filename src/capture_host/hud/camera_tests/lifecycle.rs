#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn camera_toggle_is_async_defaults_none_and_finishes_camera_only() {
    let setup = fake_setup();
    let shared = Arc::clone(&setup.shared);
    let dir = temp_dir("hud-camera-live");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_NONE, false, HudCameraFrame::Square),
        9,
        4,
    );
    assert!(shared.begin_paths().is_empty());
    assert!(shared.enable_requests().is_empty());
    assert!(!bundle.join("camera.mov").exists());

    shared.block_enable();
    let called = Instant::now();
    set_camera(&mut host, &audio, 2, 9, 4, true);
    assert!(
        called.elapsed() < Duration::from_millis(500),
        "listener camera toggle must not wait for permission"
    );
    shared.wait_until_waiting();
    assert_eq!(shared.enable_requests(), vec![CAMERA_DEFAULT.to_owned()]);
    assert_eq!(shared.begin_paths(), vec![bundle.join("camera.mov")]);
    assert!(host.active.is_some());

    shared.release_enable();
    let ack = wait_ack(&setup.events, 2);
    assert_eq!(ack.session_id, 9);
    assert_eq!(ack.generation, 4);
    assert_eq!(
        ack.result,
        Ok(HudAckBody::Input {
            channel: HudInputChannel::Camera,
            on: true,
            fallback: None,
        })
    );
    let frame = CameraPreviewFrame::new(12_345, 2, 2, vec![1, 2, 3]).unwrap();
    shared.set_latest_frame(Some(frame.clone()));
    let preview = wait_preview(&setup.events, 9, 4, true).expect("preview frame");
    assert_eq!(preview.host_ns, 12_345);
    assert_eq!(preview.jpeg(), frame.jpeg());

    set_camera(&mut host, &audio, 3, 9, 4, false);
    wait_preview(&setup.events, 9, 4, false);
    let ack = wait_ack(&setup.events, 3);
    assert_eq!(shared.disable_calls.load(Ordering::Acquire), 1);
    assert_eq!(
        ack.result,
        Ok(HudAckBody::Input {
            channel: HudInputChannel::Camera,
            on: false,
            fallback: None,
        })
    );
    assert!(host.active.is_some());

    set_camera(&mut host, &audio, 4, 9, 4, true);
    let ack = wait_ack(&setup.events, 4);
    assert!(matches!(ack.result, Ok(HudAckBody::Input { on: true, .. })));
    let stop_ns = 7_000_000_123;
    finish_take(&mut host, &audio, &bundle, 5, 9, 4, stop_ns);
    let effects_path = bundle.join("effects.json");
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(&effects_path).unwrap()).unwrap();
    timeline.validate().unwrap();
    assert_eq!(timeline.spec.camera_frame, CameraFrame::Square);
    assert!(timeline.effects.clicks.is_empty());
    let camera = timeline.camera.expect("camera-only timeline");
    assert_eq!(camera.start_ns, 5_000_000_200);
    assert_eq!(
        camera.spans,
        vec![MetaSpan {
            start_ns: 5_000_000_200,
            end_ns: stop_ns,
        }]
    );
    #[cfg(unix)]
    {
        assert_eq!(file_mode(&effects_path), 0o600);
        assert_eq!(file_mode(&bundle.join("camera.mov")), 0o600);
    }
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn initial_camera_denial_notifies_without_failing_recording() {
    let setup = fake_setup();
    setup
        .shared
        .set_enable_outcome(CameraErrorCode::PermissionDenied);
    let dir = temp_dir("hud-camera-initial-denied");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, true, HudCameraFrame::Circle),
        9,
        4,
    );
    let status = wait_notice(&setup.events, 9, 4, false, Some("camera_access_denied"));
    let HudStatus::Input {
        reason: Some(error),
        ..
    } = status
    else {
        unreachable!()
    };
    assert_eq!(
        error,
        HudError::new("camera_access_denied", "Camera access denied")
    );
    assert_eq!(
        setup.shared.enable_requests(),
        vec![CAMERA_DEFAULT.to_owned()]
    );
    assert!(host.active.is_some());
    assert!(!bundle.join("camera.mov").exists());
    finish_take(&mut host, &audio, &bundle, 2, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn live_camera_denial_acks_and_notifies_without_stopping_recording() {
    let setup = fake_setup();
    setup
        .shared
        .set_enable_outcome(CameraErrorCode::PermissionDenied);
    let dir = temp_dir("hud-camera-live-denied");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_NONE, false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert_eq!(
        ack.result,
        Err(HudError::new(
            "camera_access_denied",
            "Camera access denied"
        ))
    );
    let status = wait_notice(&setup.events, 9, 4, false, Some("camera_access_denied"));
    assert!(matches!(
        status,
        HudStatus::Input {
            reason: Some(_),
            ..
        }
    ));
    assert_eq!(
        setup.shared.enable_requests(),
        vec![CAMERA_DEFAULT.to_owned()]
    );
    assert!(host.active.is_some());
    assert!(!bundle.join("camera.mov").exists());
    finish_take(&mut host, &audio, &bundle, 3, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn stable_camera_device_never_falls_back_to_default() {
    let setup = fake_setup();
    setup
        .shared
        .set_enable_outcome(CameraErrorCode::DeviceUnavailable);
    let dir = temp_dir("hud-camera-no-fallback");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec("CAM-123", false, HudCameraFrame::Circle),
        9,
        4,
    );
    set_camera(&mut host, &audio, 2, 9, 4, true);
    let ack = wait_ack(&setup.events, 2);
    assert_eq!(
        ack.result,
        Err(HudError::new(
            "camera_unavailable",
            "The camera is not available"
        ))
    );
    assert_eq!(setup.shared.enable_requests(), vec!["CAM-123".to_owned()]);
    assert!(host.active.is_some());
    assert!(!bundle.join("camera.mov").exists());
    finish_take(&mut host, &audio, &bundle, 3, 9, 4, 7_000_000_123);
    assert!(!bundle.join("effects.json").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn camera_disconnect_clears_preview_notifies_and_keeps_recording() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-disconnect");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec("CAM-123", true, HudCameraFrame::Circle),
        9,
        4,
    );
    wait_until(|| !setup.shared.enable_requests().is_empty());
    wait_until(|| bundle.join("camera.mov").exists());
    let frame = CameraPreviewFrame::new(20_000, 2, 2, vec![4, 5, 6]).unwrap();
    setup.shared.set_latest_frame(Some(frame));
    wait_preview(&setup.events, 9, 4, true).expect("preview before disconnect");
    setup.shared.push_state(CameraStateEvent {
        on: false,
        reason: CameraStateReason::Disconnected,
        device_id: Some("CAM-123".into()),
        device_name: None,
        host_ns: Some(6_000_000_000),
        span_end_ns: Some(6_000_000_000),
        code: None,
    });
    wait_preview(&setup.events, 9, 4, false);
    let status = wait_notice(&setup.events, 9, 4, false, Some("camera_disconnected"));
    let HudStatus::Input {
        reason: Some(error),
        ..
    } = status
    else {
        unreachable!()
    };
    assert_eq!(
        error,
        HudError::new("camera_disconnected", "The camera disconnected")
    );
    assert_eq!(setup.shared.enable_requests(), vec!["CAM-123".to_owned()]);
    assert!(host.active.is_some());
    finish_take(&mut host, &audio, &bundle, 2, 9, 4, 7_000_000_123);
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(bundle.join("effects.json")).unwrap()).unwrap();
    timeline.validate().unwrap();
    assert!(timeline.camera.is_some());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn discard_during_pending_permission_aborts_helper_and_removes_bundle() {
    let setup = fake_setup();
    setup.shared.block_enable();
    let dir = temp_dir("hud-camera-pending-discard");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, true, HudCameraFrame::Circle),
        9,
        4,
    );
    setup.shared.wait_until_waiting();
    let called = Instant::now();
    discard_take(&mut host, &audio, 2, 9, 4, 7_000_000_123);
    assert!(
        called.elapsed() < Duration::from_millis(500),
        "discard must not wait on a pending permission prompt"
    );
    wait_until(|| setup.shared.is_aborted());
    wait_until(|| !bundle.exists());
    assert!(!bundle.join("camera.mov").exists());
    assert!(host.hud.active.is_none());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn finish_during_pending_permission_aborts_worker_and_delivers_clean() {
    let setup = fake_setup();
    setup.shared.block_enable();
    let dir = temp_dir("hud-camera-pending-finish");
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
    host.hud_command(
        HudCommand::new(3, 9, 4, HudCommandBody::Finish),
        CaptureInstant::from_nanos(7_000_000_123),
        &audio,
    )
    .unwrap();
    assert!(
        called.elapsed() < Duration::from_millis(500),
        "finish must not wait on a pending permission prompt"
    );
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "done");
    wait_until(|| setup.shared.is_aborted());
    let ack = wait_ack(&setup.events, 2);
    assert_eq!(
        ack.result,
        Err(HudError::new("camera_failed", "Camera unavailable"))
    );
    assert!(!bundle.join("effects.json").exists());
    assert!(!bundle.join("camera.mov").exists());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn discard_while_camera_active_clears_preview_and_removes_camera_source() {
    let setup = fake_setup();
    let dir = temp_dir("hud-camera-discard");
    let audio = FakeTimeline::default();
    let mut host = CaptureHost::with(Arc::new(ManifestEngine), Some(dir.clone())).unwrap();
    let bundle = start_take(
        &mut host,
        &audio,
        start_spec(CAMERA_DEFAULT, true, HudCameraFrame::Circle),
        9,
        4,
    );
    wait_until(|| bundle.join("camera.mov").exists());
    let frame = CameraPreviewFrame::new(30_000, 2, 2, vec![7, 8, 9]).unwrap();
    setup.shared.set_latest_frame(Some(frame));
    wait_preview(&setup.events, 9, 4, true).expect("preview before discard");
    discard_take(&mut host, &audio, 2, 9, 4, 7_000_000_123);
    wait_until(|| !bundle.exists());
    wait_preview(&setup.events, 9, 4, false);
    assert!(setup.shared.cancel_calls() > 0);
    assert!(host.hud.active.is_none());
    host.shutdown(&audio);
    std::fs::remove_dir_all(&dir).ok();
}
