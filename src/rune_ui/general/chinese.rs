//! Chinese dictation output controls under General › Language: script choice
//! (Simplified, Traditional Taiwan, Traditional Hong Kong) and spacing between
//! Chinese characters and English words or numbers. Shown only when Chinese or
//! Cantonese is the selected transcription language, so pure English layouts
//! and goldens stay untouched.

use rune::El;

use super::super::Ui;
use super::super::controls::{CardRow, Paint, icon_toggle_row};
use super::super::icons::{LANGUAGES, TEXT_TOOL};
use super::pick_row;
use crate::app_settings::ChineseScript;
use crate::desktop::i18n::tr;

pub(in crate::rune_ui) fn shown(ui: &Ui) -> bool {
    matches!(ui.settings.transcription.language.as_str(), "zh" | "yue")
}

pub(super) fn rows(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    if !shown(ui) {
        return Vec::new();
    }
    let scripts = ChineseScript::ALL;
    let selected = scripts
        .iter()
        .position(|&script| script == ui.settings.chinese_script)
        .unwrap_or(0);
    vec![
        pick_row(
            ui,
            p,
            "chinese-script",
            &TEXT_TOOL,
            tr("Chinese script"),
            scripts.iter().map(|script| tr(script.label())).collect(),
            selected,
            |ui, index| {
                let script = ChineseScript::from_index(index);
                if ui.settings.chinese_script != script {
                    ui.update(|settings| settings.chinese_script = script);
                }
            },
            layer,
        ),
        icon_toggle_row(
            p,
            "cjk-spacing",
            &LANGUAGES,
            tr("Space between Chinese and English"),
            tr("Adds a space between Chinese characters and English words or numbers"),
            ui.settings.cjk_spacing,
            |ui: &mut Ui| {
                let spacing = !ui.settings.cjk_spacing;
                ui.update(|settings| settings.cjk_spacing = spacing);
            },
        )
        .into(),
    ]
}
