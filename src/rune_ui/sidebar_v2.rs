//! Labs › New settings window: the Figma sidebar, wider, with taller items
//! that lead with a glyph on a shaded tile.

use super::*;

/// The sidebar's width under the lab.
pub(super) const WIDTH: f32 = 220.0;

/// From the sidebar's edge to its items.
pub(super) const EDGE: f32 = 10.0;

/// From an item's edge to its tile, and the footer's lines to their words.
pub(super) const INSET: f32 = 6.0;

/// From a footer line's edge to its words: Labs › New settings window's
/// wider sidebar edge leaves less room inside, so the words stay 16 pt in.
pub(super) fn footer_pad(p: Paint) -> f32 {
    if p.rows_v2 {
        INSET
    } else {
        super::sidebar::SIDEBAR_PAD
    }
}

/// The corner of Search and the items: the design's 12 pt, past the
/// theme's largest (10 pt).
pub(super) const RADIUS: f32 = 12.0;

/// An item's height, and Search's.
pub(super) const ITEM_H: f32 = 36.0;

/// From Search to the first item.
pub(super) const SEARCH_GAP: f32 = 10.0;

/// From the tile to the item's name.
pub(super) const LABEL_GAP: f32 = 8.0;

const TILE: f32 = 24.0;

/// The tile's shade runs from its top right to its bottom left (Figma's
/// 222.7°), ending just short of the corner.
const SHADE_ANGLE: f32 = 222.7 * std::f32::consts::PI / 180.0;
const SHADE_END: f32 = 0.963;

/// The design's depth sheen opacity over each tile.
const DEPTH_SHEEN: f32 = 0.2;

macro_rules! glyph {
    ($vis:vis $static:ident, $name:literal, $view:literal, $file:literal) => {
        $vis static $static: Icon = Icon {
            name: $name,
            view: $view,
            body: include_str!(concat!("../../assets/icons/", $file)),
        };
    };
}

glyph!(GENERAL, "hex-sidebar-general", 16.0, "sidebar-general.svg");
glyph!(OUTPUT, "hex-sidebar-output", 18.0, "sidebar-output.svg");
glyph!(HISTORY, "hex-sidebar-history", 16.0, "sidebar-history.svg");
glyph!(CAPTURE, "hex-sidebar-capture", 16.0, "sidebar-capture.svg");
glyph!(
    WHATS_NEW,
    "hex-sidebar-whats-new",
    16.0,
    "sidebar-whatsnew.svg"
);
glyph!(LABS, "hex-sidebar-labs", 16.0, "sidebar-labs.svg");
glyph!(
    MEETINGS,
    "hex-sidebar-meetings",
    16.0,
    "sidebar-meetings.svg"
);
glyph!(MODES, "hex-sidebar-modes", 16.0, "sidebar-modes.svg");
glyph!(
    VOICE_FILTER,
    "hex-sidebar-voice-filter",
    16.0,
    "sidebar-voice-filter.svg"
);
glyph!(SEARCH, "hex-sidebar-search", 16.0, "sidebar-search.svg");

// The update buttons' glyphs in the footer.
glyph!(pub(super) UPDATE_DOWNLOAD, "hex-update-download", 16.0, "update-download.svg");
glyph!(pub(super) UPDATE_SWITCH, "hex-update-switch", 16.0, "update-switch.svg");
glyph!(pub(super) UPDATE_RESTART, "hex-update-restart", 16.0, "update-restart.svg");

/// Search's glyph.
pub(super) fn search_icon(p: Paint) -> El {
    icon(&SEARCH, 16.0).color(p.k.c.icon_muted).a11y_hidden()
}

/// The item's glyph on its tile: Labs on purple, every other item on grey.
/// Items the design draws no glyph for yet (Activity) keep their line icon
/// as a placeholder.
pub(super) fn tile(p: Paint, key: &str, fallback: &'static Icon) -> El {
    // Each design glyph draws at its own frame (Output's is 18 pt).
    let (glyph, size) = match key {
        "nav-general" => Some(&GENERAL),
        "nav-output" => Some(&OUTPUT),
        "nav-history" => Some(&HISTORY),
        "nav-capture" => Some(&CAPTURE),
        // Annotate falls back to SCRAWL_ICON at 16 pt inside the 24 pt tile.
        "nav-annotate" => None,
        "nav-whats-new" => Some(&WHATS_NEW),
        "nav-labs" => Some(&LABS),
        "nav-meetings" => Some(&MEETINGS),
        "nav-modes" => Some(&MODES),
        "nav-voice-filter" => Some(&VOICE_FILTER),
        _ => None,
    }
    .map_or((fallback, 16.0), |glyph| (glyph, glyph.view));
    let (top, bottom) = match (key, p.k.dark) {
        ("nav-labs", _) => ("v2-purple-500", "v2-purple-700"),
        (_, true) => ("v2-grey-700", "v2-grey-800"),
        (_, false) => ("v2-grey-500", "v2-grey-700"),
    };
    let theme = rune_theme_opencode::theme(p.k.dark);
    row()
        .key("tile")
        .size(TILE, TILE)
        .center()
        .radius(p.k.radius.md)
        .linear_gradient(
            SHADE_ANGLE,
            [(0.0, theme.color(top)), (SHADE_END, theme.color(bottom))],
        )
        .child(
            el().key("sheen")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(p.k.radius.md)
                .gradient(
                    p.k.c.depth_top.alpha(DEPTH_SHEEN),
                    p.k.c.depth_top.alpha(0.0),
                )
                .a11y_hidden(),
        )
        .child(icon(glyph, size).color(p.k.c.icon_contrast))
        .a11y_hidden()
}
