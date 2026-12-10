//! Decodes a long dictation's pause seams again where a chunk ended in a
//! question mark.
//!
//! Each pause chunk is punctuated without the words after it, so a clause cut
//! at a pause often gains a `?` that splits one sentence ("whether the backup
//! finished? And then send me the log", #3581). Text alone cannot tell such a
//! mark from a real question, so release decodes the audio around that seam
//! again as one clip: the chunk that asks and the piece after it. Every other
//! chunk keeps its cached transcript, so one real question early in a long
//! dictation no longer decodes the whole clip again (#3719).

use std::ops::Range;

use transcribe_cpp::CancelToken;

use super::pause_casing::asks_at_seam;
use super::pause_chunks::{
    PauseChunkFinish, Prefix, detector_heard_nothing, drop_silence_phrase,
    transcribe_dictation_chunk, trim_leading_silence, trim_trailing_silence,
};
use super::{Worker, held};

/// The runs of pieces to decode again as one clip each, as index ranges over
/// `texts` followed by the decoded tail when `tail_follows`. A run starts at a
/// piece that ends in a question mark and has a piece after it, and ends at
/// the first following piece that does not; the dictation's own last piece may
/// end in a real question and never starts a run.
pub(super) fn seam_windows(texts: &[String], tail_follows: bool) -> Vec<Range<usize>> {
    let pieces = texts.len() + usize::from(tail_follows);
    let asks = |index: usize| {
        index + 1 < pieces && texts.get(index).is_some_and(|text| asks_at_seam(text))
    };
    let mut windows = Vec::new();
    let mut index = 0;
    while index < texts.len() {
        if !asks(index) {
            index += 1;
            continue;
        }
        let mut last = index + 1;
        while asks(last) {
            last += 1;
        }
        windows.push(index..last + 1);
        index = last + 1;
    }
    windows
}

impl Worker {
    /// Decodes each of `windows` again and returns the prefix transcripts to
    /// join and where the tail to decode now starts. A window that reaches
    /// the tail moves the tail's start back to the window's first chunk, so
    /// the tail decode hears that seam whole.
    pub(super) fn redecode_seams(
        &mut self,
        prefix: Prefix,
        windows: &[Range<usize>],
        clip: &[f32],
        finish: &PauseChunkFinish,
        cancel: &CancelToken,
    ) -> Result<(Vec<String>, usize), String> {
        let Prefix {
            mut texts,
            spans,
            selection,
            ..
        } = prefix;
        let mut tail_start = finish.sealed_end;
        let selection = selection.ok_or("the chunks' model selection was not kept")?;
        if spans.len() != texts.len() {
            return Err("the chunks' audio spans were not kept".into());
        }
        let count = texts.len();
        self.running.enter(cancel);
        for window in windows {
            if window.end > count {
                // Only the last window can reach the tail.
                tail_start = spans[window.start].start;
                texts.truncate(window.start);
                break;
            }
            let span = spans[window.start].start..spans[window.end - 1].end;
            let samples = clip
                .get(span)
                .ok_or("a chunk's audio span exceeded the clip")?
                .to_vec();
            let unheard = detector_heard_nothing(&samples);
            let samples = trim_leading_silence(trim_trailing_silence(samples));
            let Some(model) = super::reload_if_parked(&mut self.slot, &self.held) else {
                return Err("the speech model could not be reloaded".into());
            };
            let Some(held_model) = held(model, &selection) else {
                return Err("the speech model changed during capture".into());
            };
            let heard = crate::dictation::vocabulary::for_capture(&finish.screen_terms, || {
                crate::transcription::gguf_session::with_job_cancel(cancel, || {
                    transcribe_dictation_chunk(held_model, samples)
                })
            })?;
            if cancel.is_cancelled() {
                return Err("transcription was abandoned".into());
            }
            texts[window.start] = drop_silence_phrase(unheard, heard.text).trim().to_string();
            for text in &mut texts[window.start + 1..window.end] {
                text.clear();
            }
        }
        Ok((texts, tail_start))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    #[test]
    // A single window is the case under test, so each array below is one range.
    #[allow(clippy::single_range_in_vec_init)]
    fn only_the_seam_after_a_question_mark_is_decoded_again() {
        let asked = pieces(&["Can you check whether the backup finished?"]);
        // The question and the tail after it decode as one clip.
        assert_eq!(seam_windows(&asked, true), [0..2]);
        // The dictation's own last piece may end in a real question.
        assert!(seam_windows(&asked, false).is_empty());

        // An early question leaves every later chunk cached.
        let early = pieces(&["Did it work?", "Then send the log.", "And close it."]);
        assert_eq!(seam_windows(&early, true), [0..2]);
        assert_eq!(seam_windows(&early, false), [0..2]);

        let middle = pieces(&["make exports faster?", "for files like this."]);
        assert_eq!(seam_windows(&middle, false), [0..2]);

        // Consecutive questions merge into one run; separate ones stay apart.
        let chained = pieces(&["One?", "Two?", "three.", "Four.", "Five？", "six."]);
        assert_eq!(seam_windows(&chained, false), [0..3, 4..6]);
        let to_tail = pieces(&["One.", "Two?", "Three?"]);
        assert_eq!(seam_windows(&to_tail, true), [1..4]);
        assert_eq!(seam_windows(&to_tail, false), [1..3]);

        let plain = pieces(&["we should probably do", "onboarding audits."]);
        assert!(seam_windows(&plain, true).is_empty());
        assert!(seam_windows(&[], true).is_empty());
    }
}
