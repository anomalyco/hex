//! Each virtual row holds one date or one line of cards, even in a long burst.

use std::rc::Rc;

use rune::{El, GrowthSpec, ScrollSpec, col, el, row, text};
use rune_kit::ScrollBar;

use super::layout::{self, Kind, Plan};
use super::{Panel, RAIL, card};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint};
use crate::rune_ui::list_detail::scroll_style;

const LABEL_W: f32 = 96.;
const LABEL_BAND: f32 = 32.;
const LABEL_TOP: f32 = 2.;
const DOT: f32 = 11.;
const DOT_TOP: f32 = 7.;
const DOT_GAP: f32 = 4.;
const DOT_STROKE: f32 = 1.5;
const AXIS_W: f32 = 1.;
const AXIS_GAP: f32 = 20.;
const COMPACT_GAP: f32 = 12.;

pub(super) fn body(s: &Panel, p: Paint) -> El {
    let width = s.size.0 - 2. * CAPSULE.window_inset;
    let plan = Rc::new(layout::plan(&s.rows, width));
    let keys = plan.clone();
    let heights = plan.clone();
    let version = (s.revision, width.to_bits(), s.size.1.to_bits());
    let now = crate::history::now_ms();
    let list = col()
        .key("history-lines")
        .role("list")
        .label(tr("Capture history"))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_sticky_headers(
            plan.lines
                .iter()
                .enumerate()
                .filter_map(|(i, line)| matches!(line.kind, Kind::Day { .. }).then_some(i)),
        )
        .virtual_rows(
            plan.lines.len(),
            plan.tile_h,
            move |_: &Panel, i| keys.lines[i].key.clone().into(),
            move |s: &Panel, i| line(s, p, &plan, i, now),
        )
        // At 1140 × 760 this adds about 1⅓ card rows per side, keeping
        // even two disjoint four-column windows within 64 thumbnails.
        .virtual_overscan(0.375, 0.125)
        .virtual_rows_version(version)
        .virtual_row_heights(move |_: &Panel, i| heights.lines[i].height)
        .virtual_row_heights_version(version);
    col()
        .key(RAIL)
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(list)
        .scroll_bar_styled(scroll_style(p.k))
        .w_full()
        .grow(1.)
        .min_h(0.)
}

fn line(s: &Panel, p: Paint, plan: &Plan, i: usize, now: u64) -> El {
    let line = &plan.lines[i];
    let strip = row().w_full().h(line.height).px(plan.inset);
    match &line.kind {
        Kind::Day { at, count } => {
            let date = layout::day_label(s.rows[*at].at_ms, now);
            strip
                .role("heading")
                .label(format!("{date} {count}"))
                .fill(p.k.c.bg_base)
                .center_y()
                .gap(METRICS.label_gap)
                // Block clicks on cards scrolling behind the pinned date.
                .hit()
                .focusable(false)
                .on_press(|_: &mut Panel| {})
                .on_secondary_press(|_: &mut Panel, _, _| {})
                .child(text(date).font(p.title()).color(p.text()).a11y_hidden())
                .child(
                    text(count.to_string())
                        .font(p.tabular(p.description()))
                        .color(p.muted())
                        .a11y_hidden(),
                )
        }
        Kind::Cards {
            range,
            first,
            group_start,
            group_len,
            last_group,
            ..
        } => {
            let label =
                first.then(|| time_label(s.rows[*group_start].at_ms, *group_len, plan.compact, p));
            let mut strip = strip.role("none").items_start();
            let mut content = col().grow(1.).items_start();
            if plan.compact {
                content = content.pl(COMPACT_GAP).children(label);
            } else {
                strip = strip.child(col().w(LABEL_W).children(label));
                content = content.pl(AXIS_GAP);
            }
            let incoming =
                i > 0 && matches!(plan.lines[i - 1].kind, Kind::Cards { last: true, .. });
            let cards = row().gap(plan.gap).children(range.clone().map(|at| {
                card::tile(s, p, at, plan.tile_w, plan.tile_h).position_in_set(at + 1, s.rows.len())
            }));
            strip
                .child(axis(p, line.height, *first, incoming, !last_group))
                .child(content.child(cards))
        }
    }
}

fn time_label(at: u64, count: usize, compact: bool, p: Paint) -> El {
    let captures = if count == 1 {
        tr("1 capture").to_owned()
    } else {
        tr_fill("{} captures", &count.to_string())
    };
    let time = text(layout::clock(at, false))
        .font(p.clock())
        .color(p.text());
    let count = text(captures)
        .font(p.tabular(p.k.ty.text_xsmall))
        .color(p.muted())
        .truncate();
    if compact {
        col().h(LABEL_BAND).pt(LABEL_TOP).child(
            row()
                .center_y()
                .gap(METRICS.label_gap)
                .child(time)
                .child(count),
        )
    } else {
        col()
            .w_full()
            .pt(LABEL_TOP)
            .gap(CAPSULE.row_gap)
            .child(time)
            .child(count)
    }
}

fn axis(p: Paint, height: f32, first: bool, incoming: bool, outgoing: bool) -> El {
    let rule = || el().w(AXIS_W).fill(p.k.c.border_muted);
    let mut rail = col().size(DOT, height).items_center().a11y_hidden();
    if first {
        // Keep the previous group's last 3 pt in this row so virtualization
        // never needs to paint outside the preceding row's bounds.
        rail = rail
            .child(if incoming {
                rule().h(DOT_TOP - DOT_GAP)
            } else {
                el().h(DOT_TOP - DOT_GAP)
            })
            .child(el().h(DOT_GAP))
            .child(
                el().size(DOT, DOT)
                    .radius(DOT / 2.)
                    .border(DOT_STROKE, p.muted()),
            )
            .child(el().h(DOT_GAP));
    }
    if outgoing {
        rail = rail.child(rule().grow(1.));
    }
    rail
}
