use super::*;

// Use the same fixture media on the Linux golden runner and in Mac previews.
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "recording/snapshots.rs"]
mod recording_snapshots;

pub(super) fn shot(size: [u32; 2], scale: f32) -> Shot {
    let [w, h] = size;
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let window = x > w / 6 && x < w * 5 / 6 && y > h / 5 && y < h * 4 / 5;
            let bar = window && y < h / 5 + h / 14;
            rgba.extend(match (window, bar) {
                (true, true) => [222, 222, 226, 255],
                (true, false) => [250, 250, 250, 255],
                _ => [40 + (60 * x / w) as u8, 90 + (50 * y / h) as u8, 180, 255],
            });
        }
    }
    let rgba = Arc::new(rgba);
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(w, h, (*rgba).clone());
    image.wait().unwrap();
    while image.pixels().size() == (0, 0) {
        std::thread::yield_now();
    }
    Shot {
        image,
        rgba,
        size,
        scale,
    }
}

/// A 12.4 s recording: [`clip::FRAMES`] frames and a few words.
fn clip() -> Clip {
    let duration_ms = 12_400;
    let frames = (0..clip::FRAMES as u64)
        .map(|i| {
            (
                duration_ms * i / (clip::FRAMES as u64 - 1),
                shot([960, 600], 1.0),
            )
        })
        .collect();
    let words = [
        (500, 900, "This"),
        (900, 1_300, "opens"),
        (3_000, 3_400, "and"),
        (3_400, 3_900, "the"),
        (3_900, 4_500, "picker"),
        (4_500, 5_200, "jumps"),
        (10_000, 10_600, "anyway"),
    ]
    .into_iter()
    .map(|(t0, t1, text)| clip::Word {
        t0,
        t1,
        text: text.into(),
    })
    .collect();
    Clip::new("/tmp/recording.mp4".into(), duration_ms, frames, words)
}

#[test]
fn a_trim_keeps_the_words_inside_it_and_shows_the_frame_at_its_handle() {
    let mut recording = clip();
    assert!(!recording.trimmed());
    assert_eq!(
        recording.words_in_trim(),
        "This opens and the picker jumps anyway"
    );
    recording.drag(clip::Handle::Start, 2_000);
    recording.drag(clip::Handle::End, 9_000);
    assert!(recording.trimmed());
    assert_eq!(recording.trim, [2_000, 9_000]);
    assert_eq!(recording.words_in_trim(), "and the picker jumps");
    assert_eq!(recording.shown, recording.frame_at(9_000));
    // The handles never cross or come closer than half a second.
    recording.drag(clip::Handle::Start, 12_000);
    assert_eq!(recording.trim, [8_500, 9_000]);
    recording.drag(clip::Handle::End, 0);
    assert_eq!(recording.trim, [8_500, 9_000]);
    recording.drag(clip::Handle::End, 99_000);
    assert_eq!(recording.trim[1], 12_400);
    assert_eq!(
        recording.grip(12_000, 500),
        clip::Grip::Handle(clip::Handle::End)
    );
    assert_eq!(recording.grip(4_000, 500), clip::Grip::Playhead);
}

#[test]
fn playing_moves_the_playhead_through_the_span_and_stops_at_its_end() {
    let mut recording = clip();
    recording.drag(clip::Handle::Start, 2_000);
    recording.drag(clip::Handle::End, 4_000);
    recording.scrub(3_000);
    assert_eq!(clip::position_label(recording.at_ms), "0:03");
    recording.toggle_play();
    assert!(
        !recording.tick(10.0),
        "the first tick only starts the clock"
    );
    assert!(recording.tick(10.5));
    assert_eq!(recording.at_ms, 3_500);
    assert_eq!(recording.shown, recording.frame_at(3_500));
    recording.tick(12.0);
    assert_eq!(recording.at_ms, 4_000);
    assert!(!recording.playing);
    // Played again at the end, it starts over from the span's start.
    recording.toggle_play();
    assert_eq!(recording.at_ms, 2_000);
    recording.toggle_play();
    assert!(!recording.playing);
    // A scrub stays inside the span kept.
    recording.scrub(100);
    assert_eq!(recording.at_ms, 2_000);
}

#[test]
fn a_recording_opens_on_its_poster_and_keeps_its_size_once_its_frames_are_read() {
    // Opened from its card: one sharp frame of a 400 × 300 point area.
    let mut recording = Clip::new(
        "/tmp/recording.mp4".into(),
        12_000,
        vec![(0, shot([800, 600], 2.0))],
        Vec::new(),
    );
    recording.poster = Some(shot([800, 600], 2.0));
    recording.live = true;
    assert!(!recording.moved, "the poster shows until it plays");
    recording.scrub(6_000);
    assert!(recording.moved, "the movie shows from the first scrub");

    // The movie's own frames come at one pixel a point, and it is too small
    // for a poster of its own: it stays 400 points wide, not 800 and soft.
    let mut loaded = clip();
    loaded.frames = (0..4).map(|i| (i * 4_000, shot([800, 600], 1.0))).collect();
    loaded.duration_ms = 12_400;
    recording.upgrade(loaded);
    let picture = recording.picture().expect("a picture");
    assert_eq!((picture.size, picture.scale), ([800, 600], 2.0));
    assert!(recording.live && recording.moved);
    assert_eq!(recording.at_ms, 6_000);
    assert_eq!(recording.shown, recording.frame_at(6_000));
    assert_eq!(recording.frames.len(), 4);

    // A larger movie's poster is as many pixels as the card's was points.
    let mut large = clip();
    large.poster = Some(shot([1280, 720], 2.0));
    recording.poster = Some(shot([1280, 720], 1.0));
    recording.upgrade(large);
    assert_eq!(recording.picture().expect("a picture").scale, 1.0);

    let mut untouched = clip();
    untouched.toggle_play();
    assert!(untouched.moved, "and from the first play");
}

#[test]
fn a_recording_sends_a_sheet_of_the_frames_it_keeps() {
    let mut recording = clip();
    recording.drag(clip::Handle::End, 3_000);
    let frames = recording.sheet_frames();
    assert_eq!(frames.len(), 3);
    let (w, h, rgba) = clip::sheet(&frames).unwrap();
    assert_eq!((w, h), (1920, 1200));
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    assert_eq!(clip::sheet(&recording.sheet_frames()[..1]).unwrap().0, 960);
    assert_eq!(clip::duration_label(12_400), "0:13");
    assert_eq!(clip::duration_label(725_000), "12:05");
}

#[test]
fn a_recording_has_no_marks_and_copies_its_movie() {
    let mut editor = Editor {
        clip: Some(clip()),
        screen: [960.0, 640.0],
        on: true,
        ..Editor::default()
    };
    let layout = editor.layout();
    assert!(layout.strip[3] > 0.0, "the filmstrip has room");
    assert!(layout.words[1] >= layout.strip[1] + layout.strip[3]);
    editor.draw(Phase::Down, [10.0, 10.0]);
    assert!(
        editor.draft.is_none(),
        "nothing draws on a recording's frame"
    );
    // An export already under way, so the test's ⌘C reaches no clipboard.
    editor.exporting = Some((Pressed::Save, 0.4));
    let mut tx = Tx::default();
    for playing in [false, true] {
        editor.clip.as_mut().unwrap().playing = playing;
        assert!(!on_key(&mut editor, &key(Key::Text("a".into())), &mut tx));
        assert_eq!(editor.tool, Tool::Pen);
    }
    assert!(
        on_key(&mut editor, &key(Key::Command('c')), &mut tx),
        "⌘C copies the movie"
    );
    assert_eq!(
        editor.exporting,
        Some((Pressed::Save, 0.4)),
        "one export at a time"
    );
}

fn send_target() -> Dest {
    Dest {
        session: "ses_a".into(),
        name: "Hex editor".into(),
        folder: Some("hex".into()),
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn v15_editor() -> Editor {
    let mut recording = clip();
    recording.pixels = [960, 600];
    let mut editor = Editor::default();
    editor.load_clip(recording, [960.0, 640.0]);
    editor.start_recording_editor();
    assert!(editor.recording.is_some());
    editor
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn v15_save_copy_and_send_close_the_recording_editor_after_success() {
    for out in [
        Out::Save(std::path::PathBuf::from("/tmp/hex-v15-export.mp4")),
        Out::Copy,
        Out::Send(send_target()),
    ] {
        let mut editor = v15_editor();
        editor.exporting = Some((out.pressed(), 0.42));
        let mut tx = Tx::default();
        editor.export_succeeded(&out, true, &mut tx);
        assert!(!editor.on, "closes after successful {out:?}");
        assert_eq!(editor.exporting, None);
        assert!(editor.leaving.is_some(), "uses the normal leave lifecycle");
        assert!(
            editor.clip.is_some(),
            "the clip waits for the leave animation"
        );
        poll(&mut editor, LEAVE_S + 0.01, &mut tx);
        assert!(editor.clip.is_none() && editor.recording.is_none());
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn v15_preview_does_not_close_the_recording_editor() {
    let mut editor = v15_editor();
    editor.exporting = Some((Pressed::Save, 0.42));
    let mut tx = Tx::default();
    editor.export_succeeded(&Out::Preview, true, &mut tx);
    assert!(editor.on);
    assert_eq!(editor.exporting, None);
    assert!(editor.leaving.is_none());
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn v15_failed_save_copy_and_send_leave_the_recording_editor_open() {
    for out in [
        Out::Save(std::path::PathBuf::from("/tmp/hex-v15-export.mp4")),
        Out::Copy,
        Out::Send(send_target()),
    ] {
        let mut editor = v15_editor();
        editor.exporting = Some((out.pressed(), 0.42));
        let mut tx = Tx::default();
        editor.export_failed("Couldn't save".into(), out.clone(), &mut tx);
        assert!(editor.on, "stays open after {out:?} failure");
        assert_eq!(editor.exporting, None);
        assert!(editor.leaving.is_none());
        assert_eq!(
            editor.note.as_ref().map(|(note, _)| note.as_str()),
            Some("Couldn't save")
        );
        assert!(editor.failed.is_none(), "v15 keeps its inline failure note");
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn v15_cancelled_save_leaves_the_recording_editor_open() {
    let mut editor = v15_editor();
    let mut tx = Tx::default();
    editor.save_to(Ok(None), &mut tx);
    assert!(editor.on);
    assert!(editor.leaving.is_none());
    assert_eq!(editor.exporting, None);
    assert!(editor.note.is_none() && editor.failed.is_none());
}

#[test]
fn stills_and_legacy_clips_keep_their_export_close_and_note_semantics() {
    let mut tx = Tx::default();
    let mut still = Editor::still(shot([64, 40], 2.0), [960.0, 640.0]);
    still.export_succeeded(&Out::Save("/tmp/other.png".into()), false, &mut tx);
    assert!(still.on);
    assert_eq!(
        still.note.as_ref().map(|(note, _)| note.as_str()),
        Some(tr("Saved"))
    );
    let source = std::path::PathBuf::from("/tmp/hex-still.png");
    still.file = Some(source.clone());
    still.export_succeeded(&Out::Save(source), false, &mut tx);
    assert!(!still.on);

    let mut legacy = Editor {
        clip: Some(clip()),
        screen: [960.0, 640.0],
        on: true,
        ..Editor::default()
    };
    legacy.export_succeeded(&Out::Save("/tmp/other.mp4".into()), false, &mut tx);
    assert!(legacy.on);
    assert_eq!(
        legacy.note.as_ref().map(|(note, _)| note.as_str()),
        Some(tr("Saved"))
    );
    legacy.export_succeeded(&Out::Copy, false, &mut tx);
    assert!(legacy.on);
    assert_eq!(
        legacy.note.as_ref().map(|(note, _)| note.as_str()),
        Some(tr("Movie copied"))
    );
    legacy.export_succeeded(&Out::Send(send_target()), false, &mut tx);
    assert!(legacy.on);
    assert_eq!(
        legacy.note.as_ref().map(|(note, _)| note.as_str()),
        Some(tr_fill("Sent to {}", "Hex editor").as_str())
    );
    legacy.export_succeeded(&Out::Preview, false, &mut tx);
    assert!(legacy.on);
    legacy.export_succeeded(&Out::Save("/tmp/recording.mp4".into()), false, &mut tx);
    assert!(!legacy.on);
}

#[test]
fn save_offers_the_recordings_own_name_and_a_cancel_changes_nothing() {
    let mut editor = Editor {
        clip: Some(clip()),
        screen: [960.0, 640.0],
        on: true,
        ..Editor::default()
    };
    let dialog = editor.save_dialog();
    let file_dialog::Target::Save { filters, file_name } = &dialog.target else {
        panic!("a save panel");
    };
    assert_eq!(file_name, "recording.mp4");
    assert_eq!(filters[0].extensions, ["mp4"]);
    assert_eq!(
        dialog.directory,
        Some(crate::app_settings::screenshot_settings().export_folder())
    );
    let mut tx = Tx::default();
    editor.save_to(Ok(None), &mut tx);
    assert!(editor.on, "the editor stays open");
    assert_eq!(editor.exporting, None, "nothing exports");
    assert!(editor.note.is_none() && editor.failed.is_none());
}

#[test]
fn a_shot_without_a_file_is_offered_a_new_screenshot_name() {
    let editor = Editor::still(shot([64, 40], 2.0), [960.0, 640.0]);
    let file_dialog::Target::Save { filters, file_name } = editor.save_dialog().target else {
        panic!("a save panel");
    };
    assert!(file_name.starts_with("Hex Screenshot"), "{file_name}");
    #[cfg(target_os = "macos")]
    assert!(
        file_name.starts_with("Hex Screenshot "),
        "dated: {file_name}"
    );
    assert!(file_name.ends_with(".png"), "{file_name}");
    assert_eq!(filters[0].extensions, ["png"]);
}

#[cfg(target_os = "macos")]
#[test]
fn the_path_chosen_gets_the_recording() {
    let folder = std::env::temp_dir().join(format!("hex-editor-save-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let movie = folder.join("Hex Recording.mp4");
    std::fs::write(&movie, b"movie").unwrap();
    let mut recording = clip();
    recording.movie = movie;
    let mut editor = Editor {
        clip: Some(recording),
        screen: [960.0, 640.0],
        on: true,
        ..Editor::default()
    };
    let chosen = folder.join("Elsewhere").join("Kept.mp4");
    let mut tx = Tx::default();
    editor.save_to(Ok(Some(chosen.clone())), &mut tx);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !chosen.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(std::fs::read(&chosen).unwrap(), b"movie");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_export_estimate_follows_the_span_kept_and_the_size() {
    use crate::app_settings::{ExportSize, RecordingQuality};
    let mut recording = clip();
    recording.duration_ms = 60_000;
    recording.trim = [0, 60_000];
    recording.bytes = 100_000_000;
    recording.pixels = [2560, 1440];
    let high = RecordingQuality::High;
    assert_eq!(
        recording.estimate(ExportSize::Original, high, 30),
        100_000_000
    );
    // A 1080p shrink keeps (1920 / 2560)² of the pixels.
    assert_eq!(recording.estimate(ExportSize::P1080, high, 30), 56_250_000);
    // Low never takes more than it was measured to: 1.9 bits a pixel a second.
    let low = recording.estimate(ExportSize::P1080, RecordingQuality::Low, 30);
    assert_eq!(low, (1.9 * 1920.0 * 1080.0 * 60.0 / 8.0_f64).round() as u64);
    recording.trim = [0, 30_000];
    assert_eq!(
        recording.estimate(ExportSize::Original, high, 30),
        50_000_000
    );
    // A movie already 720p keeps its pixels, but no more than High takes.
    recording.pixels = [1280, 720];
    assert_eq!(recording.estimate(ExportSize::P720, high, 30), 28_408_320);
    assert_eq!(clip::size_label(56_250_000), "56 MB");
    assert_eq!(clip::size_label(1_340_000_000), "1.3 GB");
    assert_eq!(clip::size_label(820_000), "820 KB");
}

#[test]
fn the_shot_fits_the_display_and_never_grows_past_its_points() {
    let editor = Editor::still(shot([1440, 900], 2.0), [1470.0, 956.0]);
    let layout = editor.layout();
    assert_eq!(layout.fit, 0.5, "720 × 450 points fit");
    assert_eq!(layout.image[2..], [720.0, 450.0]);
    let [x, y, w, h] = layout.panel;
    assert_eq!(w, 736.0);
    assert_eq!(
        h,
        PAD + CHIP_H + GAP + 450.0 + GAP + PAD,
        "no words row to show"
    );
    assert_eq!(
        [x, y],
        [
            ((1470.0 - w) / 2.0f32).round(),
            ((956.0 - h) / 2.0f32).round()
        ]
    );

    let big = Editor::still(shot([4000, 3000], 2.0), [1470.0, 956.0]);
    let [.., w, h] = big.layout().panel;
    assert!(
        w <= 1470.0 - 2.0 * MARGIN && h <= 956.0 - 2.0 * MARGIN,
        "{w} × {h}"
    );

    let small = Editor::still(shot([200, 100], 2.0), [1470.0, 956.0]);
    let layout = small.layout();
    assert_eq!(layout.panel[2], MIN_W, "the toolbar always fits");
    assert_eq!(
        layout.image[0],
        ((MIN_W - 200.0) / 2.0).round(),
        "the shot centres, grown to twice its 100 points"
    );
}

#[test]
fn one_pixel_strips_keep_a_centered_nonempty_canvas() {
    let screen = [960.0, 640.0];
    let room_w = screen[0] - 2.0 * (MARGIN + PAD);
    let room_h = screen[1] - 2.0 * (MARGIN + PAD) - CHIP_H - 2.0 * GAP;
    for (size, expected) in [
        ([4096, 1], [room_w, 1.0]),
        ([1, 4096], [1.0, room_h]),
        ([1, 1], [1.0, 1.0]),
    ] {
        let layout = Editor::still(shot(size, 2.0), screen).layout();
        let [x, _, w, h] = layout.image;
        assert_eq!([w, h], expected, "{size:?}");
        assert_eq!(x, ((layout.panel[2] - w) * 0.5).round(), "{size:?}");
    }
}

/// A small crop grows to twice its native points so it's readable and
/// annotatable, and still never spills out of the room a big shot is
/// shrunk into.
#[test]
fn a_small_shot_grows_to_twice_its_points_and_no_more() {
    // 60 × 30 pixels at 2× is 30 × 15 points: an unreadable sliver today.
    let small = Editor::still(shot([60, 30], 2.0), [1470.0, 956.0]).layout();
    assert_eq!(small.fit, 1.0, "2× the native points");
    assert_eq!(small.image[2..], [60.0, 30.0]);

    // The same pixels at 1× are twice as large again.
    let plain = Editor::still(shot([60, 30], 1.0), [1470.0, 956.0]).layout();
    assert_eq!(plain.fit, 2.0);
    assert_eq!(plain.image[2..], [120.0, 60.0]);

    // A shot too big for the room still only shrinks.
    let big = Editor::still(shot([4000, 3000], 2.0), [1470.0, 956.0]).layout();
    assert!(big.fit < 1.0);
    assert!(big.image[2] <= 1470.0 - 2.0 * MARGIN && big.image[3] <= 956.0 - 2.0 * MARGIN);
}

/// The decoded full-resolution shot is held while the card's preview flies
/// and swaps in only once the flight lands, so its upload never stalls a
/// moving frame.
#[test]
fn a_decoded_shot_waits_for_the_flight_to_land() {
    let mut editor = Editor::still(shot([400, 300], 2.0), [1470.0, 956.0]);
    let full = shot([400, 300], 2.0);
    let full_rgba = full.rgba.clone();
    editor.zoom = Some(zoom::Zoom::new(From {
        card: 7,
        rect: [100.0, 100.0, 200.0, 150.0],
        reduced: false,
    }));
    editor.zoom.as_ref().unwrap().see();
    let mut tx = Tx::default();
    // Frame 0 hands the flight its first moving step.
    assert!(!editor.step_zoom(0.0, &mut tx));
    editor.stage_shot(full);
    assert!(
        !Arc::ptr_eq(&editor.shot.as_ref().unwrap().rgba, &full_rgba),
        "the full shot is held during the flight"
    );
    assert!(!editor.settle_shot(), "still flying");
    let mut now = 0.0;
    let mut landed = false;
    for _ in 0..240 {
        now += 1.0 / 60.0;
        editor.now = now;
        editor.step_zoom(now, &mut tx);
        landed |= editor.settle_shot();
    }
    assert!(landed, "the flight ended within four seconds");
    assert!(
        Arc::ptr_eq(&editor.shot.as_ref().unwrap().rgba, &full_rgba),
        "the full shot swapped in once it landed"
    );
}

/// First matching accessibility node in the editor.
fn a11y_node(node: &serde_json::Value, field: &str, value: &str) -> Option<serde_json::Value> {
    if node[field].as_str() == Some(value) {
        return Some(node.clone());
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|child| a11y_node(child, field, value))
}

/// Undo and Redo are visible buttons, disabled until their stack has a
/// step, and each names itself to assistive technology.
#[test]
fn the_toolbar_offers_undo_and_redo_once_they_can_act() {
    let mut rt = crate::rune_ui::offscreen::runtime(
        Editor::still(shot([800, 600], 2.0), [960.0, 640.0]),
        view::view,
        (960.0, 640.0),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    let find = |rt: &rune::Runtime<Editor>, key: &str| {
        let tree = rt.accessibility_json();
        a11y_node(&tree, "key", key).unwrap_or_else(|| panic!("no {key}; {:?}", rt.find(key)))
    };
    let disabled = |node: &serde_json::Value| {
        node["states"]
            .as_array()
            .is_some_and(|states| states.iter().any(|state| state == "disabled"))
    };
    let tree = rt.accessibility_json();
    for label in [tr("Save"), tr("Export")] {
        assert!(a11y_node(&tree, "name", label).is_none());
    }
    let undo = find(&rt, "undo");
    let redo = find(&rt, "redo");
    assert_eq!(undo["name"], tr("Undo"));
    assert_eq!(redo["name"], tr("Redo"));
    assert!(
        disabled(&undo) && disabled(&redo),
        "nothing to take back yet"
    );

    rt.update(|s: &mut Editor, _| {
        let before = s.snapshot();
        s.marks.push(Mark::Box {
            from: [10.0, 10.0],
            to: [40.0, 40.0],
        });
        s.push_undo(before);
    });
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(!disabled(&find(&rt, "undo")), "one step to take back");
    assert!(disabled(&find(&rt, "redo")), "nothing to redo yet");
}

#[test]
fn a_moved_panel_stays_on_the_display() {
    assert_eq!(
        clamp_panel([-40.0, 900.0], [600.0, 400.0], [1470.0, 956.0]),
        [0.0, 556.0]
    );
    assert_eq!(
        clamp_panel([10.0, 10.0], [2000.0, 400.0], [1470.0, 956.0])[0],
        0.0
    );
}

#[test]
fn drags_on_the_shot_draw_each_tool() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    editor.draw(Phase::Down, [10.0, 10.0]);
    editor.draw(Phase::Move, [40.0, 30.0]);
    editor.draw(Phase::Up, [40.0, 30.0]);
    assert!(matches!(editor.marks.as_slice(), [Mark::Pen(points)] if points.len() == 2));

    editor.pick(Tool::Arrow);
    editor.draw(Phase::Down, [100.0, 100.0]);
    editor.draw(Phase::Move, [102.0, 101.0]);
    editor.draw(Phase::Up, [102.0, 101.0]);
    assert_eq!(editor.marks.len(), 1, "a click draws no arrow");
    editor.draw(Phase::Down, [100.0, 100.0]);
    editor.draw(Phase::Move, [900.0, 300.0]);
    editor.draw(Phase::Up, [900.0, 300.0]);
    assert_eq!(
        editor.marks.last(),
        Some(&Mark::Arrow {
            from: [100.0, 100.0],
            to: [800.0, 300.0]
        }),
        "a drag past the shot's edge stops at it"
    );

    editor.pick(Tool::Crop);
    editor.draw(Phase::Down, [50.0, 60.0]);
    editor.draw(Phase::Move, [450.0, 360.0]);
    assert!(editor.cropping.is_some());
    editor.draw(Phase::Up, [450.0, 360.0]);
    assert_eq!(editor.crop, Some([50.0, 60.0, 400.0, 300.0]));
    editor.draw(Phase::Down, [70.0, 70.0]);
    editor.draw(Phase::Up, [70.0, 70.0]);
    assert_eq!(editor.crop, None, "a click clears the crop");
}

#[test]
fn redaction_covers_the_live_drag_and_the_final_release() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    editor.pick(Tool::Redact);
    editor.draw(Phase::Down, [300.2, 180.1]);
    editor.draw(Phase::Move, [100.4, 120.2]);

    // Copying mid-drag must include the visible mask without committing it.
    assert_eq!(
        editor.export_marks()[0].redaction(),
        Some([100.0, 120.0, 301.0, 181.0])
    );
    assert!(editor.marks.is_empty());

    editor.draw(Phase::Up, [90.4, 110.2]);
    assert_eq!(
        editor.marks[0].redaction(),
        Some([90.0, 110.0, 301.0, 181.0])
    );
    assert_eq!(editor.export_marks(), editor.marks);
    editor.undo();
    assert!(editor.marks.is_empty());
    editor.redo();
    assert_eq!(editor.marks.len(), 1);

    for to in [[40.0, 40.0], [120.0, 42.0], [42.0, 120.0]] {
        editor.draw(Phase::Down, [40.0, 40.0]);
        editor.draw(Phase::Up, to);
    }
    assert_eq!(editor.marks.len(), 1, "clicks and slivers leave no mask");
}

#[test]
fn ink_lands_under_the_pointer_in_the_frame_it_is_drawn() {
    let mut editor = Editor::still(shot([1440, 900], 2.0), [960.0, 640.0]);
    editor.tool = Tool::Box;
    let mut rt = crate::rune_ui::offscreen::runtime(
        editor,
        view::view,
        (960.0, 640.0),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    let draft = |rt: &rune::Runtime<Editor>| {
        rt.elements()
            .iter()
            .find(|e| e.key.as_deref() == Some("draft"))
            .map(|e| e.rect)
    };
    for (phase, at) in [
        (Phase::Down, [300.0, 260.0]),
        (Phase::Move, [500.0, 400.0]),
        (Phase::Move, [760.0, 520.0]),
    ] {
        rt.update(move |s: &mut Editor, tx| {
            s.draw(phase, at);
            tx.animated();
        });
        rt.frame(1.0 / 60.0);
        let drawn = draft(&rt).expect("the box being drawn");
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(
            Some(drawn),
            draft(&rt),
            "no spring between {at:?} and the ink"
        );
    }
}

#[test]
fn text_is_typed_where_it_was_clicked_and_escape_ends_it() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    let mut tx = Tx::default();
    editor.pick(Tool::Text);
    editor.draw(Phase::Down, [100.0, 200.0]);
    editor.draw(Phase::Up, [100.0, 200.0]);
    for typed in ["H", "i", "!"] {
        assert!(on_key(&mut editor, &key(Key::Text(typed.into())), &mut tx));
    }
    on_key(&mut editor, &key(Key::Backspace), &mut tx);
    assert_eq!(editor.typing.as_ref().map(|(_, t)| t.as_str()), Some("Hi"));
    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(editor.on, "the first Escape ends the text");
    assert!(matches!(editor.marks.as_slice(), [Mark::Text { text, .. }] if text == "Hi"));
    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(!editor.on, "the next closes the editor");
}

#[test]
fn undo_takes_back_the_last_mark_then_the_crop() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    let mut tx = Tx::default();
    editor.crop = Some([0.0, 0.0, 100.0, 100.0]);
    editor.marks.push(Mark::Box {
        from: [0.0, 0.0],
        to: [50.0, 50.0],
    });
    let undo = KeyEvent {
        key: Key::Command('z'),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    };
    on_key(&mut editor, &undo, &mut tx);
    assert!(editor.marks.is_empty());
    assert!(editor.crop.is_some());
    on_key(&mut editor, &undo, &mut tx);
    assert!(editor.crop.is_none());
}

#[test]
fn the_send_list_searches_titles_first() {
    let dest = |name: &str, folder: &str, session: &str| Dest {
        session: session.into(),
        name: name.into(),
        folder: Some(folder.into()),
    };
    let dests = vec![
        dest("Fix the picker", "hex", "ses_a"),
        dest("Hex editor", "rune", "ses_b"),
        dest("Seer cards", "seer", "ses_c"),
    ];
    let names = |query| -> Vec<String> {
        matching(&dests, query)
            .into_iter()
            .map(|d| d.name.clone())
            .collect()
    };
    assert_eq!(names("hex"), ["Hex editor", "Fix the picker"]);
    assert_eq!(names("ses_c"), ["Seer cards"]);
    assert_eq!(names("").len(), 3);
}

#[test]
fn an_export_without_marks_is_the_crop_of_the_shot() {
    let shot = shot([64, 48], 2.0);
    let export = Export {
        image: shot.image.clone(),
        rgba: shot.rgba.clone(),
        size: shot.size,
        scale: 2.0,
        marks: Vec::new(),
        crop: Some([8.0, 4.0, 32.0, 20.0]),
    };
    let png = export.png().unwrap();
    let path = std::env::temp_dir().join("hex-editor-export-test.png");
    std::fs::write(&path, &png).unwrap();
    let back = export::decode(&path).unwrap();
    assert_eq!(back.size, [32, 20]);
    assert_eq!(
        &back.rgba[..4],
        &shot.rgba[(4 * 64 + 8) * 4..(4 * 64 + 8) * 4 + 4]
    );
    #[cfg(target_os = "macos")]
    assert_eq!(back.scale, 2.0, "it keeps the shot's pixels per point");
}

/// The marks are drawn over the shot at its pixels, and the rest of the
/// shot comes through as it was. Without a GPU adapter it skips.
#[test]
fn an_export_draws_the_marks_over_the_shot() {
    if rune::render::Gpu::try_new(rune::render::Gpu::instance(), None).is_err() {
        eprintln!("skipping the export render: no GPU adapter");
        return;
    }
    let shot = shot([400, 300], 2.0);
    let export = Export {
        image: shot.image.clone(),
        rgba: shot.rgba.clone(),
        size: shot.size,
        scale: 2.0,
        marks: vec![
            Mark::Box {
                from: [100.0, 100.0],
                to: [300.0, 200.0],
            },
            Mark::Redact {
                from: [120.0, 90.0],
                to: [160.0, 130.0],
            },
        ],
        crop: Some([50.0, 50.0, 300.0, 200.0]),
    };
    let rgba = export
        .render(marks::pixel_rect(export.crop, export.size))
        .unwrap();
    assert_eq!(rgba.len(), 300 * 200 * 4);
    let at = |x: usize, y: usize| &rgba[(y * 300 + x) * 4..(y * 300 + x) * 4 + 4];
    let shot_at = |x: usize, y: usize| &shot.rgba[(y * 400 + x) * 4..(y * 400 + x) * 4 + 4];
    // The box's top edge, at crop (150, 50) = shot (200, 100).
    let red = at(150, 50);
    assert!(red[0] > 180 && red[1] < 90, "{red:?}");
    assert_eq!(at(90, 50), [0, 0, 0, 255], "mask covers the box too");
    for (x, y) in [(5, 5), (290, 190), (150, 100)] {
        let (a, b) = (at(x, y), shot_at(x + 50, y + 50));
        assert!(
            a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 2),
            "({x}, {y}): {a:?} vs {b:?}"
        );
    }
}

/// A shot larger than the GPU draws, or one exported with no GPU at all,
/// never goes out without its marks: the export fails instead.
#[test]
fn a_shot_whose_marks_cant_be_drawn_is_not_exported() {
    // Only its size matters: it's refused before its pixels are read.
    let shot = shot([64, 48], 1.0);
    let export = Export {
        image: shot.image.clone(),
        rgba: shot.rgba.clone(),
        size: [33_000, 2],
        scale: 1.0,
        marks: vec![Mark::Box {
            from: [10.0, 0.0],
            to: [200.0, 2.0],
        }],
        crop: None,
    };
    let error = export.png().unwrap_err();
    assert!(
        error.downcast_ref::<export::MarksNotDrawn>().is_some(),
        "{error:#}"
    );
    assert_eq!(
        export_failure(&error, &Out::Copy),
        "Couldn't draw your marks"
    );
}

/// A failed export's note stays, with Retry, until the next export.
#[test]
fn a_failed_export_stays_shown_until_it_is_retried() {
    let mut editor = Editor {
        on: true,
        ..Editor::default()
    };
    let mut tx = Tx::default();
    editor.failed("Couldn't draw your marks".into(), Out::Copy, &mut tx);
    poll(&mut editor, NOTE_S + 5.0, &mut tx);
    assert_eq!(
        editor.note.as_ref().map(|(note, _)| note.as_str()),
        Some("Couldn't draw your marks"),
        "it doesn't fade like a success"
    );
    assert!(matches!(editor.failed, Some(Out::Copy)));
    // No shot, so the retry stops before exporting anything.
    editor.retry(&mut tx);
    assert!(editor.failed.is_none());
    assert!(editor.note.is_none());
}

/// What the goldens and the frames say over the shot.
const WORDS: &str = "The padding on the left of this dialog is tighter than on the right. \
                     Match it to the capsule's, then check the dark theme too.";

#[test]
fn words_land_only_while_a_dictation_is_transcribed() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    let mut tx = Tx::default();
    editor.heard(Some("stray".into()), &mut tx);
    assert!(editor.words.is_empty(), "nothing was being transcribed");

    editor.listen(Listen::Recording, &mut tx);
    editor.listen(Listen::Transcribing, &mut tx);
    editor.heard(Some(" Too tight. ".into()), &mut tx);
    editor.listen(Listen::Transcribing, &mut tx);
    editor.heard(Some("Match the capsule.".into()), &mut tx);
    assert_eq!(editor.words, "Too tight. Match the capsule.");
    assert_eq!(editor.listen, Listen::Idle);

    editor.listen(Listen::Transcribing, &mut tx);
    editor.heard(None, &mut tx);
    assert_eq!(
        editor.words, "Too tight. Match the capsule.",
        "none keeps them"
    );
}

#[test]
fn escape_cancels_the_words_and_their_send_but_keeps_the_panel() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    let mut tx = Tx::default();
    editor.listen(Listen::Recording, &mut tx);
    let dest = Dest {
        session: "ses_a".into(),
        name: "Hex editor".into(),
        folder: None,
    };
    editor.deliver(Out::Send(dest.clone()), &mut tx);
    assert_eq!(editor.waiting, Some(dest), "the send waits for the words");

    assert!(on_key(&mut editor, &key(Key::Escape), &mut tx));
    assert!(editor.on, "the panel stays");
    assert_eq!(editor.listen, Listen::Idle);
    assert_eq!(editor.waiting, None, "and never sends");
    editor.heard(Some("late".into()), &mut tx);
    assert!(editor.words.is_empty(), "cancelled words never land");

    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(!editor.on, "the next Escape closes it");
}

#[test]
fn a_waiting_send_goes_once_the_words_land() {
    // No shot, so the send that goes stops before exporting anything.
    let mut editor = Editor {
        on: true,
        ..Editor::default()
    };
    let mut tx = Tx::default();
    editor.listen(Listen::Transcribing, &mut tx);
    editor.deliver(
        Out::Send(Dest {
            session: "ses_a".into(),
            name: "Hex editor".into(),
            folder: None,
        }),
        &mut tx,
    );
    assert!(editor.waiting.is_some());
    editor.heard(Some("Ship it.".into()), &mut tx);
    assert_eq!(editor.waiting, None);
    assert_eq!(editor.words, "Ship it.");
}

#[test]
fn the_words_row_grows_to_three_lines() {
    let one = words_height("", 700.0);
    assert!(one >= CHIP_H);
    assert_eq!(words_height("Too tight", 700.0), one);
    let more = words_height(WORDS, 400.0);
    assert!(more > one, "{more} > {one}");
    let most = words_height(&WORDS.repeat(20), 400.0);
    assert_eq!(
        most,
        words_height(&WORDS.repeat(40), 400.0),
        "at most three"
    );
    let editor = Editor {
        words: WORDS.repeat(20),
        ..Editor::still(shot([1440, 900], 2.0), [1470.0, 956.0])
    };
    let [.., ph] = editor.layout().panel;
    assert!(ph <= 956.0 - MARGIN, "{ph}: the panel still fits");
}

fn key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: rune::Mods::default(),
    }
}

/// The editor over a 960 × 640 display: a 1440 × 900 shot at 2× with an
/// arrow, a box, text, and a crop, then with the Send to… list open, then
/// with words said over it while a dictation still records, then a tiny
/// 60 × 30 crop grown to twice its points and a one-pixel strip, against
/// `tests/golden/screenshot-editor-*.png`. `HEX_UPDATE_GOLDENS=1` rewrites
/// them and `HEX_GOLDEN_RENDERS` also writes them there. Without a GPU
/// adapter it skips. Checked on Linux only, like every golden.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "goldens are checked on Linux")]
fn editor_goldens() {
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping screenshot editor golden: no GPU adapter");
        return;
    };
    const SCREEN: [f32; 2] = [960.0, 640.0];
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut misses = Vec::new();
    for (name, send, words, trim) in [
        ("marks", false, false, false),
        ("send", true, false, false),
        ("words", false, true, false),
        ("trim", false, false, true),
        ("failed", false, false, false),
        ("small", false, false, false),
        ("strip", false, false, false),
    ] {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let name = format!("screenshot-editor-{name}-{theme}");
            let mut editor = Editor::still(shot([1440, 900], 2.0), SCREEN);
            editor.tool = Tool::Arrow;
            editor.marks = vec![
                Mark::Box {
                    from: [300.0, 260.0],
                    to: [760.0, 520.0],
                },
                Mark::Arrow {
                    from: [1080.0, 770.0],
                    to: [790.0, 540.0],
                },
                Mark::Text {
                    at: [1096.0, 750.0],
                    text: "Too tight".into(),
                },
                // A solid block over the shot's white window, where the
                // fill has to read against what it hides.
                Mark::Redact {
                    from: [380.0, 590.0],
                    to: [700.0, 650.0],
                },
            ];
            editor.crop = Some([160.0, 120.0, 1180.0, 720.0]);
            if trim {
                editor.marks.clear();
                editor.crop = None;
                let mut recording = clip();
                recording.drag(clip::Handle::Start, 2_000);
                recording.drag(clip::Handle::End, 9_000);
                editor.clip = Some(recording);
            }
            if name.starts_with("screenshot-editor-failed") {
                editor.note = Some((tr("Couldn't draw your marks").into(), 0.0));
                editor.failed = Some(Out::Copy);
            }
            // A 60 × 30 crop at 2× shows upscaled to 60 × 30 points, with a
            // crop, so a tiny shot still reads and takes marks.
            if name.starts_with("screenshot-editor-small") {
                editor = Editor::still(shot([60, 30], 2.0), SCREEN);
                editor.tool = Tool::Crop;
                editor.crop = Some([6.0, 3.0, 48.0, 24.0]);
            }
            // Fitting the width would round the strip's height to zero.
            if name.starts_with("screenshot-editor-strip") {
                editor = Editor::still(shot([4096, 1], 2.0), SCREEN);
            } else if !trim {
                // One step of history, as drawing the marks leaves it: Undo
                // lights and Redo stays grey.
                let before = editor.snapshot();
                editor.push_undo(before);
            }
            if words {
                editor.words = WORDS.into();
                editor.listen = Listen::Recording;
            }
            if send {
                editor.send = Some(SendList {
                    query: "hex".into(),
                    sessions: Sessions::Ready(vec![
                        Dest {
                            session: "ses_a".into(),
                            name: "Hex editor".into(),
                            folder: Some("hex".into()),
                        },
                        Dest {
                            session: "ses_b".into(),
                            name: "Fix the picker crosshair".into(),
                            folder: Some("hex".into()),
                        },
                    ]),
                    selected: 0,
                });
            }
            let mut rt = crate::rune_ui::offscreen::runtime(
                editor,
                view::view,
                (SCREEN[0], SCREEN[1]),
                rune::Env {
                    system_dark: dark,
                    scale: 2.0,
                },
                rune::text::TextSystem::new(
                    rune_theme_opencode::FONTS,
                    rune_theme_opencode::FAMILIES,
                ),
            );
            let (w, h) = ((SCREEN[0] * 2.0) as u32, (SCREEN[1] * 2.0) as u32);
            let pixels = crate::rune_ui::offscreen::draw(&gpu, &mut rt, w, h);
            let path = folder.join(format!("{name}.png"));
            if let Err(miss) =
                crate::rune_ui::offscreen::compare_golden(&name, &path, w, h, &pixels)
            {
                misses.push(miss);
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}

/// `HEX_SCREENSHOT_FRAMES=<folder>` writes the editor opening over a 960 ×
/// 640 display, a box and an arrow drawn, words said over it, then
/// closing, at 60 fps, dark, to
/// `<folder>/editor/`. Without the variable or a GPU adapter it does
/// nothing.
#[test]
fn editor_frames() {
    let Some(folder) = std::env::var_os("HEX_SCREENSHOT_FRAMES") else {
        return;
    };
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        return;
    };
    const SCREEN: [f32; 2] = [960.0, 640.0];
    let out = PathBuf::from(folder).join("editor");
    std::fs::create_dir_all(&out).unwrap();
    let mut editor = Editor::still(shot([1440, 900], 2.0), SCREEN);
    editor.on = false;
    editor.tool = Tool::Box;
    let mut rt = crate::rune_ui::offscreen::runtime(
        editor,
        view::view,
        (SCREEN[0], SCREEN[1]),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    let (w, h) = ((SCREEN[0] * 2.0) as u32, (SCREEN[1] * 2.0) as u32);
    let mut renderer = crate::rune_ui::offscreen::renderer(&gpu.device);
    let target = crate::rune_ui::offscreen::target(&gpu.device, w, h);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let lerp = |a: [f32; 2], b: [f32; 2], t: f32| {
        let t = ease(t.clamp(0.0, 1.0));
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    };
    let drag = |rt: &mut rune::Runtime<Editor>, phase: Phase, at: [f32; 2]| {
        rt.update(move |s: &mut Editor, tx| {
            s.draw(phase, at);
            tx.animated();
        });
    };
    let (box_from, box_to) = ([300.0, 260.0], [760.0, 520.0]);
    let (arrow_from, arrow_to) = ([1100.0, 770.0], [790.0, 540.0]);
    for index in 0..=330usize {
        match index {
            10 => rt.update(|s: &mut Editor, tx| {
                s.on = true;
                tx.animated();
            }),
            50 => drag(&mut rt, Phase::Down, box_from),
            51..=80 => drag(
                &mut rt,
                Phase::Move,
                lerp(box_from, box_to, (index - 50) as f32 / 30.0),
            ),
            81 => drag(&mut rt, Phase::Up, box_to),
            100 => rt.update(|s: &mut Editor, tx| {
                s.pick(Tool::Arrow);
                tx.animated();
            }),
            115 => drag(&mut rt, Phase::Down, arrow_from),
            116..=140 => drag(
                &mut rt,
                Phase::Move,
                lerp(arrow_from, arrow_to, (index - 115) as f32 / 25.0),
            ),
            141 => drag(&mut rt, Phase::Up, arrow_to),
            160 => rt.update(|s: &mut Editor, tx| s.listen(Listen::Recording, tx)),
            220 => rt.update(|s: &mut Editor, tx| s.listen(Listen::Transcribing, tx)),
            240 => rt.update(|s: &mut Editor, tx| s.heard(Some(WORDS.into()), tx)),
            300 => rt.update(|s: &mut Editor, tx| s.close(tx)),
            _ => {}
        }
        rt.frame(1.0 / 60.0);
        let pixels = crate::rune_ui::offscreen::paint(&gpu, &mut renderer, &target, &mut rt);
        rune::render::write_png(&out.join(format!("{index:04}.png")), w, h, &pixels).unwrap();
    }
}

/// `HEX_SCREENSHOT_SNAPS=<folder>` writes the editor open on a recording,
/// light and dark: its bar's export size and estimate, the same bar while
/// a 1080p copy is 42% done, while a save to the path the save panel chose
/// is, and once it's saved.
#[test]
fn recording_editor_snapshots() {
    use crate::app_settings::ExportSize;
    use crate::rune_ui::offscreen;
    let Some(folder) = std::env::var_os("HEX_SCREENSHOT_SNAPS") else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping editor snapshots: no GPU adapter");
        return;
    };
    let size = (1280.0, 800.0);
    for (slug, export_size, exporting, note) in [
        ("editor-recording", ExportSize::Original, None, None),
        ("editor-recording-1080p", ExportSize::P1080, None, None),
        (
            "editor-recording-exporting",
            ExportSize::P1080,
            Some((Pressed::Copy, 0.42)),
            None,
        ),
        (
            "editor-recording-saving",
            ExportSize::P1080,
            Some((Pressed::Save, 0.42)),
            None,
        ),
        (
            "editor-recording-saved",
            ExportSize::P1080,
            None,
            Some("Saved"),
        ),
    ] {
        for dark in [false, true] {
            let mut recording = clip();
            recording.bytes = 93_000_000;
            recording.pixels = [2560, 1600];
            recording.drag(clip::Handle::Start, 1_200);
            recording.drag(clip::Handle::End, 9_800);
            recording.scrub(4_300);
            let editor = Editor {
                clip: Some(recording),
                screen: [size.0, size.1],
                on: true,
                export_size,
                exporting,
                note: note.map(|note| (tr(note).into(), 0.0)),
                ..Editor::default()
            };
            let env = rune::Env {
                system_dark: dark,
                scale: 2.0,
            };
            let text = rune::text::TextSystem::new(
                rune_theme_opencode::FONTS,
                rune_theme_opencode::FAMILIES,
            );
            let mut rt = offscreen::runtime(editor, view::view, size, env, text);
            let (w, h) = ((size.0 * 2.0) as u32, (size.1 * 2.0) as u32);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            let theme = if dark { "dark" } else { "light" };
            rune::render::write_png(&folder.join(format!("{slug}-{theme}.png")), w, h, &pixels)
                .unwrap();
        }
    }
}
