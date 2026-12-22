//! Meetings' header under refined navigation: the drill-in Settings title
//! and back button, Escape back to Recordings, and the trailing Settings
//! button.

use super::super::{Pane, sidebar};
use super::*;

/// The pane header's title: `Meeting settings` while the refined Settings
/// subpage shows, otherwise `Meetings`.
pub(in crate::rune_ui) fn header_title(ui: &Ui, p: Paint) -> &'static str {
    if p.refined && available(ui) && ui.meetings.view == View::Settings {
        tr("Meeting settings")
    } else {
        tr("Meetings")
    }
}

/// The drill-in back button while the refined Settings subpage shows.
pub(in crate::rune_ui) fn header_back(ui: &Ui, p: Paint) -> Option<El> {
    (p.refined && available(ui) && ui.meetings.view == View::Settings).then(|| {
        sidebar::back_button(p, tr("Back to Meetings"), |ui, tx| {
            select_view(ui, View::Recordings, tx)
        })
    })
}

/// Escape on the refined Settings subpage returns to Recordings. Inline
/// renames, tag edits, and modals keep Escape to cancel themselves first.
pub(in crate::rune_ui) fn handle_escape(ui: &mut Ui, tx: &mut Tx) -> bool {
    if crate::labs::refined_navigation(&ui.settings.labs)
        && ui.pane == Pane::Meetings
        && !ui.labs_open
        && ui.modal.is_none()
        && available(ui)
        && ui.meetings.view == View::Settings
        && ui.meetings.renaming.is_none()
        && ui.meetings.tagging.is_none()
    {
        select_view(ui, View::Recordings, tx);
        return true;
    }
    false
}
