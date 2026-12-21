//! Meeting detection and recording control for the app: watches which
//! applications use the microphone, offers a recording for supported calls,
//! runs the recorder, reports when the call app leaves, and starts notes. The
//! menu bar and the meeting capsules show its events.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use crate::calendar::{CalendarMeeting, CallProvider, ReminderScheduler, ReminderUpdate};
#[cfg(test)]
use crate::dictation::context::ContextSnapshot;
use crate::meeting::detection::{
    AutoStop, CallPresence, CallSwitch, Detection, MeetingCandidate, MeetingDetector,
    MeetingSource, OfferId, candidate_from_microphone,
};
use crate::meeting::recovery::PendingFinals;
use crate::meeting::{self, MeetingRequest, MeetingStart, TrackWarning};
#[cfg(test)]
use crate::microphone_activity::ActiveMicrophoneApplication;
use crate::microphone_activity::active_microphone_applications;

use call_end::{CallEndStop, CallWatch, icon_application, stops_when_call_ends};
use call_switch::{
    disarm_call_stop_unless_watching, watching_call_switch, withdraw_call_switch_stop,
};
use import::{ImportWorker, poll_import, start_import};

mod browser_probe;
mod calendar_sync;
mod call_end;
mod call_switch;
mod import;
mod publication;

use browser_probe::BrowserWatch;
#[cfg(test)]
use browser_probe::{
    TAB_QUERY_BACKOFF, TAB_QUERY_INTERVAL, TAB_QUERY_MAX_AGE, TAB_QUERY_WATCH, TabProbe,
};

#[cfg(test)]
use calendar_sync::calendar_snooze;
use calendar_sync::{calendar_context, calendar_start, snooze_calendar_call};

pub(crate) enum ControllerCommand {
    Record(MeetingCandidate, Option<OfferId>),
    Dismiss,
    /// The offer's capsule closed on its timeout, unanswered: the call is
    /// offered again once its app releases and retakes the microphone.
    OfferTimedOut(OfferId),
    Stop,
    /// Stop only the recording of meeting `id` (`hex meetings stop --id`).
    StopMeeting(String),
    /// Labs › Meeting shortcut: start a manual meeting when idle, or stop the
    /// active recording.
    Toggle,
    /// Discard from the recording capsule's ✕: stop capture, skip the final
    /// transcript, and move the recording to the Trash.
    Discard,
    /// Import a local audio file as a meeting (macOS; Meetings › Import
    /// audio…, or `hex meetings import`).
    Import(meeting::import_request::ImportRequest),
    /// Delete selected lines from a saved meeting's transcript
    /// (Labs › Delete transcript lines).
    DeleteTranscript {
        id: String,
        entries: Vec<meeting::TranscriptEntryKey>,
    },
    /// Leave Hex's microphone out of the recording under way, or put it
    /// back (Labs › Mute the microphone while recording, macOS).
    SetMicrophoneMuted(bool),
    /// Silence call playback to ears while Hex keeps recording and
    /// transcribing, or restore it (Labs › Meeting radar, macOS).
    SetPlaybackMuted(bool),
    /// Pause the recording under way, leaving both tracks out until Resume,
    /// or resume it (Labs › Pause meeting recordings, macOS).
    SetRecordingPaused(bool),
    Summarize(String),
    /// Record a calendar meeting from its reminder, first opening its call
    /// link when `join`.
    RecordMeeting {
        meeting: CalendarMeeting,
        join: bool,
    },
    /// Open the meeting's call link without recording (Always record
    /// starts once the call is detected).
    JoinMeeting(CalendarMeeting),
    /// Joined from the Labs menu: opens the call link without recording, and
    /// records the occurrence so no reminder pops (closing the showing one).
    JoinFromMenu(CalendarMeeting),
    /// Not now, or Don't record: the meeting's call is neither offered nor
    /// recorded automatically.
    DismissReminder(CalendarMeeting),
    /// Keep recording on the call-ended capsule: Stop when the call
    /// ends doesn't stop this absence (it arms again if the call app comes
    /// back and leaves again).
    KeepRecording,
}

pub(crate) enum ControllerEvent {
    Offer(OfferId, MeetingCandidate),
    OfferWithdrawn(OfferId),
    /// A calendar meeting is about to start. `automatic` when its call
    /// service is set to Always record.
    Reminder {
        meeting: CalendarMeeting,
        automatic: bool,
    },
    /// Close this occurrence's reminder: it was cancelled, moved, is long
    /// past, or reminders were turned off.
    ReminderWithdrawn {
        occurrence: String,
    },
    /// The accepted offer, or None for a start that did not come from one.
    Starting(Option<OfferId>),
    /// `automatic` when the provider is set to Always record; `app` and
    /// `application` name the call app and its icon, as [`Self::CallEnded`]'s.
    RecordingStarted {
        id: String,
        title: String,
        automatic: bool,
        app: String,
        application: Option<String>,
    },
    Retitled {
        title: String,
    },
    /// The recording's live chapters so far (Labs).
    Chapters(Vec<meeting::Chapter>),
    /// The microphone became digitally silent, or its audio returned.
    SourceWarning {
        warning: Option<TrackWarning>,
    },
    /// Stop requested; the capture worker may still be closing its sources.
    Stopping,
    /// Both sources have stopped. The worker is preparing the final transcript.
    Transcribing,
    /// `stops_at` when the recording stops on its own then, after
    /// [`crate::meeting::detection::AUTO_STOP_GRACE`] (Stop when the
    /// call ends or Labs › Stop every call recording when the call ends).
    CallEnded {
        app: String,
        /// The native call app's bundle ID (macOS) or executable name for
        /// its icon; `None` for web calls in a browser.
        application: Option<String>,
        stops_at: Option<Instant>,
    },
    /// A pending automatic stop was dropped because the call came back
    /// (Labs › Stop when the call ends): its notice goes, and the recording
    /// capsule returns.
    CallEndedWithdrawn,
    Finished(Box<meeting::MeetingManifest>),
    /// The final pass succeeded with no speech: its recording and Markdown
    /// went to the Trash, so nothing opens a finished meeting.
    Discarded(String),
    Failed {
        title: String,
        error: String,
    },
    /// An audio file could not be imported as a meeting (macOS).
    ImportFailed {
        error: String,
    },
    /// Transcript lines could not be deleted (Labs › Delete transcript lines).
    TranscriptEditFailed {
        error: String,
    },
    NotesProgress(String),
    NotesFinished(Box<meeting::MeetingManifest>),
}

struct ActiveRecording {
    /// The meeting's id once capture reports it started; `None` while the
    /// recording is still starting.
    id: Option<String>,
    title: String,
    application: Option<String>,
    app_label: String,
    automatic: bool,
    presence: CallPresence,
    /// The app this recording has seen on the microphone, so one whose app
    /// joins late counts no absence before it does.
    watch: CallWatch,
    /// Stop when the call ends, armed while the call is over.
    auto_stop: AutoStop,
    /// The call's own code, watching the browser's page for another call
    /// (Stop when the call ends, browsers that never release the
    /// microphone between calls).
    call_switch: CallSwitch,
    /// Stop when the call ends, armed while the page names a different
    /// call. Its own deadline: a browser still on the microphone keeps the
    /// call app present, so the absence one is dropped every pass.
    call_stop: AutoStop,
    stop: Arc<AtomicBool>,
    /// Set with `stop` by Discard: the worker skips its final pass and the
    /// controller trashes what it recorded.
    discard: Arc<AtomicBool>,
    updates: Receiver<meeting::RecordingUpdate>,
    reported_started: bool,
    /// A browser's playback stopped counting while the Mac was locked, and
    /// that was logged once for this recording (#2685); cleared on unlock.
    playback_locked_noted: bool,
    worker: JoinHandle<Result<meeting::MeetingManifest>>,
}

impl ActiveRecording {
    /// Request a stop and end the snooze; the worker confirms when capture ends.
    fn end(&self, detector: &mut MeetingDetector, events: &SyncSender<ControllerEvent>) {
        crate::meeting::radar::set_playback_muted(false);
        if !self.stop.swap(true, Ordering::Relaxed) {
            detector.recording_stopped();
            let _ = events.send(ControllerEvent::Stopping);
        }
    }
}

fn flush_withdrawn_offers(detector: &mut MeetingDetector, events: &SyncSender<ControllerEvent>) {
    for id in detector.take_withdrawn_offers() {
        let _ = events.send(ControllerEvent::OfferWithdrawn(id));
    }
}

/// The meeting state mirrored into the menu bar.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MeetingMenuState {
    Idle,
    Starting {
        /// Stop was requested while the recorder was still starting: it
        /// finishes that meeting before it takes another.
        stopping: bool,
    },
    Recording {
        started: Instant,
        /// When it started, in Unix epoch milliseconds, read once so every
        /// `hex status` names the same instant (Labs › Meeting status in
        /// the API).
        started_at_ms: u64,
        id: String,
        title: String,
        /// Live chapters, for Copy Section (Labs).
        chapters: Vec<meeting::Chapter>,
        /// The microphone is digitally silent, as a call app holding it with
        /// voice processing leaves it (#1518).
        warning: Option<TrackWarning>,
        /// Stop was requested and the capture worker is still closing its
        /// sources. The recorder holds this recording until it finishes
        /// transcribing, so nothing new can start yet.
        stopping: bool,
    },
    /// The final pass runs; `id` names the recording it came from, when the
    /// recorder reported one.
    Transcribing {
        id: Option<String>,
    },
}

impl MeetingMenuState {
    /// A recording that starts now, as `RecordingStarted` leaves it.
    pub(crate) fn recording_started(id: String, title: String) -> Self {
        let started_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        Self::Recording {
            started: Instant::now(),
            started_at_ms,
            id,
            title,
            chapters: Vec::new(),
            warning: None,
            stopping: false,
        }
    }

    /// Sets the recording's microphone warning; other states have none.
    pub(crate) fn source_warning(&mut self, warning: Option<TrackWarning>) {
        if let Self::Recording { warning: shown, .. } = self {
            *shown = warning;
        }
    }

    /// A stop was requested for what the recorder is doing now. It finishes
    /// that meeting before it takes another, so nothing new starts until the
    /// mirror reads `transcribing` or `idle`. Idle has nothing to stop, and
    /// a transcribing meeting is already past capture.
    pub(crate) fn stopping_requested(&mut self) {
        match self {
            Self::Starting { stopping } | Self::Recording { stopping, .. } => *stopping = true,
            Self::Idle | Self::Transcribing { .. } => {}
        }
    }

    /// The recording or transcribing meeting's id, if the recorder reported one.
    pub(crate) fn meeting_id(&self) -> Option<&str> {
        match self {
            Self::Recording { id, .. } => Some(id),
            Self::Transcribing { id } => id.as_deref(),
            Self::Idle | Self::Starting { .. } => None,
        }
    }

    /// Capture ended and the final pass runs, keeping the recording's id.
    pub(crate) fn transcribing(&mut self) {
        let id = self.meeting_id().map(str::to_owned);
        *self = Self::Transcribing { id };
    }
}

pub struct ListenerConfig {
    pub event_path: PathBuf,
    pub device: Option<String>,
}

pub(crate) fn controller_loop(
    shutdown: &AtomicBool,
    events: SyncSender<ControllerEvent>,
    commands: Receiver<ControllerCommand>,
    meeting_requests: Receiver<MeetingRequest>,
) -> Result<()> {
    let mut detector = MeetingDetector::default();
    let mut seen_calls = crate::meeting::seen_calls::SeenCalls::default();
    let mut recording: Option<ActiveRecording> = None;
    let mut importing: Option<ImportWorker> = None;
    let mut reminders = Reminders::default();
    let mut observed_microphone_apps = Vec::new();
    let mut browser = BrowserWatch::live();
    let mut pending_finals = PendingFinals::new();
    let mut expiry = MeetingExpiry::default();
    tracing::info!("meeting watcher started");

    while !shutdown.load(Ordering::Relaxed) {
        let enabled = crate::app_settings::meetings_enabled();
        // Labs › Mute the microphone while recording off: clear the switch on
        // the first pass that sees it, so turning the lab back on in the same
        // recording does not silently mute it again. The sink reads the same
        // gate with each packet, so audio is already back by then.
        crate::meeting::capture::reconcile_microphone_mute(crate::labs::meeting_microphone_mute());
        crate::meeting::radar::reconcile_lab(crate::labs::meeting_radar());
        crate::meeting::pause::reconcile_lab(crate::labs::meeting_pause());
        poll_import(&mut importing, &events);
        let requested_commands = meeting_requests
            .try_iter()
            .take(8)
            .map(|request| match request {
                MeetingRequest::Start { title } => {
                    ControllerCommand::Record(MeetingCandidate::manual_titled(title), None)
                }
                MeetingRequest::Stop => ControllerCommand::Stop,
                MeetingRequest::StopMeeting { id } => ControllerCommand::StopMeeting(id),
                MeetingRequest::Toggle => ControllerCommand::Toggle,
                MeetingRequest::Summarize(id) => ControllerCommand::Summarize(id),
                MeetingRequest::Import(request) => ControllerCommand::Import(request),
                MeetingRequest::DeleteTranscript { id, entries } => {
                    ControllerCommand::DeleteTranscript { id, entries }
                }
                MeetingRequest::SetMicrophoneMuted(muted) => {
                    ControllerCommand::SetMicrophoneMuted(muted)
                }
                MeetingRequest::SetPlaybackMuted(muted) => {
                    ControllerCommand::SetPlaybackMuted(muted)
                }
            });
        for command in commands.try_iter().take(8).chain(requested_commands) {
            handle_command(
                &mut recording,
                &mut importing,
                &mut detector,
                &mut reminders,
                command,
                enabled,
                &events,
            );
        }

        poll_recording(&mut recording, &mut detector, &mut browser, &events)?;
        reminders.poll(enabled, recording.is_some(), &events);
        pending_finals.poll(enabled, recording.is_some(), &events);
        expiry.poll();

        // Meetings off: detection never runs, so a remembered switch must not
        // outlive the setting and start a call when it comes back.
        if recording.is_none() && !enabled {
            detector.forget_switched_call();
        }

        if recording.is_none() && enabled {
            let choices = crate::app_settings::meeting_provider_choices();
            match detect_meeting(
                &mut detector,
                &mut observed_microphone_apps,
                &mut browser,
                &mut seen_calls,
                &choices,
                crate::app_settings::meeting_default_policy(),
            ) {
                Err(()) => {
                    flush_withdrawn_offers(&mut detector, &events);
                    thread::sleep(Duration::from_secs(2));
                    continue;
                }
                Ok(Some(Detection::Offer(candidate))) => {
                    flush_withdrawn_offers(&mut detector, &events);
                    // Offers record by hand, which never watches a page: the
                    // call whose page named this one is not kept for it.
                    detector.take_switched_from();
                    if let Some(id) = detector.open_offer() {
                        let _ = events.send(ControllerEvent::Offer(id, candidate));
                    }
                }
                Ok(Some(Detection::Record(candidate))) => {
                    flush_withdrawn_offers(&mut detector, &events);
                    let mut start = reminders.start_for(&candidate);
                    // Detected while the page still named the stopped call:
                    // this recording keeps that code, so the page naming it
                    // never ends this one (#1896).
                    start.switched_from = detector.take_switched_from();
                    start_recording(&mut recording, &mut reminders, start, true, None, &events);
                }
                Ok(None) => {}
            }
        } else if !watching_call_switch(
            recording.as_ref(),
            crate::app_settings::meeting_stop_when_call_ends(),
        ) {
            // Nothing is watched now: no answer read before this may come
            // back as fresh when detection resumes. A recording that watches
            // its browser's page for another call keeps reading it.
            browser.reset();
        }
        if !enabled || recording.is_some() {
            detector.withdraw_offer();
        }
        flush_withdrawn_offers(&mut detector, &events);
        let wait = if enabled || recording.is_some() || importing.is_some() {
            Duration::from_millis(500)
        } else {
            expiry.next_due()
        };
        wait_for_tick(wait, shutdown);
    }

    // The app is quitting: a recording keeps its audio, and its transcript
    // finishes at the next launch. macOS marks this before it drains.
    #[cfg(not(target_os = "macos"))]
    crate::desktop::process_exit::begin_quitting();
    if let Some(active) = recording {
        active.stop.store(true, Ordering::Relaxed);
        // Disconnect before joining: the recorder may be blocked sending
        // its final update into this bounded channel.
        drop(active.updates);
        match active.worker.join() {
            Ok(Ok(manifest)) if active.discard.load(Ordering::Relaxed) => {
                if let Err(error) = meeting::trash(&manifest.id) {
                    tracing::warn!(%error, "could not trash discarded recording during shutdown");
                }
            }
            Ok(Ok(manifest)) => {
                meeting::keep_or_discard(&manifest);
            }
            Ok(Err(error)) => tracing::warn!(%error, "meeting recorder failed during shutdown"),
            Err(_) => tracing::error!("meeting recorder panicked during shutdown"),
        }
    }
    if let Some(importing) = importing {
        // A failed import during shutdown is reported, not propagated: it
        // must not skip joining the pending finals below.
        match importing.worker.join() {
            Ok(Ok(manifest)) => {
                if meeting::keep_or_discard(&manifest) {
                    tracing::info!(
                        meeting = manifest.id,
                        "audio import finished while shutting down"
                    );
                }
            }
            Ok(Err(error)) => {
                tracing::warn!(%error, "audio import did not finish before shutdown");
            }
            Err(_) => tracing::error!("meeting import panicked"),
        }
    }
    pending_finals.join();
    Ok(())
}

/// How often meetings past their retention move to the Trash while Hex runs.
const EXPIRY_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// Moves meetings past their retention to the Trash: at launch, then
/// hourly, and soon after the setting changes. Meetings off still expires
/// what was recorded, since kept meetings are a liability. A separate audio
/// retention runs after the whole-meeting pass, and only while its Labs
/// feature is on.
/// Wakes the meeting watcher when settings, commands, or shutdown change its
/// state so it can sleep with zero idle wakeups while Meetings is off.
static WATCHER_WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

pub(crate) fn wake() {
    let (lock, condvar) = &WATCHER_WAKE;
    *lock.lock().unwrap_or_else(|error| error.into_inner()) = true;
    condvar.notify_all();
}

fn wait_for_tick(duration: Duration, shutdown: &AtomicBool) {
    if shutdown.load(Ordering::Relaxed) || duration.is_zero() {
        return;
    }
    let (lock, condvar) = &WATCHER_WAKE;
    let mut woken = lock.lock().unwrap_or_else(|error| error.into_inner());
    if *woken {
        *woken = false;
        return;
    }
    let (mut woken, _) = condvar
        .wait_timeout_while(woken, duration, |woken| {
            !*woken && !shutdown.load(Ordering::Relaxed)
        })
        .unwrap_or_else(|error| error.into_inner());
    *woken = false;
}

#[derive(Default)]
struct MeetingExpiry {
    last: Option<(
        Instant,
        Option<crate::app_settings::MeetingRetention>,
        Option<crate::app_settings::MeetingRetention>,
    )>,
}

impl MeetingExpiry {
    fn next_due(&self) -> Duration {
        self.last.map_or(EXPIRY_INTERVAL, |(at, _, _)| {
            EXPIRY_INTERVAL.saturating_sub(at.elapsed())
        })
    }

    fn poll(&mut self) {
        let retention = crate::app_settings::meeting_retention();
        let audio = crate::app_settings::meeting_audio_retention();
        if self.last.is_some_and(|(at, last, last_audio)| {
            last == retention && last_audio == audio && at.elapsed() < EXPIRY_INTERVAL
        }) {
            return;
        }
        self.last = Some((Instant::now(), retention, audio));
        if let Err(error) = meeting::expire(retention) {
            tracing::warn!(%error, "could not expire old meetings");
        }
        if let Err(error) = meeting::expire_audio(audio) {
            tracing::warn!(%error, "could not expire old meeting audio");
        }
    }
}

fn handle_command(
    recording: &mut Option<ActiveRecording>,
    importing: &mut Option<ImportWorker>,
    detector: &mut MeetingDetector,
    reminders: &mut Reminders,
    command: ControllerCommand,
    enabled: bool,
    events: &SyncSender<ControllerEvent>,
) {
    match command {
        ControllerCommand::Record(..) | ControllerCommand::RecordMeeting { .. } if !enabled => {
            tracing::warn!("ignored a meeting recording request while meetings are off");
        }
        ControllerCommand::Import(_) if !enabled => {
            tracing::warn!("ignored an audio import while meetings are off");
        }
        ControllerCommand::Import(request) => {
            start_import(recording, importing, request, events);
        }
        ControllerCommand::DeleteTranscript { .. } if !enabled => {
            tracing::warn!("ignored a transcript edit while meetings are off");
        }
        ControllerCommand::DeleteTranscript { id, entries } => {
            if let Err(error) = meeting::edit::delete_entries(&id, &entries) {
                tracing::warn!(%error, meeting = id, "could not delete transcript lines");
                let _ = events.send(ControllerEvent::TranscriptEditFailed {
                    error: error.message(),
                });
            }
        }
        ControllerCommand::Record(candidate, offer)
            if recording.is_none() && (offer.is_none() || offer == detector.open_offer()) =>
        {
            tracing::info!(
                source = candidate.source.label(),
                application = candidate.application.as_deref(),
                "meeting recording started on request"
            );
            let start = reminders.start_for(&candidate);
            start_recording(recording, reminders, start, false, offer, events);
        }
        ControllerCommand::RecordMeeting { meeting, join } => {
            reminders.scheduler.answered(&meeting.occurrence());
            if join && let Some(link) = &meeting.link {
                crate::calendar::open_link(&link.url);
            }
            snooze_calendar_call(detector, &meeting);
            if recording.is_some() {
                tracing::warn!("ignored a calendar recording request while recording");
                return;
            }
            tracing::info!(
                provider = meeting.link.as_ref().map(|link| link.provider.label()),
                join,
                "calendar meeting recording started from its reminder"
            );
            start_recording(
                recording,
                reminders,
                calendar_start(&meeting),
                false,
                None,
                events,
            );
        }
        ControllerCommand::JoinMeeting(meeting) => {
            reminders.scheduler.answered(&meeting.occurrence());
            if let Some(link) = &meeting.link {
                crate::calendar::open_link(&link.url);
            }
        }
        ControllerCommand::JoinFromMenu(meeting) => {
            if let Some(occurrence) = reminders.scheduler.joined_elsewhere(&meeting) {
                let _ = events.send(ControllerEvent::ReminderWithdrawn { occurrence });
            }
            if let Some(link) = &meeting.link {
                crate::calendar::open_link(&link.url);
            }
        }
        ControllerCommand::DismissReminder(meeting) => {
            reminders.scheduler.answered(&meeting.occurrence());
            snooze_calendar_call(detector, &meeting);
            tracing::info!("calendar meeting reminder dismissed");
        }
        ControllerCommand::Stop => {
            if let Some(active) = recording.as_ref() {
                active.end(detector, events);
            }
        }
        ControllerCommand::StopMeeting(expected) => match recording.as_ref() {
            Some(active) if active.id.as_deref() == Some(expected.as_str()) => {
                active.end(detector, events);
            }
            Some(active) => tracing::info!(
                expected,
                recording = active.id.as_deref().unwrap_or("starting"),
                "ignored a stop for a meeting that is no longer recording"
            ),
            None => {}
        },
        ControllerCommand::Toggle if !enabled || !crate::labs::meeting_shortcut() => {}
        ControllerCommand::Toggle => match recording.as_ref() {
            Some(active) => active.end(detector, events),
            None => {
                let candidate = MeetingCandidate::manual_titled(None);
                tracing::info!("meeting recording started from shortcut");
                let start = reminders.start_for(&candidate);
                start_recording(recording, reminders, start, false, None, events);
            }
        },
        ControllerCommand::Discard => {
            if let Some(active) = recording.as_ref() {
                active.throw_away(detector, events);
            }
        }
        ControllerCommand::KeepRecording => {
            if let Some(active) = recording.as_mut() {
                let changed = active.call_switch.changed();
                let page_stop = active.call_stop.disarm();
                active.call_switch.keep();
                // Kept through, the page's next call never starts on this
                // stop's behalf.
                detector.forget_switched_call();
                if active.auto_stop.disarm() || changed || page_stop {
                    tracing::info!("kept recording after the call ended");
                }
            }
        }
        // Labs › Mute the microphone while recording: it acts on the recording
        // under way, and only while the lab is on.
        ControllerCommand::SetMicrophoneMuted(muted) => {
            if crate::meeting::capture::request_microphone_mute(
                recording.is_some(),
                crate::labs::meeting_microphone_mute(),
                muted,
            ) {
                tracing::info!(muted, "meeting microphone mute set");
            }
        }
        ControllerCommand::SetPlaybackMuted(muted) => {
            if crate::meeting::radar::request_playback_mute(
                recording.is_some(),
                crate::labs::meeting_radar(),
                muted,
            ) {
                tracing::info!(muted, "meeting playback mute set");
            }
        }
        ControllerCommand::SetRecordingPaused(paused) => {
            if crate::meeting::pause::request_pause(
                recording.is_some(),
                crate::labs::meeting_pause(),
                paused,
            ) {
                tracing::info!(paused, "meeting recording pause set");
            }
        }
        ControllerCommand::Summarize(id) => start_notes(id, events),
        ControllerCommand::OfferTimedOut(id) => detector.offer_timed_out(id),
        ControllerCommand::Dismiss => {
            detector.withdraw_offer();
        }
        ControllerCommand::Record(..) => {}
    }
}

/// What a recording starts with, and what the controller watches while it
/// runs.
struct Start {
    /// Its `application` is the call app whose leaving the microphone ends
    /// the call.
    meeting: MeetingStart,
    title: String,
    app_label: String,
    /// The call's own code, when its page named one: the recording watches
    /// that browser's page for another call under Stop when the call
    /// ends. Calendar and manual recordings have none.
    call: Option<String>,
    /// The code of the call whose recording stopped while its page kept
    /// naming it, when this recording was detected in its place: it is kept,
    /// so the page still naming it never ends this one.
    switched_from: Option<String>,
    /// The call app a recording started by hand watches, with its label
    /// (Labs › Stop every call recording when the call ends). Its own title,
    /// app, and capture stay the recording's.
    watched: Option<(String, String)>,
}

impl Start {
    fn from_candidate(candidate: &MeetingCandidate) -> Self {
        // A detected call already knows its app; a recording started by hand
        // watches the one call app on the microphone when it starts.
        let watched = (candidate.source == MeetingSource::Manual)
            .then(call_end::manual_call_app)
            .flatten();
        Self {
            meeting: candidate.recording_start(),
            title: candidate.title.clone(),
            app_label: candidate.source.label().into(),
            call: candidate.call.clone(),
            switched_from: None,
            watched,
        }
    }
}

/// How often the reminder poll rereads the calendar without a change
/// notification.
const CALENDAR_REREAD_MS: i64 = 60_000;
/// Minimum spacing between `change_count`-triggered EventKit reads so sync
/// bursts coalesce into a single read without stalling the controller loop.
const CALENDAR_CHANGE_COOLDOWN_MS: i64 = 15_000;

/// Calendar reminders on the controller thread: a bounded EventKit read on
/// each store change or once a minute, and a cheap scheduler pass on every
/// loop. No network; never on the audio or UI thread.
#[derive(Default)]
struct Reminders {
    scheduler: ReminderScheduler,
    meetings: Vec<CalendarMeeting>,
    change_count: Option<u64>,
    /// Wall-clock time of the last read, so a wake from sleep rereads.
    read_at_ms: Option<i64>,
    /// The last read ran only for the menu snapshot, not for reminders: when
    /// reminders come back they read at once instead of reusing it.
    menu_only_read: bool,
    /// The menu has read since the lab came on: its first poll reads at once
    /// instead of waiting out the minute.
    menu_read: bool,
    read_failed: bool,
}

/// Where a successful calendar read goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReadSources {
    /// The list reminders schedule from and recordings of detected or
    /// manual calls are titled from: while reminders are active, or while a
    /// calendar is connected so an active call still matches its event.
    meetings: bool,
    /// Labs › Upcoming meetings in menu bar's own snapshot.
    menu: bool,
}

impl ReadSources {
    fn new(reminders: bool, menu: bool, matching: bool) -> Self {
        Self {
            meetings: reminders || matching,
            menu,
        }
    }
}

impl Reminders {
    /// Forces the extra reads a poll needs beyond a stale read or a store
    /// change: the menu's first read after the lab comes on, and reminders'
    /// first read after a menu-only one left their list empty.
    fn prepare_read(&mut self, reminders: bool, menu: bool) {
        if !menu {
            self.menu_read = false;
        } else if !self.menu_read {
            self.read_at_ms = None;
        }
        if reminders && self.menu_only_read {
            self.read_at_ms = None;
            self.menu_only_read = false;
        }
    }

    fn should_read(&self, now_ms: i64, changes: u64) -> bool {
        let Some(read_at) = self.read_at_ms else {
            return true;
        };
        let elapsed = (now_ms - read_at).abs();
        elapsed >= CALENDAR_REREAD_MS
            || (self.change_count != Some(changes) && elapsed >= CALENDAR_CHANGE_COOLDOWN_MS)
    }

    fn poll(&mut self, enabled: bool, recording: bool, events: &SyncSender<ControllerEvent>) {
        let settings = crate::app_settings::calendar_settings();
        // Labs › Upcoming meetings in menu bar lists the same read with
        // reminders off, but only while a calendar is connected; while it is
        // off nothing here changes at all.
        let menu_on = crate::calendar_menu::lab_on();
        let menu = crate::calendar_menu::wanted(settings.connected);
        let reminders = settings.reminders_active();
        // A connected calendar titles and fills detected or manual calls
        // even with reminders off; nothing reads while it is not connected,
        // so Hex never asks for access for this.
        let matching = settings.connected;
        let reads = ReadSources::new(reminders, menu, matching);
        if !enabled || !(reminders || menu || matching) {
            self.meetings.clear();
            self.change_count = None;
            self.read_at_ms = None;
            if menu_on {
                crate::calendar_menu::clear();
            }
            self.menu_only_read = false;
            self.menu_read = false;
            if let Some(occurrence) = self.scheduler.clear() {
                let _ = events.send(ControllerEvent::ReminderWithdrawn { occurrence });
            }
            return;
        }
        if !reminders {
            if let Some(occurrence) = self.scheduler.clear() {
                let _ = events.send(ControllerEvent::ReminderWithdrawn { occurrence });
            }
            // The menu's list is the read's own: with reminders off and no
            // calendar to match against, nothing feeds the list recordings
            // are titled and reminded from.
            if !matching {
                self.meetings.clear();
            }
        }
        let now_ms = crate::calendar::wall_clock_ms();
        let changes = crate::calendar::change_count();
        self.prepare_read(reminders, menu);
        if self.should_read(now_ms, changes) {
            self.change_count = Some(changes);
            self.read_at_ms = Some(now_ms);
            match crate::calendar::read_meetings(&settings, now_ms) {
                Ok(meetings) => {
                    self.read_failed = false;
                    if reads.menu {
                        crate::calendar_menu::publish(Some(&meetings), now_ms);
                    }
                    if reads.meetings {
                        self.meetings = meetings;
                    }
                }
                Err(error) => {
                    if !self.read_failed {
                        tracing::warn!(%error, "could not read calendar meetings");
                    }
                    self.read_failed = true;
                    self.meetings.clear();
                    if reads.menu {
                        crate::calendar_menu::clear();
                    }
                }
            }
            self.menu_only_read = !reads.meetings;
        }
        if menu {
            self.menu_read = true;
        }
        if !reminders {
            return;
        }
        let lead_ms = settings.lead().as_millis() as i64;
        match self.step(recording, now_ms, lead_ms) {
            Some(ReminderUpdate::Show(meeting)) => {
                let automatic = records_automatically(
                    &meeting,
                    &crate::app_settings::meeting_provider_choices(),
                    crate::app_settings::meeting_default_policy(),
                );
                tracing::info!(
                    provider = meeting.link.as_ref().map(|link| link.provider.label()),
                    automatic,
                    "calendar meeting reminder shown"
                );
                let _ = events.send(ControllerEvent::Reminder { meeting, automatic });
            }
            Some(ReminderUpdate::Withdraw(occurrence)) => {
                let _ = events.send(ControllerEvent::ReminderWithdrawn { occurrence });
            }
            None => {}
        }
    }

    /// The scheduler pass over the meetings last read. A reminder waits
    /// while Hex records; it shows after, if still due.
    fn step(&mut self, recording: bool, now_ms: i64, lead_ms: i64) -> Option<ReminderUpdate> {
        if recording {
            return None;
        }
        self.scheduler.poll(&self.meetings, now_ms, lead_ms)
    }

    /// A detected or manual recording, titled from the calendar meeting it
    /// belongs to when there is exactly one. The meetings were read on an
    /// earlier loop, so starting never waits on EventKit.
    fn start_for(&self, candidate: &MeetingCandidate) -> Start {
        let mut start = Start::from_candidate(candidate);
        // The call service the recording knows: the app or website it was
        // detected in, or the call app a manual recording found on the
        // microphone. A manual recording with neither matches by time alone.
        let provider = start
            .meeting
            .app
            .as_deref()
            .and_then(CallProvider::from_meeting_app)
            .or_else(|| {
                start
                    .watched
                    .as_ref()
                    .and_then(|(_, label)| CallProvider::from_meeting_app(label))
            });
        let now_ms = crate::calendar::wall_clock_ms();
        if let Some(meeting) =
            crate::calendar::match_active_meeting(&self.meetings, now_ms, provider)
        {
            start.meeting.calendar = Some(calendar_context(meeting));
            // A title the user typed (`hex meetings record --title`, a
            // rename) and a named call's own title both win; an unnamed
            // call's app label ("Zoom") and no title at all do not.
            let user_titled = start.meeting.title_source == meeting::TitleSource::User
                && start.meeting.title.is_some();
            let named_by_call =
                candidate.named && start.meeting.title_source == meeting::TitleSource::Call;
            if !user_titled && !named_by_call {
                start.meeting.title = Some(meeting.display_title());
                start.meeting.title_source = meeting::TitleSource::Calendar;
                start.title = meeting.display_title();
            }
        }
        start
    }
}

/// Whether the meeting's call service records automatically, by its own
/// answer or `default`, so its call records once detected.
fn records_automatically(
    meeting: &CalendarMeeting,
    choices: &[crate::app_settings::MeetingProviderChoice],
    default: crate::app_settings::MeetingPolicy,
) -> bool {
    meeting
        .link
        .as_ref()
        .and_then(|link| link.provider.choice_key())
        .is_some_and(|key| {
            choices
                .iter()
                .find(|choice| choice.key == key)
                .map_or(default, |choice| choice.policy)
                == crate::app_settings::MeetingPolicy::AlwaysRecord
        })
}

fn start_recording(
    recording: &mut Option<ActiveRecording>,
    reminders: &mut Reminders,
    start: Start,
    automatic: bool,
    offer: Option<OfferId>,
    events: &SyncSender<ControllerEvent>,
) {
    // `Starting` closes a showing reminder; no reminder shows over a
    // recording. Every recording begins with the microphone in.
    reminders.scheduler.clear();
    crate::meeting::capture::set_microphone_muted(false);
    crate::meeting::pause::set_recording_paused(false);
    crate::meeting::capture::reset_track_activity();
    crate::meeting::radar::set_playback_muted(false);
    if automatic {
        tracing::info!(
            source = start.app_label,
            title = start.title,
            "meeting recording started automatically"
        );
    }
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let discard = Arc::new(AtomicBool::new(false));
    let worker_discard = discard.clone();
    // Stop can send six updates before the controller next drains them.
    let (update_sender, updates) = mpsc::sync_channel(16);
    // A recording started by hand watches the call app it found on the
    // microphone instead of one it detected.
    let (application, app_label) = match start.watched {
        Some((application, label)) => (Some(application), label),
        None => (start.meeting.application.clone(), start.app_label.clone()),
    };
    let call_switch = CallSwitch::with_kept(start.call, start.switched_from);
    let meeting_start = start.meeting;
    let worker = thread::spawn(move || {
        meeting::record(
            meeting_start,
            &worker_stop,
            Some(&worker_discard),
            Some(update_sender),
        )
    });
    let _ = events.send(ControllerEvent::Starting(offer));
    *recording = Some(ActiveRecording {
        id: None,
        title: start.title,
        application,
        app_label,
        automatic,
        presence: CallPresence::default(),
        watch: CallWatch::default(),
        auto_stop: AutoStop::default(),
        call_switch,
        call_stop: AutoStop::default(),
        stop,
        discard,
        updates,
        reported_started: false,
        playback_locked_noted: false,
        worker,
    });
}

fn poll_recording(
    recording: &mut Option<ActiveRecording>,
    detector: &mut MeetingDetector,
    browser: &mut BrowserWatch,
    events: &SyncSender<ControllerEvent>,
) -> Result<()> {
    if let Some(active) = recording.as_mut() {
        for update in active.updates.try_iter() {
            match update {
                meeting::RecordingUpdate::Started { id, title } => {
                    active.reported_started = true;
                    active.id = Some(id.clone());
                    active.title = title.clone();
                    if !active.stop.load(Ordering::Relaxed) {
                        let _ = events.send(ControllerEvent::RecordingStarted {
                            id,
                            title,
                            automatic: active.automatic,
                            app: active.app_label.clone(),
                            application: icon_application(active.application.as_deref()),
                        });
                    }
                }
                meeting::RecordingUpdate::Retitled { title } => {
                    active.title = title.clone();
                    let _ = events.send(ControllerEvent::Retitled { title });
                }
                meeting::RecordingUpdate::Chapters(chapters) => {
                    let _ = events.send(ControllerEvent::Chapters(chapters));
                }
                meeting::RecordingUpdate::SourceWarning { warning } => {
                    let _ = events.send(ControllerEvent::SourceWarning { warning });
                }
                meeting::RecordingUpdate::Transcribing => {
                    active.end(detector, events);
                    let _ = events.send(ControllerEvent::Transcribing);
                }
            }
        }
    }

    if recording
        .as_ref()
        .is_some_and(|active| active.worker.is_finished())
    {
        let active = recording
            .take()
            .ok_or_else(|| eyre!("recording disappeared"))?;
        // Labs › Mute the microphone while recording ends with its recording.
        crate::meeting::capture::set_microphone_muted(false);
        crate::meeting::pause::set_recording_paused(false);
        crate::meeting::radar::set_playback_muted(false);
        match active
            .worker
            .join()
            .unwrap_or_else(|_| Err(eyre!("meeting recorder panicked")))
        {
            Ok(manifest) if active.discard.load(Ordering::Relaxed) => {
                publication::discarded(manifest, events);
            }
            Ok(manifest) => publication::finished(manifest, events),
            Err(error) => {
                let _ = events.send(ControllerEvent::Failed {
                    title: active.title,
                    error: format!("{error:#}"),
                });
            }
        }
    }

    // Stopped and transcribing: detection waits, but whether the call app
    // left the microphone meanwhile still decides when its snooze ends.
    if let Some(active) = recording.as_ref()
        && active.stop.load(Ordering::Relaxed)
        && let Some(application) = active.application.as_deref()
    {
        match active_microphone_applications() {
            Ok(applications) => detector.observe_call_app(
                applications
                    .iter()
                    .any(|candidate| candidate.canonical_bundle_id() == Some(application)),
            ),
            Err(error) => {
                tracing::debug!(%error, "could not inspect microphone activity while transcribing");
            }
        }
    }

    if let Some(active) = recording.as_mut()
        && active.reported_started
        && !active.stop.load(Ordering::Relaxed)
        && let Some(application) = active.application.as_deref()
    {
        // A failed query must not end the controller while it owns a recording.
        let start = CallEndStop::of(active.automatic, active.application.as_deref());
        let auto_stop = stops_when_call_ends(
            start,
            crate::app_settings::meeting_stop_when_call_ends(),
            crate::labs::stop_any_call_recording(),
        );
        // A browser seems to keep its output open after its call while the
        // Mac is locked (#2685): playback stops counting there, and one note
        // per recording says so, so the next report shows whether that is
        // what happened.
        let locked = crate::audio::system_idle::session_locked();
        if !locked {
            active.playback_locked_noted = false;
        } else if auto_stop
            && !active.playback_locked_noted
            && crate::microphone_activity::is_browser_id(Some(application))
        {
            active.playback_locked_noted = true;
            tracing::info!(
                application,
                "the Mac is locked; the browser's playback no longer keeps its call present"
            );
        }
        let applications = active_microphone_applications();
        let pass = call_end::watched_pass(
            application,
            locked,
            auto_stop,
            &applications,
            call_app_playing,
        );
        if pass.present {
            detector.keep_snooze_alive();
        }
        // The call came back (or its setting went off mid-count): the stop it
        // armed is gone, and its notice goes with the last one counting.
        if (pass.present || !auto_stop)
            && withdraw_stop(&mut active.auto_stop, &active.call_stop, events)
        {
            tracing::info!(application, "the pending automatic stop is withdrawn");
        }
        // A recording started on request counts no absence before its app has
        // been on the microphone: a calendar reminder records before the call
        // is answered, and stopping it there would end a call it never saw.
        if active
            .watch
            .counts_absence(start, auto_stop, pass.on_microphone)
            && active.presence.observe(pass.present)
        {
            tracing::info!(
                application,
                auto_stop,
                "meeting application released the microphone"
            );
            let stops_at = auto_stop.then(|| active.auto_stop.arm());
            let _ = events.send(ControllerEvent::CallEnded {
                app: active.app_label.clone(),
                application: icon_application(active.application.as_deref()),
                stops_at,
            });
        }
        if active.auto_stop.due() {
            tracing::info!(
                application,
                "meeting recording stopped automatically after its call ended"
            );
            active.end(detector, events);
        }

        // Stop when the call ends, in a browser that never releases
        // the microphone between calls: the page naming another call ends
        // this one (#1775). Only a positive read of a different code counts;
        // a tab naming no call never does.
        if watching_call_switch(
            Some(active),
            crate::app_settings::meeting_stop_when_call_ends(),
        ) {
            let microphone = applications.as_ref().ok().and_then(|applications| {
                applications
                    .iter()
                    .find(|candidate| candidate.canonical_bundle_id() == Some(application))
            });
            if let Some(microphone) = microphone {
                let context = browser.recording_context(microphone);
                let candidate = candidate_from_microphone(microphone, &context);
                let current = candidate
                    .as_ref()
                    .and_then(|candidate| candidate.call.clone());
                if active.call_switch.observe(current.as_deref()) {
                    tracing::info!(
                        application,
                        from = active.call_switch.recorded().unwrap_or_default(),
                        to = current.as_deref().unwrap_or_default(),
                        "the page named a different call; the recording stops after its grace unless kept"
                    );
                    // The browser stays on the microphone and its next reads
                    // can still name the ended call (or none): remember the
                    // call the page named, so detection starts that one.
                    if let Some(candidate) = candidate.filter(|candidate| candidate.call.is_some())
                    {
                        detector.call_switched(
                            active.call_switch.recorded().map(str::to_owned),
                            candidate,
                        );
                    }
                    let stops_at = active.call_stop.arm();
                    let _ = events.send(ControllerEvent::CallEnded {
                        app: active.app_label.clone(),
                        application: icon_application(active.application.as_deref()),
                        stops_at: Some(stops_at),
                    });
                }
                // The page names the recorded call again (or one the user
                // kept): whatever change was counting is over. A page that
                // names no call neither starts nor ends a count.
                withdraw_call_switch_stop(
                    &active.call_switch,
                    &mut active.call_stop,
                    &active.auto_stop,
                    detector,
                    events,
                );
            }
            if active.call_stop.due() {
                tracing::info!(
                    application,
                    "meeting recording stopped automatically after its page named another call"
                );
                active.end(detector, events);
            }
        }
    }

    // Stop when the call ends turned off while a page change was counting:
    // the deadline goes rather than stopping the recording when it comes back.
    let stop_on_end = crate::app_settings::meeting_stop_when_call_ends();
    disarm_call_stop_unless_watching(recording, stop_on_end, detector, events);
    Ok(())
}

/// Drops an armed stop whose call came back or whose setting went off (both share one notice).
fn withdraw_stop(
    stop: &mut AutoStop,
    other: &AutoStop,
    events: &SyncSender<ControllerEvent>,
) -> bool {
    if !stop.disarm() {
        return false;
    }
    if !other.armed() {
        let _ = events.send(ControllerEvent::CallEndedWithdrawn);
    }
    true
}

/// Whether the call app still plays audio; a failed read counts as playing,
/// so it never stops a recording.
fn call_app_playing(application: &str) -> bool {
    crate::microphone_activity::application_running_output(application).unwrap_or_else(|error| {
        tracing::warn!(%error, "could not inspect the call app's audio output");
        true
    })
}

// `TabProbe` and `BrowserWatch` live in `watcher/browser_probe.rs`.

/// One detection pass; `Err` when microphone activity could not be read.
fn detect_meeting(
    detector: &mut MeetingDetector,
    observed_microphone_apps: &mut Vec<(i32, String)>,
    browser: &mut BrowserWatch,
    seen_calls: &mut crate::meeting::seen_calls::SeenCalls,
    choices: &[crate::app_settings::MeetingProviderChoice],
    default: crate::app_settings::MeetingPolicy,
) -> Result<Option<Detection>, ()> {
    let microphone_apps = match active_microphone_applications() {
        Ok(applications) => applications,
        Err(error) => {
            tracing::warn!(%error, "could not inspect microphone activity");
            return Err(());
        }
    };
    let observed = microphone_apps
        .iter()
        .map(|application| (application.pid, application.bundle_id.clone()))
        .collect::<Vec<_>>();
    if observed != *observed_microphone_apps {
        let applications = microphone_apps
            .iter()
            .map(|application| {
                format!(
                    "{} ({}, pid {})",
                    application.name, application.bundle_id, application.pid
                )
            })
            .collect::<Vec<_>>();
        tracing::info!(?applications, "microphone application activity changed");
        *observed_microphone_apps = observed;
    }
    if microphone_apps.iter().any(|application| {
        application
            .canonical_bundle_id()
            .is_some_and(|id| detector.is_application_snoozed(id))
    }) {
        detector.keep_snooze_alive();
    }
    let mut applications = microphone_apps
        .into_iter()
        .filter(|application| application.is_supported_meeting_app())
        .filter(|application| {
            application
                .canonical_bundle_id()
                .is_none_or(|id| !detector.is_application_snoozed(id))
        })
        .collect::<Vec<_>>();
    applications.sort_by_key(|application| application.detection_priority());
    let mut candidate = None;
    for application in applications {
        let context = browser.context(Some(&application), |_| false);
        let Some(found) = candidate_from_microphone(&application, &context) else {
            continue;
        };
        if found.policy(choices, default) == crate::app_settings::MeetingPolicy::NeverOffer {
            seen_calls.note(&found, crate::calendar::wall_clock_ms());
            continue;
        }
        candidate = Some(found);
        break;
    }
    let detection = detector.detect(candidate, choices, default);
    if let Some(Detection::Offer(seen) | Detection::Record(seen)) = &detection {
        seen_calls.note(seen, crate::calendar::wall_clock_ms());
    }
    if let Some(Detection::Offer(candidate)) = &detection {
        tracing::info!(
            source = candidate.source.label(),
            title = candidate.title,
            "meeting recording offer triggered"
        );
    }
    Ok(detection)
}

/// Writes notes on a background thread; the UI refreshes from the manifest
/// whether generation succeeds or fails.
pub(super) fn start_notes(id: String, events: &SyncSender<ControllerEvent>) {
    let finished = events.clone();
    let pending = id.clone();
    if meeting::spawn_summary(id.clone(), move |result| {
        let _ = finished.send(match result {
            Ok(manifest) => ControllerEvent::NotesFinished(Box::new(manifest)),
            Err(_) => ControllerEvent::NotesProgress(pending),
        });
    }) {
        let _ = events.send(ControllerEvent::NotesProgress(id));
    }
}

#[cfg(debug_assertions)]
pub fn probe() -> Result<()> {
    for application in active_microphone_applications()? {
        println!(
            "{}\t{}\t{}\t{}",
            application.pid,
            if application.is_supported_meeting_app() {
                "meeting"
            } else {
                "other"
            },
            application.bundle_id,
            application.name
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_alone_never_keeps_the_titling_and_reminder_list() {
        let menu_only = ReadSources::new(false, true, false);
        assert!(!menu_only.meetings);
        assert!(menu_only.menu);
        // Reminders keep the read they always had.
        let reminders = ReadSources::new(true, false, false);
        assert!(reminders.meetings);
        assert!(!reminders.menu);
        let both = ReadSources::new(true, true, true);
        assert!(both.meetings);
        assert!(both.menu);
    }

    #[test]
    fn a_menu_only_read_and_a_new_lab_both_force_an_immediate_read() {
        // Reminders coming back after a menu-only read must not reuse it:
        // their titling and reminder list is empty.
        let mut reminders = Reminders {
            read_at_ms: Some(1_000),
            menu_only_read: true,
            ..Reminders::default()
        };
        reminders.prepare_read(true, true);
        assert_eq!(reminders.read_at_ms, None);
        assert!(!reminders.menu_only_read);

        // The menu's first poll after the lab comes on reads at once too.
        let mut reminders = Reminders {
            read_at_ms: Some(1_000),
            ..Reminders::default()
        };
        reminders.prepare_read(true, true);
        assert_eq!(reminders.read_at_ms, None);

        // Once the menu has read, a fresh read is kept.
        reminders.menu_read = true;
        reminders.read_at_ms = Some(2_000);
        reminders.prepare_read(true, true);
        assert_eq!(reminders.read_at_ms, Some(2_000));

        // With the menu off nothing is forced, and its next turn reads.
        reminders.prepare_read(true, false);
        assert_eq!(reminders.read_at_ms, Some(2_000));
        assert!(!reminders.menu_read);
        reminders.prepare_read(true, true);
        assert_eq!(reminders.read_at_ms, None);
    }

    #[test]
    fn joining_from_the_menu_withdraws_its_reminder_and_starts_nothing() {
        let (events, received) = mpsc::sync_channel(4);
        let mut reminders = Reminders::default();
        let meeting = meeting("sync", 100, 30);
        assert!(matches!(
            reminders
                .scheduler
                .poll(std::slice::from_ref(&meeting), 99 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));
        let mut recording = None;
        handle_command(
            &mut recording,
            &mut None,
            &mut MeetingDetector::default(),
            &mut reminders,
            ControllerCommand::JoinFromMenu(meeting.clone()),
            true,
            &events,
        );
        assert!(recording.is_none(), "joining from the menu never records");
        assert!(matches!(
            received.try_recv(),
            Ok(ControllerEvent::ReminderWithdrawn { occurrence })
                if occurrence == meeting.occurrence()
        ));
        // It was recorded as reminded, so it never pops later.
        assert_eq!(
            reminders
                .scheduler
                .poll(std::slice::from_ref(&meeting), 100 * MINUTE, MINUTE),
            None
        );
    }

    #[test]
    fn only_automatic_recordings_stop_when_the_call_ends_and_only_with_the_lab_on() {
        use CallEndStop::*;
        assert!(stops_when_call_ends(Automatic, true, false));
        // Manual, offered, and calendar recordings never stop on their own...
        assert!(!stops_when_call_ends(OnRequest, true, false));
        // ...until Labs › Stop every call recording when the call ends, which
        // leaves Always record to its own setting.
        assert!(stops_when_call_ends(OnRequest, true, true));
        assert!(stops_when_call_ends(OnRequest, false, true));
        assert!(!stops_when_call_ends(Automatic, false, true));
        // A by-hand recording of no call has nothing to watch, ever.
        assert!(!stops_when_call_ends(Unwatched, false, true));
        // The toggle off leaves every recording running until Stop.
        assert!(!stops_when_call_ends(Automatic, false, false));
        assert!(!stops_when_call_ends(OnRequest, false, false));
    }

    #[test]
    fn keep_recording_disarms_a_pending_automatic_stop() {
        let (events, _received) = mpsc::sync_channel(4);
        let (_update_sender, updates) = mpsc::sync_channel(1);
        let mut recording = Some(ActiveRecording {
            id: None,
            title: "WhatsApp call".into(),
            application: Some("net.whatsapp.WhatsApp".into()),
            app_label: "WhatsApp".into(),
            automatic: true,
            presence: CallPresence::default(),
            watch: CallWatch::default(),
            auto_stop: AutoStop::default(),
            call_switch: CallSwitch::new(None),
            call_stop: AutoStop::default(),
            stop: Arc::new(AtomicBool::new(false)),
            discard: Arc::new(AtomicBool::new(false)),
            updates,
            reported_started: true,
            playback_locked_noted: false,
            worker: thread::spawn(|| Err(eyre!("not recording"))),
        });
        if let Some(active) = recording.as_mut() {
            active.auto_stop.arm();
        }
        handle_command(
            &mut recording,
            &mut None,
            &mut MeetingDetector::default(),
            &mut Reminders::default(),
            ControllerCommand::KeepRecording,
            true,
            &events,
        );
        let active = recording.as_mut().unwrap();
        assert!(!active.auto_stop.disarm(), "nothing is left to stop");
        assert!(!active.stop.load(Ordering::Relaxed));
    }

    /// A recording as `start_recording` builds one, for the checks that only
    /// read its state.
    fn active_recording(
        application: Option<&str>,
        automatic: bool,
        call: Option<&str>,
    ) -> ActiveRecording {
        let (_update_sender, updates) = mpsc::sync_channel(1);
        ActiveRecording {
            id: Some("1700000000000".into()),
            title: "Meet - Design sync".into(),
            application: application.map(str::to_string),
            app_label: "Google Meet".into(),
            automatic,
            presence: CallPresence::default(),
            watch: CallWatch::default(),
            auto_stop: AutoStop::default(),
            call_switch: CallSwitch::new(call.map(str::to_string)),
            call_stop: AutoStop::default(),
            stop: Arc::new(AtomicBool::new(false)),
            discard: Arc::new(AtomicBool::new(false)),
            updates,
            reported_started: true,
            playback_locked_noted: false,
            worker: thread::spawn(|| Err(eyre!("not recording"))),
        }
    }

    #[test]
    fn stop_request_is_not_a_capture_stopped_acknowledgment() {
        let (events, read) = mpsc::sync_channel(4);
        let mut active = active_recording(None, false, None);
        let (updates, worker) = mpsc::sync_channel(1);
        let (finish, wait) = mpsc::channel();
        active.worker = thread::spawn(move || {
            wait.recv().unwrap();
            Err(eyre!("fixture"))
        });
        active.updates = worker;
        let mut detector = MeetingDetector::default();
        active.end(&mut detector, &events);
        active.end(&mut detector, &events);
        assert!(active.stop.load(Ordering::Relaxed));
        assert!(matches!(read.try_recv(), Ok(ControllerEvent::Stopping)));
        assert!(read.try_recv().is_err());
        updates
            .send(meeting::RecordingUpdate::Transcribing)
            .unwrap();
        let mut active = Some(active);
        let mut browser = BrowserWatch::new(ContextSnapshot::capture_for_meeting);
        poll_recording(&mut active, &mut detector, &mut browser, &events).unwrap();
        assert!(matches!(read.try_recv(), Ok(ControllerEvent::Transcribing)));
        assert!(read.try_recv().is_err());
        finish.send(()).unwrap();
        assert!(active.unwrap().worker.join().unwrap().is_err());
    }

    #[test]
    fn a_stop_naming_another_meeting_leaves_the_recording_running() {
        let stop = |recording: ActiveRecording, command| {
            let (events, _received) = mpsc::sync_channel(4);
            let mut recording = Some(recording);
            handle_command(
                &mut recording,
                &mut None,
                &mut MeetingDetector::default(),
                &mut Reminders::default(),
                command,
                true,
                &events,
            );
            recording.unwrap().stop.load(Ordering::Relaxed)
        };
        let ours = || active_recording(None, false, None);
        // A late stop for the last meeting never ends the next one.
        assert!(!stop(
            ours(),
            ControllerCommand::StopMeeting("1690000000000".into())
        ));
        // Nor one still starting, which has no id yet.
        let mut starting = ours();
        starting.id = None;
        assert!(!stop(
            starting,
            ControllerCommand::StopMeeting("1700000000000".into())
        ));
        assert!(stop(
            ours(),
            ControllerCommand::StopMeeting("1700000000000".into())
        ));
        assert!(stop(ours(), ControllerCommand::Stop));
    }

    #[test]
    fn keep_recording_disarms_the_call_switch_stop_too() {
        let (events, _received) = mpsc::sync_channel(4);
        let mut active = active_recording(
            Some("company.thebrowser.Browser"),
            true,
            Some("abc-defg-hij"),
        );
        active.auto_stop.arm();
        active.call_stop.arm();
        let mut recording = Some(active);
        handle_command(
            &mut recording,
            &mut None,
            &mut MeetingDetector::default(),
            &mut Reminders::default(),
            ControllerCommand::KeepRecording,
            true,
            &events,
        );
        let active = recording.as_mut().unwrap();
        assert!(!active.auto_stop.disarm(), "the absence stop was dropped");
        assert!(
            !active.call_stop.disarm(),
            "the call switch stop was dropped"
        );
        assert!(!active.stop.load(Ordering::Relaxed));
    }

    #[test]
    fn toggle_command_respects_gates_and_stops_idempotently() {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
        struct ResetLab;
        impl Drop for ResetLab {
            fn drop(&mut self) {
                crate::labs::apply(&crate::app_settings::LabsSettings::default());
            }
        }
        let _reset = ResetLab;

        let (events, read) = mpsc::sync_channel(4);
        let mut recording = None;
        let mut importing = None;
        let mut detector = MeetingDetector::default();
        let mut reminders = Reminders::default();

        // Lab off: Toggle starts nothing even with Meetings on.
        crate::labs::apply(&crate::app_settings::LabsSettings::default());
        handle_command(
            &mut recording,
            &mut importing,
            &mut detector,
            &mut reminders,
            ControllerCommand::Toggle,
            true,
            &events,
        );
        assert!(recording.is_none());
        assert!(read.try_recv().is_err());

        // Meetings off: Toggle starts nothing even with the lab on.
        let labs_on = crate::app_settings::LabsSettings {
            meeting_shortcut: true,
            ..Default::default()
        };
        crate::labs::apply(&labs_on);
        handle_command(
            &mut recording,
            &mut importing,
            &mut detector,
            &mut reminders,
            ControllerCommand::Toggle,
            false,
            &events,
        );
        assert!(recording.is_none());
        assert!(read.try_recv().is_err());

        // Active recording with both on: first Toggle stops it, and a second
        // Toggle while stopping/transcribing neither emits again nor restarts.
        let mut active = active_recording(None, false, None);
        let (_updates, worker_rx) = mpsc::sync_channel(1);
        let (finish, wait) = mpsc::channel();
        active.worker = thread::spawn(move || {
            wait.recv().unwrap();
            Err(eyre!("fixture"))
        });
        active.updates = worker_rx;
        recording = Some(active);

        handle_command(
            &mut recording,
            &mut importing,
            &mut detector,
            &mut reminders,
            ControllerCommand::Toggle,
            true,
            &events,
        );
        assert!(recording.as_ref().unwrap().stop.load(Ordering::Relaxed));
        assert!(matches!(read.try_recv(), Ok(ControllerEvent::Stopping)));

        handle_command(
            &mut recording,
            &mut importing,
            &mut detector,
            &mut reminders,
            ControllerCommand::Toggle,
            true,
            &events,
        );
        assert!(recording.is_some());
        assert!(read.try_recv().is_err());

        finish.send(()).unwrap();
        assert!(recording.unwrap().worker.join().unwrap().is_err());
    }

    #[test]
    fn keep_recording_keeps_the_code_that_was_counting() {
        use crate::meeting::detection::CALL_CHANGED_AFTER;
        let (events, _received) = mpsc::sync_channel(4);
        let mut active = active_recording(
            Some("company.thebrowser.Browser"),
            true,
            Some("abc-defg-hij"),
        );
        // Another code has shown long enough to be a different call.
        let base = Instant::now();
        assert!(!active.call_switch.observe_at(Some("xyz-wxyz-xyz"), base));
        assert!(
            active
                .call_switch
                .observe_at(Some("xyz-wxyz-xyz"), base + CALL_CHANGED_AFTER)
        );
        assert!(active.call_switch.changed());
        active.call_stop.arm();
        let mut recording = Some(active);
        handle_command(
            &mut recording,
            &mut None,
            &mut MeetingDetector::default(),
            &mut Reminders::default(),
            ControllerCommand::KeepRecording,
            true,
            &events,
        );
        let active = recording.as_mut().unwrap();
        assert!(!active.call_switch.changed());
        assert!(!active.call_stop.disarm());
        // Keeping again with nothing counting never forgets the kept code.
        handle_command(
            &mut recording,
            &mut None,
            &mut MeetingDetector::default(),
            &mut Reminders::default(),
            ControllerCommand::KeepRecording,
            true,
            &events,
        );
        let active = recording.as_mut().unwrap();
        let later = base + Duration::from_secs(120);
        assert!(!active.call_switch.observe_at(Some("xyz-wxyz-xyz"), later));
        assert!(
            !active
                .call_switch
                .observe_at(Some("xyz-wxyz-xyz"), later + CALL_CHANGED_AFTER),
            "the kept code ended the recording anyway"
        );
        assert!(!active.call_switch.changed());
        assert!(!active.stop.load(Ordering::Relaxed));
    }

    #[test]
    fn only_an_automatic_browser_call_with_a_code_keeps_reading_its_page() {
        let arc = Some("company.thebrowser.Browser");
        assert!(watching_call_switch(
            Some(&active_recording(arc, true, Some("abc-defg-hij"))),
            true
        ));
        // Stop when the call ends off: the page is dropped as before.
        assert!(!watching_call_switch(
            Some(&active_recording(arc, true, Some("abc-defg-hij"))),
            false
        ));
        // Manual/offered recordings never watch.
        assert!(!watching_call_switch(
            Some(&active_recording(arc, false, Some("abc-defg-hij"))),
            true
        ));
        // A page that named no code has nothing to compare.
        assert!(!watching_call_switch(
            Some(&active_recording(arc, true, None)),
            true
        ));
        // A call app is ended by its microphone, not by a page.
        assert!(!watching_call_switch(
            Some(&active_recording(
                Some("us.zoom.xos"),
                true,
                Some("abc-defg-hij")
            )),
            true
        ));
        // Calendar and manual recordings have no application.
        assert!(!watching_call_switch(
            Some(&active_recording(None, true, Some("abc-defg-hij"))),
            true
        ));
        assert!(!watching_call_switch(None, true));
        // Once told to stop (transcribing), the page is dropped and detection
        // resumes with a fresh burst.
        let stopped = active_recording(arc, true, Some("abc-defg-hij"));
        stopped.stop.store(true, Ordering::Relaxed);
        assert!(!watching_call_switch(Some(&stopped), true));
    }

    #[test]
    fn turning_the_lab_off_drops_an_armed_call_switch_stop() {
        let (events, received) = mpsc::sync_channel(4);
        let arc = Some("company.thebrowser.Browser");
        let mut active = active_recording(arc, true, Some("abc-defg-hij"));
        active.call_stop.arm();
        let mut recording = Some(active);
        disarm_call_stop_unless_watching(
            &mut recording,
            false,
            &mut MeetingDetector::default(),
            &events,
        );
        let active = recording.as_mut().unwrap();
        assert!(!active.call_stop.disarm(), "the armed stop was kept");
        assert!(!active.stop.load(Ordering::Relaxed));
        // Its notice would otherwise claim a stop nothing is counting.
        assert!(matches!(
            received.try_recv(),
            Ok(ControllerEvent::CallEndedWithdrawn)
        ));
        assert!(received.try_recv().is_err(), "one withdrawal only");

        // While its setting is on and the page watched, the deadline stays.
        let mut active = active_recording(arc, true, Some("abc-defg-hij"));
        active.call_stop.arm();
        let mut recording = Some(active);
        disarm_call_stop_unless_watching(
            &mut recording,
            true,
            &mut MeetingDetector::default(),
            &events,
        );
        assert!(recording.as_mut().unwrap().call_stop.disarm());
        assert!(
            received.try_recv().is_err(),
            "a watched page keeps its stop"
        );
    }

    #[test]
    fn the_page_returning_during_the_grace_forgets_the_switched_call() {
        use crate::meeting::detection::CALL_CHANGED_AFTER;
        let (events, _received) = mpsc::sync_channel(4);
        let mut detector = MeetingDetector::default();
        detector.call_switched(Some("abc-defg-hij".into()), meet_candidate());
        let mut active = active_recording(
            Some("company.thebrowser.Browser"),
            true,
            Some("abc-defg-hij"),
        );
        // The page named the next call long enough to arm the stop, then came
        // back to the recorded one before the grace ran out.
        let base = Instant::now();
        assert!(!active.call_switch.observe_at(Some("xyz-wxyz-xyz"), base));
        assert!(
            active
                .call_switch
                .observe_at(Some("xyz-wxyz-xyz"), base + CALL_CHANGED_AFTER)
        );
        active.call_stop.arm();
        assert!(!active.call_switch.observe_at(
            Some("abc-defg-hij"),
            base + CALL_CHANGED_AFTER + Duration::from_secs(1)
        ));
        withdraw_call_switch_stop(
            &active.call_switch,
            &mut active.call_stop,
            &active.auto_stop,
            &mut detector,
            &events,
        );
        assert!(!active.call_stop.disarm(), "the stop was left pending");
        assert!(
            detector.switched_call().is_none(),
            "the withdrawn stop kept the call its page named"
        );
    }

    #[test]
    fn a_hand_stop_keeps_the_switched_call() {
        let (events, _received) = mpsc::sync_channel(4);
        let mut detector = MeetingDetector::default();
        detector.call_switched(Some("abc-defg-hij".into()), meet_candidate());
        let mut active = active_recording(
            Some("company.thebrowser.Browser"),
            true,
            Some("abc-defg-hij"),
        );
        active.call_stop.arm();
        // Stop pressed during the grace: the recording is already stopping,
        // so its armed page stop goes without forgetting the call its page
        // named, and the next recording starts that call.
        active.stop.store(true, Ordering::Relaxed);
        let mut recording = Some(active);
        disarm_call_stop_unless_watching(&mut recording, false, &mut detector, &events);
        assert!(
            !recording.as_mut().unwrap().call_stop.disarm(),
            "the armed stop was kept"
        );
        assert!(
            detector.switched_call().is_some(),
            "the hand stop forgot the call its page named"
        );
    }

    #[test]
    fn the_page_naming_the_recorded_call_again_withdraws_a_pending_stop() {
        use crate::meeting::detection::CALL_CHANGED_AFTER;
        let (events, received) = mpsc::sync_channel(4);
        let mut active = active_recording(
            Some("company.thebrowser.Browser"),
            true,
            Some("abc-defg-hij"),
        );
        // Another code counted long enough to arm the stop, then the
        // recorded call's page came back before the deadline.
        let base = Instant::now();
        assert!(!active.call_switch.observe_at(Some("xyz-wxyz-xyz"), base));
        assert!(
            active
                .call_switch
                .observe_at(Some("xyz-wxyz-xyz"), base + CALL_CHANGED_AFTER)
        );
        active.call_stop.arm();
        assert!(!active.call_switch.observe_at(
            Some("abc-defg-hij"),
            base + CALL_CHANGED_AFTER + Duration::from_secs(1)
        ));
        withdraw_call_switch_stop(
            &active.call_switch,
            &mut active.call_stop,
            &active.auto_stop,
            &mut MeetingDetector::default(),
            &events,
        );
        assert!(matches!(
            received.try_recv(),
            Ok(ControllerEvent::CallEndedWithdrawn)
        ));
        assert!(received.try_recv().is_err(), "one withdrawal only");
        assert!(!active.call_stop.disarm(), "the stop was left pending");
        assert!(!active.stop.load(Ordering::Relaxed));

        // Nothing pending: nothing is withdrawn.
        withdraw_call_switch_stop(
            &active.call_switch,
            &mut active.call_stop,
            &active.auto_stop,
            &mut MeetingDetector::default(),
            &events,
        );
        assert!(received.try_recv().is_err());

        // A page still naming another call keeps its stop and says nothing.
        assert!(
            !active
                .call_switch
                .observe_at(Some("xyz-wxyz-xyz"), base + Duration::from_secs(120))
        );
        active.call_stop.arm();
        withdraw_call_switch_stop(
            &active.call_switch,
            &mut active.call_stop,
            &active.auto_stop,
            &mut MeetingDetector::default(),
            &events,
        );
        assert!(active.call_stop.disarm(), "the stop was dropped mid-count");
        assert!(received.try_recv().is_err());

        // The recorded code back while the absence count runs: the page stop
        // goes, but the shared notice stays for the other.
        assert!(
            !active
                .call_switch
                .observe_at(Some("abc-defg-hij"), base + Duration::from_secs(180))
        );
        active.call_stop.arm();
        active.auto_stop.arm();
        withdraw_call_switch_stop(
            &active.call_switch,
            &mut active.call_stop,
            &active.auto_stop,
            &mut MeetingDetector::default(),
            &events,
        );
        assert!(!active.call_stop.disarm(), "the page stop was not dropped");
        assert!(active.auto_stop.armed(), "the absence stop still counts");
        assert!(received.try_recv().is_err(), "the notice stays");
    }

    #[test]
    fn the_call_coming_back_withdraws_a_pending_absence_stop_once() {
        let (events, received) = mpsc::sync_channel(4);
        let mut absence = AutoStop::default();
        let mut page = AutoStop::default();
        assert!(
            !withdraw_stop(&mut absence, &page, &events),
            "nothing was counting"
        );
        assert!(received.try_recv().is_err());

        // Both deadlines count one notice: the first to go leaves it up.
        absence.arm();
        page.arm();
        assert!(withdraw_stop(&mut absence, &page, &events));
        assert!(page.armed(), "the page stop still counts");
        assert!(received.try_recv().is_err(), "the notice stays");

        // The last one goes: the notice goes with it, once.
        assert!(withdraw_stop(&mut page, &absence, &events));
        assert!(matches!(
            received.try_recv(),
            Ok(ControllerEvent::CallEndedWithdrawn)
        ));
        assert!(received.try_recv().is_err(), "one withdrawal only");

        // The controller disarms every pass while the call is present, and
        // only the pass that dropped a stop says anything.
        assert!(!withdraw_stop(&mut absence, &page, &events));
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn an_import_is_refused_while_a_recording_runs_or_another_import_does() {
        let (events, received) = mpsc::sync_channel(4);
        let (_update_sender, updates) = mpsc::sync_channel(1);
        let mut recording = Some(ActiveRecording {
            id: None,
            title: "Zoom call".into(),
            application: None,
            app_label: "Zoom".into(),
            automatic: false,
            presence: CallPresence::default(),
            watch: CallWatch::default(),
            auto_stop: AutoStop::default(),
            call_switch: CallSwitch::new(None),
            call_stop: AutoStop::default(),
            stop: Arc::new(AtomicBool::new(false)),
            discard: Arc::new(AtomicBool::new(false)),
            updates,
            reported_started: true,
            playback_locked_noted: false,
            worker: thread::spawn(|| Err(eyre!("not recording"))),
        });
        start_import(
            &mut recording,
            &mut None,
            meeting::import_request::ImportRequest::file(PathBuf::from("/tmp/call.m4a")),
            &events,
        );
        match received.try_recv() {
            Ok(ControllerEvent::ImportFailed { error }) => {
                assert!(error.contains("Stop the recording"), "{error}");
            }
            _ => panic!("a recording did not refuse the import"),
        }

        let mut recording = None;
        let mut importing = Some(ImportWorker {
            worker: thread::spawn(|| Err(eyre!("not imported"))),
            file: "call.m4a".into(),
            _claim: std::sync::Arc::new(meeting::import_request::ImportClaim::detached()),
        });
        start_import(
            &mut recording,
            &mut importing,
            meeting::import_request::ImportRequest::file(PathBuf::from("/tmp/call.m4a")),
            &events,
        );
        match received.try_recv() {
            Ok(ControllerEvent::ImportFailed { error }) => {
                assert!(error.contains("already running"), "{error}");
            }
            _ => panic!("a running import did not refuse another"),
        }
    }

    fn banshee_tab() -> ContextSnapshot {
        ContextSnapshot {
            application: Some("Brave Browser".into()),
            browser_url: Some(url::Url::parse("https://banshee.app/standup").unwrap()),
            window_title: Some("Standup".into()),
            ..ContextSnapshot::default()
        }
    }

    /// A Google Meet call's page in the test browser, for the call-switch
    /// checks.
    fn meet_candidate() -> MeetingCandidate {
        let tab = ContextSnapshot {
            application: Some("Brave Browser".into()),
            browser_url: Some(url::Url::parse("https://meet.google.com/xyz-wxyz-xyz").unwrap()),
            window_title: Some("Meet - Standup".into()),
            ..ContextSnapshot::default()
        };
        candidate_from_microphone(&brave(), &tab).unwrap()
    }

    fn brave() -> ActiveMicrophoneApplication {
        ActiveMicrophoneApplication {
            pid: 1,
            bundle_id: "com.brave.Browser.helper".into(),
            name: "Brave Browser Helper".into(),
        }
    }

    #[test]
    fn a_slow_tab_query_never_holds_up_the_loop() {
        fn slow(_: &str) -> Result<ContextSnapshot> {
            thread::sleep(Duration::from_millis(400));
            Ok(banshee_tab())
        }
        let mut probe = TabProbe::new(slow);
        let started = Instant::now();
        assert_eq!(
            probe.page("com.brave.Browser", started, false),
            ContextSnapshot::default()
        );
        assert!(started.elapsed() < Duration::from_millis(200));
        // The answer is picked up on a later pass.
        let deadline = Instant::now() + Duration::from_secs(10);
        while probe.page("com.brave.Browser", Instant::now(), false) == ContextSnapshot::default() {
            assert!(Instant::now() < deadline, "the tab query never answered");
            thread::sleep(Duration::from_millis(20));
        }
        // It answered for that browser only, and is dropped with the call.
        assert_eq!(
            probe.latest.as_ref().map(|(bundle, ..)| bundle.as_str()),
            Some("com.brave.Browser")
        );
        probe.reset();
        assert!(probe.latest.is_none());
    }

    #[test]
    fn a_snoozed_or_non_browser_application_is_not_queried() {
        use std::sync::atomic::AtomicUsize;
        static QUERIES: AtomicUsize = AtomicUsize::new(0);
        fn counted(_: &str) -> Result<ContextSnapshot> {
            QUERIES.fetch_add(1, Ordering::SeqCst);
            Ok(banshee_tab())
        }
        let mut watch = BrowserWatch::new(counted);
        assert_eq!(
            watch.context(Some(&brave()), |_| true),
            ContextSnapshot::default()
        );
        assert_eq!(watch.context(None, |_| false), ContextSnapshot::default());
        let slack = ActiveMicrophoneApplication {
            pid: 2,
            bundle_id: "com.tinyspeck.slackmacgap.helper".into(),
            name: "Slack Helper".into(),
        };
        assert_eq!(
            watch.context(Some(&slack), |_| false),
            ContextSnapshot::default()
        );
        thread::sleep(Duration::from_millis(100));
        assert_eq!(QUERIES.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_browser_s_tabs_are_queried_by_its_canonical_id() {
        use std::sync::Mutex;
        static QUERIED: Mutex<Vec<String>> = Mutex::new(Vec::new());
        fn recorded(bundle_id: &str) -> Result<ContextSnapshot> {
            QUERIED.lock().unwrap().push(bundle_id.to_string());
            Ok(banshee_tab())
        }
        // Windows names the browser holding the microphone by its executable.
        let chrome = ActiveMicrophoneApplication {
            pid: 3,
            bundle_id: "chrome.exe".into(),
            name: "Google Chrome".into(),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut watch = BrowserWatch::new(recorded);
        while watch.context(Some(&chrome), |_| false) == ContextSnapshot::default() {
            assert!(Instant::now() < deadline, "the tab query never answered");
            thread::sleep(Duration::from_millis(20));
        }
        let mut watch = BrowserWatch::new(recorded);
        while watch.recording_context(&chrome) == ContextSnapshot::default() {
            assert!(Instant::now() < deadline, "the tab query never answered");
            thread::sleep(Duration::from_millis(20));
        }
        let queried = QUERIED.lock().unwrap();
        assert!(!queried.is_empty());
        assert!(queried.iter().all(|bundle| bundle == "com.google.Chrome"));
    }

    #[test]
    fn a_reset_drops_the_answer_in_flight_without_starting_a_second_query() {
        use std::sync::atomic::AtomicUsize;
        static QUERIES: AtomicUsize = AtomicUsize::new(0);
        fn slow(_: &str) -> Result<ContextSnapshot> {
            QUERIES.fetch_add(1, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(400));
            Ok(banshee_tab())
        }
        let mut probe = TabProbe::new(slow);
        probe.page("com.brave.Browser", Instant::now(), false);
        probe.reset();
        // The first query is still running: no second one starts beside it.
        thread::sleep(Duration::from_millis(100));
        probe.page("com.brave.Browser", Instant::now(), false);
        assert_eq!(QUERIES.load(Ordering::SeqCst), 1);
        // Once it finishes, its answer belongs to the earlier call.
        thread::sleep(Duration::from_millis(500));
        assert_eq!(
            probe.page("com.brave.Browser", Instant::now(), false),
            ContextSnapshot::default()
        );
        assert!(probe.latest.is_none());
    }

    #[test]
    fn an_answer_is_dated_by_when_its_query_finished() {
        fn quick(_: &str) -> Result<ContextSnapshot> {
            Ok(banshee_tab())
        }
        let mut probe = TabProbe::new(quick);
        let started = Instant::now();
        probe.page("com.brave.Browser", started, false);
        thread::sleep(Duration::from_millis(300));
        // Polled well after the query finished: the answer is already old.
        let polled = started + TAB_QUERY_MAX_AGE + Duration::from_secs(1);
        assert_eq!(
            probe.page("com.brave.Browser", polled, false),
            ContextSnapshot::default()
        );
    }

    #[test]
    fn tab_queries_back_off_after_the_first_thirty_seconds_and_reset() {
        use std::sync::atomic::AtomicUsize;
        static QUERIES: AtomicUsize = AtomicUsize::new(0);
        fn counted(_: &str) -> Result<ContextSnapshot> {
            QUERIES.fetch_add(1, Ordering::SeqCst);
            Ok(banshee_tab())
        }
        // A query runs on its own thread, so wait with a deadline until its
        // answer is received: polling at the query's own start time can never
        // start another one, so this only drains the answer.
        let settle = |probe: &mut TabProbe, at: Instant, expected: usize| {
            let deadline = Instant::now() + Duration::from_secs(5);
            while QUERIES.load(Ordering::SeqCst) < expected || probe.running.is_some() {
                assert!(Instant::now() < deadline, "the tab query never finished");
                probe.page("com.brave.Browser", at, false);
                thread::sleep(Duration::from_millis(2));
            }
            assert_eq!(QUERIES.load(Ordering::SeqCst), expected);
        };
        let mut probe = TabProbe::new(counted);
        let started = Instant::now();
        // The first 30 s ask every second; `started` records the query
        // synchronously, so a backed-off call is proven by it not moving.
        probe.page("com.brave.Browser", started, false);
        assert_eq!(probe.started, Some(started));
        settle(&mut probe, started, 1);
        let at_1 = started + Duration::from_secs(1);
        probe.page("com.brave.Browser", at_1, false);
        assert_eq!(probe.started, Some(at_1));
        settle(&mut probe, at_1, 2);

        // From then on they are 30 s apart; an answer waits that long.
        let at_29 = started + Duration::from_secs(29);
        probe.page("com.brave.Browser", at_29, false);
        assert_eq!(probe.started, Some(at_29));
        settle(&mut probe, at_29, 3);
        probe.page(
            "com.brave.Browser",
            started + Duration::from_secs(31),
            false,
        );
        assert_eq!(
            probe.started,
            Some(at_29),
            "a backed-off query started early"
        );
        let at_59 = started + Duration::from_secs(59);
        probe.page("com.brave.Browser", at_59, false);
        assert_eq!(probe.started, Some(at_59));
        settle(&mut probe, at_59, 4);

        // A reset starts a fresh burst at once.
        probe.reset();
        let at_61 = started + Duration::from_secs(61);
        probe.page("com.brave.Browser", at_61, false);
        assert_eq!(probe.started, Some(at_61));
        settle(&mut probe, at_61, 5);
    }

    #[test]
    fn a_watched_page_is_queried_every_two_seconds_instead_of_backing_off() {
        fn counted(_: &str) -> Result<ContextSnapshot> {
            Ok(banshee_tab())
        }
        let mut probe = TabProbe::new(counted);
        let started = Instant::now();
        // A recording watches its page: two seconds, however long the browser
        // has held the microphone.
        assert_eq!(
            probe.interval("com.brave.Browser", started, true),
            TAB_QUERY_WATCH
        );
        assert_eq!(
            probe.interval("com.brave.Browser", started + Duration::from_secs(31), true),
            TAB_QUERY_WATCH
        );
        assert_eq!(
            probe.interval(
                "com.brave.Browser",
                started + Duration::from_secs(120),
                true
            ),
            TAB_QUERY_WATCH
        );
        // Once nothing watches, detection resumes with a fresh burst, then
        // backs off as before.
        assert_eq!(
            probe.interval(
                "com.brave.Browser",
                started + Duration::from_secs(120),
                false
            ),
            TAB_QUERY_INTERVAL
        );
        assert_eq!(
            probe.interval(
                "com.brave.Browser",
                started + Duration::from_secs(150),
                false
            ),
            TAB_QUERY_BACKOFF
        );
    }

    #[test]
    fn a_cold_tab_query_then_its_answer_leads_to_a_banshee_offer() {
        fn banshee(_: &str) -> Result<ContextSnapshot> {
            thread::sleep(Duration::from_millis(300));
            Ok(banshee_tab())
        }
        let mut browser = BrowserWatch::new(banshee);
        let mut detector = MeetingDetector::default();
        let started = Instant::now();
        let mut first = true;
        let offer = loop {
            assert!(started.elapsed() < Duration::from_secs(10), "no offer");
            let context = browser.context(Some(&brave()), |_| false);
            if first {
                // The cold miss: the page is not known yet.
                assert_eq!(context, ContextSnapshot::default());
                first = false;
            }
            let candidate = candidate_from_microphone(&brave(), &context);
            if let Some(detection) =
                detector.detect(candidate, &[], crate::app_settings::MeetingPolicy::Ask)
            {
                break detection;
            }
            thread::sleep(Duration::from_millis(50));
        };
        let Detection::Offer(candidate) = offer else {
            panic!("expected an offer, not {offer:?}");
        };
        assert_eq!(candidate.site.as_deref(), Some("banshee.app"));
        // Offered at the known service's 2 s, not the 20 s of an unknown page.
        // (That it counts from the first pass is checked on the detector.)
        assert!(started.elapsed() >= Duration::from_secs(2));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    const MINUTE: i64 = 60_000;

    fn meeting(id: &str, start_minute: i64, minutes: i64) -> CalendarMeeting {
        CalendarMeeting {
            id: id.into(),
            title: id.into(),
            start_ms: start_minute * MINUTE,
            end_ms: (start_minute + minutes) * MINUTE,
            attendees: vec!["Ana Ruiz".into()],
            link: None,
        }
    }

    #[test]
    fn no_reminder_shows_over_a_recording() {
        let mut reminders = Reminders {
            meetings: vec![meeting("sync", 100, 30)],
            ..Reminders::default()
        };
        assert_eq!(reminders.step(true, 99 * MINUTE, MINUTE), None);
        // After the recording, it shows if still due.
        assert!(matches!(
            reminders.step(false, 100 * MINUTE, MINUTE),
            Some(ReminderUpdate::Show(_))
        ));

        // A recording that starts while one shows closes it for good.
        let mut reminders = Reminders {
            meetings: vec![meeting("sync", 100, 30)],
            ..Reminders::default()
        };
        assert!(reminders.step(false, 99 * MINUTE, MINUTE).is_some());
        reminders.scheduler.clear();
        assert_eq!(reminders.step(true, 99 * MINUTE + 1_000, MINUTE), None);
        assert_eq!(reminders.step(false, 102 * MINUTE, MINUTE), None);
    }

    #[test]
    fn a_dismissed_reminder_without_a_link_snoozes_only_around_its_start() {
        let all_day_workshop = meeting("workshop", 100, 240);
        assert_eq!(
            calendar_snooze(&all_day_workshop),
            (Vec::new(), 100 * MINUTE + crate::calendar::LATE_GRACE_MS)
        );
        let short = meeting("standup", 100, 3);
        assert_eq!(calendar_snooze(&short), (Vec::new(), 103 * MINUTE));

        let mut zoom = meeting("zoom", 100, 240);
        zoom.link = Some(crate::calendar::CallLink {
            provider: crate::calendar::CallProvider::Zoom,
            url: "https://zoom.us/j/1".into(),
        });
        let (keys, until_ms) = calendar_snooze(&zoom);
        assert!(keys.iter().any(|key| key == "us.zoom.xos"), "{keys:?}");
        assert_eq!(until_ms, zoom.end_ms);
    }

    /// A meeting in progress around the wall clock `start_for` reads.
    fn happening_now(id: &str) -> CalendarMeeting {
        let now = crate::calendar::wall_clock_ms();
        CalendarMeeting {
            id: id.into(),
            title: id.into(),
            start_ms: now - 5 * MINUTE,
            end_ms: now + 25 * MINUTE,
            attendees: vec!["Ana Ruiz".into()],
            link: None,
        }
    }

    fn zoom_candidate() -> MeetingCandidate {
        MeetingCandidate {
            key: "us.zoom.xos".into(),
            title: MeetingSource::Zoom.label().into(),
            source: MeetingSource::Zoom,
            application: Some("us.zoom.xos".into()),
            named: false,
            site: None,
            application_name: None,
            call: None,
            web_app: None,
        }
    }

    #[test]
    fn a_manual_recording_takes_the_one_active_meetings_title_and_attendees() {
        let reminders = Reminders {
            meetings: vec![happening_now("design sync")],
            ..Reminders::default()
        };
        // Reminders need not be on: the meetings were read for matching.
        let start = reminders.start_for(&MeetingCandidate::manual());
        assert_eq!(start.title, "design sync");
        assert_eq!(start.meeting.title.as_deref(), Some("design sync"));
        assert_eq!(start.meeting.title_source, meeting::TitleSource::Calendar);
        assert_eq!(
            start.meeting.calendar,
            Some(crate::meeting::MeetingCalendar {
                title: "design sync".into(),
                attendees: vec!["Ana Ruiz".into()],
            })
        );
    }

    #[test]
    fn a_detected_call_takes_the_title_of_the_meeting_its_service_names() {
        let mut zoom = happening_now("design sync");
        zoom.link = Some(crate::calendar::CallLink {
            provider: CallProvider::Zoom,
            url: "https://zoom.us/j/1".into(),
        });
        let mut meet = happening_now("standup");
        meet.link = Some(crate::calendar::CallLink {
            provider: CallProvider::GoogleMeet,
            url: "https://meet.google.com/abc-defg-hij".into(),
        });
        let reminders = Reminders {
            meetings: vec![zoom, meet],
            ..Reminders::default()
        };
        let start = reminders.start_for(&zoom_candidate());
        assert_eq!(start.title, "design sync");
        assert_eq!(start.meeting.calendar.unwrap().title, "design sync");
    }

    #[test]
    fn a_call_never_takes_a_meeting_linked_to_another_service() {
        let mut meet = happening_now("standup");
        meet.link = Some(crate::calendar::CallLink {
            provider: CallProvider::GoogleMeet,
            url: "https://meet.google.com/abc-defg-hij".into(),
        });
        let reminders = Reminders {
            meetings: vec![meet],
            ..Reminders::default()
        };
        let start = reminders.start_for(&zoom_candidate());
        assert_eq!(start.title, MeetingSource::Zoom.label());
        assert_eq!(start.meeting.title_source, meeting::TitleSource::Call);
        assert_eq!(start.meeting.calendar, None);
    }

    #[test]
    fn two_overlapping_meetings_leave_a_recording_unnamed_by_the_calendar() {
        let reminders = Reminders {
            meetings: vec![happening_now("design"), happening_now("standup")],
            ..Reminders::default()
        };
        let start = reminders.start_for(&MeetingCandidate::manual());
        assert_eq!(start.meeting.calendar, None);
        assert_eq!(start.meeting.title, None);
        assert_eq!(start.title, MeetingSource::Manual.label());
    }

    #[test]
    fn a_title_the_user_gave_is_kept_beside_the_calendar_context() {
        let reminders = Reminders {
            meetings: vec![happening_now("design sync")],
            ..Reminders::default()
        };
        let start = reminders.start_for(&MeetingCandidate::manual_titled(Some(
            "Sprint planning".into(),
        )));
        assert_eq!(start.title, "Sprint planning");
        assert_eq!(start.meeting.title.as_deref(), Some("Sprint planning"));
        assert_eq!(start.meeting.title_source, meeting::TitleSource::User);
        assert_eq!(start.meeting.calendar.unwrap().title, "design sync");
    }

    #[test]
    fn a_named_call_keeps_its_title_and_still_takes_the_attendees() {
        let reminders = Reminders {
            meetings: vec![happening_now("design sync")],
            ..Reminders::default()
        };
        let mut candidate = zoom_candidate();
        candidate.title = "Roadmap room".into();
        candidate.named = true;
        let start = reminders.start_for(&candidate);
        assert_eq!(start.title, "Roadmap room");
        assert_eq!(start.meeting.title_source, meeting::TitleSource::Call);
        assert_eq!(start.meeting.calendar.unwrap().title, "design sync");
    }

    /// A browser call labelled after the Teams web app that started its
    /// browser still takes the calendar meeting's title (#3872).
    #[test]
    fn a_web_app_labelled_browser_call_takes_the_calendar_title() {
        let mut teams = happening_now("design sync");
        teams.link = Some(crate::calendar::CallLink {
            provider: CallProvider::Teams,
            url: "https://teams.microsoft.com/l/meetup-join/1".into(),
        });
        let reminders = Reminders {
            meetings: vec![teams],
            ..Reminders::default()
        };
        let candidate = MeetingCandidate {
            key: "meeting-chrome".into(),
            title: MeetingSource::BrowserCall.label().into(),
            source: MeetingSource::BrowserCall,
            application: Some("com.google.Chrome".into()),
            named: false,
            site: None,
            application_name: Some("Google Chrome".into()),
            call: None,
            web_app: Some("Microsoft Teams".into()),
        };
        let start = reminders.start_for(&candidate);
        assert_eq!(start.title, "design sync");
        assert_eq!(start.meeting.title.as_deref(), Some("design sync"));
        assert_eq!(start.meeting.title_source, meeting::TitleSource::Calendar);
    }

    #[test]
    fn a_connected_calendar_is_read_for_matching_with_reminders_off() {
        // The read feeds titles whenever a calendar is connected, even with
        // reminders off; with none connected nothing reads at all.
        assert!(ReadSources::new(false, false, true).meetings);
        assert!(!ReadSources::new(false, false, false).meetings);
        assert!(ReadSources::new(true, false, false).meetings);
    }

    #[test]
    fn calendar_change_count_bursts_coalesce_behind_fifteen_second_cooldown() {
        let mut reminders = Reminders::default();
        assert!(reminders.should_read(1_000, 1));
        reminders.change_count = Some(1);
        reminders.read_at_ms = Some(1_000);

        // Rapid EventKit notifications inside the 15 s cooldown do not re-read,
        // and keeping `change_count = Some(1)` ensures the burst flushes once at 16_000 ms.
        for (ms, changes) in [(1_500, 2), (3_000, 5), (10_000, 9), (15_999, 12)] {
            assert!(!reminders.should_read(ms, changes), "read early at {ms}");
        }
        assert!(reminders.should_read(16_000, 12));
        reminders.change_count = Some(12);
        reminders.read_at_ms = Some(16_000);

        // Unchanged store waits for the 60 s periodic reread.
        assert!(!reminders.should_read(40_000, 12));
        assert!(reminders.should_read(76_000, 12));

        // Forced reads (`prepare_read` clearing `read_at_ms`) still fire immediately.
        reminders.read_at_ms = None;
        assert!(reminders.should_read(76_100, 12));
    }

    #[test]
    fn tab_probe_reuses_persistent_worker_thread_across_queries() {
        static THREADS: std::sync::Mutex<Vec<thread::ThreadId>> = std::sync::Mutex::new(Vec::new());
        fn record_thread(_: &str) -> Result<ContextSnapshot> {
            THREADS.lock().unwrap().push(thread::current().id());
            Ok(banshee_tab())
        }
        let mut probe = TabProbe::new(record_thread);
        let base = Instant::now();
        for step in 0..3_u64 {
            let at = base + Duration::from_secs(step * 2);
            probe.page("com.brave.Browser", at, true);
            let deadline = Instant::now() + Duration::from_secs(5);
            while probe.running.is_some() {
                assert!(Instant::now() < deadline);
                probe.page("com.brave.Browser", at, true);
                thread::sleep(Duration::from_millis(2));
            }
        }
        let ids = THREADS.lock().unwrap().clone();
        assert_eq!(ids.len(), 3);
        assert!(ids.iter().all(|id| *id == ids[0]));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn compiled_in_process_applescript_executes_and_caches_without_osascript() {
        let script = "with timeout of 1 second\nreturn \"https://meet.google.com/abc-defg-hij\" & linefeed & \"Meet - Standup\"\nend timeout";
        let first = browser_probe::run_test_applescript_cached("hex.test.script", script).unwrap();
        let second = browser_probe::run_test_applescript_cached("hex.test.script", script).unwrap();
        assert_eq!(first, second);
        assert!(first.starts_with("https://meet.google.com/abc-defg-hij\nMeet - Standup"));
    }
}
