//! Labs › New settings window: the Figma sidebar, with plain outline icons
//! and taller items.

use super::*;

/// The sidebar's width under the lab.
pub(super) const WIDTH: f32 = 216.0;

/// From the sidebar's edge to its items.
pub(super) const EDGE: f32 = 10.0;

/// From an item's edge to its contents, and the footer's lines to their words.
pub(super) const INSET: f32 = 8.0;

/// From a footer line's edge to its words: Labs › New settings window's
/// wider sidebar edge leaves less room inside, so the words stay 8 pt in.
pub(super) fn footer_pad(p: Paint) -> f32 {
    if p.rows_v2 {
        INSET
    } else {
        super::sidebar::SIDEBAR_PAD
    }
}

/// The corner of Search and the items.
pub(super) const RADIUS: f32 = 8.0;

/// An item's height.
pub(super) const ITEM_H: f32 = 32.0;

/// Search's height.
pub(super) const SEARCH_H: f32 = 32.0;

/// From Search to the first item.
pub(super) const SEARCH_GAP: f32 = 10.0;

/// From the item's glyph to its name.
pub(super) const LABEL_GAP: f32 = 8.0;

/// From the navigation's last item to the tail items.
pub(super) const TAIL_GAP: f32 = 12.0;

macro_rules! glyph {
    ($vis:vis $static:ident, $name:literal, $view:literal, $file:literal) => {
        $vis static $static: Icon = Icon {
            name: $name,
            view: $view,
            body: include_str!(concat!("../../assets/icons/", $file)),
        };
    };
}

glyph!(SEARCH, "hex-sidebar-search", 16.0, "sidebar-search.svg");

// The update buttons' glyphs in the footer.
glyph!(pub(super) UPDATE_DOWNLOAD, "hex-update-download", 16.0, "update-download.svg");
glyph!(pub(super) UPDATE_SWITCH, "hex-update-switch", 16.0, "update-switch.svg");
glyph!(pub(super) UPDATE_RESTART, "hex-update-restart", 16.0, "update-restart.svg");

/// Search's glyph.
pub(super) fn search_icon(p: Paint) -> El {
    icon(&SEARCH, 16.0).color(p.k.c.icon_muted).a11y_hidden()
}
