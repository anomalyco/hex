//! Naming a meeting's transcript from the evidence in its folder.
//!
//! This is where the pieces meet. The lines give when each side spoke, the
//! evidence gives who the call app showed speaking, the user's own tile is
//! checked against the user's own microphone ([`calibrate`]), each stretch
//! of remote speech is given to one person or to nobody ([`resolve`]), and
//! the lines take their names ([`name_lines`]).
//!
//! It runs at two moments. While a meeting records, [`LiveNames`] names
//! each in-call transcript as it is written, and hands the speaker table to
//! the recorder, which owns the manifest. When the recording is over,
//! [`name_transcript_timed`] uses the same audio features but recomputes
//! assignments from the final evidence. What a line was called a moment
//! ago is never an input, and both keep the ids the meeting
//! has already given ([`Named::keeping_ids`]), so a reader that catches the
//! table and the lines between their two writes sees `Them`, never the
//! wrong name.
//!
//! Names start with the first remote line. Until the user's own tile has
//! lit five times there is too little to judge the call by, and the floor
//! is placed on the assumed timing ([`Calibration::Unproven`]); after
//! that, on what this call measured, or not at all if the tile and the
//! microphone disagree.
//!
//! Nothing is named unless Labs › Speaker names is on and the meeting has
//! evidence: every other transcript comes back as it went in.
//!
//! What is logged is counts and reasons ([`Summary`]), never a name.

use std::mem::discriminant;
use std::path::Path;
use std::sync::{Arc, Mutex};

use super::Speakers;
use super::calibrate::{
    Calibration, CalibrationReading, LIVE_SETTLE_HORIZON_MS, Timing, calibrate, calibrate_settled,
};
use super::diarize::FinalPass;
use super::diarize::fuse::{self, FuseEvidence};
#[cfg(test)]
use super::evidence::Evidence;
use super::evidence::{self, EvidenceReader, EvidenceUpdate, Interval};
#[cfg(test)]
use super::floor::local_floor;
#[cfg(test)]
use super::handoff::proportional_words;
use super::handoff::resolve_entries_prepared;
use super::model;
use super::names::{Named, name_lines_prepared};
use super::prepared::PreparedEvidence;
use super::resolve::{Attribution, Said, Why, WhyNot};
use super::voiceprints::{CarriedVoiceBank, SessionVoiceCache, refine_with_voiceprints_prepared};
use crate::meeting::entry::WordTiming;
use crate::meeting::{MeetingManifest, MeetingSource, TranscriptEntry};

/// Microphone lines closer than this are one stretch of the user talking,
/// as remote words closer than this are one span to the resolver.
const SPEECH_GAP_MS: u64 = 300;

/// What naming one transcript came to: counts and reasons, and nothing of
/// who anyone is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Summary {
    pub calibration: Calibration,
    /// Lines heard on the remote track, and how many of them took a name.
    pub remote_lines: usize,
    pub named_lines: usize,
    /// People who ended up on a line.
    pub speakers: usize,
    /// Stretches of remote speech given to someone, by why.
    pub held_floor: usize,
    pub only_remote_participant: usize,
    pub corrected: usize,
    /// Stretches given to nobody, by why not.
    pub unsure: usize,
    pub unhealthy: usize,
    pub no_evidence: usize,
    pub untrusted: usize,
    pub nobody_held_floor: usize,
    pub local_held_floor: usize,
    pub floor_changed: usize,
    pub mixed: usize,
}

impl Summary {
    fn of(calibration: Calibration, attributions: &[Attribution], named: &Named) -> Self {
        let remote = |entry: &&TranscriptEntry| entry.source == MeetingSource::System;
        let mut summary = Self {
            calibration,
            remote_lines: named.entries.iter().filter(remote).count(),
            named_lines: named
                .entries
                .iter()
                .filter(|entry| entry.speaker.is_some())
                .count(),
            speakers: named.speakers.0.len(),
            held_floor: 0,
            only_remote_participant: 0,
            corrected: 0,
            unsure: 0,
            unhealthy: 0,
            no_evidence: 0,
            untrusted: 0,
            nobody_held_floor: 0,
            local_held_floor: 0,
            floor_changed: 0,
            mixed: 0,
        };
        for attribution in attributions {
            *match attribution.said {
                Said::By(_, Why::HeldFloor) => &mut summary.held_floor,
                Said::By(_, Why::OnlyRemoteParticipant) => &mut summary.only_remote_participant,
                Said::By(_, Why::Corrected) => &mut summary.corrected,
                Said::ByNobody(WhyNot::Corrected) => &mut summary.unsure,
                Said::ByNobody(WhyNot::Unhealthy) => &mut summary.unhealthy,
                Said::ByNobody(WhyNot::NoEvidence) => &mut summary.no_evidence,
                Said::ByNobody(WhyNot::Untrusted(_)) => &mut summary.untrusted,
                Said::ByNobody(WhyNot::NobodyHeldFloor) => &mut summary.nobody_held_floor,
                Said::ByNobody(WhyNot::LocalHeldFloor) => &mut summary.local_held_floor,
                Said::ByNobody(WhyNot::FloorChanged) => &mut summary.floor_changed,
            } += 1;
        }
        summary
    }

    fn log(&self, meeting: &str, pass: &'static str) {
        tracing::info!(
            meeting,
            pass,
            calibration = ?self.calibration,
            remote_lines = self.remote_lines,
            named_lines = self.named_lines,
            speakers = self.speakers,
            held_floor = self.held_floor,
            only_remote_participant = self.only_remote_participant,
            corrected = self.corrected,
            unsure = self.unsure,
            unhealthy = self.unhealthy,
            no_evidence = self.no_evidence,
            untrusted = self.untrusted,
            nobody_held_floor = self.nobody_held_floor,
            local_held_floor = self.local_held_floor,
            floor_changed = self.floor_changed,
            mixed = self.mixed,
            "meeting speakers named"
        );
    }
}

/// Names `entries`, a whole transcript on the recording's clock, from
/// `evidence`. A pure function of the two.
#[cfg(test)]
fn derive(entries: &[TranscriptEntry], evidence: &[Evidence]) -> (Named, Summary) {
    derive_timed(entries, &[], evidence)
}

/// Consecutive severely degraded live passes required to drop an already
/// proven `Healthy` call to `Unhealthy`.
const HYSTERESIS_UNHEALTHY_STREAK: u8 = 3;

/// Stateful live calibration hysteresis preventing in-flight microphone lag
/// and boundary oscillations around 80% from flashing live names to `Them`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CalibrationHysteresis {
    last_healthy: Option<Timing>,
    unhealthy_streak: u8,
}

impl CalibrationHysteresis {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn is_healthy(&self) -> bool {
        self.last_healthy.is_some() && self.unhealthy_streak < HYSTERESIS_UNHEALTHY_STREAK
    }

    pub(super) fn stabilize(&mut self, reading: CalibrationReading) -> Calibration {
        if let Calibration::Healthy(timing) = reading.calibration {
            self.last_healthy = Some(timing);
            self.unhealthy_streak = 0;
            return Calibration::Healthy(timing);
        }
        let Some(prev_timing) = self.last_healthy else {
            return reading.calibration;
        };
        let severely_degraded = match reading.settled_ratio {
            Some((explained_ms, lit_ms)) => lit_ms > 0 && explained_ms * 5 < lit_ms * 3,
            None => reading.calibration == Calibration::Unhealthy,
        };
        if severely_degraded {
            self.unhealthy_streak = self.unhealthy_streak.saturating_add(1);
            if self.unhealthy_streak >= HYSTERESIS_UNHEALTHY_STREAK {
                return Calibration::Unhealthy;
            }
        } else {
            self.unhealthy_streak = 0;
        }
        Calibration::Healthy(prev_timing)
    }
}

fn live_horizon_ms(entries: &[TranscriptEntry], max_ev_ms: u64) -> u64 {
    let max_entry = entries.iter().map(|e| e.end_ms).max().unwrap_or(0);
    max_entry.max(max_ev_ms)
}

#[cfg(test)]
fn derive_timed(
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    evidence: &[Evidence],
) -> (Named, Summary) {
    let mut cache = SessionVoiceCache::default();
    derive_with_voice(None, entries, entry_words, evidence, &mut cache, None)
}

enum CalibrationMode<'a> {
    Stateless,
    Live(&'a mut CalibrationHysteresis),
    FinalizeCarryover,
}

/// Moves with the transcript from the rolling worker to its one final pass.
/// Dropping the recording (including discard and failed finalization) drops
/// the cached audio features with it.
#[derive(Default)]
pub(in crate::meeting) struct LiveCarryover {
    directory: Option<std::path::PathBuf>,
    calibrated: bool,
    voice_cache: SessionVoiceCache,
    voice_history: Option<super::diarize::VoiceSpanHistory>,
    /// Every speaker the live passes gave an id, for finalization to keep
    /// (`Labs › Name voices from call apps`).
    known: Speakers,
}

pub(in crate::meeting) fn kick_diarization_model_if_enabled() {
    if crate::labs::speaker_diarization() {
        let _ = model::installed_or_kick_background();
    }
}

#[cfg(test)]
fn derive_with_voice(
    directory_and_model: Option<(&Path, &Path)>,
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    evidence: &[Evidence],
    voice_cache: &mut SessionVoiceCache,
    live_hysteresis: Option<&mut CalibrationHysteresis>,
) -> (Named, Summary) {
    let mut prepared = PreparedEvidence::from_slice(evidence);
    let mode = match live_hysteresis {
        Some(h) => CalibrationMode::Live(h),
        None => CalibrationMode::Stateless,
    };
    derive_prepared(
        directory_and_model,
        entries,
        entry_words,
        &mut prepared,
        voice_cache,
        mode,
    )
}

#[cfg(test)]
fn derive_prepared(
    directory_and_model: Option<(&Path, &Path)>,
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    prepared: &mut PreparedEvidence,
    voice_cache: &mut SessionVoiceCache,
    mode: CalibrationMode<'_>,
) -> (Named, Summary) {
    let (named, summary, _) = derive_prepared_keeping(
        directory_and_model,
        entries,
        entry_words,
        prepared,
        voice_cache,
        mode,
        false,
    );
    (named, summary)
}

/// [`derive_prepared`], also handing back the attributions behind the names
/// when `keep` is set (`Labs › Name voices from call apps`).
fn derive_prepared_keeping(
    directory_and_model: Option<(&Path, &Path)>,
    entries: &[TranscriptEntry],
    entry_words: &[Vec<WordTiming>],
    prepared: &mut PreparedEvidence,
    voice_cache: &mut SessionVoiceCache,
    mode: CalibrationMode<'_>,
    keep: bool,
) -> (Named, Summary, FuseEvidence) {
    let live_pass = matches!(mode, CalibrationMode::Live(_));
    let mic_stretches = speech(
        entries
            .iter()
            .filter(|entry| entry.source == MeetingSource::Microphone),
    );
    let calibration = match mode {
        CalibrationMode::Live(hysteresis) => {
            let settled_ms =
                live_horizon_ms(entries, prepared.max_at_ms).saturating_sub(LIVE_SETTLE_HORIZON_MS);
            let reading =
                calibrate_settled(&prepared.local_intervals, &mic_stretches, Some(settled_ms));
            hysteresis.stabilize(reading)
        }
        CalibrationMode::FinalizeCarryover => {
            calibrate_settled(&prepared.local_intervals, &mic_stretches, None).calibration
        }
        CalibrationMode::Stateless => calibrate(&prepared.local_intervals, &mic_stretches),
    };
    let (mut resolved_entries, resolved_words, mut attributions) =
        resolve_entries_prepared(entries, entry_words, prepared, calibration);
    let trusted = if keep {
        attributions.clone()
    } else {
        Vec::new()
    };
    if let Some(dir_and_model) = directory_and_model {
        (resolved_entries, attributions) = refine_with_voiceprints_prepared(
            dir_and_model,
            resolved_entries,
            &resolved_words,
            attributions,
            prepared,
            calibration,
            voice_cache,
            live_pass,
        );
    }
    let named = name_lines_prepared(&resolved_entries, &attributions, prepared);
    let summary = Summary::of(calibration, &attributions, &named);
    let evidence = if keep {
        FuseEvidence {
            trusted,
            attributions,
        }
    } else {
        FuseEvidence::default()
    };
    (named, summary, evidence)
}

#[cfg(test)]
fn words(line: &TranscriptEntry) -> Vec<Interval> {
    proportional_words(line)
        .into_iter()
        .map(|word| Interval::new(word.start_ms, word.end_ms))
        .collect()
}

/// When the user talked: the microphone's lines, with lines that run on
/// from one another joined into one stretch.
fn speech<'a>(lines: impl Iterator<Item = &'a TranscriptEntry>) -> Vec<Interval> {
    let mut lines = lines
        .map(|line| Interval::new(line.start_ms, line.end_ms))
        .collect::<Vec<_>>();
    lines.sort_by_key(|line| (line.start_ms(), line.end_ms()));
    let mut stretches: Vec<Interval> = Vec::new();
    for line in lines {
        match stretches.last_mut() {
            Some(last) if line.start_ms() < last.end_ms() + SPEECH_GAP_MS => {
                *last = Interval::new(last.start_ms(), last.end_ms().max(line.end_ms()));
            }
            _ => stretches.push(line),
        }
    }
    stretches
}

/// Names `entries` from the evidence in `directory`, under the ids
/// `known` has given. With `lab_on` unset, or no evidence, nobody is named.
#[cfg(test)]
fn named(
    directory: &Path,
    entries: Vec<TranscriptEntry>,
    known: &mut Speakers,
    lab_on: bool,
) -> (Named, Option<Summary>) {
    let mut cache = SessionVoiceCache::default();
    named_timed(
        directory,
        entries,
        &[],
        known,
        &mut cache,
        CalibrationMode::Stateless,
        lab_on,
        None,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn named_timed(
    directory: &Path,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    known: &mut Speakers,
    voice_cache: &mut SessionVoiceCache,
    mode: CalibrationMode<'_>,
    lab_on: bool,
    model_override: Option<&Path>,
) -> (Named, Option<Summary>) {
    let (named, summary, _, _) = named_timed_with_holds(
        directory,
        entries,
        entry_words,
        known,
        voice_cache,
        mode,
        lab_on,
        model_override,
        false,
    );
    (named, summary)
}

#[allow(clippy::too_many_arguments)]
fn named_timed_with_holds(
    directory: &Path,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    known: &mut Speakers,
    voice_cache: &mut SessionVoiceCache,
    mut mode: CalibrationMode<'_>,
    lab_on: bool,
    model_override: Option<&Path>,
    keep: bool,
) -> (
    Named,
    Option<Summary>,
    Vec<super::diarize::seeds::SoloFloorHold>,
    FuseEvidence,
) {
    let evidence = if lab_on {
        evidence::read(directory).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not read what the speaker reader saw");
            Vec::new()
        })
    } else {
        Vec::new()
    };
    if evidence.is_empty() {
        if let CalibrationMode::Live(ref mut hysteresis) = mode {
            hysteresis.reset();
        }
        return (
            Named {
                speakers: Speakers::default(),
                entries,
            },
            None,
            Vec::new(),
            FuseEvidence::default(),
        );
    }
    let mut prepared = PreparedEvidence::from_slice(&evidence);
    let auto_model = (model_override.is_none() && prepared.roster.only_remote().is_none())
        .then(model::installed_or_kick_background)
        .flatten();
    let resolved_model = model_override
        .filter(|_| prepared.roster.only_remote().is_none())
        .or(auto_model.as_deref());
    let dir_and_model = resolved_model.map(|mp| (directory, mp));
    let (named, summary, kept) = derive_prepared_keeping(
        dir_and_model,
        &entries,
        entry_words,
        &mut prepared,
        voice_cache,
        mode,
        keep,
    );
    let holds = super::diarize::solo_floor_holds(&mut prepared, summary.calibration);
    (named.keeping_ids(known), Some(summary), holds, kept)
}

/// Names a meeting's final transcript and sets the manifest's speaker
/// table to match it, adding a warning when time ran out before every line
/// was scored. The caller publishes both.
pub(in crate::meeting) fn name_transcript_timed(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    live: Option<LiveCarryover>,
) -> Vec<TranscriptEntry> {
    name_transcript_fused(
        directory,
        manifest,
        entries,
        entry_words,
        crate::app_settings::meeting_speaker_names(),
        crate::labs::speaker_diarization(),
        crate::labs::speaker_voice_names(),
        None,
        live,
    )
}

#[cfg(test)]
fn name_transcript_when(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: Vec<TranscriptEntry>,
    lab_on: bool,
) -> Vec<TranscriptEntry> {
    name_transcript_with(directory, manifest, entries, &[], lab_on, false, None, None)
}

#[cfg(test)]
fn name_transcript_timed_with_model(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    model_override: Option<&Path>,
    live: Option<LiveCarryover>,
) -> Vec<TranscriptEntry> {
    name_transcript_with(
        directory,
        manifest,
        entries,
        entry_words,
        true,
        false,
        model_override,
        live,
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn name_transcript_with(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    lab_on: bool,
    diarize_on: bool,
    model_override: Option<&Path>,
    live: Option<LiveCarryover>,
) -> Vec<TranscriptEntry> {
    name_transcript_fused(
        directory,
        manifest,
        entries,
        entry_words,
        lab_on,
        diarize_on,
        false,
        model_override,
        live,
    )
}

/// [`name_transcript_with`], where `fuse_on` (`Labs › Name voices from call
/// apps`) also clusters voices after the call app named someone and merges
/// the two (see [`super::diarize::fuse`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn name_transcript_fused(
    directory: &Path,
    manifest: &mut MeetingManifest,
    entries: Vec<TranscriptEntry>,
    entry_words: &[Vec<WordTiming>],
    lab_on: bool,
    diarize_on: bool,
    fuse_on: bool,
    model_override: Option<&Path>,
    live: Option<LiveCarryover>,
) -> Vec<TranscriptEntry> {
    let live = live
        .filter(|state| state.directory.as_deref() == Some(directory))
        .unwrap_or_default();
    let fuse_on = fuse_on && lab_on && diarize_on;
    let mut known = manifest.speakers.clone();
    if fuse_on {
        fuse::reserve_live_ids(&mut known, &live.known);
    }
    let before = fuse::ids_of(&known);
    let originals = fuse_on.then(|| entries.clone());
    let mut voice_cache = live.voice_cache;
    let mode = if lab_on && live.calibrated {
        CalibrationMode::FinalizeCarryover
    } else {
        CalibrationMode::Stateless
    };
    let (named, summary, holds, kept) = named_timed_with_holds(
        directory,
        entries,
        entry_words,
        &mut known,
        &mut voice_cache,
        mode,
        lab_on,
        model_override,
        fuse_on,
    );
    if let Some(summary) = summary {
        summary.log(&manifest.id, "final");
    }
    // Nothing to fuse or promote when naming attributed every remote line and
    // no anonymous voice waits for a name: skip the clustering entirely.
    let originals =
        originals.filter(|_| !named.speakers.is_empty() && !fuse::nothing_to_fuse(&named, &known));
    if (!named.speakers.is_empty() && originals.is_none()) || !diarize_on {
        manifest.speakers = named.speakers;
        return named.entries;
    }
    // Fusing clusters the original lines, whose word timings `entry_words`
    // still line up with, never naming's split ones.
    let (to_diarize, named) = match originals {
        Some(ref originals) => (originals.clone(), Some(named)),
        None => (named.entries, None),
    };
    let fresh = fuse::fresh_ids(&before, &known);
    let (diarized, pass) = super::diarize::diarize_final(
        directory,
        &manifest.id,
        to_diarize,
        entry_words,
        &holds,
        &mut known,
        &mut voice_cache,
        live.voice_history,
        model_override,
    );
    if pass != FinalPass::Unavailable {
        manifest.diarizer_version = Some(super::diarize::DIARIZER_VERSION);
    }
    if pass == FinalPass::CutShort {
        manifest
            .warnings
            .push(super::diarize::CUT_SHORT_WARNING.into());
    }
    let result = match (named, originals) {
        (Some(named), Some(originals)) => {
            let mut fused = fuse::fuse(named, &originals, &diarized, &kept);
            fuse::promote_voice_ids(&mut fused, &fresh, &mut known);
            fused.named
        }
        _ => diarized,
    };
    manifest.speakers = result.speakers;
    result.entries
}

/// The speaker table of a recording under way, on its way from the
/// transcript worker, which works it out, to the recorder, which saves it
/// in the manifest. Only the latest table waits.
#[derive(Clone, Default)]
pub struct LiveTable(Arc<Mutex<Option<Speakers>>>);

impl LiveTable {
    fn put(&self, speakers: Speakers) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = Some(speakers);
    }

    /// The table to save, when it changed since the last one taken.
    pub fn take(&self) -> Option<Speakers> {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }
}

/// Names a recording's in-call transcript each time it is written. By
/// default its table goes to nobody.
#[derive(Default)]
pub struct LiveNames {
    table: LiveTable,
    known: Speakers,
    handed: Speakers,
    calibration: Option<Calibration>,
    hysteresis: CalibrationHysteresis,
    directory: Option<std::path::PathBuf>,
    evidence_reader: EvidenceReader,
    prepared: PreparedEvidence,
    voice_cache: SessionVoiceCache,
    last_healthy_bank: Option<CarriedVoiceBank>,
    live_diarizer: super::diarize::LiveDiarizer,
}

impl LiveNames {
    pub fn handing_to(table: LiveTable) -> Self {
        Self {
            table,
            ..Self::default()
        }
    }

    pub(in crate::meeting) fn finish(self) -> LiveCarryover {
        LiveCarryover {
            directory: self.directory,
            calibrated: self.hysteresis.is_healthy(),
            voice_cache: self.voice_cache.into_final(self.last_healthy_bank),
            voice_history: self.live_diarizer.into_history(),
            known: self.known,
        }
    }

    pub(in crate::meeting) fn has_pending_changes(&self, directory: &Path) -> bool {
        crate::app_settings::meeting_speaker_names()
            && self.evidence_reader.has_pending_changes(directory)
    }

    pub(in crate::meeting) fn name_timed(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
    ) -> Vec<TranscriptEntry> {
        self.name_timed_fused(
            directory,
            entries,
            entry_words,
            crate::app_settings::meeting_speaker_names(),
            crate::labs::speaker_diarization(),
            crate::labs::speaker_voice_names(),
            None,
        )
    }

    #[cfg(test)]
    fn name_when(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        lab_on: bool,
    ) -> Vec<TranscriptEntry> {
        self.name_timed_full(directory, entries, &[], lab_on, false, None)
    }

    #[cfg(test)]
    fn name_timed_with_model(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        model_override: Option<&Path>,
    ) -> Vec<TranscriptEntry> {
        self.name_timed_full(directory, entries, entry_words, true, false, model_override)
    }

    #[cfg(test)]
    pub(super) fn name_diarized_with_model(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        lab_on: bool,
        diarize_on: bool,
        model_override: Option<&Path>,
    ) -> Vec<TranscriptEntry> {
        self.name_timed_full(
            directory,
            entries,
            entry_words,
            lab_on,
            diarize_on,
            model_override,
        )
    }

    fn reset_state(&mut self) {
        self.hysteresis.reset();
        self.evidence_reader.reset();
        self.prepared.reset();
        self.voice_cache = SessionVoiceCache::default();
        self.last_healthy_bank = None;
        self.live_diarizer.reset();
    }

    /// A live pass with Speaker names, Speaker diarization and `Labs › Name
    /// voices from call apps` all on.
    #[cfg(test)]
    pub(super) fn name_fused_with_model(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        model_override: Option<&Path>,
    ) -> Vec<TranscriptEntry> {
        self.name_timed_fused(
            directory,
            entries,
            entry_words,
            true,
            true,
            true,
            model_override,
        )
    }

    /// Clusters the original live lines by voice next to naming's `named`
    /// and merges the two (`Labs › Name voices from call apps`).
    #[allow(clippy::too_many_arguments)]
    fn fuse_live(
        &mut self,
        directory: &Path,
        named: Named,
        originals: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        holds: &[super::diarize::seeds::SoloFloorHold],
        kept: &FuseEvidence,
        model_override: Option<&Path>,
    ) -> Named {
        let before = fuse::ids_of(&self.known);
        let named = named.keeping_ids(&mut self.known);
        let fresh = fuse::fresh_ids(&before, &self.known);
        let diarized = self.live_diarizer.diarize_live(
            directory,
            originals.clone(),
            entry_words,
            holds,
            &mut self.known,
            &mut self.voice_cache,
            model_override,
        );
        let mut fused = fuse::fuse(named, &originals, &diarized, kept);
        fuse::promote_voice_ids(&mut fused, &fresh, &mut self.known);
        fused.named
    }

    #[cfg(test)]
    fn name_timed_full(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        lab_on: bool,
        diarize_on: bool,
        model_override: Option<&Path>,
    ) -> Vec<TranscriptEntry> {
        self.name_timed_fused(
            directory,
            entries,
            entry_words,
            lab_on,
            diarize_on,
            false,
            model_override,
        )
    }

    /// Names a live transcript. `fuse_on` (`Labs › Name voices from call
    /// apps`) also clusters voices after the call app named someone and
    /// merges the two (see [`super::diarize::fuse`]).
    #[allow(clippy::too_many_arguments)]
    fn name_timed_fused(
        &mut self,
        directory: &Path,
        entries: Vec<TranscriptEntry>,
        entry_words: &[Vec<WordTiming>],
        lab_on: bool,
        diarize_on: bool,
        fuse_on: bool,
        model_override: Option<&Path>,
    ) -> Vec<TranscriptEntry> {
        if self.directory.as_deref() != Some(directory) {
            self.reset_state();
            self.directory = Some(directory.to_path_buf());
        }
        let (named, summary) = if !lab_on && !diarize_on {
            self.reset_state();
            (
                Named {
                    speakers: Speakers::default(),
                    entries,
                },
                None,
            )
        } else {
            let has_evidence = if lab_on {
                let update = match self.evidence_reader.refresh(directory) {
                    Ok(update) => update,
                    Err(error) => {
                        tracing::warn!(%error, "could not read what the speaker reader saw");
                        self.evidence_reader.reset();
                        EvidenceUpdate::Reset
                    }
                };
                if update == EvidenceUpdate::Reset {
                    self.voice_cache.invalidate_evidence();
                    self.last_healthy_bank = None;
                }
                let non_empty = !self.evidence_reader.as_slice().is_empty();
                if non_empty {
                    self.prepared.sync(self.evidence_reader.as_slice(), update);
                } else {
                    self.prepared.reset();
                    self.hysteresis.reset();
                    self.last_healthy_bank = None;
                }
                non_empty
            } else {
                false
            };

            if has_evidence {
                let auto_model = (model_override.is_none()
                    && self.prepared.roster.only_remote().is_none())
                .then(model::installed_or_kick_background)
                .flatten();
                let resolved_model = model_override
                    .filter(|_| self.prepared.roster.only_remote().is_none())
                    .or(auto_model.as_deref());
                let dir_and_model = resolved_model.map(|mp| (directory, mp));
                let fuse_on = fuse_on && diarize_on;
                let (named, summary, kept) = derive_prepared_keeping(
                    dir_and_model,
                    &entries,
                    entry_words,
                    &mut self.prepared,
                    &mut self.voice_cache,
                    CalibrationMode::Live(&mut self.hysteresis),
                    fuse_on,
                );
                if summary.calibration != Calibration::Unhealthy
                    && let Some(bank) = self.voice_cache.carried_bank()
                {
                    self.last_healthy_bank = Some(bank);
                }
                if !named.speakers.is_empty() && fuse_on {
                    let holds =
                        super::diarize::solo_floor_holds(&mut self.prepared, summary.calibration);
                    let fused = self.fuse_live(
                        directory,
                        named,
                        entries,
                        entry_words,
                        &holds,
                        &kept,
                        model_override,
                    );
                    (fused, Some(summary))
                } else if !named.speakers.is_empty() || !diarize_on {
                    self.live_diarizer.reset();
                    (named.keeping_ids(&mut self.known), Some(summary))
                } else {
                    let holds =
                        super::diarize::solo_floor_holds(&mut self.prepared, summary.calibration);
                    let diarized = self.live_diarizer.diarize_live(
                        directory,
                        named.entries,
                        entry_words,
                        &holds,
                        &mut self.known,
                        &mut self.voice_cache,
                        model_override,
                    );
                    (diarized, Some(summary))
                }
            } else if diarize_on {
                self.hysteresis.reset();
                self.last_healthy_bank = None;
                let diarized = self.live_diarizer.diarize_live(
                    directory,
                    entries,
                    entry_words,
                    &[],
                    &mut self.known,
                    &mut self.voice_cache,
                    model_override,
                );
                (diarized, None)
            } else {
                self.live_diarizer.reset();
                (
                    Named {
                        speakers: Speakers::default(),
                        entries,
                    },
                    None,
                )
            }
        };
        if let Some(summary) = summary
            && self.calibration.map(|last| discriminant(&last))
                != Some(discriminant(&summary.calibration))
        {
            self.calibration = Some(summary.calibration);
            let meeting = directory.file_name().unwrap_or_default().to_string_lossy();
            summary.log(&meeting, "live");
        }
        if named.speakers != self.handed {
            self.handed.clone_from(&named.speakers);
            self.table.put(named.speakers);
        }
        named.entries
    }
}

#[cfg(test)]
mod scale_tests;
#[cfg(test)]
mod tests;
