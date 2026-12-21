//! Recording lifecycle tests for CaptureHost. Kept out of the parent
//! source to respect its file-size ceiling.

use std::sync::Mutex;

use super::features::{Features, recording_staging_parent};
use super::outcomes::{SharedOutcomes, lock};
use super::tests::{FakeEngine, FakeTimeline, FakeTranscriber, report, temp_dir, wait_for_last};
use super::*;

fn with_features(engine: Arc<dyn CaptureEngine>, dir: &Path, features: Features) -> CaptureHost {
    let mut host = CaptureHost::with_outcomes(
        engine,
        Some(dir.to_path_buf()),
        SharedOutcomes::default(),
        features,
    )
    .unwrap();
    if features.annotate {
        host.start_routes().unwrap();
    }
    host
}

fn feature_off(reply: ControlReply) -> bool {
    matches!(reply, ControlReply::Error { code, .. } if code == "feature-off")
}

fn recording_snapshot(clip: bool) -> CaptureSnapshot {
    CaptureSnapshot {
        generation: 1,
        recording: Some(RecordingCapture {
            bundle: PathBuf::from("/tmp/record.scrawl"),
            since: CaptureInstant::now(),
            screen: true,
            target: TargetKind::Pointer,
            worked: false,
            clip,
        }),
        finishing: Vec::new(),
        last: None,
        phone: None,
    }
}

#[test]
fn recording_toggle_stops_a_clip_but_leaves_annotate_alone() {
    assert!(matches!(
        recording_toggle_control(&CaptureSnapshot::default()),
        Some(CaptureControl::Command(CaptureCommand::Clip(
            CaptureTarget::Pointer
        )))
    ));
    assert!(matches!(
        recording_toggle_control(&recording_snapshot(true)),
        Some(CaptureControl::Scrawl(ScrawlCaptureAction::Stop))
    ));
    assert!(recording_toggle_control(&recording_snapshot(false)).is_none());
}

#[test]
#[cfg(all(target_os = "macos", hex_capture))]
fn capture_history_refreshes_active_recordings_and_replay() {
    let snapshot = || *OWN_WINDOWS.lock().unwrap();
    let active = own_windows_of(&snapshot());
    for id in [Some(0), Some(42), Some(43), None] {
        set_history_window(id);
        let expected = id.filter(|&n| n != 0);
        assert_eq!(history_window(), expected);
        assert_eq!(
            scrawl_capture::capture::history_excluded_window(),
            expected,
            "capture window selection follows Capture History"
        );
        let replay = snapshot().excluded();
        let recording = active.always_excluded.lock().unwrap();
        for n in [42, 43] {
            assert_eq!(recording.contains(&n), expected == Some(n));
            assert_eq!(replay.contains(&n), expected == Some(n));
        }
    }
}

#[test]
fn pinned_windows_replace_and_clear_always_excluded_ids() {
    use super::own_windows::set_excluded;
    let list = Mutex::new(Vec::new());
    set_excluded(&list, vec![7, 8]);
    assert_eq!(*list.lock().unwrap(), [7, 8]);
    set_excluded(&list, vec![8, 9]);
    assert_eq!(*list.lock().unwrap(), [8, 9], "closed pin 7 cleared");
    set_excluded(&list, Vec::new());
    assert!(list.lock().unwrap().is_empty());
}

#[test]
fn capture_host_needs_either_feature_and_recording_stages_apart() {
    assert!(!Features::default().any());
    assert!(
        Features {
            annotate: true,
            recording: false
        }
        .any()
    );
    assert!(
        Features {
            annotate: false,
            recording: true
        }
        .any()
    );
    assert!(
        Features {
            annotate: true,
            recording: true
        }
        .any()
    );
    let support = PathBuf::from("/tmp/hex-support");
    assert_eq!(
        recording_staging_parent(support),
        PathBuf::from("/tmp/hex-support/screen-recordings/.clip-staging")
    );
}

#[test]
fn recording_only_authorizes_clip_but_no_annotate_behavior() {
    let dir = temp_dir("recording-only");
    let audio = FakeTimeline::default();
    let engine = FakeEngine::new(Arc::new(FakeTranscriber));
    let mut host = with_features(
        engine.clone(),
        &dir,
        Features {
            annotate: false,
            recording: true,
        },
    );
    assert!(host.routes.is_none(), "recording alone starts no router");
    assert!(
        host.retention.is_none(),
        "recording alone starts no retention"
    );
    assert!(feature_off(
        host.command(CaptureCommand::Start(CaptureTarget::Pointer), &audio)
    ));
    assert!(feature_off(
        host.control(ScrawlCaptureAction::Start, &audio)
    ));
    assert!(feature_off(
        host.control(ScrawlCaptureAction::Toggle, &audio)
    ));
    assert!(feature_off(host.command(CaptureCommand::FindPhone, &audio)));
    for command in [
        CaptureCommand::Send {
            to: "ses_a".into(),
            always: false,
        },
        CaptureCommand::Undo,
        CaptureCommand::Hold(true),
        CaptureCommand::Inspect,
    ] {
        assert!(feature_off(host.command(command, &audio)));
    }
    assert!(
        host.active.is_none(),
        "authorization failures start nothing"
    );

    let started = report(host.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio));
    assert!(started.changed);
    assert_eq!(started.state, ScrawlCaptureState::Recording);
    let bundle = started.bundle.unwrap();
    let staging = dir.join(".clip-staging");
    assert_eq!(bundle.parent(), Some(staging.as_path()));
    // A clip still records with the Screenshots movie quality, and with
    // no Annotate routing, retention, or Paste Last content.
    let t0 = host.active.as_ref().unwrap().t0;
    audio.feed(160, t0 + Duration::from_millis(10));
    assert!(report(host.control(ScrawlCaptureAction::Stop, &audio)).changed);
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "done");
    assert!(
        lock(&host.outcomes)
            .last
            .as_ref()
            .is_some_and(|last| last.route.is_none()),
        "recording never routes to OpenCode"
    );
    let start = engine.starts.lock().unwrap()[0].clone();
    assert!(start.clip);
    let expected = movie_for(true, &crate::app_settings::screenshot_settings());
    assert_eq!(
        start.movie, expected,
        "recording keeps its own full-quality movie settings"
    );
    host.shutdown(&audio);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn annotate_only_rejects_clip_and_both_off_rejects_every_start() {
    let dir = temp_dir("annotate-only");
    let audio = FakeTimeline::default();
    let mut annotate = with_features(
        FakeEngine::new(Arc::new(FakeTranscriber)),
        &dir,
        Features {
            annotate: true,
            recording: false,
        },
    );
    assert!(feature_off(
        annotate.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio)
    ));
    assert!(annotate.active.is_none());
    let started = report(annotate.control(ScrawlCaptureAction::Start, &audio));
    assert!(started.changed);
    let bundle = started.bundle.unwrap();
    assert!(report(annotate.control(ScrawlCaptureAction::Stop, &audio)).changed);
    assert_eq!(
        wait_for_last(&mut annotate, &audio, &bundle, true).stage,
        "done"
    );
    annotate.shutdown(&audio);
    fs::remove_dir_all(&dir).ok();

    let dir = temp_dir("both-off");
    let mut off = with_features(
        FakeEngine::new(Arc::new(FakeTranscriber)),
        &dir,
        Features::default(),
    );
    for command in [
        CaptureCommand::Start(CaptureTarget::Pointer),
        CaptureCommand::StartShift(CaptureTarget::Pointer),
        CaptureCommand::Clip(CaptureTarget::Pointer),
    ] {
        assert!(feature_off(off.command(command, &audio)));
    }
    assert!(feature_off(off.control(ScrawlCaptureAction::Start, &audio)));
    assert!(feature_off(
        off.control(ScrawlCaptureAction::Replay, &audio)
    ));
    assert!(!matches!(
        off.control(ScrawlCaptureAction::Stop, &audio),
        ControlReply::Error { .. }
    ));
    assert!(!matches!(
        off.control(ScrawlCaptureAction::Cancel, &audio),
        ControlReply::Error { .. }
    ));
    assert!(off.active.is_none());
    off.shutdown(&audio);
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn toggle_stops_an_active_clip_without_starting_a_second_recorder() {
    let dir = temp_dir("toggle-clip");
    let audio = FakeTimeline::default();
    let engine = FakeEngine::new(Arc::new(FakeTranscriber));
    let mut host = with_features(
        engine.clone(),
        &dir,
        Features {
            annotate: true,
            recording: true,
        },
    );
    let bundle = report(host.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio))
        .bundle
        .unwrap();
    assert!(host.active.is_some());
    // The Annotate shortcut's target switcher must not start Annotate
    // while a clip records.
    let second = host.command(CaptureCommand::Start(CaptureTarget::Pointer), &audio);
    assert!(!report(second).changed);
    let stopped = report(host.control(ScrawlCaptureAction::Toggle, &audio));
    assert!(stopped.changed);
    assert_eq!(stopped.state, ScrawlCaptureState::Idle);
    assert!(host.active.is_none());
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "done");
    assert_eq!(engine.starts.lock().unwrap().len(), 1, "no second recorder");
    host.shutdown(&audio);
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn turning_off_annotate_keeps_a_clip_and_stops_its_services() {
    let dir = temp_dir("clip-annotate-off");
    let audio = FakeTimeline::default();
    let engine = FakeEngine::new(Arc::new(FakeTranscriber));
    let mut host = with_features(
        engine.clone(),
        &dir,
        Features {
            annotate: true,
            recording: true,
        },
    );
    assert!(host.routes.is_some());
    let bundle = report(host.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio))
        .bundle
        .unwrap();
    host.set_features(
        Features {
            annotate: false,
            recording: true,
        },
        &audio,
    );
    host.sync_annotate_services().unwrap();
    assert!(host.active.is_some(), "the clip keeps recording");
    assert!(host.routes.is_none(), "Annotate routing stops");
    assert!(host.retention.is_none(), "Annotate retention stays off");
    audio.feed(
        160,
        host.active.as_ref().unwrap().t0 + Duration::from_millis(10),
    );
    assert!(report(host.control(ScrawlCaptureAction::Stop, &audio)).changed);
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "done");
    assert!(
        lock(&host.outcomes)
            .last
            .as_ref()
            .is_some_and(|last| last.route.is_none()),
        "a clip written after Annotate turns off stays unrouted"
    );
    host.shutdown(&audio);
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn recording_only_clips_cancel_and_shut_down_cleanly() {
    let dir = temp_dir("clip-cancel");
    let audio = FakeTimeline::default();
    let engine = FakeEngine::new(Arc::new(FakeTranscriber));
    let mut host = with_features(
        engine.clone(),
        &dir,
        Features {
            annotate: false,
            recording: true,
        },
    );
    let first = report(host.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio))
        .bundle
        .unwrap();
    assert!(first.exists());
    assert!(report(host.control(ScrawlCaptureAction::Cancel, &audio)).changed);
    let cancelled = wait_for_last(&mut host, &audio, &first, true);
    assert_eq!(cancelled.stage, "cancelled");
    assert!(!first.exists());
    let second = report(host.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio))
        .bundle
        .unwrap();
    assert!(second.exists());
    host.shutdown(&audio);
    assert!(!second.exists());
    assert_eq!(engine.starts.lock().unwrap().len(), 2);
    assert!(
        lock(&host.outcomes)
            .last
            .as_ref()
            .is_some_and(|last| last.bundle == second
                && last.stage == scrawl_capture::capture::Stage::Cancelled),
        "shutdown cancels the clip and settles it"
    );
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn turning_off_the_recording_feature_cancels_only_a_clip() {
    let dir = temp_dir("feature-toggle");
    let audio = FakeTimeline::default();
    let mut host = with_features(
        FakeEngine::new(Arc::new(FakeTranscriber)),
        &dir,
        Features {
            annotate: true,
            recording: true,
        },
    );
    let bundle = report(host.command(CaptureCommand::Clip(CaptureTarget::Pointer), &audio))
        .bundle
        .unwrap();
    host.set_features(
        Features {
            annotate: true,
            recording: false,
        },
        &audio,
    );
    assert!(host.active.is_none(), "the clip was cancelled");
    let last = wait_for_last(&mut host, &audio, &bundle, true);
    assert_eq!(last.stage, "cancelled");
    assert!(!bundle.exists());
    // Stop after the feature turned off is still a safe no-op, never an
    // error or a fresh recording.
    assert!(!matches!(
        host.control(ScrawlCaptureAction::Stop, &audio),
        ControlReply::Error { .. }
    ));
    assert!(host.active.is_none());
    host.shutdown(&audio);
    fs::remove_dir_all(&dir).ok();
}
