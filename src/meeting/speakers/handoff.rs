//! Splitting clean two-speaker handoffs on native word timestamps and keeping
//! sentence-seam / trailing-tail turns that belong to a single speaker.
//!
//! `resolve` works on a flat stream of word intervals without knowing where
//! transcription ended one sentence or preserved exact word pauses. This
//! module brings those boundaries back before `name_lines` assigns speakers:
//! - When Parakeet gave native word timings for an entry that crosses a
//!   two-speaker `A -> B` handover (`90.9%` of handoff entries), it snaps the
//!   cut to the inter-word pause or clause mark nearest the calibrated floor
//!   switch and emits two `TranscriptEntry` lines.
//! - When transcription already ended `A`'s sentence with `.?!` and `B` began
//!   within `300 ms`, `SteadyWindow`'s `+-750 ms` margin across that sentence
//!   seam no longer discards both complete sentences.
//! - When a single speaker's entry spills its final words into `State::Tail`
//!   before `>= 400 ms` of remote silence, those trailing words stay theirs.
//! - Same-speaker `A -> Them -> A` gaps are never bridged here, because short
//!   backchannels by a second person inside `A`'s floor stay `Them` without
//!   acoustic verification.

use super::calibrate::Calibration;
#[cfg(test)]
use super::evidence::Evidence;
use super::evidence::{Interval, ParticipantKey};
use super::floor::{Floor, POLL_MS, Roster, State};
use super::prepared::PreparedEvidence;
use super::resolve::{
    Attribution, CONTINUOUS_GAP_MS, STEADY_MARGIN_MS, Said, Strictness, TAIL_SILENCE_MS, Why,
    WhyNot, each_word_prepared,
};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Bonus (in ms) favoring a clause/sentence punctuation mark at a handoff cut.
const PUNCT_CUT_BONUS_MS: i64 = 250;

struct RemoteLine {
    entry_index: usize,
    entry: TranscriptEntry,
    intervals: Vec<Interval>,
    native_words: Option<Vec<WordTiming>>,
    said: Vec<Said>,
}

/// Resolves remote speech with native word timings when available, splits
/// clean two-speaker handoff entries, and returns the updated transcript
/// entries alongside their span attributions.
#[cfg(test)]
pub(super) fn resolve_entries(
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    evidence: &[Evidence],
    calibration: Calibration,
) -> (Vec<TranscriptEntry>, Vec<Attribution>) {
    let mut prepared = PreparedEvidence::from_slice(evidence);
    let (out_entries, _, attributions) =
        resolve_entries_prepared(entries, entry_words, &mut prepared, calibration);
    (out_entries, attributions)
}

pub(super) fn resolve_entries_prepared(
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    prepared: &mut PreparedEvidence,
    calibration: Calibration,
) -> (Vec<TranscriptEntry>, Vec<Vec<WordTiming>>, Vec<Attribution>) {
    let mut remote_lines = Vec::new();
    let mut flat_intervals = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.source != MeetingSource::System {
            continue;
        }
        let native_words = entry_words
            .get(index)
            .filter(|words| !words.is_empty())
            .cloned();
        let intervals = match &native_words {
            Some(words) => words
                .iter()
                .map(|word| Interval::new(word.start_ms, word.end_ms))
                .collect(),
            None => proportional_intervals(entry),
        };
        flat_intervals.extend_from_slice(&intervals);
        remote_lines.push(RemoteLine {
            entry_index: index,
            entry: entry.clone(),
            intervals,
            native_words,
            said: Vec::new(),
        });
    }

    let flat_said = each_word_prepared(
        &flat_intervals,
        prepared,
        calibration,
        Strictness::default(),
    );
    let mut cursor = 0;
    for line in &mut remote_lines {
        let len = line.intervals.len();
        line.said
            .extend_from_slice(&flat_said[cursor..cursor + len]);
        cursor += len;
    }

    let use_floors = calibration
        .timing()
        .filter(|_| prepared.roster.only_remote().is_none());
    if let Some(timing) = use_floors {
        let roster = prepared.roster.clone();
        let trim_ms = timing.release_tail_ms.saturating_sub(POLL_MS);
        let (heard, raw_heard, _, _) = prepared.heard_pair(timing.onset_lag_ms, trim_ms);
        refine_remote_lines(&mut remote_lines, heard, raw_heard, &roster);
        return rebuild_entries_and_attributions(entries, remote_lines, Some((heard, raw_heard)));
    }

    rebuild_entries_and_attributions(entries, remote_lines, None)
}

fn refine_remote_lines(
    lines: &mut [RemoteLine],
    heard: &Floor,
    raw_heard: &Floor,
    roster: &Roster,
) {
    for index in 0..lines.len().saturating_sub(1) {
        let (head, tail) = lines.split_at_mut(index + 1);
        preserve_sentence_seam(&mut head[index], &mut tail[0], heard);
    }

    for index in 0..lines.len() {
        let silence_before = index.checked_sub(1).map_or(u64::MAX, |prev| {
            lines[index]
                .entry
                .start_ms
                .saturating_sub(lines[prev].entry.end_ms)
        });
        let silence_after = lines.get(index + 1).map_or(u64::MAX, |next| {
            next.entry
                .start_ms
                .saturating_sub(lines[index].entry.end_ms)
        });
        preserve_entry_tail(
            &mut lines[index],
            heard,
            raw_heard,
            roster,
            (silence_before, silence_after),
        );
    }
}

fn is_corrected(said: Said) -> bool {
    matches!(
        said,
        Said::By(_, Why::Corrected) | Said::ByNobody(WhyNot::Corrected)
    )
}

fn unique_speakers(said: &[Said]) -> Vec<ParticipantKey> {
    let mut out = Vec::new();
    for item in said {
        if let Said::By(who, _) = item
            && !out.contains(who)
        {
            out.push(*who);
        }
    }
    out
}

type SplitHalf = (TranscriptEntry, Vec<WordTiming>, Vec<(Interval, Said)>);

fn strip_closing_quotes(text: &str) -> &str {
    text.trim_end_matches(['"', '\'', ')', ']'])
}

fn ends_sentence(text: &str) -> bool {
    strip_closing_quotes(text).ends_with(['.', '?', '!', '。', '？', '！'])
}

fn preserve_sentence_seam(left: &mut RemoteLine, right: &mut RemoteLine, heard: &Floor) {
    if right.entry.start_ms.saturating_sub(left.entry.end_ms) >= CONTINUOUS_GAP_MS
        || !ends_sentence(&left.entry.text)
    {
        return;
    }
    let seam_ms = left.entry.end_ms / 2 + right.entry.start_ms / 2;
    let seam_from = seam_ms.saturating_sub(STEADY_MARGIN_MS);
    let seam_to = seam_ms + STEADY_MARGIN_MS;

    if !left.said.iter().copied().any(is_corrected)
        && let [a] = unique_speakers(&left.said).as_slice()
    {
        let handed_off = heard.within(seam_from, seam_to).any(|state| {
            matches!(state, State::Handover(from, to) if from == *a && to != *a)
                || state == State::Tail(*a)
        });
        let core_to = left
            .entry
            .end_ms
            .saturating_sub(POLL_MS)
            .max(left.entry.start_ms);
        let core_clean = !heard
            .within(left.entry.start_ms, core_to)
            .any(|state| state.against(*a));
        let words_clean = left.intervals.iter().zip(&left.said).all(|(word, said)| {
            let mid = word.middle_ms();
            matches!(said, Said::By(who, _) if *who == *a)
                || (*said == Said::ByNobody(WhyNot::FloorChanged)
                    && left.entry.end_ms.saturating_sub(mid) <= STEADY_MARGIN_MS + POLL_MS)
        });
        if handed_off && core_clean && words_clean {
            left.said.fill(Said::By(*a, Why::HeldFloor));
        }
    }

    if !right.said.iter().copied().any(is_corrected)
        && let [b] = unique_speakers(&right.said).as_slice()
    {
        let took_floor = heard.within(seam_from, seam_to).any(|state| {
            matches!(state, State::Handover(from, to) if to == *b && from != *b)
                || state == State::Onset(*b)
        });
        let core_from = (right.entry.start_ms + POLL_MS).min(right.entry.end_ms);
        let core_clean = !heard
            .within(core_from, right.entry.end_ms)
            .any(|state| state.against(*b));
        let words_clean = right.intervals.iter().zip(&right.said).all(|(word, said)| {
            let mid = word.middle_ms();
            matches!(said, Said::By(who, _) if *who == *b)
                || (matches!(
                    said,
                    Said::ByNobody(WhyNot::FloorChanged | WhyNot::NobodyHeldFloor)
                ) && mid.saturating_sub(right.entry.start_ms) <= STEADY_MARGIN_MS + POLL_MS)
        });
        if took_floor && core_clean && words_clean {
            right.said.fill(Said::By(*b, Why::HeldFloor));
        }
    }
}

fn preserve_entry_tail(
    line: &mut RemoteLine,
    heard: &Floor,
    raw_heard: &Floor,
    roster: &Roster,
    (silence_before_ms, silence_after_ms): (u64, u64),
) {
    if line.said.iter().copied().any(is_corrected) {
        return;
    }
    let speakers = unique_speakers(&line.said);
    let (from_ms, to_ms) = (line.entry.start_ms, line.entry.end_ms);

    if speakers.is_empty() {
        if let Some(who) = super::resolve::short_solo_holder(
            heard,
            raw_heard,
            roster,
            (from_ms, to_ms),
            (silence_before_ms, silence_after_ms),
        ) {
            line.said.fill(Said::By(who, Why::HeldFloor));
        }
        return;
    }

    if silence_after_ms < TAIL_SILENCE_MS {
        return;
    }
    let [who] = speakers.as_slice() else {
        return;
    };
    if heard
        .within(from_ms, to_ms)
        .any(|state| state.against(*who))
    {
        return;
    }
    let Some(first_by) = line
        .said
        .iter()
        .position(|said| matches!(said, Said::By(other, _) if *other == *who))
    else {
        return;
    };
    let last_by = line
        .said
        .iter()
        .rposition(|said| matches!(said, Said::By(other, _) if *other == *who))
        .unwrap_or(first_by);
    let first_mid = line.intervals[first_by].middle_ms();
    let all_theirs =
        line.intervals
            .iter()
            .zip(&line.said)
            .enumerate()
            .all(|(index, (word, said))| {
                if matches!(said, Said::By(other, _) if *other == *who) {
                    return true;
                }
                let mid = word.middle_ms();
                let state = heard.at(mid);
                (index > last_by && state == State::Tail(*who))
                    || (index < first_by
                        && state == State::Nobody
                        && first_mid.saturating_sub(mid) <= POLL_MS)
            });
    if all_theirs {
        line.said.fill(Said::By(*who, Why::HeldFloor));
    }
}

/// Attempts to split a native-word-timed remote line across a clean two-speaker
/// `A -> B` handover. Returns `None` when the line should stay one entry.
fn try_split_handoff(
    line: &RemoteLine,
    floors: Option<(&Floor, &Floor)>,
    silence_after_ms: u64,
) -> Option<[SplitHalf; 2]> {
    let (heard, raw_heard) = floors?;
    let words = line.native_words.as_deref()?;
    if words.len() < 2 || line.said.iter().copied().any(is_corrected) {
        return None;
    }
    let assigned = unique_speakers(&line.said);
    if assigned.len() == 1 && line.said.iter().all(|s| matches!(s, Said::By(..))) {
        return None;
    }

    let (from_ms, to_ms) = (
        line.entry.start_ms,
        line.entry.end_ms.max(line.entry.start_ms),
    );
    let mut order: Vec<ParticipantKey> = Vec::new();
    let push_who = |order: &mut Vec<ParticipantKey>, who: ParticipantKey| {
        if order.last() != Some(&who) {
            order.push(who);
        }
    };
    for (start, end, state) in raw_heard.stretches_within(from_ms, to_ms) {
        if start >= to_ms as i64 || end <= from_ms as i64 {
            continue;
        }
        match state {
            State::Unknown(_) => return None,
            State::Held(who) | State::Onset(who) | State::Tail(who) => push_who(&mut order, who),
            State::Handover(from, to) => {
                push_who(&mut order, from);
                push_who(&mut order, to);
            }
            State::Nobody => {}
        }
    }
    let [first_speaker, second_speaker] = order.as_slice() else {
        return None;
    };
    if first_speaker == second_speaker {
        return None;
    }
    // Never contradict any word already attributed by SteadyWindow.
    for item in &line.said {
        if let Said::By(who, _) = item
            && *who != *first_speaker
            && *who != *second_speaker
        {
            return None;
        }
    }
    let guard_from = from_ms.saturating_sub(POLL_MS);
    let guard_to = to_ms + POLL_MS;
    let third_speaker = |state: State| match state {
        State::Held(other) | State::Onset(other) | State::Tail(other) => {
            other != *first_speaker && other != *second_speaker
        }
        State::Handover(from, to) => {
            (from != *first_speaker && from != *second_speaker)
                || (to != *first_speaker && to != *second_speaker)
        }
        State::Nobody | State::Unknown(_) => false,
    };
    if heard.within(guard_from, guard_to).any(third_speaker) {
        return None;
    }

    let held_end = |floor: &Floor, who: ParticipantKey| {
        floor
            .stretches_within(guard_from, to_ms)
            .filter(|(_, _, st)| *st == State::Held(who))
            .map(|(_, e, _)| e)
            .max()
    };
    let held_start = |floor: &Floor, who: ParticipantKey, after: i64| {
        floor
            .stretches_within(from_ms, guard_to)
            .filter(|(_, e, st)| *st == State::Held(who) && *e > after)
            .map(|(s, _, _)| s)
            .min()
    };

    // Both speakers must genuinely hold the floor (>= 2 consecutive polls) on raw_heard.
    let raw_a_end = held_end(raw_heard, *first_speaker)?;
    let raw_b_start = held_start(raw_heard, *second_speaker, raw_a_end - POLL_MS as i64)?;
    // On the trimmed floor, at least one speaker holds inside the entry or silence follows B.
    let a_end = held_end(heard, *first_speaker).unwrap_or(raw_a_end);
    let b_start = match held_start(heard, *second_speaker, a_end - POLL_MS as i64) {
        Some(start) => start,
        None if silence_after_ms >= TAIL_SILENCE_MS => raw_b_start,
        None => return None,
    };
    if b_start < a_end - POLL_MS as i64
        || (b_start - a_end) > 3 * (POLL_MS as i64)
        || b_start > to_ms as i64
    {
        return None;
    }
    let clamped_a = a_end.clamp(from_ms as i64, to_ms as i64) as u64;
    let clamped_b = b_start.clamp(from_ms as i64, to_ms as i64) as u64;
    let target_ms = clamped_a / 2 + clamped_b / 2;

    let first_word_mid = words[0].start_ms / 2 + words[0].end_ms / 2;
    let last_w = words.last()?;
    let last_word_mid = last_w.start_ms / 2 + last_w.end_ms / 2;
    if first_word_mid >= clamped_b.max(target_ms) || last_word_mid <= clamped_a.min(target_ms) {
        return None;
    }

    let min_cut = line
        .said
        .iter()
        .rposition(|s| matches!(s, Said::By(w, _) if *w == *first_speaker))
        .map_or(1, |idx| idx + 1);
    let max_cut = line
        .said
        .iter()
        .position(|s| matches!(s, Said::By(w, _) if *w == *second_speaker))
        .unwrap_or(words.len() - 1);
    if min_cut > max_cut || max_cut >= words.len() {
        return None;
    }

    let cut = best_word_cut(
        words,
        min_cut..=max_cut,
        target_ms,
        STEADY_MARGIN_MS + POLL_MS,
    )?;
    let (left_entry, right_entry) = split_entries_at_cut(words, cut);
    let spans_for = |slice: &[WordTiming], who: ParticipantKey| {
        slice
            .iter()
            .map(|w| {
                (
                    Interval::new(w.start_ms, w.end_ms.max(w.start_ms + 1)),
                    Said::By(who, Why::HeldFloor),
                )
            })
            .collect::<Vec<_>>()
    };
    let mut left_spans = spans_for(&words[..cut], *first_speaker);
    if let Some((last_span, _)) = left_spans.last_mut()
        && last_span.end_ms() > right_entry.start_ms
    {
        *last_span = Interval::new(
            last_span.start_ms().min(right_entry.start_ms),
            right_entry.start_ms,
        );
    }
    Some([
        (left_entry, words[..cut].to_vec(), left_spans),
        (
            right_entry,
            words[cut..].to_vec(),
            spans_for(&words[cut..], *second_speaker),
        ),
    ])
}

pub(super) fn best_word_cut(
    words: &[WordTiming],
    range: std::ops::RangeInclusive<usize>,
    target_ms: u64,
    max_dist_ms: u64,
) -> Option<usize> {
    let mut best = None;
    for cut in range {
        let (prev_end, next_start) = (words[cut - 1].end_ms, words[cut].start_ms);
        let dist = (prev_end / 2 + next_start / 2).abs_diff(target_ms);
        if dist > max_dist_ms {
            continue;
        }
        let pause = next_start.saturating_sub(prev_end) as i64;
        let punct = if strip_closing_quotes(&words[cut - 1].text).ends_with([
            ',', ';', ':', '.', '?', '!', '-', '\u{2014}', '，', '；', '：', '。', '？', '！',
        ]) {
            PUNCT_CUT_BONUS_MS
        } else {
            0
        };
        let cost = dist as i64 - pause / 2 - punct;
        if best.is_none_or(|(best_cost, _)| cost < best_cost) {
            best = Some((cost, cut));
        }
    }
    best.map(|(_, cut)| cut)
}

pub(super) fn split_entries_at_cut(
    words: &[WordTiming],
    cut: usize,
) -> (TranscriptEntry, TranscriptEntry) {
    let build = |slice: &[WordTiming]| {
        let start_ms = slice[0].start_ms;
        let end_ms = slice
            .iter()
            .map(|w| w.end_ms)
            .max()
            .unwrap_or(start_ms)
            .max(start_ms + 1);
        let text =
            crate::transcription::cjk_spacing::join_pieces(slice.iter().map(|w| w.text.as_str()));
        TranscriptEntry::new(MeetingSource::System, start_ms, end_ms, text)
    };
    let mut left = build(&words[..cut]);
    let right = build(&words[cut..]);
    if left.end_ms > right.start_ms {
        left.end_ms = right.start_ms.max(left.start_ms);
    }
    (left, right)
}

fn rebuild_entries_and_attributions(
    entries: &[TranscriptEntry],
    remote_lines: Vec<RemoteLine>,
    floors: Option<(&Floor, &Floor)>,
) -> (Vec<TranscriptEntry>, Vec<Vec<WordTiming>>, Vec<Attribution>) {
    let mut out_entries = Vec::with_capacity(entries.len() + 8);
    let mut out_words = Vec::with_capacity(entries.len() + 8);
    let mut word_attributions: Vec<(Interval, Said)> = Vec::new();
    let mut remote_cursor = 0;

    for (index, entry) in entries.iter().enumerate() {
        if remote_lines
            .get(remote_cursor)
            .is_some_and(|remote| remote.entry_index == index)
        {
            let silence_after_ms = remote_lines
                .get(remote_cursor + 1)
                .map_or(u64::MAX, |next| {
                    next.entry
                        .start_ms
                        .saturating_sub(remote_lines[remote_cursor].entry.end_ms)
                });
            let remote = &remote_lines[remote_cursor];
            remote_cursor += 1;
            if let Some([left, right]) = try_split_handoff(remote, floors, silence_after_ms) {
                out_entries.push(left.0);
                out_words.push(left.1);
                word_attributions.extend(left.2);
                out_entries.push(right.0);
                out_words.push(right.1);
                word_attributions.extend(right.2);
            } else {
                for (&span, &said) in remote.intervals.iter().zip(&remote.said) {
                    word_attributions.push((span, said));
                }
                out_entries.push(remote.entry.clone());
                out_words.push(remote.native_words.clone().unwrap_or_default());
            }
        } else {
            out_entries.push(entry.clone());
            out_words.push(Vec::new());
        }
    }

    word_attributions.sort_by_key(|(span, _)| (span.start_ms(), span.end_ms()));
    let mut attributions: Vec<Attribution> = Vec::new();
    let mut heard_until_ms = 0;
    for (index, (word, said)) in word_attributions.into_iter().enumerate() {
        let same_run = index > 0 && word.start_ms() < heard_until_ms + CONTINUOUS_GAP_MS;
        match attributions.last_mut() {
            Some(last) if same_run && last.said == said => {
                last.span =
                    Interval::new(last.span.start_ms(), last.span.end_ms().max(word.end_ms()));
            }
            _ => attributions.push(Attribution { span: word, said }),
        }
        heard_until_ms = heard_until_ms.max(word.end_ms());
    }
    (out_entries, out_words, attributions)
}

/// Zero-allocation character-proportional intervals when word text is unneeded.
fn proportional_intervals(line: &TranscriptEntry) -> Vec<Interval> {
    let mut whole = 0_u64;
    let mut count = 0_usize;
    for word in line.text.split_whitespace() {
        whole += word.chars().count() as u64 + 1;
        count += 1;
    }
    let (start_ms, end_ms) = (line.start_ms, line.end_ms.max(line.start_ms));
    if whole == 0 {
        return vec![Interval::new(start_ms, end_ms)];
    }
    let at = |said: u64| start_ms + (end_ms - start_ms) * said / whole;
    let mut out = Vec::with_capacity(count);
    let mut said = 0_u64;
    for word in line.text.split_whitespace() {
        let len = word.chars().count() as u64 + 1;
        out.push(Interval::new(at(said), at(said + len)));
        said += len;
    }
    out
}

/// Character-proportional word intervals when native word timings are absent.
pub(super) fn proportional_words(line: &TranscriptEntry) -> Vec<WordTiming> {
    let parts = line.text.split_whitespace().collect::<Vec<_>>();
    let lengths = parts
        .iter()
        .map(|word| word.chars().count() as u64 + 1)
        .collect::<Vec<_>>();
    let whole: u64 = lengths.iter().sum();
    let (start_ms, end_ms) = (line.start_ms, line.end_ms.max(line.start_ms));
    if whole == 0 {
        return vec![WordTiming {
            start_ms,
            end_ms,
            text: String::new(),
        }];
    }
    let at = |said: u64| start_ms + (end_ms - start_ms) * said / whole;
    let mut said = 0;
    parts
        .into_iter()
        .zip(lengths)
        .map(|(part, length)| {
            let word = WordTiming {
                start_ms: at(said),
                end_ms: at(said + length),
                text: part.to_owned(),
            };
            said += length;
            word
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::Labels;
    use crate::meeting::speakers::SpeakerName;
    use crate::meeting::speakers::evidence::Participant;
    use crate::meeting::speakers::names::name_lines;

    fn key(number: u32) -> ParticipantKey {
        ParticipantKey::numbered(number)
    }

    fn person(number: u32, name: &str, is_local: bool) -> Evidence {
        Evidence::Participant(Participant {
            key: key(number),
            name: SpeakerName::parse(name),
            is_local,
            at_ms: 0,
        })
    }

    fn huddle_looks(end_ms: u64, holder_at: impl Fn(u64) -> Option<u32>) -> Vec<Evidence> {
        let mut out = vec![
            person(1, "Local", true),
            person(2, "Speaker A", false),
            person(3, "Speaker B", false),
        ];
        let mut at_ms = 0;
        while at_ms <= end_ms {
            out.push(Evidence::Floor {
                at_ms,
                holder: holder_at(at_ms).map(key),
                local_speaking: false,
                took_ms: 0,
            });
            at_ms += POLL_MS;
        }
        out
    }

    fn wt(start_ms: u64, end_ms: u64, text: &str) -> WordTiming {
        WordTiming {
            start_ms,
            end_ms,
            text: text.to_owned(),
        }
    }

    #[test]
    fn splits_two_speaker_entry_at_native_word_pause_boundary() {
        let evidence = huddle_looks(9_000, |at_ms| match at_ms {
            1_000..=4_500 => Some(2),
            5_000..=8_500 => Some(3),
            _ => None,
        });
        let words = vec![
            wt(1_200, 1_800, "Yeah"),
            wt(1_850, 2_500, "that"),
            wt(2_550, 3_300, "makes"),
            wt(3_350, 4_100, "sense,"),
            wt(4_360, 4_900, "and"),
            wt(4_950, 5_600, "I"),
            wt(5_650, 6_400, "can"),
            wt(6_450, 7_400, "ship"),
            wt(7_450, 8_000, "Thursday."),
        ];
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let entries = [TranscriptEntry::new(
            MeetingSource::System,
            1_200,
            8_000,
            text,
        )];
        let (split_entries, attributions) =
            resolve_entries(&entries, &[words], &evidence, Calibration::Unproven);
        let named = name_lines(&split_entries, &attributions, &evidence);
        let labels = Labels::by_track(&named.speakers);
        let shown = named
            .entries
            .iter()
            .map(|e| (labels.of(e).as_str(), e.text.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            shown,
            [
                ("Speaker A", "Yeah that makes sense,"),
                ("Speaker B", "and I can ship Thursday."),
            ]
        );
    }

    #[test]
    fn never_bridges_same_speaker_sandwich_around_short_backchannel() {
        let evidence = huddle_looks(12_000, |at_ms| match at_ms {
            1_000..=4_000 | 7_000..=10_500 => Some(2),
            _ => None,
        });
        let words = vec![
            wt(1_200, 2_400, "First"),
            wt(2_450, 3_200, "part"),
            wt(5_100, 5_500, "yeah"),
            wt(7_100, 8_200, "second"),
            wt(8_250, 9_200, "part."),
        ];
        let text = words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let entries = [TranscriptEntry::new(
            MeetingSource::System,
            1_200,
            9_200,
            text,
        )];
        let (split_entries, attributions) =
            resolve_entries(&entries, &[words], &evidence, Calibration::Unproven);
        let named = name_lines(&split_entries, &attributions, &evidence);
        let labels = Labels::by_track(&named.speakers);
        assert_eq!(labels.of(&named.entries[0]).as_str(), "Them");
    }

    #[test]
    fn trailing_tail_words_before_silence_keep_their_speakers_name() {
        let evidence = huddle_looks(7_000, |at_ms| match at_ms {
            1_500..=3_500 => Some(2),
            _ => None,
        });
        let entries = [TranscriptEntry::new(
            MeetingSource::System,
            1_200,
            2_900,
            "We should land the migration before Friday.",
        )];
        let (resolved_entries, attributions) =
            resolve_entries(&entries, &[], &evidence, Calibration::Unproven);
        let named = name_lines(&resolved_entries, &attributions, &evidence);
        let labels = Labels::by_track(&named.speakers);
        assert_eq!(labels.of(&named.entries[0]).as_str(), "Speaker A");
    }

    #[test]
    fn sentence_seam_across_two_speakers_keeps_both_complete_sentences() {
        let evidence = huddle_looks(10_000, |at_ms| match at_ms {
            1_000..=5_000 => Some(2),
            5_500..=9_000 => Some(3),
            _ => None,
        });
        let entries = [
            TranscriptEntry::new(
                MeetingSource::System,
                1_500,
                4_650,
                "Does Thursday still work for everyone?",
            ),
            TranscriptEntry::new(
                MeetingSource::System,
                4_800,
                8_000,
                "Thursday works if the migration lands tomorrow.",
            ),
        ];
        let (resolved_entries, attributions) =
            resolve_entries(&entries, &[], &evidence, Calibration::Unproven);
        let named = name_lines(&resolved_entries, &attributions, &evidence);
        let labels = Labels::by_track(&named.speakers);
        let shown = named
            .entries
            .iter()
            .map(|e| labels.of(e).as_str())
            .collect::<Vec<_>>();
        assert_eq!(shown, ["Speaker A", "Speaker B"]);
    }
}
