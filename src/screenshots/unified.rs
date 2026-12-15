//! Controller for Labs › Unified capture (macOS): opens the unified picker for
//! screenshots or recordings, populates the capture bar under the menu bar,
//! handles its actions and keys, claims its place in the overlay dock, and
//! hands off Shift-to-Annotate.

use super::picker::{Chord, Open, PermissionOutcome, Purpose};
use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureCommand, CaptureControl, CaptureTarget};
use crate::desktop::overlay_dock::{self, Claim, Surface};
use crate::rune_ui::capture_capsule::picker::FrozenDisplay;
use crate::rune_ui::capture_capsule::picker::unified::{
    AnnotateAim, Bar, BarAction, RecordOptions, resolve_window_under_pointer,
};
use crate::rune_ui::capture_capsule::toolbar;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the bar's Options are open, as the bar last said: the session tap
/// reads it off the main thread, so Escape closes them before the picker.
static OPTIONS_OPEN: AtomicBool = AtomicBool::new(false);

/// Whether Annotate / screen recording actions are currently available in the
/// unified picker (Annotate enabled and no capture already recording).
pub(super) fn can_capture() -> bool {
    crate::app_settings::capture_on() && crate::capture_host::snapshot().recording.is_none()
}

/// Opens the unified picker for recording, starting on the saved `record_kind`.
pub(super) fn open_record() -> bool {
    if !can_capture() {
        return false;
    }
    let mode = crate::app_settings::screenshot_settings().record_kind;
    super::open_mode(true, mode, false)
}

/// Stages picker session `id` on the main thread, transitioning `FRONT` from
/// `PickerAsking` to `PickerReady` at the moment the session configures so keys
/// and Shift cannot fire against an invisible picker.
pub(super) fn stage_session(id: u64, opened: std::time::Instant, fast_path: bool) {
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    overlays
        .picker
        .open_session_with(id, opened, fast_path, move || {
            let mut state = super::front();
            let is_unified = crate::labs::unified_capture();
            let annotate = can_capture();
            let PermissionOutcome::Allowed(intent) =
                state.picker_permission(id, true, is_unified, annotate)
            else {
                return None;
            };
            super::shift::set_dragging(false);
            OPTIONS_OPEN.store(false, Ordering::Release);
            let (bar, screen_label) = if is_unified {
                let settings = crate::app_settings::screenshot_settings();
                let still = settings.for_still();
                state.configure_still(still.timer_seconds, still.freeze_screen);
                super::shift::arm(super::normalized_flags());
                (
                    Some(Bar {
                        purpose: if annotate || intent.purpose == Purpose::Text {
                            intent.purpose
                        } else {
                            Purpose::Shot
                        },
                        annotate,
                        options: RecordOptions::of(&settings),
                        options_open: false,
                        microphone: settings.record_microphone,
                        microphones: None,
                        load_microphones: super::toolbar::microphones,
                        system_audio: settings.record_system_audio,
                        over: false,
                        act,
                        timer_seconds: still.timer_seconds,
                        timer_armed: false,
                        freeze_display: still.freeze_screen.then_some(freeze_display),
                    }),
                    crate::desktop::i18n::tr("Full screen"),
                )
            } else {
                (
                    None,
                    match intent.purpose {
                        Purpose::Record => {
                            crate::desktop::i18n::tr("Full screen · Click to record")
                        }
                        Purpose::Shot | Purpose::Text => {
                            crate::desktop::i18n::tr("Full screen · Click to capture")
                        }
                    },
                )
            };
            drop(state);
            if is_unified && annotate {
                spawn_microphone_load(id);
            }
            Some((intent.mode.into_mode(), screen_label, bar))
        });
}

/// Freezes `display_id` for picker session `id`, so the picker shows the
/// pixels the shot will save. Arming the timer switches back to a live shot.
fn freeze_display(id: u64, display_id: u32, frame: [f64; 4]) -> u64 {
    let Some(overlays) = super::OVERLAYS.get() else {
        return 0;
    };
    // Serialize registration with picker_take/cancel. A late placement
    // callback must never retain a screen after its session closed.
    let front = super::front();
    if !front.picker_current(id) {
        return 0;
    }
    let picker = overlays.picker.clone();
    super::freeze::start(
        id,
        display_id,
        frame,
        move |token, display_id, frame, pixels| {
            picker.set_frozen_if(id, token, FrozenDisplay::new(display_id, frame, pixels));
        },
    )
}

pub(super) fn spawn_microphone_load(id: u64) {
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    let picker = overlays.picker.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-unified-mics".into())
        .spawn(move || {
            let microphones = super::toolbar::microphones();
            picker.update_bar_if(
                id,
                move || super::front().picker_current(id),
                move |bar| bar.microphones = Some(microphones),
            );
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not load microphones for the unified capture bar");
    }
}

/// Updates `bar.annotate` (and resets `bar.purpose` to `Shot` when false) for
/// the active unified session `id`. Call while holding `FRONT` to preserve FIFO
/// update ordering on the main thread.
pub(super) fn set_annotate_available(id: u64, available: bool) {
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays.picker.update_bar_if(
            id,
            move || super::front().picker_current(id),
            move |bar| {
                bar.annotate = available;
                if !available && bar.purpose == Purpose::Record {
                    bar.purpose = Purpose::Shot;
                }
            },
        );
    }
}

/// Claims the unified capture bar's place under the menu bar in the overlay
/// dock; `None` lets it go.
pub(crate) fn dock(claim: Option<Claim>) {
    overlay_dock::claim(Surface::CaptureBar, claim);
}

/// Enqueues `purpose` for session `id` while holding `FRONT` so rapid toggles
/// from tap + UI apply in strict `FRONT` mutation order.
fn show_purpose(id: u64, purpose: Purpose) {
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays
            .picker
            .set_bar_purpose_if(id, purpose, move || super::front().picker_current(id));
    }
}

fn remember_record_kind(kind: RecordKind) {
    toolbar::remember("kind", move |settings| settings.record_kind = kind);
}

fn show_scope(id: u64, pick: RecordKind) {
    super::shift::set_dragging(false);
    super::show_mode(id, pick.into_mode());
}

/// Handles a click, menu choice, drag state change, or display placement from
/// the unified capture bar.
pub(crate) fn act(action: BarAction) {
    match action {
        BarAction::Timer(armed) => super::front().arm_timer(armed),
        BarAction::Purpose(purpose) => {
            if purpose == Purpose::Record && !can_capture() {
                return;
            }
            let mut state = super::front();
            if let Some(id) = state.picker_set_purpose(purpose) {
                show_purpose(id, purpose);
            }
        }
        BarAction::Target(mode) => {
            let Some(pick) = RecordKind::from_mode(mode) else {
                return;
            };
            let mut state = super::front();
            if let Some((id, purpose)) = state.picker_set_mode(pick) {
                if purpose == Purpose::Record {
                    remember_record_kind(pick);
                }
                show_scope(id, pick);
            }
        }
        BarAction::Microphone(name) => {
            toolbar::remember("microphone", move |settings| {
                settings.record_microphone.clone_from(&name);
            });
        }
        BarAction::SystemAudio(on) => {
            toolbar::remember("computer audio", move |settings| {
                settings.record_system_audio = on;
            });
        }
        BarAction::Option(option) => {
            toolbar::remember("recording option", move |settings| {
                option.remember(settings);
            });
        }
        BarAction::OptionsOpen(open) => OPTIONS_OPEN.store(open, Ordering::Release),
        BarAction::Dragging(dragging) => {
            super::shift::set_dragging(dragging);
        }
        BarAction::MenuOpen(open) => {
            super::front().set_picker_menu(open);
        }
        BarAction::Dock(claim) => {
            if claim.is_none() || super::front().is_unified() {
                dock(claim);
            }
        }
        BarAction::Close => super::cancel(),
        BarAction::Annotate => annotate(false),
    }
}

/// Escape with the picker open: closes the bar's Options while they're open,
/// and the picker otherwise, so one press never does both.
pub(super) fn escape() {
    if take_options_open() {
        if let Some(overlays) = super::OVERLAYS.get() {
            overlays.picker.close_options();
        }
    } else {
        super::cancel();
    }
}

/// Whether the Options were open, which they no longer are: a second Escape
/// before the bar has redrawn closes the picker.
fn take_options_open() -> bool {
    OPTIONS_OPEN.swap(false, Ordering::AcqRel)
}

/// What ⌘⇧4, ⌘⇧5, or ⌘⇧6 does while the unified picker is open or opening.
pub(super) fn shortcut_effect(shot: bool, record: bool) -> super::Effect {
    if shot {
        super::Effect::Purpose(Purpose::Shot)
    } else if record {
        super::Effect::Purpose(Purpose::Record)
    } else {
        super::Effect::Annotate
    }
}

fn chord_step(
    state: &mut super::picker::Front,
    purpose: Purpose,
    can_record: bool,
    remember_kind: impl FnOnce(RecordKind),
) -> Option<Chord> {
    let step = state.picker_chord(purpose, can_record)?;
    if let Chord::Scope(_, pick) = step
        && purpose == Purpose::Record
    {
        remember_kind(pick);
    }
    Some(step)
}

pub(super) fn chord(purpose: Purpose) {
    let can_record = can_capture();
    let mut state = super::front();
    match chord_step(&mut state, purpose, can_record, remember_record_kind) {
        Some(Chord::Scope(id, pick)) => show_scope(id, pick),
        Some(Chord::Purpose(id)) => show_purpose(id, purpose),
        None => {}
    }
}

/// Tab with the unified picker open: flips between Screenshot and Record when
/// the session's `annotate` state allows it, keeping `FRONT` locked while
/// enqueuing the UI update.
pub(super) fn flip() {
    let mut state = super::front();
    if let Some((id, purpose)) = state.picker_flip() {
        show_purpose(id, purpose);
    }
}

/// Return with the unified picker open (and not dragging an area): shoots or
/// records the active picker display and closes the picker.
pub(super) fn capture_full_screen() {
    if super::shift::is_dragging() {
        return;
    }
    let (purpose, target, timing, frozen) = {
        let mut state = super::front();
        let timing = state.timing();
        let Some((id, purpose)) = state.picker_take_unified() else {
            return;
        };
        super::shift::set_dragging(false);
        dock(None);
        let target = super::OVERLAYS
            .get()
            .and_then(|o| o.picker.display_target())
            .unwrap_or_else(|| CaptureTarget::Display {
                at: scrawl_capture::screens::pointer().unwrap_or_default(),
            });
        // Take the frame before `close_session` cancels the session.
        let frozen = (timing == super::picker::Timing::Frozen)
            .then(|| super::freeze::take(id, target))
            .flatten();
        super::close_session(id);
        (purpose, target, timing, frozen)
    };
    super::finish_pick(purpose, target, timing, frozen);
}

/// ⌘⇧6: Annotate. With the unified picker open it hands off on what the picker
/// aims at; from nothing it starts on the display under the pointer.
pub(super) fn annotate_shortcut() {
    let (open, unified) = {
        let state = super::front();
        (state.open(toolbar::menu_open), state.is_unified())
    };
    match open {
        Open::Picker if unified => annotate(false),
        Open::Nothing if can_capture() => {
            start(CaptureCommand::Start(CaptureTarget::Pointer));
        }
        _ => {}
    }
}

fn start(command: CaptureCommand) {
    if let Err(error) = crate::capture_host::send_to_listener(CaptureControl::Command(command)) {
        tracing::warn!(%error, "could not start Annotate from unified capture");
        crate::feedback::play(crate::feedback::Tone::Error);
    }
}

fn command_for(target: CaptureTarget, from_shift: bool) -> CaptureCommand {
    if from_shift {
        CaptureCommand::StartShift(target)
    } else {
        CaptureCommand::Start(target)
    }
}

/// Atomically claims and closes the open unified picker under `FRONT` BEFORE
/// resolving any fallback window list, and runs `list_selectable_windows()` off
/// the `CGEventTap` / main thread whenever `AnnotateAim::Unresolved`.
pub(super) fn annotate(from_shift: bool) {
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    let aim = {
        let mut state = super::front();
        if !can_capture() {
            return;
        }
        let Some((id, _)) = state.picker_take_unified() else {
            return;
        };
        super::shift::set_dragging(false);
        dock(None);
        let aim = overlays.picker.annotate_aim();
        super::close_session(id);
        aim
    };
    match aim {
        AnnotateAim::Window(id) => start(command_for(CaptureTarget::Window { id }, from_shift)),
        AnnotateAim::Desktop => start(command_for(CaptureTarget::Pointer, from_shift)),
        AnnotateAim::Unresolved if from_shift => {
            // Already running on the `hex-shift-hold` background thread.
            let target = resolve_window_under_pointer()
                .map_or(CaptureTarget::Pointer, |id| CaptureTarget::Window { id });
            start(command_for(target, true));
        }
        AnnotateAim::Unresolved => {
            let spawned = std::thread::Builder::new()
                .name("hex-unified-annotate".into())
                .spawn(move || {
                    let target = resolve_window_under_pointer()
                        .map_or(CaptureTarget::Pointer, |id| CaptureTarget::Window { id });
                    start(command_for(target, false));
                });
            if let Err(error) = spawned {
                tracing::warn!(%error, "could not spawn window resolver for Annotate");
                start(command_for(CaptureTarget::Pointer, false));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::picker::Front;
    use super::*;

    #[test]
    fn escape_closes_open_options_once_and_the_picker_after() {
        act(BarAction::OptionsOpen(true));
        assert!(take_options_open(), "the first Escape closes the Options");
        assert!(!take_options_open(), "the next one is the picker's");
        act(BarAction::OptionsOpen(true));
        act(BarAction::OptionsOpen(false));
        assert!(!take_options_open(), "closed from the bar");
    }

    #[test]
    fn repeated_record_chord_persists_record_kind_while_shot_and_purpose_switches_do_not() {
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, RecordKind::Area).unwrap();
        front.picker_permission(id, true, true, true);
        let mut saved = Vec::new();

        // Repeated ⌘⇧4 cycles Shot scope without touching record_kind.
        assert_eq!(
            chord_step(&mut front, Purpose::Shot, true, |k| saved.push(k)),
            Some(Chord::Scope(id, RecordKind::Window))
        );
        assert!(saved.is_empty());

        // ⌘⇧5 refuses when session annotate is reconciled off.
        front.reconcile_unified_annotate(false);
        assert_eq!(
            chord_step(&mut front, Purpose::Record, true, |k| saved.push(k)),
            None
        );
        front.reconcile_unified_annotate(true);

        // ⌘⇧5 while in Shot switches purpose to Record (keeping Window scope) without saving kind.
        assert_eq!(
            chord_step(&mut front, Purpose::Record, true, |k| saved.push(k)),
            Some(Chord::Purpose(id))
        );
        assert!(saved.is_empty());

        // Repeated ⌘⇧5 while in Record cycles Window -> Screen -> Area -> Window and saves each kind.
        for kind in [RecordKind::Screen, RecordKind::Area, RecordKind::Window] {
            assert_eq!(
                chord_step(&mut front, Purpose::Record, true, |k| saved.push(k)),
                Some(Chord::Scope(id, kind))
            );
            assert_eq!(saved.last(), Some(&kind));
        }
        assert_eq!(
            saved,
            vec![RecordKind::Screen, RecordKind::Area, RecordKind::Window]
        );
    }
}
