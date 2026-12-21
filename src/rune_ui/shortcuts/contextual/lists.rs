//! Lists, dialogs and the shortcut recorder's fixed keys.

use super::super::{Entry, Ui};
use super::keys;

const GROUP: &str = "Lists and dialogs";
const RECORDER: &str = "Recording a shortcut";

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    rows.push(Entry::new(
        "shortcuts-lists-move",
        GROUP,
        "Move selection",
        "",
        keys::parts(&["↑", "↓"]),
        "select navigate history meetings list search result sidebar arrows up down",
    ));
    rows.push(Entry::new(
        "shortcuts-lists-activate",
        GROUP,
        "Activate selection",
        "",
        keys::parts(&[keys::enter(ui), "Space"]),
        "activate open choose confirm return enter space list button",
    ));
    rows.push(Entry::new(
        "shortcuts-lists-focus-forward",
        GROUP,
        "Move focus forward",
        "",
        keys::parts(&["Tab"]),
        "focus next form dialog app picker tab",
    ));
    rows.push(Entry::new(
        "shortcuts-lists-focus-back",
        GROUP,
        "Move focus back",
        "",
        keys::parts(&[keys::shift(ui), "Tab"]),
        "focus previous back form dialog app picker shift tab",
    ));
    rows.push(Entry::new(
        "shortcuts-lists-dismiss",
        GROUP,
        "Dismiss a dialog or menu",
        "",
        keys::parts(&["Esc"]),
        "escape esc close dismiss clear sidebar search close menu back out dialog innermost",
    ));
    rows.push(Entry::new(
        "shortcuts-lists-type-jump",
        GROUP,
        "Jump to a list item by typing",
        "",
        keys::parts(&["Type text"]),
        "type to jump select list history meetings name",
    ));
    rows.push(Entry::new(
        "shortcuts-lists-search-ends",
        GROUP,
        "Jump to the first or last search result",
        "",
        keys::parts(&["Home", "End"]),
        "home end sidebar search jump first last results",
    ));

    rows.push(Entry::new(
        "shortcuts-recorder-cancel",
        RECORDER,
        "Cancel recording a shortcut",
        "",
        keys::parts(&["Esc"]),
        "escape esc cancel stop recording shortcut recorder",
    ));
    rows.push(Entry::new(
        "shortcuts-recorder-clear",
        RECORDER,
        "Clear an optional shortcut",
        "",
        keys::parts(&["Backspace", "Delete"]),
        "backspace delete erase turn off clear optional shortcut recorder",
    ));
}
