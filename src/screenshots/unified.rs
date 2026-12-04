//! Controller for Labs › Unified capture (macOS): opens the unified picker for
//! screenshots or recordings, populates the capture bar under the menu bar,
//! handles its actions and keys, claims its place in the overlay dock, and
//! hands off Shift-to-Annotate.

use super::picker::{Chord, Intent, Open, PickMode, Purpose};
use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureCommand, CaptureControl, CaptureTarget};
use crate::desktop::overlay_dock::{self, Surface};
use crate::rune_ui::capture_capsule::picker::bar_place::bar_claim;
use crate::rune_ui::capture_capsule::picker::unified::{Bar, BarAction, BarPurpose};
use crate::rune_ui::capture_capsule::toolbar;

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
    let mode = PickMode::from(crate::app_settings::screenshot_settings().record_kind);
    super::open_mode(true, mode, false)
}

/// Atomically configures and queues showing the picker session `id` while the
/// caller holds `FRONT`, then spawns microphone enumeration if needed.
pub(super) fn show_session(id: u64, intent: Intent, is_unified: bool, annotate: bool) {
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    let (bar, screen_label) = if is_unified {
        let settings = crate::app_settings::screenshot_settings();
        super::shift::arm(scrawl_capture::capture::modifier_flags());
        (
            Some(Bar {
                purpose: if annotate {
                    BarPurpose::from(intent.purpose)
                } else {
                    BarPurpose::Shot
                },
                annotate,
                microphone: settings.record_microphone,
                microphones: None,
                system_audio: settings.record_system_audio,
                over: false,
                menu_open: false,
                act,
            }),
            crate::desktop::i18n::tr("Full screen"),
        )
    } else {
        (
            None,
            match intent.purpose {
                Purpose::Record => crate::desktop::i18n::tr("Full screen · Click to record"),
                Purpose::Shot => crate::desktop::i18n::tr("Full screen · Click to capture"),
            },
        )
    };
    overlays
        .picker
        .open_session_if(intent.mode.into_mode(), screen_label, bar, move || {
            super::front().picker_current(id)
        });
    if !is_unified || !annotate {
        return;
    }
    let picker = overlays.picker.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-unified-mics".into())
        .spawn(move || {
            let microphones = super::toolbar::microphones();
            picker.update_bar_if(
                move || super::front().picker_current(id),
                move |bar| bar.microphones = Some(microphones),
            );
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not load microphones for the unified capture bar");
    }
}

/// Updates `bar.annotate` (and resets `bar.purpose` to `Shot` when false) for
/// the active unified session `id`.
pub(super) fn set_annotate_available(id: u64, available: bool) {
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays.picker.update_bar_if(
            move || super::front().picker_current(id),
            move |bar| {
                bar.annotate = available;
                if !available {
                    bar.purpose = BarPurpose::Shot;
                }
            },
        );
    }
}

/// Claims the unified capture bar's place under the menu bar in the overlay
/// dock (its display, that display's width, and how far under its top the
/// bar sits), so a dictation HUD there steps below it while the picker is
/// open; none lets it go.
pub(crate) fn dock(on: Option<(Option<u32>, f32, f32)>) {
    let claim = on.map(|(display_id, width, top)| bar_claim(display_id, width, top));
    overlay_dock::claim(Surface::CaptureBar, claim);
}

/// The picker `id` is for `purpose` now: its bar's segment moves over.
fn show_purpose(id: u64, purpose: Purpose) {
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays
            .picker
            .set_bar_purpose_if(purpose.into(), move || super::front().picker_current(id));
    }
}

/// The picker `id`, for `purpose`, aims with `pick` now, and a recording
/// remembers it as its kind. The caller holds `FRONT`, so the show queues
/// in order with every other.
fn remember_record_kind(kind: RecordKind) {
    toolbar::remember("kind", move |settings| settings.record_kind = kind);
}

fn show_scope(id: u64, pick: PickMode) {
    super::shift::set_dragging(false);
    super::show(id, Some(pick.into_mode()));
}

/// Handles a click, menu choice, drag state change, or display placement from
/// the unified capture bar.
pub(crate) fn act(action: BarAction) {
    match action {
        BarAction::Purpose(purpose) => {
            if purpose == BarPurpose::Record && !can_capture() {
                return;
            }
            let purpose = Purpose::from(purpose);
            let id = super::front().picker_set_purpose(purpose);
            if let Some(id) = id {
                show_purpose(id, purpose);
            }
        }
        BarAction::Target(mode) => {
            let Some(pick) = PickMode::from_mode(mode) else {
                return;
            };
            let mut state = super::front();
            if let Some((id, purpose)) = state.picker_set_mode(pick) {
                if purpose == Purpose::Record {
                    remember_record_kind(RecordKind::from(pick));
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
        BarAction::Dragging(dragging) => {
            super::shift::set_dragging(dragging);
        }
        BarAction::MenuOpen(open) => {
            super::front().set_picker_menu(open);
        }
        BarAction::Dock(on) => {
            if on.is_none() || super::front().is_unified() {
                dock(on);
            }
        }
        BarAction::Close => super::cancel(),
        BarAction::Annotate => annotate(false),
    }
}

/// What ⌘⇧4, ⌘⇧5, or ⌘⇧6 does while the unified picker is open or opening:
/// each is one of its bar's modes. `shot` and `record` say which was
/// pressed; neither is ⌘⇧6.
pub(super) fn shortcut_effect(shot: bool, record: bool) -> super::Effect {
    if shot {
        super::Effect::Purpose(Purpose::Shot)
    } else if record {
        super::Effect::Purpose(Purpose::Record)
    } else {
        super::Effect::Annotate
    }
}

/// ⌘⇧4 or ⌘⇧5, `purpose`'s own shortcut, with the unified picker open. The
/// other purpose's shortcut moves its bar to this one and keeps its scope,
/// as a click on that segment does. This purpose's own steps its scope on
/// (an area, a window, the full screen, and round again), as a click on the
/// next target does, a recording remembering it. A picker still asking for
/// permission opens on the purpose. Record needs Annotate on and nothing
/// recording, as its segment does.
fn chord_step(
    state: &mut super::picker::Front,
    purpose: Purpose,
    can_record: bool,
    remember_kind: impl FnOnce(RecordKind),
) -> Option<Chord> {
    if purpose == Purpose::Record && !can_record {
        return None;
    }
    let step = state.picker_chord(purpose)?;
    if let Chord::Scope(_, pick) = step
        && purpose == Purpose::Record
    {
        remember_kind(RecordKind::from(pick));
    }
    Some(step)
}

pub(super) fn chord(purpose: Purpose) {
    let can_record = can_capture();
    let mut state = super::front();
    match chord_step(&mut state, purpose, can_record, remember_record_kind) {
        Some(Chord::Scope(id, pick)) => show_scope(id, pick),
        Some(Chord::Purpose(id)) => {
            drop(state);
            show_purpose(id, purpose);
        }
        None => {}
    }
}

/// Tab with the unified picker open: its bar flips between Screenshot and
/// Record, aiming as it did. Nothing where Record isn't offered (Annotate
/// off, or a capture recording already).
pub(super) fn flip() {
    let record = can_capture();
    let flipped = super::front().picker_flip(record);
    if let Some((id, purpose)) = flipped {
        show_purpose(id, purpose);
    }
}

/// Return with the unified picker open: shoots or records the full display
/// under the pointer and closes the picker.
pub(super) fn capture_full_screen() {
    let purpose = {
        let mut state = super::front();
        let Some((id, purpose)) = state.picker_take_unified() else {
            return;
        };
        super::shift::set_dragging(false);
        toolbar::forget_menu();
        dock(None);
        super::show(id, None);
        purpose
    };
    let at = scrawl_capture::screens::pointer().unwrap_or_default();
    super::finish_pick(purpose, CaptureTarget::Display { at });
}

/// ⌘⇧6: Annotate. With the unified picker open it's the bar's Annotate, on
/// what the picker aims at; from nothing it starts on the display under the
/// pointer. Nothing while a menu is open, the picker is still asking, or a
/// capture already records.
pub(super) fn annotate_shortcut() {
    let (open, unified) = {
        let state = super::front();
        (state.open(toolbar::menu_open), state.is_unified())
    };
    match open {
        Open::Picker if unified => annotate(false),
        Open::Nothing
            if crate::app_settings::capture_on()
                && crate::capture_host::snapshot().recording.is_none() =>
        {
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

/// Closes the picker and starts an Annotate capture of the window under the
/// pointer (or `CaptureTarget::Pointer` if over the desktop). When triggered
/// by holding Shift, sends [`CaptureCommand::StartShift`] so inking begins
/// immediately while Shift stays held alone.
pub(super) fn annotate(from_shift: bool) {
    if !can_capture() {
        return;
    }
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    let target = overlays.picker.annotate_target();
    if !super::cancel_active() {
        return;
    }
    start(if from_shift {
        CaptureCommand::StartShift(target)
    } else {
        CaptureCommand::Start(target)
    });
}

#[cfg(test)]
mod tests {
    use super::super::picker::Front;
    use super::*;

    #[test]
    fn repeated_record_chord_persists_record_kind_while_shot_and_purpose_switches_do_not() {
        let mut front = Front::new();
        let id = front.begin_picker(Purpose::Shot, PickMode::Area).unwrap();
        front.picker_permission(id, true, true);
        let mut saved = Vec::new();

        // Repeated ⌘⇧4 cycles Shot scope without touching record_kind.
        assert_eq!(
            chord_step(&mut front, Purpose::Shot, true, |k| saved.push(k)),
            Some(Chord::Scope(id, PickMode::Window))
        );
        assert!(saved.is_empty());

        // ⌘⇧5 refuses when recording is unavailable.
        assert_eq!(
            chord_step(&mut front, Purpose::Record, false, |k| saved.push(k)),
            None
        );

        // ⌘⇧5 while in Shot switches purpose to Record (keeping Window scope) without saving kind.
        assert_eq!(
            chord_step(&mut front, Purpose::Record, true, |k| saved.push(k)),
            Some(Chord::Purpose(id))
        );
        assert!(saved.is_empty());

        // Repeated ⌘⇧5 while in Record cycles Window -> Screen -> Area -> Window and saves each kind.
        for (pick, kind) in [
            (PickMode::Screen, RecordKind::Screen),
            (PickMode::Area, RecordKind::Area),
            (PickMode::Window, RecordKind::Window),
        ] {
            assert_eq!(
                chord_step(&mut front, Purpose::Record, true, |k| saved.push(k)),
                Some(Chord::Scope(id, pick))
            );
            assert_eq!(saved.last(), Some(&kind));
        }
        assert_eq!(
            saved,
            vec![RecordKind::Screen, RecordKind::Area, RecordKind::Window]
        );
    }
}
