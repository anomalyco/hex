//! Labs › History actions: the detail card's Compare view and its Transform
//! and copy row, split from the pane to keep that file under the source cap.

use rune::{El, Tx, col, row, text};
use rune_kit::{Select, SelectAppearance};

use super::{HistoryEntry, Menu, Ui};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::controls::Paint;
use crate::rune_ui::list_detail as ld;
use crate::rune_ui::lists::section_label;

/// The entry's cleaned text beside the original transcript it started from.
pub(super) fn compare(p: Paint, entry: &HistoryEntry) -> El {
    let column = |key: &str, label: &str, body: String, color| {
        col()
            .key(key)
            .grow(1.0)
            .gap(6.0)
            .child(section_label(p, "label", label))
            .child(
                text(body)
                    .key("value")
                    .font(p.k.ty.body)
                    .color(color)
                    .wrap(),
            )
    };
    row()
        .key("compare")
        .gap(16.0)
        .child(column(
            "compare-original",
            tr("Original"),
            entry.raw_text.clone(),
            p.muted(),
        ))
        .child(column(
            "compare-cleaned",
            tr("Cleaned"),
            entry.final_text.clone(),
            p.text(),
        ))
}

/// Copy the entry's original transcript rewritten by one of your modes. It
/// copies text out and never writes the entry, so History keeps what it
/// stored.
pub(super) fn transform(ui: &Ui, p: Paint, id: u64, layer: &mut Vec<El>) -> El {
    let processing = &ui.settings.dictation_processing;
    let labels: Vec<String> = std::iter::once(&processing.default_mode)
        .chain(&processing.modes)
        .map(|mode| mode.name.clone())
        .collect();
    let current = tr("Transform and copy");
    let menu = Menu::Pick("history-transform");
    let select = Select::new("history-transform", &labels)
        .appearance(SelectAppearance::Inline)
        .current(Some(current))
        .open(ui.open == Some(menu))
        .on_toggle(move |ui: &mut Ui| {
            if ui.open == Some(menu) {
                ui.open = None;
            } else {
                ui.open = Some(menu);
            }
        })
        .on_close(|ui: &mut Ui| ui.open = None)
        .on_choose(move |ui: &mut Ui, choice: &str, tx: &mut Tx| {
            let processing = &ui.settings.dictation_processing;
            let mode = std::iter::once(&processing.default_mode)
                .chain(&processing.modes)
                .find(|mode| mode.name == choice)
                .cloned();
            if let Some(mode) = mode {
                ui.history
                    .transform_into(id, choice, &mode, |text| tx.copy(text));
            }
            ui.open = None;
        })
        .build(p.k, layer)
        .label(tr("Transform and copy"))
        .a11y_value(current);
    let mut section = col()
        .key("transform")
        .gap(6.0)
        .child(section_label(p, "label", tr("Transform and copy")))
        .child(select);
    if let Some((_, mode)) = ui
        .history
        .transformed
        .as_ref()
        .filter(|(entry, _)| *entry == id)
    {
        section = section.child(ld::meta_text(
            p,
            &tr_fill("The {} version is on the clipboard", mode),
        ));
    }
    section
}
