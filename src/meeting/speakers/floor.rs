//! Who held the floor, and when, as far as the evidence shows.
//!
//! A call app marks one person as speaking at a time. The reader looks
//! about twice a second, so what Hex has is a row of looks, and this module
//! turns them into stretches of time: someone held the floor, nobody did,
//! it was passing from one to another, or Hex could not tell.
//!
//! A look vouches for the time up to the next look only when that look came
//! soon enough. Everything else is unknown, and unknown is the worst a
//! stretch can be: nothing in it is named, and it counts against naming
//! what is beside it. That is what makes thin evidence safe. At the
//! reader's pace, taking a look away, or distrusting it, can only turn
//! stretches unknown.

#[cfg(test)]
use super::evidence::Interval;
use super::evidence::{Evidence, Participant, ParticipantKey, Untrusted};

/// How often the reader looks at the call window.
pub(super) const POLL_MS: u64 = 500;

/// How long one look vouches for: one and a half of the reader's half
/// seconds. Two looks further apart than this have a hole between them.
pub(super) const POLL_REACH_MS: u64 = POLL_MS + POLL_MS / 2;

/// The longest span between two looks of the same remote holder across
/// `Nobody` looks that counts as a mid-sentence breath rather than the end
/// of a hold: one second (one `Nobody` look at 500 ms polling, or up to nine
/// at 100 ms leaf polling).
const BREATH_SPAN_MS: u64 = 2 * POLL_MS + POLL_MS / 2;

/// A look whose read took longer than this may carry a stale speaking mark
/// from a frozen renderer, so it counts as cut short.
pub(super) const MAX_LOOK_MS: u64 = 600;

/// Everyone the call app showed on the call.
#[derive(Clone, Default)]
pub(super) struct Roster(Vec<Participant>);

impl Roster {
    /// One person for each key, as the call app last showed them. The
    /// reader writes someone again when the app shows them differently, so
    /// the last line says whether they are the user, and the last line
    /// with a usable name says what they are called: a name that arrives
    /// after the tile does is theirs, and a later look that shows no name
    /// takes none away. They joined when they were first seen.
    pub(super) fn of(evidence: &[Evidence]) -> Self {
        let mut people: Vec<Participant> = Vec::new();
        for line in evidence {
            let Evidence::Participant(shown) = line else {
                continue;
            };
            match people.iter_mut().find(|known| known.key == shown.key) {
                Some(known) => {
                    known.is_local = shown.is_local;
                    if shown.name.is_some() {
                        known.name.clone_from(&shown.name);
                    }
                }
                None => people.push(shown.clone()),
            }
        }
        Self(people)
    }

    pub(super) fn person(&self, key: ParticipantKey) -> Option<&Participant> {
        self.0.iter().find(|person| person.key == key)
    }

    /// Whether `key` is someone on the call other than the user.
    pub(super) fn is_remote(&self, key: ParticipantKey) -> bool {
        self.person(key).is_some_and(|person| !person.is_local)
    }

    /// The one remote person, when the whole recording showed exactly one.
    pub(super) fn only_remote(&self) -> Option<ParticipantKey> {
        let mut remote = self.0.iter().filter(|person| !person.is_local);
        let only = remote.next()?;
        remote.next().is_none().then_some(only.key)
    }

    pub(super) fn local(&self) -> Option<ParticipantKey> {
        let local = self.0.iter().find(|person| person.is_local)?;
        Some(local.key)
    }

    pub(super) fn named_remotes(&self) -> Vec<ParticipantKey> {
        self.0
            .iter()
            .filter(|person| !person.is_local && person.name.is_some())
            .map(|person| person.key)
            .collect()
    }
}

/// Why Hex cannot tell who held the floor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Blind {
    /// No look covers the time.
    Unobserved,
    /// A look does, and it could not be trusted.
    Untrusted(Untrusted),
}

/// What one look saw.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Look {
    Holder(ParticipantKey),
    /// Only the local user's tile was lit: nobody remote holds `system.wav`,
    /// and a fresh local turn cuts short the prior remote speaker's mark.
    Local,
    Nobody,
    Blind(Blind),
}

/// One timed look at the call window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Poll {
    pub(super) at_ms: u64,
    pub(super) look: Look,
    pub(super) local_speaking: bool,
}

/// The floor over one stretch of time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum State {
    /// Two looks running agree that this person holds it.
    Held(ParticipantKey),
    /// This person was last to hold it and has likely stopped: the mark
    /// lingers after its owner goes quiet.
    Tail(ParticipantKey),
    /// Nobody held it at one look and this person at the next.
    Onset(ParticipantKey),
    /// It passed from the first person to the second between two looks.
    Handover(ParticipantKey, ParticipantKey),
    Nobody,
    Unknown(Blind),
}

impl State {
    /// Whether this stretch says the floor was, or may have been, someone
    /// else's than `who`'s.
    pub(super) fn against(self, who: ParticipantKey) -> bool {
        match self {
            Self::Held(other) | Self::Tail(other) | Self::Onset(other) => other != who,
            Self::Handover(from, to) => from != who && to != who,
            Self::Unknown(_) => true,
            Self::Nobody => false,
        }
    }

    fn between(before: Poll, after: Poll, roster: &Roster) -> Self {
        match (before.look, after.look) {
            (Look::Blind(why), _) | (_, Look::Blind(why)) => Self::Unknown(why),
            (Look::Holder(from), Look::Holder(to)) if from == to => Self::Held(from),
            // When the user's tile is tracked independently (as in Slack), a
            // remote speaker dropping back to the already-speaking user is the
            // remote mark lingering out rather than a handover that cut it
            // short, and a remote speaker starting while the user already talks
            // is an onset rather than a handover.
            (Look::Holder(from), Look::Holder(to))
                if before.local_speaking && roster.is_remote(from) && !roster.is_remote(to) =>
            {
                Self::Tail(from)
            }
            (Look::Holder(from), Look::Holder(to))
                if before.local_speaking
                    && after.local_speaking
                    && !roster.is_remote(from)
                    && roster.is_remote(to) =>
            {
                Self::Onset(to)
            }
            (Look::Holder(from), Look::Holder(to)) => Self::Handover(from, to),
            (Look::Holder(from), Look::Nobody | Look::Local) => Self::Tail(from),
            (Look::Nobody | Look::Local, Look::Holder(to)) => Self::Onset(to),
            (Look::Nobody | Look::Local, Look::Nobody | Look::Local) => Self::Nobody,
        }
    }
}

pub(super) fn remote_poll(line: &Evidence, roster: &Roster) -> Option<Poll> {
    match line {
        Evidence::Floor { at_ms, took_ms, .. } if *took_ms > MAX_LOOK_MS => Some(Poll {
            at_ms: *at_ms,
            look: Look::Blind(Blind::Untrusted(Untrusted::CutShort)),
            local_speaking: false,
        }),
        Evidence::Floor {
            at_ms,
            holder,
            local_speaking,
            ..
        } => Some(Poll {
            at_ms: *at_ms,
            // The local user is recorded on the microphone track, never
            // on `system.wav`, so a lone local speaking mark means no
            // remote tile is lit rather than a competing remote speaker.
            look: match holder {
                Some(holder) if roster.is_remote(*holder) => Look::Holder(*holder),
                Some(holder) if roster.person(*holder).is_some() => Look::Local,
                Some(_) => Look::Blind(Blind::Unobserved),
                None => Look::Nobody,
            },
            local_speaking: *local_speaking,
        }),
        Evidence::Untrusted { at_ms, reason } => Some(Poll {
            at_ms: *at_ms,
            look: Look::Blind(Blind::Untrusted(*reason)),
            local_speaking: false,
        }),
        Evidence::Participant(_) | Evidence::Correction(_) => None,
    }
}

pub(super) fn local_poll(line: &Evidence, roster: &Roster, local: ParticipantKey) -> Option<Poll> {
    match line {
        Evidence::Floor { at_ms, took_ms, .. } if *took_ms > MAX_LOOK_MS => Some(Poll {
            at_ms: *at_ms,
            look: Look::Blind(Blind::Untrusted(Untrusted::CutShort)),
            local_speaking: false,
        }),
        Evidence::Floor {
            at_ms,
            holder,
            local_speaking,
            ..
        } => Some(Poll {
            at_ms: *at_ms,
            look: if *local_speaking || *holder == Some(local) {
                Look::Holder(local)
            } else if holder.is_some_and(|holder| roster.person(holder).is_none()) {
                Look::Blind(Blind::Unobserved)
            } else {
                Look::Nobody
            },
            local_speaking: false,
        }),
        Evidence::Untrusted { at_ms, reason } => Some(Poll {
            at_ms: *at_ms,
            look: Look::Blind(Blind::Untrusted(*reason)),
            local_speaking: false,
        }),
        Evidence::Participant(_) | Evidence::Correction(_) => None,
    }
}

/// The floor across a whole recording: each state holds from its time until
/// the next one's. Times are signed because speech can be placed before the
/// first look.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Floor(pub(super) Vec<(i64, State, bool)>);

impl Floor {
    /// The floor as the reader saw it, on the call app's own timing. A look
    /// that names someone the call app never showed is no look.
    #[cfg(test)]
    pub(super) fn seen(evidence: &[Evidence], roster: &Roster) -> Self {
        let mut polls = evidence
            .iter()
            .filter_map(|line| remote_poll(line, roster))
            .collect::<Vec<_>>();
        polls.sort_by_key(|poll| poll.at_ms);
        bridge_breaths(&mut polls, roster);
        Self::from_polls(&polls, roster)
    }

    pub(super) fn from_polls(polls: &[Poll], roster: &Roster) -> Self {
        let mut floor = Self(vec![(i64::MIN, State::Unknown(Blind::Unobserved), false)]);
        floor.extend_from_polls(polls, 0, roster);
        floor
    }

    pub(super) fn extend_from_polls(&mut self, polls: &[Poll], from_index: usize, roster: &Roster) {
        for index in from_index..polls.len() {
            let poll = polls[index];
            let (state, cut_by_local) = match polls.get(index + 1) {
                Some(next) if next.at_ms - poll.at_ms <= POLL_REACH_MS => {
                    let cut = matches!(poll.look, Look::Holder(who) if roster.is_remote(who))
                        && !poll.local_speaking
                        && next.look == Look::Local;
                    (State::between(poll, *next, roster), cut)
                }
                _ => (State::Unknown(Blind::Unobserved), false),
            };
            self.push_with_cut(poll.at_ms as i64, state, cut_by_local);
        }
    }

    /// The floor as it bears on what was heard. The call app marks a
    /// speaker `lag_ms` after they start, so every stretch moves that much
    /// earlier. And where a hold ends without passing straight to someone
    /// else, its last `trim_ms` may be the mark lingering, so that much of
    /// it becomes a tail (none when `trim_ms` is no more than `lag_ms`).
    pub(super) fn heard(&self, lag_ms: u64, trim_ms: u64) -> Self {
        let mut heard = Self(Vec::new());
        self.extend_heard_into(&mut heard, 0, lag_ms, trim_ms);
        heard
    }

    pub(super) fn extend_heard_into(
        &self,
        heard: &mut Self,
        from_index: usize,
        lag_ms: u64,
        trim_ms: u64,
    ) {
        let (lag, trim) = (lag_ms as i64, trim_ms as i64);
        for index in from_index..self.0.len() {
            let (raw_start, state, _) = self.0[index];
            let end = self.0.get(index + 1).map_or(i64::MAX, |(next, _, _)| *next);
            let start = raw_start.saturating_sub(lag);
            heard.push(start, state);
            if let State::Held(who) = state {
                let passed_on = matches!(
                    self.0.get(index + 1),
                    Some((_, State::Handover(..), _)) | Some((_, State::Tail(_), true))
                );
                let lingers_from = end.saturating_sub(trim.max(lag)).max(start);
                if !passed_on && lingers_from < end.saturating_sub(lag) {
                    heard.push(lingers_from, State::Tail(who));
                }
            }
        }
    }

    /// The floor at one moment.
    pub(super) fn at(&self, ms: u64) -> State {
        let after = self.0.partition_point(|(start, _, _)| *start <= ms as i64);
        self.0[after.saturating_sub(1)].1
    }

    /// Every stretch overlapping `[from_ms, to_ms]` (`start <= to && end > from`),
    /// located in `O(log F + k)` via binary search.
    pub(super) fn stretches_within(
        &self,
        from_ms: u64,
        to_ms: u64,
    ) -> impl Iterator<Item = (i64, i64, State)> + '_ {
        let (from, to) = (from_ms as i64, to_ms as i64);
        let first = self
            .0
            .partition_point(|(start, _, _)| *start <= from)
            .saturating_sub(1);
        let end_idx = self.0.partition_point(|(start, _, _)| *start <= to);
        (first..end_idx).filter_map(move |index| {
            let (start, state, _) = self.0[index];
            let end = self.0.get(index + 1).map_or(i64::MAX, |(next, _, _)| *next);
            (start <= to && end > from).then_some((start, end, state))
        })
    }

    /// Every state the floor was in between two moments, ends included.
    pub(super) fn within(&self, from_ms: u64, to_ms: u64) -> impl Iterator<Item = State> + '_ {
        self.stretches_within(from_ms, to_ms)
            .map(|(_, _, state)| state)
    }

    /// Each stretch with its start and end. One that lasts no time at all
    /// still appears: it is skipped by every question about a moment.
    pub(super) fn stretches(&self) -> impl Iterator<Item = (i64, i64, State)> + '_ {
        self.0.iter().enumerate().map(|(index, (start, state, _))| {
            let end = self.0.get(index + 1).map_or(i64::MAX, |(next, _, _)| *next);
            (*start, end, *state)
        })
    }

    fn push(&mut self, start: i64, state: State) {
        self.push_with_cut(start, state, false);
    }

    fn push_with_cut(&mut self, start: i64, state: State, cut: bool) {
        match self.0.last_mut() {
            Some((_, last, last_cut)) if *last == state => {
                *last_cut |= cut;
            }
            _ => self.0.push((start, state, cut)),
        }
    }
}

/// Gives a breath to the person who held the floor either side of it: a
/// run of at most [`BREATH_LOOKS`] looks showing nobody, with the same
/// person at the look just before and the look just after, and every look
/// within reach of the next. Without this, the blink would end the hold,
/// and the last of the words before it would be read as a lingering mark.
/// A run between two different people, beside a look that could not be
/// trusted, across a hole, or longer than a breath stays as it was seen.
/// So does the user's own tile: calibration measures it against the
/// microphone as the call app showed it.
pub(super) fn bridge_breaths(polls: &mut [Poll], roster: &Roster) {
    let mut index = 0;
    while index < polls.len() {
        let run = polls[index..]
            .iter()
            .take_while(|poll| matches!(poll.look, Look::Nobody | Look::Local))
            .count();
        if run == 0 {
            index += 1;
            continue;
        }
        let (start, end) = (index, index + run);
        index = end;
        let (Some(before), Some(after)) = (start.checked_sub(1), polls.get(end)) else {
            continue;
        };
        let (Look::Holder(was), Look::Holder(is)) = (polls[before].look, after.look) else {
            continue;
        };
        let near = polls[before..=end]
            .windows(2)
            .all(|pair| pair[1].at_ms - pair[0].at_ms <= POLL_REACH_MS);
        let span_ms = after.at_ms.saturating_sub(polls[before].at_ms);
        if was == is && roster.is_remote(was) && span_ms <= BREATH_SPAN_MS && near {
            for poll in &mut polls[start..end] {
                poll.look = Look::Holder(was);
            }
        }
    }
}

/// When the user's own tile was marked as speaking, on the call app's
/// timing: what [`calibrate`](super::calibrate::calibrate) compares with
/// the microphone.
#[cfg(test)]
pub fn local_floor(evidence: &[Evidence]) -> Vec<Interval> {
    let roster = Roster::of(evidence);
    let Some(local) = roster.local() else {
        return Vec::new();
    };
    let mut polls = evidence
        .iter()
        .filter_map(|line| local_poll(line, &roster, local))
        .collect::<Vec<_>>();
    polls.sort_by_key(|poll| poll.at_ms);
    // Calibration reads the user's own tile as the call app showed it, without
    // bridging blinks.
    Floor::from_polls(&polls, &roster)
        .stretches()
        .filter(|(_, _, state)| *state == State::Held(local))
        .map(|(start, end, _)| Interval::new(start.max(0) as u64, end.max(0) as u64))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::SpeakerName;
    use crate::meeting::speakers::evidence::Untrusted;

    fn key(number: u32) -> ParticipantKey {
        ParticipantKey::numbered(number)
    }

    fn shown(number: u32, name: &str, is_local: bool, at_ms: u64) -> Evidence {
        Evidence::Participant(Participant {
            key: key(number),
            name: SpeakerName::parse(name),
            is_local,
            at_ms,
        })
    }

    /// Ana is recording, with Ben and Cy. Each look is a holder's number,
    /// 0 for nobody, or `None` for one that could not be trusted, every
    /// half second from 0 unless its time is given.
    fn floor_of(looks: &[(u64, Option<u32>)]) -> Floor {
        let mut evidence = vec![
            shown(1, "Ana", true, 0),
            shown(2, "Ben", false, 0),
            shown(3, "Cy", false, 0),
        ];
        evidence.extend(looks.iter().map(|(at_ms, look)| match look {
            Some(0) => Evidence::Floor {
                at_ms: *at_ms,
                holder: None,
                local_speaking: false,
                took_ms: 0,
            },
            Some(number) => Evidence::Floor {
                at_ms: *at_ms,
                holder: Some(key(*number)),
                local_speaking: false,
                took_ms: 0,
            },
            None => Evidence::Untrusted {
                at_ms: *at_ms,
                reason: Untrusted::WindowHidden,
            },
        }));
        Floor::seen(&evidence, &Roster::of(&evidence))
    }

    fn every_half_second(looks: &[Option<u32>]) -> Vec<(u64, Option<u32>)> {
        let times = (0..).map(|look| look * POLL_MS);
        times.zip(looks.iter().copied()).collect()
    }

    fn states(floor: &Floor) -> Vec<State> {
        floor.0.iter().map(|(_, state, _)| *state).collect()
    }

    #[test]
    fn one_look_of_nobody_inside_a_hold_is_a_breath() {
        let ben = State::Held(key(2));
        let mut looks = [Some(2); 8];
        looks[2] = Some(0);
        let floor = floor_of(&every_half_second(&looks));
        let unobserved = State::Unknown(Blind::Unobserved);
        assert_eq!(states(&floor), [unobserved, ben, unobserved]);
        // So the words before the breath are no lingering mark: the only
        // tail is at the end of the hold.
        let heard = floor.heard(500, 1_500);
        assert!(heard.within(0, 1_900).all(|state| state == ben));
        assert_eq!(heard.at(2_100), State::Tail(key(2)));
    }

    #[test]
    fn nobody_between_two_people_or_for_longer_than_a_breath_ends_the_hold() {
        let unobserved = State::Unknown(Blind::Unobserved);
        let (ben, cy) = (key(2), key(3));
        // Ben, nobody, Cy.
        let between = floor_of(&every_half_second(&[Some(2), Some(2), Some(0), Some(3)]));
        assert_eq!(
            states(&between),
            [
                unobserved,
                State::Held(ben),
                State::Tail(ben),
                State::Onset(cy),
                unobserved
            ]
        );
        // Ben, nobody for two looks, Ben again.
        let silence = floor_of(&every_half_second(&[
            Some(2),
            Some(2),
            Some(0),
            Some(0),
            Some(2),
        ]));
        assert_eq!(
            states(&silence),
            [
                unobserved,
                State::Held(ben),
                State::Tail(ben),
                State::Nobody,
                State::Onset(ben),
                unobserved
            ]
        );
    }

    #[test]
    fn nobody_beside_a_look_that_could_not_be_trusted_or_a_hole_ends_the_hold() {
        let ben = key(2);
        let hidden = State::Unknown(Blind::Untrusted(Untrusted::WindowHidden));
        // An untrusted look on either side of the one that showed nobody.
        for looks in [
            [Some(2), Some(2), None, Some(0), Some(2)],
            [Some(2), Some(0), None, Some(2), Some(2)],
        ] {
            let floor = floor_of(&every_half_second(&looks));
            assert!(states(&floor).contains(&hidden), "{looks:?}");
            assert!(
                states(&floor)
                    .iter()
                    .any(|state| matches!(state, State::Tail(_) | State::Onset(_))),
                "{looks:?}"
            );
        }
        // The user's own tile is decoupled from the remote floor (Nobody) and
        // read without bridging by `local_floor`.
        let ana_evidence = [
            shown(1, "Ana", true, 0),
            Evidence::Floor {
                at_ms: 0,
                holder: Some(key(1)),
                local_speaking: true,
                took_ms: 0,
            },
            Evidence::Floor {
                at_ms: 500,
                holder: Some(key(1)),
                local_speaking: true,
                took_ms: 0,
            },
            Evidence::Floor {
                at_ms: 1_000,
                holder: None,
                local_speaking: false,
                took_ms: 0,
            },
            Evidence::Floor {
                at_ms: 1_500,
                holder: Some(key(1)),
                local_speaking: true,
                took_ms: 0,
            },
        ];
        assert_eq!(local_floor(&ana_evidence), [Interval::new(0, 500)]);
        // A look missing before the one that showed nobody.
        let hole = floor_of(&[(0, Some(2)), (1_000, Some(0)), (1_500, Some(2))]);
        assert_eq!(
            states(&hole),
            [
                State::Unknown(Blind::Unobserved),
                State::Onset(ben),
                State::Unknown(Blind::Unobserved),
            ]
        );
    }

    fn name_of(roster: &Roster, number: u32) -> Option<&str> {
        let name = roster.person(key(number))?.name.as_ref()?;
        Some(name.as_str())
    }

    #[test]
    fn someone_written_again_keeps_the_latest_usable_name() {
        let evidence = [
            // The tile came before its name did.
            shown(1, "", false, 0),
            shown(2, "Bob", false, 0),
            shown(3, "Carol", true, 0),
            shown(1, "Alice", false, 500),
            // The app comes to show another name, and then for a look none.
            shown(2, "Bob B.", false, 1_000),
            shown(2, "", false, 1_500),
            // And shows someone else as the user.
            shown(3, "Carol", false, 2_000),
        ];
        let roster = Roster::of(&evidence);
        assert_eq!(name_of(&roster, 1), Some("Alice"));
        assert_eq!(name_of(&roster, 2), Some("Bob B."));
        assert_eq!(name_of(&roster, 3), Some("Carol"));
        assert_eq!(name_of(&roster, 4), None);
        // Each is one person, who joined when first seen, and is the user
        // or not as last shown.
        assert_eq!(roster.0.len(), 3);
        assert_eq!(roster.person(key(1)).unwrap().at_ms, 0);
        assert!(roster.is_remote(key(3)) && roster.local().is_none());
        assert_eq!(roster.only_remote(), None);

        // Someone never shown with a usable name stays without one.
        let nameless = Roster::of(&[shown(1, "", false, 0), shown(1, "You", false, 500)]);
        assert_eq!(name_of(&nameless, 1), None);
        assert_eq!(nameless.only_remote(), Some(key(1)));
    }

    #[test]
    fn local_floor_follows_the_user_through_simultaneous_remote_speech() {
        let mut evidence = vec![
            shown(1, "Ana", true, 0),
            shown(2, "Ben", false, 0),
            shown(3, "Cy", false, 0),
        ];
        // Ana starts alone, Ben joins, then Cy joins too (holder becomes None),
        // then Ben and Cy drop out while Ana keeps talking, then Ana stops.
        let looks = [
            (0, None, false),
            (500, Some(1), true),
            (1_000, Some(2), true),
            (1_500, None, true),
            (2_000, Some(1), true),
            (2_500, None, false),
            // Legacy shape: local_speaking omitted (false), holder is Ana.
            (5_000, Some(1), false),
            (5_500, Some(1), false),
            (6_000, None, false),
        ];
        evidence.extend(
            looks
                .into_iter()
                .map(|(at_ms, holder, local_speaking)| Evidence::Floor {
                    at_ms,
                    holder: holder.map(key),
                    local_speaking,
                    took_ms: 0,
                }),
        );
        assert_eq!(
            local_floor(&evidence),
            [Interval::new(500, 2_000), Interval::new(5_000, 5_500)]
        );
    }

    #[test]
    fn remote_floor_trims_tail_when_dropping_back_to_already_speaking_user() {
        let mut evidence = vec![
            shown(1, "Ana", true, 0),
            shown(2, "Ben", false, 0),
            shown(3, "Cy", false, 0),
        ];
        // Ana speaks throughout; Ben speaks in the middle (1_000..=3_000).
        let looks = [
            (0, Some(1), true),
            (500, Some(1), true),
            (1_000, Some(2), true),
            (1_500, Some(2), true),
            (2_000, Some(2), true),
            (2_500, Some(2), true),
            (3_000, Some(2), true),
            (3_500, Some(1), true),
            (4_000, Some(1), true),
        ];
        evidence.extend(
            looks
                .into_iter()
                .map(|(at_ms, holder, local_speaking)| Evidence::Floor {
                    at_ms,
                    holder: holder.map(key),
                    local_speaking,
                    took_ms: 0,
                }),
        );
        let roster = Roster::of(&evidence);
        let floor = Floor::seen(&evidence, &roster);
        let ben = key(2);
        let unobserved = State::Unknown(Blind::Unobserved);
        // Ana is the local user, so she is `Nobody` on the remote floor:
        // entering Ben is an Onset and leaving Ben back to Ana is a Tail.
        assert_eq!(
            states(&floor),
            [
                unobserved,
                State::Nobody,
                State::Onset(ben),
                State::Held(ben),
                State::Tail(ben),
                State::Nobody,
                unobserved,
            ]
        );
        // Because Ben ended in a Tail rather than a Handover, `heard` trims
        // Ben's lingering tail (last 1_000 ms before 3_000 -> 2_000..2_500).
        let heard = floor.heard(500, 1_000);
        assert_eq!(heard.at(1_500), State::Held(ben));
        assert_eq!(heard.at(2_200), State::Tail(ben));
    }

    #[test]
    fn local_blink_inside_remote_hold_bridges_and_slow_look_is_cut_short() {
        // Ben holds the floor while Ana's local tile lights for one poll in the middle.
        let floor = floor_of(&every_half_second(&[
            Some(2),
            Some(2),
            Some(1),
            Some(2),
            Some(2),
        ]));
        let unobserved = State::Unknown(Blind::Unobserved);
        assert_eq!(
            states(&floor),
            [unobserved, State::Held(key(2)), unobserved]
        );

        // A look whose AX read took > MAX_LOOK_MS (600 ms) becomes Untrusted(CutShort).
        let slow = [
            shown(1, "Ana", true, 0),
            shown(2, "Ben", false, 0),
            Evidence::Floor {
                at_ms: 0,
                holder: Some(key(2)),
                local_speaking: false,
                took_ms: 50,
            },
            Evidence::Floor {
                at_ms: 500,
                holder: Some(key(2)),
                local_speaking: false,
                took_ms: 750,
            },
            Evidence::Floor {
                at_ms: 1_000,
                holder: Some(key(2)),
                local_speaking: false,
                took_ms: 40,
            },
        ];
        let roster = Roster::of(&slow);
        let seen = Floor::seen(&slow, &roster);
        assert!(states(&seen).contains(&State::Unknown(Blind::Untrusted(Untrusted::CutShort))));
    }

    #[test]
    fn hundred_millisecond_polls_bridge_subsecond_breath() {
        let mut evidence = vec![shown(1, "Ana", true, 0), shown(2, "Ben", false, 0)];
        for step in 0..=20 {
            let at_ms = step * 100;
            let holder = if (700..=900).contains(&at_ms) {
                None
            } else {
                Some(key(2))
            };
            evidence.push(Evidence::Floor {
                at_ms,
                holder,
                local_speaking: false,
                took_ms: 4,
            });
        }
        let roster = Roster::of(&evidence);
        let floor = Floor::seen(&evidence, &roster);
        assert_eq!(
            states(&floor),
            [
                State::Unknown(Blind::Unobserved),
                State::Held(key(2)),
                State::Unknown(Blind::Unobserved),
            ]
        );
    }
}
