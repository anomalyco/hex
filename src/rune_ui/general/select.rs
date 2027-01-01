//! Inline selects shared by General and the other settings panes.

use rune::El;
use rune_kit::{Placement, Select, SelectAppearance};

use super::super::controls::{Paint, revealing_press};
use super::super::settings as s;
use super::{Menu, Ui};

/// The kit listbox's unscaled horizontal chrome around its widest label:
/// 4+4 list padding, the row's 12+6 padding, 8+8 gaps around the spacer
/// (label -> spacer -> check), plus 24 pt for the overlay scrollbar track
/// (14 pt) and shaping slack. The scaled 16 pt check box is added below.
const QUIET_SELECT_MENU_CHROME: f32 = 66.0;

/// The width that fits every label of a quiet select without truncating the
/// widest choice in either the listbox (`ui_compact`) or the trigger
/// (`ui_medium`).
pub(in crate::rune_ui) fn quiet_select_width(p: Paint, labels: &[String]) -> f32 {
    let widest = labels
        .iter()
        .map(|label| {
            let menu = rune::text::measure(label, &[], p.k.ty.ui_compact, None).0;
            let trigger = rune::text::measure(label, &[], p.k.ty.ui_medium, None).0;
            menu.max(trigger)
        })
        .fold(0.0_f32, f32::max);
    (widest + QUIET_SELECT_MENU_CHROME + p.k.text_size(16.0)).ceil()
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
    quiet_select_inner(
        ui, p, menu, key, name, labels, selected, pick, layer, None, None, None,
    )
}

/// [`quiet_select`] whose open menu is `menu_width` points wide (and optional
/// `max_height` points tall). The trigger keeps its intrinsic width unless the
/// caller constrains it, and the menu aligns flush to the trigger's right edge
/// via `Placement::BottomEnd`.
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
    max_height: Option<f32>,
    trigger_label: Option<String>,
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
        max_height,
        trigger_label,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn quiet_select_inner(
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
    max_height: Option<f32>,
    trigger_label: Option<String>,
) -> El {
    let choices = labels.clone();
    let pick = std::rc::Rc::new(pick);
    let current = trigger_label
        .clone()
        .unwrap_or_else(|| labels.get(selected).cloned().unwrap_or_default());
    let open = ui.open == Some(menu);
    let mut select = Select::new(key.clone(), &labels)
        .appearance(SelectAppearance::Inline)
        .current(labels.get(selected).map(String::as_str))
        .open(open)
        .placement(Placement::BottomEnd);
    if trigger_label.is_some() {
        select = select.current_label(trigger_label);
    }
    if let Some(width) = menu_width {
        select = select.menu_width(width);
    }
    if let Some(height) = max_height {
        select = select.max_height(height);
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
