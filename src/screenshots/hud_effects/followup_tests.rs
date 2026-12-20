use std::time::Duration;

use crate::app_settings::{
    COMMAND_KEY_MASK, HotkeyModifiers, ModifierSide, OPTION_KEY_MASK, RuntimeHotkey, SHIFT_KEY_MASK,
};

use scrawl_capture::hud_fx::{Shortcut, ShortcutKey};

use super::geometry::SelectionRect;
use super::host::{HudInputState, WindowHit, pointer_blocked_by_windows, snapshot_age_allowed};
use super::live::LiveFeed;
use super::model::*;
use super::recorder::{PointerPhase, RecorderConfig, RecorderCore, SanitizedInput};
use super::runtime::matches_shortcuts;

const START: u64 = 1_000_000_000;

fn selection() -> SelectionRect {
    SelectionRect::from_frame([100.0, 50.0, 400.0, 300.0]).expect("valid selection")
}

fn config(enabled: EffectMask) -> RecorderConfig {
    RecorderConfig {
        session_id: 7,
        generation: 3,
        start_host_ns: START,
        selection: selection(),
        enabled,
        shift_held_at_start: false,
    }
}

fn mask(clicks: bool, keys: bool, drawing: bool) -> EffectMask {
    EffectMask {
        clicks,
        keys,
        drawing,
    }
}

#[test]
fn live_feed_keeps_pulse_ttls_persistent_ink_and_bounds() {
    let mut feed = LiveFeed::default();
    let base = 2_000_000_000;
    feed.push_click(
        ClickEvent {
            host_ns: base,
            x: 1.0,
            y: 2.0,
        },
        base,
    );
    feed.push_key(
        KeyEvent {
            shortcut: Shortcut::chord(ShortcutKey::C, true, false, false, false),
            host_ns: base,
        },
        base,
    );
    feed.push_stroke(
        StrokeEvent {
            host_ns: base,
            ttl_ms: SHIFT_INK_TTL_MS,
            points: vec![[0.0, 0.0], [4.0, 4.0]],
        },
        base,
    );
    feed.push_stroke(
        StrokeEvent {
            host_ns: base,
            ttl_ms: 0,
            points: vec![[1.0, 1.0], [5.0, 5.0]],
        },
        base,
    );
    feed.set_active(
        Some(LiveStroke {
            host_ns: base,
            ttl_ms: SHIFT_INK_TTL_MS,
            points: vec![[2.0, 2.0], [6.0, 6.0]],
            active: true,
        }),
        None,
    );

    let at_click_end = feed.snapshot(base + CLICK_PULSE_MS * 1_000_000 - 1);
    assert_eq!(at_click_end.clicks.len(), 1);
    let at_click_gone = feed.snapshot(base + CLICK_PULSE_MS * 1_000_000);
    assert!(at_click_gone.clicks.is_empty());
    assert_eq!(at_click_gone.keys.len(), 1);
    assert_eq!(
        at_click_gone.strokes.len(),
        3,
        "active + timed + persistent"
    );

    let at_key_end = feed.snapshot(base + KEY_LABEL_MS * 1_000_000);
    assert!(at_key_end.keys.is_empty());
    assert_eq!(at_key_end.strokes.len(), 2);
    let at_shift_end = feed.snapshot(base + SHIFT_INK_TTL_MS * 1_000_000);
    assert!(at_shift_end.strokes.iter().any(|stroke| stroke.ttl_ms == 0));
    assert!(at_shift_end.strokes.iter().any(|stroke| stroke.active));
    assert!(
        !at_shift_end
            .strokes
            .iter()
            .any(|stroke| !stroke.active && stroke.ttl_ms == SHIFT_INK_TTL_MS)
    );

    for index in 0..100 {
        feed.push_click(
            ClickEvent {
                host_ns: base + index as u64,
                x: f64::from(index),
                y: 0.0,
            },
            base,
        );
    }
    let clicks = feed.snapshot(base + 1).clicks;
    assert!(clicks.len() <= 64);
    assert_eq!(clicks.last().map(|click| click.x), Some(99.0));

    for index in 0..50 {
        feed.push_key(
            KeyEvent {
                shortcut: Shortcut::special(ShortcutKey::Escape),
                host_ns: base + index as u64,
            },
            base,
        );
    }
    assert!(feed.snapshot(base + 1).keys.len() <= 32);
    feed.clear();
    assert_eq!(feed.snapshot(base), LiveEffects::default());
}

#[test]
fn composition_guard_drops_ambiguous_dead_key_followups_and_recovers() {
    let step = |guard: &mut bool, code: u16, flags: u64, plain_safe: bool| -> bool {
        let (next, allow) = super::keys::composition_transition(*guard, code, flags, plain_safe);
        *guard = next;
        allow
    };
    let mut guard = false;
    // Option+E starts a dead key on every layout: not emitted, guard arms.
    assert!(!step(&mut guard, 14, OPTION_KEY_MASK, true));
    assert!(guard);
    // The next chord is dropped while the dead-key/marked-text context is
    // pending, and consumes the guard.
    assert!(!step(&mut guard, 8, COMMAND_KEY_MASK, true));
    assert!(!guard);
    // The following chord is safe again.
    assert!(step(&mut guard, 8, COMMAND_KEY_MASK, true));
    assert!(!guard);
    // A plain layer that may contain dead keys arms the conservative guard.
    assert!(!step(&mut guard, 14, 0, false));
    assert!(guard);
    assert!(!step(&mut guard, 8, COMMAND_KEY_MASK, false));
    assert!(!guard);
    // Shift-only typing on a plain-safe layout is not dead-key composition.
    let _ = step(&mut guard, 14, SHIFT_KEY_MASK, true);
    assert!(!guard);
    // Space consumes and clears a pending guard but is never emitted itself.
    assert!(!step(&mut guard, 14, OPTION_KEY_MASK, true));
    assert!(!step(&mut guard, 49, 0, true));
    assert!(!guard);
    // Special allowlist keys are never composition starters, but still
    // consume a pending guard (dropped once, then recover).
    assert!(!step(&mut guard, 14, OPTION_KEY_MASK, true));
    assert!(!step(&mut guard, 53, 0, true));
    assert!(!guard);
    assert!(step(&mut guard, 53, 0, true));
}

#[test]
fn screen_hotkeys_match_regardless_of_observer_order() {
    let hotkey = |code: u16, command: bool, shift: bool| RuntimeHotkey {
        modifiers: HotkeyModifiers {
            command: command.then_some(ModifierSide::Either),
            shift: shift.then_some(ModifierSide::Either),
            ..HotkeyModifiers::default()
        },
        key_code: Some(code),
    };
    let screenshots = [Some(hotkey(23, true, true))];
    assert!(matches_shortcuts(
        &screenshots,
        23,
        COMMAND_KEY_MASK | SHIFT_KEY_MASK
    ));
    assert!(!matches_shortcuts(
        &screenshots,
        8,
        COMMAND_KEY_MASK | SHIFT_KEY_MASK
    ));
    assert!(!matches_shortcuts(
        &screenshots,
        23,
        COMMAND_KEY_MASK | SHIFT_KEY_MASK | OPTION_KEY_MASK
    ));
}

#[test]
fn system_host_checks_skip_transparent_hud_and_check_actual_window_under_pointer() {
    let hud = WindowHit {
        id: 700,
        bounds: [0.0, 0.0, 1440.0, 900.0],
        alpha: 1.0,
    };
    let pin = WindowHit {
        id: 701,
        bounds: [100.0, 100.0, 200.0, 200.0],
        alpha: 1.0,
    };
    let other = WindowHit {
        id: 800,
        bounds: [120.0, 120.0, 100.0, 100.0],
        alpha: 1.0,
    };
    let hidden = WindowHit {
        id: 702,
        bounds: [0.0, 0.0, 1440.0, 900.0],
        alpha: 0.0,
    };
    let is_hud = |id| id == 700 || id == 702;
    let is_private = |id| id == 701;

    // Full-display transparent HUD over the app: the click reaches the app.
    assert!(!pointer_blocked_by_windows(
        &[hud],
        150.0,
        150.0,
        is_hud,
        is_private
    ));
    // HUD over a real private pin: the click actually lands on the pin.
    assert!(pointer_blocked_by_windows(
        &[hud, pin],
        150.0,
        150.0,
        is_hud,
        is_private
    ));
    // Another app window above the pin receives the click.
    assert!(!pointer_blocked_by_windows(
        &[hud, other, pin],
        150.0,
        150.0,
        is_hud,
        is_private
    ));
    // Invisible/off-point windows never block.
    assert!(!pointer_blocked_by_windows(
        &[hud, hidden],
        150.0,
        150.0,
        is_hud,
        is_private
    ));
    assert!(!pointer_blocked_by_windows(
        &[hud, pin],
        50.0,
        50.0,
        is_hud,
        is_private
    ));
    assert!(pointer_blocked_by_windows(
        &[hud],
        f64::NAN,
        0.0,
        is_hud,
        is_private
    ));

    // Host-updated HUD input state reflects only the real overlay regions
    // and focus supplied by wiring, never the full-display transparent panel.
    let hud_state = HudInputState::default();
    assert!(!hud_state.hit(150.0, 150.0));
    hud_state.set_hit_regions(vec![[300.0, 600.0, 346.0, 44.0]]);
    assert!(hud_state.hit(330.0, 620.0));
    assert!(!hud_state.hit(150.0, 150.0));
    assert!(hud_state.hit(f64::NAN, 0.0));
    hud_state.set_focused(true);
    hud_state.set_composition_active(true);
    assert!(hud_state.focused());
    assert!(hud_state.composition_active());
}

#[test]
fn finished_overlay_strokes_preserve_start_time_and_fail_closed_when_stale() {
    assert!(snapshot_age_allowed(Duration::from_millis(350)));
    assert!(!snapshot_age_allowed(Duration::from_millis(351)));

    // A long persistent Draw gesture forwarded point-by-point by the host
    // bridge uses its pointer-down timestamp for every phase after pointer-up;
    // it must be accepted inside the take despite exceeding the tap stale age.
    let mut draw = RecorderCore::new(config(mask(false, false, true)));
    draw.set_draw(true, START);
    let long_now = START + MAX_EVENT_AGE_NS + 1_000_000;
    let down = START + 50;
    draw.ingest(
        SanitizedInput::DrawPointer {
            host_ns: down,
            local: [10.0, 10.0],
            phase: PointerPhase::Begin,
        },
        long_now,
    );
    draw.ingest(
        SanitizedInput::DrawPointer {
            host_ns: down,
            local: [30.0, 10.0],
            phase: PointerPhase::Move,
        },
        long_now,
    );
    draw.ingest(
        SanitizedInput::DrawPointer {
            host_ns: down,
            local: [50.0, 10.0],
            phase: PointerPhase::End,
        },
        long_now,
    );
    draw.ingest(
        SanitizedInput::DrawPointer {
            host_ns: START - 1,
            local: [10.0, 10.0],
            phase: PointerPhase::Begin,
        },
        long_now,
    );
    draw.ingest(
        SanitizedInput::DrawPointer {
            host_ns: long_now + FUTURE_TOLERANCE_NS + 1,
            local: [10.0, 10.0],
            phase: PointerPhase::Begin,
        },
        long_now,
    );
    let data = draw.finish(long_now + 10);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].host_ns, down);
    assert_eq!(
        data.strokes[0].points,
        vec![[10.0, 10.0], [30.0, 10.0], [50.0, 10.0]]
    );

    let mut core = RecorderCore::new(config(mask(false, false, true)));
    let now = START + MAX_EVENT_AGE_NS + 1_000_000;
    // A long persistent Draw gesture keeps its pointer-down start time even
    // past the tap event age window, but must still be inside the take.
    core.ingest_finished_stroke(START + 50, 0, vec![[10.0, 10.0], [30.0, 10.0]], now);
    core.ingest_finished_stroke(START - 1, 0, vec![[10.0, 10.0]], now);
    core.ingest_finished_stroke(now + FUTURE_TOLERANCE_NS + 1, 0, vec![[10.0, 10.0]], now);
    core.ingest_finished_stroke(now - 1, SHIFT_INK_TTL_MS, vec![[-5.0, 500.0]], now);
    let data = core.finish(now + 10);
    assert_eq!(data.strokes.len(), 2);
    assert_eq!(data.strokes[0].host_ns, START + 50);
    assert_eq!(data.strokes[0].ttl_ms, 0);
    assert_eq!(data.strokes[1].host_ns, now - 1);
    assert_eq!(data.strokes[1].ttl_ms, SHIFT_INK_TTL_MS);
    assert_eq!(data.strokes[1].points, vec![[0.0, 300.0]]);

    // Very long host strokes are resampled to the bounded per-stroke cap.
    let huge: Vec<[f64; 2]> = (0..(MAX_POINTS_PER_STROKE * 2))
        .map(|index| [index as f64, 10.0])
        .collect();
    let mut bounded = RecorderCore::new(config(mask(false, false, true)));
    bounded.ingest_finished_stroke(START + 1, 0, huge, START + 2);
    let data = bounded.finish(START + 100);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].points.len(), MAX_POINTS_PER_STROKE);
    assert_eq!(data.strokes[0].points.first(), Some(&[0.0, 10.0]));
    assert_eq!(
        data.strokes[0].points.last().map(|point| point[0]),
        Some(400.0)
    );
    assert!(
        data.strokes[0]
            .points
            .iter()
            .all(|point| (0.0..=400.0).contains(&point[0]) && point[1] == 10.0)
    );
}
