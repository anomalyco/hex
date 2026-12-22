//! Labs pane header: the view switch and trailing actions. Under refined
//! navigation the `Discover | Enabled` switch moves out of the title bar in
//! favour of a quiet `Show enabled` toggle beside search.

use rune::{Cursor, El, Tx, el, row, text};
use rune_kit::{ButtonSkin, ButtonVariant};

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
    let k = p.k;
    let c = &k.c;
    let on = ui.lab_store.enabled_only;
    let on_count = shown(ui).into_iter().filter(|row| row.on).count();
    let label = tr("Show enabled");
    let contrast = on.then(|| ButtonSkin::for_variant(k, ButtonVariant::Contrast));
    let dot = el()
        .key("dot")
        .size(DOT, DOT)
        .radius(DOT / 2.0)
        .a11y_hidden();
    let dot = match &contrast {
        Some(skin) => dot.fill(skin.ink),
        None => dot.border(1.0, c.icon_muted),
    };
    let (label_color, count_color, hover, pressed) = match &contrast {
        Some(skin) => (skin.ink, k.alpha(skin.ink, 0.72), skin.hover, skin.pressed),
        None => (p.muted(), p.faint(), c.hover, c.pressed),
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
        .radius(k.radius.lg)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .cursor(Cursor::Pointer)
        .hover(hover)
        .press(pressed)
        .on_press(|ui: &mut Ui, tx: &mut Tx| {
            tx.settle();
            ui.lab_store.enabled_only = !ui.lab_store.enabled_only;
        })
        .child(dot)
        .child(
            // Constant weight across off/on so toggling never shifts width.
            text(label)
                .key("label")
                .font(k.ty.ui_medium)
                .color(label_color)
                .a11y_hidden(),
        )
        .child(
            text(on_count.to_string())
                .key("count")
                .font(p.tabular(p.meta()))
                .color(count_color)
                .a11y_hidden(),
        );
    match &contrast {
        Some(skin) => {
            let mut active = k.elevate(button.fill(skin.fill), &skin.shadows);
            if let Some([top, bottom]) = skin.sheen {
                active = active.gradient(top, bottom);
            }
            active
        }
        None => button.border(p.hair, c.border_base),
    }
}
