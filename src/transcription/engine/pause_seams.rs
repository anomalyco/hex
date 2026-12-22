//! Decodes a long dictation's pause seams again where a chunk ended in a
//! question mark.
//!
//! Each pause chunk is punctuated without the words after it, so a clause cut
//! at a pause often gains a `?` that splits one sentence ("whether the backup
//! finished? And then send me the log", #3581). Text alone cannot tell such a
//! mark from a real question, so release decodes the audio around that seam
//! again as one clip: the chunk that asks and the piece after it. Every other
//! chunk keeps its cached transcript, so one real question early in a long
//! dictation no longer decodes the whole clip again (#3719). A window whose
//! new text still ends in a question mark while a piece follows stopped
//! mid-question too, so it grows by the next piece and decodes again (#3890).
//! A chunk the detector heard speech in that decoded empty is decoded again
//! the same way, with the piece on either side of it (#4364).

use std::collections::VecDeque;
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

/// The windows to decode again at release, in order and without overlap:
/// each question-mark seam ([`seam_windows`]) and each gap, a chunk the
/// detector heard speech in that decoded empty, with the piece on either side
/// of it (the tail counts when `tail_follows`). Decoding only that stretch
/// recovers the gap's words without decoding the whole clip again (#4364).
pub(super) fn redecode_windows(prefix: &Prefix, tail_follows: bool) -> Vec<Range<usize>> {
    let pieces = prefix.texts.len() + usize::from(tail_follows);
    let gaps = prefix
        .gaps
        .iter()
        .map(|&gap| gap.saturating_sub(1)..(gap + 2).min(pieces));
    let mut windows: Vec<Range<usize>> = seam_windows(&prefix.texts, tail_follows)
        .into_iter()
        .chain(gaps)
        .collect();
    windows.sort_by_key(|window| window.start);
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(windows.len());
    for window in windows {
        match merged.last_mut() {
            Some(last) if window.start < last.end => last.end = last.end.max(window.end),
            _ => merged.push(window),
        }
    }
    merged
}

/// Grows `window` by the piece after it, merging the next queued window when
/// the two now touch. The caller only grows a window that has a piece after
/// it, and windows are queued in order without overlapping.
fn grow(window: Range<usize>, queued: &mut VecDeque<Range<usize>>) -> Range<usize> {
    let mut end = window.end + 1;
    if let Some(next) = queued.front()
        && next.start < end
    {
        end = end.max(next.end);
        queued.pop_front();
    }
    window.start..end
}

/// The window to decode instead when `window`'s new `text` still ends in a
/// question mark while one of the `pieces` follows it: its audio stopped
/// mid-question again (#3890). `None` keeps `text`; the dictation's own last
/// piece may end in a real question.
fn regrow(
    window: &Range<usize>,
    text: &str,
    pieces: usize,
    queued: &mut VecDeque<Range<usize>>,
) -> Option<Range<usize>> {
    (window.end < pieces && asks_at_seam(text)).then(|| grow(window.clone(), queued))
}

/// Whether `window` takes in the decoded tail after the `count` sealed
/// chunks, so the tail decode starts at the window's first chunk instead.
fn reaches_tail(window: &Range<usize>, count: usize) -> bool {
    window.end > count
}

/// A seam window's re-decoded text, or why release must transcribe the whole
/// clip instead: an empty result would clear words the window's chunks
/// already held, silently losing that clause.
fn seam_text(unheard: bool, text: String) -> Result<String, &'static str> {
    let text = drop_silence_phrase(unheard, text).trim().to_string();
    if text.is_empty() {
        Err("a pause seam re-decode returned no text")
    } else {
        Ok(text)
    }
}

impl Worker {
    /// Decodes each of `windows` again and returns the prefix transcripts to
    /// join and where the tail to decode now starts. A window that reaches
    /// the tail moves the tail's start back to the window's first chunk, so
    /// the tail decode hears that seam whole. A window that still ends in a
    /// question mark with a piece after it (`tail_follows` counts the tail)
    /// grows through that piece and decodes again.
    pub(super) fn redecode_seams(
        &mut self,
        prefix: Prefix,
        windows: &[Range<usize>],
        tail_follows: bool,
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
        let pieces = count + usize::from(tail_follows);
        let mut queued: VecDeque<Range<usize>> = windows.iter().cloned().collect();
        self.running.enter(cancel);
        while let Some(window) = queued.pop_front() {
            if reaches_tail(&window, count) {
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
            let text = seam_text(unheard, heard.text)?;
            if let Some(grown) = regrow(&window, &text, pieces, &mut queued) {
                queued.push_front(grown);
                continue;
            }
            texts[window.start] = text;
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

    #[test]
    // Single ranges are the queues under test.
    #[allow(clippy::single_range_in_vec_init)]
    fn a_window_that_still_asks_grows_through_the_next_piece() {
        // #3890: chunks 0..2 decoded again still ended in `?`, so the next
        // piece (here the tail at index 2) joins the window.
        let mut queued = VecDeque::new();
        assert_eq!(grow(0..2, &mut queued), 0..3);

        // Growing into the next window merges the two.
        let mut queued = VecDeque::from([2..4, 6..8]);
        assert_eq!(grow(0..2, &mut queued), 0..4);
        assert_eq!(queued, [6..8]);

        // A window that does not reach the next one leaves it queued.
        let mut queued = VecDeque::from([4..6]);
        assert_eq!(grow(0..2, &mut queued), 0..3);
        assert_eq!(queued, [4..6]);
    }

    #[test]
    // Single ranges are the queues under test.
    #[allow(clippy::single_range_in_vec_init)]
    fn only_a_redecode_that_still_asks_before_more_speech_grows() {
        let mut queued = VecDeque::new();
        // Two chunks and a tail: chunks 0..2 still ask, so the window takes
        // the tail (index 2) and the tail decode starts at chunk 0.
        let asks = "Do you think moving the chart onto the first page?";
        assert_eq!(regrow(&(0..2), asks, 3, &mut queued), Some(0..3));
        // Without a tail the window ends the dictation; its `?` is real.
        assert_eq!(regrow(&(0..2), asks, 2, &mut queued), None);
        // A grown window that reaches past the two chunks takes the tail.
        assert!(reaches_tail(&(0..3), 2));
        assert!(!reaches_tail(&(0..2), 2));
        // A window that stopped asking keeps its new text.
        let done = "Did it work? Then send the log.";
        assert_eq!(regrow(&(0..2), done, 4, &mut queued), None);

        // Growing into a queued window merges the two.
        let mut queued = VecDeque::from([2..4]);
        assert_eq!(regrow(&(0..2), "Two? Three?", 5, &mut queued), Some(0..4));
        assert!(queued.is_empty());
    }

    fn prefix(texts: &[&str], gaps: &[usize]) -> Prefix {
        Prefix {
            texts: pieces(texts),
            languages: Vec::new(),
            spans: Vec::new(),
            gaps: gaps.to_vec(),
            selection: None,
        }
    }

    /// Regression (#4364): one chunk that decoded empty made release decode
    /// the whole clip, which ran a long dictation out of GPU memory. Only the
    /// gap and the pieces beside it decode again; every other chunk stays.
    #[test]
    // Single ranges are the windows under test.
    #[allow(clippy::single_range_in_vec_init)]
    fn a_gap_decodes_again_with_only_its_neighbours() {
        let words = ["One.", "Two.", "", "Four.", "Five.", "Six."];
        assert_eq!(redecode_windows(&prefix(&words, &[2]), true), [1..4]);
        // A gap first or last takes only the neighbour it has, or the tail.
        assert_eq!(
            redecode_windows(&prefix(&["", "Two."], &[0]), false),
            [0..2]
        );
        assert_eq!(redecode_windows(&prefix(&["One.", ""], &[1]), true), [0..3]);
        assert_eq!(
            redecode_windows(&prefix(&["One.", ""], &[1]), false),
            [0..2]
        );
        // Adjacent gaps, and a gap beside a question's seam, merge.
        let both = ["One.", "", "", "Four.", "Five?", "Six.", "", "Eight."];
        assert_eq!(
            redecode_windows(&prefix(&both, &[1, 2, 6]), false),
            [0..4, 4..8]
        );
        let asks = ["One?", "", "Three.", "Four.", "Five."];
        assert_eq!(redecode_windows(&prefix(&asks, &[1]), false), [0..3]);
        // Without a gap or a question nothing decodes again.
        assert!(redecode_windows(&prefix(&["One.", "Two."], &[]), true).is_empty());
    }

    /// Regression: a seam re-decode that returned nothing once cleared the
    /// window's cached words. It now refuses the cache so release decodes the
    /// whole clip instead (#3900's silent-loss path).
    #[test]
    fn an_empty_seam_redecode_is_refused_instead_of_clearing_chunk_text() {
        assert!(seam_text(false, String::new()).is_err());
        assert!(seam_text(false, "  ".into()).is_err());
        assert_eq!(
            seam_text(false, " Is it ready? ".into()).unwrap(),
            "Is it ready?"
        );
        // A stock silence phrase is a deliberate drop for a piece the detector
        // heard nothing in; a window with cached words still refuses it.
        assert!(seam_text(true, "Thank you.".into()).is_err());
    }
}
