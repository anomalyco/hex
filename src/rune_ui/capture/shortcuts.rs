//! The Shortcuts section of the unified Capture settings pane.

use rune::{El, row};

use super::super::controls::{
    self, CardRow, Paint, icon_button, icon_described_row, icon_row, note,
};
#[cfg(all(target_os = "macos", hex_capture))]
use super::super::controls::{folding, icon_row_tagged};
use super::super::general::keys_button;
use super::super::icons::{CALL, PEN};
#[cfg(all(target_os = "macos", hex_capture))]
use super::super::icons::{CAMERA, REFRESH, SCAN_TEXT};
#[cfg(all(target_os = "macos", hex_capture))]
use super::super::labs::screenshots;
#[cfg(all(target_os = "macos", hex_capture))]
use super::super::lists::lab_tag;
use super::super::settings::{command_row, granted};
use super::super::{ShortcutTarget, Ui};
#[cfg(all(target_os = "macos", hex_capture))]
use super::{fold_row, with_icon};
use crate::desktop::i18n::tr;
#[cfg(all(target_os = "macos", hex_capture))]
use crate::labs::Feature;

pub(super) fn section(ui: &Ui, p: Paint) -> Option<El> {
    let mut rows: Vec<CardRow> = Vec::new();
    #[cfg(all(target_os = "macos", hex_capture))]
    let dev = crate::dev_build::is_dev_build();
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.labs.screenshots {
        rows.push(
            icon_row(
                p,
                "screenshot-shortcut",
                &CAMERA,
                tr("Open capture toolbar"),
                None,
                screenshots::capture_control(ui, p),
            )
            .into(),
        );
    }
    if ui.settings.screen_recording_on()
        && let Some(shortcut) = record_shortcut_row(ui, p)
    {
        rows.push(shortcut.into());
    }
    if ui.settings.capture.enabled {
        push_annotate_rows(ui, p, &mut rows);
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.labs.screenshots && dev {
        rows.push(with_icon(p, &SCAN_TEXT, true, screenshots::text_shortcut(ui, p)).into());
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    if ui.settings.labs.screenshots && crate::screenshots::system_takes_shortcut() {
        rows.push(screenshots::system_shortcut_notice(p, true).into());
    }
    #[cfg(all(target_os = "macos", hex_capture))]
    push_direct_fold(ui, p, dev, &mut rows);
    (!rows.is_empty()).then(|| controls::section(p, "shortcuts", tr("Shortcuts"), rows))
}

fn push_annotate_rows(ui: &Ui, p: Paint, rows: &mut Vec<CardRow>) {
    if ui.records_shortcuts() {
        rows.push(
            icon_row(
                p,
                "capture-shortcut",
                &PEN,
                tr("Annotate"),
                Some(tr("Hold while recording to draw")),
                keys_button(ui, p, ShortcutTarget::Capture),
            )
            .into(),
        );
        return;
    }
    rows.push(
        note(
            "no-portal",
            tr("Your desktop has no shortcuts portal. Bind this command in its keyboard settings."),
            p.muted(),
        )
        .into(),
    );
    rows.push(
        command_row(
            p,
            "capture-command",
            tr("Annotate"),
            tr("Start and stop an annotation"),
            &["hex annotate toggle"],
        )
        .into(),
    );
}

fn record_shortcut_row(ui: &Ui, p: Paint) -> Option<El> {
    if !ui.records_shortcuts() {
        return None;
    }
    let s = &ui.settings.screenshots;
    let needs_save = !ui.platform.caps.recording_options && !s.record_save_file;
    let conflict = !needs_save
        && s.record_hotkey.is_some()
        && ui.settings.active_screenshot_record_hotkey().is_none();
    let description = if conflict {
        Some((tr("Already in use").to_owned(), p.danger()))
    } else if s.record_hotkey.is_some() {
        granted(ui, p, ShortcutTarget::ScreenshotRecord)
    } else {
        None
    };
    let mut control = row().key("control").gap(4.0).center_y().child(keys_button(
        ui,
        p,
        ShortcutTarget::ScreenshotRecord,
    ));
    if s.record_hotkey.is_some() {
        control = control.child(icon_button(
            p,
            "clear-screenshot-record-shortcut",
            &rune_theme_opencode::icons::TRASH,
            tr("Clear shortcut"),
            |ui: &mut Ui| {
                ui.update(|settings| settings.screenshots.record_hotkey = None);
            },
        ));
    }
    Some(icon_described_row(
        p,
        "screenshot-record-shortcut",
        &CALL,
        tr("Record screen"),
        description,
        control,
    ))
}

#[cfg(all(target_os = "macos", hex_capture))]
fn push_direct_fold(ui: &Ui, p: Paint, dev: bool, rows: &mut Vec<CardRow>) {
    let has_screenshots = ui.settings.labs.screenshots && dev;
    let has_replay = ui.settings.capture.enabled
        && Feature::AnnotateReplay.on_this_os()
        && Feature::AnnotateReplay.on(&ui.settings);
    if !has_screenshots && !has_replay {
        return;
    }
    let mut bound = 0usize;
    if has_screenshots {
        let s = &ui.settings.screenshots;
        bound += [
            &s.area_hotkey,
            &s.window_hotkey,
            &s.screen_hotkey,
            &s.history_hotkey,
        ]
        .into_iter()
        .filter(|binding| binding.is_some())
        .count();
    }
    if has_replay && ui.settings.capture.replay_hotkey.is_some() {
        bound += 1;
    }
    let summary = (bound > 0).then(|| bound.to_string());
    let open = ui.capture_folds.direct_shortcuts;
    rows.push(
        fold_row(
            p,
            "capture-direct-shortcuts-fold",
            tr("Direct shortcuts & macOS replacement"),
            summary.as_deref(),
            open,
            |ui| ui.capture_folds.direct_shortcuts ^= true,
        )
        .into(),
    );
    let mut nested = Vec::new();
    if open {
        if has_screenshots {
            nested.push(screenshots::shortcut_row(
                ui,
                p,
                "screenshot-area-shortcut",
                tr("Capture area"),
                ShortcutTarget::ScreenshotArea,
            ));
            nested.push(screenshots::shortcut_row(
                ui,
                p,
                "screenshot-window-shortcut",
                tr("Capture window"),
                ShortcutTarget::ScreenshotWindow,
            ));
            nested.push(screenshots::shortcut_row(
                ui,
                p,
                "screenshot-screen-shortcut",
                tr("Capture full screen"),
                ShortcutTarget::ScreenshotScreen,
            ));
            nested.push(screenshots::shortcut_row(
                ui,
                p,
                "screenshot-history-shortcut",
                tr("Show screenshot history"),
                ShortcutTarget::ScreenshotHistory,
            ));
        }
        if has_replay {
            nested.push(replay_shortcut_row(ui, p));
        }
        if has_screenshots {
            nested.extend(screenshots::system_rows(ui, p));
        }
    }
    rows.push(folding("capture-direct-shortcuts", nested));
}

#[cfg(all(target_os = "macos", hex_capture))]
fn replay_shortcut_row(ui: &Ui, p: Paint) -> El {
    let mut control = row()
        .key("capture-replay-shortcut-control")
        .gap(4.0)
        .center_y()
        .child(keys_button(ui, p, ShortcutTarget::CaptureReplay));
    if ui.settings.capture.replay_hotkey.is_some() {
        control = control.child(icon_button(
            p,
            "clear-capture-replay-shortcut",
            &rune_theme_opencode::icons::TRASH,
            tr("Clear shortcut"),
            |ui: &mut Ui| {
                ui.update(|settings| settings.capture.replay_hotkey = None);
            },
        ));
    }
    let plain = Paint { icons: false, ..p };
    icon_row_tagged(
        plain,
        "capture-replay-shortcut",
        &REFRESH,
        tr("Replay last 15 s"),
        Some(lab_tag(p)),
        Some(tr("Press to save. Hold to narrate.")),
        control,
    )
}
