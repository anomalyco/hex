use super::*;

fn light_theme() -> Theme {
    Theme {
        base: Rgb::new(255, 255, 255),
        ink: Rgb::new(22, 22, 22),
        danger: Rgb::new(184, 45, 53),
        layer: Rgb::new(242, 242, 242),
    }
}

fn base_timeline() -> Timeline {
    Timeline {
        version: TIMELINE_VERSION,
        clean_start_ns: 10_000_000_000,
        spec: TimelineSpec {
            width: 320,
            height: 200,
            scale: 1.0,
            fps: 10,
            codec: Codec::H264,
            quality: 0.7,
            camera_frame: CameraFrame::Circle,
            camera_top_pt: DEFAULT_CAMERA_TOP_PT,
        },
        theme: light_theme(),
        camera: Some(CameraTrack {
            start_ns: 10_340_000_000,
            spans: vec![
                CameraSpan {
                    start_ns: 10_340_000_000,
                    end_ns: 10_550_000_000,
                },
                CameraSpan {
                    start_ns: 10_650_000_000,
                    end_ns: 10_800_000_000,
                },
            ],
        }),
        effects: Effects {
            clicks: vec![ClickEvent {
                x: 80.0,
                y: 60.0,
                host_ns: 10_240_000_000,
            }],
            keys: vec![KeyEvent {
                shortcut: Shortcut::chord(ShortcutKey::K, true, false, false, false),
                host_ns: 10_190_000_000,
            }],
            strokes: vec![StrokeEvent {
                points: vec![[200.0, 140.0], [280.0, 140.0]],
                host_ns: 10_090_000_000,
                ttl_ms: 60_000,
            }],
        },
    }
}

#[test]
fn visibility_bits_match_the_frozen_helper_mask() {
    for bits in 0..16u8 {
        let mask = Visibility::from_bits(bits);
        assert_eq!(mask.bits(), bits);
        assert_eq!(mask.camera, bits & 1 != 0);
        assert_eq!(mask.drawing, bits & 2 != 0);
        assert_eq!(mask.clicks, bits & 4 != 0);
        assert_eq!(mask.shortcuts, bits & 8 != 0);
        assert_eq!(mask.is_clean(), bits == 0);
        assert_eq!(mask == Visibility::CLEAN, bits == 0);
        assert_eq!(mask == Visibility::ALL, bits == 15);
    }
    assert!(Visibility::new(true, false, true, false).bits() == 5);
    assert!(Visibility::default().is_clean());
}

#[test]
fn timeline_round_trips_as_self_contained_path_free_json() {
    let timeline = base_timeline();
    timeline.validate().unwrap();
    let text = serde_json::to_string(&timeline).unwrap();
    assert!(text.contains("\"version\":1"));
    assert!(text.contains("\"camera_frame\":\"circle\""));
    assert!(text.contains("\"kind\":\"chord\""));
    assert!(text.contains("\"key\":\"k\""));
    assert!(text.contains("\"command\":true"));
    assert!(text.contains("\"spans\""));
    assert!(text.contains("\"clean_start_ns\":10000000000"));
    assert!(!text.contains('/'), "timeline must not carry paths: {text}");
    assert!(!text.contains("path"));
    let decoded: Timeline = serde_json::from_str(&text).unwrap();
    assert_eq!(decoded, timeline);
}

#[test]
fn omitted_optional_fields_use_documented_defaults() {
    let json = r#"{
        "version": 1,
        "clean_start_ns": 10000000000,
        "spec": {
            "width": 320, "height": 200, "scale": 1.0, "fps": 10,
            "codec": "h264", "quality": 0.7, "camera_frame": "portrait"
        },
        "theme": {
            "base": {"r":255,"g":255,"b":255},
            "ink": {"r":22,"g":22,"b":22},
            "danger": {"r":184,"g":45,"b":53},
            "layer": {"r":242,"g":242,"b":242}
        },
        "effects": {}
    }"#;
    let timeline: Timeline = serde_json::from_str(json).unwrap();
    assert_eq!(timeline.spec.camera_top_pt, DEFAULT_CAMERA_TOP_PT);
    assert_eq!(timeline.camera, None);
    assert!(timeline.effects.clicks.is_empty());
    assert!(timeline.effects.keys.is_empty());
    assert!(timeline.effects.strokes.is_empty());
    timeline.validate().unwrap();
}

#[test]
fn unknown_fields_paths_and_arbitrary_key_text_are_rejected() {
    let mut value = serde_json::to_value(base_timeline()).unwrap();
    value
        .as_object_mut()
        .unwrap()
        .insert("path".into(), serde_json::Value::String("clean.mp4".into()));
    assert!(serde_json::from_value::<Timeline>(value).is_err());

    let mut value = serde_json::to_value(base_timeline()).unwrap();
    let key = &mut value["effects"]["keys"][0]["shortcut"];
    key.as_object_mut()
        .unwrap()
        .insert("label".into(), serde_json::Value::String("secret".into()));
    assert!(serde_json::from_value::<Timeline>(value).is_err());

    let mut value = serde_json::to_value(base_timeline()).unwrap();
    value["effects"]["keys"][0]["shortcut"]["key"] = serde_json::Value::String("space".into());
    assert!(serde_json::from_value::<Timeline>(value).is_err());

    let mut value = serde_json::to_value(base_timeline()).unwrap();
    value["effects"]["keys"][0]["shortcut"]["key"] = serde_json::Value::String("secret".into());
    assert!(serde_json::from_value::<Timeline>(value).is_err());

    let mut value = serde_json::to_value(base_timeline()).unwrap();
    value["effects"]["clicks"][0]
        .as_object_mut()
        .unwrap()
        .insert("text".into(), serde_json::Value::String("typed".into()));
    assert!(serde_json::from_value::<Timeline>(value).is_err());
}

#[test]
fn shortcut_validation_fails_closed() {
    for shortcut in [
        Shortcut::chord(ShortcutKey::K, false, false, false, false),
        Shortcut::chord(ShortcutKey::K, false, false, true, false),
        Shortcut::chord(ShortcutKey::K, false, false, false, true),
        Shortcut::chord(ShortcutKey::Escape, true, false, false, false),
        Shortcut::special(ShortcutKey::K),
        Shortcut {
            command: true,
            ..Shortcut::special(ShortcutKey::K)
        },
    ] {
        assert!(shortcut.validate().is_err(), "{shortcut:?}");
    }
    for shortcut in [
        Shortcut::special_with_modifiers(ShortcutKey::Left, false, false, true, false),
        Shortcut::special_with_modifiers(ShortcutKey::Tab, true, false, false, false),
        Shortcut::special_with_modifiers(ShortcutKey::F1, false, false, false, true),
        Shortcut::chord(ShortcutKey::K, true, false, false, false),
        Shortcut::chord(ShortcutKey::C, false, true, false, false),
        Shortcut::chord(ShortcutKey::Z, true, false, true, false),
        Shortcut::chord(ShortcutKey::Digit0, true, false, false, false),
        Shortcut::chord(ShortcutKey::BracketLeft, true, false, false, true),
        Shortcut::special(ShortcutKey::Escape),
        Shortcut::special(ShortcutKey::Tab),
        Shortcut::special(ShortcutKey::Return),
        Shortcut::special(ShortcutKey::KeypadEnter),
        Shortcut::special(ShortcutKey::Delete),
        Shortcut::special(ShortcutKey::ForwardDelete),
        Shortcut::special(ShortcutKey::Up),
        Shortcut::special(ShortcutKey::Down),
        Shortcut::special(ShortcutKey::Left),
        Shortcut::special(ShortcutKey::Right),
        Shortcut::special(ShortcutKey::Home),
        Shortcut::special(ShortcutKey::End),
        Shortcut::special(ShortcutKey::PageUp),
        Shortcut::special(ShortcutKey::PageDown),
        Shortcut::special(ShortcutKey::F12),
    ] {
        shortcut
            .validate()
            .unwrap_or_else(|error| panic!("{shortcut:?}: {error}"));
    }
}

#[test]
fn shortcut_labels_match_the_frozen_display_policy() {
    let cases = [
        (
            Shortcut::chord(ShortcutKey::K, true, false, false, false),
            "⌘K",
        ),
        (
            Shortcut::chord(ShortcutKey::C, false, true, false, false),
            "⌃C",
        ),
        (
            Shortcut::chord(ShortcutKey::Z, true, false, true, false),
            "⇧⌘Z",
        ),
        (
            Shortcut::chord(ShortcutKey::Digit0, true, false, false, true),
            "⌥⌘0",
        ),
        (
            Shortcut::chord(ShortcutKey::BracketLeft, true, true, true, true),
            "⌃⌥⇧⌘[",
        ),
        (Shortcut::special(ShortcutKey::Escape), "Esc"),
        (Shortcut::special(ShortcutKey::Tab), "⇥"),
        (Shortcut::special(ShortcutKey::Return), "↩"),
        (Shortcut::special(ShortcutKey::KeypadEnter), "↩"),
        (
            Shortcut::special_with_modifiers(ShortcutKey::Left, false, false, true, false),
            "⇧←",
        ),
        (
            Shortcut::special_with_modifiers(ShortcutKey::Tab, true, false, false, false),
            "⌘⇥",
        ),
        (Shortcut::special(ShortcutKey::Delete), "⌫"),
        (Shortcut::special(ShortcutKey::ForwardDelete), "⌦"),
        (Shortcut::special(ShortcutKey::Up), "↑"),
        (Shortcut::special(ShortcutKey::Down), "↓"),
        (Shortcut::special(ShortcutKey::Left), "←"),
        (Shortcut::special(ShortcutKey::Right), "→"),
        (Shortcut::special(ShortcutKey::Home), "Home"),
        (Shortcut::special(ShortcutKey::End), "End"),
        (Shortcut::special(ShortcutKey::PageUp), "PgUp"),
        (Shortcut::special(ShortcutKey::PageDown), "PgDn"),
        (Shortcut::special(ShortcutKey::F1), "F1"),
        (Shortcut::special(ShortcutKey::F12), "F12"),
        (
            Shortcut::chord(ShortcutKey::Slash, true, false, false, false),
            "⌘/",
        ),
        (
            Shortcut::chord(ShortcutKey::Grave, true, false, false, false),
            "⌘`",
        ),
        (
            Shortcut::chord(ShortcutKey::Backslash, true, false, false, false),
            "⌘\\",
        ),
    ];
    for (shortcut, expected) in cases {
        assert_eq!(shortcut.label(), expected);
    }
}

#[test]
fn timeline_validation_rejects_bad_spec_events_and_camera_timing() {
    fn check(mutate: impl FnOnce(&mut Timeline)) {
        let mut timeline = base_timeline();
        mutate(&mut timeline);
        assert!(timeline.validate().is_err(), "expected invalid timeline");
    }

    check(|t| t.version = 2);
    check(|t| t.spec.width = 0);
    check(|t| t.spec.height = 201);
    check(|t| t.spec.scale = 0.0);
    check(|t| t.spec.scale = f64::NAN);
    check(|t| t.spec.fps = 0);
    check(|t| t.spec.quality = 1.1);
    check(|t| t.spec.quality = f64::NAN);
    check(|t| t.spec.camera_top_pt = -1.0);
    check(|t| t.effects.clicks[0].x = f64::INFINITY);
    check(|t| t.effects.strokes[0].points.clear());
    check(|t| t.effects.strokes[0].points[0][1] = f64::NAN);
    check(|t| {
        t.effects.keys[0].shortcut = Shortcut::chord(ShortcutKey::K, false, false, false, false);
    });
    check(|t| {
        t.effects.keys[0].shortcut = Shortcut::special(ShortcutKey::K);
    });
    check(|t| {
        let camera = t.camera.as_mut().unwrap();
        camera.spans[0].start_ns = camera.spans[0].end_ns;
    });
    check(|t| {
        let camera = t.camera.as_mut().unwrap();
        camera.spans[1].start_ns = camera.spans[0].end_ns - 1;
    });
    check(|t| {
        let camera = t.camera.as_mut().unwrap();
        camera.spans[0].start_ns = camera.start_ns - 1;
    });
    check(|t| {
        let camera = t.camera.as_mut().unwrap();
        camera.spans.swap(0, 1);
    });
}

#[test]
fn codec_and_camera_frame_wire_names_are_frozen() {
    let mut value = serde_json::to_value(base_timeline()).unwrap();
    assert_eq!(value["spec"]["codec"].as_str(), Some("h264"));
    assert_eq!(value["spec"]["camera_frame"].as_str(), Some("circle"));
    value["spec"]["codec"] = "hevc".into();
    value["spec"]["camera_frame"] = "square".into();
    let decoded: Timeline = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(decoded.spec.codec, Codec::Hevc);
    assert_eq!(decoded.spec.camera_frame, CameraFrame::Square);
    value["spec"]["camera_frame"] = "portrait".into();
    let decoded: Timeline = serde_json::from_value(value).unwrap();
    assert_eq!(decoded.spec.camera_frame, CameraFrame::Portrait);
}
