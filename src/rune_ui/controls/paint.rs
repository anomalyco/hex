//! Shared paint context: themed `rune-kit` tokens, hairline pixel width,
//! landing-row highlight state, zoomed viewport size, and refined chrome flag.

use std::sync::LazyLock;

use rune::{Color, TextStyle};
use rune_kit::Kit;

use super::{DESCRIPTION, DISPLAY};

/// Everything a control needs to paint itself.
#[derive(Clone, Copy)]
pub(crate) struct Paint {
    #[cfg(hex_live_knobs)]
    pub(in crate::rune_ui) tuning: Option<crate::rune_ui::knobs::Values>,
    pub(in crate::rune_ui) k: &'static Kit,
    pub(in crate::rune_ui) hair: f32,
    /// The row settings search just opened, shaded while it lands.
    pub(in crate::rune_ui) landing: Option<&'static str>,
    /// The zoomed window viewport in view points, or `(0.0, 0.0)` off-window.
    pub(in crate::rune_ui) viewport: (f32, f32),
    /// Whether the refined navigation chrome variant is active.
    #[allow(dead_code)] // Used in PR 4 behind RefinedNavigation.
    pub(in crate::rune_ui) refined: bool,
}

fn window_kit(dark: bool, refined: bool) -> Kit {
    let mut kit = rune_theme_opencode::kit(dark).clone();
    kit.metrics.segmented = Some(rune_kit::SegmentedMetrics {
        inset: kit.radius.md - kit.radius.sm,
        gap: 2.0,
        ..rune_kit::SegmentedMetrics::kit(&kit)
    });
    if !dark {
        kit.metrics.switch_look = Some(rune_kit::SwitchLook {
            track_border: 1.0,
            track_border_off: kit.c.icon_muted,
            ..rune_kit::SwitchLook::kit(&kit)
        });
    }
    if refined {
        // TODO(PR 4): kit.metrics.segmented_look = Some(rune_kit::SegmentedLook::recessed(&kit));
    }
    kit
}

impl Paint {
    pub(in crate::rune_ui) fn new(dark: bool, scale: f32) -> Self {
        Self {
            k: rune_theme_opencode::kit(dark),
            hair: 1.0 / scale,
            #[cfg(hex_live_knobs)]
            tuning: None,
            landing: None,
            viewport: (0.0, 0.0),
            refined: false,
        }
    }

    /// The window gives each segment a groove, so a 6 pt track encloses a
    /// 4 pt indicator. On pale groups the off switch also needs an outline.
    pub(in crate::rune_ui) fn window(dark: bool, scale: f32) -> Self {
        Self::window_with(dark, scale, false)
    }

    /// Like [`Self::window`], selecting the refined navigation kit variant when
    /// `refined` is `true`.
    #[allow(dead_code)] // Called with `true` in PR 4 behind RefinedNavigation.
    pub(in crate::rune_ui) fn window_with(dark: bool, scale: f32, refined: bool) -> Self {
        static DARK: LazyLock<Kit> = LazyLock::new(|| window_kit(true, false));
        static LIGHT: LazyLock<Kit> = LazyLock::new(|| window_kit(false, false));
        static DARK_REFINED: LazyLock<Kit> = LazyLock::new(|| window_kit(true, true));
        static LIGHT_REFINED: LazyLock<Kit> = LazyLock::new(|| window_kit(false, true));
        Self {
            k: match (dark, refined) {
                (true, false) => &DARK,
                (false, false) => &LIGHT,
                (true, true) => &DARK_REFINED,
                (false, true) => &LIGHT_REFINED,
            },
            hair: 1.0 / scale,
            #[cfg(hex_live_knobs)]
            tuning: None,
            landing: None,
            viewport: (0.0, 0.0),
            refined,
        }
    }

    /// Shades the row keyed `key` while settings search lands on it.
    pub(in crate::rune_ui) fn landing(self, key: Option<&'static str>) -> Self {
        Self {
            landing: key,
            ..self
        }
    }

    /// Section and kind detail titles.
    pub(in crate::rune_ui) fn title(self) -> TextStyle {
        self.k.ty.body_medium
    }
    /// Pane, setup and sheet titles, and headline stat numbers.
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn display(self) -> TextStyle {
        DISPLAY
    }
    /// A row’s value (value button, borderless select).
    pub(in crate::rune_ui) fn label(self) -> TextStyle {
        self.k.ty.ui_medium.lh(16.0)
    }
    /// Row title and sidebar item.
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn row_title(self) -> TextStyle {
        self.k.ty.ui
    }
    /// List item title, capsule title, capsule primary row, and button label.
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn strong(self) -> TextStyle {
        self.k.ty.ui_medium
    }
    /// Selection brings the current name forward; secondary lines stay put.
    pub(in crate::rune_ui) fn item_title(self, selected: bool) -> TextStyle {
        if selected {
            self.strong()
        } else {
            self.row_title()
        }
    }
    /// Note, detail meta, capsule detail/summary, and empty-state hints.
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn description(self) -> TextStyle {
        DESCRIPTION
    }
    /// List item meta, sidebar footer, and compact hints.
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn meta(self) -> TextStyle {
        self.k.ty.small
    }
    /// Timer, elapsed time, and countdown (`ui_medium` with tabular numerals).
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn clock(self) -> TextStyle {
        self.tabular(self.k.ty.ui_medium)
    }
    /// Applies tabular numerals (`'tnum' 1`) so digits changing in place or
    /// stacked in a column stay aligned.
    #[allow(dead_code)]
    pub(in crate::rune_ui) fn tabular(self, style: TextStyle) -> TextStyle {
        style.features("'tnum' 1")
    }
    pub(in crate::rune_ui) fn text(self) -> Color {
        self.k.c.text_base
    }
    pub(in crate::rune_ui) fn muted(self) -> Color {
        self.k.c.text_muted
    }
    pub(in crate::rune_ui) fn faint(self) -> Color {
        self.k.c.text_faint
    }
    /// A persistent selection is one step past hover. Use the kit's
    /// translucent pressed tone so that step holds on the sidebar, panel
    /// and popovers alike, including in the light theme.
    pub(in crate::rune_ui) fn selection(self) -> Color {
        self.k.c.pressed
    }
    pub(in crate::rune_ui) fn danger(self) -> Color {
        self.k.c.danger.fg
    }
    pub(in crate::rune_ui) fn success(self) -> Color {
        self.k.c.success.fg
    }
    pub(in crate::rune_ui) fn warning(self) -> Color {
        self.k.c.warning.fg
    }
    pub(in crate::rune_ui) fn accent(self) -> Color {
        self.k.c.text_accent
    }
}

/// Returns `page_edge(p)` when refined navigation is active, else the legacy
/// `METRICS.edge()` horizontal inset.
#[allow(dead_code)] // Used in PR 4 behind RefinedNavigation.
pub(in crate::rune_ui) fn page_or_hang(p: Paint) -> f32 {
    if p.refined {
        super::page_edge(p)
    } else {
        super::METRICS.edge()
    }
}
