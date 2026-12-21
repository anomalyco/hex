//! Fixed Annotate keys: drawing with Shift and leaving drawing mode.

use super::super::{Entry, Ui};
use super::keys;

const GROUP: &str = "Annotate";

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    if !keys::annotate_on(ui) {
        return;
    }
    // Only macOS and Windows feed pointer and Shift state into a recording.
    if !keys::is_linux(ui) {
        rows.push(Entry::new(
            "shortcuts-annotate-draw-shift",
            GROUP,
            "Draw while moving the pointer",
            "Hold",
            keys::parts(&[keys::shift(ui)]),
            "shift draw ink annotate pointer move",
        ));
    }
    // X11 grabs Escape while drawing; Wayland cannot, as the Labs card notes.
    if !keys::is_linux(ui) || !ui.platform.wayland {
        rows.push(Entry::new(
            "shortcuts-annotate-leave-drawing",
            GROUP,
            "Leave drawing mode",
            "",
            keys::parts(&["Esc"]),
            "escape esc stop drawing keep recording exit ink",
        ));
    }
}
