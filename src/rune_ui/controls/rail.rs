//! Single-line underline tab rail with a hairline bottom rule, active accent
//! indicator, and horizontal edge-faded scrolling.

// Until PR 4 adopts the shared rail in cross-platform panes, only macOS
// unified History (`cfg(all(target_os = "macos", hex_capture))`) calls it.
#![cfg_attr(not(all(target_os = "macos", hex_capture)), allow(dead_code))]

use rune::{Cursor, El, Orientation, Tx, col, el, row, text};

use super::Paint;
use crate::rune_ui::Ui;

/// Height of the underline rail (aligned to the 4 pt scale).
pub(in crate::rune_ui) const RAIL_H: f32 = 28.0;
/// Default gap between tabs (matching History's filter rail).
pub(in crate::rune_ui) const RAIL_GAP: f32 = 10.0;
const TAB_COUNT_GAP: f32 = 4.0;
const TAB_INDICATOR_H: f32 = 2.0;
const RAIL_FADE: f32 = 16.0;

/// One selectable tab inside [`underline_rail`].
pub(in crate::rune_ui) struct RailItem<'a> {
    pub(in crate::rune_ui) key: &'static str,
    pub(in crate::rune_ui) label: &'a str,
    pub(in crate::rune_ui) count: Option<usize>,
    pub(in crate::rune_ui) selected: bool,
    pub(in crate::rune_ui) a11y_label: String,
}

/// Keys, accessibility label, spacing, and tabs for [`underline_rail`].
pub(in crate::rune_ui) struct RailSpec<'a> {
    pub(in crate::rune_ui) outer_key: &'a str,
    pub(in crate::rune_ui) scroll_key: &'static str,
    pub(in crate::rune_ui) list_key: &'a str,
    pub(in crate::rune_ui) a11y_label: &'a str,
    pub(in crate::rune_ui) gap: f32,
    pub(in crate::rune_ui) items: &'a [RailItem<'a>],
}

/// Renders a horizontally scrollable underline tab rail with a bottom hairline
/// rule behind the strip and content-aware edge fade.
pub(in crate::rune_ui) fn underline_rail(
    p: Paint,
    spec: RailSpec<'_>,
    on_pick: impl Fn(&mut Ui, usize, &mut Tx) + Clone + 'static,
) -> El {
    let total = spec.items.len();
    let scroll_key = spec.scroll_key;
    let strip = row()
        .key(spec.list_key)
        .role("tablist")
        .orientation(Orientation::Horizontal)
        .label(spec.a11y_label)
        .focus_group()
        .h(RAIL_H)
        .gap(spec.gap)
        .items_stretch()
        .children(spec.items.iter().enumerate().map(move |(index, item)| {
            rail_tab(p, scroll_key, item, index, total, on_pick.clone())
        }));
    let scroll = row()
        .key(scroll_key)
        .w_full()
        .h(RAIL_H)
        .min_w(0.0)
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(RAIL_FADE)
        .scroll_margin(RAIL_FADE)
        .child(strip);
    col()
        .key(spec.outer_key)
        .w_full()
        .h(RAIL_H)
        .min_w(0.0)
        .child(
            el().key("rule")
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(p.hair)
                .fill(p.k.c.border_weak)
                .a11y_hidden(),
        )
        .child(scroll)
}

fn rail_tab(
    p: Paint,
    scroll_key: &'static str,
    item: &RailItem<'_>,
    index: usize,
    total: usize,
    on_pick: impl Fn(&mut Ui, usize, &mut Tx) + 'static,
) -> El {
    let key = item.key;
    let active = item.selected;
    let mut name_el = text(item.label)
        .key("label")
        .font(p.k.ty.text_xsmall_medium)
        .color(if active { p.text() } else { p.muted() })
        .a11y_hidden();
    if !active {
        name_el = name_el.group_color(p.text());
    }
    let count_el = item.count.map(|count| {
        let mut badge = text(count.to_string())
            .key("count")
            .font(p.tabular(p.meta()))
            .color(if active { p.muted() } else { p.faint() })
            .a11y_hidden();
        if !active {
            badge = badge.group_color(p.muted());
        }
        badge
    });
    row()
        .key(key)
        .min_h(RAIL_H)
        .gap(TAB_COUNT_GAP)
        .center_y()
        .pb(TAB_INDICATOR_H)
        .radius(p.k.radius.xs)
        .cursor(Cursor::Pointer)
        .hover_group()
        .focusable(true)
        .focus_selected(active)
        .focus_ring(2.0, -2.0, p.k.c.border_focus)
        .press_on_down()
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            on_pick(ui, index, tx);
            tx.scroll_into_view_in(scroll_key, key);
        })
        .role("tab")
        .label(item.a11y_label.as_str())
        .checked(active)
        .position_in_set(index + 1, total)
        .child(name_el)
        .children(count_el)
        .children(active.then(|| {
            el().key("indicator")
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(TAB_INDICATOR_H)
                .radius(1.0)
                .fill(p.k.c.text_accent)
                .a11y_hidden()
                .on_mount(move |_: &mut Ui, tx: &mut Tx| {
                    tx.scroll_into_view_in(scroll_key, key);
                    tx.live_only();
                })
        }))
}
