//! Keys on a finished Annotate capsule while choosing a session to send to.

use super::super::{Entry, Ui};
use super::keys;
use crate::labs::Feature;

const GROUP: &str = "Sending an annotation";

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    // The compact suggestions and their keys ship on macOS and Windows.
    if !keys::annotate_on(ui) || keys::is_linux(ui) {
        return;
    }
    let annotate = keys::annotate_keys(ui);
    rows.push(Entry::new(
        "shortcuts-send-search",
        GROUP,
        "Search sessions from suggestions",
        "Tap again",
        annotate.clone(),
        "send to open list session search compact suggestions annotate again type",
    ));
    rows.push(Entry::new(
        "shortcuts-send-select",
        GROUP,
        "Select a destination",
        "",
        keys::parts(&["↑", "↓"]),
        "choose move result session destination up down arrows",
    ));
    rows.push(Entry::new(
        "shortcuts-send-send",
        GROUP,
        "Send",
        "",
        keys::parts(&[keys::enter(ui)]),
        "return enter choose send session",
    ));
    rows.push(Entry::new(
        "shortcuts-send-remember",
        GROUP,
        "Send and remember this site",
        "",
        keys::parts(&[keys::shift(ui), keys::enter(ui)]),
        "always shift return enter remember site rule destination",
    ));
    rows.push(Entry::new(
        "shortcuts-send-back",
        GROUP,
        "Return to suggestions or close",
        "",
        keys::parts(&["Esc"]),
        "escape esc back fold list close popover search suggestions",
    ));
    if keys::is_mac(ui) && keys::lab_on(ui, Feature::AnnotateShortcutPastes) {
        rows.push(Entry::new(
            "shortcuts-send-paste",
            GROUP,
            "Paste when the capsule shows Paste",
            "Tap again",
            annotate,
            "shortcut pastes capture paste capsule annotate again clipboard",
        ));
    }
    if keys::is_mac(ui) && keys::lab_on(ui, Feature::AnnotateArrowSuggestions) {
        rows.push(Entry::new(
            "shortcuts-send-arrows",
            GROUP,
            "Choose directly from suggestions",
            "",
            keys::parts(&["↑", "↓"]),
            "arrow keys pick a session suggestions direct return shift return enter esc fold",
        ));
    }
}
