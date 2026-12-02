//! Incremental in-RAM index over `speakers.ndjson` so live rolling snapshots
//! update floor stretches, local-tile intervals, slow-look guards, and overlap
//! polls in `O(delta)` instead of rescanning the entire meeting per chunk.

use std::collections::HashMap;

use super::SpeakerName;
use super::evidence::{Correction, Evidence, EvidenceUpdate, Interval, ParticipantKey};
use super::floor::{
    Floor, Look, MAX_LOOK_MS, POLL_MS, Poll, Roster, State, bridge_breaths, local_poll, remote_poll,
};

/// Maximum AX poll duration tolerated on a voiceprint enrollment turn.
const MAX_ENROLL_LOOK_MS: u64 = 400;

type CachedHeard = (u64, u64, Floor, Floor, Vec<u64>, Vec<u64>);

#[derive(Default)]
pub(super) struct PreparedEvidence {
    synced_len: usize,
    last_poll_at_ms: u64,
    pub(super) roster: Roster,
    pub(super) max_at_ms: u64,
    pub(super) renames: HashMap<ParticipantKey, SpeakerName>,
    pub(super) said_corrections: Vec<(Interval, Option<ParticipantKey>)>,
    raw_polls: Vec<Poll>,
    bridged_polls: Vec<Poll>,
    pub(super) seen_floor: Floor,
    local_polls: Vec<Poll>,
    local_floor_raw: Floor,
    pub(super) local_intervals: Vec<Interval>,
    slow_look_ms: Vec<u64>,
    local_overlap_polls: Vec<(u64, bool, bool)>,
    remote_rings: HashMap<ParticipantKey, Vec<u64>>,
    pub(super) any_remote_ring_seen: bool,
    cached_heard: Option<CachedHeard>,
}

impl PreparedEvidence {
    pub(super) fn from_slice(evidence: &[Evidence]) -> Self {
        let mut prepared = Self::default();
        prepared.rebuild_all(evidence);
        prepared
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn sync(&mut self, evidence: &[Evidence], update: EvidenceUpdate) {
        match update {
            EvidenceUpdate::Unchanged if self.synced_len == evidence.len() => {}
            EvidenceUpdate::Appended { from_index }
                if from_index == self.synced_len && from_index <= evidence.len() =>
            {
                let delta = &evidence[from_index..];
                if self.can_append_fast(delta) {
                    self.append_fast(delta);
                    self.synced_len = evidence.len();
                } else {
                    self.rebuild_all(evidence);
                }
            }
            _ => self.rebuild_all(evidence),
        }
    }

    fn can_append_fast(&self, delta: &[Evidence]) -> bool {
        let mut prev_at = self.last_poll_at_ms;
        for item in delta {
            match item {
                Evidence::Participant(_) | Evidence::Correction(_) => return false,
                Evidence::Floor { at_ms, .. } | Evidence::Untrusted { at_ms, .. } => {
                    if *at_ms < prev_at {
                        return false;
                    }
                    prev_at = *at_ms;
                }
            }
        }
        true
    }

    fn append_fast(&mut self, delta: &[Evidence]) {
        if delta.is_empty() {
            return;
        }
        let old_poll_len = self.raw_polls.len();
        let old_local_len = self.local_polls.len();
        let local_key = self.roster.local();

        for item in delta {
            self.ingest_poll_metadata(item);
            if let Some(poll) = remote_poll(item, &self.roster) {
                self.last_poll_at_ms = poll.at_ms;
                self.raw_polls.push(poll);
                self.bridged_polls.push(poll);
            }
            if let Some(local) = local_key
                && let Some(lpoll) = local_poll(item, &self.roster, local)
            {
                self.local_polls.push(lpoll);
            }
        }

        if self.raw_polls.len() > old_poll_len {
            let mut tail_run_start = old_poll_len;
            while tail_run_start > 0
                && matches!(
                    self.raw_polls[tail_run_start - 1].look,
                    Look::Nobody | Look::Local
                )
            {
                tail_run_start -= 1;
            }
            self.bridged_polls[tail_run_start..old_poll_len]
                .copy_from_slice(&self.raw_polls[tail_run_start..old_poll_len]);
            let bridge_from = tail_run_start.saturating_sub(1);
            bridge_breaths(&mut self.bridged_polls[bridge_from..], &self.roster);
            let rewind = tail_run_start.saturating_sub(2);
            let keep_seen = extend_floor_tail(
                &mut self.seen_floor,
                &self.bridged_polls,
                rewind,
                &self.roster,
            );
            self.update_cached_heard(keep_seen);
        }

        if let Some(local) = local_key
            && self.local_polls.len() > old_local_len
        {
            let l_rewind = old_local_len.saturating_sub(2);
            let keep_local = extend_floor_tail(
                &mut self.local_floor_raw,
                &self.local_polls,
                l_rewind,
                &self.roster,
            );
            match keep_local {
                None => {
                    self.local_intervals = extract_held_intervals(&self.local_floor_raw, local);
                }
                Some(keep) => {
                    let from = keep.saturating_sub(1);
                    let cut_ms = self.local_floor_raw.0[from].0.max(0) as u64;
                    let keep_iv = self
                        .local_intervals
                        .partition_point(|iv| iv.start_ms() < cut_ms);
                    self.local_intervals.truncate(keep_iv);
                    for idx in from..self.local_floor_raw.0.len() {
                        let (start, state, _) = self.local_floor_raw.0[idx];
                        if state == State::Held(local) {
                            let end = self
                                .local_floor_raw
                                .0
                                .get(idx + 1)
                                .map_or(i64::MAX, |(n, _, _)| *n);
                            self.local_intervals
                                .push(Interval::new(start.max(0) as u64, end.max(0) as u64));
                        }
                    }
                }
            }
        }
    }

    fn ingest_poll_metadata(&mut self, item: &Evidence) {
        match item {
            Evidence::Floor {
                at_ms,
                holder,
                local_speaking,
                took_ms,
            } => {
                self.max_at_ms = self.max_at_ms.max(*at_ms);
                if *took_ms > MAX_ENROLL_LOOK_MS && self.slow_look_ms.last() != Some(at_ms) {
                    self.slow_look_ms.push(*at_ms);
                }
                if *took_ms <= MAX_LOOK_MS {
                    let local_holder =
                        holder.is_some_and(|h| self.roster.person(h).is_some_and(|p| p.is_local));
                    let multi_remote_conflict = holder.is_none() && *local_speaking;
                    self.local_overlap_polls
                        .push((*at_ms, local_holder, multi_remote_conflict));
                    if let Some(h) = holder
                        && self.roster.is_remote(*h)
                        && self.roster.person(*h).is_some_and(|p| p.name.is_some())
                    {
                        self.any_remote_ring_seen = true;
                        let rings = self.remote_rings.entry(*h).or_default();
                        if rings.last() != Some(at_ms) {
                            rings.push(*at_ms);
                        }
                    }
                }
            }
            Evidence::Untrusted { at_ms, .. } => {
                self.max_at_ms = self.max_at_ms.max(*at_ms);
            }
            Evidence::Participant(p) => {
                self.max_at_ms = self.max_at_ms.max(p.at_ms);
            }
            Evidence::Correction(_) => {}
        }
    }

    fn rebuild_all(&mut self, evidence: &[Evidence]) {
        let roster = Roster::of(evidence);
        let local_key = roster.local();
        let mut max_at_ms = 0_u64;
        let mut renames = HashMap::new();
        let mut said_corrections = Vec::new();
        let mut raw_polls = Vec::new();
        let mut local_polls = Vec::new();
        let mut slow_look_ms = Vec::new();
        let mut local_overlap_polls = Vec::new();
        let mut remote_rings: HashMap<ParticipantKey, Vec<u64>> = HashMap::new();
        let mut any_remote_ring_seen = false;

        for item in evidence {
            match item {
                Evidence::Participant(p) => {
                    max_at_ms = max_at_ms.max(p.at_ms);
                }
                Evidence::Correction(Correction::Named { key, name }) => {
                    renames.insert(*key, name.clone());
                }
                Evidence::Correction(Correction::Said { during, by }) => {
                    said_corrections.push((*during, *by));
                }
                Evidence::Floor {
                    at_ms,
                    holder,
                    local_speaking,
                    took_ms,
                } => {
                    max_at_ms = max_at_ms.max(*at_ms);
                    if *took_ms > MAX_ENROLL_LOOK_MS {
                        slow_look_ms.push(*at_ms);
                    }
                    if *took_ms <= MAX_LOOK_MS {
                        let local_holder =
                            holder.is_some_and(|h| roster.person(h).is_some_and(|p| p.is_local));
                        let multi_remote_conflict = holder.is_none() && *local_speaking;
                        local_overlap_polls.push((*at_ms, local_holder, multi_remote_conflict));
                        if let Some(h) = holder
                            && roster.is_remote(*h)
                            && roster.person(*h).is_some_and(|p| p.name.is_some())
                        {
                            any_remote_ring_seen = true;
                            remote_rings.entry(*h).or_default().push(*at_ms);
                        }
                    }
                }
                Evidence::Untrusted { at_ms, .. } => {
                    max_at_ms = max_at_ms.max(*at_ms);
                }
            }
            if let Some(poll) = remote_poll(item, &roster) {
                raw_polls.push(poll);
            }
            if let Some(local) = local_key
                && let Some(lpoll) = local_poll(item, &roster, local)
            {
                local_polls.push(lpoll);
            }
        }

        raw_polls.sort_by_key(|p| p.at_ms);
        local_polls.sort_by_key(|p| p.at_ms);
        slow_look_ms.sort_unstable();
        slow_look_ms.dedup();
        local_overlap_polls.sort_by_key(|p| p.0);
        for rings in remote_rings.values_mut() {
            rings.sort_unstable();
            rings.dedup();
        }

        let last_poll_at_ms = raw_polls.last().map_or(0, |p| p.at_ms);
        let mut bridged_polls = raw_polls.clone();
        bridge_breaths(&mut bridged_polls, &roster);
        let seen_floor = Floor::from_polls(&bridged_polls, &roster);
        let local_floor_raw = Floor::from_polls(&local_polls, &roster);
        let local_intervals = local_key
            .map(|local| extract_held_intervals(&local_floor_raw, local))
            .unwrap_or_default();

        *self = Self {
            synced_len: evidence.len(),
            last_poll_at_ms,
            roster,
            max_at_ms,
            renames,
            said_corrections,
            raw_polls,
            bridged_polls,
            seen_floor,
            local_polls,
            local_floor_raw,
            local_intervals,
            slow_look_ms,
            local_overlap_polls,
            remote_rings,
            any_remote_ring_seen,
            cached_heard: None,
        };
    }

    fn update_cached_heard(&mut self, keep_seen: Option<usize>) {
        let Some(keep) = keep_seen else {
            self.cached_heard = None;
            return;
        };
        let safe_seen = keep.saturating_sub(1);
        if safe_seen <= 1 {
            self.cached_heard = None;
            return;
        }
        let Some((lag_ms, trim_ms, ref mut heard, ref mut raw_heard, ref mut hs, ref mut he)) =
            self.cached_heard
        else {
            return;
        };
        if !extend_heard_tail(&self.seen_floor, heard, safe_seen, lag_ms, trim_ms)
            || !extend_heard_tail(&self.seen_floor, raw_heard, safe_seen, lag_ms, 0)
        {
            self.cached_heard = None;
            return;
        }
        let cut_raw = self.seen_floor.0[safe_seen]
            .0
            .saturating_sub(lag_ms as i64)
            .max(0) as u64;
        let keep_h = hs.partition_point(|&s| s < cut_raw).saturating_sub(1);
        hs.truncate(keep_h);
        he.truncate(keep_h);
        let r_from = hs.last().map_or(0, |&last| {
            raw_heard
                .0
                .partition_point(|&(s, _, _)| (s.max(0) as u64) <= last)
        });
        for idx in r_from..raw_heard.0.len() {
            let (s, st, _) = raw_heard.0[idx];
            if matches!(st, State::Handover(..)) {
                let s_u = s.max(0) as u64;
                let e_u = raw_heard
                    .0
                    .get(idx + 1)
                    .map_or(i64::MAX, |(n, _, _)| *n)
                    .max(0) as u64;
                hs.push(s_u);
                he.push(e_u);
            }
        }
    }

    pub(super) fn heard_pair(
        &mut self,
        lag_ms: u64,
        trim_ms: u64,
    ) -> (&Floor, &Floor, &[u64], &[u64]) {
        let needs_build = self
            .cached_heard
            .as_ref()
            .is_none_or(|(l, t, _, _, _, _)| *l != lag_ms || *t != trim_ms);
        if needs_build {
            let heard = self.seen_floor.heard(lag_ms, trim_ms);
            let raw_heard = self.seen_floor.heard(lag_ms, 0);
            let mut hs = Vec::new();
            let mut he = Vec::new();
            for (s, e, st) in raw_heard.stretches() {
                if matches!(st, State::Handover(..)) {
                    hs.push(s.max(0) as u64);
                    he.push(e.max(0) as u64);
                }
            }
            self.cached_heard = Some((lag_ms, trim_ms, heard, raw_heard, hs, he));
        }
        let (_, _, heard, raw_heard, hs, he) = self.cached_heard.as_ref().unwrap();
        (heard, raw_heard, hs, he)
    }

    pub(super) fn has_slow_look(&self, start_ms: u64, end_ms: u64) -> bool {
        let lo = start_ms.saturating_sub(POLL_MS);
        let hi = end_ms + POLL_MS;
        let idx = self.slow_look_ms.partition_point(|&at| at < lo);
        self.slow_look_ms.get(idx).is_some_and(|&at| at <= hi)
    }

    pub(super) fn is_clean_local_overlap(&self, start_ms: u64, end_ms: u64) -> bool {
        let lo = start_ms.saturating_sub(250);
        let hi = end_ms + 250;
        let i0 = self
            .local_overlap_polls
            .partition_point(|&(at, _, _)| at < lo);
        let i1 = self
            .local_overlap_polls
            .partition_point(|&(at, _, _)| at <= hi);
        let slice = &self.local_overlap_polls[i0..i1];
        !slice.is_empty()
            && slice.iter().any(|&(_, loc, _)| loc)
            && !slice.iter().any(|&(_, _, conflict)| conflict)
    }

    pub(super) fn unenrolled_ring_ms(
        &self,
        remote_keys: &[ParticipantKey],
        enrolled_keys: &[ParticipantKey],
    ) -> Vec<u64> {
        let mut out = Vec::new();
        for &key in remote_keys {
            if !enrolled_keys.contains(&key)
                && let Some(rings) = self.remote_rings.get(&key)
            {
                out.extend_from_slice(rings);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    pub(super) fn unenrolled_ring_count(
        &self,
        remote_keys: &[ParticipantKey],
        enrolled_keys: &[ParticipantKey],
    ) -> usize {
        remote_keys
            .iter()
            .filter(|k| !enrolled_keys.contains(k))
            .map(|k| self.remote_rings.get(k).map_or(0, Vec::len))
            .sum()
    }
}

fn extract_held_intervals(floor: &Floor, local: ParticipantKey) -> Vec<Interval> {
    floor
        .stretches()
        .filter(|(_, _, state)| *state == State::Held(local))
        .map(|(start, end, _)| Interval::new(start.max(0) as u64, end.max(0) as u64))
        .collect()
}

fn extend_floor_tail(
    floor: &mut Floor,
    polls: &[Poll],
    rewind: usize,
    roster: &Roster,
) -> Option<usize> {
    if rewind == 0 || polls.is_empty() {
        *floor = Floor::from_polls(polls, roster);
        return None;
    }
    let cutoff = polls[rewind].at_ms as i64;
    let idx_in_floor = floor.0.partition_point(|(s, _, _)| *s < cutoff);
    if idx_in_floor <= 1 {
        *floor = Floor::from_polls(polls, roster);
        return None;
    }
    let keep = idx_in_floor - 1;
    let restart_ms = floor.0[keep].0;
    floor.0.truncate(keep);
    let poll_from = polls.partition_point(|p| (p.at_ms as i64) < restart_ms);
    floor.extend_from_polls(polls, poll_from, roster);
    Some(keep)
}

fn extend_heard_tail(
    seen: &Floor,
    heard: &mut Floor,
    safe_seen: usize,
    lag_ms: u64,
    trim_ms: u64,
) -> bool {
    let lag = lag_ms as i64;
    let h_cut = seen.0[safe_seen].0.saturating_sub(lag);
    let h_pos = heard.0.partition_point(|(s, _, _)| *s < h_cut);
    if h_pos <= 1 {
        return false;
    }
    let h_s = heard.0[h_pos - 1].0;
    let m = seen
        .0
        .partition_point(|(s, _, _)| s.saturating_sub(lag) <= h_s)
        .saturating_sub(1);
    if m == 0 {
        return false;
    }
    let m_start = seen.0[m].0.saturating_sub(lag);
    let h_trunc = heard.0.partition_point(|(s, _, _)| *s < m_start);
    if h_trunc == 0 {
        return false;
    }
    heard.0.truncate(h_trunc);
    seen.extend_heard_into(heard, m, lag_ms, trim_ms);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::speakers::evidence::{Participant, Untrusted};

    fn key(n: u32) -> ParticipantKey {
        ParticipantKey::numbered(n)
    }

    fn participant(n: u32, name: &str, is_local: bool, at_ms: u64) -> Evidence {
        Evidence::Participant(Participant {
            key: key(n),
            name: SpeakerName::parse(name),
            is_local,
            at_ms,
        })
    }

    #[test]
    fn incremental_sync_matches_from_slice_across_breaths_handovers_and_resets() {
        let mut all = vec![
            participant(1, "Carol", true, 0),
            participant(2, "Alice", false, 0),
            participant(3, "Bob", false, 0),
        ];
        let mut inc = PreparedEvidence::default();
        inc.sync(&all, EvidenceUpdate::Reset);

        // Stream 400 polls in small batches exercising breaths, local cuts,
        // slow looks, handovers, and untrusted polls.
        for batch in 0..20_u64 {
            let from_index = all.len();
            for step in 0..20_u64 {
                let idx = batch * 20 + step;
                let at_ms = idx * 250;
                let ev = if idx == 77 {
                    Evidence::Untrusted {
                        at_ms,
                        reason: Untrusted::WindowHidden,
                    }
                } else {
                    let holder = match idx % 24 {
                        0..=5 => Some(key(2)),
                        6 => None, // breath inside Alice's hold
                        7..=10 => Some(key(2)),
                        11..=15 => Some(key(3)), // handover Alice -> Bob
                        16..=19 => Some(key(1)), // local cut
                        _ => None,
                    };
                    Evidence::Floor {
                        at_ms,
                        holder,
                        local_speaking: holder == Some(key(1)) || idx % 24 == 10,
                        took_ms: if idx % 31 == 0 { 450 } else { 10 },
                    }
                };
                all.push(ev);
            }
            inc.sync(&all, EvidenceUpdate::Appended { from_index });
            let mut full = PreparedEvidence::from_slice(&all);

            assert_eq!(inc.seen_floor, full.seen_floor, "batch {batch}");
            assert_eq!(inc.local_intervals, full.local_intervals, "batch {batch}");
            assert_eq!(inc.slow_look_ms, full.slow_look_ms, "batch {batch}");
            assert_eq!(
                inc.local_overlap_polls, full.local_overlap_polls,
                "batch {batch}"
            );
            let (ih, ir, ihs, ihe) = inc.heard_pair(500, 1_000);
            let (fh, fr, fhs, fhe) = full.heard_pair(500, 1_000);
            assert_eq!(ih, fh, "heard batch {batch}");
            assert_eq!(ir, fr, "raw_heard batch {batch}");
            assert_eq!(ihs, fhs, "handover_starts batch {batch}");
            assert_eq!(ihe, fhe, "handover_ends batch {batch}");
        }

        // Mid-call participant join falls back cleanly to full rebuild.
        let from_index = all.len();
        all.push(participant(4, "Dana", false, 100_500));
        inc.sync(&all, EvidenceUpdate::Appended { from_index });
        let full = PreparedEvidence::from_slice(&all);
        assert_eq!(inc.roster.named_remotes(), full.roster.named_remotes());
        assert_eq!(inc.seen_floor, full.seen_floor);
    }
}
