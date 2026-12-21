//! Settings layout spacing, group surfaces, and window panel tokens.
use rune::{El, TextStyle, col, row, text};

use super::{METRICS, Paint};

/// A row's description line. The row reads it to assistive technology as
/// its description ([`described`]), so the line itself stays out of the
/// tree.
pub(super) fn described_copy(p: Paint, copy: impl Into<String>, color: rune::Color) -> El {
    let ink = if color == p.muted() {
        tune!(p, desc_ink, heading_color, color)
    } else {
        color
    };
    pickable!(Description, text(copy.into()))
        .key("description")
        .font(tune!(p, desc_font, description_type, p.k.ty.text_xsmall))
        .color(ink)
        .wrap()
        .a11y_hidden()
}

/// A pane's title, after the Figma view header. Custom: the theme has no
/// 15 pt style.
pub(in crate::rune_ui) const VIEW_TITLE: TextStyle = TextStyle::new(15.0, 610.0).lh(20.0);

/// A section heading's type: 13 pt at 530.
pub(super) fn heading_font(p: Paint) -> TextStyle {
    p.k.ty.ui_medium.lh(16.0)
}

impl Paint {
    /// Records the window's current zoomed viewport for responsive layouts.
    pub(in crate::rune_ui) fn viewport(self, viewport: (f32, f32)) -> Self {
        Self { viewport, ..self }
    }

    pub(super) fn heading_inset(self) -> f32 {
        tune!(self, heading_pad, 0.0)
    }

    /// A section label: above its card, on the page's text edge. Screen
    /// readers move between sections by it.
    pub(in crate::rune_ui) fn section_label(self, title: &str) -> El {
        let label = text(title);
        #[cfg(hex_live_knobs)]
        let label = label.data(super::super::knobs::Part::Heading);
        label
            .key("header")
            .role("heading")
            .level(2)
            .font(tune!(self, heading_font, heading_type, heading_font(self)))
            .color(tune!(self, heading_ink, heading_color, self.muted()))
    }
    /// Let the taller of the label and its actions set the height. The gap to the
    /// card belongs below both, including when a translated title wraps.
    pub(in crate::rune_ui) fn section_header(self, title: &str, accessory: El) -> El {
        row()
            .key("header-row")
            .mx(self.heading_inset())
            .gap(8.0)
            .center_y()
            .child(self.section_label(title).grow(1.0).shrink().wrap())
            .child(accessory)
    }
}

/// A row's padding, its copy's padding, the gap between title and subtitle,
/// and the copy's tail: the copy sits 14 pt from the row's edges, and a
/// taller control takes up to 4 pt of that, so a row with a button stays as
/// tall as one with text.
pub(super) const ROW_SPACING: (f32, f32, f32, f32) = (10.0, 4.0, 4.0, 0.0);

/// The content panel: the raised elevation's hairline ring and soft drop on
/// the theme's larger corner.
pub(in crate::rune_ui) fn panel_surface(p: Paint, panel: El) -> El {
    #[cfg(hex_live_knobs)]
    let panel = panel.padding(tune!(p, panel_inset, 0.0));
    let mut panel = panel.radius(tune!(p, panel_radius, corner, p.k.radius.xl));
    for shadow in &p.k.elevation.raised {
        panel = panel.box_shadow(*shadow);
    }
    panel
}

/// Contrast shortcut keys: the other theme's keys, so they stand out
/// from the group (dark on light, light on dark).
pub(in crate::rune_ui) fn key_paint(p: Paint) -> Paint {
    Paint {
        k: rune_theme_opencode::kit(!p.k.dark),
        ..p
    }
}

/// A page of cards. Section labels and their controls sit `row_px` in.
pub(in crate::rune_ui) fn page(p: Paint, key: &str) -> El {
    let page = col().key(key).px(page_edge(p)).gap(section_gap(p));
    #[cfg(hex_live_knobs)]
    let page = page.data(super::super::knobs::Part::Page {
        inset: page_edge(p),
        gap: section_gap(p),
    });
    page
}

/// The space between a page's sections: 28 pt.
fn section_gap(_p: Paint) -> f32 {
    tune!(_p, section_gap, METRICS.section_gap + 4.0)
}

/// Where a pane's title and its groups start: 20 pt in.
pub(in crate::rune_ui) fn page_edge(_p: Paint) -> f32 {
    tune!(_p, edge, 20.0)
}

/// A section header and its card.
pub(in crate::rune_ui) fn section_stack(key: &str, gap: f32) -> El {
    let section = col().key(key).gap(gap);
    #[cfg(hex_live_knobs)]
    let section = section.data(super::super::knobs::Part::Section { gap });
    section
}

/// Between a section's heading and its card: 12 pt.
pub(super) fn label_gap(_p: Paint) -> f32 {
    tune!(_p, label_gap, 12.0)
}

/// The group surface: a pale fill on the larger corner with a half-point ring.
pub(super) fn group_surface(p: Paint, key: &str) -> El {
    col()
        .key(key)
        .fill(tune!(p, group_fill, surface, p.k.c.layer_01))
        .radius(tune!(p, group_radius, corner, p.k.radius.xl))
        .border(p.hair.max(0.5), p.k.c.border_muted)
}

/// A row's icon, level with its title's first line, below the copy's top
/// padding, so a description or a wrapped title hangs under it.
pub(super) fn row_icon(p: Paint, glyph: &'static rune::Icon) -> El {
    let (_, copy_top, _, _) = ROW_SPACING;
    let size = tune!(p, row_icon, METRICS.icon);
    rune::icon(glyph, size)
        .key("icon")
        .mt(copy_top + (p.row_title().line_px() - size) / 2.0)
        .color(p.k.c.icon_muted)
        .a11y_hidden()
}
