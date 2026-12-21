use super::*;
use crate::rune_ui::screenshot_thumbnail::editor::recording::state::EditState;
use hud_fx::{ClickEvent, KeyEvent, Shortcut, ShortcutKey, StrokeEvent, Timeline};

fn timeline() -> Timeline {
    let color = hud_fx::Rgb::new(0, 0, 0);
    Timeline {
        version: hud_fx::TIMELINE_VERSION,
        clean_start_ns: 1_000_000_000,
        spec: hud_fx::TimelineSpec {
            width: 320,
            height: 200,
            scale: 1.0,
            fps: 30,
            codec: hud_fx::Codec::H264,
            quality: 0.7,
            camera_frame: hud_fx::CameraFrame::Circle,
            camera_top_pt: hud_fx::DEFAULT_CAMERA_TOP_PT,
        },
        theme: hud_fx::Theme {
            base: color,
            ink: color,
            danger: color,
            layer: color,
        },
        camera: None,
        effects: hud_fx::Effects::default(),
    }
}

fn source(lease: Arc<()>, captured: Visibility) -> Arc<Source> {
    Arc::new(Source {
        _lease: lease,
        clean: "clean.mp4".into(),
        camera: None,
        timeline: timeline(),
        captured,
        identity: RecordingIdentity::default(),
        movie: RecordingIdentity::default(),
    })
}

#[test]
fn visibility_uses_intersecting_events_and_no_camera_without_track() {
    let mut t = timeline();
    let start = t.clean_start_ns;
    t.effects.clicks.push(ClickEvent {
        x: 10.0,
        y: 10.0,
        host_ns: start - 520_000_000,
    });
    t.effects.keys.push(KeyEvent {
        shortcut: Shortcut::special(ShortcutKey::Tab),
        host_ns: start + 1_000_000_000,
    });
    t.effects.strokes.push(StrokeEvent {
        points: vec![[2.0, 1.0]],
        host_ns: start - 200_000_000,
        ttl_ms: 200,
    });
    t.validate().unwrap();
    assert_eq!(captured(&t, 1000), Visibility::default());
    t.effects.clicks[0].host_ns += 1;
    t.effects.keys[0].host_ns -= 1;
    t.effects.strokes[0].ttl_ms = 0;
    let mask = captured(&t, 1000);
    assert!(!mask.camera);
    assert!(mask.drawing && mask.clicks && mask.shortcuts);
}

#[test]
fn camera_only_spans_are_captured_and_empty_or_absent_camera_is_unavailable() {
    let mut t = timeline();
    let start = t.clean_start_ns;
    t.camera = Some(hud_fx::CameraTrack {
        start_ns: start - 50_000_000,
        spans: vec![hud_fx::CameraSpan {
            start_ns: start + 100_000_000,
            end_ns: start + 400_000_000,
        }],
    });
    t.validate().unwrap();
    let camera_only = Visibility {
        camera: true,
        ..Visibility::default()
    };
    assert_eq!(captured(&t, 1000), camera_only);
    let layers = Layers::new(Some(camera_only));
    let camera = super::super::visibility::Layer::Camera;
    assert!(layers.available(camera));
    assert_eq!(layers.first_available(), Some(camera));
    assert_eq!(layers.visible(), camera_only);
    assert!(!layers.needs_clean_preview());

    // Spans outside the movie do not expose the camera layer.
    t.camera.as_mut().unwrap().spans = vec![hud_fx::CameraSpan {
        start_ns: start + 1_000_000_000,
        end_ns: start + 1_200_000_000,
    }];
    assert_eq!(captured(&t, 1000), Visibility::default());

    t.camera.as_mut().unwrap().spans.clear();
    assert_eq!(captured(&t, 1000), Visibility::default());
    t.camera = None;
    assert_eq!(captured(&t, 1000), Visibility::default());

    let mut empty = timeline();
    empty.camera = Some(hud_fx::CameraTrack {
        start_ns: start,
        spans: Vec::new(),
    });
    normalize_empty_camera(&mut empty);
    assert_eq!(empty.camera, None);
    assert_eq!(offset_ms_rounded(start - 500_000, start), -1);
    assert_eq!(offset_ms_rounded(start + 500_000, start), 1);
}

#[test]
fn visibility_proxy_rejects_stale_work_even_after_toggling_back() {
    let mut preview = Preview {
        running: true,
        ..Preview::default()
    };
    let revision = preview.revision;
    preview.invalidate();
    preview.invalidate();
    assert!(!preview.finish(revision));
    assert!(!preview.running);
    assert!(preview.finish(preview.revision));

    let mut clip = Clip::new("movie.mp4".into(), 1000, vec![], vec![]);
    let first = source(Arc::new(()), Visibility::default());
    let hidden = first.edit(Visibility::default());
    clip.visual = Some(first);
    assert!(hidden.matches(&clip, Visibility::default()));
    assert!(!hidden.matches(
        &clip,
        Visibility {
            clicks: true,
            ..Visibility::default()
        }
    ));
    clip.visual = Some(source(Arc::new(()), Visibility::default()));
    assert!(!hidden.matches(&clip, Visibility::default()));
}

#[test]
fn visibility_export_and_preview_hold_independent_leases_for_every_mask() {
    for bits in 0..16 {
        let mask = Visibility {
            camera: bits & 1 != 0,
            drawing: bits & 2 != 0,
            clicks: bits & 4 != 0,
            shortcuts: bits & 8 != 0,
        };
        let lease = Arc::new(());
        let weak = Arc::downgrade(&lease);
        let visual = source(lease, mask);
        let preview = visual.edit(mask);
        assert_eq!(preview.mask().bits(), bits);
        let clip = Clip::new("movie.mp4".into(), 1000, vec![], vec![]);
        let export = export::ClipExport::edited(
            &clip,
            None,
            export::MovieEdit::with_stem("movie").visual(visual.edit(mask)),
        );
        assert!(export.edited_needs_file().unwrap(), "mask {bits}");
        assert!(
            export.sheet.is_none(),
            "never use the editor's cached sheet"
        );
        drop(visual);
        drop(clip);
        assert!(weak.upgrade().is_some());
        drop(preview);
        assert!(weak.upgrade().is_some());
        drop(export);
        assert!(weak.upgrade().is_none());
    }
}

#[test]
fn visibility_card_upgrade_preserves_trim_and_updates_the_open_draft_and_drag() {
    let mut clip = Clip::new("movie.mp4".into(), 1000, vec![], vec![]);
    let mut edit = EditState::new("movie", 1_000_000, vec![], 30, None);
    edit.set_trim_us(100_000, 900_000);
    let mut recording = Recording::new(edit.clone(), [320, 200], 30);
    recording.drag = Some((edit, false));
    assert!(!recording.attach_visual(&clip));
    let mask = Visibility {
        drawing: true,
        ..Visibility::default()
    };
    clip.visual = Some(source(Arc::new(()), mask));
    assert!(recording.attach_visual(&clip));
    assert!(!recording.attach_visual(&clip));
    for state in [
        &recording.edit,
        &recording.draft,
        &recording.drag.as_ref().unwrap().0,
    ] {
        assert_eq!(state.output_snapshot().visibility(), mask);
        assert_eq!(state.trim(), [100_000, 900_000]);
    }
}
