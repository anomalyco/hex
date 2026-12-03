//! How long one dictation waits for v2's answer before it pastes as heard.
//!
//! A warm run over one window takes about 15 ms, but Core ML on a Mac that
//! just woke, or a CPU shared with the speech model, can take ten times that.
//! v1's 150 ms (the iPhone app's budget) left v2 pasting raw text for about 1
//! in 20 dictations, most of them long. So v2 waits [`WARM`] for its first
//! window and [`PER_WINDOW`] for each further one, never more than
//! [`LOADING`]: a wedged model still gives the dictation back within a second.

use std::time::Duration;

use super::super::words::Words;

/// The wait for a warm model's first window, with room for a cold wake.
pub(super) const WARM: Duration = Duration::from_millis(350);
/// The added wait for each further window of a long line.
pub(super) const PER_WINDOW: Duration = Duration::from_millis(250);
/// The wait for a model still loading (about 30 ms Core ML / ~85 ms ONNX plus
/// its warm-up run, with room), and the most any dictation waits.
pub(super) const LOADING: Duration = Duration::from_millis(1_000);
/// Conservative window estimate, including overlap: 512 tokens on Core ML,
/// 256 on Tract. Unusually long words still fail open at the overall deadline.
const WORDS_PER_WINDOW: usize = if cfg!(target_os = "macos") { 300 } else { 140 };

/// One dictation's wait.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Budget {
    /// A loaded model, given time for this many words' windows.
    Warm(Duration),
    /// A model still loading: the load and warm-up run, then the answer.
    Loading,
}

impl Budget {
    /// The wait for `text`, whose lines are read one at a time in windows.
    pub(super) fn for_text(text: &str, loaded: bool) -> Self {
        if !loaded {
            return Self::Loading;
        }
        let windows: u32 = text
            .split('\n')
            .map(|line| Words::new(line).len().div_ceil(WORDS_PER_WINDOW))
            .map(|windows| u32::try_from(windows).unwrap_or(u32::MAX))
            .fold(0, u32::saturating_add);
        let extra = PER_WINDOW.saturating_mul(windows.saturating_sub(1));
        Self::Warm(WARM.saturating_add(extra).min(LOADING))
    }

    pub(super) fn duration(self) -> Duration {
        match self {
            Self::Warm(wait) => wait,
            Self::Loading => LOADING,
        }
    }

    /// What History says when the answer was not there in time.
    pub(super) fn late(self) -> String {
        match self {
            Self::Warm(wait) => format!("the cleanup took longer than {} ms", wait.as_millis()),
            Self::Loading => format!(
                "the cleanup model was still loading after {} ms",
                LOADING.as_millis()
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(count: usize) -> String {
        vec!["word"; count].join(" ")
    }

    #[test]
    fn a_short_dictation_waits_the_warm_budget_and_a_loading_model_a_second() {
        assert_eq!(Budget::for_text("um so we ship", true), Budget::Warm(WARM));
        assert_eq!(Budget::for_text("", true), Budget::Warm(WARM));
        assert_eq!(Budget::for_text("um so we ship", false), Budget::Loading);
        assert_eq!(Budget::Loading.duration(), LOADING);
        assert_eq!(
            Budget::Warm(WARM).late(),
            "the cleanup took longer than 350 ms"
        );
        assert_eq!(
            Budget::Loading.late(),
            "the cleanup model was still loading after 1000 ms"
        );
    }

    #[test]
    fn each_further_window_adds_headroom_and_a_wedged_model_still_bails_within_a_second() {
        assert_eq!(
            Budget::for_text(&words(WORDS_PER_WINDOW), true),
            Budget::Warm(WARM)
        );
        assert_eq!(
            Budget::for_text(&words(WORDS_PER_WINDOW + 1), true),
            Budget::Warm(WARM + PER_WINDOW)
        );
        // Lines are read on their own: two short lines are two windows.
        assert_eq!(
            Budget::for_text("first line\n\nsecond line", true),
            Budget::Warm(WARM + PER_WINDOW)
        );
        assert_eq!(
            Budget::for_text(&words(2 * WORDS_PER_WINDOW), true).duration(),
            Duration::from_millis(600)
        );
        // However long the dictation, the wait never passes the loading cap.
        assert_eq!(
            Budget::for_text(&words(100_000), true),
            Budget::Warm(LOADING)
        );
    }
}
