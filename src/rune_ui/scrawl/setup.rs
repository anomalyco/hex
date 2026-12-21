//! Annotate's one setup screen, shown until Annotate is on: what it does,
//! its shortcut, the three steps of an annotation, and Turn on Annotate as
//! its one action.

use rune::{El, col};

use super::super::controls::{ButtonKind, METRICS, Paint, button, card, icon_row, note};
use super::super::general::keys_button;
use super::super::icons::KEYBOARD;
use super::super::lists::setup_header;
use super::super::platform::ScrawlView;
use super::super::sidebar::SCRAWL_ICON;
use super::super::{ShortcutTarget, Ui};
use crate::desktop::i18n::tr;

/// The setup column: header, the shortcut and how it's used, and Turn on
/// Annotate, centred in the pane.
pub(in crate::rune_ui) fn setup(ui: &Ui, p: Paint, view: &ScrawlView) -> El {
    let mut column = col()
        .key("column")
        .w_full()
        .max_w(METRICS.setup_w)
        .gap(METRICS.section_gap)
        .child(setup_header(
            p,
            &SCRAWL_ICON,
            tr("Annotate your screen"),
            tr("Record your screen, draw on it, and talk over it"),
        ));
    // Without a shortcuts portal nothing registers the key, and its command
    // shows once Annotate is on.
    if ui.records_shortcuts() {
        let mut rows = vec![icon_row(
            p,
            "capture-shortcut",
            &KEYBOARD,
            tr("Shortcut"),
            None,
            keys_button(ui, p, ShortcutTarget::Capture),
        )];
        rows.extend(super::how_it_works_steps(p, true));
        column = column.child(card(p, "setup", rows));
    }
    let mut foot = col().key("foot").center().gap(METRICS.row_px);
    if let Some(error) = &view.enable_error {
        foot = foot.child(note(
            "capture-error",
            &format!("{} {error}", tr("Could not update Annotate:")),
            p.danger(),
        ));
    }
    let column = column.child(foot.child(button(
        p,
        "capture-turn-on",
        tr("Turn on Annotate"),
        ButtonKind::Primary,
        |ui: &mut Ui, _| super::toggle(ui),
    )));
    if p.viewport.1 > 0.0 && p.viewport.1 < 540.0 {
        super::super::scroll_body(
            p.k,
            "annotate-setup-scroll",
            col()
                .key("annotate-setup")
                .w_full()
                .px(METRICS.gutter)
                .py(METRICS.section_gap)
                .items_center()
                .child(column),
        )
    } else {
        col()
            .key("annotate-setup")
            .grow(1.0)
            .shrink()
            .px(METRICS.gutter)
            .center()
            .pb(METRICS.section_gap * 2.0)
            .child(column)
    }
}
