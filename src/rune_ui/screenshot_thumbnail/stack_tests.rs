use super::tests::shot;
use super::*;
use crate::app_settings::ScreenshotCorner::{self, *};

fn a11y_node<'a>(
    node: &'a rune::rune_json::Value,
    key: &str,
) -> Option<&'a rune::rune_json::Value> {
    if node["key"].as_str() == Some(key) {
        return Some(node);
    }
    node["children"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|child| a11y_node(child, key))
}

fn stack(corner: ScreenshotCorner) -> Cards {
    let mut s = Cards::still(vec![shot([80, 50]), shot([60, 40])], (960., 720.), None);
    s.layout.corner = corner;
    // Visible area on a display whose menu bar and dock aren't symmetric.
    s.layout.area = Some([40., 32., 900., 640.]);
    s.land();
    s
}

#[test]
fn four_corners_share_slots_entry_exit_and_editor_home() {
    assert_eq!(ScreenshotCorner::default(), BottomLeft);
    for (corner, left, top) in [
        (BottomLeft, true, false),
        (BottomRight, false, false),
        (TopLeft, true, true),
        (TopRight, false, true),
    ] {
        let mut s = stack(corner);
        let slots = s.slots();
        let (id, [x, y, w, h]) = slots[1];
        assert_eq!(x, if left { 40. + INSET } else { 940. - INSET - w });
        assert_eq!(y, if top { 32. + INSET } else { 672. - INSET - h });
        assert_eq!(
            slots[0].1[1],
            if top {
                y + h + GAP
            } else {
                y - GAP - slots[0].1[3]
            }
        );
        s.lend_out(id).unwrap();
        let next = s.push(shot([32, 24]), None, None);
        let flight = s.get(next).unwrap().flight;
        assert_eq!(
            flight.rect()[0],
            flight.target()[0] + s.offscreen(flight.target())
        );
        assert_eq!(home(id), Some(s.slots()[1].1));
        s.discard(id, &mut Tx::default());
        assert_eq!(home(id), None);
    }
}

#[test]
fn fixed_cards_stay_in_the_work_area_across_corners_and_tiny_displays() {
    // Different capture shapes all fill the same 204 × 144 slot.
    let mut roomy = Cards::still(
        vec![shot([1600, 400]), shot([300, 900]), shot([32, 32])],
        (960., 720.),
        None,
    );
    roomy.layout.area = Some([40., 32., 900., 640.]);
    roomy.land();
    let slots = roomy.slots();
    assert_eq!(slots.len(), 3);
    for pair in slots.windows(2) {
        assert_eq!(pair[1].1[1] - (pair[0].1[1] + pair[0].1[3]), GAP);
    }
    for (_, [x, y, w, h]) in &slots {
        assert_eq!((*w, *h), (204., 144.));
        assert!(*x >= 40. + INSET && x + w <= 940. - INSET);
        assert!(*y >= 32. + INSET && y + h <= 672. - INSET);
    }

    // A narrow work area clamps the card width, keeps the corner and the
    // 12pt gap between the two cards that fit.
    let area = [24., 18., 220., 420.];
    let [ax, ay, aw, ah] = area;
    for (corner, left, top) in [
        (BottomLeft, true, false),
        (BottomRight, false, false),
        (TopLeft, true, true),
        (TopRight, false, true),
    ] {
        let mut narrow = Cards::still(
            vec![shot([1600, 400]), shot([300, 900])],
            (500., 500.),
            None,
        );
        narrow.layout.corner = corner;
        narrow.layout.area = Some(area);
        narrow.land();
        let slots = narrow.slots();
        assert_eq!(slots.len(), 2, "{corner:?}");
        let (oldest, newest) = (slots[0].1, slots[1].1);
        for [x, y, w, h] in [oldest, newest] {
            assert_eq!((w, h), (aw - 2. * INSET, 144.), "{corner:?}");
            assert!(x >= ax + INSET && x + w <= ax + aw - INSET);
            assert!(y >= ay + INSET && y + h <= ay + ah - INSET);
        }
        let corner_x = if left {
            ax + INSET
        } else {
            ax + aw - INSET - newest[2]
        };
        let corner_y = if top {
            ay + INSET
        } else {
            ay + ah - INSET - newest[3]
        };
        assert_eq!((newest[0], newest[1]), (corner_x, corner_y), "{corner:?}");
        assert_eq!(oldest[0], corner_x, "{corner:?}");
        if top {
            assert_eq!(oldest[1] - (newest[1] + newest[3]), GAP, "{corner:?}");
        } else {
            assert_eq!(newest[1] - (oldest[1] + oldest[3]), GAP, "{corner:?}");
        }
    }

    // A work area shorter than one card keeps only the newest card,
    // clamped to its height.
    let mut short = Cards::still(
        vec![shot([1600, 400]), shot([300, 900])],
        (500., 300.),
        None,
    );
    short.layout.area = Some([24., 18., 300., 150.]);
    short.land();
    let slots = short.slots();
    assert_eq!(slots.len(), 1);
    let [x, y, w, h] = slots[0].1;
    assert_eq!(
        (x, y, w, h),
        (
            24. + 300. - INSET - 204.,
            18. + INSET,
            204.,
            150. - 2. * INSET
        )
    );
}

#[test]
fn fixed_height_overflow_evicts_oldest_and_protects_busy_cards() {
    // Room for exactly two 144pt cards with a 12pt gap and 24pt insets.
    let screen = (800., 348.);
    let mut s = Cards::still(Vec::new(), screen, None);
    let ids: Vec<u64> = (0..4).map(|_| s.push(shot([80, 50]), None, None)).collect();
    let kept: Vec<u64> = s.cards.iter().map(|card| card.id).collect();
    assert_eq!(kept, ids[2..]);
    let retired: Vec<u64> = s.closed.iter().map(|card| card.id).collect();
    assert_eq!(retired, ids[..2]);
    assert_eq!(s.slots().len(), 2);
    assert_eq!(s.slots()[0].1[3], 144.);
    assert_eq!(s.slots()[1].1[1] - (s.slots()[0].1[1] + 144.), GAP);

    // A busy oldest card is skipped so the next non-busy card makes room.
    for kind in 0..3 {
        let mut busy = Cards::still(vec![shot([80, 50]), shot([60, 40])], screen, None);
        let (oldest, newer) = (busy.cards[0].id, busy.cards[1].id);
        let mut tx = Tx::default();
        match kind {
            0 => busy.drag_began(oldest, &mut tx),
            1 => busy.menu = Some(oldest),
            _ => {
                busy.confirm_delete = true;
                busy.ask_delete(oldest, &mut tx);
            }
        }
        assert!(busy.busy(oldest), "{kind}");
        let third = busy.push(shot([32, 24]), None, None);
        let kept: Vec<u64> = busy.cards.iter().map(|card| card.id).collect();
        assert_eq!(kept, vec![oldest, third], "{kind}");
        assert!(busy.get(newer).is_none(), "{kind}");
    }

    // When every existing card is busy, an eviction round stops instead of
    // discarding live work even though the work area is now too short.
    let mut all_busy = Cards::still(vec![shot([80, 50]), shot([60, 40])], screen, None);
    let (oldest, newer) = (all_busy.cards[0].id, all_busy.cards[1].id);
    all_busy.drag_began(oldest, &mut Tx::default());
    all_busy.menu = Some(newer);
    all_busy.position_on(None, (800., 220.), None);
    let kept: Vec<u64> = all_busy.cards.iter().map(|card| card.id).collect();
    assert_eq!(kept, vec![oldest, newer]);
}

#[test]
fn disconnect_seats_existing_cards_before_the_next_capture() {
    let mut s = stack(BottomRight);
    s.display_id = Some(17);
    let id = s.cards[1].id;
    assert!(s.get(id).unwrap().flight.rect()[0] > 600.);
    s.lend_out(s.cards[0].id).unwrap();

    // The external display disappeared. Even before the next poll, all
    // cards and the editor's return address belong to the smaller screen.
    s.position_on(Some(42), (600., 600.), Some([12., 24., 560., 560.]));
    for (card, (_, slot)) in s.cards.iter().zip(s.slots()) {
        assert_eq!(card.flight.rect(), slot);
        assert!(card.flight.resting());
    }
    assert_eq!(home(s.cards[0].id), Some(s.slots()[0].1));
    let seated = s.get(id).unwrap().flight.rect();
    let capture = [50., 80., 420., 280.];
    let next = s.push(shot([60, 40]), Some(capture), None);
    assert_eq!(s.get(next).unwrap().flight.rect(), capture);
    assert_eq!(s.get(id).unwrap().flight.rect(), seated);
}

#[test]
fn moving_capture_maps_into_changed_work_area_and_keeps_flying() {
    let mut s = stack(TopLeft);
    let id = s.push(shot([80, 50]), Some([100., 60., 800., 500.]), None);
    let card = s.cards.last_mut().unwrap();
    card.launch = Launch::Flying;
    card.flight.step(card.flight.target(), 1., 0.01);
    let before = card.flight;
    let area = Some([24., 32., 480., 380.]);
    s.position_on(Some(7), (540., 440.), area);
    let moved = s.get(id).unwrap().flight;
    let [x, y, w, h] = moved.rect();
    assert!(x >= 24. && y >= 32. && x + w <= 504.01 && y + h <= 412.01);
    assert_eq!(moved.lift(), before.lift());
    assert!(!moved.resting());
    assert_eq!(moved.target(), s.slots().last().unwrap().1);

    // Repeated shutter/present calls on that display leave the flight alone.
    s.position_on(Some(7), (540., 440.), area);
    assert_eq!(s.get(id).unwrap().flight, moved);
    s.position_on(Some(7), (540., 440.), Some([64., 32., 440., 380.]));
    assert!(s.get(id).unwrap().flight.rect()[0] >= 64.);
    assert_eq!(
        s.get(id).unwrap().flight.target(),
        s.slots().last().unwrap().1
    );
}

#[test]
fn capture_starts_on_the_shutter_even_when_an_older_flight_is_running() {
    let mut s = stack(TopLeft);
    let rect = [60., 230., 720., 450.];
    let id = s.push(shot([80, 50]), Some(rect), None);
    s.get(id).unwrap().drawn.set(true);
    let mut tx = Tx::default();
    step(&mut s, 0., &mut tx, false);
    s.stepped = Some(0.);
    step(&mut s, shutter::HOLD_S, &mut tx, false);
    assert_eq!(s.get(id).unwrap().flight.rect(), rect);
    step(&mut s, shutter::HOLD_S + 0.01, &mut tx, false);
    let frame = s.get(id).unwrap().flight.rect();
    assert_ne!(frame, rect);
    s.push(shot([80, 50]), Some(rect), None);
    assert_eq!(s.get(id).unwrap().flight.rect(), frame);
    s.reduced.set(true);
    step(&mut s, 1., &mut tx, false);
    for (card, (_, slot)) in s.cards.iter().zip(s.slots()) {
        assert_eq!(card.flight.rect(), slot);
    }
}

#[test]
fn deletion_waits_for_confirmation_and_the_matching_success() {
    let mut s = stack(BottomLeft);
    assert!(!s.confirm_delete);
    s.confirm_delete = true;
    let id = s.cards[1].id;
    let mut tx = Tx::default();
    s.act(id, CardKey::Trash, &mut tx);
    let d = s.deletion.unwrap();
    assert!(!d.pending && d.confirming);
    let paint = crate::rune_ui::controls::Paint::new(true, 1.0);
    assert!(
        s.confirmation(paint).is_some(),
        "the opt-in alertdialog opens before deleting"
    );
    s.cancel_delete(&mut tx);
    assert!(s.deletion.is_none() && s.get(id).is_some());
    assert!(s.confirmation(paint).is_none());
    s.act(id, CardKey::Trash, &mut tx);
    // No overlay worker in this fixture: launch fails and the card stays.
    s.confirm_delete_file(id, &mut tx);
    assert!(s.deletion.is_none() && s.get(id).unwrap().note.is_some());
    s.act(id, CardKey::Trash, &mut tx);
    s.deletion.as_mut().unwrap().pending = true;
    s.cancel_delete(&mut tx);
    s.deleted(id + 1, true, &mut tx);
    s.close(id, &mut tx);
    step(&mut s, 0., &mut tx, true);
    step(&mut s, 10., &mut tx, true);
    assert!(s.get(id).is_some());
    s.deleted(id, false, &mut tx);
    assert!(s.get(id).is_some());
    s.act(id, CardKey::Trash, &mut tx);
    s.deletion.as_mut().unwrap().pending = true;
    s.deleted(id, true, &mut tx);
    assert!(s.get(id).is_none());
    assert!(s.closed.iter().all(|c| c.id != id));
}

#[test]
fn default_off_delete_dispatches_at_once_and_discards_on_success() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut s = stack(BottomLeft);
    let id = s.cards[1].id;
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = starts.clone();
    s.delete_with = Some(Box::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        true
    }));
    let mut tx = Tx::default();
    s.act(id, CardKey::Trash, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    let d = s.deletion.expect("pending delete");
    assert!(d.id == id && d.pending && !d.confirming);
    assert!(
        s.confirmation(crate::rune_ui::controls::Paint::new(true, 1.0))
            .is_none(),
        "no confirmation dialog opens"
    );
    assert!(s.get(id).is_some(), "the card waits for deleted()");

    // A second trigger while pending does nothing.
    s.act(id, CardKey::Trash, &mut tx);
    s.ask_delete(id, &mut tx);
    s.act(id, CardKey::Close, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(s.get(id).is_some());

    // Another card's completion is ignored.
    s.deleted(id + 1, true, &mut tx);
    assert!(s.deletion.is_some() && s.get(id).is_some());

    s.deleted(id, true, &mut tx);
    assert!(s.deletion.is_none() && s.get(id).is_none());
    assert!(s.closed.iter().all(|card| card.id != id));
}

#[test]
fn default_off_delete_failure_keeps_the_card_and_shows_the_note() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // A worker failure after the delete started.
    let mut s = stack(BottomLeft);
    let id = s.cards[1].id;
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = starts.clone();
    s.delete_with = Some(Box::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        true
    }));
    let mut tx = Tx::default();
    s.act(id, CardKey::Trash, &mut tx);
    assert!(s.deletion.unwrap().pending);
    s.deleted(id, false, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(s.deletion.is_none());
    let card = s.get(id).expect("the card stays after a failed delete");
    assert_eq!(
        card.note.as_ref().map(|(note, _)| note.as_str()),
        Some("Couldn’t move to Trash")
    );

    // The worker could not start at all.
    let mut s = stack(BottomLeft);
    let id = s.cards[1].id;
    s.delete_with = Some(Box::new(|_| false));
    s.act(id, CardKey::Trash, &mut tx);
    assert!(s.deletion.is_none());
    let card = s.get(id).expect("the card stays when launch fails");
    assert_eq!(
        card.note.as_ref().map(|(note, _)| note.as_str()),
        Some("Couldn’t move to Trash")
    );
}

#[test]
fn delete_controls_name_when_confirmation_is_on_or_off() {
    fn find<'a>(node: &'a rune::rune_json::Value, key: &str) -> Option<&'a rune::rune_json::Value> {
        if node["key"].as_str() == Some(key) {
            return Some(node);
        }
        node["children"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|child| find(child, key))
    }

    for (confirm_delete, label) in [(false, "Delete"), (true, "Delete…")] {
        let mut cards = Cards::one(shot([40, 100]), false);
        cards.confirm_delete = confirm_delete;
        let mut rt = crate::rune_ui::offscreen::runtime(
            cards,
            card::view,
            PREVIEW,
            rune::Env {
                system_dark: true,
                scale: 2.,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.settle_all();
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus("card-1", true));
        rt.settle_all();
        rt.frame(0.0);
        let tree = rt.accessibility_json();
        let button = find(&tree, "card-1-delete")
            .unwrap_or_else(|| panic!("no delete button for confirm_delete={confirm_delete}"));
        assert_eq!(button["name"].as_str(), Some(label));
    }
}

#[test]
fn replaced_files_and_symlinks_never_reach_trash() {
    let dir = std::env::temp_dir().join(format!(
        "hex-stack-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("shot.png");
    let other = dir.join("original.png");
    std::fs::write(&path, b"image").unwrap();
    let identity = files::Identity::read(&path);
    assert!(files::checked_trash(&path, identity, |_| true));
    std::fs::rename(&path, &other).unwrap();
    std::fs::write(&path, b"replacement").unwrap();
    assert!(!files::checked_trash(&path, identity, |_| panic!(
        "replacement"
    )));
    std::fs::remove_file(&path).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(!files::checked_trash(&path, identity, |_| panic!(
            "symlink"
        )));
        std::fs::remove_file(&path).unwrap();
    }
    std::fs::remove_file(other).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn metadata_only_changes_still_reach_trash() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!(
        "hex-stack-meta-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("shot.png");
    std::fs::write(&path, b"image").unwrap();
    let identity = files::Identity::read(&path);
    // Bumps ctime without touching contents, like macOS tagging xattrs.
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(files::checked_trash(&path, identity, |_| true));
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn focus_menu_and_drag_each_pause_auto_close() {
    for interaction in 0..3 {
        let mut s = Cards::one(shot([80, 50]), false);
        let mut tx = Tx::default();
        let id = s.cards[0].id;
        match interaction {
            0 => s.focus_card(id, true, &mut tx),
            1 => s.menu = Some(id),
            _ => s.drag_began(id, &mut tx),
        }
        step(&mut s, 0., &mut tx, true);
        let held = AUTO_CLOSE_S + 1.;
        step(&mut s, held, &mut tx, true);
        assert!(s.get(id).is_some());
        s.focus_card(id, false, &mut tx);
        s.menu = None;
        s.drag_ended(id, &mut tx);
        step(&mut s, held + 1., &mut tx, true);
        step(&mut s, held + 1. + AUTO_CLOSE_S, &mut tx, true);
        assert!(s.get(id).is_none());
    }
}

#[test]
fn auto_close_keeps_unsaved_temporary_lease_cards_until_dismissed() {
    let mut s = Cards::still(Vec::new(), (800., 600.), None);
    let temporary_lease: Lease = std::sync::Arc::new(());
    let temporary = s.insert(shot([80, 50]), None, None, None, Some(temporary_lease));
    let restorable_lease: Lease = std::sync::Arc::new(());
    let durable = s.insert_with(
        shot([60, 40]),
        None,
        None,
        None,
        Some(restorable_lease),
        true,
    );
    let plain = s.push(shot([32, 24]), None, None);
    s.land();
    let mut tx = Tx::default();
    step(&mut s, 0., &mut tx, true);
    step(&mut s, AUTO_CLOSE_S, &mut tx, true);
    assert!(s.get(temporary).is_some(), "unsaved temporary card stays");
    assert!(s.get(durable).is_none(), "durable lease card auto-closes");
    assert!(s.get(plain).is_none(), "durable card auto-closes");
    assert!(s.closed.iter().all(|card| card.id != temporary));

    // Manual dismiss still closes a temporary card without keeping it for
    // Restore.
    s.retire(temporary);
    assert!(s.get(temporary).is_none());
    assert!(s.closed.iter().all(|card| card.id != temporary));
}

#[test]
fn overflow_keeps_a_temporary_editor_file_only_until_return() {
    let mut s = Cards::still(vec![], PREVIEW, None);
    let guard = std::sync::Arc::new(());
    let id = s.insert(shot([80, 50]), None, None, None, Some(guard.clone()));
    s.land();
    s.lend_out(id).unwrap();
    s.push(shot([80, 50]), None, None);
    assert!(s.get(id).is_none() && home(id).is_none());
    assert_eq!(std::sync::Arc::strong_count(&guard), 2);
    s.lend(id, Lent::No, &mut Tx::default());
    assert_eq!(std::sync::Arc::strong_count(&guard), 1);
    assert!(s.closed.is_empty());
}

#[test]
fn keyboard_focus_exposes_the_correct_actions_without_hover() {
    for movie in [false, true] {
        let mut capture = shot([40, 100]);
        if movie {
            capture.recording = Some(Recording {
                duration_ms: 1200,
                bytes: None,
                has_audio: false,
                words: vec![],
            });
        }
        let mut rt = crate::rune_ui::offscreen::runtime(
            Cards::one(capture, false),
            card::view,
            PREVIEW,
            rune::Env {
                system_dark: true,
                scale: 2.,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.settle_all();
        rt.frame(0.);
        assert!(rt.presented("actions-1").is_none());
        rt.update(|_, tx| tx.focus("card-1", true));
        rt.settle_all();
        rt.frame(0.);
        for key in ["copy", "delete", "dismiss", "edit"] {
            assert!(rt.presented(&format!("card-1-{key}")).is_some(), "{key}");
        }
        assert_eq!(rt.presented("card-1-pin").is_some(), !movie);
        assert_eq!(rt.presented("card-1-play").is_some(), movie);
        let (bar, _) = rt.presented("actions-1").unwrap();
        let (card, _) = rt.presented("card-1").unwrap();
        assert!(bar[0] >= card[0] && bar[0] + bar[2] <= card[0] + card[2]);
        let corner_slot = [card[0] + card[2] - 46.0, card[1] + 2.0, 44.0, 44.0];
        if movie {
            let (play, _) = rt.presented("card-1-play").unwrap();
            assert_eq!(play, corner_slot, "Play takes the screenshot Pin slot");
            let tree = rt.accessibility_json();
            let node = a11y_node(&tree, "card-1-play")
                .unwrap_or_else(|| panic!("missing Play button in a11y tree: {tree}"));
            assert_eq!(node["role"].as_str(), Some("button"));
            assert_eq!(node["name"].as_str(), Some("Play"));
        } else {
            let (pin, _) = rt.presented("card-1-pin").unwrap();
            assert_eq!(pin, corner_slot);
        }

        // Copy and Edit share one horizontal row, centered on the card.
        let (copy, _) = rt.presented("card-1-copy").unwrap();
        let (edit, _) = rt.presented("card-1-edit").unwrap();
        assert_eq!((copy[2], copy[3]), (92.0, 44.0), "movie={movie}");
        assert_eq!((edit[2], edit[3]), (44.0, 44.0), "movie={movie}");
        for target in [copy, edit] {
            assert_eq!(
                target[1] + target[3] * 0.5,
                card[1] + card[3] * 0.5,
                "movie={movie}"
            );
        }
        assert!(copy[0] + copy[2] <= edit[0], "movie={movie}");
        assert_eq!((edit[0] + 6.0) - (copy[0] + copy[2]), 8.0, "movie={movie}");
        let left = copy[0] - card[0];
        let right = card[0] + card[2] - (edit[0] + 38.0);
        assert_eq!(left, right, "movie={movie}");
    }
}

#[test]
fn play_action_is_ignored_for_screenshots() {
    let mut s = Cards::one(shot([80, 50]), false);
    let id = s.cards[0].id;
    let mut tx = Tx::default();
    s.act(id, CardKey::Play, &mut tx);
    assert_eq!(s.cards.len(), 1);
    assert_eq!(s.cards[0].id, id);
    assert_eq!(s.get(id).unwrap().lent, Lent::No);
    assert!(s.closed.is_empty(), "Play must not close a screenshot");
    assert!(s.file_drag.is_none());
    assert!(s.deletion.is_none());
}

/// Card 1 with its buttons showing. Its file doesn't exist, so Copy leaves
/// the clipboard alone.
fn hovered_card(movie: bool) -> rune::Runtime<Cards> {
    let mut capture = shot([80, 50]);
    capture.path = PathBuf::from("/nonexistent/hex-drag-test.png");
    capture.recording = movie.then(|| Recording {
        duration_ms: 1200,
        bytes: None,
        has_audio: false,
        words: vec![],
    });
    let mut cards = Cards::still(vec![capture], (420., 504.), Some(0));
    cards.confirm_delete = true;
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        (420., 504.),
        rune::Env {
            system_dark: true,
            scale: 2.,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.);
    rt
}

/// Presses the middle of `key`, moves `dx` and lets go.
fn press_and_move(rt: &mut rune::Runtime<Cards>, key: &str, dx: f32) {
    let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("no {key}"));
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    rt.pointer_move(x, y);
    rt.frame(0.);
    assert_eq!(rt.state.hovered, Some(1), "{key}");
    rt.events.clear();
    rt.pointer_down(x, y);
    rt.pointer_move(x + dx, y);
    rt.pointer_up(x + dx, y);
    rt.frame(0.);
}

fn event_path(rt: &rune::Runtime<Cards>, event: &str) -> Option<String> {
    rt.events
        .iter()
        .find_map(|e| e.strip_prefix(event).map(str::to_owned))
}

#[test]
fn dragging_from_any_button_drags_the_file_without_pressing_it() {
    for (movie, keys) in [
        (
            false,
            [
                "card-1-copy",
                "card-1-edit",
                "card-1-dismiss",
                "card-1-delete",
                "card-1-pin",
                "card-more-1",
            ],
        ),
        (
            true,
            [
                "card-1-copy",
                "card-1-edit",
                "card-1-dismiss",
                "card-1-delete",
                "card-1-play",
                "card-1-reveal",
            ],
        ),
    ] {
        for key in keys {
            let mut rt = hovered_card(movie);
            press_and_move(&mut rt, key, 12.);
            let dragged = event_path(&rt, "drag-out ").unwrap_or_else(|| panic!("no drag: {key}"));
            assert!(dragged.ends_with(key), "{dragged}");
            assert!(rt.state.action_drag, "{key}");
            assert_eq!(event_path(&rt, "press "), None, "{key}");
            let s = &rt.state;
            assert_eq!(s.get(1).map(|card| card.lent), Some(Lent::No), "{key}");
            assert!(s.menu.is_none() && s.deletion.is_none(), "{key}");
            // No host took the drag, so Rune ended it.
            assert_eq!(event_path(&rt, "drag-end Cancelled "), Some(dragged));
            assert_eq!(s.file_drag, None, "{key}");
        }
    }
}

#[test]
fn a_press_within_the_drag_threshold_still_runs_the_button() {
    for key in ["card-1-copy", "card-1-edit", "card-1-dismiss"] {
        let mut rt = hovered_card(false);
        press_and_move(&mut rt, key, 2.);
        assert_eq!(event_path(&rt, "drag-out "), None, "{key}");
        let pressed = event_path(&rt, "press ").unwrap_or_else(|| panic!("no press: {key}"));
        assert!(pressed.ends_with(key), "{pressed}");
        let lent = rt.state.get(1).map(|card| card.lent);
        match key {
            "card-1-edit" => assert_eq!(lent, Some(Lent::Lending)),
            "card-1-dismiss" => assert_eq!(lent, None),
            _ => assert_eq!(lent, Some(Lent::No)),
        }
    }
}

/// Rune gives a drag's end to the element at the path it began on, and to
/// nothing once that's gone, which would leave the card stuck in its drag.
#[test]
fn a_dragged_button_stays_mounted_unseen_until_its_drag_ends() {
    let mut rt = hovered_card(false);
    press_and_move(&mut rt, "card-1-copy", 12.);
    let path = event_path(&rt, "drag-out ").expect("a drag");
    let source = |rt: &rune::Runtime<Cards>| {
        rt.elements()
            .into_iter()
            .find(|e| e.path == path && !e.exiting)
    };

    // The drag as it stands while a host runs it, the pointer gone.
    rt.update(|s, tx| {
        s.hover(None);
        s.drag_began(1, tx);
    });
    rt.settle_all();
    rt.frame(0.);
    let held = source(&rt).expect("the button outlives the hover");
    assert!(held.drag_out && held.inert);
    assert_eq!(rt.presented("card-1-copy").unwrap().1, 0.);
    let tree = rt.accessibility_json();
    assert!(a11y_node(&tree, "card-1-copy").is_none(), "{tree}");

    // A new capture sends the card flying to another slot.
    rt.update(|s, tx| {
        s.push(shot([60, 40]), None, None);
        let card = &mut s.cards[0];
        card.flight.step(card.flight.target(), 1., 0.);
        let [x, y, w, h] = card.flight.rect();
        card.flight = flight::Flight::from_to([x, y, w, h], 1., [x, y - 156., w, h], 1.);
        assert!(!card.flight.resting());
        tx.wake_after(Duration::ZERO);
    });
    rt.frame(0.);
    assert!(source(&rt).is_some(), "the button outlives the move");

    rt.update(|s, tx| s.drag_ended(1, tx));
    rt.frame(0.);
    assert_eq!(rt.state.file_drag, None);
    assert!(source(&rt).is_none());
}

#[test]
fn stack_order_moves_newest_between_ends_for_bottom_and_top_corners() {
    use crate::app_settings::ScreenshotStackOrder::{NewestFirst, OldestFirst};
    for corner in [BottomLeft, BottomRight, TopLeft, TopRight] {
        let top = matches!(corner, TopLeft | TopRight);
        for order in [NewestFirst, OldestFirst] {
            let mut s = stack(corner);
            s.layout.order = order;
            s.land();
            let slots = s.slots();
            assert_eq!(slots[0].0, s.cards[0].id, "oldest stays first");
            assert_eq!(slots[1].0, s.cards[1].id, "newest stays last");
            let (oldest, newest) = (slots[0].1, slots[1].1);
            let newest_at_top = newest[1] < oldest[1];
            let expected_top = top == (order == NewestFirst);
            assert_eq!(newest_at_top, expected_top, "{corner:?} {order:?}");
            assert_eq!(
                order.label_for_corner(corner),
                if expected_top {
                    "Newest at top"
                } else {
                    "Newest at bottom"
                }
            );
            let in_corner = if top {
                slots
                    .iter()
                    .min_by(|a, b| a.1[1].total_cmp(&b.1[1]))
                    .map(|(id, _)| *id)
                    .unwrap()
            } else {
                slots
                    .iter()
                    .max_by(|a, b| (a.1[1] + a.1[3]).total_cmp(&(b.1[1] + b.1[3])))
                    .map(|(id, _)| *id)
                    .unwrap()
            };
            assert_eq!(
                in_corner == s.cards[1].id,
                order == NewestFirst,
                "{corner:?} {order:?}"
            );
        }
    }
}

#[test]
fn oldest_first_keeps_trim_evicting_oldest_and_inserts_newest_at_outer_end() {
    use crate::app_settings::ScreenshotStackOrder::OldestFirst;
    let screen = (800., 348.);
    let mut s = Cards::still(Vec::new(), screen, None);
    s.layout.order = OldestFirst;
    let ids: Vec<u64> = (0..4).map(|_| s.push(shot([80, 50]), None, None)).collect();
    let kept: Vec<u64> = s.cards.iter().map(|card| card.id).collect();
    assert_eq!(kept, ids[2..]);
    let retired: Vec<u64> = s.closed.iter().map(|card| card.id).collect();
    assert_eq!(retired, ids[..2]);
    let slots = s.slots();
    assert_eq!(slots[0].0, ids[2], "oldest stays first");
    assert_eq!(slots[1].0, ids[3], "newest stays last");
    assert_eq!(
        s.get(ids[3]).unwrap().flight.target(),
        slots[1].1,
        "newest targets its outer slot"
    );
    assert!(
        slots[1].1[1] < slots[0].1[1],
        "newest sits at the outer top end with the stack in a bottom corner"
    );
}

#[test]
fn changing_stack_order_reflows_an_open_stack() {
    use crate::app_settings::ScreenshotStackOrder::OldestFirst;
    let mut s = stack(BottomRight);
    let area = Some([40., 32., 900., 640.]);
    s.position_on(None, (960., 720.), area);
    let id = s.cards[1].id;
    let before = s.get(id).unwrap().flight.target();
    assert_eq!(before, s.slots()[1].1);
    s.layout.order = OldestFirst;
    s.position_on(None, (960., 720.), area);
    let after = s.get(id).unwrap().flight.target();
    assert_eq!(after, s.slots()[1].1);
    assert_ne!(before, after);
    assert_eq!(s.get(id).unwrap().flight.rect(), after);
}

fn card_runtime(cards: Cards) -> rune::Runtime<Cards> {
    let screen = cards.screen;
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        screen,
        rune::Env {
            system_dark: true,
            scale: 2.,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.);
    rt
}

fn dismiss_button(rt: &rune::Runtime<Cards>) -> rune::ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("card-1-dismiss"))
        .expect("dismiss button")
}

#[test]
fn dismiss_tooltip_names_the_saved_folder_or_not_saved() {
    let mut saved = Cards::still(vec![shot([80, 50])], (420., 504.), Some(0));
    saved.save_folder = "~/Fallback".into();
    let rt = card_runtime(saved);
    let button = dismiss_button(&rt);
    let expected_saved = crate::desktop::i18n::tr_fill(
        "Dismiss · Kept in {}",
        &crate::rune_ui::controls::folder_label(Path::new("/tmp")),
    );
    assert_eq!(button.help.as_deref(), Some(expected_saved.as_str()));
    assert_eq!(
        button.label.as_deref(),
        Some(crate::desktop::i18n::tr("Dismiss"))
    );

    let mut temporary = Cards::still(Vec::new(), (420., 504.), None);
    let lease: Lease = std::sync::Arc::new(());
    let id = temporary.insert(shot([80, 50]), None, None, None, Some(lease));
    temporary.land();
    temporary.hovered = Some(id);
    let rt = card_runtime(temporary);
    let button = dismiss_button(&rt);
    let expected_temporary = crate::desktop::i18n::tr("Dismiss · Not saved").to_owned();
    assert_eq!(button.help.as_deref(), Some(expected_temporary.as_str()));
}

#[test]
fn first_dismiss_notice_fires_once_for_saved_cards_only() {
    let mut tx = Tx::default();
    // Auto-close retires a card without the manual-dismiss notice.
    let mut auto = Cards::still(vec![shot([80, 50])], (800., 600.), None);
    auto.hint_notice_ready = true;
    step(&mut auto, 0., &mut tx, true);
    step(&mut auto, AUTO_CLOSE_S, &mut tx, true);
    assert!(auto.cards.is_empty());
    assert!(auto.hint_notices.is_empty());
    assert!(!auto.dismiss_hint_shown);

    // Overflow trim retires the oldest without the notice too.
    let mut overflow = Cards::still(Vec::new(), (800., 348.), None);
    overflow.hint_notice_ready = true;
    for _ in 0..3 {
        overflow.push(shot([80, 50]), None, None);
    }
    assert!(overflow.hint_notices.is_empty());
    assert!(!overflow.dismiss_hint_shown);

    // A temporary lease card is not saved: dismissing it shows nothing.
    let mut temporary = Cards::still(Vec::new(), (800., 600.), None);
    temporary.hint_notice_ready = true;
    let lease: Lease = std::sync::Arc::new(());
    let id = temporary.insert(shot([80, 50]), None, None, None, Some(lease));
    temporary.land();
    temporary.close(id, &mut tx);
    assert!(temporary.hint_notices.is_empty());
    assert!(!temporary.dismiss_hint_shown);

    // The first manual dismiss of a saved card shows the notice once.
    let mut saved = Cards::still(vec![shot([80, 50]), shot([60, 40])], (800., 600.), None);
    saved.hint_notice_ready = true;
    let (first, second) = (saved.cards[0].id, saved.cards[1].id);
    saved.close(first, &mut tx);
    assert_eq!(saved.hint_notices.len(), 1);
    assert_eq!(
        saved.hint_notices[0],
        crate::desktop::i18n::tr_fill(
            "Saved in {} · also in History",
            &crate::rune_ui::controls::folder_label(Path::new("/tmp")),
        )
    );
    assert!(saved.dismiss_hint_shown);
    saved.close(second, &mut tx);
    assert_eq!(
        saved.hint_notices.len(),
        1,
        "only the first dismiss shows it"
    );
}

#[test]
fn the_drag_carries_the_file_and_the_clean_capture_over_the_card() {
    let mut s = Cards::one(shot([80, 50]), true);
    let id = s.cards[0].id;
    let paint = crate::rune_ui::controls::Paint::new(true, 2.0);
    let item = card::drag::item(&s, paint, id, false).unwrap();
    assert_eq!(item.paths(), [PathBuf::from("/tmp/Hex Screenshot.png")]);
    assert!(item.drops_within_app());

    // Over the card, whichever button's bounds the drag began in.
    let image = item.drag_image().unwrap();
    let rect @ [x, y, w, h] = s.cards[0].flight.rect();
    let button = [x + 50., y + 50., 92., 44.];
    assert_eq!(image.frame(button, (x + 60., y + 60.), (1., 1.)), rect);

    let mut reader = png::Decoder::new(std::io::Cursor::new(image.png_data()))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(
        (info.width, info.height),
        ((w * 2.) as u32, (h * 2.) as u32)
    );
    let at = |x: u32, y: u32| {
        let at = ((y * info.width + x) * 4) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
    };
    assert_eq!(at(0, 0)[3], 0, "rounded corners");
    // The half-clear grey over its own dimmed cover, alike all across: no
    // buttons, veil or blur.
    let row = info.height / 2;
    let middle = at(info.width / 2, row);
    assert_eq!(middle[3], 255);
    assert!((0..info.width).all(|x| at(x, row) == middle));

    s.cards[0].lent = Lent::Lending;
    assert!(card::drag::item(&s, paint, id, false).is_none());
    s.cards[0].lent = Lent::No;
    s.confirm_delete = true;
    s.ask_delete(id, &mut Tx::default());
    assert!(card::drag::item(&s, paint, id, false).is_none());
}
