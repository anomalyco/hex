//! Switchable live HUD audio worker: both channels start off (or on when the
//! Start spec selected them), each toggle opens/stops exactly one real source
//! and acks only after state is applied, disabled inputs stay closed, and
//! finish flushes contiguous padded WAVs plus the owner-only sidecar.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::audio::{AudioInput, AudioInputEvent, CaptureInstant, open_named_input};
use crate::capture_host::{AudioTimeline, CaptureAudio};
use crate::rune_ui::capture_capsule::hud::contract::{
    HudAckBody, HudError, HudInputChannel, HudMeterChannel,
};

use super::model::{
    ACK_TIMEOUT, COMMAND_QUEUE_CAPACITY, ERR_BUSY, ERR_MIC_FORMAT, ERR_MIC_LOST, ERR_MIC_OPEN,
    ERR_NO_MIC, ERR_SYSTEM_STOPPED, ERR_TIMEOUT, ERR_WORKER_STOPPED, FINISH_TIMEOUT, LOOP_POLL,
    LiveAudioConfig, LiveFlags, MIX_SINK_CAPACITY, MicSource, SOURCE_QUEUE_CAPACITY, join_within,
    meter_channel,
};
use super::notice::NoticeSender;
use super::session::LiveSession;
use super::system::{SystemCapture, SystemEvent};

/// Live audio worker handle. Methods with `shared` run on the caller thread
/// and hand dictation sink open/close to the existing `AudioTimeline`;
/// `stop`/`discard`/`finish` release every input and join the worker.
pub(crate) struct LiveAudio {
    commands: Option<SyncSender<WorkerCommand>>,
    thread: Option<JoinHandle<()>>,
    mic_source: MicSource,
    flags: Arc<LiveFlags>,
}

impl LiveAudio {
    /// Starts a take. The first real enabled window for each channel begins
    /// at `anchor` when the spec turned it on, otherwise on its first toggle.
    /// No disabled input is opened; failing an initially-on input stops any
    /// already-opened input and returns its `HudError` (fail closed).
    pub(crate) fn start(
        config: LiveAudioConfig,
        shared: &dyn AudioTimeline,
    ) -> Result<Self, HudError> {
        let LiveAudioConfig {
            session_id,
            generation,
            bundle,
            anchor,
            microphone,
            microphone_on,
            system_audio_on,
            notices,
        } = config;
        let mic_source =
            MicSource::resolve_live(&microphone, shared.device_name().as_deref(), microphone_on);
        if microphone_on && matches!(mic_source, MicSource::None) {
            return Err(ERR_NO_MIC.clone());
        }
        let flags = Arc::new(LiveFlags::default());
        let (commands, command_rx) = mpsc::sync_channel::<WorkerCommand>(COMMAND_QUEUE_CAPACITY);
        let session = LiveSession::new(
            session_id,
            generation,
            bundle,
            anchor,
            mic_source.clone(),
            Arc::clone(&flags),
            NoticeSender::new(notices),
        );
        let thread = thread::Builder::new()
            .name("hex-hud-audio-live".into())
            .spawn(move || run_worker(LiveWorker::new(session), command_rx))
            .map_err(|_| {
                tracing::warn!(
                    code = "hud_audio_worker_spawn_failed",
                    "could not start live audio worker"
                );
                ERR_WORKER_STOPPED.clone()
            })?;
        let mut audio = Self {
            commands: Some(commands),
            thread: Some(thread),
            mic_source,
            flags,
        };
        let mut initial_error = None;
        if microphone_on
            && let Err(error) =
                audio.set_input_at(HudInputChannel::Microphone, true, anchor, shared)
        {
            initial_error = Some(error);
        }
        if initial_error.is_none()
            && system_audio_on
            && let Err(error) =
                audio.set_input_at(HudInputChannel::SystemAudio, true, anchor, shared)
        {
            initial_error = Some(error);
        }
        if let Some(error) = initial_error {
            let _ = audio.begin_stop(anchor, shared).discard();
            return Err(error);
        }
        Ok(audio)
    }

    /// Enables or disables one live audio input synchronously; returns the
    /// terminal input state for the controller's `HudAck` or a stable error
    /// after reverting state. Repeated same-state toggles are idempotent and
    /// never open a second source.
    pub(crate) fn set_input(
        &mut self,
        channel: HudInputChannel,
        on: bool,
        shared: &dyn AudioTimeline,
    ) -> Result<HudAckBody, HudError> {
        self.set_input_at(channel, on, CaptureInstant::now(), shared)
    }

    fn set_input_at(
        &mut self,
        channel: HudInputChannel,
        on: bool,
        at: CaptureInstant,
        shared: &dyn AudioTimeline,
    ) -> Result<HudAckBody, HudError> {
        let meter = meter_channel(channel)?;
        if self.flags.get(meter) == on {
            if meter == HudMeterChannel::Microphone && !on && self.mic_source.is_dictation() {
                // No receiver is live; closing here is a no-op unless a
                // dictation sink lingered from an asynchronous failure.
                let _ = shared.close_sink(CaptureInstant::now());
            }
            return Ok(ack(meter, on));
        }
        let dictation_mic = meter == HudMeterChannel::Microphone && self.mic_source.is_dictation();
        let mut shared_rx: Option<Receiver<CaptureAudio>> = None;
        if dictation_mic {
            if on {
                let (tx, rx) = mpsc::sync_channel::<CaptureAudio>(MIX_SINK_CAPACITY);
                shared.open_sink(tx, at).map_err(|_| {
                    tracing::warn!(
                        code = "hud_audio_mic_open_failed",
                        "could not share the dictation microphone"
                    );
                    ERR_MIC_OPEN.clone()
                })?;
                shared_rx = Some(rx);
            } else {
                // Bound worker writes to `at` before closing dictation's sink,
                // so frames drained during close stay on the enabled side.
                if let Err(error) = self.begin_close(meter, at) {
                    let _ = shared.close_sink(at);
                    return Err(error);
                }
                let _ = shared.close_sink(at);
            }
        }
        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<HudAckBody, HudError>>(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let command = WorkerCommand::SetInput {
            channel: meter,
            on,
            at,
            shared: shared_rx,
            reply: reply_tx,
            cancelled: Arc::clone(&cancelled),
        };
        if let Err(error) = self.send_command(command) {
            if on && dictation_mic {
                let _ = shared.close_sink(CaptureInstant::now());
            }
            return Err(error);
        }
        match wait_reply(reply_rx, ACK_TIMEOUT) {
            Ok(Ok(body)) => Ok(body),
            Ok(Err(error)) => {
                if on && dictation_mic {
                    let _ = shared.close_sink(CaptureInstant::now());
                }
                Err(error)
            }
            Err(error) => {
                cancelled.store(true, Ordering::Release);
                if on && dictation_mic {
                    let _ = shared.close_sink(CaptureInstant::now());
                }
                if on {
                    let (revert_tx, _revert_rx) = mpsc::sync_channel(1);
                    let _ = self.send_command(WorkerCommand::SetInput {
                        channel: meter,
                        on: false,
                        at: CaptureInstant::now(),
                        shared: None,
                        reply: revert_tx,
                        cancelled: Arc::new(AtomicBool::new(false)),
                    });
                }
                Err(error)
            }
        }
    }

    fn begin_close(&self, channel: HudMeterChannel, at: CaptureInstant) -> Result<(), HudError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<(), HudError>>(1);
        self.send_command(WorkerCommand::BeginClose {
            channel,
            at,
            reply: reply_tx,
        })?;
        wait_reply(reply_rx, ACK_TIMEOUT)?
    }

    /// Releases the shared dictation sink at the exact stop instant on the
    /// caller's thread, then hands the worker to [`LiveAudioStop`] so drain,
    /// finalization, and join run off the recognition listener.
    pub(crate) fn begin_stop(
        mut self,
        stop_at: CaptureInstant,
        shared: &dyn AudioTimeline,
    ) -> LiveAudioStop {
        let commands = self.commands.take();
        let thread = self.thread.take();
        self.flags.stop_at(stop_at);
        if self.mic_source.is_dictation()
            && let Err(error) = shared.close_sink(stop_at)
        {
            tracing::warn!(
                %error,
                "could not close the shared dictation sink for the recording HUD"
            );
        }
        LiveAudioStop {
            commands,
            thread,
            stop_at,
        }
    }

    /// Stops every input, removes this take's HUD audio files, and joins.
    #[allow(
        dead_code,
        reason = "keeps the one-call discard API alongside split begin_stop"
    )]
    pub(crate) fn discard(self, shared: &dyn AudioTimeline) -> Result<(), HudError> {
        self.begin_stop(CaptureInstant::now(), shared).discard()
    }

    fn send_command(&self, command: WorkerCommand) -> Result<(), HudError> {
        send_command(self.commands.as_ref(), command)
    }
}

/// Background half of a stopped live audio worker. The listener has already
/// released the shared dictation sink at `stop_at`; `finish`/`discard` drain
/// and join off the listener.
pub(crate) struct LiveAudioStop {
    commands: Option<SyncSender<WorkerCommand>>,
    thread: Option<JoinHandle<()>>,
    stop_at: CaptureInstant,
}

impl LiveAudioStop {
    pub(crate) fn finish(mut self) -> Result<(), HudError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<(), HudError>>(1);
        let outcome = match send_command(
            self.commands.as_ref(),
            WorkerCommand::Finish {
                at: self.stop_at,
                reply: reply_tx,
            },
        ) {
            Ok(()) => match wait_reply(reply_rx, FINISH_TIMEOUT) {
                Ok(result) => result,
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        self.commands = None;
        join_worker(&mut self.thread);
        outcome
    }

    pub(crate) fn discard(mut self) -> Result<(), HudError> {
        let (reply_tx, reply_rx) = mpsc::sync_channel::<()>(1);
        let result = match send_command(
            self.commands.as_ref(),
            WorkerCommand::Discard { reply: reply_tx },
        ) {
            Ok(()) => match reply_rx.recv_timeout(ACK_TIMEOUT) {
                Ok(()) => Ok(()),
                Err(RecvTimeoutError::Timeout) => Err(ERR_TIMEOUT.clone()),
                Err(RecvTimeoutError::Disconnected) => Err(ERR_WORKER_STOPPED.clone()),
            },
            Err(error) => Err(error),
        };
        self.commands = None;
        join_worker(&mut self.thread);
        result
    }
}

impl Drop for LiveAudio {
    fn drop(&mut self) {
        detach_discard(&mut self.commands, &mut self.thread);
    }
}

impl Drop for LiveAudioStop {
    fn drop(&mut self) {
        detach_discard(&mut self.commands, &mut self.thread);
    }
}

/// Drops never block a listener or finisher thread: ask the worker to
/// discard asynchronously and let its join handle detach.
fn detach_discard(
    commands: &mut Option<SyncSender<WorkerCommand>>,
    thread: &mut Option<JoinHandle<()>>,
) {
    if let Some(commands) = commands.take() {
        let (reply, _rx) = mpsc::sync_channel::<()>(1);
        let _ = commands.try_send(WorkerCommand::Discard { reply });
    }
    thread.take();
}

fn send_command(
    commands: Option<&SyncSender<WorkerCommand>>,
    command: WorkerCommand,
) -> Result<(), HudError> {
    let Some(commands) = commands else {
        return Err(ERR_WORKER_STOPPED.clone());
    };
    match commands.try_send(command) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(ERR_BUSY.clone()),
        Err(TrySendError::Disconnected(_)) => Err(ERR_WORKER_STOPPED.clone()),
    }
}

fn join_worker(thread: &mut Option<JoinHandle<()>>) {
    if let Some(thread) = thread.take() {
        let _ = join_within(thread, Duration::from_secs(2));
    }
}

fn ack(channel: HudMeterChannel, on: bool) -> HudAckBody {
    HudAckBody::Input {
        channel: HudInputChannel::from(channel),
        on,
        fallback: None,
    }
}

fn wait_reply<T>(rx: Receiver<T>, timeout: Duration) -> Result<T, HudError> {
    match rx.recv_timeout(timeout) {
        Ok(value) => Ok(value),
        Err(RecvTimeoutError::Timeout) => Err(ERR_TIMEOUT.clone()),
        Err(RecvTimeoutError::Disconnected) => Err(ERR_WORKER_STOPPED.clone()),
    }
}

enum WorkerCommand {
    BeginClose {
        channel: HudMeterChannel,
        at: CaptureInstant,
        reply: SyncSender<Result<(), HudError>>,
    },
    SetInput {
        channel: HudMeterChannel,
        on: bool,
        at: CaptureInstant,
        shared: Option<Receiver<CaptureAudio>>,
        reply: SyncSender<Result<HudAckBody, HudError>>,
        cancelled: Arc<AtomicBool>,
    },
    Finish {
        at: CaptureInstant,
        reply: SyncSender<Result<(), HudError>>,
    },
    Discard {
        reply: SyncSender<()>,
    },
}

enum MicFeed {
    Own(Box<AudioInput>),
    Shared(Receiver<CaptureAudio>),
}

struct SystemFeed {
    capture: SystemCapture,
    events: Receiver<SystemEvent>,
}

struct LiveWorker {
    session: LiveSession,
    mic_feed: Option<MicFeed>,
    system_feed: Option<SystemFeed>,
}

impl LiveWorker {
    fn new(session: LiveSession) -> Self {
        Self {
            session,
            mic_feed: None,
            system_feed: None,
        }
    }

    fn handle_command(&mut self, command: WorkerCommand) -> bool {
        match command {
            WorkerCommand::BeginClose { channel, at, reply } => {
                if channel == HudMeterChannel::Microphone && self.session.mic_enabled() {
                    self.session.begin_microphone_close(at);
                } else if channel == HudMeterChannel::SystemAudio && self.session.system_enabled() {
                    self.session.begin_system_close(at);
                }
                let _ = reply.send(Ok(()));
                false
            }
            WorkerCommand::SetInput {
                channel,
                on,
                at,
                shared,
                reply,
                cancelled,
            } => {
                if cancelled.load(Ordering::Acquire) {
                    drop(shared);
                    drop(reply);
                    return false;
                }
                let was_enabled = self.session.enabled(channel);
                let result = self.set_input(channel, on, at, shared);
                if cancelled.load(Ordering::Acquire) {
                    self.revert_cancelled_enable(channel, on, at, was_enabled, &cancelled);
                    drop(reply);
                    return false;
                }
                let _ = reply.send(result);
                self.revert_cancelled_enable(channel, on, at, was_enabled, &cancelled);
                false
            }
            WorkerCommand::Finish { at, reply } => {
                let result = self.finish(at);
                let _ = reply.send(result);
                true
            }
            WorkerCommand::Discard { reply } => {
                self.stop_all_discard();
                let _ = reply.send(());
                true
            }
        }
    }

    fn set_input(
        &mut self,
        channel: HudMeterChannel,
        on: bool,
        at: CaptureInstant,
        shared: Option<Receiver<CaptureAudio>>,
    ) -> Result<HudAckBody, HudError> {
        if self.session.enabled(channel) == on {
            return Ok(ack(channel, on));
        }
        if on {
            self.enable(channel, at, shared)
        } else {
            Ok(self.disable(channel, at))
        }
    }

    /// If the caller timed out after requesting an enable, revert that
    /// channel instead of leaving it capturing without a controller ack.
    fn revert_cancelled_enable(
        &mut self,
        channel: HudMeterChannel,
        on: bool,
        at: CaptureInstant,
        was_enabled: bool,
        cancelled: &AtomicBool,
    ) {
        if !was_enabled && on && cancelled.load(Ordering::Acquire) && self.session.enabled(channel)
        {
            let _ = self.disable(channel, at);
        }
    }

    fn enable(
        &mut self,
        channel: HudMeterChannel,
        at: CaptureInstant,
        shared: Option<Receiver<CaptureAudio>>,
    ) -> Result<HudAckBody, HudError> {
        match channel {
            HudMeterChannel::Microphone => match self.session.mic_source().clone() {
                MicSource::None => Err(ERR_NO_MIC.clone()),
                MicSource::Dictation => {
                    let Some(receiver) = shared else {
                        tracing::warn!(
                            code = "hud_audio_mic_missing_sink",
                            "dictation audio sink was not opened"
                        );
                        return Err(ERR_MIC_OPEN.clone());
                    };
                    self.session.begin_microphone(at)?;
                    self.mic_feed = Some(MicFeed::Shared(receiver));
                    Ok(ack(channel, true))
                }
                MicSource::Device(name) => {
                    let input = open_named_input(&name).map_err(|_| {
                        tracing::warn!(
                            code = "hud_audio_mic_open_failed",
                            "could not open live microphone"
                        );
                        ERR_MIC_OPEN.clone()
                    })?;
                    if let Some(locked) = self.session.mic_locked_rate()
                        && locked != input.sample_rate
                    {
                        drop(input);
                        tracing::warn!(
                            code = "hud_audio_mic_rate_changed",
                            "microphone sample rate changed"
                        );
                        return Err(ERR_MIC_FORMAT.clone());
                    }
                    if let Err(error) = self.session.begin_microphone(at) {
                        drop(input);
                        return Err(error);
                    }
                    self.mic_feed = Some(MicFeed::Own(Box::new(input)));
                    Ok(ack(channel, true))
                }
            },
            HudMeterChannel::SystemAudio => {
                let (tx, rx) = mpsc::sync_channel::<SystemEvent>(SOURCE_QUEUE_CAPACITY);
                let capture = SystemCapture::start(tx)?;
                if let Err(error) = self.session.begin_system(at) {
                    drop(rx);
                    capture.stop();
                    return Err(error);
                }
                self.system_feed = Some(SystemFeed {
                    capture,
                    events: rx,
                });
                Ok(ack(channel, true))
            }
        }
    }

    fn disable(&mut self, channel: HudMeterChannel, at: CaptureInstant) -> HudAckBody {
        match channel {
            HudMeterChannel::Microphone => {
                self.session.begin_microphone_close(at);
                if let Some(feed) = self.mic_feed.take() {
                    self.drain_mic_feed(feed);
                }
                let _ = self.session.end_microphone(at);
            }
            HudMeterChannel::SystemAudio => {
                self.session.begin_system_close(at);
                if let Some(feed) = self.system_feed.take() {
                    self.stop_system_feed(feed);
                }
                let _ = self.session.end_system(at);
            }
        }
        ack(channel, false)
    }

    /// Drains already-delivered real chunks through the session's closing
    /// bound and stops the source synchronously (dropping AudioInput stops
    /// its Core Audio stream before the disable/finish ack).
    fn drain_mic_feed(&mut self, feed: MicFeed) {
        match feed {
            MicFeed::Own(input) => {
                let mut failure = None;
                for _ in 0..SOURCE_QUEUE_CAPACITY {
                    match input.recv_timeout(Duration::ZERO) {
                        AudioInputEvent::Chunk {
                            samples,
                            captured_through,
                        } => {
                            if let Err(error) = self.session.push_microphone(
                                &samples,
                                input.sample_rate,
                                captured_through,
                            ) {
                                failure = Some(error);
                                break;
                            }
                        }
                        AudioInputEvent::Timeout => break,
                        AudioInputEvent::StreamFailed(_) | AudioInputEvent::StreamReconfigured => {
                            break;
                        }
                    }
                }
                drop(input);
                if let Some(error) = failure {
                    let _ = self.session.fail_microphone(CaptureInstant::now(), error);
                }
            }
            MicFeed::Shared(receiver) => {
                let mut failure = None;
                for _ in 0..SOURCE_QUEUE_CAPACITY {
                    match receiver.try_recv() {
                        Ok(CaptureAudio::Samples {
                            samples,
                            sample_rate,
                            captured_through,
                        }) => {
                            if let Err(error) = self.session.push_microphone(
                                &samples,
                                sample_rate,
                                captured_through,
                            ) {
                                failure = Some(error);
                                break;
                            }
                        }
                        Ok(CaptureAudio::Gap { .. }) => {}
                        Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                    }
                }
                drop(receiver);
                if let Some(error) = failure {
                    let _ = self.session.fail_microphone(CaptureInstant::now(), error);
                }
            }
        }
    }

    fn stop_system_feed(&mut self, feed: SystemFeed) {
        let SystemFeed { capture, events } = feed;
        capture.stop();
        for _ in 0..SOURCE_QUEUE_CAPACITY {
            match events.try_recv() {
                Ok(SystemEvent::Chunk {
                    samples,
                    sample_rate,
                    captured_through,
                }) => {
                    if let Err(error) =
                        self.session
                            .push_system(&samples, sample_rate, captured_through)
                    {
                        self.session.fail_system(CaptureInstant::now(), error);
                        break;
                    }
                }
                Ok(SystemEvent::Failed(_)) => {}
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn finish(&mut self, at: CaptureInstant) -> Result<(), HudError> {
        if self.session.mic_enabled() {
            self.session.begin_microphone_close(at);
            if let Some(feed) = self.mic_feed.take() {
                self.drain_mic_feed(feed);
            }
            let _ = self.session.end_microphone(at);
        }
        if self.session.system_enabled() {
            self.session.begin_system_close(at);
            if let Some(feed) = self.system_feed.take() {
                self.stop_system_feed(feed);
            }
            let _ = self.session.end_system(at);
        }
        self.session.flush_notices();
        self.session.finish(at)
    }

    /// Once the listener records the exact stop instant in the shared flags,
    /// stop and release every live source promptly on this worker thread while
    /// the final WAV manifest/join waits for capture-finish (or discard).
    fn stop_sources_on_stop(&mut self, at: CaptureInstant) {
        if self.session.mic_enabled() && self.session.mic_closing() {
            match self.mic_feed.take() {
                Some(MicFeed::Own(input)) => {
                    self.drain_mic_feed(MicFeed::Own(input));
                    let _ = self.session.end_microphone(at);
                }
                Some(MicFeed::Shared(receiver)) => {
                    let mut failure = None;
                    let mut disconnected = false;
                    for _ in 0..SOURCE_QUEUE_CAPACITY {
                        match receiver.try_recv() {
                            Ok(CaptureAudio::Samples {
                                samples,
                                sample_rate,
                                captured_through,
                            }) => {
                                if let Err(error) = self.session.push_microphone(
                                    &samples,
                                    sample_rate,
                                    captured_through,
                                ) {
                                    failure = Some(error);
                                    break;
                                }
                            }
                            Ok(CaptureAudio::Gap { .. }) => {}
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                disconnected = true;
                                break;
                            }
                        }
                    }
                    if let Some(error) = failure {
                        self.session.fail_microphone(CaptureInstant::now(), error);
                    } else if disconnected {
                        let _ = self.session.end_microphone(at);
                    } else {
                        self.mic_feed = Some(MicFeed::Shared(receiver));
                    }
                }
                None => {
                    let _ = self.session.end_microphone(at);
                }
            }
        }
        if self.session.system_enabled() && self.session.system_closing() {
            if let Some(feed) = self.system_feed.take() {
                self.stop_system_feed(feed);
            }
            let _ = self.session.end_system(at);
        }
    }

    fn stop_all_discard(&mut self) {
        self.mic_feed = None;
        if let Some(feed) = self.system_feed.take() {
            let SystemFeed { capture, events } = feed;
            drop(events);
            capture.stop();
        }
        self.session.discard();
        self.session.flush_notices();
    }

    fn shutdown_uncommanded(&mut self) {
        self.stop_all_discard();
    }

    fn drain_sources(&mut self) {
        if let Some(feed) = self.mic_feed.take() {
            match feed {
                MicFeed::Own(input) => {
                    let mut failure = None;
                    for _ in 0..SOURCE_QUEUE_CAPACITY {
                        match input.recv_timeout(Duration::ZERO) {
                            AudioInputEvent::Chunk {
                                samples,
                                captured_through,
                            } => {
                                if let Err(error) = self.session.push_microphone(
                                    &samples,
                                    input.sample_rate,
                                    captured_through,
                                ) {
                                    failure = Some(error);
                                    break;
                                }
                            }
                            AudioInputEvent::Timeout => break,
                            AudioInputEvent::StreamFailed(_)
                            | AudioInputEvent::StreamReconfigured => {
                                failure = Some(ERR_MIC_LOST.clone());
                                break;
                            }
                        }
                    }
                    if let Some(error) = failure {
                        drop(input);
                        self.session.fail_microphone(CaptureInstant::now(), error);
                    } else {
                        self.mic_feed = Some(MicFeed::Own(input));
                    }
                }
                MicFeed::Shared(receiver) => {
                    let mut failure = None;
                    let mut disconnected = false;
                    for _ in 0..SOURCE_QUEUE_CAPACITY {
                        match receiver.try_recv() {
                            Ok(CaptureAudio::Samples {
                                samples,
                                sample_rate,
                                captured_through,
                            }) => {
                                if let Err(error) = self.session.push_microphone(
                                    &samples,
                                    sample_rate,
                                    captured_through,
                                ) {
                                    failure = Some(error);
                                    break;
                                }
                            }
                            Ok(CaptureAudio::Gap { .. }) => {}
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                disconnected = true;
                                break;
                            }
                        }
                    }
                    let _ = self.session.sync_stop();
                    let closing = self.session.mic_closing();
                    if let Some(error) = failure {
                        self.session.fail_microphone(CaptureInstant::now(), error);
                    } else if disconnected {
                        if self.session.mic_enabled() && !closing {
                            self.session
                                .fail_microphone(CaptureInstant::now(), ERR_MIC_LOST.clone());
                        }
                    } else {
                        self.mic_feed = Some(MicFeed::Shared(receiver));
                    }
                }
            }
        }

        if let Some(feed) = self.system_feed.take() {
            let SystemFeed { capture, events } = feed;
            let mut failure = None;
            let mut disconnected = false;
            for _ in 0..SOURCE_QUEUE_CAPACITY {
                match events.try_recv() {
                    Ok(SystemEvent::Chunk {
                        samples,
                        sample_rate,
                        captured_through,
                    }) => {
                        if let Err(error) =
                            self.session
                                .push_system(&samples, sample_rate, captured_through)
                        {
                            failure = Some(error);
                            break;
                        }
                    }
                    Ok(SystemEvent::Failed(error)) => {
                        failure = Some(error);
                        break;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
            if failure.is_none() && !disconnected && capture.failed() {
                failure = Some(ERR_SYSTEM_STOPPED.clone());
            }
            let closing = self.session.system_closing();
            if let Some(error) = failure {
                drop(events);
                capture.stop();
                self.session.fail_system(CaptureInstant::now(), error);
            } else if disconnected {
                drop(events);
                capture.stop();
                if self.session.system_enabled() && !closing {
                    self.session
                        .fail_system(CaptureInstant::now(), ERR_SYSTEM_STOPPED.clone());
                }
            } else {
                self.system_feed = Some(SystemFeed { capture, events });
            }
        }
    }
}

fn run_worker(mut worker: LiveWorker, commands: Receiver<WorkerCommand>) {
    loop {
        if let Some(at) = worker.session.sync_stop() {
            worker.stop_sources_on_stop(at);
        }
        worker.drain_sources();
        worker.session.emit_levels(CaptureInstant::now());
        worker.session.flush_notices();
        match commands.recv_timeout(LOOP_POLL) {
            Ok(command) => {
                if worker.handle_command(command) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                worker.shutdown_uncommanded();
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::capture_capsule::hud::contract::HudStatus;

    fn at() -> CaptureInstant {
        CaptureInstant::from_nanos(1_000_000_000)
    }

    fn worker(dir: &std::path::Path, flags: &Arc<LiveFlags>) -> LiveWorker {
        let (notices, _rx) = mpsc::sync_channel::<HudStatus>(8);
        LiveWorker::new(LiveSession::new(
            1,
            1,
            dir.to_path_buf(),
            at(),
            MicSource::Dictation,
            Arc::clone(flags),
            NoticeSender::new(notices),
        ))
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hex-hud-worker-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cancelled_set_input_before_apply_is_skipped() {
        let dir = temp_dir("cancelled-before");
        let flags = Arc::new(LiveFlags::default());
        let mut worker = worker(&dir, &flags);
        let (_tx, rx) = mpsc::sync_channel::<CaptureAudio>(4);
        let (reply, reply_rx) = mpsc::sync_channel(1);
        assert!(!worker.handle_command(WorkerCommand::SetInput {
            channel: HudMeterChannel::Microphone,
            on: true,
            at: at(),
            shared: Some(rx),
            reply,
            cancelled: Arc::new(AtomicBool::new(true)),
        }));
        assert!(!worker.session.mic_enabled());
        assert!(!flags.get(HudMeterChannel::Microphone));
        assert!(matches!(
            reply_rx.try_recv(),
            Err(TryRecvError::Disconnected)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancelled_enable_is_reverted_instead_of_capturing() {
        let dir = temp_dir("cancelled-after");
        let flags = Arc::new(LiveFlags::default());
        let mut worker = worker(&dir, &flags);
        let (_tx, rx) = mpsc::sync_channel::<CaptureAudio>(4);
        worker
            .set_input(HudMeterChannel::Microphone, true, at(), Some(rx))
            .unwrap();
        assert!(worker.session.mic_enabled());
        assert!(flags.get(HudMeterChannel::Microphone));
        let cancelled = AtomicBool::new(true);
        worker.revert_cancelled_enable(HudMeterChannel::Microphone, true, at(), false, &cancelled);
        assert!(!worker.session.mic_enabled());
        assert!(!flags.get(HudMeterChannel::Microphone));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
