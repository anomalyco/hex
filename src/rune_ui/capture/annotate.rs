//! The Annotate pane: its switch, shortcut, retention, folder, transcriber,
//! how it works, and the optional Agents section.

use rune::El;

#[cfg(target_os = "macos")]
use super::super::Pane;
use super::super::Ui;
use super::super::controls::{
    self, CardRow, Paint, folding, icon_toggle_row, managed_row, note, page,
};
use super::super::scrawl;
use super::super::sidebar::SCRAWL_ICON;
use super::fold_row;
use crate::desktop::i18n::tr;
use crate::policy::{Lock, Policy};

pub(super) fn pane(ui: &Ui, p: Paint, layer: &mut Vec<El>) -> El {
    let Some(view) = ui.platform.scrawl.as_ref() else {
        return page(p, "content");
    };
    if super::annotate_setup_shown(ui) {
        return scrawl::setup::setup(ui, p, view);
    }
    let mut content = page(p, "content");
    #[cfg(target_os = "macos")]
    if let Some(permission) = scrawl::screen_recording_row(ui, p, view) {
        content = content.child(super::options(p, vec![permission]).key("permission"));
    }
    if view.scrawl_running {
        content = content.child(scrawl::scrawl_running(p, view));
    }
    let enabled = ui.settings.capture.enabled;
    let switch = if Policy::current().locks(Lock::Annotate) {
        managed_row(p, "capture-enabled", Some(&SCRAWL_ICON), tr("Annotate"))
    } else {
        icon_toggle_row(
            p,
            "capture-enabled",
            &SCRAWL_ICON,
            tr("Annotate"),
            scrawl::description(ui, enabled).as_str(),
            enabled,
            scrawl::toggle,
        )
    };
    let mut top_rows: Vec<CardRow> = vec![
        switch.into(),
        folding(
            "capture-error-fold",
            view.enable_error.as_ref().map(|error| {
                note(
                    "capture-error",
                    &format!("{} {error}", tr("Could not update Annotate:")),
                    p.danger(),
                )
            }),
        ),
    ];
    if enabled {
        super::shortcuts::push_annotate_rows(ui, p, &mut top_rows, tr("Shortcut"));
    }
    content = content.child(super::options(p, top_rows).key("annotate"));
    if enabled {
        let mut rows: Vec<CardRow> = scrawl::after_rows(ui, p, view, layer)
            .into_iter()
            .map(Into::into)
            .collect();
        #[cfg(target_os = "macos")]
        {
            rows.push(scrawl::transcriber_row(ui, p).into());
            if !Pane::Capture.shown(ui) {
                rows.push(scrawl::recordings_row(ui, p).into());
            }
        }
        let open = ui.capture_folds.how_it_works;
        rows.push(
            fold_row(
                p,
                "annotate-how-it-works",
                tr("How it works"),
                Some(tr("3 steps")),
                open,
                |ui| ui.capture_folds.how_it_works ^= true,
            )
            .into(),
        );
        let steps = if open {
            scrawl::how_it_works_steps(p, false)
        } else {
            Vec::new()
        };
        rows.push(folding("annotate-how-it-works-steps", steps));
        content = content.child(controls::section(p, "annotations", tr("Annotations"), rows));
    }
    if enabled && ui.settings.labs.annotate_agent_install {
        content = content.child(scrawl::agents_section(ui, p));
    }
    super::super::settings_body(p, "annotate-settings-scroll", content)
}
