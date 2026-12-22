//! Cross-platform wiring for the unified History, its clear label, and its
//! search field. Refined navigation gates the unified pane off macOS.

use rune::El;
use rune_kit::TextInput;

use crate::desktop::i18n::tr;
use crate::rune_ui::controls::search::FilledSearch;
use crate::rune_ui::{Paint, Ui};

/// Whether History draws the unified pane: always when enabled on macOS, and
/// on Linux and Windows only behind Refined navigation.
pub(super) fn use_unified(ui: &Ui, p: Paint) -> bool {
    #[cfg(all(target_os = "macos", hex_capture))]
    {
        let _ = p;
        ui.history.unified.enabled
    }
    #[cfg(all(not(target_os = "macos"), hex_capture))]
    {
        p.refined && ui.history.unified.enabled
    }
    #[cfg(not(hex_capture))]
    {
        let _ = (ui, p);
        false
    }
}

/// Whether the window should poll unified History; off macOS this also holds
/// it off until Refined navigation turns it on.
pub(in crate::rune_ui) fn should_poll(ui: &Ui) -> bool {
    #[cfg(all(target_os = "macos", hex_capture))]
    {
        ui.history.unified.enabled
    }
    #[cfg(all(not(target_os = "macos"), hex_capture))]
    {
        crate::labs::refined_navigation(&ui.settings.labs) && ui.history.unified.enabled
    }
    #[cfg(not(hex_capture))]
    {
        let _ = ui;
        false
    }
}

/// What Clear all is called: with the unified pane showing captures too, it
/// says it clears only dictations.
pub(super) fn clear_labels(ui: &Ui) -> (&'static str, &'static str) {
    let label = if should_poll(ui) {
        tr("Clear dictation history")
    } else {
        tr("Clear all history")
    };
    (label, label)
}

/// The History list's search field: refined navigation's filled search, or
/// the existing bordered input.
pub(super) fn search_field(ui: &Ui, p: Paint) -> El {
    if p.refined {
        FilledSearch::new(
            "history-search",
            &ui.history.search,
            tr("Search history"),
            |ui| &mut ui.history.search,
        )
        .build(p)
    } else {
        TextInput::new(&ui.history.search)
            .placeholder(tr("Search history"))
            .width(None)
            .leading_icon(p.k.glyph.search)
            .on_edit(|ui: &mut Ui| &mut ui.history.search)
            .build(p.k)
            .key("history-search")
    }
}
