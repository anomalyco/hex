//! The Mac Paste Last picker's keys while it stays open.

use super::super::{Entry, Ui};
use super::keys;

const GROUP: &str = "Paste Last picker";

pub(super) fn append(ui: &Ui, rows: &mut Vec<Entry>) {
    // The picker only exists in macOS capture builds, held from Paste Last.
    if !keys::is_mac(ui) || ui.settings.paste_last_hotkey.is_none() {
        return;
    }
    rows.extend([
        Entry::new(
            "shortcuts-paste-last-select",
            GROUP,
            "Select a dictation",
            "",
            keys::parts(&["↑", "↓"]),
            "choose move previous next up down arrows cycle paste last",
        ),
        Entry::new(
            "shortcuts-paste-last-paste",
            GROUP,
            "Paste selection",
            "",
            keys::parts(&["Return"]),
            "return enter paste choose",
        ),
        Entry::new(
            "shortcuts-paste-last-position",
            GROUP,
            "Paste by position with search empty",
            "",
            keys::parts(&["1–9"]),
            "paste position number digit quick 1 9 search empty",
        ),
        Entry::new(
            "shortcuts-paste-last-scope",
            GROUP,
            "Switch search scope",
            "",
            keys::parts(&["←", "→"]),
            "filter scope all dictations captures previous next left right",
        ),
        Entry::new(
            "shortcuts-paste-last-erase",
            GROUP,
            "Remove a character",
            "",
            keys::parts(&["Backspace"]),
            "erase delete search type filter backspace",
        ),
        Entry::new(
            "shortcuts-paste-last-raw",
            GROUP,
            "Switch between processed and raw text",
            "",
            keys::parts(&["Tab"]),
            "raw transcript processed cleaned tab",
        ),
        Entry::new(
            "shortcuts-paste-last-copy",
            GROUP,
            "Copy and close",
            "",
            keys::parts(&["⌘", "C"]),
            "copy clipboard close command c",
        ),
        Entry::new(
            "shortcuts-paste-last-clear",
            GROUP,
            "Clear search, then close",
            "",
            keys::parts(&["Esc"]),
            "escape esc clear search cancel close",
        ),
    ]);
}
