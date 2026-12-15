//! Labs › Translate's card while on: its hold shortcut, the language a
//! translation goes to, and whether each translation is spoken aloud.

use rune::{El, col};

use super::super::Ui;
use super::super::controls::{self, Paint};
use crate::app_settings::TRANSLATE_TARGETS;
use crate::desktop::i18n::tr;

pub(super) fn body(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let mut body = col().key("translate");
    #[cfg(target_os = "macos")]
    {
        use super::super::ShortcutTarget;
        use super::super::general::keys_button;
        body = body.child(controls::setting_row(
            p,
            "translate-shortcut",
            tr("Shortcut"),
            None,
            keys_button(ui, p, ShortcutTarget::Translate),
        ));
    }
    body = body.child(controls::setting_row(
        p,
        "translate-target-row",
        tr("Translate to"),
        None,
        translate_target(ui, p, layer),
    ));
    body.child(controls::toggle_row(
        p,
        "translate-speak",
        tr("Speak translation"),
        None,
        ui.settings.translate_speak,
        |ui: &mut Ui| {
            ui.update(|settings| settings.translate_speak = !settings.translate_speak);
        },
    ))
}

fn translate_target(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let labels: Vec<String> = TRANSLATE_TARGETS
        .iter()
        .map(|code| crate::translate::label(code))
        .collect();
    let selected = TRANSLATE_TARGETS
        .iter()
        .position(|code| *code == ui.settings.translate_target)
        .unwrap_or(0);
    super::super::general::quiet_select(
        ui,
        p,
        super::super::Menu::Pick("translate-target"),
        "translate-target".to_owned(),
        tr("Translate to"),
        labels,
        selected,
        |ui, index| {
            if let Some(code) = TRANSLATE_TARGETS.get(index) {
                ui.update(|settings| settings.translate_target = (*code).to_owned());
            }
        },
        layer,
    )
}
