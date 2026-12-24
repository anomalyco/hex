//! Small field, disclosure, and select pieces of the Custom API tab.

use rune::{El, TextEdit, row, text};

use super::super::super::controls::{self, DESCRIPTION, Paint};
use super::super::super::general::quiet_select_sized;
use super::super::super::{Menu, Ui};
use super::card::remote_row;
use super::selection::select_width;
use crate::app_settings::CustomProtocol;
use crate::desktop::i18n::tr;

pub(super) fn field_row(
    p: Paint,
    key: &str,
    title: &str,
    control: El,
    error: Option<(&'static str, String)>,
) -> El {
    let m = controls::METRICS;
    let mut col = rune::col()
        .key(key)
        .px(m.row_px)
        .py(4.0)
        .gap(4.0)
        .min_w(0.0);
    col = col.child(
        row()
            .key("line")
            .min_h(m.row_h)
            .gaps(8.0, 24.0)
            .center_y()
            .justify_between()
            .flex_wrap()
            .min_w(0.0)
            .radius(p.k.radius.md)
            .child(
                text(title.to_owned())
                    .key("label")
                    .font(p.row_title())
                    .color(p.text())
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .wrap()
                    .a11y_hidden(),
            )
            .child(control),
    );
    if let Some((error_key, error)) = error {
        col = col.child(
            text(error)
                .key(error_key)
                .font(DESCRIPTION)
                .color(p.danger())
                .wrap(),
        );
    }
    col
}

pub(super) fn base_url_row(
    p: Paint,
    edit: &TextEdit,
    placeholder: String,
    invalid: bool,
    reset: Option<El>,
) -> El {
    let input = rune_kit::TextInput::new(edit)
        .label("Base URL")
        .placeholder(placeholder)
        .width(Some(260.0))
        .invalid(invalid)
        .on_edit(|ui: &mut Ui| &mut ui.picker.remote.custom.base_url)
        .build(p.k)
        .key("custom-base-url");
    let control = match reset {
        Some(button) => row()
            .gap(8.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .child(input)
            .child(button),
        None => input,
    };
    field_row(
        p,
        "custom-base-url-row",
        "Base URL",
        control,
        invalid.then(|| {
            (
                "custom-base-url-error",
                tr("Enter a valid http:// or https:// URL").to_owned(),
            )
        }),
    )
}

pub(super) fn protocol_row(
    ui: &Ui,
    p: Paint,
    protocols: &[CustomProtocol],
    current: CustomProtocol,
    max_menu: f32,
    layer: &mut Vec<El>,
    pick: impl Fn(&mut Ui, CustomProtocol) + 'static,
) -> El {
    let labels: Vec<String> = protocols.iter().map(|pr| pr.label().to_owned()).collect();
    let selected = protocols.iter().position(|pr| *pr == current).unwrap_or(0);
    let width = select_width(p, &labels, 200.0, max_menu);
    let values = protocols.to_vec();
    let select = quiet_select_sized(
        ui,
        p,
        Menu::Pick("custom-protocol"),
        "custom-protocol".into(),
        tr("Protocol"),
        labels,
        selected,
        move |ui, index| {
            if let Some(next) = values.get(index).copied() {
                pick(ui, next);
            }
        },
        layer,
        width,
        None,
        None,
    )
    .max_w((max_menu - 120.0).max(160.0))
    .shrink()
    .min_w(0.0);
    remote_row(p, "custom-protocol-row", tr("Protocol"), None, select)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn variant_row(
    ui: &Ui,
    p: Paint,
    choices: Vec<(String, String)>,
    trigger_label: Option<String>,
    selected: usize,
    max_menu: f32,
    layer: &mut Vec<El>,
    pick: impl Fn(&mut Ui, String) + 'static,
) -> El {
    let labels: Vec<String> = choices.iter().map(|(_, label)| label.clone()).collect();
    let width = select_width(p, &labels, 160.0, max_menu);
    let picked: Vec<String> = choices.into_iter().map(|(raw, _)| raw).collect();
    let select = quiet_select_sized(
        ui,
        p,
        Menu::Pick("custom-variant"),
        "custom-variant".into(),
        tr("Reasoning effort"),
        labels,
        selected,
        move |ui, index| {
            let raw = picked.get(index).cloned().unwrap_or_default();
            pick(ui, raw);
        },
        layer,
        width,
        None,
        trigger_label,
    )
    .max_w((max_menu - 120.0).max(160.0))
    .shrink()
    .min_w(0.0);
    remote_row(
        p,
        "custom-variant-row",
        tr("Reasoning effort"),
        None,
        select,
    )
}

pub(super) fn advanced_toggle(p: Paint, open: bool) -> El {
    let c = &p.k.c;
    row()
        .key("custom-advanced")
        .role("button")
        .label(tr("Advanced"))
        .expanded(open)
        .min_h(controls::METRICS.row_h_compact)
        .px(controls::METRICS.row_px)
        .py(4.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .on_press(|ui: &mut Ui| {
            ui.picker.remote.custom.advanced_open = !ui.picker.remote.custom.advanced_open;
        })
        .child(
            text(tr("Advanced"))
                .key("title")
                .font(p.row_title())
                .color(p.text())
                .grow(1.0),
        )
        .child(
            rune::icon(
                if open {
                    &crate::rune_ui::list_detail::UNFOLDED
                } else {
                    &crate::rune_ui::list_detail::FOLDED
                },
                14.0,
            )
            .key("arrow")
            .color(c.icon_muted)
            .a11y_hidden(),
        )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn json_field(
    p: Paint,
    key: &str,
    title: &str,
    placeholder: &str,
    edit: &TextEdit,
    invalid: bool,
    error_key: &'static str,
    error: String,
    note: Option<String>,
    on_edit: impl Fn(&mut Ui) -> &mut TextEdit + 'static,
) -> El {
    let area = rune_kit::TextArea::new(edit)
        .label(title)
        .placeholder(placeholder)
        .rows(3)
        .width(None)
        .return_inserts_newline(true)
        .invalid(invalid)
        .on_edit(on_edit)
        .build(p.k)
        .key(key);
    let mut col = rune::col()
        .key(format!("{key}-row"))
        .px(controls::METRICS.row_px)
        .py(8.0)
        .gap(controls::METRICS.label_gap)
        .min_w(0.0)
        .child(
            text(title.to_owned())
                .key("title")
                .font(p.row_title())
                .color(p.text()),
        )
        .child(area);
    if let Some(note) = note {
        col = col.child(
            text(note)
                .key("note")
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        );
    }
    if invalid {
        col = col.child(
            text(error)
                .key(error_key)
                .font(DESCRIPTION)
                .color(p.danger())
                .wrap(),
        );
    }
    col
}
