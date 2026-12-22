//! Fixture scenes with the `RefinedNavigation` dev lab enabled.

use super::{Pane, Ui, labs_with_some_on, mac_fixture, meetings};

pub(super) fn labs(ui: &mut Ui) {
    labs_with_some_on(ui);
    ui.settings.labs.refined_navigation = true;
}

pub(super) fn labs_enabled(ui: &mut Ui) {
    labs(ui);
    ui.lab_store.enabled_only = true;
}

pub(super) fn meetings(ui: &mut Ui) {
    *ui = mac_fixture();
    ui.settings.labs.refined_navigation = true;
    ui.pane = Pane::Meetings;
}

pub(super) fn meetings_settings(ui: &mut Ui) {
    meetings(ui);
    ui.meetings.view = meetings::View::Settings;
}
