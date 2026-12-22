use rune::{GesturePhase, Mods, Tx, WheelEvent};

use super::tests::shot;
use super::*;
use crate::app_settings::ScreenshotCorner::{self, *};

fn wheel(dx: f32, dy: f32, phase: GesturePhase, time: f64) -> WheelEvent {
    WheelEvent::new(dx, dy)
        .phase(phase)
        .precise(true)
        .time(Some(time))
}

fn cards_at(corner: ScreenshotCorner, count: usize) -> Cards {
    let shots = (0..count).map(|_| shot([80, 50])).collect();
    let mut s = Cards::still(shots, (960.0, 720.0), None);
    s.layout.corner = corner;
    s.land();
    s
}

fn runtime(cards: Cards) -> rune::Runtime<Cards> {
    let screen = cards.screen;
    let mut rt = crate::rune_ui::offscreen::runtime(
        cards,
        card::view,
        screen,
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.frame(0.0);
    rt
}

fn region_contains(regions: &[[f32; 4]], x: f32, y: f32) -> bool {
    regions
        .iter()
        .any(|&[x0, y0, x1, y1]| x >= x0 && x <= x1 && y >= y0 && y <= y1)
}

#[test]
fn outward_swipe_past_threshold_dismisses_and_preserves_closed_for_restore() {
    for (corner, sign) in [
        (BottomRight, 1.0_f32),
        (TopRight, 1.0),
        (BottomLeft, -1.0),
        (TopLeft, -1.0),
    ] {
        let mut s = cards_at(corner, 1);
        let id = s.cards[0].id;
        let width = s.get(id).unwrap().flight.rect()[2];
        let mut tx = Tx::default();

        assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx));
        // Push past 35% of card width slowly so distance (not velocity) triggers dismiss.
        let travel = width * 0.36;
        assert!(s.wheel(
            id,
            wheel(sign * travel * 0.5, 0.0, GesturePhase::Moved, 0.3),
            &mut tx
        ));
        assert!(s.wheel(
            id,
            wheel(sign * travel * 0.5, 0.0, GesturePhase::Moved, 0.6),
            &mut tx
        ));
        assert!(
            (s.swipe_offset(id) - sign * travel).abs() < 1e-3,
            "{corner:?}"
        );
        assert!(s.swipe_active(id), "{corner:?}");

        assert!(s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.65), &mut tx));
        assert!(s.get(id).is_none(), "{corner:?}");
        assert!(!s.swipe_active(id), "{corner:?}");
        assert_eq!(s.swipe_offset(id), 0.0, "{corner:?}");
        assert!(
            s.closed.iter().any(|card| card.id == id),
            "dismissed card kept for Restore Last Capture ({corner:?})"
        );
    }
}

#[test]
fn outward_fast_flick_dismisses_with_small_distance() {
    let mut s = cards_at(BottomRight, 1);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 1.000), &mut tx));
    assert!(s.wheel(id, wheel(10.0, 0.0, GesturePhase::Moved, 1.016), &mut tx));
    assert!(s.wheel(id, wheel(6.0, 0.0, GesturePhase::Moved, 1.028), &mut tx));
    // 16 pt total (>= 12 pt) and well above 420 pt/s, though far below 35% width (71.4 pt).
    assert!((s.swipe_offset(id) - 16.0).abs() < 1e-3);
    assert!(s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 1.036), &mut tx));
    assert!(s.get(id).is_none());
    assert!(s.closed.iter().any(|card| card.id == id));

    // Below 12 pt even a very fast flick does not dismiss.
    let mut short = cards_at(BottomRight, 1);
    let sid = short.cards[0].id;
    short.wheel(sid, wheel(0.0, 0.0, GesturePhase::Began, 2.000), &mut tx);
    short.wheel(sid, wheel(10.0, 0.0, GesturePhase::Moved, 2.010), &mut tx);
    short.wheel(sid, wheel(0.0, 0.0, GesturePhase::Ended, 2.015), &mut tx);
    assert!(short.get(sid).is_some());
    assert!(!short.swipe_active(sid));
}

#[test]
fn short_outward_swipe_springs_back_to_zero_without_dismissing() {
    let mut s = cards_at(BottomRight, 1);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx);
    s.wheel(id, wheel(36.0, 0.0, GesturePhase::Moved, 0.2), &mut tx);
    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.4), &mut tx);
    assert!(s.get(id).is_some());
    assert!(!s.swipe_active(id));
    assert!((s.swipe_offset(id) - 36.0).abs() < 1e-3);
    assert!(s.swipe_opacity(36.0, CARD_MAX.0) < 1.0);

    let mut landed = false;
    for frame in 0..120 {
        let now = 0.4 + f64::from(frame) / 60.0;
        let changed = step(&mut s, now, &mut tx, false);
        if s.swipe_offset(id) == 0.0 {
            assert!(changed, "final landing frame must request a redraw");
            landed = true;
            break;
        }
    }
    assert!(landed, "spring-back settled to 0");
    assert!(s.get(id).is_some());
    assert!(s.closed.is_empty());
}

#[test]
fn inward_swipe_rubber_bands_and_never_dismisses_in_all_four_corners() {
    for (corner, sign) in [
        (BottomLeft, -1.0_f32),
        (BottomRight, 1.0),
        (TopLeft, -1.0),
        (TopRight, 1.0),
    ] {
        let mut s = cards_at(corner, 1);
        let id = s.cards[0].id;
        let mut tx = Tx::default();
        let inward_dir = -sign;

        s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx);
        s.wheel(
            id,
            wheel(inward_dir * 48.0, 0.0, GesturePhase::Moved, 0.016),
            &mut tx,
        );
        let mid = s.swipe_offset(id);
        assert!(mid * inward_dir > 0.0, "moves slightly inward ({corner:?})");
        assert!(
            (mid.abs() - 24.0).abs() < 1e-3,
            "48 / (1 + 48/48) = 24 ({corner:?}, got {mid})"
        );
        assert_eq!(
            s.swipe_opacity(mid, CARD_MAX.0),
            1.0,
            "inward rubber-band keeps full opacity ({corner:?})"
        );

        s.wheel(
            id,
            wheel(inward_dir * 400.0, 0.0, GesturePhase::Moved, 0.032),
            &mut tx,
        );
        let capped = s.swipe_offset(id);
        assert!(
            (capped.abs() - 32.0).abs() < 1e-3,
            "rubber-band caps at 32 pt ({corner:?}, got {capped})"
        );

        s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.040), &mut tx);
        assert!(s.get(id).is_some(), "inward never dismisses ({corner:?})");
        assert!(!s.swipe_active(id), "{corner:?}");
    }
}

#[test]
fn cancelled_gesture_springs_back_without_dismissing() {
    let mut s = cards_at(BottomRight, 1);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx);
    s.wheel(id, wheel(120.0, 0.0, GesturePhase::Moved, 0.016), &mut tx);
    assert!(s.swipe_active(id));
    let cancel = wheel(0.0, 0.0, GesturePhase::Ended, 0.024).cancelled(true);
    assert!(s.wheel(id, cancel, &mut tx));
    assert!(s.get(id).is_some());
    assert!(!s.swipe_active(id));
    assert_eq!(s.swipe_offset(id), 120.0);

    // Zero release velocity on cancel: first step moves strictly back toward 0.
    step(&mut s, 0.024, &mut tx, false);
    step(&mut s, 0.040, &mut tx, false);
    assert!(s.swipe_offset(id) < 120.0);

    for i in 2..120 {
        step(&mut s, 0.024 + f64::from(i) / 60.0, &mut tx, false);
        if s.swipe_offset(id) == 0.0 {
            break;
        }
    }
    assert_eq!(s.swipe_offset(id), 0.0);
    assert!(s.closed.is_empty());
}

#[test]
fn vertical_and_vertical_dominant_scrolls_are_declined() {
    let mut s = cards_at(BottomRight, 1);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    // Pure vertical after zero-delta Began.
    assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx));
    assert!(!s.wheel(id, wheel(0.0, -2.0, GesturePhase::Moved, 0.016), &mut tx));
    assert!(!s.wheel(id, wheel(0.0, -20.0, GesturePhase::Moved, 0.032), &mut tx));
    // Once rejected vertically, later horizontal drift in the same gesture stays rejected.
    assert!(!s.wheel(id, wheel(100.0, 0.0, GesturePhase::Moved, 0.048), &mut tx));
    assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.064), &mut tx));
    assert_eq!(s.swipe_offset(id), 0.0);
    assert!(!s.swipe_active(id));
    assert!(s.get(id).is_some());

    // Diagonal vertical-dominant (|dy| >= 3 and |dy| >= |dx| * 1.25).
    assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.2), &mut tx));
    assert!(!s.wheel(id, wheel(2.0, -3.0, GesturePhase::Moved, 0.216), &mut tx));
    assert!(!s.wheel(id, wheel(80.0, 0.0, GesturePhase::Moved, 0.232), &mut tx));
    assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.248), &mut tx));
    assert_eq!(s.swipe_offset(id), 0.0);
    assert!(s.get(id).is_some());
}

#[test]
fn notched_wheel_and_modified_wheel_are_ignored() {
    let mut s = cards_at(BottomRight, 1);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    let notched = WheelEvent::new(120.0, 0.0)
        .phase(GesturePhase::Moved)
        .precise(false);
    assert!(!s.wheel(id, notched, &mut tx));
    assert_eq!(s.swipe_offset(id), 0.0);

    for mods in [
        Mods {
            cmd: true,
            ..Default::default()
        },
        Mods {
            ctrl: true,
            ..Default::default()
        },
        Mods {
            alt: true,
            ..Default::default()
        },
        Mods {
            shift: true,
            ..Default::default()
        },
    ] {
        let ev = wheel(120.0, 0.0, GesturePhase::Moved, 0.1).mods(mods);
        assert!(!s.wheel(id, ev, &mut tx));
        assert_eq!(s.swipe_offset(id), 0.0);
        assert!(!s.swipe_active(id));
    }
}

#[test]
fn active_swipe_pauses_auto_close_blocks_trim_and_swallows_trailing_momentum() {
    // Room for exactly two 144 pt cards (24 inset top/bottom + 12 gap = 348).
    let mut s = Cards::still(vec![shot([80, 50]), shot([60, 40])], (800.0, 348.0), None);
    let (oldest, newer) = (s.cards[0].id, s.cards[1].id);
    let mut tx = Tx::default();

    // Start swiping `oldest`.
    s.wheel(oldest, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx);
    s.wheel(
        oldest,
        wheel(100.0, 0.0, GesturePhase::Moved, 0.016),
        &mut tx,
    );
    assert!(s.busy(oldest));

    // Auto-close does not expire `oldest` while active.
    step(&mut s, 0.0, &mut tx, true);
    step(&mut s, AUTO_CLOSE_S + 5.0, &mut tx, true);
    assert!(s.get(oldest).is_some());

    // Trim skips `oldest` while active, evicting `newer` instead.
    let newest = s.push(shot([32, 24]), None, None);
    let ids: Vec<u64> = s.cards.iter().map(|c| c.id).collect();
    assert_eq!(ids, vec![oldest, newest]);
    assert!(s.get(newer).is_none());

    // Dismiss `oldest` via swipe.
    s.wheel(oldest, wheel(0.0, 0.0, GesturePhase::Ended, 0.024), &mut tx);
    assert!(s.get(oldest).is_none());

    // Settle `newest` into the slot and send trailing momentum from the dismiss flick.
    s.land();
    assert!(s.wheel(
        newest,
        wheel(0.0, 0.0, GesturePhase::Began, 0.04).momentum(true),
        &mut tx
    ));
    assert!(s.wheel(
        newest,
        wheel(200.0, 0.0, GesturePhase::Moved, 0.056).momentum(true),
        &mut tx
    ));
    assert!(s.wheel_root(wheel(0.0, 0.0, GesturePhase::Ended, 0.072).momentum(true)));
    assert!(s.get(newest).is_some());
    assert_eq!(s.swipe_offset(newest), 0.0);

    // Stray momentum after momentum ended is ignored (returns false).
    assert!(!s.wheel(
        newest,
        wheel(200.0, 0.0, GesturePhase::Moved, 0.09).momentum(true),
        &mut tx
    ));

    // Auto-close also pauses while a card is springing back (non-zero offset).
    s.wheel(newest, wheel(0.0, 0.0, GesturePhase::Began, 1.0), &mut tx);
    s.wheel(newest, wheel(20.0, 0.0, GesturePhase::Moved, 1.2), &mut tx);
    s.wheel(newest, wheel(0.0, 0.0, GesturePhase::Ended, 1.4), &mut tx);
    assert!(s.swipe_offset(newest) > 0.0);
    step(&mut s, 1.4, &mut tx, true);
    assert!(s.get(newest).unwrap().idle.is_none());
}

#[test]
fn catching_mid_spring_back_resumes_from_current_offset() {
    let mut s = cards_at(BottomRight, 1);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx);
    s.wheel(id, wheel(50.0, 0.0, GesturePhase::Moved, 0.2), &mut tx);
    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.4), &mut tx);
    step(&mut s, 0.4, &mut tx, false);
    step(&mut s, 0.43, &mut tx, false);
    step(&mut s, 0.46, &mut tx, false);
    let caught = s.swipe_offset(id);
    assert!(caught > 5.0 && caught < 50.0, "mid spring-back: {caught}");

    assert!(!s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.46), &mut tx));
    assert!(s.wheel(id, wheel(10.0, 0.0, GesturePhase::Moved, 0.476), &mut tx));
    assert!(s.swipe_active(id));
    assert!(
        (s.swipe_offset(id) - (caught + 10.0)).abs() < 1e-3,
        "resumed from {caught} without jumping to 0 (got {})",
        s.swipe_offset(id)
    );
}

#[test]
fn busy_or_flying_cards_ignore_new_swipes_but_active_swipe_survives_slot_shift() {
    let mut tx = Tx::default();
    for kind in 0..4 {
        let mut s = cards_at(BottomRight, 1);
        let id = s.cards[0].id;
        match kind {
            0 => s.menu = Some(id),
            1 => s.drag_began(id, &mut tx),
            2 => {
                s.confirm_delete = true;
                s.ask_delete(id, &mut tx);
            }
            _ => {
                s.lend_out(id).unwrap();
            }
        }
        assert!(
            !s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx),
            "{kind}"
        );
        assert!(
            !s.wheel(id, wheel(60.0, 0.0, GesturePhase::Moved, 0.016), &mut tx),
            "{kind}"
        );
        assert_eq!(s.swipe_offset(id), 0.0, "{kind}");
    }

    // A newly pushed, still-flying card ignores starting a swipe.
    let mut s = cards_at(BottomRight, 1);
    let first = s.cards[0].id;
    let flying = s.push(shot([60, 40]), None, None);
    assert!(!s.get(flying).unwrap().flight.resting());
    assert!(!s.wheel(
        flying,
        wheel(60.0, 0.0, GesturePhase::Moved, 0.016),
        &mut tx
    ));
    assert_eq!(s.swipe_offset(flying), 0.0);

    // An in-progress swipe on `first` keeps updating even when `first` starts
    // flying vertically into a new slot.
    s.land();
    s.wheel(first, wheel(0.0, 0.0, GesturePhase::Began, 0.1), &mut tx);
    s.wheel(first, wheel(30.0, 0.0, GesturePhase::Moved, 0.116), &mut tx);
    let [x, y, w, h] = s.get(first).unwrap().flight.rect();
    s.cards[0].flight = flight::Flight::from_to([x, y, w, h], 1.0, [x, y - 156.0, w, h], 1.0);
    assert!(!s.get(first).unwrap().flight.resting());
    assert!(s.wheel(first, wheel(60.0, 0.0, GesturePhase::Moved, 0.2), &mut tx));
    assert!((s.swipe_offset(first) - 90.0).abs() < 1e-3);
    assert!(s.wheel(first, wheel(0.0, 0.0, GesturePhase::Ended, 0.216), &mut tx));
    assert!(s.get(first).is_none());
}

#[test]
fn reduce_motion_snaps_spring_back_and_still_dismisses_past_threshold() {
    let mut s = cards_at(BottomRight, 1);
    s.reduced.set(true);
    let id = s.cards[0].id;
    let mut tx = Tx::default();

    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.0), &mut tx);
    s.wheel(id, wheel(30.0, 0.0, GesturePhase::Moved, 0.2), &mut tx);
    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 0.4), &mut tx);
    assert_eq!(
        s.swipe_offset(id),
        0.0,
        "snaps immediately with Reduce Motion"
    );
    assert!(s.get(id).is_some());

    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Began, 0.6), &mut tx);
    s.wheel(id, wheel(100.0, 0.0, GesturePhase::Moved, 0.8), &mut tx);
    s.wheel(id, wheel(0.0, 0.0, GesturePhase::Ended, 1.0), &mut tx);
    assert!(s.get(id).is_none());
}

#[test]
fn runtime_wheel_over_action_button_moves_card_keeps_hit_guard_and_dismisses() {
    let cards = Cards::still(vec![shot([80, 50])], (420.0, 504.0), Some(0));
    let mut rt = runtime(cards);
    let ([bx, by, bw, bh], _) = rt.presented("card-1-copy").expect("copy button visible");
    let (px, py) = (bx + bw * 0.5, by + bh * 0.5);
    let (rest_rect, _) = rt.presented("card-1").expect("card-1 visible");

    // Root's `on_wheel` must not add the full screen as an overlay hit region.
    assert!(
        !region_contains(rt.hit_regions(), 4.0, 4.0),
        "empty overlay corner stays click-through: {:?}",
        rt.hit_regions()
    );

    rt.pointer_move(px, py);
    rt.frame(0.0);

    // Zero-delta Began followed by slow sub-threshold horizontal deltas must
    // still reach the card across frames and lock once total dx >= 3 pt.
    rt.wheel_event(wheel(0.0, 0.0, GesturePhase::Began, 0.0).at(px, py));
    rt.frame(0.008);
    assert_eq!(rt.state.swipe_offset(1), 0.0);

    rt.wheel_event(wheel(1.5, 0.0, GesturePhase::Moved, 0.008).at(px, py));
    rt.frame(0.008);
    assert_eq!(rt.state.swipe_offset(1), 0.0);

    rt.wheel_event(wheel(2.0, 0.0, GesturePhase::Moved, 0.016).at(px, py));
    rt.frame(0.008);
    assert!((rt.state.swipe_offset(1) - 3.5).abs() < 1e-3);
    assert!(rt.state.swipe_active(1));
    assert!(
        !rt.elements()
            .into_iter()
            .any(|e| e.key.as_deref() == Some("actions-1") && !e.exiting),
        "action buttons hide during swipe"
    );

    // Slide the card completely past the stationary pointer; the resting-slot
    // guard must keep `(px, py)` inside `hit_regions()`.
    rt.wheel_event(wheel(240.0, 0.0, GesturePhase::Moved, 0.032).at(px, py));
    rt.frame(0.008);
    let (moved_rect, opacity) = rt.presented("card-1").expect("card-1 shifted");
    assert!((moved_rect[0] - (rest_rect[0] + 243.5)).abs() < 1e-2);
    assert!(opacity < 1.0);
    assert!(rt.presented("card-1-swipe-guard").is_some());
    assert!(
        region_contains(rt.hit_regions(), px, py),
        "resting-slot guard keeps pointer hit while swiping: {:?}",
        rt.hit_regions()
    );

    // Releasing dismisses the card and removes the guard immediately.
    rt.wheel_event(wheel(0.0, 0.0, GesturePhase::Ended, 0.040).at(px, py));
    rt.frame(0.008);
    assert!(rt.state.get(1).is_none());
    assert!(rt.presented("card-1-swipe-guard").is_none());
    assert!(
        !region_contains(rt.hit_regions(), px, py),
        "guard disappears after release: {:?}",
        rt.hit_regions()
    );
}

#[test]
fn runtime_vertical_scroll_stays_put_and_trailing_momentum_is_swallowed() {
    let cards = Cards::still(vec![shot([80, 50]), shot([60, 40])], (420.0, 504.0), None);
    let bottom_id = cards.cards[1].id;
    let top_id = cards.cards[0].id;
    let mut rt = runtime(cards);
    let ([x, y, w, h], _) = rt
        .presented(&format!("card-{bottom_id}"))
        .expect("bottom card");
    let (px, py) = (x + w * 0.5, y + h * 0.5);

    // Vertical scroll over the card after zero-delta Began leaves it untouched.
    rt.wheel_event(wheel(0.0, 0.0, GesturePhase::Began, 0.0).at(px, py));
    rt.frame(0.008);
    rt.wheel_event(wheel(0.0, -40.0, GesturePhase::Moved, 0.008).at(px, py));
    rt.frame(0.008);
    rt.wheel_event(wheel(0.0, 0.0, GesturePhase::Ended, 0.016).at(px, py));
    rt.frame(0.1);
    assert_eq!(rt.state.swipe_offset(bottom_id), 0.0);
    assert!(rt.state.get(bottom_id).is_some());

    // Swipe-dismiss `bottom_id` after starting a vertical slot shift mid-swipe.
    rt.wheel_event(wheel(0.0, 0.0, GesturePhase::Began, 0.2).at(px, py));
    rt.frame(0.008);
    rt.wheel_event(wheel(30.0, 0.0, GesturePhase::Moved, 0.208).at(px, py));
    rt.frame(0.008);
    assert!(rt.state.swipe_active(bottom_id));
    rt.update(|s, tx| {
        let card = s.cards.iter_mut().find(|c| c.id == bottom_id).unwrap();
        let r = card.flight.rect();
        card.flight = flight::Flight::from_to(r, 1.0, [r[0], r[1] - 40.0, r[2], r[3]], 1.0);
        tx.wake_after(Duration::ZERO);
    });
    rt.frame(0.008);
    rt.wheel_event(wheel(80.0, 0.0, GesturePhase::Moved, 0.216).at(px, py));
    rt.frame(0.008);
    assert!((rt.state.swipe_offset(bottom_id) - 110.0).abs() < 1e-3);
    rt.wheel_event(wheel(0.0, 0.0, GesturePhase::Ended, 0.224).at(px, py));
    rt.frame(0.008);
    assert!(rt.state.get(bottom_id).is_none());

    // Seat `top_id` directly into the vacated slot and deliver trailing momentum.
    rt.update(|s, _| s.land());
    rt.settle_all();
    rt.frame(0.008);
    rt.wheel_event(
        wheel(0.0, 0.0, GesturePhase::Began, 0.24)
            .momentum(true)
            .at(px, py),
    );
    rt.frame(0.008);
    rt.wheel_event(
        wheel(200.0, 0.0, GesturePhase::Moved, 0.248)
            .momentum(true)
            .at(px, py),
    );
    rt.frame(0.008);
    rt.wheel_event(
        wheel(0.0, 0.0, GesturePhase::Ended, 0.256)
            .momentum(true)
            .at(px, py),
    );
    rt.frame(0.008);
    assert!(
        rt.state.get(top_id).is_some(),
        "reflowed card must survive momentum"
    );
    assert_eq!(rt.state.swipe_offset(top_id), 0.0);
}
