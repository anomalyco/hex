//! Labs › New settings window's card while on: the row-icon density choice
//! (All, Limited, or None).

use rune::{El, row, text};

use super::super::Ui;
use super::super::controls::{self, Paint};
use crate::app_settings::SettingsRowsIcons;
use crate::desktop::i18n::tr;

pub(super) fn body(ui: &Ui, p: Paint) -> El {
    let labels: Vec<&str> = SettingsRowsIcons::ALL
        .iter()
        .map(|icons| tr(icons.name()))
        .collect();
    let selected = SettingsRowsIcons::ALL
        .iter()
        .position(|icons| *icons == ui.settings.labs.new_settings_window_icons)
        .unwrap_or(0);
    row()
        .key("settings-rows-icons-row")
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text(tr("Icons"))
                .key("label")
                .font(controls::DESCRIPTION)
                .color(p.muted())
                .a11y_hidden(),
        )
        .child(controls::segmented(
            p,
            "settings-rows-icons",
            tr("Icons"),
            &labels,
            selected,
            |ui, index| {
                let icons = SettingsRowsIcons::ALL[index];
                ui.update(|settings| settings.labs.new_settings_window_icons = icons);
            },
        ))
}
