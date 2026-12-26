//! Labs › New settings window: the Figma rows-v2 spacing, groups and
//! window panel, which `Paint::rows_v2` turns on for every settings view.
use rune::{Cursor, El, TextStyle, col, row, text};

use super::{METRICS, Paint};

/// The settings page's content column width: cards and rows stay in a
/// centred column on wider windows.
pub(in crate::rune_ui) const CONTENT_W: f32 = 700.0;

/// A settings row's horizontal padding under the lab.
pub(in crate::rune_ui) const ROW_PAD: f32 = 20.0;

/// A settings row's title under the lab: medium weight on the label line.
pub(in crate::rune_ui) fn row_title(p: Paint) -> TextStyle {
    if p.rows_v2 {
        p.k.ty.ui_medium.lh(16.0)
    } else {
        p.row_title()
    }
}

/// A settings row's description line under the lab.
pub(in crate::rune_ui) fn row_description(p: Paint) -> TextStyle {
    if p.rows_v2 {
        p.k.ty.ui.lh(18.0)
    } else {
        p.k.ty.text_xsmall
    }
}

/// A settings row's horizontal padding under the lab.
pub(in crate::rune_ui) fn row_px(p: Paint) -> f32 {
    tune!(p, row_px, if p.rows_v2 { ROW_PAD } else { METRICS.row_px })
}

/// Gap below a view title: 16 pt under the lab, 10 pt in Classic.
pub(in crate::rune_ui) fn title_gap(p: Paint) -> f32 {
    if p.rows_v2 {
        16.0
    } else {
        super::super::list_detail::TITLE_GAP
    }
}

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
        .font(tune!(p, desc_font, description_type, row_description(p)))
        .color(ink)
        .wrap()
        .a11y_hidden()
}

/// A pane's title, after the Figma view header. Custom: the theme has no
/// 17 pt style.
pub(in crate::rune_ui) const VIEW_TITLE: TextStyle = TextStyle::new(17.0, 600.0).lh(22.0);

/// A section heading's type: the Figma `SectionHeader`, 13 pt at 530, under
/// the lab; the theme's section title otherwise.
pub(super) fn heading_font(p: Paint) -> TextStyle {
    if p.rows_v2 {
        p.k.ty.ui_medium.lh(16.0)
    } else {
        p.title().lh(p.row_title().line_px())
    }
}

impl Paint {
    /// Records the window's current zoomed viewport for responsive layouts.
    pub(in crate::rune_ui) fn viewport(self, viewport: (f32, f32)) -> Self {
        Self { viewport, ..self }
    }

    pub(super) fn heading_inset(self) -> f32 {
        tune!(
            self,
            heading_pad,
            if self.rows_v2 { 0.0 } else { METRICS.row_px }
        )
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
            .color(tune!(
                self,
                heading_ink,
                heading_color,
                if self.rows_v2 {
                    self.text()
                } else {
                    self.muted()
                }
            ))
    }
    /// Let the taller of the label and its actions set the height. The gap to the
    /// card belongs below both, including when a translated title wraps.
    pub(in crate::rune_ui) fn section_header(self, title: &str, accessory: El) -> El {
        // Labs › New settings window: the heading starts on its group's edge.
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
/// and the copy's tail: the copy sits 20 pt from the row's edges, and a
/// taller control (24 pt select or 26 pt shortcut button) takes up to 5 pt on
/// each side so single-line rows stay an even 56 pt tall.
pub(super) const ROW_SPACING: (f32, f32, f32, f32) = (15.0, 5.0, 4.0, 0.0);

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

/// The content panel: a hairline ring on the theme's larger corner under the
/// lab, else a bordered panel.
pub(in crate::rune_ui) fn panel_surface(p: Paint, panel: El) -> El {
    if !p.rows_v2 {
        return panel
            .radius(tune!(p, panel_radius, corner, p.k.radius.lg))
            .border(p.hair, p.k.c.border_weak)
            // Children sit inside the border, so their fills never paint over it.
            .padding(p.hair + tune!(p, panel_inset, 0.0));
    }
    panel
        .radius(tune!(p, panel_radius, corner, p.k.radius.xl))
        .border(p.hair.max(0.5), p.k.c.border_muted)
        // Children sit inside the border, so their fills never paint over it.
        .padding(p.hair.max(0.5) + tune!(p, panel_inset, 0.0))
}

/// Shortcut keys: the paint's own kit, so keys keep the page's contrast.
pub(in crate::rune_ui) fn key_paint(p: Paint) -> Paint {
    p
}

/// A page of cards. Section labels and their controls sit `row_px` in.
pub(in crate::rune_ui) fn page(p: Paint, key: &str) -> El {
    let mut page = col().key(key).px(page_edge(p)).gap(section_gap(p));
    if p.rows_v2 {
        page = page
            .w_full()
            .max_w(CONTENT_W + page_edge(p) * 2.0)
            .self_center();
    }
    #[cfg(hex_live_knobs)]
    let page = page.data(super::super::knobs::Part::Page {
        inset: page_edge(p),
        gap: section_gap(p),
    });
    page
}

/// The space between a page's sections: 32 pt under the lab, whose groups
/// sit further apart.
fn section_gap(p: Paint) -> f32 {
    tune!(
        p,
        section_gap,
        if p.rows_v2 {
            METRICS.section_gap + 8.0
        } else {
            METRICS.section_gap
        }
    )
}

/// Where a pane's title and its groups start: 24 pt in under the lab, as the
/// Figma view header and groups sit.
pub(in crate::rune_ui) fn page_edge(p: Paint) -> f32 {
    tune!(p, edge, if p.rows_v2 { 24.0 } else { METRICS.edge() })
}

/// A section header and its card, including the original agent card which
/// keeps its own gap even when painted with the new theme.
pub(in crate::rune_ui) fn section_stack(key: &str, gap: f32) -> El {
    let section = col().key(key).gap(gap);
    #[cfg(hex_live_knobs)]
    let section = section.data(super::super::knobs::Part::Section { gap });
    section
}

/// Between a section's heading and its card: 16 pt under the lab.
pub(in crate::rune_ui) fn label_gap(p: Paint) -> f32 {
    tune!(
        p,
        label_gap,
        if p.rows_v2 { 16.0 } else { METRICS.label_gap }
    )
}

/// The Figma group: a pale fill on the larger corner with a half-point ring.
pub(super) fn group_surface(p: Paint, key: &str) -> El {
    col()
        .key(key)
        .fill(tune!(p, group_fill, surface, p.k.c.layer_01))
        .radius(tune!(p, group_radius, corner, p.k.radius.lg))
        .border(p.hair.max(0.5), p.k.c.border_muted)
}

/// A row's icon, level with its title's first line, below the copy's top
/// padding, so a description or a wrapped title hangs under it.
pub(super) fn row_icon(p: Paint, glyph: &'static rune::Icon) -> El {
    let (_, copy_top, _, _) = ROW_SPACING;
    let size = tune!(p, row_icon, METRICS.icon);
    rune::icon(glyph, size)
        .key("icon")
        .mt(copy_top + (row_title(p).line_px() - size) / 2.0)
        .color(p.k.c.icon_muted)
        .a11y_hidden()
}

/// The calmer dark-mode primary CTA: a quiet layered fill and strong hairline
/// instead of the contrast button.
#[allow(clippy::too_many_arguments)]
pub(in crate::rune_ui) fn dark_primary_button(
    p: Paint,
    key: &str,
    label: &str,
    height: f32,
    pad_x: f32,
    radius: f32,
    enabled: bool,
    press: impl Fn(&mut crate::rune_ui::Ui, &mut rune::Tx) + 'static,
) -> El {
    let c = &p.k.c;
    let button = row()
        .key(key)
        .h(height)
        .px(pad_x)
        .radius(radius)
        .center()
        .fill(c.layer_03)
        .border(p.hair.max(0.5), c.border_strong)
        .role("button")
        .label(label)
        .child(text(label).font(p.k.ty.ui_medium).color(c.text_base));
    if !enabled {
        return button.disabled(true).opacity(0.4).cursor(Cursor::Default);
    }
    button
        .hover(c.hover)
        .press(c.pressed)
        .focusable(true)
        .focus_ring(2.0, 0.0, c.border_focus)
        .cursor(Cursor::Pointer)
        .no_window_drag()
        .on_press(press)
}
