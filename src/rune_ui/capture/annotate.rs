//! The Annotate section of the unified Capture settings pane.

use rune::El;

use super::super::Ui;
use super::super::controls::{self, CardRow, Paint, folding, icon_toggle_row, managed_row, note};
use super::super::platform::ScrawlView;
use super::super::scrawl;
use super::super::sidebar::SCRAWL_ICON;
use super::fold_row;
use crate::desktop::i18n::tr;
use crate::policy::{Lock, Policy};

pub(super) fn section(ui: &Ui, p: Paint, view: &ScrawlView, layer: &mut Vec<El>) -> El {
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
    let mut rows: Vec<CardRow> = vec![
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
        rows.extend(
            scrawl::after_rows(ui, p, view, layer)
                .into_iter()
                .map(Into::into),
        );
        #[cfg(target_os = "macos")]
        rows.push(scrawl::transcriber_row(ui, p).into());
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
    }
    controls::section(p, "annotate", tr("Annotate"), rows)
}
