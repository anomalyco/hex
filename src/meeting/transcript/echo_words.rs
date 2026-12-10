//! Text evidence for microphone echo suppression.

use super::{
    ECHO_SIMILARITY, ECHO_WINDOW_MS, Signal, SystemEchoItem, TranscriptEntry, UTTERANCE_GAP_MS,
    tokens, tokens_match,
};

/// Entries with at least this many words are also judged on their own.
const SENTENCE_WORDS: usize = 3;
/// A microphone turn that copies this many remote words in order is echo
/// even when the signal hears local speech: a deliberate double-talk reply
/// almost never repeats a whole sentence.
const COPY_WORDS: usize = 3;
/// The fewest words a fragment of a longer remote turn's tail needs. One
/// word alone is a backchannel ("Yeah", "Right"), not an echo.
const TAIL_WORDS: usize = 2;
/// How far a remote turn may start after the microphone turn it explains:
/// the two tracks' transcript timestamps of one moment differ by a few
/// hundred milliseconds.
const LEAD_MS: u64 = 500;

pub(in crate::meeting) fn suppress_microphone_utterances(
    total_len: usize,
    microphone: Vec<(usize, &TranscriptEntry)>,
    system: &[SystemEchoItem<'_>],
    signal: impl Fn(u64, u64) -> Option<Signal>,
) -> (Vec<bool>, u64) {
    let mut dropped = vec![false; total_len];
    if microphone.is_empty() {
        return (dropped, 0);
    }
    let mut utterances: Vec<Vec<(usize, &TranscriptEntry)>> = Vec::new();
    for (index, entry) in microphone {
        match utterances.last_mut() {
            Some(utterance)
                if entry
                    .start_ms
                    .saturating_sub(utterance.last().unwrap().1.end_ms)
                    <= UTTERANCE_GAP_MS =>
            {
                utterance.push((index, entry));
            }
            _ => utterances.push(vec![(index, entry)]),
        }
    }
    let is_echo = |spoken: &[String], start_ms: u64, end_ms: u64, allow_bag: bool| match signal(
        start_ms, end_ms,
    ) {
        Some(Signal::Bleed) => true,
        Some(Signal::Local) => verbatim_echo(spoken, start_ms, end_ms, system),
        None => {
            verbatim_echo(spoken, start_ms, end_ms, system)
                || (allow_bag && echo_score(spoken, start_ms, end_ms, system) >= ECHO_SIMILARITY)
        }
    };
    let mut dropped_utterances = 0;
    for utterance in utterances {
        let spoken = utterance
            .iter()
            .flat_map(|(_, entry)| tokens(&entry.text))
            .collect::<Vec<_>>();
        let end = utterance
            .iter()
            .map(|(_, entry)| entry.end_ms)
            .max()
            .unwrap_or_default();
        if is_echo(
            &spoken,
            utterance[0].1.start_ms,
            end,
            spoken.len() >= SENTENCE_WORDS,
        ) {
            dropped_utterances += 1;
            // Bleed can run straight into the user's own sentence; a sentence
            // the signal shows is local survives its echoing neighbours.
            for (index, entry) in utterance {
                let words = tokens(&entry.text);
                dropped[index] = signal(entry.start_ms, entry.end_ms) != Some(Signal::Local)
                    || verbatim_echo(&words, entry.start_ms, entry.end_ms, system);
            }
            continue;
        }
        if utterance.len() == 1 {
            continue;
        }
        for (index, entry) in utterance {
            let spoken = tokens(&entry.text);
            if is_echo(
                &spoken,
                entry.start_ms,
                entry.end_ms,
                spoken.len() >= SENTENCE_WORDS,
            ) {
                dropped_utterances += 1;
                dropped[index] = true;
            }
        }
    }
    (dropped, dropped_utterances)
}

/// Remote speech the microphone repeated as one ordered run of words: a
/// sentence of [`COPY_WORDS`] or more copied from a remote turn, or a
/// shorter fragment of a longer remote turn's tail. Order matters, so a
/// reply that reuses the same words in its own order is not a copy, and a
/// word or two that the remote turn happens to contain stays a backchannel.
fn verbatim_echo(
    spoken: &[String],
    start_ms: u64,
    end_ms: u64,
    remote: &[SystemEchoItem<'_>],
) -> bool {
    if spoken.len() < TAIL_WORDS {
        return false;
    }
    let start = start_ms.saturating_sub(ECHO_WINDOW_MS);
    let mut first = remote.partition_point(|item| item.start_ms < start);
    // A long remote turn can start before the window and still end inside it.
    while first > 0 && remote[first - 1].max_end_ms > start {
        first -= 1;
    }
    remote[first..]
        .iter()
        .take_while(|item| item.start_ms < end_ms + ECHO_WINDOW_MS)
        .any(|item| {
            // Echo follows the remote speech; the margins absorb the two
            // tracks' independent chunk boundaries.
            if item.end_ms <= start || item.start_ms > start_ms + LEAD_MS {
                return false;
            }
            let words = item.tokens.get_or_init(|| tokens(item.text));
            if spoken.len() > words.len() {
                return false;
            }
            if spoken.len() >= COPY_WORDS
                && words
                    .windows(spoken.len())
                    .any(|window| run_matches(window, spoken))
            {
                return true;
            }
            spoken.len() < words.len() && run_matches(&words[words.len() - spoken.len()..], spoken)
        })
}

/// Whether `spoken` is the remote run word for word, allowing the recognizers'
/// punctuation, case and light mishearing drift ([`tokens_match`]).
fn run_matches(remote: &[String], spoken: &[String]) -> bool {
    remote.len() == spoken.len()
        && remote
            .iter()
            .zip(spoken)
            .all(|(remote, local)| tokens_match(remote, local))
}

/// The share of `spoken` that remote speech within the echo window contains.
fn echo_score(spoken: &[String], start_ms: u64, end_ms: u64, remote: &[SystemEchoItem<'_>]) -> f32 {
    if spoken.is_empty() || remote.is_empty() {
        return 0.0;
    }
    let start = start_ms.saturating_sub(ECHO_WINDOW_MS);
    let end = end_ms + ECHO_WINDOW_MS;
    let upper = remote.partition_point(|item| item.start_ms < end);
    let mut first = upper;
    while first > 0 && remote[first - 1].max_end_ms > start {
        first -= 1;
    }
    let slice = &remote[first..upper];
    if slice.is_empty() {
        return 0.0;
    }
    let matched = spoken
        .iter()
        .filter(|token| {
            slice.iter().any(|item| {
                start < item.end_ms
                    && item
                        .tokens
                        .get_or_init(|| tokens(item.text))
                        .iter()
                        .any(|r| tokens_match(token, r))
            })
        })
        .count();
    matched as f32 / spoken.len() as f32
}
