//! The single searchable Model row and the Variant row shared by Console and
//! both OpenCode servers.

use std::rc::Rc;

use rune::{Align, Color, Cursor, El, Transition, Tx, col, el, row, text};
use rune_kit::headless::{
    self, ComboboxEvent, ComboboxFilter, ComboboxOption, ComboboxSearchKeyConfig,
    ComboboxSearchKeyOutcome, anchor_trigger, combobox_option_key, combobox_search_label,
    filter_combobox_options, handle_combobox_search_key_with, on_combobox_search_change,
    toggle_combobox, trigger_key,
};
use rune_kit::{Placement, Popover, PopupRowMetrics, TextInput};

use super::super::super::Menu;
use super::super::super::Ui;
use super::super::super::controls::{self, Paint};
use super::super::super::general::quiet_select_sized;
use super::card::{remote_row, remote_row_extra};
use super::opencode::Catalog;
use super::opencode_remote::Catalog as RemoteCatalog;
use super::selection::{
    DEFAULT_PROVIDER, ModelSlot, default_model, disambiguate_labels, model_display, models_for,
    provider_display, provider_labels, providers, select_model_choice, select_width,
    variant_choices,
};
use crate::console::{RemoteModel, RemoteModelApi, RemoteModelCost};
use crate::desktop::i18n::{tr, tr_fill, tr_named};

/// The muted pricing line shown under Model: USD rates from the catalog's raw
/// numbers, token rates per million tokens and audio by its declared unit.
pub(super) fn cost_subtitle(cost: &RemoteModelCost) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut token_parts: Vec<String> = Vec::new();
    if let Some(price) = &cost.input {
        token_parts.push(tr_named("{price} in", &[("price", price)]));
    }
    if let Some(price) = &cost.output {
        token_parts.push(tr_named("{price} out", &[("price", price)]));
    }
    match (&cost.cache_read, &cost.cache_write) {
        (Some(read), None) => token_parts.push(tr_named("{price} cached", &[("price", read)])),
        (Some(read), Some(write)) => {
            token_parts.push(tr_named("{price} cache read", &[("price", read)]));
            token_parts.push(tr_named("{price} cache write", &[("price", write)]));
        }
        (None, Some(write)) => {
            token_parts.push(tr_named("{price} cache write", &[("price", write)]))
        }
        (None, None) => {}
    }
    if !token_parts.is_empty() {
        parts.push(format!("{}{}", token_parts.join(" · "), tr(" / M tokens")));
    }
    if let Some(price) = &cost.audio_input {
        let audio = match cost.audio_unit.as_deref() {
            Some("minute") => tr_named("{price} / min", &[("price", price)]),
            Some("second") => tr_named("{price} / s", &[("price", price)]),
            Some("character") => tr_named("{price} / M chars", &[("price", price)]),
            _ => tr_named("Audio {price} in / M tokens", &[("price", price)]),
        };
        parts.push(audio);
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Status-line pricing per token / audio unit, compact enough for a picker row.
pub(super) fn option_price(cost: &RemoteModelCost) -> Option<String> {
    match (&cost.input, &cost.output) {
        (Some(input), Some(output)) => Some(format!("{input} / {output} /M")),
        (Some(input), None) => Some(format!("{input} /M")),
        (None, Some(output)) => Some(format!("{output} /M")),
        (None, None) => cost.audio_input.as_ref().map(|price| {
            let unit = match cost.audio_unit.as_deref() {
                Some("minute") => " / min",
                Some("second") => " / s",
                Some("character") => " / M chars",
                _ => " /M",
            };
            format!("{price}{unit}")
        }),
    }
}

pub(super) fn popup_row_metrics(k: &rune_kit::Kit) -> PopupRowMetrics {
    let m = k
        .metrics
        .popup_row
        .unwrap_or_else(|| PopupRowMetrics::kit(k));
    PopupRowMetrics {
        height: m.height.max(0.0),
        radius: m.radius.max(0.0),
        selected_fill: m.selected_fill,
    }
}

/// Filters like the built-in fuzzy matcher, then groups matches into provider
/// sections ordered by the provider's first appearance in the model list.
pub(super) fn grouped_filter(providers: &[String]) -> ComboboxFilter {
    let mut names: Vec<&str> = Vec::new();
    let mut group_of = Vec::with_capacity(providers.len());
    for provider in providers {
        let group = names
            .iter()
            .position(|name| *name == provider.as_str())
            .unwrap_or_else(|| {
                names.push(provider.as_str());
                names.len() - 1
            });
        group_of.push(group);
    }
    let group_count = names.len();
    let group_of = Rc::new(group_of);
    ComboboxFilter::custom(move |options, query| {
        let matches = filter_combobox_options(options, query);
        let mut grouped = Vec::with_capacity(matches.len());
        for group in 0..group_count {
            grouped.extend(
                matches
                    .iter()
                    .copied()
                    .filter(|&index| group_of.get(index) == Some(&group)),
            );
        }
        grouped
    })
}

fn choose_choice(ui: &mut Ui, slot: ModelSlot, model: RemoteModel) {
    select_model_choice(ui, slot, model.provider_key.clone(), model);
    ui.open = None;
    super::close_model_combo(ui);
}

struct ModelChoice {
    model: RemoteModel,
    /// Disambiguated name without the `(recommended)` suffix, shown on the trigger.
    name: String,
    /// Dropdown option label, including `(recommended)` for the default model.
    label: String,
    provider: String,
}

/// Every model in every provider, labeled and ordered for the single Model
/// picker: the catalog's recommended default first, then OpenCode's managed
/// provider, then other providers, sorted by provider display, model label,
/// and model ID.
fn model_choices(all: &[RemoteModel]) -> Vec<ModelChoice> {
    let keys = providers(all);
    let provider_names = provider_labels(all, &keys);
    let recommended = default_model(all);
    let choose = tr("Choose a model");
    let mut choices = Vec::new();
    for (provider_key, provider) in keys.into_iter().zip(provider_names) {
        let models = models_for(all, &provider_key);
        let items: Vec<(String, String)> = models
            .iter()
            .map(|model| {
                (
                    model.model_id.clone(),
                    model_display(all, &provider_key, &model.model_id),
                )
            })
            .collect();
        let labels = disambiguate_labels(&items, &[choose]);
        for (model, name) in models.into_iter().zip(labels) {
            let label = if recommended
                .is_some_and(|winner| winner.matches(&model.provider_key, &model.model_id))
            {
                tr_fill("{} (recommended)", &name)
            } else {
                name.clone()
            };
            choices.push(ModelChoice {
                model,
                name,
                label,
                provider: provider.clone(),
            });
        }
    }
    choices.sort_by(|left, right| {
        let left_default = recommended
            .is_some_and(|winner| winner.matches(&left.model.provider_key, &left.model.model_id));
        let right_default = recommended
            .is_some_and(|winner| winner.matches(&right.model.provider_key, &right.model.model_id));
        right_default
            .cmp(&left_default)
            .then_with(|| {
                let left_opencode = left.model.provider_key == DEFAULT_PROVIDER;
                let right_opencode = right.model.provider_key == DEFAULT_PROVIDER;
                right_opencode.cmp(&left_opencode)
            })
            .then_with(|| left.provider.cmp(&right.provider))
            .then_with(|| left.label.cmp(&right.label))
            .then_with(|| left.model.model_id.cmp(&right.model.model_id))
    });
    choices
}

/// The loaded catalog's model and variant rows. Empty when the catalog has no
/// models.
fn slot_models(ui: &Ui, slot: ModelSlot) -> &[RemoteModel] {
    match slot {
        ModelSlot::Console => &ui.picker.remote.console.models,
        ModelSlot::Opencode => match &ui.picker.remote.opencode.catalog {
            Catalog::Ready(models) => models,
            _ => &[],
        },
        ModelSlot::OpencodeRemote => match &ui.picker.remote.opencode_remote.catalog {
            RemoteCatalog::Ready { models, .. } => models,
            _ => &[],
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn controls(
    ui: &Ui,
    p: Paint,
    slot: ModelSlot,
    max_trigger: f32,
    max_menu: f32,
    layer: &mut Vec<El>,
) -> Vec<El> {
    let all = slot_models(ui, slot).to_vec();
    let all = all.as_slice();
    let choices = model_choices(all);
    if choices.is_empty() {
        return Vec::new();
    }
    let (model_menu, variant_menu) = match slot {
        ModelSlot::Console => ("console-model", "console-variant"),
        ModelSlot::Opencode => ("opencode-model", "opencode-variant"),
        ModelSlot::OpencodeRemote => ("opencode-remote-model", "opencode-remote-variant"),
    };
    let selected = slot.get(&ui.settings.remote_transcription);
    let chosen_index = choices.iter().position(|choice| {
        choice
            .model
            .matches(selected.provider_key, selected.model_id)
    });
    let chosen = chosen_index.map(|index| &choices[index]);
    let (label, provider, placeholder) = match chosen {
        Some(choice) => (choice.name.clone(), choice.provider.clone(), false),
        None if !selected.model_id.trim().is_empty() => {
            let provider = if selected.provider_key.trim().is_empty() {
                String::new()
            } else {
                provider_display(all, selected.provider_key)
            };
            (selected.model_id.to_owned(), provider, false)
        }
        None => (tr("Choose a model").to_owned(), String::new(), true),
    };
    let accessible_value = if placeholder {
        tr("Choose a model").to_owned()
    } else if provider.is_empty() {
        label.clone()
    } else {
        format!("{}, {}", label, provider)
    };
    let open = ui.picker.remote.model_combo.is_open();
    let mut trigger = row()
        .key(format!("{model_menu}-value"))
        .role("combobox")
        .label(tr("Model"))
        .a11y_value(accessible_value)
        .expanded(open)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(24.0)
        .pl(8.0)
        .pr(4.0)
        .py(4.0)
        .gap(4.0)
        .mr(-8.0)
        .radius(p.k.radius.sm)
        .center_y()
        .max_w(max_trigger)
        .min_w(0.0)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .focus_ring(2.0, 2.0, p.k.c.border_focus);
    let mut value = row()
        .key("value-group")
        .gap(6.0)
        .center_y()
        .shrink()
        .min_w(0.0);
    if !provider.is_empty() {
        value = value.child(
            text(provider.clone())
                .key("provider")
                .font(p.k.ty.small)
                .color(p.muted())
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        );
    }
    value = value.child(
        text(label.clone())
            .key("value")
            .font(p.label())
            .color(if placeholder { p.muted() } else { p.text() })
            .shrink()
            .min_w(0.0)
            .truncate()
            .a11y_hidden(),
    );
    trigger = trigger.child(value).child(
        rune::icon(p.k.glyph.chevron_down, 16.0)
            .key("chevron")
            .color(p.k.c.icon_muted)
            .a11y_hidden(),
    );
    let current = chosen_index.map(|index| index.to_string());
    let toggle_current = current.clone();
    trigger = trigger.on_press(move |ui: &mut Ui, tx: &mut Tx| {
        toggle_combobox(
            &mut ui.picker.remote.model_combo,
            toggle_current.as_deref(),
            model_menu,
            tx,
        );
    });
    let options: Rc<[ComboboxOption]> = choices
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            let mut option = ComboboxOption::new(index.to_string(), choice.label.clone());
            option.detail = choice.provider.clone();
            option
        })
        .collect::<Vec<_>>()
        .into();
    let providers: Vec<String> = choices
        .iter()
        .map(|choice| choice.provider.clone())
        .collect();
    let filter = grouped_filter(&providers);
    let choice_models: Vec<RemoteModel> =
        choices.iter().map(|choice| choice.model.clone()).collect();
    let width = max_menu.min(480.0);
    let max_height = 360.0;
    let row_m = popup_row_metrics(p.k);
    let row_h = row_m.height;
    let row_r = row_m.radius;
    let page = rune_kit::list_nav::page_size(max_height, row_h);
    let combo = if open {
        let (visible, active, field) = {
            let state = &ui.picker.remote.model_combo;
            let visible = filter.apply(&options[..], &state.search().text);
            let active = state.active_index(&options[..], &visible);
            let active_id = active.map(|index| combobox_option_key(model_menu, &options[index].id));
            let options_for_change = options.clone();
            let filter_for_change = filter.clone();
            let options_for_key = options.clone();
            let filter_for_key = filter.clone();
            let models_for_key = choice_models.clone();
            let field = TextInput::new(state.search())
                .plain()
                .leading_icon(p.k.glyph.search)
                .height(p.k.text_size(36.0))
                .width(None)
                .placeholder(tr("Search available models"))
                .label(combobox_search_label(tr("Model"), None))
                .auto_complete(rune::AutoComplete::List)
                .active_descendant(active_id)
                .on_edit(|ui: &mut Ui| ui.picker.remote.model_combo.search_mut())
                .on_change(move |ui: &mut Ui, tx: &mut Tx| {
                    on_combobox_search_change(
                        &mut ui.picker.remote.model_combo,
                        &options_for_change[..],
                        &filter_for_change,
                        model_menu,
                        tx,
                    );
                })
                .on_key(move |ui: &mut Ui, ev: &rune::KeyEvent, tx: &mut Tx| {
                    match handle_combobox_search_key_with(
                        &mut ui.picker.remote.model_combo,
                        &options_for_key[..],
                        &filter_for_key,
                        model_menu,
                        page,
                        ev,
                        tx,
                        ComboboxSearchKeyConfig {
                            close_on_choose: true,
                            backspace_remove: None,
                        },
                    ) {
                        ComboboxSearchKeyOutcome::Ignored => false,
                        ComboboxSearchKeyOutcome::Handled => true,
                        ComboboxSearchKeyOutcome::Choose(id) => {
                            if let Some(model) = id
                                .parse::<usize>()
                                .ok()
                                .and_then(|index| models_for_key.get(index).cloned())
                            {
                                choose_choice(ui, slot, model);
                            }
                            true
                        }
                        ComboboxSearchKeyOutcome::RemoveLast(_) => true,
                    }
                })
                .build(p.k)
                .key("search");
            (visible, active, field)
        };
        let line_px = p.k.ty.small_medium.line_px();
        let empty = visible.is_empty();
        let mut grouped_rows = Vec::new();
        let mut content_height = 0.0;
        let mut group_index = 0usize;
        let mut visible_pos = 0usize;
        let total = visible.len();
        let mut cursor = 0usize;
        while cursor < visible.len() {
            let provider = choices[visible[cursor]].provider.clone();
            let mut indices = Vec::new();
            while cursor < visible.len() && choices[visible[cursor]].provider == provider {
                indices.push(visible[cursor]);
                cursor += 1;
            }
            let (pt, pb) = if group_index == 0 {
                (4.0, 4.0)
            } else {
                (12.0, 4.0)
            };
            content_height += pt + line_px + pb;
            grouped_rows.push(
                row()
                    .key(format!("group-{group_index}"))
                    .w_full()
                    .px(8.0)
                    .pt(pt)
                    .pb(pb)
                    .focusable(false)
                    .a11y_hidden()
                    .child(
                        text(provider)
                            .font(p.k.ty.small_medium)
                            .color(p.muted())
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    ),
            );
            for orig_index in indices {
                let choice = &choices[orig_index];
                let is_active = active == Some(orig_index);
                let chosen = chosen_index == Some(orig_index);
                let mut item = row()
                    .w_full()
                    .h(row_h)
                    .px(8.0)
                    .gap(8.0)
                    .center_y()
                    .radius(row_r)
                    .cursor(Cursor::Pointer)
                    .transition(Transition::opacity())
                    .fill(if is_active {
                        p.k.c.hover
                    } else {
                        Color::TRANSPARENT
                    });
                if !is_active {
                    item = p.k.apply_hover_motion(item.hover(p.k.c.hover));
                }
                let hover_id = options[orig_index].id.clone();
                item = item
                    .on_hover(move |ui: &mut Ui| {
                        let already =
                            ui.picker.remote.model_combo.active() == Some(hover_id.as_str());
                        if !already {
                            ui.picker.remote.model_combo.step(ComboboxEvent::Highlight {
                                id: hover_id.clone(),
                                reveal: false,
                            });
                        }
                    })
                    .child(
                        text(choice.label.clone())
                            .key("label")
                            .font(p.k.ty.ui_compact)
                            .color(p.k.c.text_base)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .truncate()
                            .a11y_hidden(),
                    );
                if let Some(price) = choice.model.cost.as_ref().and_then(option_price) {
                    item = item.child(
                        text(price)
                            .key("pricing")
                            .font(p.tabular(p.k.ty.small))
                            .color(p.muted())
                            .align(Align::End)
                            .a11y_hidden(),
                    );
                }
                let check_size = p.k.text_size(14.0);
                item = item.child(
                    rune::icon(p.k.glyph.check_small, check_size)
                        .key("check")
                        .w(check_size)
                        .color(p.k.c.icon_base)
                        .opacity(if chosen { 1.0 } else { 0.0 })
                        .a11y_hidden(),
                );
                let model = choice.model.clone();
                item = item.on_press(move |ui: &mut Ui, _: &mut Tx| {
                    choose_choice(ui, slot, model.clone());
                });
                let option = &options[orig_index];
                let mut accessible =
                    headless::ListboxItem::new(option.id.clone(), option.label.clone())
                        .selected(chosen)
                        .visual(item);
                if !option.detail.is_empty() {
                    accessible = accessible.description(option.detail.clone());
                }
                let item = accessible
                    .build_virtual_option(visible_pos, total, is_active)
                    .key(format!("{model_menu}-option-{}", option.id));
                grouped_rows.push(item);
                content_height += row_h;
                visible_pos += 1;
            }
            group_index += 1;
        }
        let rows = rune_kit::popover::fit_scroll(col().key("rows").w_full().children(grouped_rows))
            .max_h(content_height.min(max_height))
            .min_h(if empty { 0.0 } else { row_h })
            .clip_soft(0.0);
        let viewport = headless::Listbox::new("viewport")
            .container(rows)
            .focus_group(false)
            .emit_orientation(false)
            .label(tr("Model"))
            .build();
        let list = col()
            .key("list")
            .preserve_focus_on_press(true)
            .w_full()
            .shrink()
            .min_h(0.0)
            .child(
                rune_kit::scroll_bar(
                    p.k,
                    &format!("{model_menu}-scroll-area"),
                    "viewport",
                    viewport,
                )
                .w_full()
                .shrink()
                .min_h(0.0),
            )
            .child(
                el().key("empty")
                    .h(if empty { row_h } else { 0.0 })
                    .px(8.0)
                    .center()
                    .clip_soft(0.0)
                    .opacity(if empty { 1.0 } else { 0.0 })
                    .child(
                        text(tr("No models match"))
                            .font(p.k.ty.ui_compact)
                            .color(p.k.c.text_weak),
                    ),
            );
        let results = col()
            .key("results")
            .w_full()
            .padding(4.0)
            .shrink()
            .min_h(0.0)
            .child(list);
        let body = col()
            .w_full()
            .shrink()
            .min_h(0.0)
            .child(row().key("header").w_full().px(4.0).child(field))
            .child(
                el().key("divider")
                    .w_full()
                    .h(1.0)
                    .fill(p.k.c.border_weak)
                    .a11y_hidden(),
            )
            .child(results);
        Popover::new(model_menu)
            .label(tr("Model"))
            .placement(Placement::BottomEnd)
            .padding(0.0)
            .width(width)
            .open(true)
            .trigger(trigger)
            .on_close(|ui: &mut Ui| ui.picker.remote.model_combo.close())
            .child(body)
            .build(p.k, layer)
    } else {
        anchor_trigger(trigger_key(model_menu), Some(trigger.expanded(false)))
    };
    let pricing = chosen
        .and_then(|choice| choice.model.cost.as_ref())
        .and_then(cost_subtitle);
    let pricing = pricing
        .into_iter()
        .map(|price| {
            text(price)
                .key("pricing")
                .font(p.tabular(controls::DESCRIPTION))
                .color(p.muted())
                .shrink()
                .min_w(0.0)
                .wrap()
        })
        .collect();
    let mut rows = vec![remote_row_extra(
        p,
        &format!("{model_menu}-row"),
        tr("Model"),
        pricing,
        combo,
    )];

    if let Some(choice) = chosen
        && choice.model.api != RemoteModelApi::Transcription
        && !(choice.model.variants.is_empty() && selected.variant.trim().is_empty())
    {
        let (variants, variant_index) = variant_choices(&choice.model, selected.variant);
        let variant_labels: Vec<String> = variants.iter().map(|(_, label)| label.clone()).collect();
        let variant_width = select_width(p, &variant_labels, 160.0, max_menu);
        let picked = variants.clone();
        let variant_select = quiet_select_sized(
            ui,
            p,
            Menu::Pick(variant_menu),
            variant_menu.into(),
            tr("Variant"),
            variant_labels,
            variant_index,
            move |ui, index| {
                let variant = picked
                    .get(index)
                    .map(|(raw, _)| raw.clone())
                    .unwrap_or_default();
                ui.update(|settings| {
                    slot.set_variant(&mut settings.remote_transcription, variant);
                });
            },
            layer,
            variant_width,
            None,
        )
        .max_w(max_trigger)
        .shrink()
        .min_w(0.0);
        rows.push(remote_row(
            p,
            &format!("{variant_menu}-row"),
            tr("Variant"),
            None,
            variant_select,
        ));
    }
    rows
}

/// The muted "no compatible models" row a backend's loaded empty catalog
/// shows.
pub(super) fn empty_row(p: Paint, key: &str, message: &str) -> El {
    rune::row()
        .key(key.to_owned())
        .px(controls::METRICS.row_px)
        .py(12.0)
        .min_w(0.0)
        .child(
            rune::text(message.to_owned())
                .key("no-models")
                .font(controls::DESCRIPTION)
                .color(p.muted())
                .wrap(),
        )
}

#[cfg(test)]
mod tests {
    use super::super::selection::model_display_by_id;
    use super::*;

    fn plain_model(provider: &str, id: &str) -> RemoteModel {
        RemoteModel {
            provider_key: provider.into(),
            provider_name: provider.into(),
            model_id: id.into(),
            name: id.into(),
            api: RemoteModelApi::Chat,
            image_input: false,
            variants: Vec::new(),
            cost: None,
        }
    }

    #[test]
    fn model_choices_order_and_label_models_with_recommended_first() {
        let all = vec![
            plain_model("anthropic", "sonnet"),
            plain_model("opencode", "audio-general"),
            plain_model("opencode", "gemini-helium"),
        ];
        let choices = model_choices(&all);
        assert_eq!(
            choices
                .iter()
                .map(|choice| (
                    choice.model.model_id.as_str(),
                    choice.label.as_str(),
                    choice.provider.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("gemini-helium", "gemini-helium (recommended)", "OpenCode"),
                ("audio-general", "audio-general", "OpenCode"),
                ("sonnet", "sonnet", "Anthropic"),
            ]
        );

        struct RestoreEnglish;
        impl Drop for RestoreEnglish {
            fn drop(&mut self) {
                crate::desktop::i18n::apply(Some("en"));
            }
        }
        let _restore = RestoreEnglish;
        crate::desktop::i18n::apply(Some("zh"));
        let choices = model_choices(&all);
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<Vec<_>>(),
            ["gemini-helium（推荐）", "audio-general", "sonnet"],
            "Chinese localized recommended suffix"
        );
        assert_eq!(
            choices
                .iter()
                .filter(|choice| choice.label.contains("推荐"))
                .count(),
            1,
            "only the default model is recommended"
        );
        let display = model_display_by_id(&all, Some("opencode"), "gemini-helium");
        assert_eq!(
            display, "gemini-helium",
            "summary and history labels stay untouched"
        );
        assert!(!display.contains("推荐"));
    }
}
