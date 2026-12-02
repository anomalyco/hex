//! The Modes editor's Rewrite as a prompt row (Labs › Rewrite as a prompt,
//! macOS): a mode may have its dictations restructured into a short prompt
//! for a coding agent on this Mac. A mode takes one on-device pass, so
//! turning this on turns the mode's Neutral voice off.

use rune::El;

use super::super::Ui;
use super::super::controls::{Paint, toggle_row};
use super::{mode, update_mode};
use crate::desktop::i18n::tr;
use crate::labs::Feature;

/// The row while the lab is on, macOS has it, and no organization's lock
/// holds it off.
pub(super) fn row(ui: &Ui, p: Paint) -> Option<El> {
    if !Feature::PromptRewrite.on_this_os()
        || !Feature::PromptRewrite.on(&ui.settings)
        || Feature::PromptRewrite.managed().is_some()
    {
        return None;
    }
    let enabled = mode(&ui.settings, ui.modes.selected)?.prompt_rewrite;
    Some(toggle_row(
        p,
        "prompt-rewrite",
        tr("Rewrite as a prompt"),
        Some(tr(
            "Turns what you say into a short prompt on this Mac, instead of any other rewrite.",
        )),
        enabled,
        |ui: &mut Ui| {
            let Some(current) = mode(&ui.settings, ui.modes.selected) else {
                return;
            };
            let enabled = !current.prompt_rewrite;
            update_mode(ui, |mode| {
                mode.prompt_rewrite = enabled;
                if enabled {
                    mode.neutral_voice = false;
                }
            });
        },
    ))
}
