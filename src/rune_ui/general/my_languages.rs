//! Labs › Only my languages under General › Language: while Language is
//! Auto on a model whose Auto can be limited, the languages it picks among.
//! The list is shared by every model; each model's menu offers the languages
//! it knows, and a saved language it doesn't know stays saved for the next.

use rune::El;

use super::super::controls::{
    CardRow, Choice, Paint, SELECT_WIDTH, SelectAction, nested, select_sized, setting_row,
};
use super::super::settings::toggle_menu;
use super::super::{Menu, Ui};
use crate::desktop::i18n::{tr, tr_fill};
use crate::labs::Feature;
use crate::transcription::models::{
    self as transcription_models, AUTO_LANGUAGE, AutoLanguages, language_name, menu_order,
};

const KEY: &str = "auto-languages";
const MENU: Menu = Menu::Pick(KEY);

/// How the selected model's Auto can be limited, while the row shows.
fn kind(ui: &Ui) -> Option<AutoLanguages> {
    let selection = &ui.settings.transcription;
    if !Feature::OnlyMyLanguages.on(&ui.settings) || selection.language != AUTO_LANGUAGE {
        return None;
    }
    Some(transcription_models::definition(selection.model).auto_languages())
        .filter(|kind| *kind != AutoLanguages::None)
}

pub(in crate::rune_ui) fn shown(ui: &Ui) -> bool {
    kind(ui).is_some()
}

/// What the closed select reads: the chosen languages this model knows,
/// by name while two fit, else how many.
fn label(chosen: &[&str]) -> String {
    match chosen {
        [] => tr("Any language").to_owned(),
        [_] | [_, _] => chosen
            .iter()
            .map(|code| language_name(code))
            .collect::<Vec<_>>()
            .join(", "),
        _ => tr_fill("{} languages", &chosen.len().to_string()),
    }
}

pub(super) fn rows(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> Vec<CardRow> {
    let Some(kind) = kind(ui) else {
        return Vec::new();
    };
    let model = transcription_models::definition(ui.settings.transcription.model);
    let saved = &ui.settings.labs.auto_languages;
    let offered = menu_order(&model.auto_language_choices());
    let chosen: Vec<&str> = saved
        .iter()
        .filter_map(|code| offered.iter().copied().find(|known| known == code))
        .collect();
    let choices = offered
        .iter()
        .map(|&code| Choice {
            label: language_name(code).to_owned(),
            detail: None,
            selected: chosen.contains(&code),
            choose: Box::new(move |ui: &mut Ui| {
                ui.update(|settings| {
                    let list = &mut settings.labs.auto_languages;
                    match list.iter().position(|saved| saved == code) {
                        Some(index) => {
                            list.remove(index);
                        }
                        None => list.push(code.to_owned()),
                    }
                });
            }),
        })
        .collect();
    let actions = if chosen.is_empty() {
        Vec::new()
    } else {
        vec![SelectAction {
            key: "deselect-all",
            label: tr("Deselect all").to_owned(),
            choose: Box::new(|ui: &mut Ui| {
                ui.update(|settings| settings.labs.auto_languages.clear());
            }),
        }]
    };
    let control = select_sized(
        p,
        &format!("{KEY}-control"),
        tr("Your languages"),
        &label(&chosen),
        None,
        ui.open == Some(MENU),
        choices,
        actions,
        |ui: &mut Ui| toggle_menu(ui, MENU),
        layer,
        SELECT_WIDTH,
    );
    let description = match kind {
        AutoLanguages::Script => tr("Blocks alphabets these languages don't use"),
        _ => tr("Auto only picks from these"),
    };
    vec![
        nested(setting_row(
            p,
            KEY,
            tr("Your languages"),
            Some(description),
            control,
        ))
        .into(),
    ]
}
