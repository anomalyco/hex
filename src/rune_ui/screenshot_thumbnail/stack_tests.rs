use super::tests::shot;
use super::*;
use crate::app_settings::ScreenshotCorner::{self, *};

fn stack(corner: ScreenshotCorner) -> Cards {
    let mut s = Cards::still(vec![shot([80, 50]), shot([60, 40])], (960., 720.), None);
    s.layout.corner = corner;
    // Visible area on a display whose menu bar and dock aren't symmetric.
    s.layout.area = Some([40., 32., 900., 640.]);
    s.land();
    s
}

#[test]
fn four_corners_share_slots_entry_exit_drag_and_editor_home() {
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
        let [fx, _, fw, _] = s.field();
        assert!(if left { fx >= x + w } else { fx + fw <= x });
        let [zx, zy, zw, zh] = s.zone();
        assert!(zx >= fx && zx + zw <= fx + fw);
        assert_eq!(zy, if top { y } else { y + h - zh });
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
    fn find<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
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

#[test]
fn focus_menu_and_drag_each_pause_auto_close() {
    for interaction in 0..3 {
        let mut s = Cards::one(shot([80, 50]), false);
        let mut tx = Tx::default();
        let id = s.cards[0].id;
        match interaction {
            0 => s.focus_card(id, true, &mut tx),
            1 => s.menu = Some(id),
            _ => s.file_drag = Some(id),
        }
        step(&mut s, 0., &mut tx, true);
        step(&mut s, 6., &mut tx, true);
        assert!(s.get(id).is_some());
        s.focus_card(id, false, &mut tx);
        s.menu = None;
        s.drag_ended(id, &mut tx);
        step(&mut s, 7., &mut tx, true);
        step(&mut s, 7. + AUTO_CLOSE_S, &mut tx, true);
        assert!(s.get(id).is_none());
    }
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
        assert_eq!(rt.presented("card-1-pin").is_none(), movie);
        let (bar, _) = rt.presented("actions-1").unwrap();
        let (card, _) = rt.presented("card-1").unwrap();
        assert!(bar[0] >= card[0] && bar[0] + bar[2] <= card[0] + card[2]);
    }
}
