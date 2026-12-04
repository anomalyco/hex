//! Text evidence for microphone echo suppression.

use super::{
    ECHO_SIMILARITY, ECHO_WINDOW_MS, Signal, SystemEchoItem, TranscriptEntry, UTTERANCE_GAP_MS,
    tokens, tokens_match,
};

/// Entries with at least this many words are also judged on their own.
const SENTENCE_WORDS: usize = 3;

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
    let is_echo = |spoken: &[String], start_ms: u64, end_ms: u64, judge_words: bool| match signal(
        start_ms, end_ms,
    ) {
        Some(Signal::Bleed) => true,
        Some(Signal::Local) => {
            judge_words && delayed_verbatim_echo(spoken, start_ms, end_ms, system)
        }
        None => judge_words && echo_score(spoken, start_ms, end_ms, system) >= ECHO_SIMILARITY,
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
        if is_echo(&spoken, utterance[0].1.start_ms, end, true) {
            dropped_utterances += 1;
            // Bleed can run straight into the user's own sentence; a sentence
            // the signal shows is local survives its echoing neighbours.
            for (index, entry) in utterance {
                let words = tokens(&entry.text);
                dropped[index] = words.len() < SENTENCE_WORDS
                    || signal(entry.start_ms, entry.end_ms) != Some(Signal::Local)
                    || delayed_verbatim_echo(&words, entry.start_ms, entry.end_ms, system);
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

/// Local signal evidence only yields to a long, ordered copy with a plausible
/// capture delay. Bag-of-words overlap alone also matches genuine replies.
fn delayed_verbatim_echo(
    spoken: &[String],
    start_ms: u64,
    end_ms: u64,
    remote: &[SystemEchoItem<'_>],
) -> bool {
    if spoken.len() < 6 || echo_score(spoken, start_ms, end_ms, remote) < 0.95 {
        return false;
    }
    let first =
        remote.partition_point(|item| item.start_ms < start_ms.saturating_sub(ECHO_WINDOW_MS));
    remote[first..]
        .iter()
        .take_while(|item| item.start_ms < start_ms)
        .any(|item| {
            let delay = start_ms - item.start_ms;
            (300..=ECHO_WINDOW_MS).contains(&delay)
                && end_ms.abs_diff(item.end_ms) <= ECHO_WINDOW_MS
                && item
                    .tokens
                    .get_or_init(|| tokens(item.text))
                    .windows(spoken.len())
                    .any(|words| {
                        words
                            .iter()
                            .zip(spoken)
                            .all(|(remote, local)| tokens_match(remote, local))
                    })
        })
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
