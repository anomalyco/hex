//! Meeting editing keys and the meeting capsule.

use super::super::{Entry, Ui};
use super::keys;

const GROUP: &str = "Meetings";
const CAPSULE: &str = "Meeting capsule";

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    if !keys::meetings_available(ui) {
        return;
    }
    rows.push(Entry::new(
        "shortcuts-meeting-save",
        GROUP,
        "Save a meeting name or tag",
        "",
        keys::parts(&[keys::enter(ui)]),
        "return enter submit rename title tag",
    ));
    rows.push(Entry::new(
        "shortcuts-meeting-cancel-edit",
        GROUP,
        "Cancel editing",
        "",
        keys::parts(&["Esc"]),
        "escape esc cancel rename tag delete confirmation transcript selection",
    ));
    rows.push(Entry::new(
        "shortcuts-meeting-capsule-focus",
        CAPSULE,
        "Move focus to the meeting capsule controls",
        "",
        keys::parts(&["Tab"]),
        "meeting capsule focus controls next tab",
    ));
    rows.push(Entry::new(
        "shortcuts-meeting-capsule-activate",
        CAPSULE,
        "Activate the focused meeting capsule control",
        "",
        keys::parts(&["Space"]),
        "meeting capsule space activate press button",
    ));
    rows.push(Entry::new(
        "shortcuts-meeting-capsule-drag",
        CAPSULE,
        "Cancel a meeting capsule drag",
        "",
        keys::parts(&["Esc"]),
        "meeting capsule escape esc cancel drag placement",
    ));
}
