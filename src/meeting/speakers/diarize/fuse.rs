//! Combines call-app speaker names with audio voice clusters (`Labs › Name
//! voices from call apps`).
//!
//! Without the lab, a meeting where the call app named anyone skips voice
//! clustering, so a known speaker's lines without a clear UI cue stay `Them`.
//! With it on, voice clustering runs on the original transcript lines (with
//! their own word timings) next to naming, and [`fuse`] merges the two:
//!
//! - The named transcript's lines and splits are the output. A line naming
//!   already attributed keeps its speaker, and voice clustering never splits
//!   a line.
//! - A voice cluster takes a participant's name only from trusted call-app or
//!   user-corrected attributions (never voiceprint guesses): at least
//!   [`MIN_NAMED_LINES`] whole original lines and [`MIN_NAMED_MS`] of speech
//!   the participant alone said, at least [`MIN_AGREEMENT_PERCENT`] of all
//!   trusted attributed speech in the cluster theirs (anyone else's, named or
//!   not, local or partial-line, counts against them), and that attributed
//!   speech covering at least [`MIN_NAMED_SHARE_PERCENT`] of the cluster.
//!   Each person names at most one cluster.
//! - An unnamed line takes its cluster's name, or its `Speaker N`, only when
//!   one cluster covers it, no user correction touches it, and no attribution
//!   overlapping it says someone else spoke.
//!
//! Pure: no audio, embeddings, or I/O. Only timing, attributions and ids.

use std::collections::HashMap;

use super::super::evidence::ParticipantKey;
use super::super::names::Named;
use super::super::resolve::{Attribution, Said, Why, WhyNot};
use super::super::{SpeakerId, Speakers};
use crate::meeting::{MeetingSource, TranscriptEntry};

/// Minimum trusted named speech in one cluster before it can take a name.
const MIN_NAMED_MS: u64 = 4_000;
/// Minimum distinct original lines of trusted named speech in one cluster.
const MIN_NAMED_LINES: usize = 2;
/// Share of a cluster's trusted named speech that must be one person.
const MIN_AGREEMENT_PERCENT: u64 = 85;
/// Share of a cluster's speech its trusted named speech must cover, so a few
/// named lines cannot hand their name to a mostly unnamed voice.
const MIN_NAMED_SHARE_PERCENT: u64 = 20;
/// Share of a line one voice cluster must cover to speak for it.
const MIN_COVER_PERCENT: u64 = 80;

/// What naming worked a transcript out from, kept for fusion.
#[derive(Clone, Debug, Default)]
pub(in crate::meeting::speakers) struct FuseEvidence {
    /// Attributions from the call app and the user's corrections alone,
    /// before any voiceprint refinement.
    pub(in crate::meeting::speakers) trusted: Vec<Attribution>,
    /// Every attribution naming ended with, voiceprint ones included.
    pub(in crate::meeting::speakers) attributions: Vec<Attribution>,
}

/// A fused transcript, and which voice clusters took a participant's name.
pub(in crate::meeting::speakers) struct Fused {
    pub(in crate::meeting::speakers) named: Named,
    /// `(voice cluster id, participant id)` for each cluster that took a name.
    pub(in crate::meeting::speakers) promoted: Vec<(SpeakerId, SpeakerId)>,
}

/// Spans sorted by start, with the running maximum end, for overlap queries.
struct SpanIndex<T> {
    items: Vec<(u64, u64, T)>,
    max_end: Vec<u64>,
}

impl<T> SpanIndex<T> {
    fn new(mut items: Vec<(u64, u64, T)>) -> Self {
        items.sort_by_key(|(s, e, _)| (*s, *e));
        let mut running = 0;
        let max_end = items
            .iter()
            .map(|(_, e, _)| {
                running = running.max(*e);
                running
            })
            .collect();
        Self { items, max_end }
    }

    /// Every item overlapping `[start, end)`, with its overlap in ms.
    fn overlapping(&self, start: u64, end: u64) -> impl Iterator<Item = (u64, &T)> {
        let upper = self.items.partition_point(|(s, _, _)| *s < end);
        let mut lower = upper;
        while lower > 0 && self.max_end[lower - 1] > start {
            lower -= 1;
        }
        self.items[lower..upper]
            .iter()
            .filter(move |(s, e, _)| *s < end && start < *e)
            .map(move |(s, e, item)| ((*e).min(end) - (*s).max(start), item))
    }
}

fn bounds(entry: &TranscriptEntry) -> (u64, u64) {
    (entry.start_ms, entry.end_ms.max(entry.start_ms + 1))
}

fn attribution_index(attributions: &[Attribution]) -> SpanIndex<Said> {
    SpanIndex::new(
        attributions
            .iter()
            .map(|a| {
                let start = a.span.start_ms();
                (start, a.span.end_ms().max(start + 1), a.said)
            })
            .collect(),
    )
}

/// The one voice cluster covering most of `[start, end)` with no other
/// cluster in it.
fn voice_of(voices: &SpanIndex<Option<SpeakerId>>, start: u64, end: u64) -> Option<&SpeakerId> {
    let mut who: Option<&SpeakerId> = None;
    let mut covered = 0;
    for (overlap, voice) in voices.overlapping(start, end) {
        let Some(voice) = voice else { continue };
        match who {
            Some(prev) if prev != voice => return None,
            _ => who = Some(voice),
        }
        covered += overlap;
    }
    (covered * 100 >= (end - start) * MIN_COVER_PERCENT)
        .then_some(who)
        .flatten()
}

/// The one person every attribution overlapping `[start, end)` names.
fn said_by(index: &SpanIndex<Said>, start: u64, end: u64) -> Option<ParticipantKey> {
    let mut who = None;
    for (_, said) in index.overlapping(start, end) {
        match (*said, who) {
            (Said::By(key, _), None) => who = Some(key),
            (Said::By(key, _), Some(prev)) if key == prev => {}
            _ => return None,
        }
    }
    who
}

/// Whether a user correction touches `[start, end)`, and who attributions
/// overlapping it name.
fn claims(index: &SpanIndex<Said>, start: u64, end: u64) -> (bool, Vec<ParticipantKey>) {
    let mut corrected = false;
    let mut keys = Vec::new();
    for (_, said) in index.overlapping(start, end) {
        match *said {
            Said::By(_, Why::Corrected) | Said::ByNobody(WhyNot::Corrected) => corrected = true,
            _ => {}
        }
        if let Said::By(key, _) = *said
            && !keys.contains(&key)
        {
            keys.push(key);
        }
    }
    (corrected, keys)
}

/// Maps voice cluster ids to the participant each one's trusted named speech
/// consistently belongs to, at most one cluster per participant.
fn cluster_names(
    originals: &[TranscriptEntry],
    voices: &SpanIndex<Option<SpeakerId>>,
    trusted: &SpanIndex<Said>,
    participants: &HashMap<ParticipantKey, SpeakerId>,
) -> HashMap<SpeakerId, ParticipantKey> {
    let mut cluster_ms: HashMap<&SpeakerId, u64> = HashMap::new();
    // Whole lines one named participant said: what makes a cluster eligible.
    let mut votes: HashMap<&SpeakerId, HashMap<ParticipantKey, (u64, usize)>> = HashMap::new();
    // Every trusted `Said::By` inside the cluster's lines, whoever it names
    // (nameless, local, or only part of a line): what agreement is measured on.
    let mut heard: HashMap<&SpeakerId, HashMap<ParticipantKey, u64>> = HashMap::new();
    for entry in originals {
        if entry.source != MeetingSource::System || entry.text.trim().is_empty() {
            continue;
        }
        let (start, end) = bounds(entry);
        let Some(voice) = voice_of(voices, start, end) else {
            continue;
        };
        *cluster_ms.entry(voice).or_default() += end - start;
        for (overlap, said) in trusted.overlapping(start, end) {
            if let Said::By(key, _) = *said {
                *heard.entry(voice).or_default().entry(key).or_default() += overlap;
            }
        }
        let Some(key) = said_by(trusted, start, end).filter(|k| participants.contains_key(k))
        else {
            continue;
        };
        let vote = votes.entry(voice).or_default().entry(key).or_default();
        vote.0 += end - start;
        vote.1 += 1;
    }
    let mut candidates: Vec<(u64, &SpeakerId, ParticipantKey)> = Vec::new();
    for (voice, names) in &votes {
        let Some((&key, &(ms, lines))) = names
            .iter()
            .max_by_key(|(key, (ms, _))| (*ms, std::cmp::Reverse(**key)))
        else {
            continue;
        };
        let heard = heard.get(voice);
        let heard_ms: u64 = heard.map_or(0, |h| h.values().sum());
        let theirs = heard.and_then(|h| h.get(&key)).copied().unwrap_or(0);
        let total = cluster_ms.get(voice).copied().unwrap_or(0);
        if ms >= MIN_NAMED_MS
            && lines >= MIN_NAMED_LINES
            && theirs * 100 >= heard_ms * MIN_AGREEMENT_PERCENT
            && heard_ms * 100 >= total * MIN_NAMED_SHARE_PERCENT
        {
            candidates.push((ms, voice, key));
        }
    }
    // Strongest evidence first; a person already given to a cluster names no other.
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_string().cmp(&b.1.to_string()))
    });
    let mut out = HashMap::new();
    let mut used: Vec<ParticipantKey> = Vec::new();
    for (_, voice, key) in candidates {
        if !used.contains(&key) {
            used.push(key);
            out.insert(voice.clone(), key);
        }
    }
    out
}

/// Merges `named` (naming's lines and table) with `diarized` (voice clusters
/// worked out on `originals`, the lines before naming split any) under the
/// attributions naming used. Ids in `named` and `diarized` come from one
/// table, so an id means one speaker in both.
pub(in crate::meeting::speakers) fn fuse(
    named: Named,
    originals: &[TranscriptEntry],
    diarized: &Named,
    evidence: &FuseEvidence,
) -> Fused {
    let voice_ids: Vec<&SpeakerId> = diarized.speakers.0.iter().map(|s| &s.id).collect();
    let voices = SpanIndex::new(
        diarized
            .entries
            .iter()
            .filter(|e| e.source == MeetingSource::System)
            .map(|e| {
                let (start, end) = bounds(e);
                let voice = e.speaker.clone().filter(|id| voice_ids.contains(&id));
                (start, end, voice)
            })
            .collect(),
    );
    let participants: HashMap<ParticipantKey, SpeakerId> = named
        .speakers
        .0
        .iter()
        .filter_map(|s| Some((s.key?, s.id.clone())))
        .collect();
    let trusted = attribution_index(&evidence.trusted);
    let all = attribution_index(&evidence.attributions);
    let mapping = cluster_names(originals, &voices, &trusted, &participants);

    let Named { speakers, entries } = named;
    let entries: Vec<TranscriptEntry> = entries
        .into_iter()
        .map(|mut entry| {
            if entry.source != MeetingSource::System
                || entry.speaker.is_some()
                || entry.text.trim().is_empty()
            {
                return entry;
            }
            let (start, end) = bounds(&entry);
            let Some(voice) = voice_of(&voices, start, end) else {
                return entry;
            };
            let (corrected, keys) = claims(&all, start, end);
            if corrected {
                return entry;
            }
            entry.speaker = match mapping.get(voice) {
                Some(key) if keys.iter().all(|k| k == key) => participants.get(key).cloned(),
                Some(_) => None,
                // A cluster whose id a participant already holds names
                // nobody without fresh evidence, and an anonymous voice never
                // overrides someone an attribution names.
                None if keys.is_empty() && speakers.find(voice).is_none() => Some(voice.clone()),
                None => None,
            };
            entry
        })
        .collect();

    let mut speakers = speakers;
    for row in &diarized.speakers.0 {
        let kept = entries.iter().any(|e| e.speaker.as_ref() == Some(&row.id));
        if kept && speakers.find(&row.id).is_none() {
            speakers.0.push(row.clone());
        }
    }
    let promoted = mapping
        .iter()
        .filter_map(|(voice, key)| Some((voice.clone(), participants.get(key)?.clone())))
        .collect();
    Fused {
        named: Named { speakers, entries },
        promoted,
    }
}

/// Keeps ids stable when a voice cluster takes a participant's name: a
/// participant whose id was minted this pass (`fresh`) takes over the id
/// their cluster already showed as `Speaker N`, in `fused` and in `known`.
pub(in crate::meeting::speakers) fn promote_voice_ids(
    fused: &mut Fused,
    fresh: &[SpeakerId],
    known: &mut Speakers,
) {
    for (voice, person) in std::mem::take(&mut fused.promoted) {
        if voice == person || !fresh.contains(&person) {
            continue;
        }
        let Some(voice_row) = known
            .0
            .iter()
            .position(|s| s.id == voice && s.name.is_none() && s.key.is_none())
        else {
            continue;
        };
        let Some(person_row) = known.0.iter().position(|s| s.id == person) else {
            continue;
        };
        let taken = known.0[person_row].clone();
        let slot = &mut known.0[voice_row];
        slot.key = taken.key;
        slot.name = taken.name;
        slot.from = taken.from;
        known.0.remove(person_row);

        let table = &mut fused.named.speakers.0;
        table.retain(|s| s.id != voice);
        for row in table.iter_mut().filter(|s| s.id == person) {
            row.id = voice.clone();
        }
        for entry in &mut fused.named.entries {
            if entry.speaker.as_ref() == Some(&person) {
                entry.speaker = Some(voice.clone());
            }
        }
    }
}

/// Whether fusing `named` could change nothing: every non-empty remote line
/// already has a speaker, and `known` holds no anonymous voice that could take
/// a name.
pub(in crate::meeting::speakers) fn nothing_to_fuse(named: &Named, known: &Speakers) -> bool {
    let all_named = named.entries.iter().all(|e| {
        e.source != MeetingSource::System || e.text.trim().is_empty() || e.speaker.is_some()
    });
    all_named && !known.0.iter().any(|s| s.name.is_none() && s.key.is_none())
}

/// The ids `known` holds, to tell which ones a naming pass mints.
pub(in crate::meeting::speakers) fn ids_of(known: &Speakers) -> Vec<SpeakerId> {
    known.0.iter().map(|s| s.id.clone()).collect()
}

/// Ids `known` holds now that were not in `before`.
pub(in crate::meeting::speakers) fn fresh_ids(
    before: &[SpeakerId],
    known: &Speakers,
) -> Vec<SpeakerId> {
    known
        .0
        .iter()
        .filter(|s| !before.contains(&s.id))
        .map(|s| s.id.clone())
        .collect()
}

/// Adds the live pass's speakers that the saved table no longer lists to
/// `known`, so finalization neither gives their ids to someone else nor
/// forgets a cluster that took a name.
pub(in crate::meeting::speakers) fn reserve_live_ids(known: &mut Speakers, live: &Speakers) {
    for row in &live.0 {
        let key_taken = row
            .key
            .is_some_and(|key| known.0.iter().any(|s| s.key == Some(key)));
        if known.find(&row.id).is_none() && !key_taken {
            known.0.push(row.clone());
        }
    }
}

#[cfg(test)]
#[path = "fuse_tests.rs"]
mod tests;
