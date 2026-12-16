//! Inline selects shared by General and the other settings panes.

use rune::El;
use rune_kit::{Placement, Select, SelectAppearance};

use super::super::controls::{Paint, revealing_press};
use super::super::settings as s;
use super::{Menu, Ui};

/// The kit listbox's inset around its widest label: 4+4 list padding, the
/// row's 12+6 padding, its 8 point gap, and the 16 point check. The inline
/// trigger's own 8+4+4+16 is smaller, so this covers both.
const QUIET_SELECT_MENU_CHROME: f32 = 50.0;

/// The width that fits every label of a quiet select, so an open menu can
/// meet its trigger on both edges without truncating a choice.
pub(in crate::rune_ui) fn quiet_select_width(p: Paint, labels: &[String]) -> f32 {
    let widest = labels
        .iter()
        .map(|label| rune::text::measure(label, &[], p.k.ty.ui_medium, None).0)
        .fold(0.0_f32, f32::max);
    (widest + QUIET_SELECT_MENU_CHROME).ceil()
}

/// [`pick_select`] for rows made at run time, opened as `menu`. Labels are
/// owned so a card can build them from its own choices.
#[allow(clippy::too_many_arguments)]
pub(in crate::rune_ui) fn quiet_select(
    ui: &Ui,
    p: Paint,
    menu: Menu,
    key: String,
    name: &str,
    labels: Vec<String>,
    selected: usize,
    pick: impl Fn(&mut Ui, usize) + 'static,
    layer: &mut Vec<El>,
) -> El {
    quiet_select_inner(ui, p, menu, key, name, labels, selected, pick, layer, None)
}

/// [`quiet_select`] whose open menu is `menu_width` points wide. The caller
/// gives the trigger the same width, so the kit's BottomEnd placement meets
/// the field on both sides.
#[allow(clippy::too_many_arguments)]
pub(in crate::rune_ui) fn quiet_select_sized(
    ui: &Ui,
    p: Paint,
    menu: Menu,
    key: String,
    name: &str,
    labels: Vec<String>,
    selected: usize,
    pick: impl Fn(&mut Ui, usize) + 'static,
    layer: &mut Vec<El>,
    menu_width: f32,
) -> El {
    quiet_select_inner(
        ui,
        p,
        menu,
        key,
        name,
        labels,
        selected,
        pick,
        layer,
        Some(menu_width),
    )
}

#[allow(clippy::too_many_arguments)]
fn quiet_select_inner(
    ui: &Ui,
    p: Paint,
    menu: Menu,
    key: String,
    name: &str,
    labels: Vec<String>,
    selected: usize,
    pick: impl Fn(&mut Ui, usize) + 'static,
    layer: &mut Vec<El>,
    menu_width: Option<f32>,
) -> El {
    let choices = labels.clone();
    let pick = std::rc::Rc::new(pick);
    let current = labels.get(selected).cloned().unwrap_or_default();
    let open = ui.open == Some(menu);
    let mut select = Select::new(key.clone(), &labels)
        .appearance(SelectAppearance::Inline)
        .current(labels.get(selected).map(String::as_str))
        .open(open)
        .placement(Placement::BottomEnd);
    if let Some(width) = menu_width {
        select = select.menu_width(width);
    }
    select
        .on_close(|ui: &mut Ui| ui.open = None)
        .on_choose(move |ui: &mut Ui, value: &str, _: &mut rune::Tx| {
            ui.open = None;
            if let Some(index) = choices.iter().position(|label| label == value) {
                pick(ui, index);
            }
        })
        .build(p.k, layer)
        .on_press(revealing_press(
            open,
            format!("{key}-content"),
            Some(format!("option{selected}")),
            move |ui: &mut Ui| s::toggle_menu(ui, menu),
        ))
        .label(name)
        .a11y_value(current)
        .mr(-8.0)
}
