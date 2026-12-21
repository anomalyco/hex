use super::*;

fn custom_camera() -> ScreenshotSettings {
    ScreenshotSettings {
        record_camera: "camera-1".into(),
        record_camera_frame: RECORD_CAMERA_FRAME_PORTRAIT.into(),
        ..ScreenshotSettings::default()
    }
}

#[test]
fn camera_defaults_are_selection_only_and_match_in_stable() {
    for settings in [
        ScreenshotSettings::default(),
        ScreenshotSettings::stable_defaults(),
    ] {
        assert_eq!(settings.record_camera, RECORD_CAMERA_DEFAULT);
        assert_eq!(settings.record_camera_frame, RECORD_CAMERA_FRAME_CIRCLE);
    }
    assert_eq!(RECORD_CAMERA_DEFAULT, "default");
    assert_eq!(RECORD_CAMERA_FRAME_CIRCLE, "circle");
    assert_eq!(
        RECORD_CAMERA_FRAME_CHOICES.to_vec(),
        vec!["circle", "square", "portrait"]
    );
}

#[test]
fn camera_settings_load_backward_compatibly_and_round_trip() {
    // Older files have none of these keys, so recordings take the default
    // camera and the circular overlay.
    let legacy: ScreenshotSettings = serde_json::from_str(r#"{"quality":"low"}"#).unwrap();
    assert_eq!(legacy.quality, RecordingQuality::Low);
    assert_eq!(legacy.record_camera, RECORD_CAMERA_DEFAULT);
    assert_eq!(legacy.record_camera_frame, RECORD_CAMERA_FRAME_CIRCLE);

    let missing: ScreenshotSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(missing.record_camera, RECORD_CAMERA_DEFAULT);
    assert_eq!(missing.record_camera_frame, RECORD_CAMERA_FRAME_CIRCLE);

    let stale: ScreenshotSettings =
        serde_json::from_str(r#"{"record_camera":"none","record_camera_frame":"oval"}"#).unwrap();
    assert_eq!(stale.record_camera, RECORD_CAMERA_DEFAULT);
    assert_eq!(stale.record_camera_frame, RECORD_CAMERA_FRAME_CIRCLE);

    let custom = custom_camera();
    let json = serde_json::to_value(&custom).unwrap();
    assert_eq!(json["record_camera"], "camera-1");
    assert_eq!(json["record_camera_frame"], "portrait");
    assert_eq!(
        serde_json::from_value::<ScreenshotSettings>(json).unwrap(),
        custom
    );
}

#[test]
fn camera_settings_never_serialize_on_off_state() {
    let json = serde_json::to_value(ScreenshotSettings::default()).unwrap();
    assert_eq!(json["record_camera"], "default");
    assert_eq!(json["record_camera_frame"], "circle");
    for field in [
        "record_camera_enabled",
        "record_camera_on",
        "camera_enabled",
        "camera_on",
    ] {
        assert!(json.get(field).is_none(), "{field}");
    }
}

#[test]
fn record_camera_accepts_default_or_bounded_stable_id() {
    assert_eq!(
        canonical_record_camera("default").as_deref(),
        Some("default")
    );
    assert_eq!(
        canonical_record_camera(" DEFAULT ").as_deref(),
        Some("default")
    );
    assert_eq!(
        canonical_record_camera(" camera-1 ").as_deref(),
        Some("camera-1")
    );
    let longest = "c".repeat(MAX_RECORD_CAMERA_ID_LEN);
    assert_eq!(
        canonical_record_camera(&longest).as_deref(),
        Some(longest.as_str())
    );

    for invalid in [
        "",
        "   ",
        "none",
        "NONE",
        "on",
        "off",
        "true",
        "false",
        "camera\n1",
        "camera\t1",
        "camera\u{7}1",
    ] {
        assert!(canonical_record_camera(invalid).is_none(), "{invalid:?}");
    }
    let too_long = "c".repeat(MAX_RECORD_CAMERA_ID_LEN + 1);
    assert!(canonical_record_camera(&too_long).is_none());

    assert_eq!(normalize_record_camera(" camera-1 "), "camera-1");
    assert_eq!(normalize_record_camera("none"), RECORD_CAMERA_DEFAULT);
    assert_eq!(normalize_record_camera(&too_long), RECORD_CAMERA_DEFAULT);
}

#[test]
fn record_camera_frame_normalizes_only_offered_shapes() {
    for &frame in RECORD_CAMERA_FRAME_CHOICES {
        assert_eq!(canonical_record_camera_frame(frame), Some(frame));
        assert_eq!(normalize_record_camera_frame(&frame.to_uppercase()), frame);
    }
    assert_eq!(
        canonical_record_camera_frame(" PORTRAIT "),
        Some(RECORD_CAMERA_FRAME_PORTRAIT)
    );
    for bad in ["", "round", "none", "circle square"] {
        assert!(canonical_record_camera_frame(bad).is_none(), "{bad:?}");
        assert_eq!(
            normalize_record_camera_frame(bad),
            RECORD_CAMERA_FRAME_CIRCLE
        );
    }
}

#[test]
fn effective_settings_keep_camera_choices_in_stable_and_normalize_them() {
    let saved = custom_camera();
    for dev_build in [false, true] {
        let effective = effective_screenshot_settings(saved.clone(), dev_build);
        if cfg!(target_os = "macos") {
            assert_eq!(effective.record_camera, "camera-1");
            assert_eq!(effective.record_camera_frame, RECORD_CAMERA_FRAME_PORTRAIT);
        } else {
            assert_eq!(effective.record_camera, RECORD_CAMERA_DEFAULT);
            assert_eq!(effective.record_camera_frame, RECORD_CAMERA_FRAME_CIRCLE);
        }
    }

    let stale = ScreenshotSettings {
        record_camera: "none".into(),
        record_camera_frame: "oval".into(),
        ..ScreenshotSettings::default()
    };
    let effective = effective_screenshot_settings(stale, true);
    assert_eq!(effective.record_camera, RECORD_CAMERA_DEFAULT);
    assert_eq!(effective.record_camera_frame, RECORD_CAMERA_FRAME_CIRCLE);

    let still = saved.for_still();
    assert_eq!(still.record_camera, "camera-1");
    assert_eq!(still.record_camera_frame, RECORD_CAMERA_FRAME_PORTRAIT);
}
