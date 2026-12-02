//! Chinese script choice under General › Language (Simplified, Traditional
//! Taiwan, Traditional Hong Kong). Shown only when Chinese or Cantonese is the
//! selected transcription language, so pure English layouts stay untouched;
//! Chinese-English spacing lives in Output alongside the other formatting controls.

use rune::El;

use super::super::Ui;
use super::super::controls::{CardRow, Paint, nested, setting_row};
use super::pick_select;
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
    let control = pick_select(
        ui,
        p,
        "chinese-script",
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
    );
    vec![
        nested(setting_row(
            p,
            "chinese-script",
            tr("Chinese script"),
            None,
            control,
        ))
        .into(),
    ]
}
