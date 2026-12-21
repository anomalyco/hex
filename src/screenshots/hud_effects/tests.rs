use std::sync::{Arc, Mutex};

use crate::app_settings::{
    COMMAND_KEY_MASK, CONTROL_KEY_MASK, FUNCTION_KEY_MASK, OPTION_KEY_MASK, SHIFT_KEY_MASK,
};

use super::geometry::SelectionRect;
use super::host::{HostChecks, KeyHostContext, point_in_bounds};
use super::keys::{self, KeyContext, KeyPolicyInput, ModifierBits, ShortcutLabel};
use super::model::*;
use scrawl_capture::hud_fx::{Rgb, ShortcutKey, TimelineSpec};

use super::recorder::{PointerPhase, RecorderConfig, RecorderCore, SanitizedInput};
use super::runtime::{self, BeginConfig, EffectsSession, TAP_CLICKS, TAP_DRAWING, TAP_KEYS};

const START: u64 = 1_000_000_000;

fn selection() -> SelectionRect {
    SelectionRect::from_frame([100.0, 50.0, 400.0, 300.0]).expect("valid selection")
}

fn mask(clicks: bool, keys: bool, drawing: bool) -> EffectMask {
    EffectMask {
        clicks,
        keys,
        drawing,
    }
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

fn chord(code: u16, flags: u64) -> ShortcutLabel {
    keys::sanitize_key(KeyPolicyInput {
        code,
        flags,
        repeat: false,
        context: KeyContext::allowed(),
    })
    .expect("valid shortcut")
}

fn click(host_ns: u64, x: f64, y: f64) -> SanitizedInput {
    SanitizedInput::Click { host_ns, x, y }
}

fn key(host_ns: u64, code: u16, flags: u64) -> SanitizedInput {
    SanitizedInput::Key {
        host_ns,
        chord: chord(code, flags),
    }
}

fn pointer(host_ns: u64, local: Option<[f64; 2]>, shift: bool) -> SanitizedInput {
    SanitizedInput::Pointer {
        host_ns,
        local,
        modifiers: ModifierBits {
            shift,
            ..ModifierBits::default()
        },
    }
}

fn draw(host_ns: u64, local: [f64; 2], phase: PointerPhase) -> SanitizedInput {
    SanitizedInput::DrawPointer {
        host_ns,
        local,
        phase,
    }
}

fn at(host_ns: u64) -> u64 {
    host_ns + 1_000_000
}

#[test]
fn shortcut_policy_keeps_only_native_chords_and_safe_special_keys() {
    let render = |code, flags| chord(code, flags).render();
    assert_eq!(render(8, COMMAND_KEY_MASK), "⌘C");
    assert_eq!(render(6, CONTROL_KEY_MASK | SHIFT_KEY_MASK), "⌃⇧Z");
    assert_eq!(render(51, COMMAND_KEY_MASK | OPTION_KEY_MASK), "⌥⌘⌫");
    assert_eq!(render(0, CONTROL_KEY_MASK | COMMAND_KEY_MASK), "⌃⌘A");
    assert_eq!(render(18, COMMAND_KEY_MASK), "⌘1");
    assert_eq!(render(43, COMMAND_KEY_MASK), "⌘,");
    assert_eq!(render(50, COMMAND_KEY_MASK), "⌘`");
    assert_eq!(render(53, 0), "Esc");
    assert_eq!(render(48, 0), "⇥");
    assert_eq!(render(48, SHIFT_KEY_MASK), "⇧⇥");
    assert_eq!(render(36, 0), "↩");
    assert_eq!(render(76, 0), "↩");
    assert_eq!(render(51, 0), "⌫");
    assert_eq!(render(117, 0), "⌦");
    assert_eq!(render(123, 0), "←");
    assert_eq!(render(124, 0), "→");
    assert_eq!(render(125, 0), "↓");
    assert_eq!(render(126, FUNCTION_KEY_MASK), "↑");
    assert_eq!(render(115, 0), "Home");
    assert_eq!(render(119, 0), "End");
    assert_eq!(render(116, 0), "PgUp");
    assert_eq!(render(121, 0), "PgDn");
    for (index, code) in [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111]
        .into_iter()
        .enumerate()
    {
        assert_eq!(render(code, 0), format!("F{}", index + 1));
    }
    // Fn changes a printable key into something else; fail closed.
    assert!(
        keys::sanitize_key(KeyPolicyInput {
            code: 8,
            flags: COMMAND_KEY_MASK | FUNCTION_KEY_MASK,
            repeat: false,
            context: KeyContext::allowed(),
        })
        .is_none()
    );
}

#[test]
fn shortcut_policy_drops_typing_space_repeats_unknown_and_unsafe_context() {
    for (code, flags) in [
        (8, 0),
        (8, SHIFT_KEY_MASK),
        (8, OPTION_KEY_MASK),
        (8, SHIFT_KEY_MASK | OPTION_KEY_MASK),
        (49, 0),
        (49, COMMAND_KEY_MASK),
        (49, CONTROL_KEY_MASK),
        (10, COMMAND_KEY_MASK),
        (54, COMMAND_KEY_MASK),
        (55, COMMAND_KEY_MASK),
        (56, COMMAND_KEY_MASK),
        (58, COMMAND_KEY_MASK),
        (63, COMMAND_KEY_MASK),
        (65, COMMAND_KEY_MASK),
        (200, COMMAND_KEY_MASK),
    ] {
        assert!(
            keys::sanitize_key(KeyPolicyInput {
                code,
                flags,
                repeat: false,
                context: KeyContext::allowed(),
            })
            .is_none(),
            "code {code} flags {flags:#x}"
        );
    }
    assert!(
        keys::sanitize_key(KeyPolicyInput {
            code: 8,
            flags: COMMAND_KEY_MASK,
            repeat: true,
            context: KeyContext::allowed(),
        })
        .is_none()
    );

    let safe = KeyPolicyInput {
        code: 8,
        flags: COMMAND_KEY_MASK,
        repeat: false,
        context: KeyContext::allowed(),
    };
    assert!(keys::sanitize_key(safe).is_some());
    let denied = [
        KeyContext {
            secure_input: true,
            ..KeyContext::allowed()
        },
        KeyContext {
            layout_eligible: false,
            ..KeyContext::allowed()
        },
        KeyContext {
            composition_active: true,
            ..KeyContext::allowed()
        },
        KeyContext {
            context_known: false,
            ..KeyContext::allowed()
        },
        KeyContext {
            hex_focused: true,
            ..KeyContext::allowed()
        },
        KeyContext {
            hex_posted: true,
            ..KeyContext::allowed()
        },
        KeyContext {
            swallowed: true,
            ..KeyContext::allowed()
        },
    ];
    for context in denied {
        assert!(keys::sanitize_key(KeyPolicyInput { context, ..safe }).is_none());
    }
}

#[test]
fn effects_sources_never_read_unicode_or_event_text() {
    let sources = [
        include_str!("keys.rs"),
        include_str!("recorder.rs"),
        include_str!("runtime.rs"),
        include_str!("runtime/tap.rs"),
        include_str!("geometry.rs"),
        include_str!("model.rs"),
        include_str!("live.rs"),
        include_str!("host.rs"),
        include_str!("../../suppression/hud_effects.rs"),
    ];
    for source in sources {
        for forbidden in [
            "CGEventKeyboardGetUnicodeString",
            "CGEventKeyboardSetUnicodeString",
            "typed_text",
            "NSEvent",
            "key_name",
            "layout_char",
        ] {
            assert!(
                !source.contains(forbidden),
                "effects source must not reference {forbidden}"
            );
        }
    }
}

#[test]
fn geometry_maps_clips_and_drops_non_finite_points() {
    let rect = selection();
    assert_eq!(rect.click_local(100.0, 50.0), Some([0.0, 0.0]));
    assert_eq!(rect.click_local(500.0, 350.0), Some([400.0, 300.0]));
    assert_eq!(rect.click_local(99.9, 50.0), None);
    assert_eq!(rect.click_local(500.1, 350.0), None);
    assert_eq!(rect.click_local(f64::NAN, 50.0), None);
    assert_eq!(rect.clipped_local(-50.0, 500.0), Some([0.0, 300.0]));
    assert_eq!(rect.clipped_local(1000.0, -100.0), Some([400.0, 0.0]));
    assert_eq!(rect.clipped_local(f64::INFINITY, 0.0), None);
    assert_eq!(rect.clipped_point([f64::NAN, 10.0]), None);
    assert!(SelectionRect::from_frame([0.0, 0.0, 0.0, 100.0]).is_none());
    assert!(SelectionRect::from_frame([0.0, 0.0, 100.0, f32::INFINITY]).is_none());
}

#[test]
fn clicks_and_shortcuts_are_independent_and_none_are_captured_while_disabled() {
    let mut only_clicks = RecorderCore::new(config(mask(true, false, false)));
    only_clicks.ingest(click(START + 10, 10.0, 20.0), at(START + 10));
    only_clicks.ingest(key(START + 20, 8, COMMAND_KEY_MASK), at(START + 20));
    let data = only_clicks.finish(START + 100);
    assert_eq!(data.clicks.len(), 1);
    assert_eq!((data.clicks[0].x, data.clicks[0].y), (10.0, 20.0));
    assert!(data.keys.is_empty());
    assert!(data.captured.clicks);
    assert!(!data.captured.keys);
    assert!(!data.captured.drawing);

    let mut only_keys = RecorderCore::new(config(mask(false, true, false)));
    only_keys.ingest(click(START + 10, 10.0, 20.0), at(START + 10));
    only_keys.ingest(key(START + 20, 8, COMMAND_KEY_MASK), at(START + 20));
    only_keys.ingest(key(START + 30, 8, COMMAND_KEY_MASK), at(START + 30));
    only_keys.ingest(
        SanitizedInput::KeyUp {
            key: ShortcutKey::C,
        },
        at(START + 40),
    );
    only_keys.ingest(key(START + 50, 8, COMMAND_KEY_MASK), at(START + 50));
    let data = only_keys.finish(START + 100);
    assert!(data.clicks.is_empty());
    assert_eq!(data.keys.len(), 2);
    assert_eq!(data.keys[0].shortcut.label(), "⌘C");
    assert!(data.captured.keys);
    assert!(!data.captured.clicks);

    let mut off = RecorderCore::new(config(EffectMask::NONE));
    off.ingest(click(START + 10, 10.0, 20.0), at(START + 10));
    off.ingest(key(START + 20, 8, COMMAND_KEY_MASK), at(START + 20));
    off.ingest(
        pointer(START + 30, Some([10.0, 10.0]), true),
        at(START + 30),
    );
    let data = off.finish(START + 100);
    assert!(data.clicks.is_empty() && data.keys.is_empty() && data.strokes.is_empty());
    assert_eq!(data.dropped, DroppedCounts::default());
    assert_eq!(data.captured, EffectMask::NONE);

    let mut disabled_mid = RecorderCore::new(config(mask(true, true, false)));
    disabled_mid.ingest(click(START + 10, 10.0, 20.0), at(START + 10));
    disabled_mid.set_enabled(EffectMask::NONE);
    disabled_mid.ingest(click(START + 20, 30.0, 40.0), at(START + 20));
    disabled_mid.ingest(key(START + 30, 8, COMMAND_KEY_MASK), at(START + 30));
    let data = disabled_mid.finish(START + 100);
    assert_eq!(data.clicks.len(), 1);
    assert!(data.keys.is_empty());
}

#[test]
fn stale_before_after_out_of_window_and_post_stop_events_are_dropped() {
    let mut core = RecorderCore::new(config(mask(true, false, false)));
    let now = START + MAX_EVENT_AGE_NS + 100_000_000;
    core.ingest(click(START - 1, 1.0, 1.0), now);
    core.ingest(
        SanitizedInput::Click {
            host_ns: now - MAX_EVENT_AGE_NS - 1,
            x: 2.0,
            y: 2.0,
        },
        now,
    );
    core.ingest(
        SanitizedInput::Click {
            host_ns: now + FUTURE_TOLERANCE_NS + 1,
            x: 3.0,
            y: 3.0,
        },
        now,
    );
    core.ingest(click(now, 4.0, 4.0), now);
    let stop = now + 50;
    core.ingest(click(now + 40, 5.0, 5.0), now + 39);
    core.ingest(click(now + 60, 6.0, 6.0), now + 59);
    let data = core.finish(stop);
    assert_eq!(
        data.clicks.iter().map(|click| click.x).collect::<Vec<_>>(),
        vec![4.0, 5.0]
    );
    core.ingest(click(now + 10, 7.0, 7.0), now + 10);
    assert_eq!(core.click_count(), 0, "finished core ignores later events");
}

#[test]
fn count_caps_are_bounded_and_reported_explicitly() {
    let mut clicks = RecorderCore::new(config(mask(true, false, false)));
    for index in 0..(MAX_CLICKS + 5) {
        let host_ns = START + index as u64;
        clicks.ingest(click(host_ns, 10.0, 10.0), at(host_ns));
    }
    let data = clicks.finish(START + MAX_CLICKS as u64 + 1000);
    assert_eq!(data.clicks.len(), MAX_CLICKS);
    assert_eq!(data.dropped.clicks, 5);

    let mut keys = RecorderCore::new(config(mask(false, true, false)));
    for index in 0..(MAX_KEYS + 2) {
        let host_ns = START + index as u64 * 2;
        keys.ingest(key(host_ns, 8, COMMAND_KEY_MASK), at(host_ns));
        keys.ingest(
            SanitizedInput::KeyUp {
                key: ShortcutKey::C,
            },
            at(host_ns),
        );
    }
    let data = keys.finish(START + MAX_KEYS as u64 * 3);
    assert_eq!(data.keys.len(), MAX_KEYS);
    assert_eq!(data.dropped.keys, 2);

    let mut strokes = RecorderCore::new(config(mask(false, false, true)));
    strokes.set_draw(true, START);
    for index in 0..(MAX_STROKES + 2) {
        let host_ns = START + index as u64 * 10;
        strokes.ingest(
            draw(host_ns, [10.0, 10.0], PointerPhase::Begin),
            at(host_ns),
        );
        strokes.ingest(
            draw(host_ns + 2, [30.0, 10.0], PointerPhase::Move),
            at(host_ns),
        );
        strokes.ingest(
            draw(host_ns + 4, [30.0, 10.0], PointerPhase::End),
            at(host_ns),
        );
    }
    let data = strokes.finish(START + MAX_STROKES as u64 * 20);
    assert_eq!(data.strokes.len(), MAX_STROKES);
    assert_eq!(data.dropped.strokes, 2);
    assert!(data.captured.drawing);
}

#[test]
fn stroke_points_are_capped_per_stroke_and_overall() {
    let mut per_stroke = RecorderCore::new(config(mask(false, false, true)));
    per_stroke.set_draw(true, START);
    per_stroke.ingest(
        draw(START + 1, [10.0, 10.0], PointerPhase::Begin),
        at(START),
    );
    for index in 0..(MAX_POINTS_PER_STROKE + 20) {
        let x = if index % 2 == 0 { 30.0 } else { 10.0 };
        let host_ns = START + 10 + index as u64;
        per_stroke.ingest(draw(host_ns, [x, 10.0], PointerPhase::Move), at(host_ns));
    }
    let end = START + MAX_POINTS_PER_STROKE as u64 + 100;
    per_stroke.ingest(draw(end, [30.0, 10.0], PointerPhase::End), at(end));
    let data = per_stroke.finish(end + 10);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].points.len(), MAX_POINTS_PER_STROKE);
    assert!(data.dropped.points > 0);

    let mut total = RecorderCore::new(config(mask(false, false, true)));
    total.set_draw(true, START);
    let mut host_ns = START;
    for stroke_index in 0..40u64 {
        total.ingest(
            draw(host_ns, [10.0, 10.0], PointerPhase::Begin),
            at(host_ns),
        );
        for point in 0..MAX_POINTS_PER_STROKE {
            host_ns += 1;
            let x = if point % 2 == 0 { 30.0 } else { 10.0 };
            total.ingest(draw(host_ns, [x, 10.0], PointerPhase::Move), at(host_ns));
        }
        host_ns += 1;
        total.ingest(draw(host_ns, [30.0, 10.0], PointerPhase::End), at(host_ns));
        host_ns += 1;
        let _ = stroke_index;
    }
    let data = total.finish(host_ns + 10);
    assert!(data.dropped.points > 0);
    let stored: usize = data.strokes.iter().map(|stroke| stroke.points.len()).sum();
    assert!(stored <= MAX_TOTAL_STROKE_POINTS);
    assert!(stored > 0);
}

#[test]
fn shift_ink_is_timed_and_draw_ink_is_persistent_and_cancelled_cleanly() {
    let mut shift = RecorderCore::new(config(mask(false, false, true)));
    shift.ingest(
        pointer(START + 10, Some([10.0, 10.0]), true),
        at(START + 10),
    );
    shift.ingest(
        pointer(START + 20, Some([30.0, 10.0]), true),
        at(START + 20),
    );
    shift.ingest(
        SanitizedInput::Modifiers {
            host_ns: START + 30,
            modifiers: ModifierBits::default(),
        },
        at(START + 30),
    );
    let data = shift.finish(START + 100_000_000);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].ttl_ms, SHIFT_INK_TTL_MS);
    assert_eq!(data.strokes[0].host_ns, START + 30);
    assert_eq!(data.strokes[0].points, vec![[10.0, 10.0], [30.0, 10.0]]);
    assert!(data.captured.drawing);

    let mut held_at_start = RecorderCore::new(RecorderConfig {
        shift_held_at_start: true,
        ..config(mask(false, false, true))
    });
    held_at_start.ingest(
        pointer(START + 10, Some([10.0, 10.0]), true),
        at(START + 10),
    );
    held_at_start.ingest(
        pointer(START + 20, Some([30.0, 10.0]), true),
        at(START + 20),
    );
    held_at_start.ingest(
        SanitizedInput::Modifiers {
            host_ns: START + 30,
            modifiers: ModifierBits::default(),
        },
        at(START + 30),
    );
    held_at_start.ingest(
        pointer(START + 40, Some([10.0, 10.0]), true),
        at(START + 40),
    );
    held_at_start.ingest(
        pointer(START + 50, Some([30.0, 10.0]), true),
        at(START + 50),
    );
    held_at_start.ingest(
        SanitizedInput::Modifiers {
            host_ns: START + 60,
            modifiers: ModifierBits::default(),
        },
        at(START + 60),
    );
    let data = held_at_start.finish(START + 100_000_000);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].points, vec![[10.0, 10.0], [30.0, 10.0]]);

    let mut tiny = RecorderCore::new(config(mask(false, false, true)));
    tiny.ingest(
        pointer(START + 10, Some([10.0, 10.0]), true),
        at(START + 10),
    );
    tiny.ingest(
        pointer(START + 20, Some([10.5, 10.0]), true),
        at(START + 20),
    );
    tiny.ingest(
        SanitizedInput::Modifiers {
            host_ns: START + 30,
            modifiers: ModifierBits::default(),
        },
        at(START + 30),
    );
    let data = tiny.finish(START + 100);
    assert!(data.strokes.is_empty());

    let mut draw_core = RecorderCore::new(config(mask(false, false, true)));
    assert!(!draw_core.finish(START + 1).captured.drawing);
    let mut draw_core = RecorderCore::new(config(mask(false, false, true)));
    draw_core.set_draw(true, START);
    draw_core.ingest(
        draw(START + 10, [10.0, 10.0], PointerPhase::Begin),
        at(START + 10),
    );
    draw_core.ingest(
        draw(START + 20, [30.0, 10.0], PointerPhase::Move),
        at(START + 20),
    );
    draw_core.ingest(
        draw(START + 30, [50.0, 10.0], PointerPhase::End),
        at(START + 30),
    );
    let during = draw_core.active_live_strokes();
    assert!(during.1.is_none());
    let data = draw_core.finish(START + 100_000_000);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].ttl_ms, 0);
    assert_eq!(data.strokes[0].host_ns, START + 30);
    assert_eq!(
        data.strokes[0].points,
        vec![[10.0, 10.0], [30.0, 10.0], [50.0, 10.0]]
    );

    let mut cancel = RecorderCore::new(config(mask(false, false, true)));
    cancel.set_draw(true, START);
    cancel.ingest(
        draw(START + 10, [10.0, 10.0], PointerPhase::Begin),
        at(START + 10),
    );
    cancel.ingest(
        draw(START + 20, [30.0, 10.0], PointerPhase::Move),
        at(START + 20),
    );
    cancel.ingest(
        draw(START + 30, [50.0, 10.0], PointerPhase::Cancel),
        at(START + 30),
    );
    assert!(cancel.finish(START + 100).strokes.is_empty());

    let mut tap_disabled = RecorderCore::new(config(mask(false, false, true)));
    tap_disabled.ingest(
        pointer(START + 10, Some([10.0, 10.0]), true),
        at(START + 10),
    );
    tap_disabled.ingest(
        pointer(START + 20, Some([30.0, 10.0]), true),
        at(START + 20),
    );
    tap_disabled.ingest(SanitizedInput::TapDisabled, at(START + 20));
    tap_disabled.ingest(
        pointer(START + 30, Some([40.0, 10.0]), true),
        at(START + 30),
    );
    tap_disabled.ingest(
        pointer(START + 40, Some([60.0, 10.0]), true),
        at(START + 40),
    );
    let data = tap_disabled.finish(START + 100_000_000);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].host_ns, START + 20);
}

#[test]
fn draw_pointer_requires_live_draw_mode_rejects_stale_order_and_clips() {
    let mut core = RecorderCore::new(config(mask(false, false, true)));
    core.ingest(
        draw(START + 10, [10.0, 10.0], PointerPhase::Begin),
        at(START + 10),
    );
    assert!(core.finish(START + 100).strokes.is_empty());

    let mut core = RecorderCore::new(config(mask(false, false, true)));
    core.set_draw(true, START);
    core.ingest(
        draw(START + 100, [10.0, 10.0], PointerPhase::Begin),
        at(START + 100),
    );
    core.ingest(
        draw(START + 50, [300.0, 300.0], PointerPhase::Move),
        at(START + 50),
    );
    core.ingest(
        draw(START + 110, [999.0, -50.0], PointerPhase::End),
        at(START + 110),
    );
    let data = core.finish(START + 100_000_000);
    assert_eq!(data.strokes.len(), 1);
    assert_eq!(data.strokes[0].points, vec![[10.0, 10.0], [400.0, 0.0]]);
    assert!(data.strokes[0].points.iter().all(|point| {
        point[0] >= 0.0 && point[0] <= 400.0 && point[1] >= 0.0 && point[1] <= 300.0
    }));
}

#[test]
fn json_output_is_sanitized_and_versioned() {
    let mut core = RecorderCore::new(config(mask(true, true, true)));
    core.ingest(click(START + 10, 20.0, 30.0), at(START + 10));
    core.ingest(key(START + 20, 8, COMMAND_KEY_MASK), at(START + 20));
    core.set_draw(true, START);
    core.ingest(
        draw(START + 30, [10.0, 10.0], PointerPhase::Begin),
        at(START + 30),
    );
    core.ingest(
        draw(START + 40, [40.0, 10.0], PointerPhase::End),
        at(START + 40),
    );
    core.ingest(
        pointer(START + 50, Some([10.0, 20.0]), true),
        at(START + 50),
    );
    core.ingest(
        pointer(START + 60, Some([30.0, 20.0]), true),
        at(START + 60),
    );
    core.ingest(
        SanitizedInput::Modifiers {
            host_ns: START + 70,
            modifiers: ModifierBits::default(),
        },
        at(START + 70),
    );
    let data = core.finish(START + 100);
    assert_eq!(data.version, EFFECTS_SCHEMA_VERSION);
    let value: serde_json::Value = serde_json::from_slice(&data.to_json_vec().unwrap()).unwrap();
    assert_eq!(value["version"].as_u64(), Some(1));
    assert_eq!(value["target"]["width"].as_f64(), Some(400.0));
    assert_eq!(value["clicks"][0]["x"].as_f64(), Some(20.0));
    assert_eq!(value["keys"][0]["shortcut"]["kind"].as_str(), Some("chord"));
    assert_eq!(value["keys"][0]["shortcut"]["key"].as_str(), Some("c"));
    assert_eq!(
        value["keys"][0]["shortcut"]["command"].as_bool(),
        Some(true)
    );
    assert_eq!(value["strokes"][0]["ttl_ms"].as_u64(), Some(0));
    assert_eq!(
        value["strokes"][1]["ttl_ms"].as_u64(),
        Some(SHIFT_INK_TTL_MS)
    );
    assert!(value["keys"][0].get("label").is_none());
    assert!(value.get("text").is_none());
    assert!(value.get("unicode").is_none());
    assert!(value.get("key_codes").is_none());
    let text = String::from_utf8(data.to_json_vec().unwrap()).unwrap();
    assert!(!text.contains("keycode"));

    let effects = data.hud_fx_effects();
    assert_eq!(effects.clicks.len(), 1);
    assert_eq!(effects.keys[0].shortcut.label(), "⌘C");
    assert_eq!(effects.strokes[1].ttl_ms, SHIFT_INK_TTL_MS);
    effects
        .keys
        .iter()
        .for_each(|event| event.shortcut.validate().unwrap());
    let timeline = data.hud_fx_timeline(
        data.start_host_ns,
        TimelineSpec {
            width: 800,
            height: 600,
            scale: 2.0,
            fps: 60,
            codec: scrawl_capture::hud_fx::Codec::H264,
            quality: 0.7,
            camera_frame: scrawl_capture::hud_fx::CameraFrame::Circle,
            camera_top_pt: 48.0,
        },
        scrawl_capture::hud_fx::Theme {
            base: Rgb::new(255, 255, 255),
            ink: Rgb::new(22, 22, 22),
            danger: Rgb::new(184, 45, 53),
            layer: Rgb::new(45, 45, 45),
        },
        None,
    );
    timeline.validate().unwrap();
}

struct FakeHost {
    blocked: Mutex<Vec<[f64; 2]>>,
}

impl FakeHost {
    fn new(blocked: Vec<[f64; 2]>) -> Arc<Self> {
        Arc::new(Self {
            blocked: Mutex::new(blocked),
        })
    }
}

impl HostChecks for FakeHost {
    fn key_context(&self) -> KeyHostContext {
        KeyHostContext {
            context_known: false,
            hud_focused: true,
            composition_active: false,
        }
    }

    fn pointer_blocked(&self, global_x: f64, global_y: f64) -> bool {
        self.blocked
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .iter()
            .any(|point| (point[0] - global_x).abs() < 0.001 && (point[1] - global_y).abs() < 0.001)
    }
}

static RUNTIME_LOCK: Mutex<()> = Mutex::new(());

fn begin(config: BeginConfig, host: Arc<FakeHost>) -> Result<EffectsSession, EffectsError> {
    runtime::begin_session(config, host)
}

fn base_config(session_id: u64) -> BeginConfig {
    BeginConfig {
        session_id,
        generation: 2,
        start_host_ns: crate::audio::CaptureInstant::now().as_nanos(),
        target: [100.0, 50.0, 400.0, 300.0],
        clicks: true,
        keys: false,
        drawing: true,
        shift_held_at_start: false,
        tap_shift_ink: false,
    }
}

#[test]
fn runtime_fences_sessions_aborts_cleanly_and_emits_clipped_events() {
    let _lock = RUNTIME_LOCK
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    assert_eq!(
        begin(
            BeginConfig {
                target: [0.0, 0.0, 0.0, 10.0],
                ..base_config(9)
            },
            FakeHost::new(Vec::new()),
        )
        .err(),
        Some(EffectsError::InvalidTarget)
    );
    let host = FakeHost::new(vec![[200.0, 100.0]]);
    let config = base_config(11);
    let start = config.start_host_ns;
    let session = begin(config, host).unwrap();
    assert_eq!(runtime::tap_flags() & TAP_CLICKS, TAP_CLICKS);
    assert_eq!(runtime::tap_flags() & TAP_KEYS, 0);
    assert_eq!(runtime::tap_flags() & TAP_DRAWING, TAP_DRAWING);
    assert_eq!(
        begin(base_config(12), FakeHost::new(Vec::new())).err(),
        Some(EffectsError::AlreadyActive)
    );
    assert!(runtime::owns_session(11));
    assert!(!runtime::owns_session(12));

    runtime::tap_click(start + 1_000_000, 150.5, 80.25);
    runtime::tap_click(start + 2_000_000, 200.0, 100.0);
    runtime::tap_click(start + 3_000_000, 50.0, 10.0);
    assert!(session.set_draw(true));
    let begin_ns = start + 4_000_000;
    assert!(runtime::submit_draw_pointer(
        11,
        2,
        begin_ns,
        110.0,
        60.0,
        PointerPhase::Begin
    ));
    assert!(runtime::submit_draw_pointer(
        11,
        2,
        begin_ns + 1_000_000,
        130.0,
        60.0,
        PointerPhase::Move
    ));
    assert!(runtime::submit_draw_pointer(
        11,
        2,
        begin_ns + 2_000_000,
        150.0,
        60.0,
        PointerPhase::End
    ));
    assert!(!runtime::submit_draw_pointer(
        99,
        2,
        begin_ns,
        110.0,
        60.0,
        PointerPhase::Begin
    ));
    assert!(!runtime::submit_draw_pointer(
        11,
        9,
        begin_ns,
        110.0,
        60.0,
        PointerPhase::Begin
    ));
    let shifted = ModifierBits {
        shift: true,
        ..ModifierBits::default()
    };
    runtime::tap_pointer_sample(begin_ns, 110.0, 60.0, shifted);
    runtime::tap_pointer_sample(begin_ns + 1_000_000, 130.0, 60.0, shifted);
    runtime::tap_modifiers(begin_ns + 2_000_000, ModifierBits::default());
    assert!(runtime::submit_stroke(
        11,
        2,
        begin_ns + 3_000_000,
        &[[10.0, 20.0], [30.0, 20.0]],
        Some(SHIFT_INK_TTL_MS),
    ));
    assert!(!runtime::submit_stroke(
        99,
        2,
        begin_ns + 3_000_000,
        &[[10.0, 20.0], [30.0, 20.0]],
        Some(SHIFT_INK_TTL_MS),
    ));
    assert!(!runtime::submit_stroke(
        11,
        2,
        begin_ns + 3_000_000,
        &[],
        Some(SHIFT_INK_TTL_MS),
    ));

    let data = session.finish(start + 500_000_000);
    assert_eq!(runtime::tap_flags(), 0);
    assert_eq!(data.session_id, 11);
    assert_eq!(data.generation, 2);
    assert_eq!(data.clicks.len(), 1);
    assert_eq!((data.clicks[0].x, data.clicks[0].y), (50.5, 30.25));
    assert_eq!(data.strokes.len(), 2);
    assert_eq!(data.strokes[0].ttl_ms, 0);
    assert_eq!(
        data.strokes[0].points,
        vec![[10.0, 10.0], [30.0, 10.0], [50.0, 10.0]]
    );
    assert_eq!(data.strokes[1].ttl_ms, SHIFT_INK_TTL_MS);
    assert_eq!(data.strokes[1].host_ns, begin_ns + 3_000_000);
    assert_eq!(data.strokes[1].points, vec![[10.0, 20.0], [30.0, 20.0]]);
    assert!(data.enabled.clicks && data.enabled.drawing && !data.enabled.keys);
    assert!(data.captured.clicks && data.captured.drawing && !data.captured.keys);
    assert!(runtime::active_live(start + 500_000_000).is_none());
    assert!(!runtime::submit_draw_pointer(
        11,
        2,
        begin_ns,
        110.0,
        60.0,
        PointerPhase::Begin
    ));
    runtime::tap_click(start + 600_000_000, 150.5, 80.25);

    let next = begin(base_config(12), FakeHost::new(Vec::new())).unwrap();
    drop(next);
    assert_eq!(runtime::tap_flags(), 0);
    let next = begin(base_config(13), FakeHost::new(Vec::new())).unwrap();
    assert!(next.set_enabled(true, false, false));
    assert!(next.set_draw(true));
    assert_eq!(runtime::tap_flags() & TAP_KEYS, 0);
    let data = next.finish(crate::audio::CaptureInstant::now().as_nanos() + 10_000_000);
    assert_eq!(data.session_id, 13);
}

#[test]
fn host_and_selection_helpers_are_pure() {
    assert!(point_in_bounds([0.0, 0.0, 10.0, 10.0], 0.0, 10.0));
    assert!(!point_in_bounds([0.0, 0.0, 10.0, 10.0], 10.1, 5.0));
    assert!(!point_in_bounds([0.0, 0.0, 0.0, 10.0], 0.0, 5.0));
    let host = FakeHost::new(vec![[5.0, 6.0]]);
    assert!(host.pointer_blocked(5.0, 6.0));
    assert!(!host.pointer_blocked(6.0, 5.0));
    assert!(host.key_context().hud_focused);
    assert!(!host.key_context().context_known);
}
