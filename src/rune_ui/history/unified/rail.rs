//! Single-line underline filter rail rendered directly beneath Search in
//! unified macOS History when at least one capture mode is enabled.

use rune::{Cursor, El, Orientation, Tx, col, el, row, text};

use super::{Counts, Filter, Paint, Ui, active_filter, filter, kind_visible, ld};

/// Underline filter rail metrics beneath Search (aligned to the 4 pt scale).
const RAIL_H: f32 = ld::BAR_H;
const RAIL_GAP: f32 = 10.0;
const TAB_COUNT_GAP: f32 = 4.0;
const TAB_INDICATOR_H: f32 = 2.0;
const RAIL_FADE: f32 = 16.0;
const SCROLL_KEY: &str = "history-tabs-scroll";

/// Scrolls horizontally with a hidden resting scrollbar and content-aware edge
/// fade via `scroll_edge_fade`, returning `None` when no capture mode is on.
pub(super) fn filter_rail(ui: &Ui, p: Paint, counts: Counts, list_label: &str) -> Option<El> {
    let screenshots = kind_visible(ui, Filter::Screenshots);
    let recordings = kind_visible(ui, Filter::Recordings);
    let annotations = kind_visible(ui, Filter::Annotations);
    if !(annotations || recordings) {
        return None;
    }
    let tabs: Vec<Filter> = [
        Some(Filter::All),
        Some(Filter::Dictations),
        screenshots.then_some(Filter::Screenshots),
        recordings.then_some(Filter::Recordings),
        annotations.then_some(Filter::Annotations),
    ]
    .into_iter()
    .flatten()
    .collect();
    let current = active_filter(ui);
    let total = tabs.len();
    let strip = row()
        .key("history-tabs")
        .role("tablist")
        .orientation(Orientation::Horizontal)
        .label(list_label)
        .focus_group()
        .h(RAIL_H)
        .gap(RAIL_GAP)
        .items_stretch()
        .children(tabs.into_iter().enumerate().map(|(index, kind)| {
            filter_tab(p, kind, counts.get(kind), current == kind, index + 1, total)
        }));
    let scroll = row()
        .key(SCROLL_KEY)
        .w_full()
        .h(RAIL_H)
        .min_w(0.0)
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(RAIL_FADE)
        .scroll_margin(RAIL_FADE)
        .child(strip);
    Some(
        col()
            .key("history-filter-rail")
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
            .child(scroll),
    )
}

fn filter_tab(
    p: Paint,
    kind: Filter,
    count: usize,
    active: bool,
    position: usize,
    total: usize,
) -> El {
    let key = kind.key();
    let name = kind.label();
    let mut name_el = text(name)
        .key("label")
        .font(p.k.ty.text_xsmall_medium)
        .color(if active { p.text() } else { p.muted() })
        .a11y_hidden();
    let mut count_el = text(count.to_string())
        .key("count")
        .font(p.tabular(p.meta()))
        .color(if active { p.muted() } else { p.faint() })
        .a11y_hidden();
    if !active {
        name_el = name_el.group_color(p.text());
        count_el = count_el.group_color(p.muted());
    }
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
            if ui.history.unified.filter != kind {
                filter(ui, kind);
            }
            tx.scroll_into_view_in(SCROLL_KEY, key);
        })
        .role("tab")
        .label(format!("{name} ({count})"))
        .checked(active)
        .position_in_set(position, total)
        .child(name_el)
        .child(count_el)
        .children(active.then(|| {
            el().key("indicator")
                .pin(Some(0.0), None, Some(0.0), Some(0.0))
                .h(TAB_INDICATOR_H)
                .radius(1.0)
                .fill(p.k.c.text_accent)
                .a11y_hidden()
                .on_mount(move |_: &mut Ui, tx: &mut Tx| {
                    tx.scroll_into_view_in(SCROLL_KEY, key);
                    tx.live_only();
                })
        }))
}
