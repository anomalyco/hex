//! A meeting's system track through a private Core Audio process tap: every
//! output minus Hex's own sounds (the default), one app's processes, or one
//! output device (Labs › Choose meeting audio).
//!
//! Route and device changes are driven by native Core Audio property
//! listeners (`listeners.rs`) feeding a 150 ms debounced in-place tap swap,
//! avoiding both the old 2 s poll latency and the supervisor's 500 ms retry
//! sleep. Audio crosses from Core Audio's real-time IOProc thread via a
//! pre-allocated lock-free SPSC sample ring (`ring.rs`) with zero heap
//! allocations, locks, or logging on the audio thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use color_eyre::eyre::Result;
use objc2_core_audio::AudioObjectID;

use super::listeners::{ListenerKind, ListenerSignal, RouteListeners};
use super::ring::SampleConsumer;
use super::tap::{Recorded, Tap};
use super::tap_state::{
    RefreshDecision, RouteDebounce, RouteEvents, SilenceRefreshGate, StallVerdict, StallWatchdog,
    combine_output_running_with_mute,
};
use crate::audio::output_route::{
    any_output_device_running, default_output_device_id, default_output_uid,
    output_device_id_for_uid, output_device_listed, output_device_running,
};
use crate::meeting::SAMPLE_RATE;
use crate::meeting::audio_source::{SourceChoice, effective};
use crate::meeting::capture::{
    LiveSource, POLL_INTERVAL, PacketSink, RefreshOutcome, To16k, output_changed,
};

/// Fallback cadence for checking Labs › Choose meeting audio changes and
/// chosen-app process sets (which have no Core Audio device listener).
const ROUTE_CHECK: Duration = Duration::from_secs(2);
/// How often the supervisor drains the lock-free SPSC ring while streaming
/// so the real-time IOProc thread never touches a mutex or condvar.
const STREAM_DRAIN_INTERVAL: Duration = Duration::from_millis(25);
/// Minimum interval between Core Audio active-output queries while callbacks
/// are absent (bypassed immediately when a `PlaybackState` listener fires).
const PLAYBACK_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// The scope a meeting's system track records, read from Labs › Choose
/// meeting audio as the source opens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Scope {
    /// Every output, minus Hex's own sounds.
    All,
    /// One app's processes, by canonical bundle id.
    App(String),
    /// One output device, by Core Audio UID.
    Output(String),
}

impl Scope {
    pub(super) fn of(choice: &SourceChoice) -> Self {
        match (choice.app_id(), choice.output_id()) {
            (Some(id), _) => Self::App(id.to_owned()),
            (None, Some(id)) => Self::Output(id.to_owned()),
            (None, None) => Self::All,
        }
    }
}

/// Whether a tap holding `open` must be rebuilt to record `listed`.
fn must_rebuild(open: Option<&Recorded>, listed: &Recorded) -> bool {
    open.is_none_or(|open| !open.same(listed))
}

/// What Core Audio reports for a scope on one route check.
enum Listing {
    Present(Recorded),
    Absent,
    Unreadable,
}

/// A meeting's system track: a tap of `scope`, swapped in place on Core Audio
/// route or device changes and quiet when nothing plays.
pub(super) struct ProcessTapSource {
    scope: Scope,
    tap: Option<Tap>,
    muted_output: bool,
    recorded: Option<Recorded>,
    output_uid: Option<String>,
    consumer: Option<SampleConsumer>,
    drain_buf: Vec<f32>,
    callbacks: Arc<AtomicU64>,
    format_error: Arc<AtomicBool>,
    seen_callbacks: u64,
    watchdog: StallWatchdog,
    silence_gate: SilenceRefreshGate,
    signal: Arc<ListenerSignal>,
    listeners: RouteListeners,
    route_debounce: RouteDebounce,
    playback_checked: Option<Instant>,
    playback_running: bool,
    route_checked: Instant,
    resample: Option<To16k>,
    tap_failures: Arc<AtomicU32>,
    /// Set when a tap opens or swaps in: its first packet follows a break,
    /// which the track writer pads however short (#3926).
    resumed: bool,
}

// SAFETY: The Core Audio object IDs, IOProc handle, and listener blocks are
// owned and mutated only from the single owning supervisor thread.
unsafe impl Send for ProcessTapSource {}

impl ProcessTapSource {
    /// Opens the source for `scope`. A chosen app or output that isn't
    /// present opens no tap and records nothing until it appears.
    pub(super) fn start(scope: Scope, tap_failures: Arc<AtomicU32>) -> Result<Self> {
        let now = Instant::now();
        let initial_device = match &scope {
            Scope::All => default_output_device_id(),
            Scope::Output(uid) => output_device_id_for_uid(uid),
            Scope::App(_) => default_output_device_id(),
        };
        let signal = ListenerSignal::new();
        let wake_signal = Arc::clone(&signal);
        crate::meeting::radar::set_playback_waker(Some(Arc::new(move || {
            wake_signal.notify(ListenerKind::PlaybackState);
        })));
        let listeners = RouteListeners::new(
            Arc::clone(&signal),
            !matches!(scope, Scope::Output(_)),
            initial_device,
        );
        let mut source = Self {
            output_uid: (scope == Scope::All).then(default_output_uid).flatten(),
            scope,
            tap: None,
            muted_output: false,
            recorded: None,
            consumer: None,
            drain_buf: Vec::with_capacity(4_096),
            callbacks: Arc::new(AtomicU64::new(0)),
            format_error: Arc::new(AtomicBool::new(false)),
            seen_callbacks: 0,
            watchdog: StallWatchdog::new(now),
            silence_gate: SilenceRefreshGate::default(),
            signal,
            listeners,
            route_debounce: RouteDebounce::default(),
            playback_checked: None,
            playback_running: false,
            route_checked: now,
            resample: None,
            tap_failures,
            resumed: false,
        };
        match source.list() {
            Listing::Present(recorded) => source.open(recorded)?,
            Listing::Absent => tracing::info!(
                scope = ?source.scope,
                "the chosen meeting audio isn't present; the system track records silence until it returns"
            ),
            Listing::Unreadable => tracing::debug!(
                scope = ?source.scope,
                "could not read what the meeting records; trying again on the route check"
            ),
        }
        Ok(source)
    }

    fn record_tap_failure(&self) {
        if self.scope == Scope::All {
            self.tap_failures.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn target_device_id(&self) -> Option<AudioObjectID> {
        match &self.scope {
            Scope::All => default_output_device_id(),
            Scope::Output(uid) => output_device_id_for_uid(uid),
            Scope::App(_) => default_output_device_id(),
        }
    }

    fn list(&self) -> Listing {
        match &self.scope {
            Scope::All => Listing::Present(Recorded::Everything),
            Scope::App(id) => match crate::microphone_activity::output_process_objects() {
                Ok(processes) => {
                    let objects = crate::microphone_activity::app_process_objects(id, &processes);
                    if objects.is_empty() {
                        Listing::Absent
                    } else {
                        Listing::Present(Recorded::Processes(objects))
                    }
                }
                Err(error) => {
                    tracing::debug!(%error, "could not read the meeting app's audio processes");
                    Listing::Unreadable
                }
            },
            Scope::Output(uid) => match output_device_listed(uid) {
                Some(true) => Listing::Present(Recorded::Device(uid.clone())),
                Some(false) => Listing::Absent,
                None => Listing::Unreadable,
            },
        }
    }

    fn open(&mut self, recorded: Recorded) -> Result<()> {
        self.close();
        let muted = crate::meeting::playback_muted();
        let callbacks = Arc::new(AtomicU64::new(0));
        let format_error = Arc::new(AtomicBool::new(false));
        let (tap, rate, consumer) = Tap::start(
            &recorded,
            muted,
            Arc::clone(&callbacks),
            Arc::clone(&format_error),
        )?;
        let now = Instant::now();
        self.resample = Some(To16k::new(rate)?);
        self.tap = Some(tap);
        self.muted_output = muted;
        self.consumer = Some(consumer);
        self.callbacks = callbacks;
        self.format_error = format_error;
        self.recorded = Some(recorded);
        self.seen_callbacks = 0;
        self.watchdog.reset_for_new_tap(now);
        self.playback_checked = None;
        self.listeners.watch_device(self.target_device_id());
        self.resumed = true;
        tracing::info!(scope = ?self.scope, rate, "system audio tap started");
        Ok(())
    }

    fn close(&mut self) {
        self.tap = None;
        self.muted_output = false;
        self.consumer = None;
        self.recorded = None;
        self.resample = None;
    }

    fn flush(&mut self, sink: &PacketSink) {
        let Some(consumer) = self.consumer.as_mut() else {
            return;
        };
        self.drain_buf.clear();
        if consumer.drain_into(&mut self.drain_buf) == 0 {
            return;
        }
        let Some(resample) = self.resample.as_mut() else {
            return;
        };
        let samples = resample.push(&self.drain_buf);
        self.send(sink, samples);
    }

    /// Delivers drained audio, marking the first packet after a tap opened or
    /// swapped in. An empty push delivers nothing and keeps the mark.
    fn send(&mut self, sink: &PacketSink, samples: Vec<f32>) {
        let resumed = !samples.is_empty() && std::mem::take(&mut self.resumed);
        sink.send_stream(SAMPLE_RATE, samples, resumed);
    }

    fn rebuild(&mut self, recorded: Recorded, sink: &PacketSink) -> Result<()> {
        self.flush(sink);
        self.open(recorded)
    }

    /// Starts a replacement tap before dropping the old one, flushes the old
    /// ring before and after stopping the old tap, and discards overlap from
    /// the new ring.
    fn swap(&mut self, recorded: Recorded, sink: &PacketSink) -> Result<()> {
        let callbacks = Arc::new(AtomicU64::new(0));
        let format_error = Arc::new(AtomicBool::new(false));
        let output_uid = (self.scope == Scope::All)
            .then(default_output_uid)
            .flatten();
        let target_device = self.target_device_id();
        let muted = crate::meeting::playback_muted();
        let (tap, rate, mut consumer) = Tap::start(
            &recorded,
            muted,
            Arc::clone(&callbacks),
            Arc::clone(&format_error),
        )?;
        let resample = To16k::new(rate)?;
        self.flush(sink);
        self.tap = None;
        self.flush(sink);
        self.close();
        consumer.clear();
        let now = Instant::now();
        self.output_uid = output_uid;
        self.consumer = Some(consumer);
        self.callbacks = callbacks;
        self.format_error = format_error;
        self.resample = Some(resample);
        self.tap = Some(tap);
        self.muted_output = muted;
        self.recorded = Some(recorded);
        self.seen_callbacks = self.callbacks.load(Ordering::Relaxed);
        self.watchdog.reset_for_new_tap(now);
        self.playback_checked = None;
        self.listeners.watch_device(target_device);
        // The old tap's audio was flushed above; what the new ring held was
        // discarded, so its first packet follows a break.
        self.resumed = true;
        tracing::info!(scope = ?self.scope, rate, "system audio tap refreshed");
        Ok(())
    }

    fn query_output_running(&self) -> bool {
        match &self.scope {
            Scope::All => {
                let other_process = crate::microphone_activity::any_other_process_running_output();
                let device = any_output_device_running(self.tap.as_ref().map(Tap::aggregate_id));
                combine_output_running_with_mute(other_process, device, self.muted_output)
            }
            Scope::App(id) => crate::microphone_activity::app_output_running(id).unwrap_or(false),
            Scope::Output(uid) => output_device_running(uid).unwrap_or(false),
        }
    }

    fn playing_now(&mut self, now: Instant) -> bool {
        if self
            .playback_checked
            .is_some_and(|at| now.saturating_duration_since(at) < PLAYBACK_CHECK_INTERVAL)
        {
            return self.playback_running;
        }
        self.playback_checked = Some(now);
        self.playback_running = self.query_output_running();
        self.playback_running
    }

    fn apply_route_events(
        &mut self,
        events: RouteEvents,
        sink: &PacketSink,
    ) -> std::result::Result<(), String> {
        match &self.scope {
            Scope::All => {
                let current_uid = default_output_uid();
                let current_device = default_output_device_id();
                if self.output_uid.is_none() {
                    self.output_uid = current_uid.clone();
                }
                let uid_changed =
                    output_changed(self.output_uid.as_deref(), current_uid.as_deref());
                let device_id_changed = self.listeners.watched_device().is_some()
                    && current_device.is_some()
                    && self.listeners.watched_device() != current_device;
                if uid_changed || device_id_changed || events.device_changed {
                    tracing::info!(
                        from = self.output_uid.as_deref().unwrap_or("unknown"),
                        to = current_uid.as_deref().unwrap_or("unknown"),
                        device_changed = events.device_changed,
                        "system audio tap swapping in place after route change"
                    );
                    self.swap(Recorded::Everything, sink).map_err(|error| {
                        self.record_tap_failure();
                        format!("{error:#}")
                    })?;
                } else {
                    self.listeners.watch_device(current_device);
                }
                Ok(())
            }
            Scope::Output(_) => self.sync_chosen_source(sink, events.device_changed),
            Scope::App(_) => self
                .sync_chosen_source(sink, events.device_changed || events.default_output_changed),
        }
    }

    fn sync_chosen_source(
        &mut self,
        sink: &PacketSink,
        force_swap: bool,
    ) -> std::result::Result<(), String> {
        match self.list() {
            Listing::Unreadable => Ok(()),
            Listing::Absent => {
                if self.tap.is_some() {
                    tracing::info!(
                        scope = ?self.scope,
                        "the chosen meeting audio stopped; the system track records silence until it returns"
                    );
                    self.close();
                }
                self.listeners.watch_device(None);
                Ok(())
            }
            Listing::Present(recorded) => {
                if self.tap.is_none() {
                    self.open(recorded).map_err(|error| format!("{error:#}"))
                } else if must_rebuild(self.recorded.as_ref(), &recorded) {
                    self.rebuild(recorded, sink)
                        .map_err(|error| format!("{error:#}"))
                } else if force_swap {
                    self.swap(recorded, sink)
                        .map_err(|error| format!("{error:#}"))
                } else {
                    Ok(())
                }
            }
        }
    }

    fn check_route(&mut self, sink: &PacketSink) -> std::result::Result<(), String> {
        if Scope::of(&effective()) != self.scope {
            return Err("the meeting audio choice changed".into());
        }
        if self.scope == Scope::All {
            let current = default_output_uid();
            if self.output_uid.is_none() {
                self.output_uid = current;
            } else if output_changed(self.output_uid.as_deref(), current.as_deref()) {
                tracing::info!(
                    from = self.output_uid.as_deref().unwrap_or("unknown"),
                    to = current.as_deref().unwrap_or("unknown"),
                    "system audio tap swapping in place after route check"
                );
                self.swap(Recorded::Everything, sink).map_err(|error| {
                    self.record_tap_failure();
                    format!("{error:#}")
                })?;
            }
            return Ok(());
        }
        self.sync_chosen_source(sink, false)
    }

    fn poll_wait_duration(&self, now: Instant) -> Duration {
        let base = if self.tap.is_some() && self.watchdog.delivered() {
            STREAM_DRAIN_INTERVAL
        } else {
            POLL_INTERVAL
        };
        self.route_debounce
            .remaining(now)
            .map_or(base, |remaining| base.min(remaining))
    }
}

impl Drop for ProcessTapSource {
    fn drop(&mut self) {
        crate::meeting::radar::set_playback_waker(None);
    }
}

impl LiveSource for ProcessTapSource {
    fn poll(&mut self, sink: &PacketSink) -> std::result::Result<(), String> {
        let now = Instant::now();
        let batch = self.signal.take();
        let wanted_mute = crate::meeting::playback_muted();
        if self.tap.is_some()
            && wanted_mute != self.muted_output
            && let Some(recorded) = self.recorded.clone()
        {
            tracing::info!(
                muted = wanted_mute,
                "system audio tap swapping in place for playback mute"
            );
            self.swap(recorded, sink).map_err(|error| {
                self.record_tap_failure();
                format!("{error:#}")
            })?;
        }
        if batch.playback_state_changed {
            self.playback_checked = None;
        }
        if batch.route.any() {
            self.route_debounce.record(now, batch.route);
        }
        if let Some(due) = self.route_debounce.take_due(now) {
            self.apply_route_events(due, sink)?;
        }
        if now.saturating_duration_since(self.route_checked) >= ROUTE_CHECK {
            self.route_checked = now;
            self.check_route(sink)?;
        }
        if self.tap.is_none() {
            self.signal.wait_timeout(self.poll_wait_duration(now));
            return Ok(());
        }
        if self.consumer.as_ref().is_none_or(SampleConsumer::is_empty) {
            self.signal.wait_timeout(self.poll_wait_duration(now));
        }
        if let Some(consumer) = self.consumer.as_mut() {
            self.drain_buf.clear();
            if consumer.drain_into(&mut self.drain_buf) > 0 {
                let Some(resample) = self.resample.as_mut() else {
                    return Err("system audio tap has no resampler".into());
                };
                let samples = resample.push(&self.drain_buf);
                if self.drain_buf.iter().any(|sample| *sample != 0.0) {
                    self.tap_failures.store(0, Ordering::Relaxed);
                }
                self.send(sink, samples);
            }
        }
        if self.format_error.load(Ordering::Relaxed) {
            self.record_tap_failure();
            return Err("system audio tap delivered an unsupported buffer".into());
        }
        let after = Instant::now();
        let callbacks = self.callbacks.load(Ordering::Relaxed);
        if callbacks != self.seen_callbacks {
            self.seen_callbacks = callbacks;
            self.watchdog.note_callback(after);
        } else if self.watchdog.needs_activity_check(after) {
            let output_running = self.playing_now(after);
            match self
                .watchdog
                .check_silence(after, output_running, self.scope == Scope::All)
            {
                StallVerdict::Healthy => {}
                StallVerdict::Stalled => {
                    self.record_tap_failure();
                    return Err("system audio tap stopped delivering audio".into());
                }
                StallVerdict::RebuildIdleChosen => {
                    tracing::info!(
                        scope = ?self.scope,
                        wait = ?self.watchdog.rebuild_wait(),
                        "the system audio tap never delivered an IO cycle; rebuilding it"
                    );
                    if let Some(recorded) = self.recorded.clone() {
                        self.rebuild(recorded, sink)
                            .map_err(|error| format!("{error:#}"))?;
                        self.watchdog.note_idle_rebuild(Instant::now());
                    }
                }
            }
        }
        Ok(())
    }

    fn refresh_in_place(
        &mut self,
        sink: &PacketSink,
    ) -> Option<std::result::Result<RefreshOutcome, String>> {
        let recorded = self.recorded.clone()?;
        let now = Instant::now();
        let active = self.query_output_running();
        self.playback_checked = Some(now);
        self.playback_running = active;
        match self.silence_gate.decide(now, active) {
            RefreshDecision::SkipIdle => {
                tracing::debug!(
                    scope = ?self.scope,
                    "system audio digital silence verified idle; keeping tap without refresh"
                );
                Some(Ok(RefreshOutcome::Deferred))
            }
            RefreshDecision::SkipCooldown => {
                tracing::debug!(
                    scope = ?self.scope,
                    "system audio digital silence inside refresh cooldown; skipping swap"
                );
                Some(Ok(RefreshOutcome::Deferred))
            }
            RefreshDecision::Swap => Some(
                self.swap(recorded, sink)
                    .map(|()| RefreshOutcome::Refreshed)
                    .map_err(|error| {
                        self.record_tap_failure();
                        format!("{error:#}")
                    }),
            ),
        }
    }

    fn describe(&self) -> &'static str {
        "core-audio-tap"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_names_the_scope_it_records() {
        assert_eq!(Scope::of(&SourceChoice::All), Scope::All);
        assert_eq!(
            Scope::of(&SourceChoice::App {
                id: "com.google.Chrome".into(),
                name: "Google Chrome".into(),
            }),
            Scope::App("com.google.Chrome".into())
        );
        assert_eq!(
            Scope::of(&SourceChoice::Output {
                id: "BuiltInSpeakerDevice".into(),
                name: "MacBook Pro Speakers".into(),
            }),
            Scope::Output("BuiltInSpeakerDevice".into())
        );
    }

    #[test]
    fn a_tap_is_rebuilt_only_for_a_different_source() {
        assert!(!must_rebuild(
            Some(&Recorded::Processes(vec![7, 9])),
            &Recorded::Processes(vec![9, 7])
        ));
        assert!(!must_rebuild(
            Some(&Recorded::Device("BuiltInSpeakerDevice".into())),
            &Recorded::Device("BuiltInSpeakerDevice".into())
        ));
        assert!(!must_rebuild(
            Some(&Recorded::Everything),
            &Recorded::Everything
        ));
        assert!(must_rebuild(
            Some(&Recorded::Processes(vec![7])),
            &Recorded::Processes(vec![7, 9])
        ));
        assert!(must_rebuild(
            Some(&Recorded::Device("BuiltInSpeakerDevice".into())),
            &Recorded::Device("USB Audio".into())
        ));
        assert!(must_rebuild(None, &Recorded::Processes(vec![7])));
        assert!(must_rebuild(None, &Recorded::Device("USB Audio".into())));
    }
}
