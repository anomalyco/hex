use super::*;

mod renders;
mod v11;

// Use the same fixture media on the Linux golden runner and in Mac previews.
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
#[path = "recording/snapshots.rs"]
mod recording_snapshots;

/// A mark from a tool and its point(s), with an explicit style.
pub(super) fn ink<const N: usize>(tool: Tool, points: [[f32; 2]; N], style: Style) -> Mark {
    let mut mark = Ink::new(tool, points[0], style);
    mark.points = points.to_vec();
    Mark::Ink(mark)
}

/// A text mark anchored at `at`, with an explicit style.
pub(super) fn text_ink(at: [f32; 2], text: &str, style: Style) -> Mark {
    let mut mark = Ink::new(Tool::Text, at, style);
    mark.text = text.to_owned();
    Mark::Ink(mark)
}

/// The export the editor currently describes, including its crop and dim.
fn export_of(editor: &Editor) -> Export {
    let shot = editor.shot.as_ref().expect("an open shot");
    Export {
        image: shot.image.clone(),
        rgba: shot.rgba.clone(),
        size: shot.size,
        scale: shot.scale,
        marks: editor.export_marks(),
        dim: editor.model.dim,
        crop: editor.crop,
    }
}

fn runtime(editor: Editor, screen: [f32; 2]) -> rune::Runtime<Editor> {
    crate::rune_ui::offscreen::runtime(
        editor,
        view::view,
        (screen[0], screen[1]),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    )
}

pub(super) fn element_rect(rt: &rune::Runtime<Editor>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

pub(super) fn button_rect(rt: &rune::Runtime<Editor>, label: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| e.role == "button" && e.label.as_deref() == Some(label))
        .map(|e| e.rect)
}

pub(super) fn close_rect(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.0)
}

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
fn upgrading_a_recording_keeps_live_words_that_arrived_first() {
    let mut recording = Clip::new(
        "/tmp/recording.mp4".into(),
        12_000,
        vec![(0, shot([800, 600], 2.0))],
        Vec::new(),
    );
    let arrived = vec![clip::Word {
        t0: 100,
        t1: 400,
        text: "Arrived".into(),
    }];
    recording.set_words(arrived.clone());
    let loaded = Clip::new(
        "/tmp/recording.mp4".into(),
        12_000,
        vec![(0, shot([800, 600], 1.0))],
        Vec::new(),
    );
    recording.upgrade(loaded);
    assert_eq!(recording.words, arrived);
    assert_eq!(recording.words_in_trim(), "Arrived");

    // A loaded clip with its own words still replaces an empty snapshot.
    let mut empty = Clip::new(
        "/tmp/recording.mp4".into(),
        12_000,
        vec![(0, shot([800, 600], 2.0))],
        Vec::new(),
    );
    let loaded_words = vec![clip::Word {
        t0: 0,
        t1: 100,
        text: "Final".into(),
    }];
    empty.upgrade(Clip::new(
        "/tmp/recording.mp4".into(),
        12_000,
        vec![(0, shot([800, 600], 1.0))],
        loaded_words.clone(),
    ));
    assert_eq!(empty.words, loaded_words);
}

#[test]
fn presented_callback_receives_the_open_result_once() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let presented = clip::shared_presented(Some(Box::new(move |result| {
        sink.lock().unwrap().push(result);
    })));
    clip::finish_presented(
        &presented,
        Err("the screenshot editor is unavailable".into()),
    );
    clip::finish_presented(&presented, Ok(()));
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [Err("the screenshot editor is unavailable".into())]
    );
}

#[test]
fn late_words_reach_only_the_matching_open_recording() {
    let mut editor = Editor {
        clip: Some(clip()),
        screen: [960.0, 640.0],
        on: true,
        ..Editor::default()
    };
    let arrived = vec![clip::Word {
        t0: 200,
        t1: 900,
        text: "Late".into(),
    }];
    assert!(
        !editor.set_recording_words(std::path::Path::new("/tmp/other.mp4"), arrived.clone()),
        "another movie is left alone"
    );
    assert!(
        editor
            .clip
            .as_ref()
            .unwrap()
            .words_in_trim()
            .contains("picker")
    );
    assert!(
        editor.set_recording_words(std::path::Path::new("/tmp/recording.mp4"), arrived.clone())
    );
    assert_eq!(editor.clip.as_ref().unwrap().words_in_trim(), "Late");
}

#[test]
fn recording_cards_take_late_words_only_for_their_movie() {
    let movie = std::path::PathBuf::from("/tmp/card-recording.mp4");
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(1, 1, vec![255; 4]);
    let shot = crate::rune_ui::screenshot_thumbnail::Shot {
        path: movie.clone(),
        image,
        size: [1, 1],
        full_size: Some([1, 1]),
        scale: 1.0,
        recording: Some(crate::rune_ui::screenshot_thumbnail::Recording {
            duration_ms: 4_000,
            bytes: None,
            has_audio: true,
            words: Vec::new(),
        }),
    };
    let mut cards = crate::rune_ui::screenshot_thumbnail::Cards::one(shot, false);
    let arrived = vec![clip::Word {
        t0: 100,
        t1: 400,
        text: "arrived".into(),
    }];
    assert!(!cards.update_recording_words(std::path::Path::new("/tmp/other.mp4"), arrived.clone()));
    assert!(
        cards
            .cards
            .first()
            .and_then(|card| card.shot.recording.as_ref())
            .is_some_and(|recording| recording.words.is_empty())
    );
    assert!(cards.update_recording_words(&movie, arrived.clone()));
    let card = cards.cards.first().unwrap();
    assert_eq!(card.shot.recording.as_ref().unwrap().words, arrived);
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
    assert_eq!(editor.active_tool(), Tool::Arrow, "v11 opens on Arrow");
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
        assert!(!on_key(&mut editor, &key(Key::Text("p".into())), &mut tx));
        assert_eq!(editor.active_tool(), Tool::Arrow);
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
fn finishing_a_close_during_the_leave_fade_releases_open_media() {
    let guard = Arc::new(());
    let weak = Arc::downgrade(&guard);
    let mut recording = clip();
    recording.guard = Some(guard);
    let mut editor = Editor::default();
    editor.load_clip(recording, [960.0, 640.0]);
    let mut tx = Tx::default();
    editor.close(&mut tx);
    assert!(editor.leaving.is_some() && editor.clip.is_some() && !editor.on);
    editor.finish_close();
    assert!(editor.leaving.is_none());
    assert!(editor.clip.is_none());
    assert!(weak.upgrade().is_none(), "the recording lease is released");

    let mut still = Editor::still(shot([64, 48], 2.0), [960.0, 640.0]);
    still.pending_shot = Some(shot([64, 48], 2.0));
    still.export_in_flight = true;
    still.finish_close();
    assert!(still.shot.is_none() && still.pending_shot.is_none());
    assert!(!still.on && !still.export_in_flight);

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut recording = v15_editor();
        recording.close(&mut tx);
        assert!(recording.recording.is_some());
        recording.finish_close();
        assert!(recording.recording.is_none() && recording.clip.is_none());
    }
}

#[test]
fn stale_still_export_completions_are_ignored_after_the_open_shot_changes() {
    let mut editor = Editor::still(shot([64, 48], 2.0), [960.0, 640.0]);
    editor.generation = 2;
    let mut tx = Tx::default();
    editor.note_if(1, "Copied".into(), &mut tx);
    editor.failed_if(1, "Couldn't copy".into(), Out::Copy, &mut tx);
    assert!(
        editor.note.is_none() && editor.failed.is_none(),
        "a stale shot A completion never lands on shot B"
    );
    editor.note_if(2, "Copied".into(), &mut tx);
    assert_eq!(
        editor.note.as_ref().map(|(note, _)| note.as_str()),
        Some("Copied")
    );
    editor.failed_if(2, "Couldn't copy".into(), Out::Copy, &mut tx);
    assert!(matches!(editor.failed, Some(Out::Copy)));
}

#[test]
fn legacy_clip_export_at_original_size_blocks_overlapping_exports() {
    let mut editor = Editor {
        clip: Some(clip()),
        export_size: crate::app_settings::ExportSize::Original,
        screen: [960.0, 640.0],
        on: true,
        ..Editor::default()
    };
    let mut tx = Tx::default();
    editor.export_in_flight = true;
    editor.deliver(Out::Send(send_target()), &mut tx);
    assert!(editor.note.is_none(), "the overlapping export never starts");
    assert!(editor.export_in_flight && editor.busy_closing());
    editor.export_succeeded(&Out::Copy, false, &mut tx);
    assert!(!editor.export_in_flight && editor.exporting.is_none());
}

#[test]
fn tiny_shots_keep_their_handle_clearance_from_collapsing_crop() {
    let mut editor = Editor::still(shot([60, 30], 2.0), [960.0, 640.0]);
    editor.pick(Tool::Crop);
    let layout = editor.layout();
    assert!(layout.crop_pad > 0.0);
    assert!(layout.image[2] >= 30.0, "width kept: {:?}", layout.image);
    assert!(layout.image[3] >= 15.0, "height kept: {:?}", layout.image);
    let mut rt = runtime(editor, [960.0, 640.0]);
    rt.frame(0.0);
    let panel = element_rect(&rt, "panel").expect("panel");
    let overlay = element_rect(&rt, "crop-overlay").expect("crop overlay");
    assert!(overlay[1] >= panel[1] + TOOLS_H + GAP - 0.5);
    assert!(overlay[1] + overlay[3] <= panel[1] + panel[3] + 0.5);
    assert!(overlay[0] >= panel[0] - 0.5 && overlay[0] + overlay[2] <= panel[0] + panel[2] + 0.5);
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
    assert!(w >= 720.0 + 2.0 * PAD, "{w} holds the shot");
    assert!(w <= 1470.0 - 2.0 * MARGIN, "{w} stays on screen");
    assert!(h <= 956.0 - 2.0 * MARGIN, "{h} stays on screen");
    assert_eq!(layout.options[3], OPTIONS_H);
    assert_eq!(layout.options[2], toolbar::options_width(&editor));
    assert_eq!(layout.image[0], ((w - 720.0) / 2.0).round());
    assert!(
        layout.image[1] >= TOOLS_H + GAP,
        "canvas sits below the toolbar"
    );
    assert_eq!(
        h,
        layout.image[1] + layout.image[3] + GAP + PAD,
        "no words row to show"
    );
    assert_eq!(layout.words[3], 0.0, "no words row to show");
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
    assert!(layout.panel[2] >= MIN_W, "the toolbar always fits");
    assert_eq!(
        layout.image[0],
        ((layout.panel[2] - layout.image[2]) / 2.0f32).round(),
        "the shot centres, grown to twice its 100 points"
    );
}

#[test]
fn one_pixel_strips_keep_a_centered_nonempty_canvas() {
    let screen = [960.0, 640.0];
    let room_w = screen[0] - 2.0 * (MARGIN + PAD);
    let horizontal = Editor::still(shot([4096, 1], 2.0), screen).layout();
    assert_eq!(horizontal.image[2], room_w);
    assert_eq!(horizontal.image[3], 1.0);
    let vertical = Editor::still(shot([1, 4096], 2.0), screen).layout();
    assert_eq!(vertical.image[2], 1.0);
    assert!(vertical.image[3] > 100.0, "{}", vertical.image[3]);
    let square = Editor::still(shot([1, 1], 2.0), screen).layout();
    assert_eq!(square.image[2..], [1.0, 1.0]);
    for layout in [horizontal, vertical, square] {
        let [x, _, w, h] = layout.image;
        let [px, py, pw, ph] = layout.panel;
        assert_eq!(x, ((pw - w) * 0.5).round());
        assert!(px >= 0.0 && py >= 0.0);
        assert!(px + pw <= screen[0] + 0.5 && py + ph <= screen[1] + 0.5);
        assert!(w <= pw - 2.0 * PAD + 0.5 && h <= ph - 2.0 * PAD + 0.5);
        assert_eq!(layout.words[3], 0.0);
        assert_eq!(ph, layout.image[1] + h + GAP + PAD);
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
fn a11y_node(
    node: &rune::rune_json::Value,
    field: &str,
    value: &str,
) -> Option<rune::rune_json::Value> {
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
    let disabled = |node: &rune::rune_json::Value| {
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
        s.commit_mark(ink(
            Tool::Box,
            [[10.0, 10.0], [40.0, 40.0]],
            Style::default(),
        ));
    });
    rt.frame(1.0 / 60.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(!disabled(&find(&rt, "undo")), "one step to take back");
    assert!(disabled(&find(&rt, "redo")), "nothing to redo yet");
}

#[test]
fn v11_undo_and_redo_render_with_the_ghost_muted_icon_ink() {
    const SCREEN: [f32; 2] = [1920.0, 1080.0];
    let editor = Editor::still(shot([1440, 900], 1.0), SCREEN);
    assert!(editor.layout().show_history);
    use crate::rune_ui::controls::Paint;
    let mut rt = runtime(editor, SCREEN);
    rt.frame(0.0);
    let nodes = rt.elements();
    let expected = Paint::new(true, 2.0).k.c.icon_muted;
    for key in ["undo", "redo"] {
        let root = nodes
            .iter()
            .position(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"));
        let color = nodes
            .iter()
            .find_map(|e| {
                let mut parent = e.parent;
                while let Some(index) = parent {
                    if index == root {
                        return e.text_color;
                    }
                    parent = nodes.get(index).and_then(|node| node.parent);
                }
                None
            })
            .unwrap_or_else(|| panic!("missing glyph for {key}"));
        assert_eq!(color, expected, "{key} should be GhostMuted");
    }
}

#[test]
fn wide_toolbar_places_options_history_and_actions_on_one_row_without_overlap() {
    use crate::rune_ui::controls::METRICS;
    const SCREEN: [f32; 2] = [1920.0, 1080.0];
    let editor = Editor::still(shot([1440, 900], 1.0), SCREEN);
    let options_width = toolbar::options_width(&editor);
    assert!(
        toolbar::has_options(&editor),
        "Arrow has contextual controls"
    );
    assert!(options_width > 0.0);
    let layout = editor.layout();
    assert_eq!(layout.fit, 1.0, "wide 1440pt shot at scale 1 fits");
    assert_eq!(layout.image[2..], [1440.0, 900.0]);
    assert_eq!(layout.options[3], OPTIONS_H);
    assert_eq!(layout.options[2], options_width);

    let mut rt = runtime(editor, SCREEN);
    rt.frame(0.0);
    let rect = |key: &str| element_rect(&rt, key).unwrap_or_else(|| panic!("no {key}"));
    let button =
        |label: &str| button_rect(&rt, label).unwrap_or_else(|| panic!("no button {label}"));
    let panel = rect("panel");
    let toolbar_center = panel[1] + TOOLS_H * 0.5;
    let last_tool = rect("tool-C");
    let options = rect("annotation-options");
    assert!(
        close_rect(
            options,
            [
                panel[0] + layout.options[0],
                panel[1] + layout.options[1],
                layout.options[2],
                layout.options[3],
            ]
        ),
        "rendered options use Layout.options actual position and size: {options:?} / {layout:?}"
    );
    assert!(
        last_tool[0] + last_tool[2] <= options[0] + 0.5,
        "options sit right of the last tool: {last_tool:?} / {options:?}"
    );
    let history = [rect("undo"), rect("redo")];
    let actions = [rect("send-to"), button(tr("Copy")), rect("markup-more")];
    let mut row = vec![rect("markup-tools"), options];
    row.extend(history);
    row.extend(actions);
    for r in &row {
        assert!(
            (r[1] + r[3] * 0.5 - toolbar_center).abs() <= 1.5,
            "toolbar control is on one row: {r:?}, center {toolbar_center}"
        );
        assert!(
            r[0] >= panel[0] - 0.5 && r[0] + r[2] <= panel[0] + panel[2] + 0.5,
            "control within panel width: {r:?}"
        );
    }
    for pair in row.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(
            b[0] >= a[0] + a[2] - 0.5,
            "controls overlap or are out of order: {a:?} then {b:?}"
        );
    }
    let toggle = rect("annotation-comment");
    assert!(
        toggle[0] >= options[0] - 0.5 && toggle[0] + toggle[2] <= options[0] + options[2] + 0.5,
        "Comment on arrows switch fits inside Arrow options: {toggle:?} / {options:?}"
    );
    assert!(
        (toggle[1] + toggle[3] * 0.5 - toolbar_center).abs() <= 1.5,
        "Comment on arrows switch stays on the toolbar row: {toggle:?}"
    );
    for key in [
        "tool-V",
        "tool-P",
        "tool-L",
        "tool-A",
        "tool-B",
        "tool-H",
        "tool-S",
        "tool-R",
        "tool-T",
        "tool-C",
        "undo",
        "redo",
        "send-to",
        "markup-more",
    ] {
        let [_, _, _, height] = rect(key);
        assert!(
            (24.0..=METRICS.row_h_compact + 0.01).contains(&height),
            "{key} is compact: {height}"
        );
    }
    let more = rect("markup-more");
    assert!(
        ((panel[0] + panel[2] - PAD) - (more[0] + more[2])).abs() <= 1.0,
        "More stays at the right padding edge: {more:?} in {panel:?}"
    );
}

#[test]
fn crop_offers_options_while_empty_select_reserves_no_options_row() {
    const SCREEN: [f32; 2] = [1920.0, 1080.0];
    let arrow = Editor::still(shot([1440, 900], 1.0), SCREEN);
    let baseline = arrow.layout();
    assert!(toolbar::has_options(&arrow));
    assert_eq!(baseline.options[3], OPTIONS_H);
    assert_eq!(baseline.options[2], toolbar::options_width(&arrow));

    let mut crop = Editor::still(shot([1440, 900], 1.0), SCREEN);
    crop.pick(Tool::Crop);
    assert!(toolbar::has_options(&crop), "Crop shows Reset and Done");
    let crop_width = toolbar::options_width(&crop);
    assert!(crop_width > 0.0);
    let crop_layout = crop.layout();
    assert_eq!(
        crop_layout.options[3], OPTIONS_H,
        "Crop keeps its options row"
    );
    assert_eq!(crop_layout.options[2], crop_width);
    assert_eq!(crop_layout.bar_h, TOOLS_H, "wide Crop stays on one row");
    assert!(crop_layout.crop_pad > 0.0, "Crop reserves handle clearance");
    assert_eq!(
        crop_layout.image[1],
        crop_layout.bar_h + GAP + crop_layout.crop_pad,
        "canvas clears the toolbar and crop handles"
    );
    let mut rt = runtime(crop, SCREEN);
    rt.frame(0.0);
    let panel = element_rect(&rt, "panel").expect("panel");
    let options = element_rect(&rt, "annotation-options").expect("crop options");
    assert!(close_rect(
        options,
        [
            panel[0] + crop_layout.options[0],
            panel[1] + crop_layout.options[1],
            crop_layout.options[2],
            crop_layout.options[3],
        ]
    ));
    assert!(element_rect(&rt, "crop-reset").is_some());
    assert!(element_rect(&rt, "crop-done").is_some());
    assert!(element_rect(&rt, "markup-tools").is_some());
    assert!(element_rect(&rt, "markup-actions").is_some());

    let mut select = Editor::still(shot([1440, 900], 1.0), SCREEN);
    select.pick(Tool::Select);
    assert!(
        !toolbar::has_options(&select),
        "empty Select has no controls"
    );
    assert_eq!(toolbar::options_width(&select), 0.0);
    let select_layout = select.layout();
    assert_eq!(
        select_layout.options[3], 0.0,
        "Select reserves no empty row"
    );
    assert_eq!(select_layout.bar_h, TOOLS_H);
    assert_eq!(
        select_layout.image[1],
        select_layout.bar_h + GAP,
        "canvas follows the actual toolbar height"
    );
    assert_eq!(select_layout.image[1], baseline.image[1]);
    let mut rt = runtime(select, SCREEN);
    rt.frame(0.0);
    assert!(element_rect(&rt, "annotation-options").is_none());
    assert!(element_rect(&rt, "markup-tools").is_some());

    let mut selected = Editor::still(shot([1440, 900], 1.0), SCREEN);
    selected.commit_mark(ink(
        Tool::Box,
        [[40.0, 40.0], [300.0, 220.0]],
        Style::default(),
    ));
    selected.pick(Tool::Select);
    selected.select_mark(Some(0));
    assert!(
        toolbar::has_options(&selected),
        "Select borrows the selected shape's controls"
    );
    let width = toolbar::options_width(&selected);
    assert!(width > 0.0);
    let selected_layout = selected.layout();
    assert_eq!(selected_layout.options[3], OPTIONS_H);
    assert_eq!(selected_layout.options[2], width);
    assert_eq!(selected_layout.image[1], selected_layout.bar_h + GAP);
    let mut rt = runtime(selected, SCREEN);
    rt.frame(0.0);
    let panel = element_rect(&rt, "panel").expect("panel");
    let options = element_rect(&rt, "annotation-options").expect("options");
    assert!(close_rect(
        options,
        [
            panel[0] + selected_layout.options[0],
            panel[1] + selected_layout.options[1],
            selected_layout.options[2],
            selected_layout.options[3],
        ]
    ));
    let last_tool = element_rect(&rt, "tool-C").expect("last tool");
    assert!(
        last_tool[0] + last_tool[2] <= options[0] + 0.5,
        "options sit right of the last tool: {last_tool:?} / {options:?}"
    );
}

#[test]
fn narrow_toolbar_fits_without_clipping_and_without_fixed_rows() {
    for screen in [[600.0, 640.0], [MIN_W, 640.0]] {
        for tool in [Tool::Text, Tool::Highlight] {
            let mut editor = Editor::still(shot([800, 600], 2.0), screen);
            editor.pick(tool);
            let width = toolbar::options_width(&editor);
            assert!(toolbar::has_options(&editor));
            assert!(width > 0.0);
            let layout = editor.layout();
            let [px, py, pw, ph] = layout.panel;
            assert!(
                px >= -0.5 && py >= -0.5,
                "{screen:?} {tool:?}: {:?}",
                layout.panel
            );
            assert!(
                px + pw <= screen[0] + 0.5 && py + ph <= screen[1] + 0.5,
                "{screen:?} {tool:?}: {:?}",
                layout.panel
            );
            assert_eq!(layout.options[3], OPTIONS_H, "{screen:?} {tool:?}");
            assert!(
                layout.options[2] <= width,
                "{screen:?} {tool:?}: {:?}",
                layout.options
            );
            assert!(
                layout.options[0] >= PAD - 0.5
                    && layout.options[0] + layout.options[2] <= pw - PAD + 0.5,
                "{screen:?} {tool:?} options overflow: {:?}",
                layout.options
            );
            assert_eq!(layout.bar_h, TOOLS_H, "{screen:?} {tool:?}");
            assert!(
                layout.options[1] >= PAD - 0.5
                    && layout.options[1] + layout.options[3] <= ph - PAD + 0.5,
                "{screen:?} {tool:?} options overflow: {:?}",
                layout.options
            );
            assert_eq!(
                layout.panel[3],
                layout.image[1] + layout.image[3] + GAP + PAD,
                "{screen:?} {tool:?} trailing space"
            );

            let mut rt = runtime(editor, screen);
            rt.frame(0.0);
            let panel = element_rect(&rt, "panel").expect("panel");
            let options = element_rect(&rt, "annotation-options").expect("options");
            assert!(
                close_rect(
                    options,
                    [
                        panel[0] + layout.options[0],
                        panel[1] + layout.options[1],
                        layout.options[2],
                        layout.options[3],
                    ]
                ),
                "{screen:?} {tool:?}: {options:?} vs {:?}",
                layout.options
            );
            let mut controls = vec![options];
            for key in [
                "tool-V",
                "tool-P",
                "tool-L",
                "tool-A",
                "tool-B",
                "tool-H",
                "tool-S",
                "tool-R",
                "tool-T",
                "tool-C",
                "markup-more",
            ] {
                controls.push(
                    element_rect(&rt, key)
                        .unwrap_or_else(|| panic!("missing {key} for {screen:?} {tool:?}")),
                );
            }
            for key in ["undo", "redo", "send-to"] {
                if let Some(rect) = element_rect(&rt, key) {
                    controls.push(rect);
                }
            }
            controls.push(
                button_rect(&rt, tr("Copy"))
                    .unwrap_or_else(|| panic!("missing Copy for {screen:?} {tool:?}")),
            );
            for r in &controls {
                assert!(r[2] > 0.0 && r[3] > 0.0, "{screen:?} {tool:?}: {r:?}");
                assert!(
                    r[0] >= panel[0] - 0.5 && r[0] + r[2] <= panel[0] + panel[2] + 0.5,
                    "horizontal clipping {screen:?} {tool:?}: {r:?} in {panel:?}"
                );
                assert!(
                    r[1] >= panel[1] - 0.5 && r[1] + r[3] <= panel[1] + panel[3] + 0.5,
                    "vertical clipping {screen:?} {tool:?}: {r:?} in {panel:?}"
                );
            }
            for i in 0..controls.len() {
                for j in i + 1..controls.len() {
                    let (a, b) = (controls[i], controls[j]);
                    let overlap_w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
                    let overlap_h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
                    assert!(
                        overlap_w <= 0.5 || overlap_h <= 0.5,
                        "controls overlap for {screen:?} {tool:?}: {a:?} / {b:?}"
                    );
                }
            }
        }
    }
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
    assert_eq!(editor.active_tool(), Tool::Arrow, "v11 opens on Arrow");
    editor.pick(Tool::Pen);
    editor.draw(Phase::Down, [10.0, 10.0]);
    editor.draw(Phase::Move, [40.0, 30.0]);
    editor.draw(Phase::Up, [40.0, 30.0]);
    assert!(matches!(
        editor.marks.as_slice(),
        [Mark::Ink(mark)]
            if mark.tool == Tool::Pen
                && mark.points.len() >= 2
                && mark.points.first() == Some(&[10.0, 10.0])
                && mark.points.last() == Some(&[40.0, 30.0])
    ));

    editor.pick(Tool::Arrow);
    let arrow_style = editor.active_style();
    editor.draw(Phase::Down, [100.0, 100.0]);
    editor.draw(Phase::Move, [102.0, 101.0]);
    editor.draw(Phase::Up, [102.0, 101.0]);
    assert_eq!(editor.marks.len(), 1, "a click draws no arrow");
    editor.draw(Phase::Down, [100.0, 100.0]);
    editor.draw(Phase::Move, [900.0, 300.0]);
    editor.draw(Phase::Up, [900.0, 300.0]);
    let arrow = ink(Tool::Arrow, [[100.0, 100.0], [800.0, 300.0]], arrow_style);
    assert_eq!(
        editor.marks.last(),
        Some(&arrow),
        "a drag past the shot's edge stops at it"
    );

    editor.pick(Tool::Crop);
    editor.draw(Phase::Down, [800.0, 600.0]);
    editor.draw(Phase::Move, [450.0, 360.0]);
    assert!(editor.gesture.is_some());
    assert!(
        editor.cropping.is_none(),
        "v11 Crop drags the frame, not a crop box"
    );
    assert_eq!(
        editor.viewport(),
        [0.0, 0.0, 800.0, 600.0],
        "Crop edits the full source while dragging"
    );
    editor.draw(Phase::Up, [450.0, 360.0]);
    assert_eq!(editor.crop, Some([0.0, 0.0, 450.0, 360.0]));
    assert_eq!(editor.active_tool(), Tool::Crop, "releasing stays in Crop");
    assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
    editor.apply_crop();
    assert_eq!(editor.active_tool(), Tool::Select);
    assert_eq!(editor.viewport(), [0.0, 0.0, 450.0, 360.0]);
    editor.pick(Tool::Crop);
    assert_eq!(
        editor.viewport(),
        [0.0, 0.0, 800.0, 600.0],
        "re-entering Crop shows the full source again"
    );
    editor.reset_crop();
    assert_eq!(editor.crop, None, "Reset clears the crop");
    assert_eq!(
        editor.active_tool(),
        Tool::Crop,
        "a crop reset stays in Crop"
    );
    assert_eq!(editor.effective_crop(), [0.0, 0.0, 800.0, 600.0]);
}

#[test]
fn crop_drag_applies_viewport_and_exports_pixels_through_undo_and_redo() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
    assert_eq!(export_of(&editor).crop, None);

    editor.pick(Tool::Crop);
    editor.draw(Phase::Down, [0.0, 0.0]);
    editor.draw(Phase::Move, [50.0, 60.0]);
    assert_eq!(
        editor.viewport(),
        [0.0, 0.0, 800.0, 600.0],
        "the live crop still shows the whole shot"
    );
    editor.draw(Phase::Up, [50.0, 60.0]);
    assert_eq!(editor.crop, Some([50.0, 60.0, 750.0, 540.0]));
    assert_eq!(editor.active_tool(), Tool::Crop, "releasing stays in Crop");
    assert_eq!(editor.selected_index(), None);
    assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
    editor.apply_crop();
    assert_eq!(editor.active_tool(), Tool::Select);
    assert_eq!(editor.selected_index(), None);
    assert_eq!(editor.viewport(), [50.0, 60.0, 750.0, 540.0]);

    let layout = editor.layout();
    assert_eq!(layout.options[3], 0.0, "Select has no empty options row");
    assert_eq!(
        layout.image[2..],
        [375.0, 270.0],
        "the visible shot fits the cropped viewport at its native 2x points"
    );

    let shot_rgba = editor.shot.as_ref().unwrap().rgba.clone();
    let cropped = export::decode_bytes(&export_of(&editor).png().unwrap()).unwrap();
    assert_eq!(cropped.size, [750, 540]);
    assert_eq!(
        &cropped.rgba[..4],
        &shot_rgba[(60 * 800 + 50) * 4..(60 * 800 + 50) * 4 + 4]
    );

    editor.undo();
    assert_eq!(editor.crop, None, "undo removes the crop");
    assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
    let restored = export::decode_bytes(&export_of(&editor).png().unwrap()).unwrap();
    assert_eq!(restored.size, [800, 600]);
    assert_eq!(&restored.rgba[..4], &shot_rgba[..4]);

    editor.redo();
    assert_eq!(editor.crop, Some([50.0, 60.0, 750.0, 540.0]));
    assert_eq!(editor.viewport(), [50.0, 60.0, 750.0, 540.0]);
    let redone = export::decode_bytes(&export_of(&editor).png().unwrap()).unwrap();
    assert_eq!(redone.size, [750, 540]);
    assert_eq!(&redone.rgba[..4], &cropped.rgba[..4]);

    let mut rt = runtime(editor, [1470.0, 956.0]);
    rt.frame(0.0);
    let rect = |rt: &rune::Runtime<Editor>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no {key}"))
            .rect
    };
    let panel = rect(&rt, "panel");
    let shot = rect(&rt, "shot");
    let source = rect(&rt, "crop-source");
    assert!(
        ((shot[0] - (panel[0] + layout.image[0])).abs()) <= 1.0
            && ((shot[1] - (panel[1] + layout.image[1])).abs()) <= 1.0,
        "visible shot sits at the layout image rect"
    );
    assert_eq!((shot[2], shot[3]), (375.0, 270.0), "clipped viewport");
    assert_eq!(
        (source[2], source[3]),
        (400.0, 300.0),
        "full source content"
    );
    assert!(((source[0] - (shot[0] - 50.0 * layout.fit)).abs()) <= 1.0);
    assert!(((source[1] - (shot[1] - 60.0 * layout.fit)).abs()) <= 1.0);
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
    editor.pick(Tool::Box);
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
fn text_is_typed_where_it_was_clicked_and_enter_or_escape_commits_nonempty() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    let mut tx = Tx::default();
    editor.pick(Tool::Text);
    let at = [100.0, 200.0];
    editor.draw(Phase::Down, at);
    editor.draw(Phase::Up, at);
    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(editor.on, "Escape ends an empty draft without closing");
    assert!(editor.typing.is_none(), "Escape discards the empty draft");
    assert!(editor.marks.is_empty(), "an empty draft leaves no mark");
    assert_eq!(editor.tool, Tool::Text, "Text tool stays selected");

    editor.draw(Phase::Down, at);
    editor.draw(Phase::Up, at);
    for typed in ["H", "i", "!"] {
        assert!(on_key(&mut editor, &key(Key::Text(typed.into())), &mut tx));
    }
    on_key(&mut editor, &key(Key::Backspace), &mut tx);
    assert_eq!(editor.typing.as_ref().map(|(_, t)| t.as_str()), Some("Hi"));
    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(editor.on, "Escape commits the text without closing");
    assert!(editor.typing.is_none());
    assert_eq!(editor.tool, Tool::Text, "Text tool stays selected");
    assert!(matches!(
        editor.marks.as_slice(),
        [Mark::Ink(mark)] if mark.tool == Tool::Text && mark.text == "Hi"
    ));

    let second = [100.0, 300.0];
    editor.draw(Phase::Down, second);
    editor.draw(Phase::Up, second);
    for typed in ["O", "k"] {
        assert!(on_key(&mut editor, &key(Key::Text(typed.into())), &mut tx));
    }
    on_key(&mut editor, &key(Key::Enter), &mut tx);
    let [Mark::Ink(first), Mark::Ink(mark)] = editor.marks.as_slice() else {
        panic!("expected two text marks");
    };
    assert_eq!(first.points[0][0], at[0], "typed where it was clicked");
    assert_eq!(mark.text, "Ok");
    assert_eq!(mark.points[0][0], second[0], "typed where it was clicked");
    assert!(
        (mark.points[0][1] - second[1]).abs() <= 40.0,
        "anchored near the clicked line: {:?}",
        mark.points[0]
    );
    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(editor.on, "Escape deselects the committed text");
    assert_eq!(editor.selected_index(), None);
    on_key(&mut editor, &key(Key::Escape), &mut tx);
    assert!(!editor.on, "the next closes the editor");
}

#[test]
fn undo_takes_back_the_last_mark_then_the_crop() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
    let mut tx = Tx::default();
    editor.pick(Tool::Crop);
    editor.draw(Phase::Down, [800.0, 600.0]);
    editor.draw(Phase::Move, [100.0, 100.0]);
    editor.draw(Phase::Up, [100.0, 100.0]);
    assert_eq!(editor.crop, Some([0.0, 0.0, 100.0, 100.0]));
    assert_eq!(editor.active_tool(), Tool::Crop);
    editor.apply_crop();
    assert_eq!(editor.active_tool(), Tool::Select);
    editor.pick(Tool::Box);
    editor.draw(Phase::Down, [0.0, 0.0]);
    editor.draw(Phase::Move, [50.0, 50.0]);
    editor.draw(Phase::Up, [50.0, 50.0]);
    assert_eq!(editor.marks.len(), 1);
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
        dim: 0,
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
            ink(
                Tool::Box,
                [[100.0, 100.0], [300.0, 200.0]],
                Style::default(),
            ),
            ink(
                Tool::Redact,
                [[120.0, 90.0], [160.0, 130.0]],
                Style::default(),
            ),
        ],
        dim: 0,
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
        marks: vec![ink(
            Tool::Box,
            [[10.0, 0.0], [200.0, 2.0]],
            Style::default(),
        )],
        dim: 0,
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

#[test]
fn native_window_bounds_popups_to_window_and_uses_initial_chrome_insets() {
    let mut editor = Editor::still(shot([400, 120], 2.0), [1440.0, 900.0]);
    let (_, window) = rune::App::new(rune::AppSpec::new(
        "test",
        (100.0, 100.0),
        || (),
        |_, _| rune::el(),
    ))
    .window(rune::WindowSpec::new(
        "test-editor",
        rune::AppSpec::new("test", (100.0, 100.0), Editor::default, view::view),
    ));
    editor.window = Some(window);
    let insets = editor.effective_chrome_insets();
    #[cfg(target_os = "macos")]
    assert!(
        insets.leading > 0.0,
        "macOS reserves traffic-light width before frame 0"
    );
    let layout = editor.layout_with(insets);
    assert_eq!(layout.panel[0], 0.0);
    assert_eq!(layout.panel[1], 0.0);
    assert_eq!(
        editor.popup_bounds(&layout),
        [layout.panel[2], layout.panel[3]],
        "popups measure the native window rather than the whole display"
    );
    // Open the Color picker on a shallow native window and confirm the menu stays inside the window.
    let mut rt = runtime(editor, [layout.panel[2], layout.panel[3]]);
    rt.set_chrome_insets(insets);
    rt.frame(0.0);
    rt.click("annotation-color");
    rt.settle_all();
    rt.frame(0.0);
    let menu = element_rect(&rt, "annotation-popup").expect("color menu");
    assert!(
        menu[1] + menu[3] <= layout.panel[3] + 1.0,
        "menu {menu:?} must fit inside window height {}",
        layout.panel[3]
    );
}

#[test]
fn toolbar_keeps_chrome_insets_during_canvas_drags() {
    let open = |insets: rune::ChromeInsets| {
        // Narrow shot on a wide screen so panel width clamps to MARKUP_W + chrome_extra.
        let mut editor = Editor::still(shot([600, 400], 2.0), [1600.0, 1000.0]);
        let (_, window) = rune::App::new(rune::AppSpec::new(
            "test",
            (100.0, 100.0),
            || (),
            |_, _| rune::el(),
        ))
        .window(rune::WindowSpec::new(
            "test-editor",
            rune::AppSpec::new("test", (100.0, 100.0), Editor::default, view::view),
        ));
        editor.window = Some(window);
        editor.pick(Tool::Arrow);
        let layout = editor.layout_with(insets);
        let mut rt = runtime(editor, [layout.panel[2], layout.panel[3]]);
        rt.set_chrome_insets(insets);
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        rt
    };
    let shot_point = |rt: &rune::Runtime<Editor>, insets: rune::ChromeInsets, pt: [f32; 2]| {
        let layout = rt.state.layout_with(insets);
        let [vx, vy, ..] = rt.state.viewport();
        [
            layout.panel[0] + layout.image[0] + (pt[0] - vx) * layout.fit,
            layout.panel[1] + layout.image[1] + (pt[1] - vy) * layout.fit,
        ]
    };

    // Leading inset (macOS traffic lights).
    let mut mac = rune::ChromeInsets::default();
    mac.leading = 78.0;
    mac.height = TOOLS_H;
    let expected_left = mac.leading + topbar::CHROME_GAP;
    let mut rt = open(mac);
    let idle_panel = element_rect(&rt, "panel").expect("panel");
    let idle_tools = element_rect(&rt, "markup-tools").expect("markup-tools");
    let idle_options = element_rect(&rt, "annotation-options").expect("annotation-options");
    assert_eq!(idle_panel[2], MARKUP_W + (expected_left - PAD));

    let assert_leading = |rt: &rune::Runtime<Editor>, stage: &str| {
        let panel = element_rect(rt, "panel").expect("panel");
        let tools = element_rect(rt, "markup-tools").expect("markup-tools");
        assert!(
            tools[0] >= expected_left,
            "{stage}: markup-tools x={} overlaps leading inset {expected_left}",
            tools[0]
        );
        assert_eq!(tools[0], idle_tools[0], "{stage}: markup-tools shifted");
        assert_eq!(panel[2], idle_panel[2], "{stage}: panel width changed");
        if let Some(options) = element_rect(rt, "annotation-options") {
            assert!(
                options[0] >= expected_left,
                "{stage}: annotation-options x={} overlaps leading inset {expected_left}",
                options[0]
            );
            assert_eq!(
                options[0], idle_options[0],
                "{stage}: annotation-options shifted"
            );
        }
        assert_eq!(
            rt.state.layout().bar_left,
            expected_left,
            "{stage}: layout().bar_left dropped chrome inset"
        );
    };

    assert_leading(&rt, "idle");

    // Mid-drag drawing an arrow.
    let arrow_from = shot_point(&rt, mac, [100.0, 100.0]);
    let arrow_to = shot_point(&rt, mac, [400.0, 260.0]);
    rt.pointer_move(arrow_from[0], arrow_from[1]);
    rt.frame(0.0);
    rt.pointer_down(arrow_from[0], arrow_from[1]);
    rt.frame(0.0);
    rt.pointer_move(arrow_to[0], arrow_to[1]);
    rt.frame(0.0);
    assert!(rt.state.gesture.is_some(), "arrow drag should be active");
    assert_leading(&rt, "arrow mid-drag");

    // Calling layout_with with different insets mid-drag must not reuse or
    // poison the cached layout for the next frame's chrome insets.
    assert_eq!(
        rt.state.layout_with(rune::ChromeInsets::default()).bar_left,
        PAD
    );
    rt.update(|_, _| {});
    rt.frame(0.0);
    assert_leading(&rt, "arrow mid-drag after zero-inset query");

    // After pointer up.
    rt.pointer_up(arrow_to[0], arrow_to[1]);
    rt.frame(0.0);
    assert!(rt.state.gesture.is_none(), "arrow drag should finish");
    assert_eq!(rt.state.marks.len(), 1, "arrow should be committed");
    assert_leading(&rt, "after arrow up");

    // Mid-drag moving the arrow's tip handle in Select.
    rt.update(|s: &mut Editor, _| {
        s.pick(Tool::Select);
        s.select_mark(Some(0));
    });
    rt.frame(0.0);
    let tip = shot_point(&rt, mac, [400.0, 260.0]);
    let tip_to = shot_point(&rt, mac, [460.0, 200.0]);
    rt.pointer_move(tip[0], tip[1]);
    rt.frame(0.0);
    rt.pointer_down(tip[0], tip[1]);
    rt.frame(0.0);
    rt.pointer_move(tip_to[0], tip_to[1]);
    rt.frame(0.0);
    assert!(
        matches!(rt.state.gesture, Some(input::Gesture::ArrowHandle { .. })),
        "expected arrow tip handle drag, got {:?}",
        rt.state.gesture
    );
    assert_leading(&rt, "arrow tip mid-drag");
    rt.pointer_up(tip_to[0], tip_to[1]);
    rt.frame(0.0);
    assert!(rt.state.gesture.is_none());

    // Mid-drag drawing a rectangle.
    rt.update(|s: &mut Editor, _| s.pick(Tool::Box));
    rt.frame(0.0);
    let box_from = shot_point(&rt, mac, [120.0, 220.0]);
    let box_to = shot_point(&rt, mac, [340.0, 340.0]);
    rt.pointer_move(box_from[0], box_from[1]);
    rt.frame(0.0);
    rt.pointer_down(box_from[0], box_from[1]);
    rt.frame(0.0);
    rt.pointer_move(box_to[0], box_to[1]);
    rt.frame(0.0);
    assert!(rt.state.gesture.is_some(), "box drag should be active");
    assert_leading(&rt, "box mid-drag");
    rt.pointer_up(box_to[0], box_to[1]);
    rt.frame(0.0);

    // Trailing inset (Windows/Linux caption buttons).
    let mut win = rune::ChromeInsets::default();
    win.trailing = 138.0;
    win.height = TOOLS_H;
    let expected_right = win.trailing + topbar::CHROME_GAP;
    let mut rt = open(win);
    let idle_panel = element_rect(&rt, "panel").expect("panel");
    let idle_actions = element_rect(&rt, "markup-actions").expect("markup-actions");
    assert_eq!(idle_panel[2], MARKUP_W + (expected_right - PAD));
    assert!(
        idle_actions[0] + idle_actions[2] <= idle_panel[2] - expected_right + 0.5,
        "idle markup-actions {idle_actions:?} overlaps trailing inset {expected_right} in panel {}",
        idle_panel[2]
    );

    let from = shot_point(&rt, win, [100.0, 100.0]);
    let to = shot_point(&rt, win, [380.0, 260.0]);
    rt.pointer_move(from[0], from[1]);
    rt.frame(0.0);
    rt.pointer_down(from[0], from[1]);
    rt.frame(0.0);
    rt.pointer_move(to[0], to[1]);
    rt.frame(0.0);
    assert!(rt.state.gesture.is_some(), "trailing drag should be active");
    let panel = element_rect(&rt, "panel").expect("panel");
    let actions = element_rect(&rt, "markup-actions").expect("markup-actions");
    assert_eq!(panel[2], idle_panel[2], "trailing panel width changed");
    assert_eq!(
        actions[0] + actions[2],
        idle_actions[0] + idle_actions[2],
        "trailing markup-actions right edge shifted mid-drag"
    );
    assert!(
        actions[0] + actions[2] <= panel[2] - expected_right + 0.5,
        "mid-drag markup-actions {actions:?} overlaps trailing inset {expected_right} in panel {}",
        panel[2]
    );
    assert_eq!(rt.state.layout().bar_right, expected_right);
    rt.pointer_up(to[0], to[1]);
    rt.frame(0.0);
}

fn key(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: rune::Mods::default(),
    }
}
