//! The reader, running: one thread beside one recording, plus the floor-handoff
//! transition detector shared by live rolling chunks and offline WAV rebuilds.
//!
//! [`SpeakerReader::start`] is the gate. With `meetings.speaker_names` off, or
//! a call in an app Hex has no adapter for, there is no thread: nothing is
//! read through Accessibility and no app is asked for its web tree. With a
//! reader started, turning the lab off ends it at its next look.
//!
//! The thread is the [`reader`](super::reader) loop with the real things
//! handed to it: the recording's capture clock, counted from the first
//! audio as the transcript's lines are; the call app's windows, each look
//! bounded so that a slow app costs one look and never a pile of them; and
//! the meeting's own evidence file. Confirmed remote `Holder(A) -> Holder(B)`
//! floor transitions are published into a lock-free ring buffer for the live
//! `System` chunker, and dropping the [`SpeakerReader`] stops it and waits for
//! it.
//!
//! A recording started by hand names no call app. Its reader waits for an
//! app Hex can read to take the microphone, so a recording started before
//! the huddle is joined is still read.
//!
//! macOS reads the call app through Accessibility, caching tile handles
//! for quick looks between full ones; Windows reads it through UI
//! Automation, one bounded look on a helper thread each half second, so a
//! stalled app costs a look and never holds up the recording.

use std::collections::HashMap;
use std::path::Path;

use super::evidence::{self, Evidence, ParticipantKey};
use super::floor::MAX_LOOK_MS;

/// Minimum continuous floor hold (800 ms) before a remote participant counts as
/// owning the floor rather than flickering during crosstalk or a brief cough.
const MIN_FLOOR_HOLD_MS: u64 = 800;
/// Maximum gap between consecutive trusted looks of the same candidate before a
/// missing window or stall restarts confirmation.
const MAX_HOLD_GAP_MS: u64 = 2_000;

#[derive(Clone, Copy)]
struct HoldCandidate {
    who: ParticipantKey,
    start_ms: u64,
    last_ms: u64,
}

/// Tracks confirmed remote `Holder(A) -> Holder(B)` (`A != B`) floor switches
/// while ignoring `< 800 ms` tile blips and back-and-forth crosstalk flicker.
#[derive(Default)]
pub(super) struct FloorTransitionTracker {
    is_remote: HashMap<ParticipantKey, bool>,
    committed: Option<ParticipantKey>,
    candidate: Option<HoldCandidate>,
}

impl FloorTransitionTracker {
    #[cfg_attr(
        target_os = "linux",
        allow(dead_code, reason = "the speaker reader is macOS and Windows only")
    )]
    pub(super) fn continuing(saved: &[Evidence]) -> Self {
        let mut tracker = Self::default();
        tracker.seed_roster(saved);
        tracker.observe(saved, |_| {});
        tracker
    }

    fn seed_roster(&mut self, lines: &[Evidence]) {
        for line in lines {
            if let Evidence::Participant(participant) = line {
                self.is_remote
                    .insert(participant.key, !participant.is_local);
            }
        }
    }

    pub(super) fn observe(&mut self, lines: &[Evidence], mut on_transition: impl FnMut(u64)) {
        for line in lines {
            match line {
                Evidence::Participant(participant) => {
                    self.is_remote
                        .insert(participant.key, !participant.is_local);
                }
                Evidence::Floor { took_ms, .. } if *took_ms > MAX_LOOK_MS => {
                    self.candidate = None;
                }
                Evidence::Untrusted { .. } => {
                    self.candidate = None;
                }
                Evidence::Floor { at_ms, holder, .. } => {
                    let Some(who) =
                        (*holder).filter(|key| self.is_remote.get(key).copied().unwrap_or(false))
                    else {
                        self.candidate = None;
                        continue;
                    };
                    if self.committed == Some(who) {
                        self.candidate = None;
                        continue;
                    }
                    match &mut self.candidate {
                        Some(cand)
                            if cand.who == who
                                && *at_ms >= cand.last_ms
                                && *at_ms - cand.last_ms <= MAX_HOLD_GAP_MS =>
                        {
                            cand.last_ms = *at_ms;
                            if cand.last_ms - cand.start_ms >= MIN_FLOOR_HOLD_MS {
                                let switch_ms = cand.start_ms;
                                let had_previous = self.committed.replace(who).is_some();
                                self.candidate = None;
                                if had_previous {
                                    on_transition(switch_ms);
                                }
                            }
                        }
                        _ => {
                            self.candidate = Some(HoldCandidate {
                                who,
                                start_ms: *at_ms,
                                last_ms: *at_ms,
                            });
                        }
                    }
                }
                Evidence::Correction(_) => {}
            }
        }
    }
}

/// Confirmed remote `Holder(A) -> Holder(B)` floor transition timestamps read
/// from `speakers.ndjson` in `directory`, or empty when absent or unreadable.
pub(in crate::meeting) fn floor_transitions(directory: &Path) -> Vec<u64> {
    let Ok(saved) = evidence::read(directory) else {
        return Vec::new();
    };
    let mut tracker = FloorTransitionTracker::default();
    tracker.seed_roster(&saved);
    let mut out = Vec::new();
    tracker.observe(&saved, |switch_ms| out.push(switch_ms));
    out
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod live {
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use super::super::adapter::CallAppAdapter;
    use super::super::evidence::{self, Evidence};
    use super::super::floor::POLL_MS;
    use super::super::model;
    use super::super::reader::{self, CaptureClock, PollState, Wait};
    #[cfg(target_os = "macos")]
    use super::super::registry::tile_predicate;
    #[cfg(target_os = "windows")]
    use super::super::registry::uia_anchor;
    use super::super::registry::{CallApp, call_app_in};
    use super::FloorTransitionTracker;
    use crate::accessibility::tree::{Budgets, Snapshot};
    #[cfg(target_os = "windows")]
    use crate::accessibility::uia::AppWindows;
    #[cfg(target_os = "macos")]
    use crate::accessibility::watch::AppWindows;
    use crate::meeting::NO_AUDIO_YET;
    use crate::meeting::transcript::FloorTransitions;

    /// The most one look may read. A huddle of twenty people reads whole in
    /// well under a tenth of this time; a look that runs out is not believed.
    const LOOK: Budgets = Budgets {
        max_nodes: 4_000,
        max_depth: 80,
        deadline: Duration::from_millis(400),
    };

    /// Poll interval when tile handles are cached directly (100 ms leaf reads;
    /// `reader::PollState` deduplicates unchanged `Floor` lines onto a 375 ms
    /// heartbeat and `reader::run_every` backs off up to 2 s on slow sweeps).
    #[cfg(target_os = "macos")]
    const LIVE_LEAF_POLL_MS: u64 = 100;
    /// How often a recording that named no call app looks for one.
    const CALL_APP_WAIT_MS: u64 = 5_000;
    /// How often a reader started before the first audio checks for it.
    pub(super) const FIRST_AUDIO_WAIT_MS: u64 = 50;

    /// The speaker reader of one recording. Dropping it stops the reader and
    /// waits for its thread.
    pub struct SpeakerReader {
        stop: Option<Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl SpeakerReader {
        /// Starts reading the call app of a recording into `directory`, when
        /// `meetings.speaker_names` is on and Hex can read the app. `application`
        /// is the call's canonical bundle id, or nothing for a recording that
        /// knows of no call app. `capture` is the recording's clock, and
        /// `first_audio` when on it the first audio arrived, in microseconds
        /// ([`NO_AUDIO_YET`] until it has): where the transcript's lines count
        /// from.
        pub(in crate::meeting) fn start(
            directory: &Path,
            application: Option<&str>,
            capture: Instant,
            first_audio: Arc<AtomicU64>,
            transitions: FloorTransitions,
        ) -> Option<Self> {
            Self::start_when(
                directory,
                application,
                capture,
                first_audio,
                transitions,
                crate::app_settings::meeting_speaker_names,
            )
        }

        pub(super) fn start_when(
            directory: &Path,
            application: Option<&str>,
            capture: Instant,
            first_audio: Arc<AtomicU64>,
            transitions: FloorTransitions,
            lab_on: fn() -> bool,
        ) -> Option<Self> {
            if !lab_on() {
                return None;
            }
            let call = match application {
                Some(bundle_id) => Some(readable(bundle_id)?),
                None => None,
            };
            transitions.set_first_audio(first_audio.clone());
            let clock = |stopped| Clock {
                capture,
                first_audio,
                stopped,
                reading: lab_on,
            };
            let directory = directory.to_path_buf();
            Self::spawn(clock, move |mut clock| {
                let Some(Readable {
                    bundle_id,
                    app,
                    adapter,
                }) = call.or_else(|| call_on_the_microphone(&mut clock))
                else {
                    return;
                };
                // The Google Meet app is read for as long as its own lab is
                // on too: turning it off ends the reader at its next look.
                if matches!(app, CallApp::Site(_)) {
                    clock.reading = reading_the_meet_app;
                }
                let _ = model::installed_or_kick_background();
                #[cfg(target_os = "macos")]
                let (pace_ms, mut windows) = {
                    let tiles = tile_predicate(app);
                    let pace_ms = if tiles.is_some() {
                        LIVE_LEAF_POLL_MS
                    } else {
                        POLL_MS
                    };
                    (
                        pace_ms,
                        AppWindows::of_web_app(bundle_id, LOOK).caching_tiles(tiles),
                    )
                };
                #[cfg(target_os = "windows")]
                let (pace_ms, mut windows) = {
                    let Some(find) = uia_anchor(app) else {
                        return;
                    };
                    (POLL_MS, AppWindows::of_web_app(bundle_id, find, LOOK))
                };
                read_every(
                    pace_ms,
                    &directory,
                    adapter,
                    || windows.snapshot(),
                    &mut clock,
                    &transitions,
                );
            })
        }

        pub(super) fn spawn(
            clock: impl FnOnce(Receiver<()>) -> Clock,
            reader: impl FnOnce(Clock) + Send + 'static,
        ) -> Option<Self> {
            let (stop, stopped) = mpsc::channel();
            let clock = clock(stopped);
            let thread = thread::Builder::new()
                .name("meeting-speakers".into())
                .spawn(move || reader(clock))
                .map_err(|error| tracing::warn!(%error, "could not start the speaker reader"))
                .ok()?;
            Some(Self {
                stop: Some(stop),
                thread: Some(thread),
            })
        }
    }

    impl Drop for SpeakerReader {
        fn drop(&mut self) {
            // The reader is between looks or in one; a look is bounded.
            drop(self.stop.take());
            if let Some(thread) = self.thread.take()
                && thread.join().is_err()
            {
                tracing::error!("the speaker reader panicked");
            }
        }
    }

    /// A call app Hex can read: the app whose windows are read (by its
    /// canonical bundle id), the call app they show, and its adapter.
    pub(super) struct Readable {
        pub(super) bundle_id: &'static str,
        pub(super) app: CallApp<'static>,
        pub(super) adapter: &'static dyn CallAppAdapter,
    }

    /// The call app read while the app with this bundle id holds the
    /// microphone, when Hex has an adapter for it. A browser is read as the
    /// Google Meet app it may have installed only on Windows, while Labs ›
    /// Google Meet speaker names is on.
    pub(super) fn readable(bundle_id: &str) -> Option<Readable> {
        let bundle_id = crate::microphone_activity::canonical_bundle_id_for(bundle_id, None)?;
        let meet_app = cfg!(target_os = "windows") && crate::labs::meet_app_speaker_names();
        let (app, adapter) = call_app_in(bundle_id, meet_app)?;
        Some(Readable {
            bundle_id,
            app,
            adapter,
        })
    }

    /// Whether the Google Meet app may still be read: Speaker names and the
    /// Google Meet app's own lab both on.
    fn reading_the_meet_app() -> bool {
        crate::app_settings::meeting_speaker_names() && crate::labs::meet_app_speaker_names()
    }

    /// Waits for a call app Hex can read to hold the microphone. Nothing when
    /// the recording stops first.
    fn call_on_the_microphone(clock: &mut Clock) -> Option<Readable> {
        loop {
            let applications =
                crate::microphone_activity::active_microphone_applications().unwrap_or_default();
            let call = applications
                .iter()
                .filter_map(|application| application.canonical_bundle_id())
                .find_map(readable);
            if call.is_some() {
                return call;
            }
            if clock.pause(CALL_APP_WAIT_MS) == Wait::Stopped {
                return None;
            }
        }
    }

    /// Runs the reader on one call app until `clock` stops, saving what it
    /// sees to the evidence in `directory`.
    #[cfg(test)]
    pub(super) fn read(
        directory: &Path,
        adapter: &dyn CallAppAdapter,
        snapshot: impl FnMut() -> Snapshot,
        clock: &mut Clock,
    ) {
        read_every(
            POLL_MS,
            directory,
            adapter,
            snapshot,
            clock,
            &FloorTransitions::default(),
        );
    }

    pub(super) fn read_every(
        pace_ms: u64,
        directory: &Path,
        adapter: &dyn CallAppAdapter,
        snapshot: impl FnMut() -> Snapshot,
        clock: &mut Clock,
        transitions: &FloorTransitions,
    ) {
        let saved = evidence::read(directory).unwrap_or_default();
        let mut tracker = FloorTransitionTracker::continuing(&saved);
        let mut sink = |lines: &[Evidence]| {
            evidence::append(directory, lines)?;
            tracker.observe(lines, |switch_ms| transitions.push_ms(switch_ms));
            Ok(())
        };
        reader::run_every(
            pace_ms,
            PollState::continuing(&saved),
            adapter,
            snapshot,
            clock,
            &mut sink,
        );
    }

    /// A recording's clock, and its end.
    pub(super) struct Clock {
        pub(super) capture: Instant,
        pub(super) first_audio: Arc<AtomicU64>,
        /// Disconnects when the recording drops its [`SpeakerReader`].
        pub(super) stopped: Receiver<()>,
        /// Whether the reader may still read: the lab's switch.
        pub(super) reading: fn() -> bool,
    }

    impl Clock {
        pub(super) fn first_audio_us(&self) -> Option<u64> {
            let first = self.first_audio.load(Ordering::Relaxed);
            (first != NO_AUDIO_YET).then_some(first)
        }

        /// Waits `ms`, or less when the recording stops.
        pub(super) fn pause(&self, ms: u64) -> Wait {
            match self.stopped.recv_timeout(Duration::from_millis(ms)) {
                Err(RecvTimeoutError::Timeout) if (self.reading)() => Wait::Elapsed,
                _ => Wait::Stopped,
            }
        }
    }

    impl CaptureClock for Clock {
        fn now_ms(&self) -> u64 {
            let now_us = self.capture.elapsed().as_micros() as u64;
            now_us.saturating_sub(self.first_audio_us().unwrap_or(now_us)) / 1_000
        }

        /// No look is made before the first audio: the transcript has no line
        /// that early, and a look has no time to be stamped with.
        fn wait(&mut self, ms: u64) -> Wait {
            let mut wait = self.pause(ms);
            while wait == Wait::Elapsed && self.first_audio_us().is_none() {
                wait = self.pause(FIRST_AUDIO_WAIT_MS);
            }
            wait
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(in crate::meeting) use live::SpeakerReader;

#[cfg(all(test, any(target_os = "macos", target_os = "windows")))]
mod tests;
