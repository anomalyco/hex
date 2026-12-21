#![allow(clippy::unwrap_used)]

use super::super::{finish_recording_effects, hud_finish_with_camera};
use super::*;

#[test]
fn camera_metadata_clips_spans_to_exact_stop_and_rejects_stray_paths() {
    let dir = temp_dir("hud-camera-clip");
    std::fs::create_dir_all(&dir).unwrap();
    let camera_path = dir.join("camera.mov");
    write_camera_file(&camera_path);
    let first = 5_000_000_200;
    let stop = 7_000_000_123;
    let track = WorkerCameraTrack {
        path: Some(camera_path.clone()),
        first_host_ns: Some(first),
        active_spans: vec![
            CameraSpan {
                start_ns: first,
                end_ns: 5_500_000_000,
            },
            CameraSpan {
                start_ns: 6_000_000_000,
                end_ns: 9_000_000_000,
            },
        ],
        frame_count: 2,
        width: Some(640),
        height: Some(480),
        dropped_frames: 0,
    };
    let metadata = camera::ready_stop(dir.clone(), stop, Ok(Some(track)))
        .finish_track()
        .unwrap()
        .expect("valid camera metadata");
    assert_eq!(metadata.start_ns, first);
    assert_eq!(
        metadata.spans,
        vec![
            MetaSpan {
                start_ns: first,
                end_ns: 5_500_000_000,
            },
            MetaSpan {
                start_ns: 6_000_000_000,
                end_ns: stop,
            },
        ]
    );
    #[cfg(unix)]
    assert_eq!(file_mode(&camera_path), 0o600);

    let empty = temp_dir("hud-camera-empty-clip");
    std::fs::create_dir_all(&empty).unwrap();
    let empty_camera = empty.join("camera.mov");
    write_camera_file(&empty_camera);
    let after_stop = WorkerCameraTrack {
        path: Some(empty_camera.clone()),
        first_host_ns: Some(8_000_000_000),
        active_spans: vec![CameraSpan {
            start_ns: 8_000_000_000,
            end_ns: 9_000_000_000,
        }],
        frame_count: 1,
        width: Some(640),
        height: Some(480),
        dropped_frames: 0,
    };
    assert!(
        camera::ready_stop(empty.clone(), stop, Ok(Some(after_stop)))
            .finish_track()
            .unwrap()
            .is_none()
    );
    assert!(
        !empty_camera.exists(),
        "unused camera movie is not retained"
    );

    let wrong = temp_dir("hud-camera-wrong-path");
    std::fs::create_dir_all(&wrong).unwrap();
    let expected = wrong.join("camera.mov");
    let other = wrong.join("other.mov");
    write_camera_file(&expected);
    write_camera_file(&other);
    let stray = WorkerCameraTrack {
        path: Some(other.clone()),
        first_host_ns: Some(first),
        active_spans: vec![CameraSpan {
            start_ns: first,
            end_ns: stop,
        }],
        frame_count: 1,
        width: Some(640),
        height: Some(480),
        dropped_frames: 0,
    };
    assert!(
        camera::ready_stop(wrong.clone(), stop, Ok(Some(stray)))
            .finish_track()
            .is_err()
    );
    assert!(!expected.exists(), "unexpected camera source is not kept");
    assert!(other.exists(), "paths outside the bundle are never deleted");

    let malformed = temp_dir("hud-camera-malformed");
    std::fs::create_dir_all(&malformed).unwrap();
    let malformed_camera = malformed.join("camera.mov");
    write_camera_file(&malformed_camera);
    let invalid_spans = WorkerCameraTrack {
        path: Some(malformed_camera.clone()),
        first_host_ns: Some(first),
        active_spans: vec![
            CameraSpan {
                start_ns: first,
                end_ns: 6_000_000_000,
            },
            CameraSpan {
                start_ns: 5_500_000_000,
                end_ns: 6_500_000_000,
            },
        ],
        frame_count: 1,
        width: Some(640),
        height: Some(480),
        dropped_frames: 0,
    };
    assert!(
        camera::ready_stop(malformed.clone(), stop, Ok(Some(invalid_spans)))
            .finish_track()
            .is_err()
    );
    assert!(!malformed_camera.exists());

    let writer_failed = temp_dir("hud-camera-writer-failed");
    std::fs::create_dir_all(&writer_failed).unwrap();
    let partial = writer_failed.join("camera.mov");
    write_camera_file(&partial);
    assert!(
        camera::ready_writer_failed_stop(writer_failed.clone(), stop)
            .finish_track()
            .unwrap()
            .is_none()
    );
    assert!(!partial.exists());

    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&empty).ok();
    std::fs::remove_dir_all(&wrong).ok();
    std::fs::remove_dir_all(&malformed).ok();
    std::fs::remove_dir_all(&writer_failed).ok();
}

#[test]
fn camera_only_finish_writes_shape_and_merges_with_effects() {
    let dir = temp_dir("hud-camera-only");
    write_manifest(&dir);
    let camera_path = dir.join("camera.mov");
    write_camera_file(&camera_path);
    let first = 5_000_000_200;
    let stop = 7_000_000_123;
    let track = WorkerCameraTrack {
        path: Some(camera_path.clone()),
        first_host_ns: Some(first),
        active_spans: vec![CameraSpan {
            start_ns: first,
            end_ns: 9_000_000_000,
        }],
        frame_count: 1,
        width: Some(640),
        height: Some(480),
        dropped_frames: 0,
    };
    let spec = start_spec(CAMERA_DEFAULT, true, HudCameraFrame::Portrait);
    let finish = hud_finish_with_camera(
        None,
        spec.clone(),
        Some(camera::ready_stop(dir.clone(), stop, Ok(Some(track)))),
    )
    .unwrap();
    finish_recording_effects(&dir, finish).unwrap();
    let effects_path = dir.join("effects.json");
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(&effects_path).unwrap()).unwrap();
    timeline.validate().unwrap();
    assert_eq!(timeline.clean_start_ns, 5_000_000_100);
    assert_eq!(timeline.spec.camera_frame, CameraFrame::Portrait);
    assert!(timeline.effects.clicks.is_empty());
    assert!(timeline.effects.keys.is_empty());
    assert!(timeline.effects.strokes.is_empty());
    let camera = timeline.camera.expect("camera metadata");
    assert_eq!(camera.start_ns, first);
    assert_eq!(
        camera.spans,
        vec![MetaSpan {
            start_ns: first,
            end_ns: stop,
        }]
    );
    #[cfg(unix)]
    {
        assert_eq!(file_mode(&effects_path), 0o600);
        assert_eq!(file_mode(&camera_path), 0o600);
    }

    let merged = temp_dir("hud-camera-merged");
    write_manifest(&merged);
    let merged_camera = merged.join("camera.mov");
    write_camera_file(&merged_camera);
    let track = WorkerCameraTrack {
        path: Some(merged_camera.clone()),
        first_host_ns: Some(first),
        active_spans: vec![CameraSpan {
            start_ns: first,
            end_ns: 9_000_000_000,
        }],
        frame_count: 1,
        width: Some(640),
        height: Some(480),
        dropped_frames: 0,
    };
    let finish = hud_finish_with_camera(
        Some(effects_data(true)),
        spec.clone(),
        Some(camera::ready_stop(merged.clone(), stop, Ok(Some(track)))),
    )
    .unwrap();
    finish_recording_effects(&merged, finish).unwrap();
    let timeline: Timeline =
        serde_json::from_slice(&std::fs::read(merged.join("effects.json")).unwrap()).unwrap();
    timeline.validate().unwrap();
    assert_eq!(timeline.effects.clicks.len(), 1);
    assert!(timeline.camera.is_some());

    let never = temp_dir("hud-camera-never");
    write_manifest(&never);
    let finish = hud_finish_with_camera(
        None,
        spec,
        Some(camera::ready_stop(never.clone(), stop, Ok(None))),
    )
    .unwrap();
    finish_recording_effects(&never, finish).unwrap();
    assert!(!never.join("effects.json").exists());
    assert!(!never.join("camera.mov").exists());

    std::fs::remove_dir_all(&dir).ok();
    std::fs::remove_dir_all(&merged).ok();
    std::fs::remove_dir_all(&never).ok();
}
