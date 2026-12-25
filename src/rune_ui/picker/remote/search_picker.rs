//! Generalized searchable popover picker shared by the Model picker and
//! Custom provider/model rows, with provider/group sections, compact
//! right-aligned trailing text, and an optional free-text option.

use std::rc::Rc;

use rune::{Align, Color, Cursor, El, Transition, Tx, col, el, row, text};
use rune_kit::headless::{
    ComboboxEvent, ComboboxFilter, ComboboxOption, ComboboxSearchKeyConfig,
    ComboboxSearchKeyOutcome, anchor_trigger, combobox_option_key, combobox_search_label,
    filter_combobox_options, handle_combobox_search_key_with, on_combobox_search_change,
    toggle_combobox, trigger_key,
};
use rune_kit::{ComboboxState, Placement, Popover, PopupRowMetrics, TextInput};

use super::super::super::Ui;
use super::super::super::controls::Paint;
use crate::desktop::i18n::tr_named;

const MAX_LIST_HEIGHT: f32 = 360.0;

pub(super) struct PickerItem {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) detail: String,
    pub(super) group: String,
    pub(super) trailing: Option<String>,
    pub(super) selected: bool,
}

#[derive(Clone)]
pub(super) enum PickerChoice {
    Item(String),
    FreeText(String),
}

pub(super) struct PickerSpec {
    pub(super) key_prefix: &'static str,
    pub(super) label: String,
    pub(super) trigger_text: String,
    pub(super) trigger_muted: bool,
    pub(super) trigger_detail: Option<String>,
    pub(super) search_placeholder: String,
    pub(super) empty_copy: String,
    pub(super) show_group_headers: bool,
    pub(super) max_trigger: f32,
    pub(super) max_menu: f32,
    pub(super) allow_free_text: bool,
}

type Access = fn(&mut Ui) -> &mut ComboboxState;
type ChooseFn = dyn Fn(&mut Ui, PickerChoice, &mut Tx);

fn popup_row_metrics(k: &rune_kit::Kit) -> PopupRowMetrics {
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
fn grouped_filter(providers: &[String]) -> ComboboxFilter {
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

pub(super) fn picker(
    spec: PickerSpec,
    state: &ComboboxState,
    items: Vec<PickerItem>,
    access: Access,
    on_choose: impl Fn(&mut Ui, PickerChoice, &mut Tx) + 'static,
    p: Paint,
    layer: &mut Vec<El>,
) -> El {
    let PickerSpec {
        key_prefix,
        label,
        trigger_text,
        trigger_muted,
        trigger_detail,
        search_placeholder,
        empty_copy,
        show_group_headers,
        max_trigger,
        max_menu,
        allow_free_text,
    } = spec;
    let on_choose: Rc<ChooseFn> = Rc::new(on_choose);
    let open = state.is_open();
    let selected_opt_id: Option<String> = items
        .iter()
        .position(|item| item.selected)
        .map(|index| index.to_string());

    let mut options = Vec::with_capacity(items.len() + 1);
    let mut actions = Vec::with_capacity(items.len() + 1);
    let mut groups = Vec::with_capacity(items.len() + 1);
    let mut meta = Vec::with_capacity(items.len() + 1);
    for (index, item) in items.iter().enumerate() {
        let mut option = ComboboxOption::new(index.to_string(), item.label.clone());
        option.detail = item.detail.clone();
        options.push(option);
        actions.push(PickerChoice::Item(item.id.clone()));
        groups.push(item.group.clone());
        meta.push((item.trailing.clone(), item.selected));
    }

    let query = state.search().text.trim().to_owned();
    let free_index =
        if allow_free_text && !query.is_empty() && !items.iter().any(|item| item.id == query) {
            let mut option = ComboboxOption::new(
                "free",
                tr_named("Use \"{model}\"", &[("model", query.as_str())]),
            );
            option.detail = query.clone();
            options.push(option);
            actions.push(PickerChoice::FreeText(query));
            groups.push(String::new());
            meta.push((None, false));
            Some(options.len() - 1)
        } else {
            None
        };

    let base_filter = grouped_filter(&groups);
    let filter = ComboboxFilter::custom(move |opts, query| {
        let mut out = base_filter.apply(opts, query);
        if let Some(free) = free_index {
            out.retain(|&index| index != free);
            out.insert(0, free);
        }
        out
    });
    let options: Rc<[ComboboxOption]> = options.into();
    let actions: Rc<[PickerChoice]> = actions.into();
    let groups = Rc::new(groups);
    let meta = Rc::new(meta);

    let detail = trigger_detail.filter(|detail| !detail.is_empty());
    let accessible_value = match &detail {
        Some(detail) => format!("{trigger_text}, {detail}"),
        None => trigger_text.clone(),
    };
    let mut trigger = row()
        .key(format!("{key_prefix}-value"))
        .role("combobox")
        .label(label.clone())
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
        .focus_ring(2.0, 2.0, p.k.c.border_focus)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            ui.open = None;
            toggle_combobox(access(ui), selected_opt_id.as_deref(), key_prefix, tx);
        });
    let value_text = text(trigger_text)
        .key("value")
        .font(p.label())
        .color(if trigger_muted { p.muted() } else { p.text() })
        .shrink()
        .min_w(0.0)
        .truncate()
        .a11y_hidden();
    let value = match detail {
        Some(detail) => row()
            .key("value-group")
            .gap(6.0)
            .center_y()
            .shrink()
            .min_w(0.0)
            .child(
                text(detail)
                    .key("provider")
                    .font(p.k.ty.small)
                    .color(p.muted())
                    .shrink()
                    .min_w(0.0)
                    .truncate()
                    .a11y_hidden(),
            )
            .child(value_text),
        None => value_text,
    };
    trigger = trigger.child(value).child(
        rune::icon(p.k.glyph.chevron_down, 16.0)
            .key("chevron")
            .color(p.k.c.icon_muted)
            .a11y_hidden(),
    );

    if !open {
        return anchor_trigger(trigger_key(key_prefix), Some(trigger.expanded(false)));
    }

    let visible = filter.apply(&options[..], &state.search().text);
    let active = state.active_index(&options[..], &visible);
    let active_descendant = active.map(|index| combobox_option_key(key_prefix, &options[index].id));
    let row_m = popup_row_metrics(p.k);
    let row_h = row_m.height;
    let row_r = row_m.radius;
    let line_px = p.k.ty.small_medium.line_px();
    let page = rune_kit::list_nav::page_size(MAX_LIST_HEIGHT, row_h);

    let options_change = options.clone();
    let filter_change = filter.clone();
    let options_key = options.clone();
    let filter_key = filter.clone();
    let actions_key = actions.clone();
    let choose_key = on_choose.clone();
    let field = TextInput::new(state.search())
        .plain()
        .leading_icon(p.k.glyph.search)
        .height(p.k.text_size(36.0))
        .width(None)
        .placeholder(search_placeholder)
        .label(combobox_search_label(&label, None))
        .auto_complete(rune::AutoComplete::List)
        .active_descendant(active_descendant)
        .on_edit(move |ui: &mut Ui| access(ui).search_mut())
        .on_change(move |ui: &mut Ui, tx: &mut Tx| {
            on_combobox_search_change(
                access(ui),
                &options_change[..],
                &filter_change,
                key_prefix,
                tx,
            );
        })
        .on_key(move |ui: &mut Ui, ev: &rune::KeyEvent, tx: &mut Tx| {
            match handle_combobox_search_key_with(
                access(ui),
                &options_key[..],
                &filter_key,
                key_prefix,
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
                    if let Some(pos) = options_key.iter().position(|o| o.id == id) {
                        let choice = actions_key[pos].clone();
                        let st = access(ui);
                        st.close();
                        st.search_mut().clear();
                        choose_key(ui, choice, tx);
                    }
                    true
                }
                ComboboxSearchKeyOutcome::RemoveLast(_) => true,
            }
        })
        .build(p.k)
        .key("search");

    let mut grouped_rows = Vec::new();
    let mut content_height = 0.0;
    let mut last_group: Option<String> = None;
    let mut drawn_headers = 0usize;
    let total = visible.len();
    let check_size = p.k.text_size(14.0);
    for (visible_pos, &orig) in visible.iter().enumerate() {
        let group = &groups[orig];
        if show_group_headers && !group.is_empty() && last_group.as_deref() != Some(group.as_str())
        {
            let pt = if drawn_headers == 0 { 4.0 } else { 12.0 };
            grouped_rows.push(
                row()
                    .key(format!("group-{drawn_headers}"))
                    .w_full()
                    .px(8.0)
                    .pt(pt)
                    .pb(4.0)
                    .focusable(false)
                    .a11y_hidden()
                    .child(
                        text(group.clone())
                            .font(p.k.ty.small_medium)
                            .color(p.muted())
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    ),
            );
            content_height += pt + line_px + 4.0;
            drawn_headers += 1;
        }
        last_group = Some(group.clone());

        let opt = &options[orig];
        let is_active = active == Some(orig);
        let (trailing, is_selected) = meta[orig].clone();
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
        let hover_id = opt.id.clone();
        item = item.on_hover(move |ui: &mut Ui| {
            let st = access(ui);
            if st.active() != Some(hover_id.as_str()) {
                st.step(ComboboxEvent::Highlight {
                    id: hover_id.clone(),
                    reveal: false,
                });
            }
        });
        item = item.child(
            text(opt.label.clone())
                .key("label")
                .font(p.k.ty.ui_compact)
                .color(p.k.c.text_base)
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .truncate()
                .a11y_hidden(),
        );
        if let Some(trailing) = trailing {
            item = item.child(
                text(trailing)
                    .key("pricing")
                    .font(p.tabular(p.k.ty.small))
                    .color(p.muted())
                    .align(Align::End)
                    .a11y_hidden(),
            );
        }
        item = item.child(
            rune::icon(p.k.glyph.check_small, check_size)
                .key("check")
                .w(check_size)
                .color(p.k.c.icon_base)
                .opacity(if is_selected { 1.0 } else { 0.0 })
                .a11y_hidden(),
        );
        let choice = actions[orig].clone();
        let choose_row = on_choose.clone();
        item = item.on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let st = access(ui);
            st.close();
            st.search_mut().clear();
            choose_row(ui, choice.clone(), tx);
        });
        let mut accessible =
            rune_kit::headless::ListboxItem::new(opt.id.clone(), opt.label.clone())
                .selected(is_selected)
                .visual(item);
        if !opt.detail.is_empty() {
            accessible = accessible.description(opt.detail.clone());
        }
        let accessible = accessible.build_virtual_option(visible_pos, total, is_active);
        grouped_rows.push(accessible.key(combobox_option_key(key_prefix, &opt.id)));
        content_height += row_h;
    }

    let is_empty = visible.is_empty();
    let rows = rune_kit::popover::fit_scroll(col().key("rows").w_full().children(grouped_rows))
        .max_h(content_height.min(MAX_LIST_HEIGHT))
        .min_h(if is_empty { 0.0 } else { row_h })
        .clip_soft(0.0);
    let viewport = rune_kit::headless::Listbox::new("viewport")
        .container(rows)
        .focus_group(false)
        .emit_orientation(false)
        .label(label.clone())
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
                &format!("{key_prefix}-scroll-area"),
                "viewport",
                viewport,
            )
            .w_full()
            .shrink()
            .min_h(0.0),
        )
        .child(
            el().key("empty")
                .h(if is_empty { row_h } else { 0.0 })
                .px(8.0)
                .center()
                .clip_soft(0.0)
                .opacity(if is_empty { 1.0 } else { 0.0 })
                .child(
                    text(empty_copy)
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

    Popover::new(key_prefix)
        .label(label)
        .placement(Placement::BottomEnd)
        .padding(0.0)
        .width(max_menu.min(480.0))
        .open(true)
        .trigger(trigger)
        .on_close(move |ui: &mut Ui| access(ui).close())
        .child(body)
        .build(p.k, layer)
}
