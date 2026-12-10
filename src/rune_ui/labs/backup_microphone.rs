//! Labs › Backup microphone's own row: which microphone records a dictation
//! when the saved one is connected but silent.

use rune::{El, row, text};
use rune_kit::{Placement, Select, SelectAppearance};

use super::super::controls::{self, DEVICE_SELECT_WIDTH, Paint};
use super::super::settings::toggle_menu;
use super::super::{Menu, Ui};
use crate::desktop::i18n::{tr, tr_fill};

const MENU: Menu = Menu::Pick("backup-microphone");
const KEY: &str = "backup-microphone-device";

/// The backup's menu: System default first, then every connected input but
/// the saved microphone. A chosen backup that isn't connected stays listed.
/// The menu is as wide as General's microphone menu, so device names fit.
pub(super) fn body(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let choices = choices(ui);
    let labels: Vec<String> = choices.iter().map(|(_, label)| label.clone()).collect();
    let saved = &ui.settings.labs.backup_microphone_device;
    let selected = choices
        .iter()
        .position(|(device, _)| device == saved)
        .unwrap_or(0);
    let current = labels.get(selected).cloned().unwrap_or_default();
    let open = ui.open == Some(MENU);
    let control = Select::new(KEY, &labels)
        .appearance(SelectAppearance::Inline)
        .current(Some(current.as_str()))
        .open(open)
        .placement(Placement::BottomEnd)
        .menu_width(DEVICE_SELECT_WIDTH)
        .on_close(|ui: &mut Ui| ui.open = None)
        .on_choose(move |ui: &mut Ui, value: &str, _: &mut rune::Tx| {
            ui.open = None;
            if let Some((device, _)) = choices.iter().find(|(_, label)| label == value) {
                let device = device.clone();
                ui.update(|settings| settings.labs.backup_microphone_device = device);
            }
        })
        .build(p.k, layer)
        .on_press_tx(controls::revealing_press(
            open,
            format!("{KEY}-content"),
            Some(format!("option{selected}")),
            |ui: &mut Ui| toggle_menu(ui, MENU),
        ))
        .label(tr("Backup microphone"))
        .a11y_value(current)
        .mr(-8.0);
    row()
        .key("backup-microphone-row")
        .gap(8.0)
        .center_y()
        .flex_wrap()
        .child(
            text(tr("Backup"))
                .key("label")
                .font(controls::DESCRIPTION)
                .color(p.muted()),
        )
        .child(control)
}

/// Each choice's saved value (`None` is System default) and label.
fn choices(ui: &Ui) -> Vec<(Option<String>, String)> {
    let listed = ui
        .microphones
        .as_ref()
        .ok()
        .map(|devices| devices.names.as_slice())
        .unwrap_or_default();
    let main = ui.settings.microphone.as_deref();
    let mut choices = vec![(None, tr("System default").to_owned())];
    choices.extend(
        listed
            .iter()
            .filter(|name| Some(name.as_str()) != main)
            .map(|name| (Some(name.clone()), name.clone())),
    );
    if let Some(saved) = &ui.settings.labs.backup_microphone_device
        && !choices
            .iter()
            .any(|(device, _)| device.as_ref() == Some(saved))
    {
        // Only a list that names inputs can tell it's missing.
        let label = if listed.is_empty() || Some(saved.as_str()) == main {
            saved.clone()
        } else {
            tr_fill("{} (not connected)", saved)
        };
        choices.push((Some(saved.clone()), label));
    }
    choices
}
