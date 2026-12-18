//! A read-only reference shared by the Shortcuts pane and settings search.

use super::Ui;
use crate::labs::Feature;

mod configurable;
mod contextual;
mod page;
mod row;
mod search;

pub(super) use page::{on_key, pane};
pub(super) use search::matches;

pub(super) struct Entry {
    pub(super) id: &'static str,
    pub(super) group: &'static str,
    pub(super) action: &'static str,
    pub(super) gesture: &'static str,
    pub(super) keys: Vec<String>,
    pub(super) aliases: &'static str,
}

impl Entry {
    pub(super) fn new(
        id: &'static str,
        group: &'static str,
        action: &'static str,
        gesture: &'static str,
        keys: Vec<String>,
        aliases: &'static str,
    ) -> Self {
        Self {
            id,
            group,
            action,
            gesture,
            keys,
            aliases,
        }
    }
}

pub(super) fn available(ui: &Ui) -> bool {
    Feature::NewSettingsWindow.saved_on(&ui.settings)
        && Feature::KeyboardShortcuts.saved_on(&ui.settings)
}

const GROUPS: &[&str] = &[
    "Dictation",
    "Paste and recover text",
    "Annotate",
    "Meetings",
    "Meeting capsule",
    "Screenshots",
    "Screen recording",
    "Screenshot picker and recording toolbar",
    "Screenshot thumbnails, history and pinned images",
    "Screenshot editor",
    "Paste Last picker",
    "Sending an annotation",
    "In Hex",
    "Lists and dialogs",
    "Recording a shortcut",
];

pub(super) fn entries(ui: &Ui) -> Vec<Entry> {
    let mut rows = Vec::new();
    if available(ui) {
        configurable::append(ui, &mut rows);
        contextual::append(ui, &mut rows);
        rows.sort_by_key(|entry| {
            GROUPS
                .iter()
                .position(|group| *group == entry.group)
                .unwrap_or(GROUPS.len())
        });
    }
    rows
}
