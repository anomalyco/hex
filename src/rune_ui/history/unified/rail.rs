//! Single-line underline filter rail rendered directly beneath Search in
//! unified macOS History when at least one capture mode is enabled.

use rune::El;

use super::{Counts, Filter, Paint, Ui, active_filter, filter, kind_visible};
use crate::rune_ui::controls::rail::{RAIL_GAP, RailItem, RailSpec, underline_rail};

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
    let items: Vec<RailItem<'_>> = tabs
        .iter()
        .map(|&kind| {
            let label = kind.label();
            let count = counts.get(kind);
            RailItem {
                key: kind.key(),
                label,
                count: Some(count),
                selected: current == kind,
                a11y_label: format!("{label} ({count})"),
            }
        })
        .collect();
    let spec = RailSpec {
        outer_key: "history-filter-rail",
        scroll_key: "history-tabs-scroll",
        list_key: "history-tabs",
        a11y_label: list_label,
        gap: RAIL_GAP,
        items: &items,
    };
    Some(underline_rail(p, spec, move |ui, index, _| {
        if let Some(&kind) = tabs.get(index)
            && ui.history.unified.filter != kind
        {
            filter(ui, kind);
        }
    }))
}
