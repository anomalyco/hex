use super::{Ui, entries, matches, row};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::{
    Pane,
    controls::{self, ButtonKind, METRICS, Paint, search::FilledSearch},
    list_detail, settings, sidebar_v2,
};
use rune::{El, Key, KeyEvent, LiveRegion, Tx, col, text};
use rune_kit::TextInput;

const SCROLL: &str = "shortcuts-scroll";
const FILTER: &str = "shortcuts-search";
const FILTER_WIDTH: f32 = 210.0;
const FILTER_HEIGHT: f32 = 30.0;

pub(in crate::rune_ui) fn on_key(ui: &mut Ui, e: &KeyEvent, tx: &mut Tx) -> bool {
    if ui.pane != Pane::Shortcuts
        || ui.labs_open
        || !ui.find.clear_layer.get()
        || ui.tour.is_some()
        || ui.modal.is_some()
        || ui.open.is_some()
        || tx.text_focused()
        || tx.key_repeat()
        || !matches!(ui.capture, settings::Capture::Idle)
    {
        return false;
    }
    match &e.key {
        Key::Text(s) if s == "/" && !e.is_command_chord() => {
            let field = &mut ui.shortcuts;
            field.focused = true;
            field.set_selection(0, field.text.len());
            true
        }
        Key::Escape if !ui.shortcuts.text.is_empty() && !tx.focus_within("sidebar") => {
            clear(ui, tx);
            true
        }
        _ => false,
    }
}

fn changed(ui: &mut Ui, tx: &mut Tx) {
    ui.find.sidebar = Default::default();
    tx.scroll_to_instant(SCROLL, 0.0, 0.0);
    let count = entries(ui)
        .iter()
        .filter(|entry| matches(entry, &ui.shortcuts.text))
        .count();
    let message = match count {
        0 => tr("No shortcuts found").to_owned(),
        1 => tr("1 result").to_owned(),
        n => tr_fill("{} results", &n.to_string()),
    };
    tx.announce(message, LiveRegion::Polite);
}

fn clear(ui: &mut Ui, tx: &mut Tx) {
    ui.shortcuts.clear();
    ui.shortcuts.focused = true;
    changed(ui, tx);
}

fn filter(ui: &Ui, p: Paint) -> El {
    if p.refined {
        return FilledSearch::new(FILTER, &ui.shortcuts, tr("Search shortcuts"), |ui| {
            &mut ui.shortcuts
        })
        .label(tr("Search shortcuts by action or key"))
        .width(Some(FILTER_WIDTH))
        .min_w(METRICS.fact_label_w)
        .on_change(changed)
        .build(p);
    }
    let state = &ui.shortcuts;
    let mut input = TextInput::new(state)
        .plain()
        .placeholder(tr("Search shortcuts"))
        .label(tr("Search shortcuts by action or key"))
        .width(None)
        .height(FILTER_HEIGHT)
        .leading(sidebar_v2::search_icon(p))
        .on_edit(|ui: &mut Ui| &mut ui.shortcuts)
        .on_change(changed)
        .on_key(|ui: &mut Ui, e: &KeyEvent, tx: &mut Tx| {
            if e.key != Key::Escape || ui.shortcuts.is_composing() {
                return false;
            }
            if ui.shortcuts.text.is_empty() {
                ui.shortcuts.focused = false;
            } else {
                clear(ui, tx);
            }
            true
        });
    if !state.text.is_empty() {
        input = input
            .clear_button()
            .clear_button_label(tr("Clear search"))
            .on_action(clear);
    }
    let c = &p.k.c;
    let shell = rune::row()
        .key(FILTER)
        .w(FILTER_WIDTH)
        .shrink()
        .min_w(METRICS.fact_label_w)
        .radius(p.k.radius.lg)
        .fill(if p.k.dark { c.layer_01 } else { c.layer_02 })
        .hover(c.hover)
        .child(input.build(p.k).grow(1.0).shrink().min_w(0.0));
    if state.focused {
        shell.border(p.hair.max(1.0), c.border_focus)
    } else {
        shell
    }
}

fn empty(p: Paint) -> El {
    col()
        .key("shortcuts-empty")
        .pt(METRICS.section_gap * 2.0)
        .items_center()
        .gap(METRICS.label_gap)
        .child(
            text(tr("No shortcuts found"))
                .font(p.strong())
                .color(p.muted())
                .wrap(),
        )
        .child(controls::button(
            p,
            "shortcuts-clear",
            tr("Clear search"),
            ButtonKind::Secondary,
            clear,
        ))
}

pub(in crate::rune_ui) fn pane(ui: &Ui, p: Paint) -> (Vec<El>, El) {
    let mut rows = entries(ui);
    rows.retain(|entry| matches(entry, &ui.shortcuts.text));
    let mut page = controls::page(p, "shortcuts-content");
    if rows.is_empty() {
        page = page.child(empty(p));
    }
    for group in rows.chunk_by(|a, b| a.group == b.group) {
        let title = group[0].group;
        page = page.child(controls::section(
            p,
            title,
            tr(title),
            group.iter().map(|entry| row::view(p, entry)).collect(),
        ));
    }
    let body = list_detail::settings_body(p, SCROLL, page)
        .label(tr("Shortcuts"))
        .focusable(true);
    (vec![filter(ui, p)], body)
}
