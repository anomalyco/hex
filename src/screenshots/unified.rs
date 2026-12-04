//! Controller for Labs › Unified capture (macOS): opens the unified picker for
//! screenshots or recordings, populates the bottom capture bar, handles its
//! actions, claims the bottom overlay dock, and hands off Shift-to-Annotate.

use super::picker::{Intent, PickMode, Purpose};
use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureCommand, CaptureControl};
use crate::desktop::overlay_dock::{self, Align, Claim, Display, Edge, Surface};
use crate::rune_ui::capture_capsule::picker::unified::{BAR_SIZE, Bar, BarAction, BarPurpose};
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

/// Claims or releases the unified capture bar's bottom slot in the overlay dock
/// so a bottom dictation HUD steps above it while the picker is open.
pub(crate) fn dock(on: Option<(Option<u32>, f32)>) {
    let claim = on.map(|(display_id, width)| Claim {
        display: display_id.map_or(Display::Primary, |id| Display::Id(id.to_string())),
        display_width: Some(width),
        edge: Edge::Bottom,
        align: Align::Center,
        inset: 0.0,
        margin: toolbar::MARGIN,
        size: BAR_SIZE,
    });
    overlay_dock::claim(Surface::AnnotateToolbar, claim);
}

/// Handles a click, menu choice, drag state change, or display placement from
/// the unified capture bar.
pub(crate) fn act(action: BarAction) {
    match action {
        BarAction::Purpose(purpose) => {
            if purpose == BarPurpose::Record && !can_capture() {
                return;
            }
            if let Some(id) = super::front().picker_set_purpose(Purpose::from(purpose))
                && let Some(overlays) = super::OVERLAYS.get()
            {
                overlays.picker.update_bar_if(
                    move || super::front().picker_current(id),
                    move |bar| bar.purpose = purpose,
                );
            }
        }
        BarAction::Target(mode) => {
            let Some(pick) = PickMode::from_mode(mode) else {
                return;
            };
            let mut state = super::front();
            if let Some((id, purpose)) = state.picker_set_mode(pick) {
                super::shift::set_dragging(false);
                if purpose == Purpose::Record {
                    let kind = RecordKind::from(pick);
                    toolbar::remember("kind", move |settings| settings.record_kind = kind);
                }
                super::show(id, Some(mode));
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
    let command = if from_shift {
        CaptureCommand::StartShift(target)
    } else {
        CaptureCommand::Start(target)
    };
    let start = CaptureControl::Command(command);
    if let Err(error) = crate::capture_host::send_to_listener(start) {
        tracing::warn!(%error, "could not start Annotate from unified picker");
        crate::feedback::play(crate::feedback::Tone::Error);
    }
}
