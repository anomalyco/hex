//! The Trash zone's geometry, its springs, and a drop, without a display:
//! the pointer is read from [`trash_zone::track`], as macOS's drag and the
//! overlay's poll feed it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rune::Tx;

use super::super::tests::shot;
use super::super::{
    AUTO_CLOSE_S, CARD_MAX, Cards, INSET, Lent, NOMINAL, PREVIEW, card_size, step, trash_view,
    trash_zone,
};
use super::*;

const SCREEN: (f32, f32) = (1440.0, 900.0);
const FRAME: f64 = 1.0 / 120.0;

/// A point `away` points left of `zone`'s left edge, level with its middle.
fn left_of(zone: [f32; 4], away: f32) -> [f32; 2] {
    [zone[0] - away, zone[1] + zone[3] * 0.5]
}

#[test]
fn the_zone_sits_left_of_the_stack_clear_of_every_card() {
    for screen in [NOMINAL, PREVIEW, (420.0, 560.0)] {
        let [x, y, w, h] = trash_zone::rect(screen);
        assert!(w >= 128.0 && h == 104.0, "{w} × {h}");
        assert!(x >= INSET && y >= INSET);
        let stack_left = screen.0 - INSET - CARD_MAX.0;
        assert!(x + w <= stack_left + 0.01, "over the stack on {screen:?}");
        assert_eq!(y + h, screen.1 - INSET);
        // The field that takes the drag stays on the display and never overlaps the card stack.
        let [fx, fy, fw, fh] = trash_zone::field([x, y, w, h], screen);
        assert!(fx >= 0.0 && fy >= 0.0 && fx + fw <= screen.0 && fy + fh <= screen.1);
        assert!(
            fx + fw <= stack_left.max(x + w) + 0.01,
            "trash-field overlapped card stack on {screen:?}: field={:?} stack_left={stack_left}",
            [fx, fy, fw, fh]
        );
        assert!(fw > w && fh > h);
    }
    // Its label has room in every language.
    let english = trash_zone::rect(NOMINAL)[2];
    crate::desktop::i18n::apply(Some("de"));
    let label = crate::rune_ui::capture_capsule::surface::measure(
        crate::desktop::i18n::tr("Move to Trash"),
        crate::rune_ui::capture_capsule::surface::small(),
    );
    let german = trash_zone::rect(NOMINAL)[2];
    crate::desktop::i18n::apply(Some("en"));
    assert!(german >= english && german >= label + 2.0 * trash_zone::PAD - 0.01);
}

#[test]
fn the_zone_notices_the_card_coming_and_its_grip_never_flickers() {
    let zone = trash_zone::rect(SCREEN);
    let card = [1184.0, 734.0, 240.0, 150.0];
    let pull = |away: f32, held: bool| {
        trash_zone::pull_at(zone, card, [0.0; 2], left_of(zone, away), held)
    };
    // Nothing from beyond its reach, more the nearer, all of it on the zone.
    assert_eq!(pull(trash_zone::APPROACH + 1.0, false).near, 0.0);
    let mut last = 0.0;
    for away in (0..=240).rev().step_by(4) {
        let near = pull(away as f32, false).near;
        assert!(
            near >= last,
            "nearer never reads further: {near} after {last}"
        );
        last = near;
    }
    assert_eq!(last, 1.0);
    // It takes the card just outside its edge and keeps it a little further
    // out, so a pointer resting on the edge holds one answer.
    assert!(pull(0.0, false).locked && pull(5.0, false).locked);
    assert!(!pull(8.0, false).locked, "not from that far");
    assert!(
        pull(8.0, true).locked && pull(19.0, true).locked,
        "but kept"
    );
    assert!(!pull(22.0, true).locked);
}

#[test]
fn the_drag_picture_shrinks_about_the_pointer_until_the_zone_shows_round_it() {
    let zone = trash_zone::rect(SCREEN);
    let card = [1184.0, 734.0, CARD_MAX.0, CARD_MAX.1];
    // Picked up near its top-left corner: the pointer is up and left of
    // the card's middle.
    let grab = [90.0, 60.0];
    let at = |away: f32| trash_zone::pull_at(zone, card, grab, left_of(zone, away), false);
    // Away from the zone it's the card, where the pointer holds it.
    let far = at(trash_zone::FIELD + 30.0);
    assert!(!far.shrunk);
    assert_eq!(far.frame[2..], card[2..]);
    let p = left_of(zone, trash_zone::FIELD + 30.0);
    assert_eq!(
        [far.frame[0] + 120.0, far.frame[1] + 84.0],
        [p[0] + 90.0, p[1] + 60.0]
    );
    // Across the field it shrinks with the pointer, never jumping, and never
    // grows on the way in.
    let mut last = far.frame[2];
    for step in 0..=((trash_zone::FIELD - 7.0) as usize) {
        let pull = at(trash_zone::FIELD - step as f32);
        assert!(pull.frame[2] <= last + 0.01);
        assert!(
            last - pull.frame[2] < 8.0,
            "a jump of {}",
            last - pull.frame[2]
        );
        assert!((pull.frame[2] / pull.frame[3] - CARD_MAX.0 / CARD_MAX.1).abs() < 0.01);
        last = pull.frame[2];
    }
    // Held over the zone, the largest card's picture is smaller than the
    // zone on every side: the zone shows round it instead of under it.
    let held = trash_zone::pull_at(zone, card, grab, trash_zone::center(zone), false);
    assert!(held.locked && held.shrunk);
    assert!((held.frame[2] - CARD_MAX.0 * trash_zone::PROXY_SCALE).abs() < 0.01);
    assert!(held.frame[2] < zone[2] - 24.0 && held.frame[3] < zone[3] - 24.0);
    assert!(held.frame[0] > zone[0] && held.frame[0] + held.frame[2] < zone[0] + zone[2]);
    assert!(held.frame[1] > zone[1] && held.frame[1] + held.frame[3] < zone[1] + zone[3]);
}

#[test]
fn only_the_dragged_cards_own_file_locks_and_it_drops_once() {
    trash_zone::clear();
    let zone = trash_zone::rect(NOMINAL);
    let card = [1184.0, 734.0, 240.0, 150.0];
    let inside = trash_zone::center(zone);
    let outside = left_of(zone, 60.0);
    let dragged = PathBuf::from("/tmp/dragged-card.png");
    let other = PathBuf::from("/tmp/other-file.png");

    assert_eq!(trash_zone::track(inside), None, "nothing drags yet");
    // Seed grab at drag start near the card's top-left corner; relocating the
    // stack mid-drag preserves the original grab offset, and exiting the field
    // restores the full 1.0× unshrunk frame.
    let grab_at = [card[0] + 24.0, card[1] + 20.0];
    trash_zone::publish(42, dragged.clone(), zone, card, Some(grab_at));
    assert_eq!(trash_zone::pull(), None, "no pointer read yet");
    trash_zone::relocate(42, zone, [1500.0, 900.0, 240.0, 150.0]);

    assert_eq!(trash_zone::track_file(inside, &other), None);
    assert!(!trash_zone::track_file(outside, &dragged).unwrap().locked);
    assert!(trash_zone::track_file(inside, &dragged).unwrap().locked);
    assert!(trash_zone::pull().unwrap().locked);
    let restored = trash_zone::exit_file(outside, &dragged).expect("exit restores 1x frame");
    assert_eq!([restored[2], restored[3]], [240.0, 150.0]);
    assert!(!trash_zone::pull().unwrap().shrunk);
    assert!(trash_zone::track_file(inside, &dragged).unwrap().locked);

    assert_eq!(trash_zone::take(inside, &other), None);
    assert_eq!(trash_zone::take(left_of(zone, 60.0), &dragged), None);
    let (id, from) = trash_zone::take(inside, &dragged).expect("held over the zone");
    assert_eq!(id, 42);
    assert!(trash_zone::is_swallowing(42));
    assert!(from[2] < card[2] * 0.5, "its shrunken picture: {from:?}");
    // Taken once.
    assert_eq!(trash_zone::take(inside, &dragged), None);
    assert_eq!(trash_zone::pull(), None);
    trash_zone::finish_swallow(42);
    assert!(!trash_zone::is_swallowing(42));
}

/// A zone mid-drag with the pointer `away` points off it, stepped
/// `frames` frames.
fn run(trash: &mut Trash, away: f32, frames: usize, mut each: impl FnMut(&Trash)) {
    let zone = trash.zone();
    let card = [1184.0, 734.0, 240.0, 150.0];
    for i in 0..frames {
        let held = trash.look().lock > 0.5;
        let pull = trash_zone::pull_at(zone, card, [0.0; 2], left_of(zone, away), held);
        trash.step(Some(pull), i as f64 * FRAME, FRAME, false);
        each(trash);
    }
}

#[test]
fn it_anticipates_then_grips_without_overshooting_and_the_bin_follows_through() {
    let mut trash = Trash::default();
    trash.begin(trash_zone::rect(SCREEN));
    assert_eq!(
        trash_view::scale(trash.look(), false),
        1.0,
        "at rest as it comes in"
    );

    // The card halfway in: warmer and a little larger, leaning its way, not
    // gripping.
    run(&mut trash, 80.0, 90, |_| {});
    let near = trash.look();
    assert!(near.near > 0.5 && near.near < 1.0 && near.lock < 0.01);
    assert!(
        near.lean[0] < -1.0,
        "leans toward a card on its left: {:?}",
        near.lean
    );
    assert!(trash_view::tint(near) > 0.1 && trash_view::tint(near) < 0.3);
    let anticipating = trash_view::scale(near, false);
    assert!(anticipating > 1.01 && anticipating < 1.05);

    // Over the zone: the shell snaps out and never past its grip, while the
    // bin, a beat behind, carries a little past and settles.
    let (mut shell_peak, mut bin_peak, mut gripped_at) = (0.0f32, 0.0f32, None);
    run(&mut trash, 0.0, 120, |trash| {
        let look = trash.look();
        shell_peak = shell_peak.max(trash.lock.x);
        bin_peak = bin_peak.max(look.icon);
        if look.lock > 0.95 && gripped_at.is_none() {
            gripped_at = Some(look.icon);
        }
    });
    assert!(shell_peak <= 1.0 + 1e-4, "the grip overshot: {shell_peak}");
    assert!(
        bin_peak > 1.0 && bin_peak < 1.06,
        "the bin's follow-through: {bin_peak}"
    );
    assert!(
        gripped_at.is_some_and(|bin| bin < 0.95),
        "the bin trails the shell"
    );
    let held = trash.look();
    assert!((trash_view::scale(held, false) - 1.14).abs() < 0.005);
    assert!(trash_view::tint(held) > 0.99);
    assert!(held.lean[0].abs() < 0.1, "it has the card: no more leaning");

    // Carried away again: it lets go and comes to rest.
    run(&mut trash, 400.0, 180, |_| {});
    assert!(trash.look().lock < 0.005 && trash.look().near < 0.005);
    let pull = trash_zone::pull_at(trash.zone(), [0.0; 4], [0.0; 2], [0.0, 0.0], false);
    assert!(
        !trash.step(Some(pull), 9.0, FRAME, false),
        "at rest, nothing moves"
    );
}

fn dragging() -> (Cards, u64, [f32; 4]) {
    dragging_with_confirm(true)
}

fn dragging_with_confirm(confirm_delete: bool) -> (Cards, u64, [f32; 4]) {
    trash_zone::clear();
    let mut cards = Cards::still(vec![shot([800, 600]), shot([1440, 900])], SCREEN, None);
    cards.confirm_delete = confirm_delete;
    let id = cards.cards[1].id;
    cards.drag_began_with(id, &mut Tx::default(), true);
    let zone = cards.trash.zone();
    (cards, id, zone)
}

#[test]
fn card_drag_state_requires_the_lab_and_blocks_auto_close() {
    trash_zone::clear();
    let mut cards = Cards::still(
        vec![shot([800, 600]), shot([800, 600])],
        (800.0, 600.0),
        None,
    );
    let mut tx = Tx::default();
    let (older, newer) = (cards.cards[0].id, cards.cards[1].id);

    // Lab off: nothing drags to the Trash.
    cards.drag_began_with(newer, &mut tx, false);
    assert_eq!(cards.dragging, None);
    assert_eq!(trash_zone::track([0.0; 2]), None);

    cards.drag_began_with(newer, &mut tx, true);
    assert_eq!(cards.dragging, Some(newer));
    let zone = trash_zone::rect(cards.screen);
    assert_eq!(cards.trash.zone(), zone);
    assert!(trash_zone::track(trash_zone::center(zone)).unwrap().locked);

    // While dragging, the dragged card does not auto-close; the other does.
    step(&mut cards, 0.0, &mut tx, true);
    step(&mut cards, AUTO_CLOSE_S, &mut tx, true);
    assert_eq!(cards.cards.len(), 1);
    assert_eq!(cards.cards[0].id, newer);
    assert_ne!(cards.cards[0].id, older);

    // Let go anywhere else: the drag and its target are forgotten.
    cards.drag_ended(newer, &mut tx);
    assert_eq!(cards.dragging, None);
    assert_eq!(trash_zone::track(trash_zone::center(zone)), None);

    // A card open in the editor can't be dragged to the Trash.
    cards.cards[0].lent = Lent::Lending;
    cards.drag_began_with(newer, &mut tx, true);
    assert_eq!(cards.dragging, None);
}

#[test]
fn a_drop_swallows_the_card_into_the_bin_and_the_zone_gulps_then_leaves() {
    let (mut cards, id, zone) = dragging();
    let mut tx = Tx::default();
    let size = card_size(&cards.get(id).unwrap().shot);
    let path = cards.get(id).unwrap().shot.path.clone();

    // Carried onto the zone and held there until it grips.
    let mut now = 0.0;
    for _ in 0..60 {
        trash_zone::track(trash_zone::center(zone));
        step(&mut cards, now, &mut tx, false);
        now += FRAME;
    }
    assert!(cards.trash.look().lock > 0.95);

    // Let go: macOS hands over the card and where its picture was.
    let (taken, from) = trash_zone::take(trash_zone::center(zone), &path).unwrap();
    assert_eq!(taken, id);
    cards.swallow(taken, from, &mut tx);
    assert!(cards.get(id).is_some() && cards.dragging.is_none());
    let deletion = cards.deletion.unwrap();
    assert!(deletion.id == id && deletion.confirming && !deletion.pending);
    assert!(cards.closed.is_empty());
    assert_eq!(
        cards.cards.len(),
        2,
        "the file is still awaiting confirmation"
    );
    // Its picture starts exactly where the drag left it: no jump.
    let (_, first, alpha) = cards.trash.ghost().unwrap();
    assert_eq!((first, alpha), (from, 1.0));

    let mouth = trash_zone::mouth(zone);
    let far = |[x, y, w, h]: [f32; 4]| {
        ((x + w * 0.5 - mouth[0]).powi(2) + (y + h * 0.5 - mouth[1]).powi(2)).sqrt()
    };
    let (mut last, mut dip, mut frames) = (first, 0.0f32, 0);
    let start = now;
    while cards.trash.swallowing() {
        step(&mut cards, now, &mut tx, false);
        now += FRAME;
        frames += 1;
        assert!(frames < 240, "the zone never let go");
        dip = dip.min(cards.trash.look().gulp);
        let Some((_, rect, alpha)) = cards.trash.ghost() else {
            break;
        };
        // Always toward the bin, always smaller, always fainter.
        assert!(far(rect) <= far(last) + 0.01 && rect[2] <= last[2] + 0.01);
        assert!((0.0..=1.0).contains(&alpha));
        last = rect;
        // The overlay stays up for it, though the stack might be empty.
        assert!(cards.leaving.is_none());
    }
    // It ends in the bin at a fifth of its card, all but gone.
    assert!(far(last) < 1.0, "{last:?} vs {mouth:?}");
    assert!((last[2] - size.0 * SWALLOW_SCALE).abs() < 0.5);
    // The zone closed on it once it was in, and then let go.
    assert!(dip < -0.05 && dip > -0.12, "the gulp: {dip}");
    assert!((now - start - SWALLOW_S).abs() < 0.02);
    assert!(cards.trash.ghost().is_none());
}

#[test]
fn reduce_motion_keeps_the_tint_and_drops_every_move() {
    let (mut cards, id, zone) = dragging();
    cards.reduced.set(true);
    let mut tx = Tx::default();
    trash_zone::track(trash_zone::center(zone));
    step(&mut cards, 0.0, &mut tx, false);
    let look = cards.trash.look();
    // Held at once: tinted, no growing, leaning or lifting to wait for.
    assert_eq!((look.near, look.lock), (1.0, 1.0));
    assert_eq!(trash_view::scale(look, true), 1.0);
    assert!(trash_view::tint(look) > 0.99);
    assert_eq!(look.lean, [0.0; 2]);

    let path = cards.get(id).unwrap().shot.path.clone();
    let (taken, from) = trash_zone::take(trash_zone::center(zone), &path).unwrap();
    cards.swallow(taken, from, &mut tx);
    let mut now = FRAME;
    let mut last = 1.0f32;
    while let Some((_, rect, alpha)) = cards.trash.ghost() {
        // Its picture only fades where it was let go.
        assert_eq!(rect, from);
        assert!(alpha <= last);
        last = alpha;
        step(&mut cards, now, &mut tx, false);
        now += FRAME;
        assert_eq!(cards.trash.look().gulp, 0.0);
    }
    assert!(last < 0.1, "faded before it went: {last}");
}

#[test]
fn drag_end_before_swallow_never_flashes_card_and_second_drag_preserves_first_ghost() {
    let (mut cards, id1, zone) = dragging();
    let id0 = cards.cards[0].id;
    let mut tx = Tx::default();

    // Stationary drag settles and stops requesting 120 Hz redraws (`step == false`).
    let mut now = 0.0;
    trash_zone::track([200.0, 200.0]);
    for _ in 0..80 {
        step(&mut cards, now, &mut tx, false);
        now += FRAME;
    }
    assert!(
        !step(&mut cards, now, &mut tx, false),
        "settled stationary drag must not trigger GPU redraws"
    );

    // `performDragOperation:` calls `trash_zone::take(...)` synchronously, then
    // AppKit fires `on_drag_end` BEFORE the queued `swallow` runs on the overlay:
    // `cards.dragging` stays `Some(id1)` so the card never flashes back to opacity 1.
    let path1 = cards.get(id1).unwrap().shot.path.clone();
    let (taken1, from1) = trash_zone::take(trash_zone::center(zone), &path1).unwrap();
    assert_eq!(taken1, id1);
    cards.drag_ended(id1, &mut tx);
    assert_eq!(
        cards.dragging,
        Some(id1),
        "pending swallow keeps card ghosted until the confirmation opens"
    );
    cards.swallow(id1, from1, &mut tx);
    assert_eq!(cards.dragging, None);
    assert!(!trash_zone::is_swallowing(id1));
    assert_eq!(cards.trash.ghosts().count(), 1);

    // Step 2 frames into the first card's 0.44 s swallow, then start dragging the
    // second card (`id0`): the first card's swallow ghost stays alive instead of vanishing!
    step(&mut cards, now + FRAME, &mut tx, false);
    step(&mut cards, now + FRAME * 2.0, &mut tx, false);
    cards.cancel_delete(&mut tx);
    cards.drag_began_with(id0, &mut tx, true);
    assert_eq!(cards.dragging, Some(id0));
    assert_eq!(
        cards.trash.ghosts().count(),
        1,
        "starting a second drag must preserve the first card's in-flight swallow ghost"
    );
    let path0 = cards.get(id0).unwrap().shot.path.clone();
    let (_, from0) = trash_zone::take(trash_zone::center(zone), &path0).unwrap();
    cards.swallow(id0, from0, &mut tx);
    assert_eq!(cards.trash.ghosts().count(), 2);
}

/// A drag-to-trash drop follows confirm_delete: off deletes at once and
/// waits for the result, while on keeps the existing dialog first.
#[test]
fn drop_delete_follows_confirm_delete_and_handles_success_and_failure() {
    let mut tx = Tx::default();

    // Confirm off, success: one immediate delete, card waits then leaves.
    let (mut cards, id, zone) = dragging_with_confirm(false);
    let path = cards.get(id).unwrap().shot.path.clone();
    let (taken, from) = trash_zone::take(trash_zone::center(zone), &path).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = starts.clone();
    cards.delete_with = Some(Box::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        true
    }));
    cards.swallow(taken, from, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    let deletion = cards.deletion.expect("pending delete");
    assert!(deletion.id == id && deletion.pending && !deletion.confirming);
    assert!(cards.dragging.is_none());
    assert!(cards.get(id).is_some());
    cards.ask_delete(id, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 1, "duplicate drop ignored");
    cards.deleted(id, true, &mut tx);
    assert!(cards.get(id).is_none() && cards.deletion.is_none());
    assert!(cards.closed.iter().all(|card| card.id != id));

    // Confirm off, worker failure: the card returns to view with the note.
    let (mut cards, id, zone) = dragging_with_confirm(false);
    let path = cards.get(id).unwrap().shot.path.clone();
    let (taken, from) = trash_zone::take(trash_zone::center(zone), &path).unwrap();
    cards.delete_with = Some(Box::new(|_| true));
    cards.swallow(taken, from, &mut tx);
    assert!(cards.deletion.unwrap().pending);
    assert!(cards.trash.swallowing());
    cards.deleted(id, false, &mut tx);
    assert!(cards.deletion.is_none());
    assert!(cards.get(id).is_some());
    assert_eq!(
        cards
            .get(id)
            .unwrap()
            .note
            .as_ref()
            .map(|(note, _)| note.as_str()),
        Some("Couldn’t move to Trash")
    );
    assert!(cards.dragging.is_none());
    assert!(!cards.trash.swallowing(), "failed delete drops its ghost");

    // Confirm off, launch failure: the card stays with the note.
    let (mut cards, id, zone) = dragging_with_confirm(false);
    let path = cards.get(id).unwrap().shot.path.clone();
    let (taken, from) = trash_zone::take(trash_zone::center(zone), &path).unwrap();
    cards.delete_with = Some(Box::new(|_| false));
    cards.swallow(taken, from, &mut tx);
    assert!(cards.deletion.is_none());
    assert!(cards.get(id).is_some());
    assert_eq!(
        cards
            .get(id)
            .unwrap()
            .note
            .as_ref()
            .map(|(note, _)| note.as_str()),
        Some("Couldn’t move to Trash")
    );
    assert!(cards.dragging.is_none());
    assert!(!cards.trash.swallowing());

    // Confirm on: the drop still waits for the confirmation dialog.
    let (mut cards, id, zone) = dragging_with_confirm(true);
    let path = cards.get(id).unwrap().shot.path.clone();
    let (taken, from) = trash_zone::take(trash_zone::center(zone), &path).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = starts.clone();
    cards.delete_with = Some(Box::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        true
    }));
    cards.swallow(taken, from, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    let deletion = cards.deletion.unwrap();
    assert!(deletion.id == id && deletion.confirming && !deletion.pending);
    assert!(cards.dragging.is_none());
    assert!(cards.get(id).is_some());
    cards.confirm_delete_file(id, &mut tx);
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(cards.deletion.unwrap().pending);
    cards.deleted(id, true, &mut tx);
    assert!(cards.get(id).is_none());
}

#[test]
fn the_choreography_stays_in_the_house_springs() {
    const {
        // Following the pointer and gripping: critically damped.
        assert!(NEAR.bounce == 0.0 && LOCK.bounce == 0.0 && LOCK.duration <= 0.22);
        assert!(SWALLOW.bounce == 0.0 && SWALLOW_FADE.bounce == 0.0);
        assert!(SWALLOW_S < 0.5);
    }
    assert_eq!(ICON, crate::rune_hud::spring::MORPH);
    assert_eq!(SWALLOW, flight::FLY_OUT);
}
