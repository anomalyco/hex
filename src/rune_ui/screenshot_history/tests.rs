use super::fixtures::{Sample, State, panel, render, stills};
use super::*;
use crate::rune_ui::offscreen;
use std::path::PathBuf;
use std::sync::mpsc::sync_channel;

const NARROW: (f32, f32) = window::MIN_SIZE;

fn plain(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: Mods::NONE,
    }
}

fn press(s: &mut Panel, key: Key) -> bool {
    on_key(s, &plain(key), &mut Tx::default())
}

// Model-only arrow tests have no mounted card to deliver focus changes.
fn press_from_card(s: &mut Panel, key: Key) {
    s.focused = Some(s.selected().unwrap().key);
    assert!(press(s, key));
}

#[test]
fn newest_first_arrows_stop_at_edges_and_return_inspects_without_dispatch() {
    let mut s = panel(stills(&[3, 2, 1]));
    let (send, receive) = sync_channel(1);
    s.actions = Some(send);
    assert_eq!(s.selected().unwrap().key, CaptureKey::Screenshot(3));
    assert_eq!(s.filter, Filter::All);
    assert!(!s.inspecting);
    for (key, cursor) in [
        (Key::Left, 0),
        (Key::Right, 1),
        (Key::Right, 2),
        (Key::Right, 2),
        (Key::Left, 1),
    ] {
        press_from_card(&mut s, key);
        assert_eq!(s.cursor, cursor);
    }
    assert!(press(&mut s, Key::Enter));
    assert!(s.inspecting);
    assert_eq!(s.selected().unwrap().key, CaptureKey::Screenshot(2));
    assert!(receive.try_recv().is_err());
    assert!(press(&mut s, Key::Escape));
    assert!(s.open && !s.inspecting);
    assert_eq!(s.cursor, 1);
    assert!(press(&mut s, Key::Escape));
    assert!(!s.open);
}

#[test]
fn explicit_annotate_dispatches_the_target_once_while_busy() {
    let mut s = panel(stills(&[3, 2, 1]));
    let (send, receive) = sync_channel(2);
    s.actions = Some(send);
    let shot = s.rows[1].clone();
    for _ in 0..2 {
        s.command(&shot.identity(), Command::Annotate, &mut Tx::default());
    }
    assert_eq!(receive.try_recv().unwrap(), (shot, Action::Annotate));
    assert!(receive.try_recv().is_err());
}

#[test]
fn expiry_never_transfers_remove_to_another_shot() {
    let mut s = panel(stills(&[3, 2, 1]));
    let (send, receive) = sync_channel(2);
    s.actions = Some(send);
    let target = s.rows[1].identity();
    s.select(1);
    s.replace(0, Listing::Ready(stills(&[4, 3, 2, 1])));
    assert_eq!(s.cursor, 2);
    s.replace(0, Listing::Ready(stills(&[4, 3])));
    let next = s.selected().unwrap().clone();
    assert_eq!(next.key, CaptureKey::Screenshot(3));
    s.command(&target, Command::Remove, &mut Tx::default());
    assert!(receive.try_recv().is_err());
    assert!(!s.busy);
    s.command(&next.identity(), Command::Remove, &mut Tx::default());
    assert_eq!(receive.try_recv().unwrap(), (next, Action::Remove));
    assert!(s.busy);
}

#[test]
fn reused_key_rejects_stale_commands_and_discards_cached_pixels() {
    let mut s = Sample::One.panel();
    let (send, receive) = sync_channel(1);
    s.actions = Some(send);
    let target = s.rows[0].identity();
    let tx = &mut Tx::default();
    s.command(&target, Command::More, tx);
    assert_eq!(s.menu, Some(target.key));
    let mut replacement = s.rows[0].clone();
    replacement.at_ms += 1;
    let cache = ImageCache::new(std::sync::Arc::new(|| {}));
    let image = cache.rgba(1, 1, vec![255; 4]);
    s.thumbs.get_mut().push_back((target.key, image));
    s.replace(0, Listing::Ready(vec![replacement]));
    assert!(s.menu.is_none());
    assert!(s.thumbs.get_mut().is_empty());
    for command in [Command::Inspect, Command::Copy, Command::Remove] {
        s.command(&target, command, tx);
    }
    assert!(!s.inspecting && !s.busy);
    assert!(receive.try_recv().is_err());
}

#[test]
fn same_path_replacement_rotates_the_decoder_and_invalidates_old_selection() {
    for rekey in [false, true] {
        let mut rows = stills(&[2, 1]);
        rows[0].original = "synthetic-original.png".into();
        rows[0].thumbnail = "synthetic-thumbnail.png".into();
        rows[0].file = Some(FileStamp {
            device: 1,
            inode: 2,
            bytes: 100,
            modified: std::time::SystemTime::UNIX_EPOCH,
        });
        let mut s = panel(rows.clone());
        let (send, receive) = sync_channel(1);
        s.actions = Some(send);
        let old = rows[0].identity();
        let tx = &mut Tx::default();
        s.command(&old, Command::Inspect, tx);
        let pixels = ImageCache::new(Arc::new(|| {})).rgba(1, 1, vec![255; 4]);
        s.preview = Some(pixels.clone());
        s.thumbs.get_mut().push_back((old.key, pixels));

        // Only the decoder owns this waker. Its lifetime lets us observe a
        // cache reset without opening a file or waiting for a decode.
        let wake: rune::Waker = Arc::new(|| {});
        let decoder = Arc::downgrade(&wake);
        s.images = Some(ImageCache::new(wake));
        rows.pop();
        s.refresh(0, Listing::Ready(rows.clone()), None, tx);
        assert!(decoder.upgrade().is_some());
        assert!(s.preview.is_some());
        assert_eq!(s.thumbs.get_mut().len(), 1);

        if rekey {
            rows[0].key = CaptureKey::Screenshot(3);
        } else {
            rows[0].file.as_mut().unwrap().inode += 1;
        }
        s.refresh(0, Listing::Ready(rows), None, tx);
        assert!(decoder.upgrade().is_none());
        assert!(s.images.is_some());
        assert!(s.thumbs.get_mut().is_empty());
        assert!(s.preview.is_none() && !s.inspecting);
        s.command(&old, Command::Remove, tx);
        assert!(!s.busy);
        assert!(receive.try_recv().is_err());
    }
}

fn context(rt: &mut rune::Runtime<Panel>) {
    let (x, y) = rt.find("history-recording-2").unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1. / 60.);
    assert_eq!(rt.state.menu, Some(CaptureKey::Recording(2)));
    assert!(rt.popup_menu().is_some());
}

#[test]
fn recording_context_remove_dispatches_immediately_and_rejects_late_replies() {
    let mut s = Sample::Everyday.panel();
    let (send, receive) = sync_channel(2);
    s.actions = Some(send);
    let mut rt = runtime(s, false, 1.);
    context(&mut rt);
    let recording = rt.state.rows[1].clone();
    rt.resolve_popup(Some("remove")).unwrap();
    rt.frame(1. / 60.);
    assert_eq!(receive.try_recv().unwrap(), (recording, Action::Remove));
    assert!(rt.state.busy);
    assert!(rt.find("history-confirm").is_none());
    rt.update(|s, _| s.busy = false);
    rt.settle_all();
    rt.frame(1. / 60.);
    context(&mut rt);
    rt.update(|s, _| {
        s.replace(0, Listing::Ready(stills(&[2, 1])));
    });
    rt.resolve_popup(Some("remove")).unwrap();
    assert!(receive.try_recv().is_err());
    assert!(!rt.state.busy);
    assert!(rt.state.menu.is_none());
}

#[test]
fn escape_invalidates_late_snapshots_and_reopen_starts_at_the_top() {
    let mut s = panel(stills(&[3, 2, 1]));
    s.select(2);
    assert!(press(&mut s, Key::Escape));
    assert!(!s.open);
    assert!(s.selected().is_none());
    s.open = true;
    s.size = SIZE;
    assert!(!s.replace(0, Listing::Ready(stills(&[3, 2, 1]))));
    assert!(s.replace(1, Listing::Ready(stills(&[5, 4, 3]))));
    assert!(!s.replace(0, Listing::Disabled));
    assert_eq!(s.selected().unwrap().key, CaptureKey::Screenshot(5));
}

#[test]
fn stale_on_close_never_resets_a_reopened_panel_while_unsolicited_close_does() {
    let mut s = panel(stills(&[3, 2, 1]));
    let tx = &mut Tx::default();
    let epoch = s.epoch;

    // Simulate a programmatic close whose async `on_close` hasn't arrived yet,
    // followed immediately by a reopen.
    s.reset_closed();
    s.pending_close += 1;
    assert!(!s.open);
    assert_eq!(s.epoch, epoch + 1);

    s.open = true;
    s.size = SIZE;
    assert!(s.replace(s.epoch, Listing::Ready(stills(&[5, 4]))));
    let reopened_epoch = s.epoch;

    // The stale `on_close` consumes `pending_close` without wiping the reopen.
    on_close(&mut s, tx);
    assert_eq!(s.pending_close, 0);
    assert!(s.open);
    assert_eq!(s.epoch, reopened_epoch);
    assert_eq!(s.rows.len(), 2);

    // An unsolicited `on_close` (e.g. clicking the red traffic light) resets it.
    on_close(&mut s, tx);
    assert!(!s.open);
    assert_eq!(s.epoch, reopened_epoch + 1);
    assert!(s.rows.is_empty());
}

#[test]
fn open_failure_resets_panel_and_clears_open_flag() {
    let mut s = panel(stills(&[3, 2, 1]));
    OPEN.store(true, Ordering::Release);
    assert!(is_open());
    let epoch = s.epoch;

    on_open_failed(&mut s, "synthetic failure", &mut Tx::default());
    assert!(!s.open);
    assert!(!is_open());
    assert_eq!(s.epoch, epoch + 1);
    assert!(s.rows.is_empty());
}

#[test]
fn undo_refresh_restores_the_exact_capture_and_view_after_a_late_snapshot() {
    for inspect in [false, true] {
        let mut s = Sample::Everyday.panel();
        let mut rows = s.rows.to_vec();
        let recording = rows.remove(1);
        let target = recording.identity();
        s.select(1);
        if inspect {
            s.command(&target, Command::Inspect, &mut Tx::default());
        }
        let mut rt = runtime(s, false, 1.);
        rt.update(|s, tx| s.refresh(0, Listing::Ready(rows.clone()), Some(target.clone()), tx));
        settle(&mut rt);
        assert_eq!(rt.state.undo.as_ref(), Some(&target));
        // A synthetic poll has no pending removal in the live queue.
        assert!(rt.find("history-undo").is_none());
        assert_eq!(rt.state.selected(), Some(&rows[1]));
        assert_eq!(rt.state.inspecting, inspect);
        if !inspect {
            rt.update(|s, tx| s.set_filter(Filter::Screenshots, tx));
        }

        // Simulate an accepted Undo without scheduling a removal. A previous
        // poll may still be in flight.
        rt.update(|s, tx| {
            s.undo = None;
            s.restoring = Some((target.clone(), s.inspecting));
            let mut stale = recording.clone();
            stale.at_ms += 1;
            rows.insert(1, stale);
            s.refresh(0, Listing::Ready(rows.clone()), Some(target.clone()), tx);
        });
        assert!(rt.state.undo.is_none());
        assert_eq!(rt.state.restoring, Some((target.clone(), inspect)));
        assert_ne!(rt.state.selected().unwrap().identity(), target);
        rows[1] = recording;
        let mut newest = rows[0].clone();
        newest.key = CaptureKey::Screenshot(21);
        newest.at_ms += 1000;
        rows.insert(0, newest);
        rt.update(|s, tx| s.refresh(0, Listing::Ready(rows), None, tx));
        settle(&mut rt);
        assert_eq!(rt.state.filter, Filter::All);
        assert_eq!(rt.state.cursor, 2);
        assert_eq!(rt.state.selected().unwrap().identity(), target);
        assert_eq!(rt.state.inspecting, inspect);
        assert!(rt.state.restoring.is_none() && rt.state.undo.is_none());
        let focus = if inspect {
            "history-back"
        } else {
            "history-recording-2"
        };
        assert_eq!(rt.presented_focus_key(), Some(focus));
    }
}

#[test]
fn disabled_empty_and_failed_snapshots_drop_private_images_and_actions() {
    for state in [Listing::Disabled, Listing::Failed, Listing::Ready(vec![])] {
        let mut s = Sample::One.panel();
        assert!(press(&mut s, Key::Enter));
        let cache = ImageCache::new(std::sync::Arc::new(|| {}));
        let image = cache.rgba(1, 1, vec![255; 4]);
        s.thumbs.get_mut().push_back((s.rows[0].key, image.clone()));
        s.preview = Some(image);
        s.replace(0, state);
        assert!(s.thumbs.get_mut().is_empty());
        assert!(s.preview.is_none());
        assert!(!s.inspecting);
        assert!(s.selected().is_none());
        assert!(!press(&mut s, Key::Enter));
    }
}

#[test]
fn recordings_only_keeps_the_movie_accessible_and_reports_the_screenshot_failure() {
    let mut s = Sample::Everyday.panel();
    let movie = s.rows[1].clone();
    let target = movie.identity();
    s.refresh(
        0,
        Listing::RecordingsOnly(vec![movie.clone()]),
        None,
        &mut Tx::default(),
    );
    let mut rt = runtime(s, false, 1.);
    let shows = |rt: &rune::Runtime<Panel>, text: &str| {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(text))
    };
    let failure = tr("Couldn't load screenshots");
    let empty = tr("No screenshots in history");
    assert!(rt.find("history-screenshot-error").is_some());
    assert!(shows(&rt, failure));
    assert!(rt.find("history-recording-2").is_some());
    assert_eq!(rt.state.selected(), Some(&movie));
    assert!(!rt.state.inspecting);
    rt.update(|s, tx| assert!(on_key(s, &plain(Key::Enter), tx)));
    settle(&mut rt);
    assert!(rt.state.inspecting && !rt.state.playback.playing);
    assert!(rt.find("history-reveal").is_some());
    rt.update(|s, tx| s.back(tx));
    settle(&mut rt);
    rt.update(|s, tx| s.set_filter(Filter::Screenshots, tx));
    settle(&mut rt);
    assert_eq!(rt.state.filter, Filter::Screenshots);
    assert!(rt.find("history-empty").is_some());
    assert!(rt.find("history-screenshot-error").is_none());
    assert!(shows(&rt, failure));
    assert!(!shows(&rt, empty));
    assert!(rt.state.selected().is_none() && rt.state.focused.is_none());
    rt.update(|s, tx| {
        assert!(!on_key(s, &plain(Key::Enter), tx));
        s.command(&target, Command::Inspect, tx);
    });
    assert!(!rt.state.inspecting && rt.state.selected().is_none());

    // The same rows after recovery should show the ordinary filtered state.
    rt.update(|s, tx| s.refresh(0, Listing::Ready(vec![movie]), None, tx));
    settle(&mut rt);
    assert!(shows(&rt, empty));
    assert!(!shows(&rt, failure));
    assert!(rt.state.selected().is_none());
}

#[test]
fn filters_and_inspector_navigation_keep_equal_numeric_ids_distinct() {
    let mut rows = Sample::Everyday.panel().rows.to_vec();
    rows[1].key = CaptureKey::Recording(1);
    let mut s = panel(rows);
    let tx = &mut Tx::default();
    let still = s.rows[0].identity();
    let recording = s.rows[1].identity();
    assert_eq!(view::key(still.key), "history-shot-1");
    assert_eq!(view::key(recording.key), "history-recording-1");
    s.set_filter(Filter::Recordings, tx);
    assert_eq!(s.rows.len(), 6);
    assert!(s.rows.iter().all(Shot::is_recording));
    s.command(&still, Command::Inspect, tx);
    assert!(!s.inspecting);
    s.command(&recording, Command::Inspect, tx);
    assert!(s.inspecting);
    assert_eq!(s.selected().unwrap().identity(), recording);
    for cursor in [0, 1, 2, 3, 4, 5, 5] {
        s.navigate(if cursor == 0 { -1 } else { 1 }, tx);
        assert_eq!(s.cursor, cursor);
        assert!(s.selected().unwrap().is_recording());
    }
    s.navigate(-1, tx);
    s.back(tx);
    assert_eq!(s.cursor, 4);
    assert_eq!(s.filter, Filter::Recordings);
    s.set_filter(Filter::Screenshots, tx);
    assert_eq!(s.rows.len(), 14);
    assert!(s.rows.iter().all(|row| !row.is_recording()));
    s.set_filter(Filter::All, tx);
    assert_eq!(s.rows.len(), 20);
}

#[test]
fn inspect_navigation_invalidates_old_toolbar_actions_and_remove_dispatches() {
    let mut s = Sample::Everyday.panel();
    let (send, receive) = sync_channel(1);
    s.actions = Some(send);
    let still = s.rows[0].identity();
    assert!(press(&mut s, Key::Enter));
    assert!(press(&mut s, Key::Right));
    let recording_shot = s.rows[1].clone();
    let recording = recording_shot.identity();
    assert_eq!(s.selected().unwrap().identity(), recording);
    assert_eq!(s.playback.duration_ms, 8000);
    assert!(!s.playback.playing);
    s.command(&still, Command::Annotate, &mut Tx::default());
    assert!(receive.try_recv().is_err());
    assert!(press(&mut s, Key::Left));
    assert_eq!(s.selected().unwrap().identity(), still);
    assert!(press(&mut s, Key::Right));
    assert_eq!(s.selected().unwrap().identity(), recording);
    s.command(&recording, Command::Remove, &mut Tx::default());
    assert_eq!(
        receive.try_recv().unwrap(),
        (recording_shot, Action::Remove)
    );
    assert!(s.busy);
    s.busy = false;
    assert!(press(&mut s, Key::Escape));
    assert!(!s.inspecting && s.open);
}

#[test]
fn inspector_repairs_disappearing_or_disabled_focus_and_keeps_shared_controls() {
    let mut s = Sample::Everyday.panel();
    assert!(press(&mut s, Key::Enter));
    let mut rt = runtime(s, false, 1.);
    for (focus, delta, expected) in [
        ("history-pin", 1, "history-back"),
        ("history-mute", 2, "history-back"),
        ("history-play", -1, "history-back"),
        ("history-copy", -1, "history-copy"),
        ("history-prev", -1, "history-back"),
    ] {
        rt.update(|_, tx| tx.focus(focus, true));
        settle(&mut rt);
        assert_eq!(rt.presented_focus_key(), Some(focus));
        rt.update(|s, tx| s.navigate(delta, tx));
        settle(&mut rt);
        assert_eq!(rt.presented_focus_key(), Some(expected), "from {focus}");
    }
    rt.update(|_, tx| tx.focus("history-next", true));
    settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("history-next"));
    rt.update(|s, tx| {
        let only = s.rows[0].clone();
        s.refresh(0, Listing::Ready(vec![only]), None, tx);
    });
    settle(&mut rt);
    assert!(rt.state.inspecting);
    assert_eq!(rt.presented_focus_key(), Some("history-back"));
}

#[test]
fn time_rail_groups_are_independent_of_viewport_width() {
    for (sample, count, days) in [
        (Sample::Empty, 0, 0),
        (Sample::One, 1, 1),
        (Sample::Sparse, 4, 4),
        (Sample::Everyday, 20, 3),
        (Sample::Today, 57, 1),
        (Sample::Burst, 80, 1),
        (Sample::Busy, 120, 4),
        (Sample::Full, 500, 10),
    ] {
        let s = sample.panel();
        assert_eq!(s.rows.len(), count);
        assert!(s.rows.windows(2).all(|pair| pair[0].at_ms > pair[1].at_ms));
        for (width, columns) in [(SIZE.0, 4), (NARROW.0, 2)] {
            let plan = layout::plan(&s.rows, width);
            assert_eq!(plan.columns, columns);
            let mut headings = 0;
            let mut groups = Vec::new();
            let mut next = 0;
            for line in &plan.lines {
                match &line.kind {
                    layout::Kind::Day { .. } => headings += 1,
                    layout::Kind::Cards {
                        range,
                        first,
                        group_len,
                        ..
                    } => {
                        if *first {
                            groups.push(*group_len);
                        }
                        assert_eq!(range.start, next);
                        assert!((1..=columns).contains(&range.len()));
                        next = range.end;
                    }
                }
            }
            assert_eq!(headings, days);
            assert_eq!(next, count);
            match sample {
                Sample::Empty => assert!(groups.is_empty()),
                Sample::One => assert_eq!(groups, [1]),
                Sample::Sparse => assert_eq!(groups, [1, 1, 1, 1]),
                Sample::Everyday => assert_eq!(groups, [3, 7, 5, 5]),
                Sample::Today => assert_eq!(groups, [13, 7, 5, 7, 4, 8, 5, 8]),
                Sample::Burst => assert_eq!(groups, [80]),
                Sample::Busy => assert_eq!(groups, [17_usize, 8, 5].repeat(4)),
                Sample::Full => {
                    assert_eq!(groups, [12_usize, 3, 5, 15, 7, 8].repeat(10))
                }
            }
            assert_eq!(groups.iter().sum::<usize>(), count);
        }
    }
}

#[test]
fn filtered_days_group_each_local_day_without_crossing_sparse_days() {
    let mut s = Sample::Everyday.panel();
    let tx = &mut Tx::default();
    let cases: [(Filter, Vec<usize>, usize); 3] = [
        (Filter::All, vec![3, 7, 5, 5], 3),
        (Filter::Screenshots, vec![7, 3, 4], 3),
        (Filter::Recordings, vec![3, 2, 1], 3),
    ];
    for (filter, expected, days) in cases {
        s.set_filter(filter, tx);
        assert_eq!(s.filter, filter);
        assert_eq!(s.rows.len(), expected.iter().sum::<usize>());
        let plan = s.plan();
        let headings = plan
            .lines
            .iter()
            .filter(|line| matches!(&line.kind, layout::Kind::Day { .. }))
            .count();
        assert_eq!(headings, days, "{filter:?}");
        let mut groups = Vec::new();
        for line in &plan.lines {
            if let layout::Kind::Cards {
                range,
                first,
                group_start,
                group_len,
                ..
            } = &line.kind
                && *first
            {
                assert_eq!(*group_start, range.start);
                groups.push(*group_len);
            }
        }
        assert_eq!(groups, expected, "{filter:?}");
    }
}

#[test]
fn vertical_keys_follow_visual_rows_and_cross_merged_groups() {
    for (size, columns) in [(SIZE, 4), (NARROW, 2)] {
        let mut s = Sample::Today.panel();
        s.size = size;
        press_from_card(&mut s, Key::Down);
        assert_eq!(s.cursor, columns);
        s.select(11);
        for (key, cursor) in [
            (Key::Down, 12),
            (Key::Down, 13),
            (Key::Up, 12),
            (Key::Up, 12 - columns),
        ] {
            press_from_card(&mut s, key);
            assert_eq!(s.cursor, cursor);
        }
    }
}

#[test]
fn first_arrow_enters_the_visible_rail_below_the_sticky_day() {
    for size in [SIZE, NARROW] {
        let mut s = Sample::Burst.panel();
        s.size = size;
        let plan = s.plan();
        // Scroll four card rows behind the sticky heading. Overscan still
        // mounts earlier cards, and the cursor hasn't moved from index zero.
        let offset: f32 = plan.lines[1..5].iter().map(|line| line.height).sum();
        let mut rt = runtime(s, false, 1.);
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_to_y(RAIL, offset);
        });
        settle(&mut rt);
        let (_, y) = rt.scroll_offset_f64(RAIL).unwrap();
        assert!((y - f64::from(offset)).abs() < 1.);
        assert!(rt.state.focused.is_none());
        assert_eq!(rt.state.cursor, 0);
        for (key, expected) in [
            (Key::Down, 4 * plan.columns),
            (Key::Right, 4 * plan.columns + 1),
        ] {
            rt.update(|s, tx| {
                assert!(on_key(s, &plain(key), tx));
            });
            settle(&mut rt);
            let card = rt.state.rows[expected].key;
            assert_eq!(rt.state.cursor, expected);
            assert_eq!(rt.state.focused, Some(card));
            assert_eq!(rt.presented_focus_key(), Some(view::key(card).as_str()));
        }
    }
}

#[test]
fn centered_on_negative_origin_and_within_a_small_visible_frame() {
    let (position, size) = frame([-1280., -100., 1280., 800.]);
    assert_eq!(size, SIZE);
    assert_eq!(
        position,
        (
            -1280. + (1280. - f64::from(size.0)) / 2.,
            -100. + (800. - f64::from(size.1)) / 2.,
        )
    );
    let (_, size) = frame([0., 24., 640., 456.]);
    assert_eq!(size, NARROW);
}

fn runtime(s: Panel, system_dark: bool, scale: f32) -> rune::Runtime<Panel> {
    let env = rune::Env { system_dark, scale };
    let text =
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
    let size = s.size;
    let mut rt = offscreen::runtime(s, view::panel, size, env, text);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut rune::Runtime<Panel>) {
    for _ in 0..4 {
        rt.settle_all();
        rt.frame(1. / 60.);
    }
}

#[test]
fn both_themes_build_a_virtual_rail_and_named_inspector_actions() {
    for dark in [false, true] {
        for size in [SIZE, NARROW] {
            let mut s = Sample::Full.panel();
            s.size = size;
            let last = view::key(s.rows.last().unwrap().key);
            let rt = runtime(s, dark, 1.);
            for key in [
                RAIL,
                "history-shot-1",
                "history-recording-2",
                "history-filters",
            ] {
                assert!(rt.find(key).is_some(), "{key}");
            }
            assert!(rt.find("history-close").is_none());
            assert!(rt.find(&last).is_none());
        }
        let mut s = Sample::Everyday.panel();
        assert!(press(&mut s, Key::Enter));
        let rt = runtime(s, dark, 1.);
        for key in [
            "history-back",
            "history-prev",
            "history-next",
            "history-copy",
            "history-more",
            "history-annotate",
            "history-pin",
            "history-delete",
        ] {
            assert!(rt.find(key).is_some(), "{key}");
        }
    }
}

/// Opt-in review renders only. No installed overlay, archive reader, settings,
/// capture permissions, or golden comparison.
#[test]
fn screenshot_history_snapshots() {
    use Sample::*;
    use State::*;
    use rune::render::{Gpu, write_png};

    let Some(dir) = std::env::var_os("HEX_SCREENSHOT_HISTORY_SNAPS").filter(|v| !v.is_empty())
    else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let gpu = Gpu::try_new(Gpu::instance(), None).expect("history snapshots need a GPU adapter");
    let scale = 2.;
    let all = Browse(Filter::All);
    for dark in [false, true] {
        let theme = if dark { "dark" } else { "light" };
        for (name, sample, state, size) in [
            ("populated", Today, all, SIZE),
            ("empty", Empty, all, SIZE),
            ("one", One, all, SIZE),
            ("sparse", Sparse, all, SIZE),
            ("everyday", Everyday, all, SIZE),
            ("burst", Burst, all, SIZE),
            ("busy", Busy, all, SIZE),
            ("full", Full, all, SIZE),
            ("narrow", Today, all, NARROW),
            ("screenshots", Everyday, Browse(Filter::Screenshots), SIZE),
            ("recordings", Everyday, Browse(Filter::Recordings), SIZE),
            ("filtered-empty", One, Browse(Filter::Recordings), SIZE),
            ("hover", Today, Hover, SIZE),
            ("context", Everyday, Context, SIZE),
            ("inspect", Everyday, Inspect(0), SIZE),
            ("portrait", Everyday, Inspect(16), SIZE),
            ("poster", Everyday, Inspect(1), SIZE),
            ("inspect-narrow", Everyday, Inspect(0), NARROW),
            ("poster-narrow", Everyday, Inspect(1), NARROW),
        ] {
            let mut rt = runtime(render(sample, state, size), dark, scale);
            match state {
                Inspect(_) => assert!(rt.state.inspecting && rt.state.preview.is_some()),
                // The native popup belongs to the host. The offscreen frame
                // shows its active card; verify the popup request separately.
                Context => context(&mut rt),
                Hover => {
                    let (x, y) = rt.find("history-shot-1").unwrap();
                    rt.pointer_move(x, y);
                    rt.frame(1. / 60.);
                    assert_eq!(rt.state.hovered, Some(CaptureKey::Screenshot(1)));
                }
                Browse(filter) => assert_eq!(rt.state.filter, filter),
            }
            let (w, h) = ((size.0 * scale) as u32, (size.1 * scale) as u32);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            let path = dir.join(format!("screenshot-history-{name}-{theme}.png"));
            write_png(&path, w, h, &pixels).unwrap();
        }
    }
}
