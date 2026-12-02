//! Labs › Meeting radar's compact Watch terms row in Meetings › Settings.

use rune::{El, TextEdit};
use rune_kit::TextInput;

use super::super::Ui;
use super::super::controls::{Paint, icon_row};
use super::super::icons;
use crate::desktop::i18n::tr;
use crate::meeting::radar::{format_terms_input, parse_terms_input};

const TERMS_INPUT_WIDTH: f32 = 200.0;

#[derive(Default)]
pub(in crate::rune_ui) struct RadarTermsDraft {
    pub(in crate::rune_ui) edit: TextEdit,
    synced: bool,
}

impl RadarTermsDraft {
    #[cfg(test)]
    pub(in crate::rune_ui) fn new(terms: &[String]) -> Self {
        Self {
            edit: TextEdit::new(format_terms_input(terms)),
            synced: true,
        }
    }

    pub(in crate::rune_ui) fn sync(&mut self, terms: &[String]) {
        self.edit = TextEdit::new(format_terms_input(terms));
        self.synced = true;
    }

    pub(in crate::rune_ui) fn rebase(&mut self, before: &[String], after: &[String]) {
        if !self.synced || parse_terms_input(&self.edit.text) == *before {
            self.sync(after);
        }
    }

    pub(in crate::rune_ui) fn project(&self) -> Option<Vec<String>> {
        self.synced.then(|| parse_terms_input(&self.edit.text))
    }

    pub(in crate::rune_ui) fn dirty(&self, saved: &[String]) -> bool {
        self.synced && parse_terms_input(&self.edit.text) != *saved
    }
}

pub(in crate::rune_ui) fn row(ui: &Ui, p: Paint) -> El {
    let input = TextInput::new(&ui.meetings.radar_terms.edit)
        .label(tr("Watch terms"))
        .placeholder(tr("Alex, Phoenix"))
        .width(Some(TERMS_INPUT_WIDTH))
        .on_edit(|ui: &mut Ui| {
            ui.meetings.radar_terms.synced = true;
            &mut ui.meetings.radar_terms.edit
        })
        .build(p.k)
        .key("meeting-radar-terms");
    icon_row(
        p,
        "meeting-radar-terms-row",
        &icons::BELL,
        tr("Watch terms"),
        Some(tr(
            "Comma-separated names or topics to alert on in remote speech",
        )),
        input,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::AppSettings;
    use crate::rune_ui::{Pane, SCENES, Service, offscreen, view};
    use rune::Env;
    use rune::text::TextSystem;

    #[test]
    fn radar_terms_draft_syncs_projects_and_rebases_cleanly() {
        let saved = vec!["Alex".to_owned(), "Phoenix".to_owned()];
        let mut draft = RadarTermsDraft::new(&saved);
        assert_eq!(draft.edit.text, "Alex, Phoenix");
        assert!(!draft.dirty(&saved));
        assert_eq!(draft.project(), Some(saved.clone()));

        draft.edit = TextEdit::new("Sam,  Phoenix , sam");
        assert!(draft.dirty(&saved));
        assert_eq!(
            draft.project(),
            Some(vec!["Sam".to_owned(), "Phoenix".to_owned()])
        );

        // External save while dirty preserves user's unsaved typing.
        let external = vec!["Jordan".to_owned()];
        draft.rebase(&saved, &external);
        assert_eq!(draft.edit.text, "Sam,  Phoenix , sam");

        // Once committed, rebase normalizes the field.
        let committed = vec!["Sam".to_owned(), "Phoenix".to_owned()];
        draft.rebase(&committed, &committed);
        assert_eq!(draft.edit.text, "Sam, Phoenix");
        assert!(!draft.dirty(&committed));
    }

    #[test]
    fn meetings_settings_shows_watch_terms_row_only_when_lab_is_on() {
        let mut ui = Ui::with(AppSettings::default(), Service::Fixture(Vec::new()));
        SCENES
            .iter()
            .find(|(name, _)| *name == "meetings-settings")
            .unwrap()
            .1(&mut ui);
        ui.pane = Pane::Meetings;
        let text = TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = offscreen::runtime(ui, view, (980.0, 760.0), Env::new(true, 2.0), text);
        rt.settle_all();
        rt.frame(0.0);
        assert!(
            rt.find("meeting-radar-terms").is_none(),
            "Watch terms row stays hidden while Labs › Meeting radar is off"
        );

        rt.update(|ui, _| {
            ui.settings.labs.meeting_radar = true;
            ui.settings.labs.meeting_radar_terms = vec!["Alex".into(), "Phoenix".into()];
            ui.meetings
                .radar_terms
                .sync(&ui.settings.labs.meeting_radar_terms);
        });
        rt.settle_all();
        rt.frame(0.0);
        assert!(
            rt.find("meeting-radar-terms").is_some(),
            "Watch terms row renders in Meetings › Settings when Lab is on"
        );
    }
}
