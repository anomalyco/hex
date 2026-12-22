//! The Screen recording section of the unified Capture settings pane.

use rune::El;

use super::super::Ui;
use super::super::controls::{
    self, ButtonKind, Paint, button_enabled, note, segmented, setting_row,
};
use super::super::labs::recording;
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
use crate::desktop::i18n::tr;

pub(super) fn section(ui: &Ui, p: Paint) -> El {
    let active = recording::is_recording(ui);
    let needs_save =
        !ui.platform.caps.recording_options && !ui.settings.screenshots.record_save_file;
    let mut rows = vec![setting_row(
        p,
        "screen-recording-action",
        tr("Record now"),
        None,
        button_enabled(
            p,
            "toggle-screen-recording",
            if active {
                tr("Stop recording")
            } else {
                tr("Start recording")
            },
            ButtonKind::Secondary,
            !needs_save || active,
            |ui, _| recording::toggle_recording(ui),
        ),
    )];
    if recording::failed(ui) {
        rows.push(note("recording-error", tr("Recording failed."), p.danger()));
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.platform.caps.recording_options {
        rows.extend(super::super::labs::screenshots::audio_rows(ui, p));
        rows.extend(super::super::labs::screenshots::encoding_rows_without_1x(
            ui, p,
        ));
    } else {
        rows.push(portable_microphone_row(ui, p));
    }
    #[cfg(not(all(target_os = "macos", hex_capture)))]
    rows.push(portable_microphone_row(ui, p));
    controls::section(p, "screen-recording", tr("Screen recording"), rows)
}

fn portable_microphone_row(ui: &Ui, p: Paint) -> El {
    let mic = usize::from(
        !ui.settings
            .screenshots
            .record_microphone
            .eq_ignore_ascii_case(RECORD_MICROPHONE_NONE),
    );
    setting_row(
        p,
        "record-microphone",
        tr("Microphone"),
        (mic == 1).then(|| {
            tr("If audio can’t be added to the video, Hex saves it as a separate WAV file")
        }),
        segmented(
            p,
            "record-microphone-control",
            tr("Microphone"),
            &[tr("None"), tr("Same as dictation")],
            mic,
            |ui, index| {
                ui.update(|settings| {
                    settings.screenshots.record_microphone =
                        [RECORD_MICROPHONE_NONE, RECORD_MICROPHONE_DEFAULT][index].into();
                });
            },
        ),
    )
}
