//! The modal sheet: its panel, the header a sheet can lead with, its
//! scrolling body, and the scrim and transition every sheet shares.

use rune::{El, SpringPair, Transition, col, row, text};

use super::{DESCRIPTION, METRICS, MODAL, ModalWidth, Paint};
use crate::rune_ui::Ui;

/// The one modal shell: title on the text rail, body on the card edge, and
/// footer on the control rail.
pub(in crate::rune_ui) fn modal_panel(
    p: Paint,
    key: &str,
    title: &str,
    width: ModalWidth,
    body: Vec<El>,
    footer: Vec<El>,
) -> El {
    let heading = modal_title(p, title).mx(METRICS.row_px);
    modal_panel_under(p, key, title, heading, width, body, footer)
}

/// A [`modal_panel`] under a [`modal_header`] in place of the lone title.
/// `title` still names the dialog.
pub(in crate::rune_ui) fn modal_panel_under(
    p: Paint,
    key: &str,
    title: &str,
    header: El,
    width: ModalWidth,
    body: Vec<El>,
    footer: Vec<El>,
) -> El {
    let c = &p.k.c;
    col()
        .key(key)
        .role("dialog")
        .label(title)
        .w(width.px())
        .pt(MODAL.top)
        .px(METRICS.gutter - METRICS.row_px)
        .pb(MODAL.bottom)
        .gap(MODAL.gap)
        .radius(p.k.radius.xl)
        .fill(c.bg_base)
        .border(p.hair, c.border_weak)
        // Presses inside the panel stay inside.
        .on_press(|_: &mut Ui| {})
        .child(header)
        .children(body)
        .child(
            row()
                .key("footer")
                .mx(METRICS.row_px)
                .justify_end()
                .center_y()
                .gap(8.0)
                .children(footer),
        )
}

fn modal_title(p: Paint, title: &str) -> El {
    text(title).key("title").font(p.title()).color(p.text())
}

/// A sheet's header where a lone title says too little: the title over one
/// line that says what the sheet is for, and at the line's end what the
/// sheet as a whole offers (its one action, or its status). On the text
/// rail, like the title it replaces.
pub(in crate::rune_ui) fn modal_header(
    p: Paint,
    title: &str,
    subtitle: &str,
    accessory: Option<El>,
) -> El {
    row()
        .key("header")
        .mx(METRICS.row_px)
        .gap(16.0)
        .center_y()
        .child(
            col()
                .key("heading")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(modal_title(p, title))
                .child(
                    text(subtitle)
                        .key("subtitle")
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .wrap(),
                ),
        )
        .children(accessory)
}
/// Wraps modal body items in a scrollable column that hugs its content while
/// it fits and shrinks to scroll inside `modal_sheet` when the window is
/// shorter than the body. Spans the modal's full width so card shadows stay
/// unclipped and the scroll bar runs down the modal's right edge.
pub(in crate::rune_ui) fn modal_scroll_body(p: Paint, key: &str, items: Vec<El>) -> El {
    let card_edge = METRICS.gutter - METRICS.row_px;
    const SHADOW_ROOM: f32 = 4.0;
    let content = col()
        .key("body-content")
        .px(card_edge)
        .py(SHADOW_ROOM)
        .gap(MODAL.gap)
        .children(items);
    crate::rune_ui::list_detail::fit_scroll_body(p.k, key, content)
        .mx(-card_edge)
        .my(-SHADOW_ROOM)
}

/// Wraps `panel` in a modal sheet's overlay elevation, scrim, and centered
/// modal layer: keys stay inside, Escape or a press outside runs `close`, and
/// focus returns to the control that opened it.
pub(in crate::rune_ui) fn modal_sheet(
    p: Paint,
    prefix: &str,
    mut panel: El,
    close: fn(&mut Ui),
) -> [El; 2] {
    for shadow in &p.k.elevation.overlay {
        panel = panel.box_shadow(*shadow);
    }
    let layer = |key: String| {
        col()
            .key(key)
            .role("none")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
    };
    [
        layer(format!("{prefix}-scrim"))
            .fill(p.k.c.scrim)
            .on_press(close)
            .transition(modal_scrim_transition(p)),
        layer(format!("{prefix}-layer"))
            .py(MODAL.margin)
            .center()
            .transition(modal_transition(p))
            .child(panel.shrink().min_h(0.0).modal(true, close)),
    ]
}

/// How a modal's surface enters and leaves: scaled from 0.96 about its
/// centre, with a fade. Its text scales with its boxes, so the panel moves
/// as one surface.
fn modal_transition(p: Paint) -> Transition {
    Transition::scale(0.96).springs(overlay_springs(p))
}

/// The scrim behind a modal: the surface's springs, fading only.
fn modal_scrim_transition(p: Paint) -> Transition {
    Transition::opacity().springs(overlay_springs(p))
}

fn overlay_springs(p: Paint) -> SpringPair {
    SpringPair::new(p.k.motion.overlay, p.k.motion.overlay)
}
