//! Labs › New settings window: the Figma rows-v2 spacing, groups and
//! window panel, which `Paint::rows_v2` turns on for every settings view.
use rune::{El, TextStyle, col};

use super::{METRICS, Paint};

/// A pane's title, after the Figma view header. Custom: the theme has no
/// 15 pt style.
pub(in crate::rune_ui) const VIEW_TITLE: TextStyle = TextStyle::new(15.0, 610.0).lh(20.0);

/// A section heading's type: the Figma `SectionHeader`, 13 pt at 530, under
/// the lab; the theme's section title otherwise.
pub(super) fn heading_font(p: Paint) -> TextStyle {
    if p.rows_v2 {
        p.k.ty.ui_medium.lh(16.0)
    } else {
        p.title().lh(p.row_title().line_px())
    }
}

/// A row's padding, its copy's padding, the gap between title and subtitle,
/// and the copy's tail: the copy sits 14 pt from the row's edges, and a
/// taller control takes up to 4 pt of that, so a row with a button stays as
/// tall as one with text.
pub(super) const ROW_SPACING: (f32, f32, f32, f32) = (10.0, 4.0, 4.0, 0.0);

/// The window's paint, with the lab's layout and icon choice when it's on.
pub(in crate::rune_ui) fn settings_paint(mut p: Paint, ui: &crate::rune_ui::Ui) -> Paint {
    if crate::labs::Feature::NewSettingsWindow.on(&ui.settings) {
        p.rows_v2 = true;
        // Limited is General's choice; it narrows the icons in
        // `general::page_v2`, and every other view keeps them.
        p.icons = ui.settings.labs.new_settings_window_icons
            != crate::app_settings::SettingsRowsIcons::None;
    }
    p
}

/// The content panel: the raised elevation's hairline ring and soft drop on
/// the theme's larger corner under the lab, else a bordered panel.
pub(in crate::rune_ui) fn panel_surface(p: Paint, panel: El) -> El {
    if !p.rows_v2 {
        return panel
            .radius(p.k.radius.lg)
            .border(p.hair, p.k.c.border_weak)
            // Children sit inside the border, so their fills never paint over it.
            .padding(p.hair);
    }
    let mut panel = panel.radius(p.k.radius.xl);
    for shadow in &p.k.elevation.raised {
        panel = panel.box_shadow(*shadow);
    }
    panel
}

/// Shortcut keys under the lab: the other theme's keys, so they stand out
/// from the group as contrast keys do in Figma (dark on light, light on
/// dark).
pub(in crate::rune_ui) fn key_paint(p: Paint) -> Paint {
    Paint {
        k: rune_theme_opencode::kit(!p.k.dark),
        ..p
    }
}

/// The space between a page's sections: 28 pt under the lab, whose groups
/// sit further apart.
pub(super) fn section_gap(p: Paint) -> f32 {
    if p.rows_v2 {
        METRICS.section_gap + 4.0
    } else {
        METRICS.section_gap
    }
}

/// Where a pane's title and its groups start: 20 pt in under the lab, as the
/// Figma view header and groups sit.
pub(in crate::rune_ui) fn page_edge(p: Paint) -> f32 {
    if p.rows_v2 { 20.0 } else { METRICS.edge() }
}

/// Between a section's heading and its card: 12 pt under the lab.
pub(super) fn label_gap(p: Paint) -> f32 {
    if p.rows_v2 { 12.0 } else { METRICS.label_gap }
}

/// The Figma group: a pale fill on the larger corner with a half-point ring.
pub(super) fn group_surface(p: Paint, key: &str) -> El {
    col()
        .key(key)
        .fill(p.k.c.layer_01)
        .radius(p.k.radius.xl)
        .border(p.hair.max(0.5), p.k.c.border_muted)
}

/// A row's icon, level with its title's first line, below the copy's top
/// padding, so a description or a wrapped title hangs under it.
pub(super) fn row_icon(p: Paint, glyph: &'static rune::Icon) -> El {
    let (_, copy_top, _, _) = ROW_SPACING;
    rune::icon(glyph, METRICS.icon)
        .key("icon")
        .mt(copy_top + (p.row_title().line_px() - METRICS.icon) / 2.0)
        .color(p.k.c.icon_muted)
        .a11y_hidden()
}
