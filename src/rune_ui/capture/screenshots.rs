//! The Screenshots section of the Capture pane (macOS).

use rune::El;

use super::super::Ui;
use super::super::controls::{self, CardRow, Paint, folding};
use super::super::labs::screenshots;
use super::fold_row;
use crate::app_settings::ScreenshotSettings;
use crate::desktop::i18n::{tr, tr_fill};

pub(super) fn section(ui: &Ui, p: Paint) -> El {
    let open = ui.capture_folds.picker_window;
    let summary = picker_summary(&ui.settings.screenshots);
    let mut rows: Vec<CardRow> = screenshots::format_rows(ui, p)
        .into_iter()
        .map(Into::into)
        .collect();
    rows.push(screenshots::copy_closes_row(ui, p).into());
    rows.push(
        fold_row(
            p,
            "capture-picker-window-fold",
            tr("Picker & window framing"),
            Some(&summary),
            open,
            |ui| ui.capture_folds.picker_window ^= true,
        )
        .into(),
    );
    let nested = if open {
        screenshots::picker_window_rows(ui, p)
    } else {
        Vec::new()
    };
    rows.push(folding("capture-picker-window", nested));
    controls::section(p, "screenshots", tr("Screenshots"), rows)
}

fn picker_summary(s: &ScreenshotSettings) -> String {
    let timer = if s.timer_seconds == 0 {
        tr("Off").to_owned()
    } else {
        tr_fill("{}s", &s.timer_seconds.to_string())
    };
    let toolbar = tr(s.toolbar_position.name());
    let background = if s.window_wallpaper {
        tr("Wallpaper")
    } else {
        tr("Transparent")
    };
    // Neither "Freeze" nor "Live" is in `desktop::i18n`; reuse the existing
    // "Freeze screen" label when frozen and omit it when live.
    if s.freeze_screen {
        format!(
            "{timer} · {} · {toolbar} · {background}",
            tr("Freeze screen")
        )
    } else {
        format!("{timer} · {toolbar} · {background}")
    }
}
