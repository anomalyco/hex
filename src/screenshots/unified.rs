//! Controller for Labs › Unified capture (macOS): opens the unified picker for
//! screenshots or recordings, populates the bottom capture bar, handles its
//! actions, and hands off Shift-to-Annotate.

use super::picker::{Intent, PickMode, Purpose};
use crate::app_settings::RecordKind;
use crate::capture_host::{CaptureCommand, CaptureControl};
use crate::rune_ui::capture_capsule::picker::unified::{Bar, BarAction, BarPurpose};
use crate::rune_ui::capture_capsule::toolbar;

/// Opens the unified picker for recording, starting on the saved `record_kind`.
pub(super) fn open_record() -> bool {
    if !crate::app_settings::capture_on() {
        return false;
    }
    let mode = match crate::app_settings::screenshot_settings().record_kind {
        RecordKind::Area => PickMode::Area,
        RecordKind::Window => PickMode::Window,
        RecordKind::Screen => PickMode::Screen,
    };
    super::open_mode(true, mode, false)
}

/// Populates the unified bar once Screen Recording permission is verified,
/// or clears it when the lab is off.
pub(super) fn configure(id: u64, intent: Intent, is_unified: bool) {
    toolbar::forget_menu();
    if is_unified {
        opened(id, intent);
        return;
    }
    if let Some(overlays) = super::OVERLAYS.get() {
        overlays.picker.set_bar(None);
        overlays.picker.set_screen_label(match intent.purpose {
            Purpose::Record => crate::desktop::i18n::tr("Full screen · Click to record"),
            Purpose::Shot => crate::desktop::i18n::tr("Full screen · Click to capture"),
        });
    }
}

/// Populates the unified bar once Screen Recording permission is verified,
/// then loads the microphone list in the background.
fn opened(id: u64, intent: Intent) {
    let Some(overlays) = super::OVERLAYS.get() else {
        return;
    };
    let annotate = crate::app_settings::capture_on();
    let settings = crate::app_settings::screenshot_settings();
    let bar = Bar {
        purpose: match intent.purpose {
            Purpose::Shot => BarPurpose::Shot,
            Purpose::Record if annotate => BarPurpose::Record,
            Purpose::Record => BarPurpose::Shot,
        },
        annotate,
        microphone: settings.record_microphone,
        microphones: None,
        system_audio: settings.record_system_audio,
        over: false,
        act,
    };
    super::shift::arm(scrawl_capture::capture::modifier_flags());
    overlays.picker.set_bar(Some(bar));
    overlays
        .picker
        .set_screen_label(crate::desktop::i18n::tr("Full screen"));

    if !annotate {
        return;
    }
    let picker = overlays.picker.clone();
    let spawned = std::thread::Builder::new()
        .name("hex-unified-mics".into())
        .spawn(move || {
            let microphones = super::toolbar::microphones();
            if super::front().picker_current(id) {
                picker.update_bar(move |bar| bar.microphones = Some(microphones));
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not load microphones for the unified capture bar");
    }
}

/// Handles a click or menu choice on the unified capture bar.
pub(super) fn act(action: BarAction) {
    match action {
        BarAction::Purpose(purpose) => {
            if purpose == BarPurpose::Record && !crate::app_settings::capture_on() {
                return;
            }
            let purpose = match purpose {
                BarPurpose::Shot => Purpose::Shot,
                BarPurpose::Record => Purpose::Record,
            };
            super::front().picker_set_purpose(purpose);
        }
        BarAction::Target(mode) => {
            let Some(pick) = PickMode::from_mode(mode) else {
                return;
            };
            let mut state = super::front();
            if let Some((id, purpose)) = state.picker_set_mode(pick) {
                super::shift::set_dragging(false);
                if purpose == Purpose::Record {
                    let kind = match pick {
                        PickMode::Area => RecordKind::Area,
                        PickMode::Window => RecordKind::Window,
                        PickMode::Screen => RecordKind::Screen,
                    };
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
        BarAction::Close => super::cancel(),
        BarAction::Annotate => annotate(false),
    }
}

/// Closes the picker and starts an Annotate capture of the window under the
/// pointer (or `CaptureTarget::Pointer` if over the desktop). When triggered
/// by holding Shift, sends [`CaptureCommand::StartShift`] so inking begins
/// immediately while Shift stays held alone.
pub(super) fn annotate(from_shift: bool) {
    if !crate::app_settings::capture_on() {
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
