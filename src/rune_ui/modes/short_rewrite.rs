//! The Modes editor's short-dictation row (Labs › Paste short dictations
//! fast): a mode that rewrites may paste dictations under a word count
//! right away, without waiting on OpenCode (#3206).

use rune::El;

use super::super::Ui;
use super::super::controls::{Paint, segmented, setting_row};
use super::{mode, update_mode};
use crate::desktop::i18n::tr;
use crate::labs::Feature;

/// The cutoffs offered, in words; 0 is Off and always rewrites.
const CUTOFFS: [u32; 5] = [0, 10, 20, 30, 50];

/// The row while the lab is on and the mode's rewrite is on.
pub(super) fn row(ui: &Ui, p: Paint) -> Option<El> {
    if !Feature::SkipShortRewrites.on(&ui.settings) {
        return None;
    }
    let saved = mode(&ui.settings, ui.modes.selected)?
        .post_processing
        .skip_under_words;
    let cutoffs = cutoffs(saved);
    let labels: Vec<String> = cutoffs
        .iter()
        .map(|&words| match words {
            0 => tr("Off").to_string(),
            words => words.to_string(),
        })
        .collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = cutoffs.iter().position(|&words| words == saved)?;
    Some(setting_row(
        p,
        "skip-short-rewrites",
        tr("Skip for short dictations"),
        Some(tr(
            "Words. Shorter dictations paste right away, without the rewrite.",
        )),
        segmented(
            p,
            "cutoff",
            tr("Skip for short dictations"),
            &labels,
            selected,
            move |ui, index| {
                let words = cutoffs[index];
                update_mode(ui, |mode| mode.post_processing.skip_under_words = words);
            },
        ),
    ))
}

/// The offered cutoffs, with a saved one set elsewhere (`hex settings`) kept
/// in order among them so the control still shows it.
fn cutoffs(saved: u32) -> Vec<u32> {
    let mut cutoffs = CUTOFFS.to_vec();
    if !cutoffs.contains(&saved) {
        cutoffs.push(saved);
        cutoffs.sort_unstable();
    }
    cutoffs
}

#[cfg(test)]
mod tests {
    use super::cutoffs;

    #[test]
    fn a_saved_cutoff_outside_the_choices_still_shows() {
        assert_eq!(cutoffs(30), [0, 10, 20, 30, 50]);
        assert_eq!(cutoffs(25), [0, 10, 20, 25, 30, 50]);
    }
}
