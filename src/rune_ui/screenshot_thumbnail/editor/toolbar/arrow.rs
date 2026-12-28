//! Compact three-group popover body and vector icons for `Picker::Arrow`
//! (style, start cap, and end cap).

use rune::{Color, El, Icon, col, row, text};

use super::super::Editor;
use super::super::style::{ArrowCap, ArrowKind, Style};
use super::{GAP, ITEM_HEIGHT, Paint, button, item_key};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::METRICS;

/// Popover width in points (leaves `196 pt` inside 4 pt horizontal padding,
/// giving four exact `46 pt` cap buttons with `4 pt` gaps).
pub(super) const MENU_WIDTH: f32 = 204.0;
const LABEL_H: f32 = 16.0;
const LABEL_GAP: f32 = 4.0;
const GROUP_GAP: f32 = 8.0;
/// `(start_index, len)` for each of the three rows in [`choices`].
const ROWS: [(usize, usize); 3] = [(0, 3), (3, 4), (7, 4)];

/// Exact content height of the three arrow groups, including labels and gaps.
pub(super) fn total_height() -> f32 {
    3.0 * (LABEL_H + LABEL_GAP + ITEM_HEIGHT) + 2.0 * GROUP_GAP
}

/// Flat list of all 11 choices: 0..3 kind, 3..7 start cap, 7..11 end cap.
pub(super) fn choices(s: Style) -> Vec<Style> {
    let mut out = Vec::with_capacity(11);
    out.extend(
        ArrowKind::ALL
            .into_iter()
            .map(|arrow_kind| Style { arrow_kind, ..s }),
    );
    out.extend(
        ArrowCap::ALL
            .into_iter()
            .map(|arrow_start| Style { arrow_start, ..s }),
    );
    out.extend(
        ArrowCap::ALL
            .into_iter()
            .map(|arrow_end| Style { arrow_end, ..s }),
    );
    out
}

/// Moves keyboard focus one row up or down across the three groups, clamping
/// the column to the destination row's width.
pub(super) fn step_row(index: usize, down: bool) -> usize {
    let (row_i, col_i) = ROWS
        .iter()
        .enumerate()
        .find_map(|(r, &(start, len))| {
            (start..start + len)
                .contains(&index)
                .then_some((r, index - start))
        })
        .unwrap_or((0, 0));
    let next = if down {
        (row_i + 1) % ROWS.len()
    } else {
        (row_i + ROWS.len() - 1) % ROWS.len()
    };
    let (start, len) = ROWS[next];
    start + col_i.min(len - 1)
}

pub(super) fn kind_icon(kind: ArrowKind) -> &'static Icon {
    static STRAIGHT: Icon = Icon {
        name: "annotation-arrow-straight",
        view: 24.0,
        body: r#"<path d="M4 12h16M15 7l5 5-5 5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    static CURVED: Icon = Icon {
        name: "annotation-arrow-curved",
        view: 24.0,
        body: r#"<path d="M4 16Q12 5 20 12M15 8l5 4-4 5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    static ELBOW: Icon = Icon {
        name: "annotation-arrow-elbow",
        view: 24.0,
        body: r#"<path d="M5 18V9h14M14 4.5 19 9l-5 4.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    match kind {
        ArrowKind::Straight => &STRAIGHT,
        ArrowKind::Curved => &CURVED,
        ArrowKind::Elbow => &ELBOW,
    }
}

fn cap_icon(cap: ArrowCap, start: bool) -> &'static Icon {
    static NONE: Icon = Icon {
        name: "annotation-cap-none",
        view: 24.0,
        body: r#"<path d="M4 12h16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/>"#,
    };
    static CHEVRON_START: Icon = Icon {
        name: "annotation-cap-chevron-start",
        view: 24.0,
        body: r#"<path d="M4 12h16M9.5 6.5 4 12l5.5 5.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    static CHEVRON_END: Icon = Icon {
        name: "annotation-cap-chevron-end",
        view: 24.0,
        body: r#"<path d="M4 12h16M14.5 6.5 20 12l-5.5 5.5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    static TRIANGLE_START: Icon = Icon {
        name: "annotation-cap-triangle-start",
        view: 24.0,
        body: r#"<path d="M10 12h10" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><path d="M3 12l8-5.5v11Z" fill="currentColor"/>"#,
    };
    static TRIANGLE_END: Icon = Icon {
        name: "annotation-cap-triangle-end",
        view: 24.0,
        body: r#"<path d="M4 12h10" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><path d="M21 12l-8-5.5v11Z" fill="currentColor"/>"#,
    };
    static DOT_START: Icon = Icon {
        name: "annotation-cap-dot-start",
        view: 24.0,
        body: r#"<path d="M8 12h12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><circle cx="7" cy="12" r="3.5" fill="currentColor"/>"#,
    };
    static DOT_END: Icon = Icon {
        name: "annotation-cap-dot-end",
        view: 24.0,
        body: r#"<path d="M4 12h12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/><circle cx="17" cy="12" r="3.5" fill="currentColor"/>"#,
    };
    match (cap, start) {
        (ArrowCap::None, _) => &NONE,
        (ArrowCap::Chevron, true) => &CHEVRON_START,
        (ArrowCap::Chevron, false) => &CHEVRON_END,
        (ArrowCap::Triangle, true) => &TRIANGLE_START,
        (ArrowCap::Triangle, false) => &TRIANGLE_END,
        (ArrowCap::Dot, true) => &DOT_START,
        (ArrowCap::Dot, false) => &DOT_END,
    }
}

fn cell(
    p: Paint,
    index: usize,
    label: &str,
    help: &str,
    icon: &'static Icon,
    active: bool,
    value: Style,
) -> El {
    let mut item = button(p, &item_key(index), label)
        .role("radio")
        .checked(active)
        .help(help)
        .grow(1.0)
        .min_w(0.0)
        .h(ITEM_HEIGHT)
        .radius(p.k.radius.sm)
        .border(
            p.hair,
            if active {
                p.k.c.border_base
            } else {
                Color::TRANSPARENT
            },
        )
        .child(rune::icon(icon, METRICS.icon).color(p.text()).a11y_hidden())
        // Stay open so the user can configure style and both caps together.
        .on_press(move |s: &mut Editor| s.set_style(value));
    if active {
        item = item.fill(p.selection());
    }
    item
}

fn group(p: Paint, heading: &str, inner: f32, buttons: El) -> El {
    col()
        .w(inner)
        .gap(LABEL_GAP)
        .child(
            row().h(LABEL_H).px(4.0).center_y().child(
                text(heading)
                    .font(p.k.ty.small_medium)
                    .color(p.muted())
                    .single_line()
                    .truncate(),
            ),
        )
        .child(
            buttons
                .w(inner)
                .h(ITEM_HEIGHT)
                .gap(GAP)
                .role("radiogroup")
                .label(heading),
        )
}

pub(super) fn grid(p: Paint, style: Style, inner: f32) -> El {
    let mut kinds = row();
    for (i, kind) in ArrowKind::ALL.into_iter().enumerate() {
        let name = tr(kind.name());
        let value = Style {
            arrow_kind: kind,
            ..style
        };
        kinds = kinds.child(cell(
            p,
            i,
            name,
            name,
            kind_icon(kind),
            style.arrow_kind == kind,
            value,
        ));
    }

    let start_heading = tr("Start cap");
    let mut starts = row();
    for (i, cap) in ArrowCap::ALL.into_iter().enumerate() {
        let name = tr(cap.name());
        let label = format!("{start_heading}: {name}");
        let value = Style {
            arrow_start: cap,
            ..style
        };
        starts = starts.child(cell(
            p,
            3 + i,
            &label,
            name,
            cap_icon(cap, true),
            style.arrow_start == cap,
            value,
        ));
    }

    let end_heading = tr("End cap");
    let mut ends = row();
    for (i, cap) in ArrowCap::ALL.into_iter().enumerate() {
        let name = tr(cap.name());
        let label = format!("{end_heading}: {name}");
        let value = Style {
            arrow_end: cap,
            ..style
        };
        ends = ends.child(cell(
            p,
            7 + i,
            &label,
            name,
            cap_icon(cap, false),
            style.arrow_end == cap,
            value,
        ));
    }

    col()
        .w(inner)
        .gap(GROUP_GAP)
        .child(group(p, tr("Style"), inner, kinds))
        .child(group(p, start_heading, inner, starts))
        .child(group(p, end_heading, inner, ends))
}
