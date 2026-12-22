//! Labs pane header: the view switch and trailing actions. Under refined
//! navigation the `Discover | Enabled` switch moves out of the title bar in
//! favour of a quiet `Show enabled` toggle beside search.

use rune::{Cursor, El, Tx, el, row, text};

use super::super::Ui;
use super::super::controls::Paint;
use super::super::controls::search::SEARCH_HEIGHT;
use super::{shown, store};
use crate::desktop::i18n::tr;

const DOT: f32 = 6.0;

/// The title bar's view switch: hidden under refined navigation, where the
/// header toggle filters to enabled labs instead.
pub(in crate::rune_ui) fn view_switch(ui: &Ui, p: Paint) -> Option<El> {
    if p.refined {
        None
    } else {
        Some(store::tabs(ui, p))
    }
}

/// The title bar's trailing actions: `Show enabled` and search under refined
/// navigation, or search alone in the legacy layout.
pub(in crate::rune_ui) fn header_actions(ui: &Ui, p: Paint) -> Vec<El> {
    if p.refined {
        vec![show_enabled_toggle(ui, p), store::search_field(ui, p)]
    } else {
        vec![store::search_field(ui, p)]
    }
}

/// Quiet toggle button beside `Search labs` showing the live count of enabled
/// labs without discarding the remembered category filter.
fn show_enabled_toggle(ui: &Ui, p: Paint) -> El {
    let c = &p.k.c;
    let on = ui.lab_store.enabled_only;
    let on_count = shown(ui).into_iter().filter(|row| row.on).count();
    let label = tr("Show enabled");
    let dot = el()
        .key("dot")
        .size(DOT, DOT)
        .radius(DOT / 2.0)
        .a11y_hidden();
    let dot = if on {
        dot.fill(c.bg_accent)
    } else {
        dot.border(1.0, c.icon_muted)
    };
    let button = row()
        .key("labs-show-enabled")
        .role("button")
        .checked(on)
        .label(format!("{label} ({on_count})"))
        .h(SEARCH_HEIGHT)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(p.k.radius.lg)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .cursor(Cursor::Pointer)
        .hover(c.hover)
        .press(c.pressed)
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.enabled_only = !ui.lab_store.enabled_only;
        })
        .child(dot)
        .child(
            text(label)
                .key("label")
                .font(if on { p.k.ty.ui_medium } else { p.k.ty.ui })
                .color(if on { p.text() } else { p.muted() })
                .a11y_hidden(),
        )
        .child(
            text(on_count.to_string())
                .key("count")
                .font(p.tabular(p.meta()))
                .color(if on { p.muted() } else { p.faint() })
                .a11y_hidden(),
        );
    if on {
        button.fill(c.info.bg).border(p.hair, c.info.border)
    } else {
        button.border(p.hair, c.border_base)
    }
}
