//! Controller for Labs › Unified capture (macOS): opens the unified picker for
//! screenshots or recordings, populates the capture bar under the menu bar,
//! handles its actions and keys, claims its place in the overlay dock, and
//! hands off Shift-to-Annotate.

use super::picker::{Chord, Launch, Open, PermissionOutcome, Purpose};
use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureCommand, CaptureControl, CaptureTarget};
use crate::desktop::overlay_dock::{self, Claim, Surface};
use crate::rune_ui::capture_capsule::picker::unified::{
    AnnotateAim, Bar, BarAction, Controls, RecordOptions, resolve_window_under_pointer,
};
use crate::rune_ui::capture_capsule::toolbar;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the bar's Options are open, as the bar last said: the session tap
/// reads it off the main thread, so Escape closes them before the picker.
static OPTIONS_OPEN: AtomicBool = AtomicBool::new(false);

/// The unified picker session whose bar controls were last staged.
static SESSION: Mutex<Option<u64>> = Mutex::new(None);

/// Whether Annotate can start a capture now: Annotate is on and nothing is
/// recording yet.
pub(super) fn annotate_available() -> bool {
    crate::app_settings::capture_on() && crate::capture_host::snapshot().recording.is_none()
}

/// Whether screen recording can start a capture now: the recording feature is
/// on and nothing is recording yet. Independent of Annotate and stills.
pub(super) fn recording_available() -> bool {
    crate::app_settings::screen_recording_on()
        && crate::capture_host::snapshot().recording.is_none()
}

/// Whether Shift-to-Annotate may fire for the open unified picker: the picker
/// is open, its menu is closed, and Annotate is available. This replaces the
/// picker state's recording gate for Shift (it is independent of recording).
pub(super) fn annotate_ready() -> bool {
    let state = super::front();
    state.is_unified() && state.open(toolbar::menu_open) == Open::Picker && annotate_available()
}

/// The HUD waits for an area selection. The legacy picker uses the saved `record_kind`.
pub(super) fn open_record() -> bool {
    if crate::rune_ui::capture_capsule::hud::enabled() {
        return crate::screenshots::hud::open(crate::screenshots::hud::HudEntry::Unified, None);
    }
    if !recording_available() {
        return false;
    }
    let mode = crate::app_settings::screenshot_settings().record_kind;
    super::open_mode(true, mode, false)
}

/// Closes the open unified picker and opens the recording HUD with its current
/// mode when the product gate selects v15.
fn open_hud(mode: Option<RecordKind>) -> bool {
    super::cancel();
    crate::screenshots::hud::open(crate::screenshots::hud::HudEntry::Unified, mode)
}

/// Stages picker session `id` on the main thread, transitioning `FRONT` from
/// `PickerAsking` to `PickerReady` at the moment the session configures so keys
/// and Shift cannot fire against an invisible picker.
pub(super) fn stage_session(
    id: u64,
    opened: std::time::Instant,
    fast_path: bool,
    delay: u32,
    opening: super::freeze::Opening,
) {
    let frames = opening.frames();
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    overlays
        .picker
        .open_session_with(id, opened, fast_path, frames, move || {
            let mut state = super::front();
            // The picker's record gate is recording's own availability; the
            // Annotate keycap is kept separately in `Bar::annotate`.
            let recording = recording_available();
            let intent =
                match state.stage_picker(id, crate::labs::capture(), recording, delay, opening) {
                    PermissionOutcome::Allowed(intent) => intent,
                    PermissionOutcome::Stale => return None,
                    PermissionOutcome::Denied => {
                        drop(state);
                        tracing::warn!("could not freeze the screenshot picker displays");
                        crate::feedback::play(crate::feedback::Tone::Error);
                        return None;
                    }
                };
            let is_unified = state.is_unified();
            let launch = state.picker_launch().unwrap_or_default();
            super::shift::set_dragging(false);
            OPTIONS_OPEN.store(false, Ordering::Release);
            let (bar, screen_label, load_mics) = if is_unified {
                let settings = crate::app_settings::screenshot_settings();
                let controls = Controls::of(&settings);
                let annotate = annotate_available();
                let load_mics = controls.recording;
                super::shift::arm(super::normalized_flags());
                (
                    Some(Bar {
                        purpose: intent.purpose,
                        controls,
                        show_toolbar: launch.shows_toolbar(),
                        annotate,
                        options: RecordOptions::of(&settings),
                        options_open: false,
                        microphone: settings.record_microphone,
                        microphones: None,
                        load_microphones: super::toolbar::microphones,
                        system_audio: settings.record_system_audio,
                        over: false,
                        act,
                        timer_seconds: delay,
                        timer_armed: false,
                    }),
                    crate::desktop::i18n::tr("Full screen"),
                    load_mics,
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
                    false,
                )
            };
            drop(state);
            if is_unified {
                *SESSION.lock().unwrap_or_else(|error| error.into_inner()) = Some(id);
            }
            if is_unified && load_mics {
                spawn_microphone_load(id);
            }
            Some((intent.mode.into_mode(), screen_label, intent.purpose, bar))
        });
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

/// Re-snapshots the unified bar's independent stills, recording, and Annotate
/// controls for session `id` if it is still current.
fn sync_bar_controls(id: u64, launch: Launch) {
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays.picker.update_bar_if(
            id,
            move || super::front().picker_current(id),
            move |bar| {
                let settings = crate::app_settings::screenshot_settings();
                bar.controls = Controls::of(&settings);
                bar.show_toolbar = launch.shows_toolbar();
                bar.annotate = annotate_available();
            },
        );
    }
}

/// Reconciles the open picker session when feature switches or recording
/// state change. Call while holding `FRONT` to preserve FIFO ordering on the
/// main thread. Returns the unified session id whose microphones should load
/// when recording just became available. Annotate and recording never gate
/// each other; a picker with neither stills nor recording available closes.
pub(super) fn reconcile_picker(state: &mut super::picker::Front, unified_on: bool) -> Option<u64> {
    let settings = crate::app_settings::screenshot_settings();
    let controls = Controls::of(&settings);
    let available = controls.stills || controls.recording;
    if state.is_unified() && !unified_on {
        if let Some(id) = state.cancel_picker() {
            super::shift::set_dragging(false);
            dock(None);
            super::close_session(id);
            *SESSION.lock().unwrap_or_else(|error| error.into_inner()) = None;
        }
        return None;
    }
    if state.is_unified() {
        if !available {
            if let Some(id) = state.cancel_picker() {
                super::shift::set_dragging(false);
                dock(None);
                super::close_session(id);
                *SESSION.lock().unwrap_or_else(|error| error.into_inner()) = None;
            }
            return None;
        }
        let launch = state.picker_launch().unwrap_or_default();
        let front_id = state.reconcile_unified_annotate(controls.recording);
        let id = front_id.or_else(|| *SESSION.lock().unwrap_or_else(|error| error.into_inner()));
        let id = id?;
        sync_bar_controls(id, launch);
        *SESSION.lock().unwrap_or_else(|error| error.into_inner()) = Some(id);
        return controls.recording.then_some(id);
    }
    // Classic picker: a record session ends when recording turns off, and a
    // picker with no stills or recording left closes whatever its purpose.
    if !controls.recording
        && let Some(id) = state.cancel_record_picker()
    {
        super::shift::set_dragging(false);
        super::close_session(id);
    }
    if !available && let Some(id) = state.cancel_picker() {
        super::shift::set_dragging(false);
        super::close_session(id);
    }
    None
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

/// Keeps the visible unified bar's purpose and toolbar visibility in step with
/// the controller for session `id`.
pub(super) fn sync_picker_bar(id: u64, purpose: Purpose, launch: Launch) {
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays
            .picker
            .set_bar_picker_if(id, purpose, launch.shows_toolbar(), move || {
                super::front().picker_current(id)
            });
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
            if purpose == Purpose::Record && !recording_available() {
                return;
            }
            if matches!(purpose, Purpose::Shot | Purpose::Text) && !crate::labs::capture() {
                return;
            }
            if purpose == Purpose::Record && crate::rune_ui::capture_capsule::hud::enabled() {
                let mode = super::front().picker_mode();
                let _ = open_hud(mode);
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
    let can_record = recording_available();
    if purpose == Purpose::Record && !can_record {
        return;
    }
    if matches!(purpose, Purpose::Shot | Purpose::Text) && !crate::labs::capture() {
        return;
    }
    if purpose == Purpose::Record && crate::rune_ui::capture_capsule::hud::enabled() {
        let mode = super::front().picker_mode();
        let _ = open_hud(mode);
        return;
    }
    let mut state = super::front();
    let Some((id, scope)) =
        chord_step(&mut state, purpose, can_record, remember_record_kind).map(|step| match step {
            Chord::Scope(id, pick) => (id, Some(pick)),
            Chord::Purpose(id) => (id, None),
        })
    else {
        return;
    };
    let launch_changed = state
        .picker_set_launch(Launch::Toolbar)
        .is_some_and(|(changed_id, changed)| changed_id == id && changed);
    match scope {
        Some(pick) => {
            show_scope(id, pick);
            if launch_changed {
                sync_picker_bar(id, purpose, Launch::Toolbar);
            }
        }
        None if launch_changed => sync_picker_bar(id, purpose, Launch::Toolbar),
        None => show_purpose(id, purpose),
    }
}

/// Tab with the unified picker open: flips between Screenshot and Record when
/// the session's `annotate` state allows it, keeping `FRONT` locked while
/// enqueuing the UI update.
pub(super) fn flip() {
    // A recording-only picker has no purpose to flip to; a stills picker
    // flips only onto Record when recording is available.
    if !crate::labs::capture() {
        return;
    }
    let mut state = super::front();
    if let Some((id, purpose)) = state.picker_flip() {
        if purpose == Purpose::Record && !recording_available() {
            if let Some(Chord::Purpose(id)) = state.picker_chord(Purpose::Shot, true) {
                show_purpose(id, Purpose::Shot);
            }
            return;
        }
        if purpose == Purpose::Record && crate::rune_ui::capture_capsule::hud::enabled() {
            let mode = state.picker_mode();
            drop(state);
            let _ = open_hud(mode);
            return;
        }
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
        let display = super::OVERLAYS
            .get()
            .and_then(|o| o.picker.display_target());
        let target = display
            .map(|d| d.target)
            .unwrap_or_else(|| CaptureTarget::Display {
                at: scrawl_capture::screens::pointer().unwrap_or_default(),
            });
        let frozen = state.frozen_pick(target, display);
        let Some((id, purpose)) = state.picker_take_unified() else {
            return;
        };
        super::shift::set_dragging(false);
        dock(None);
        super::close_session(id);
        (purpose, target, timing, frozen)
    };
    if purpose == Purpose::Record && !recording_available() {
        crate::feedback::play(crate::feedback::Tone::Error);
        return;
    }
    if matches!(purpose, Purpose::Shot | Purpose::Text) && !crate::labs::capture() {
        crate::feedback::play(crate::feedback::Tone::Error);
        return;
    }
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
        Open::Nothing if annotate_available() => {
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
        if !annotate_available() {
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
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                crate::labs::apply(&crate::app_settings::LabsSettings::default());
            }
        }
        let _reset = Reset;
        crate::labs::apply(&crate::app_settings::LabsSettings {
            capture: true,
            ..Default::default()
        });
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

        // ⌘⇧5 switches to Record even when session annotate is reconciled off.
        front.reconcile_unified_annotate(false);
        assert_eq!(
            chord_step(&mut front, Purpose::Record, true, |k| saved.push(k)),
            Some(Chord::Purpose(id))
        );
        assert!(saved.is_empty());
        front.reconcile_unified_annotate(true);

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
