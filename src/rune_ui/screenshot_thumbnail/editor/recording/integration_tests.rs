use rune::{Ime, Key, KeyEvent, Mods, Phase, Tx};

use super::super::clip::{Grip, Handle};
use super::super::{Clip, Editor, LEAVE_S, NOTE_S, Out, on_key, poll, tests::shot};
use super::shell::Action;
use super::state::{AudioSource, EditState};
use super::timeline::{Event, Target};

#[test]
fn visibility_long_copy_wraps_inside_the_layers_popover() {
    use super::panels;
    use super::state::{Layers, Visibility};
    use crate::rune_ui::controls::{METRICS, Paint};

    const CAMERA: &str = "Caméra intégrée à l’écran de l’ordinateur";
    fn translate(key: &'static str) -> String {
        match key {
            "Camera" => CAMERA,
            "Not captured" => "Non enregistrée pendant cette capture",
            "Separate layers are unavailable for this recording" => {
                "Les calques séparés ne sont pas disponibles pour cet enregistrement"
            }
            _ => key,
        }
        .to_owned()
    }
    for captured in [None, Some(Visibility::default())] {
        let mut rt = crate::rune_ui::offscreen::runtime(
            Layers::new(captured),
            |layers, cx| {
                let p = Paint::new(cx.system_dark(), cx.env().scale);
                let panel = panels::layers(p, *layers, translate, |_: &mut Layers, _, _| {});
                rune::el().w_full().h_full().child(panel.absolute(0.0, 0.0))
            },
            (panels::AUDIO_W, 480.0),
            rune::Env::new(true, 2.0),
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.settle_all();
        rt.frame(0.0);
        let rect = |key: &str| rt.presented(key).unwrap().0;
        let [x, y, width, height] = rect("recording-layers");
        let [left, top, w, h] = rect("recording-camera");
        assert_eq!(rt.find_all_by_role("switch", CAMERA).len(), 1);
        assert!(h > METRICS.nav_h && top + h <= rect("recording-drawing")[1] + 0.5);
        assert!(left >= x + METRICS.row_px - 0.5);
        assert!(left + w <= x + width - METRICS.row_px + 0.5);
        if captured.is_none() {
            let [left, top, w, h] = rect("recording-layers-note");
            assert!(left >= x + METRICS.row_px - 0.5);
            assert!(left + w <= x + width - METRICS.row_px + 0.5);
            assert!(h > METRICS.nav_h, "expected a multiline note with padding");
            assert!(top + h <= y + height - 4.0 + 0.5);
        }
    }
}

#[test]
fn visibility_baked_only_has_four_named_disabled_switches() {
    let mut rt = timeline_runtime();
    rt.click("recording-layers-button");
    rt.settle_all();
    rt.frame(0.0);
    for layer in super::visibility::Layer::ALL {
        let switches = rt.find_all_by_role("switch", crate::desktop::i18n::tr(layer.title()));
        assert_eq!(switches.len(), 1);
        assert!(switches[0].disabled);
        assert!(!switches[0].focusable);
    }
}

#[test]
fn visibility_panel_edits_the_current_clip_and_survives_metadata_refresh() {
    use super::state::{Layers, Visibility};

    let mut rt = timeline_runtime();
    let captured = Visibility {
        drawing: true,
        clicks: true,
        ..Visibility::default()
    };
    rt.update(|editor, _| {
        let edit = &mut editor.recording.as_mut().unwrap().edit;
        edit.layers = Layers::new(Some(captured));
        edit.set_trim_us(500_000, 3_500_000);
    });
    rt.settle_all();
    rt.frame(0.0);
    rt.click("recording-layers-button");
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some("recording-drawing"));
    rt.click("recording-clicks");
    rt.update(|editor, tx| {
        let r = editor.recording.as_mut().unwrap();
        let clip = editor.clip.as_mut().unwrap();
        clip.duration_ms = 5_000;
        r.refresh_media(clip, tx);
        assert_eq!(r.edit.trim(), [500_000, 3_500_000]);
        assert_eq!(
            r.edit.layers.visible(),
            Visibility {
                clicks: false,
                ..captured
            }
        );
        assert!(r.frame(clip, 0).is_none());
        r.begin_export();
        assert_eq!(r.draft.layers.visible(), r.edit.layers.visible());
    });
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some("recording-layers-button"));
    rt.click("recording-reset");
    let r = rt.state.recording.as_ref().unwrap();
    assert_eq!(r.edit.layers.visible(), captured);
    assert!(!r.edit.is_dirty());
}

// Drive the controller with no player, helper, overlay, or file access.
fn editor_at(screen: [f32; 2]) -> Editor {
    let mut clip = Clip::new(
        "Example.mp4".into(),
        4500,
        vec![(0, shot([88, 46], 1.0))],
        vec![],
    );
    clip.pixels = [880, 460];
    let mut editor = Editor::default();
    editor.load_clip(clip, screen);
    editor.start_recording_editor();
    editor
}

fn editor() -> Editor {
    editor_at([1200.0, 960.0])
}

fn timeline_runtime_with(screen: [f32; 2], insets: rune::ChromeInsets) -> rune::Runtime<Editor> {
    let editor = editor_at(screen);
    let [w, h] = editor.screen;
    let mut rt = crate::rune_ui::offscreen::runtime(
        editor,
        super::super::view::view,
        (w, h),
        rune::Env::new(true, 2.0),
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.set_chrome_insets(insets);
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    rt
}

fn timeline_runtime() -> rune::Runtime<Editor> {
    timeline_runtime_with([1200.0, 960.0], rune::ChromeInsets::default())
}

#[test]
fn rendered_repeat_matches_precision_toggles_and_allows_close() {
    let mut rt = timeline_runtime();
    let (repeat, _) = rt.presented("recording-loop").unwrap();
    let (precision, _) = rt.presented("recording-precision").unwrap();
    assert_eq!(repeat[1..], precision[1..], "same row and button size");
    assert!(repeat[0] + repeat[2] <= precision[0]);
    assert!(rt.presented("recording-close").is_none());

    for expected in [true, false] {
        rt.click("recording-loop");
        assert_eq!(
            rt.state.recording.as_ref().unwrap().edit.looping(),
            expected
        );
    }
    assert!(rt.state.on);
    assert!(press(&mut rt.state, Key::Escape));
    assert!(!rt.state.on);
}

#[test]
fn header_clears_macos_traffic_lights_and_trailing_caption_insets() {
    let mut mac = rune::ChromeInsets::default();
    mac.leading = 78.0;
    mac.height = 40.0;
    for screen in [[1200.0, 960.0], [580.0, 720.0]] {
        let rt = timeline_runtime_with(screen, mac);
        assert!(rt.presented("recording-close").is_none());
        assert!(rt.presented("recording-header-drag").is_some());
        let [panel_x, _, panel_w, _] = rt.presented("recording-shell").unwrap().0;
        let [name_x, name_y, name_w, name_h] = rt.presented("recording-name").unwrap().0;
        let [layers_x, layers_y, layers_w, _] = rt.presented("recording-layers-button").unwrap().0;
        assert!(
            name_x >= panel_x + mac.leading + super::shell::CHROME_GAP - 0.5,
            "filename overlaps macOS traffic lights at {screen:?}: name={name_x}, panel={panel_x}"
        );
        if screen[0] <= 580.0 {
            assert!(
                layers_y >= name_y + name_h,
                "stacked row 2 must sit below row 1 at {screen:?}"
            );
            assert!(name_x + name_w <= panel_x + panel_w + 0.5);
        } else {
            assert!(
                name_x + name_w <= layers_x + 0.5,
                "filename overlaps header actions at {screen:?}"
            );
        }
        assert!(layers_x + layers_w <= panel_x + panel_w + 0.5);
    }

    let mut win = rune::ChromeInsets::default();
    win.trailing = 138.0;
    win.height = 40.0;
    let rt = timeline_runtime_with([1200.0, 960.0], win);
    assert!(rt.presented("recording-close").is_none());
    let [panel_x, _, panel_w, _] = rt.presented("recording-shell").unwrap().0;
    let [name_x, _, name_w, _] = rt.presented("recording-name").unwrap().0;
    let [layers_x, _, layers_w, _] = rt.presented("recording-layers-button").unwrap().0;
    assert!(
        layers_x + layers_w <= panel_x + panel_w - (win.trailing + super::shell::CHROME_GAP) + 0.5,
        "header actions overlap trailing caption buttons"
    );
    assert!(name_x + name_w <= layers_x + 0.5);
}

#[test]
fn rendered_trim_handles_capture_from_both_edges_and_follow_motion_outside_the_well() {
    let mut rt = timeline_runtime();
    let ([x, y, w, h], _) = rt.presented("recording-well").unwrap();
    let g = rt.state.recording.as_ref().unwrap().geometry(w);
    let track = y + h - 32.0;
    let above = y - 20.0;
    let duration = 4_500_000;
    // The initial playhead and start slider occupy the same hit area. Grab
    // the start by its outer padding and the end by its painted center.
    for (edge, offset, to, expected, key) in [
        (
            0,
            -9.0,
            900_000,
            [900_000, duration],
            "recording-trim-start",
        ),
        (
            duration,
            0.0,
            3_600_000,
            [900_000, 3_600_000],
            "recording-trim-end",
        ),
    ] {
        let down = x + g.x(edge) + offset;
        rt.pointer_move(down, track);
        rt.frame(0.0);
        rt.pointer_down(down, track);
        rt.frame(0.0);
        assert!(rt.state.recording.as_ref().unwrap().drag.is_some());
        assert_eq!(rt.presented_focus_key(), Some(key));
        let dest = x + g.x(to) + offset;
        rt.pointer_move((down + dest) * 0.5, track);
        rt.frame(0.0);
        rt.pointer_move(dest, above);
        rt.frame(0.0);
        let trim = rt.state.recording.as_ref().unwrap().edit.trim();
        assert!(trim[0].abs_diff(expected[0]) <= 1, "{trim:?}");
        assert!(trim[1].abs_diff(expected[1]) <= 1, "{trim:?}");
        rt.pointer_up(dest, above);
        rt.frame(0.0);
        let r = rt.state.recording.as_ref().unwrap();
        assert!(r.drag.is_none());
        assert_eq!(r.edit.trim(), trim);
        assert!(rt.state.pos.is_none(), "the panel must not move");
    }

    // Grab the moved handle, cross the other handle, then cancel.
    let before = rt.state.recording.as_ref().unwrap().edit.trim();
    rt.pointer_down(x + g.x(before[0]), track);
    rt.frame(0.0);
    rt.pointer_move(x + w + 8.0, track);
    rt.frame(0.0);
    let during = rt.state.recording.as_ref().unwrap().edit.trim();
    assert!(during[0] > before[0]);
    assert_eq!(during[1], before[1]);
    rt.cancel_pointer();
    rt.frame(0.0);
    let r = rt.state.recording.as_ref().unwrap();
    assert_eq!(r.edit.trim(), before);
    assert!(r.drag.is_none());
}

#[test]
fn rendered_hover_and_scrub_work_over_the_ruler_and_playhead_slider() {
    let mut rt = timeline_runtime();
    let ([x, y, w, h], _) = rt.presented("recording-well").unwrap();
    let center = x + w * 0.5;
    let track = y + h - 32.0;
    rt.pointer_move(center, track);
    rt.frame(0.0);
    let r = rt.state.recording.as_ref().unwrap();
    assert_eq!(r.hover, Some(2_250_000));
    assert_eq!(r.edit.time_us(), 0);
    rt.pointer_down(center, track);
    rt.pointer_up(center, track);
    rt.frame(0.0);
    assert_eq!(
        rt.state.recording.as_ref().unwrap().edit.time_us(),
        2_250_000
    );

    // Start on the now-centered playhead and release over the end handle.
    rt.pointer_down(center, track);
    rt.pointer_move(x + w - 2.0, track);
    rt.pointer_up(x + w - 2.0, track);
    rt.frame(0.0);
    let r = rt.state.recording.as_ref().unwrap();
    assert_eq!(r.edit.time_us(), 4_499_999);
    assert_eq!(r.edit.trim(), [0, 4_500_000]);

    rt.pointer_down(x + 12.0, y + 16.0);
    rt.pointer_move(center, track);
    rt.pointer_up(center, track);
    rt.frame(0.0);
    let r = rt.state.recording.as_ref().unwrap();
    assert_eq!(r.edit.time_us(), 2_250_000);
    assert_eq!(r.edit.trim(), [0, 4_500_000]);
    rt.pointer_move(x + w + 12.0, track);
    rt.frame(0.0);
    assert!(rt.state.recording.as_ref().unwrap().hover.is_none());
}

fn press(editor: &mut Editor, key: Key) -> bool {
    on_key(
        editor,
        &KeyEvent {
            key,
            mods: Mods::NONE,
        },
        &mut Tx::default(),
    )
}

#[test]
fn send_search_leaves_escape_to_the_ime_until_composition_ends() {
    let mut editor = editor();
    let r = editor.recording.as_mut().unwrap();
    r.open = Some(Action::Send);
    r.search.focused = true;
    let _ = r.search.ime(&Ime::Commit("team".into()));
    let _ = r.search.ime(&Ime::Preedit("あ".into(), None, vec![]));
    assert!(r.search.is_composing());

    assert!(!press(&mut editor, Key::Escape));
    assert!(editor.on);
    let r = editor.recording.as_mut().unwrap();
    assert_eq!(r.open, Some(Action::Send));
    assert!(r.search.focused);
    // The input method cancels marked text by sending an empty preedit.
    let _ = r.search.ime(&Ime::Preedit(String::new(), None, vec![]));
    assert!(!r.search.is_composing());
    assert_eq!(r.search.text, "team");

    assert!(!press(&mut editor, Key::Text("p".into())));
    assert!(press(&mut editor, Key::Escape));
    assert!(editor.recording.as_ref().unwrap().open.is_none());
    assert!(editor.on);
    assert!(press(&mut editor, Key::Escape));
    assert!(!editor.on);
}

#[test]
fn play_restarts_at_in_after_mark_out_or_end_drag_but_not_one_frame_earlier() {
    let mut editor = editor();
    let mut tx = Tx::default();
    editor.recording_timeline(Event::Set(Target::Start, 500_000), &mut tx);
    editor.recording_timeline(Event::Set(Target::Playhead, 2_000_000), &mut tx);
    editor.mark_boundary(false, &mut tx);
    editor.transport_action(Action::PlayPause, &mut tx);
    assert_eq!(editor.clip.as_ref().unwrap().at_ms, 500);

    for phase in [Phase::Down, Phase::Up] {
        editor.recording_timeline(
            Event::Drag {
                target: Target::End,
                at_us: 1_567_890,
                phase,
                cancelled: false,
            },
            &mut tx,
        );
    }
    let last = editor.recording.as_ref().unwrap().edit.time_us();
    assert!((500_000..1_567_890).contains(&last));
    editor.transport_action(Action::PlayPause, &mut tx);
    assert_eq!(editor.clip.as_ref().unwrap().at_ms, 500);

    editor.recording_timeline(Event::Set(Target::Playhead, last), &mut tx);
    editor.recording_step(Target::Playhead, false, false, &mut tx);
    let before = editor.recording.as_ref().unwrap().edit.time_us();
    assert!(before > 500_000 && before < last);
    editor.transport_action(Action::PlayPause, &mut tx);
    assert_eq!(editor.recording.as_ref().unwrap().edit.time_us(), before);
}

#[test]
fn live_samples_stay_in_the_half_open_trim_and_drive_marks_and_steps() {
    let mut editor = editor();
    let mut tx = Tx::default();
    let r = editor.recording.as_mut().unwrap();
    r.edit = EditState::new("Example", 4_500_000, vec![], 25, None);
    r.edit.set_trim_us(400_000, 3_000_000);
    r.sync_time(0.2);
    assert_eq!(r.edit.time_us(), 400_000);
    r.sync_time(3.1);
    assert_eq!(r.edit.time_us(), 2_999_999);
    r.sync_time(1.211);
    r.sync_time(f64::NAN);
    editor.mark_boundary(true, &mut tx);
    assert_eq!(editor.clip.as_ref().unwrap().trim, [1200, 3000]);
    editor.recording.as_mut().unwrap().sync_time(1.615);
    editor.recording_step(Target::Playhead, true, false, &mut tx);
    assert_eq!(editor.clip.as_ref().unwrap().at_ms, 1640);
}

#[test]
fn card_upgrade_preserves_active_trim_and_adopts_late_probe_rate() {
    let mut editor = editor();
    let mut tx = Tx::default();
    editor.recording_timeline(Event::Set(Target::Start, 800_000), &mut tx);
    editor.recording_timeline(Event::Set(Target::End, 3_600_000), &mut tx);
    let clip = editor.clip.as_mut().unwrap();
    clip.holding = Some(Grip::Handle(Handle::End));
    let mut loaded = Clip::new(
        clip.movie.clone(),
        3000,
        vec![(0, shot([88, 46], 1.0))],
        vec![],
    );
    loaded.probe_fps = Some(25);
    clip.upgrade(loaded);
    assert_eq!(clip.trim, [800, 3000]);
    assert_eq!(clip.at_ms, 3000);
    assert_eq!(clip.holding, Some(Grip::Handle(Handle::End)));
    let r = editor.recording.as_mut().unwrap();
    r.metadata_wait = 0;
    assert!(r.refresh_media(clip, &mut tx));
    assert_eq!(r.edit.trim(), [800_000, 3_000_000]);
    assert_eq!(r.edit.frame_time_us(1), 40_000);
    assert!(!r.refresh_media(clip, &mut tx));
}

#[test]
fn card_upgrade_extends_an_untouched_out_and_bounds_a_shorter_movie() {
    let movie = |ms| Clip::new("Example.mp4".into(), ms, vec![], vec![]);
    let mut clip = movie(2000);
    clip.trim = [1200, 2000];
    clip.upgrade(movie(2500));
    assert_eq!(clip.trim, [1200, 2500]);
    clip.upgrade(movie(300));
    assert_eq!(clip.trim, [0, 300]);
    assert_eq!(clip.at_ms, 300);
}

#[test]
fn only_editors_with_retry_keep_export_failures_visible() {
    let mut editor = editor();
    let mut tx = Tx::default();
    editor.failed("Failure".into(), Out::Copy, &mut tx);
    assert!(editor.note.is_some() && editor.failed.is_none());
    poll(&mut editor, NOTE_S + 0.1, &mut tx);
    assert!(editor.note.is_none());
    editor.load(shot([88, 46], 1.0), editor.screen);
    editor.failed("Failure".into(), Out::Copy, &mut tx);
    poll(&mut editor, 2.0 * NOTE_S + 0.2, &mut tx);
    assert!(editor.note.is_some() && editor.failed.is_some());
}

#[test]
fn drag_cancel_restores_trim_and_hover_never_seeks() {
    let mut editor = editor();
    let mut tx = Tx::default();
    editor.recording_timeline(Event::Hover(Some(800_000)), &mut tx);
    assert_eq!(editor.clip.as_ref().unwrap().at_ms, 0);
    for (phase, at_us) in [
        (Phase::Down, 0),
        (Phase::Move, 1_500_000),
        (Phase::Up, 1_500_000),
    ] {
        editor.recording_timeline(
            Event::Drag {
                target: Target::Start,
                phase,
                at_us,
                cancelled: phase == Phase::Up,
            },
            &mut tx,
        );
        if phase == Phase::Move {
            assert!(editor.clip.as_ref().unwrap().trim[0] > 0);
        }
    }
    let clip = editor.clip.unwrap();
    assert_eq!(clip.trim, [0, 4500]);
    assert_eq!(clip.at_ms, 0);
}

#[test]
fn modal_keys_and_reset_stay_in_the_recording() {
    let mut editor = editor();
    let text = |s: &str| Key::Text(s.into());
    assert!(press(&mut editor, text("?")));
    assert!(!press(&mut editor, text("p")));
    assert!(press(&mut editor, Key::Escape));
    assert!(editor.on);
    let height = editor.layout().panel[3];
    assert!(press(&mut editor, text("p")));
    assert!(editor.layout().panel[3] > height);
    editor.recording_action(Action::Rename("New name".into()), &mut Tx::default());
    assert_eq!(
        editor.recording.as_ref().unwrap().filename(),
        "New name.mp4"
    );
    assert!(press(&mut editor, text("r")));
    assert_eq!(editor.recording.as_ref().unwrap().filename(), "Example.mp4");
    assert_eq!(editor.layout().panel[3], height);
    assert!(press(&mut editor, Key::Escape));
    assert!(!editor.on);
    poll(&mut editor, LEAVE_S + 0.1, &mut Tx::default());
    assert!(editor.clip.is_none() && editor.recording.is_none());
}

#[test]
fn fixture_uses_real_layout_and_replacement_restores_legacy_paths() {
    let mut editor = editor();
    let edit = EditState::new("Fixture", 4_500_000, vec![], 60, Some(AudioSource::Mixed));
    editor.set_recording_fixture(
        edit,
        60,
        [vec![0.25], vec![0.75]],
        Some(Action::Audio),
        None,
    );
    assert_eq!(editor.layout().strip[3], 164.0);
    let recording = editor.recording.as_ref().unwrap();
    assert_eq!(recording.waves()[1].unwrap().peaks, &[0.75]);
    assert!(editor.clip.as_ref().unwrap().player.is_none());
    let screen = editor.screen;
    let clip = Clip::new(
        "Legacy.mp4".into(),
        4500,
        vec![(0, shot([88, 46], 1.0))],
        vec![],
    );
    editor.load_clip(clip, screen);
    assert!(editor.recording.is_none());
    assert!(!press(&mut editor, Key::Text("p".into())));
    editor.start_recording_editor();
    editor.load(shot([88, 46], 1.0), screen);
    assert!(editor.clip.is_none() && editor.recording.is_none());
    assert!(press(&mut editor, Key::Text("p".into())));
}
