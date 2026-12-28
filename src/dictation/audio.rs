use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use crate::audio::linger::MicrophoneLinger;
use crate::audio::recording_environment::{CaptureMarker, RecordingEnvironmentController};
use crate::audio::{CaptureInstant, RecoveringAudioInput, RecoveringAudioInputEvent};
use crate::dictation::listener_wake::ListenerWake;
use crate::dictation::{
    CHUNK_GAP_TOLERANCE, ClipSource, DictationCapture, DictationClip, Finish, MAX_PADDED_GAP,
};
use crate::suppression::PendingInputEvents;
use crate::transcription::engine::{Partial, TranscriptionEngine};

mod bluetooth_policy;
mod client_partials;
mod first_audio;
mod recognition_queue;
mod tail;
use bluetooth_policy::BluetoothPolicy;
use client_partials::ClientPartials;
use first_audio::FirstAudio;
pub use recognition_queue::RecognitionAudio;
use recognition_queue::{RECOGNITION_QUEUE_CAPACITY, RingOnDrop};
pub use tail::FinishTail;

static POLICY_LISTENERS: Mutex<Vec<Sender<Command>>> = Mutex::new(Vec::new());

/// Wakes any live `DictationAudio` owner when a runtime Labs policy (such as
/// `KeepBluetoothMicWarm`, `VoiceIsolation`, or `KeepMicrophoneOpen`) changes.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) fn notify_policy_changed() {
    POLICY_LISTENERS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .retain(|commands| commands.send(Command::ReconcilePolicy).is_ok());
}

/// The capture's rate while no input is open: a placeholder, since opening
/// one starts a capture at the device's own rate.
const CLOSED_INPUT_SAMPLE_RATE: u32 = 16_000;

#[cfg(hex_capture)]
use crate::capture_host::{CaptureAudio, CaptureSink, CaptureSinkClosed};

pub enum DictationAudioEvent {
    OpenFailed {
        capture_generation: u64,
        error: String,
    },
    ReadyIntentional {
        capture_generation: u64,
    },
    Interrupted {
        was_recording: bool,
        capture_generation: u64,
        /// A capture's audio delivered before the loss.
        kept: Option<DictationClip>,
        /// The kept clip is a recording shortcut's: transcribe and copy it
        /// instead of dropping it. A programmatic clip belongs to its owner's
        /// `/finish`. Still true with `kept` empty once the shortcut's finish
        /// took the clip ([`DictationAudio::take_kept_hotkey_for`]).
        keep_hotkey: bool,
    },
    Reopened,
    CaptureDiscontinuity {
        was_recording: bool,
        capture_generation: u64,
        gap_ms: u64,
        /// A capture's audio delivered before the gap.
        kept: Option<DictationClip>,
        /// As in [`DictationAudioEvent::Interrupted`]: the kept clip is a
        /// recording shortcut's, transcribed and copied instead of dropped.
        keep_hotkey: bool,
    },
    /// Labs › Stop phrase: the capture's live text ended with the phrase
    /// (committed, or read twice in a row), so its listener finishes it as the
    /// shortcut's press would. The words are the ones that matched, and the
    /// generation keeps a request from outliving its capture.
    StopPhrase {
        capture_generation: u64,
        phrase: String,
    },
    MaxDuration {
        capture_generation: u64,
    },
}

/// A capture the microphone ended before its finish reached the owner.
pub enum LostCapture {
    /// The audio delivered before the loss.
    Kept(DictationClip),
    /// No usable audio.
    Empty,
}

pub struct DictationAudio {
    commands: Sender<Command>,
    recognition: Receiver<RecognitionAudio>,
    /// Rung by recognition audio and by the listener's other queues, so its
    /// wait in [`DictationAudio::recv_ready`] ends for whichever comes first.
    wake: ListenerWake,
    events: Receiver<DictationAudioEvent>,
    /// Events read early by [`DictationAudio::take_loss`], returned first.
    deferred: Mutex<VecDeque<DictationAudioEvent>>,
    state: Arc<State>,
    worker: Option<JoinHandle<()>>,
}

struct State {
    sample_rate: AtomicU64,
    captured_through: AtomicU64,
    device_name: Mutex<String>,
    recording: AtomicBool,
    recovering: AtomicBool,
    /// Whether the microphone stream is open, for the listener: while it is
    /// not, a press anchors its capture to wall-clock time.
    open: AtomicBool,
    /// Whether the resolved or open microphone uses Bluetooth.
    bluetooth: AtomicBool,
    recognition_generation: AtomicU64,
    outstanding_recognition_frames: Arc<AtomicU64>,
    capture_generation: AtomicU64,
}

#[derive(Clone, Copy)]
enum CaptureKind {
    Hotkey,
    Programmatic,
}

enum Command {
    Start {
        at: CaptureInstant,
        kind: CaptureKind,
        /// A `/dictations` client's channel for the text so far.
        partials: Option<SyncSender<Partial>>,
        reply: SyncSender<bool>,
    },
    BecomeIntentional {
        at: CaptureInstant,
        reply: SyncSender<bool>,
    },
    MarkIntentional {
        reply: SyncSender<bool>,
    },
    Finish {
        at: CaptureInstant,
        tail: Duration,
        reply: SyncSender<Finish>,
    },
    FinishImmediately {
        at: CaptureInstant,
        reply: SyncSender<Finish>,
    },
    Cancel {
        reply: SyncSender<()>,
    },
    #[cfg(hex_capture)]
    CancelSpoken {
        at: CaptureInstant,
        reply: SyncSender<Vec<f32>>,
    },
    SelectMicrophone {
        revision: u64,
        device: Option<String>,
    },
    PinMicrophone {
        device: Option<String>,
        reply: SyncSender<Option<bool>>,
    },
    SetReleaseWhileIdle(bool),
    /// The next hotkey capture uses remote dictation, so it must not open a local stream.
    SetHotkeyRemote(bool),
    /// The person demonstrably cannot dictate (the display asleep, the
    /// session locked, or the Mac asleep): a warm microphone released for
    /// that reason closes at once instead of waiting out Labs › Keep mic
    /// open after dictating's window.
    SetAway(bool),
    ReconcilePolicy,
    Shutdown,
    #[cfg(test)]
    InvalidateRecognition {
        reply: SyncSender<u64>,
    },
    #[cfg(hex_capture)]
    OpenCaptureSink {
        sink: SyncSender<CaptureAudio>,
        since: CaptureInstant,
        reply: SyncSender<()>,
    },
    #[cfg(hex_capture)]
    CloseCaptureSink {
        through: CaptureInstant,
        reply: SyncSender<Option<CaptureSinkClosed>>,
    },
}

struct Owner {
    input: RecoveringAudioInput,
    release_while_idle: bool,
    /// Whether the person is demonstrably away (the display asleep, the
    /// session locked, or the Mac asleep). Away releases the warm microphone
    /// without the lab's linger window.
    away: bool,
    /// Labs › Keep mic open after dictating: how long a finished or
    /// cancelled capture's microphone keeps open before it is released.
    linger: MicrophoneLinger,
    bluetooth_policy: BluetoothPolicy,
    /// What capture, if any, currently occupies the timeline. Every change
    /// goes through `enter`/`leave`/`promote_pending`, which is the single
    /// writer of `State::recording`.
    slot: CaptureSlot,
    /// The warm pre-roll timeline and (while `slot` is `Recording`) the
    /// active capture recording.
    capture: DictationCapture,
    recording_environment: RecordingEnvironmentController,
    commands: Receiver<Command>,
    recognition: SyncSender<RecognitionAudio>,
    /// Declared after `recognition`, so it rings once that sender is gone and
    /// a waiting listener sees the owner stop at once.
    recognition_wake: RingOnDrop,
    events: Sender<DictationAudioEvent>,
    state: Arc<State>,
    recognition_overflowed: bool,
    pending_input: PendingInputEvents,
    last_captured_through: Option<CaptureInstant>,
    engine: Option<Arc<TranscriptionEngine>>,
    hotkey_remote: bool,
    /// When the stream last opened or reopened, while it is open.
    stream_opened_at: Option<Instant>,
    /// The capture pressed while the microphone was released, before its
    /// stream delivers its first audio. Its start tone waits for that audio
    /// (`ReadyIntentional`): opening the tone's output while the microphone
    /// starts (a Bluetooth output can take hundreds of milliseconds) held
    /// back the microphone's first audio on macOS (#3127). A Bluetooth
    /// input waits for audio above its profile-switch silence (#3521).
    first_audio: FirstAudio,
    /// When the timeline last had a gap or the stream last failed.
    discontinuity_at: Option<Instant>,
    /// Labs › Stop phrase: this capture's detector, fresh for every capture
    /// (a finished one never counts toward the next).
    stop_phrase: crate::dictation::stop_phrase::Detector,
    /// The text so far for the `/dictations` client recording now, when it
    /// asked for it. Its capture streams so it has text to send; other
    /// programmatic captures never stream. Cleared when the capture ends.
    client_partials: Option<ClientPartials>,
    /// The `capture` experiment's sink. While set, the microphone stays open
    /// even with release-while-idle and switches only once it closes.
    #[cfg(hex_capture)]
    capture_sink: Option<CaptureSink>,
}

enum CaptureSlot {
    Idle,
    /// Press taken while the stream is closed: the capture starts when the
    /// stream opens.
    Pending(PendingCapture),
    /// A live recording is running inside `Owner::capture`.
    Recording {
        kind: CaptureKind,
    },
}

struct PendingCapture {
    at: CaptureInstant,
    kind: CaptureKind,
    intentional_at: Option<CaptureInstant>,
    /// Defers background work while the microphone opens; the recording
    /// takes over with its own.
    _capture: CaptureMarker,
}

impl PendingCapture {
    fn mark_intentional(&mut self, at: CaptureInstant) {
        let became_intentional = self.intentional_at.is_none()
            && at.duration_since(self.at) >= crate::dictation::MINIMUM_HOLD_DURATION;
        if became_intentional {
            self.intentional_at = Some(at);
        }
    }
}

/// What the audio owner shares with its listener's other queues.
pub struct ListenerQueues {
    /// Input events the listener has not yet handled.
    pub pending_input: PendingInputEvents,
    /// Rung by every queue the listener reads, recognition audio included.
    pub wake: ListenerWake,
}

impl DictationAudio {
    pub fn open(
        device_override: Option<&str>,
        selection_revision: u64,
        selected_device: Option<&str>,
        recording_environment: RecordingEnvironmentController,
        listener: ListenerQueues,
        release_while_idle: bool,
        engine: Option<Arc<TranscriptionEngine>>,
    ) -> Result<Self> {
        let ListenerQueues {
            pending_input,
            wake,
        } = listener;
        let (input, bluetooth_name) = bluetooth_policy::open_initial_input(
            device_override,
            selection_revision,
            selected_device,
            release_while_idle,
            crate::audio::bluetooth_idle_device,
        );
        let device_name = input
            .is_open()
            .then(|| input.device_name().to_owned())
            .or(bluetooth_name)
            .or_else(|| device_override.map(str::to_owned))
            .or_else(|| selected_device.map(str::to_owned))
            .unwrap_or_else(|| "System default".into());
        Self::with_input(
            input,
            device_name,
            recording_environment,
            pending_input,
            release_while_idle,
            engine,
            wake,
        )
    }

    fn with_input(
        input: RecoveringAudioInput,
        device_name: String,
        recording_environment: RecordingEnvironmentController,
        pending_input: PendingInputEvents,
        release_while_idle: bool,
        engine: Option<Arc<TranscriptionEngine>>,
        wake: ListenerWake,
    ) -> Result<Self> {
        let (owner, mut audio) = Owner::new(
            input,
            device_name,
            recording_environment,
            pending_input,
            release_while_idle,
            engine,
            wake,
        );
        POLICY_LISTENERS
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(audio.commands.clone());
        audio.worker = Some(
            thread::Builder::new()
                .name("dictation-audio".into())
                .spawn(move || owner.run())?,
        );
        Ok(audio)
    }

    pub fn sample_rate(&self) -> u32 {
        self.state.sample_rate.load(Ordering::Acquire) as u32
    }

    pub fn device_name(&self) -> String {
        self.state
            .device_name
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn is_recording(&self) -> bool {
        self.state.recording.load(Ordering::Acquire)
    }

    /// Advances with every accepted capture start.
    pub fn capture_generation(&self) -> u64 {
        self.state.capture_generation.load(Ordering::Acquire)
    }

    pub fn captured_through(&self) -> CaptureInstant {
        CaptureInstant::from_nanos(self.state.captured_through.load(Ordering::Acquire))
    }

    pub fn is_recovering(&self) -> bool {
        self.state.recovering.load(Ordering::Acquire)
    }

    /// Whether the microphone stream is open now. A press makes its capture
    /// start at wall-clock time until this is true again, because a closed
    /// input has no timeline to anchor to.
    pub fn is_open(&self) -> bool {
        self.state.open.load(Ordering::Acquire)
    }

    pub fn is_bluetooth(&self) -> bool {
        self.state.bluetooth.load(Ordering::Acquire)
    }

    pub fn request_selection(&self, revision: u64, device: Option<&str>) {
        let _ = self.commands.send(Command::SelectMicrophone {
            revision,
            device: device.map(str::to_owned),
        });
    }

    pub fn set_release_while_idle(&self, release: bool) {
        let _ = self.commands.send(Command::SetReleaseWhileIdle(release));
    }

    /// Tells the owner whether the person is away (the display asleep, the
    /// session locked, or the Mac asleep): away closes the released warm
    /// microphone at once rather than after the lab's linger window.
    pub fn set_away(&self, away: bool) {
        let _ = self.commands.send(Command::SetAway(away));
    }

    pub fn reconcile_policy(&self) {
        let _ = self.commands.send(Command::ReconcilePolicy);
    }

    pub fn set_hotkey_remote(&self, remote: bool) {
        let _ = self.commands.send(Command::SetHotkeyRemote(remote));
    }

    pub fn recognition_generation(&self) -> u64 {
        self.state.recognition_generation.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub fn invalidate_recognition(&self) -> Result<u64> {
        let generation = self.call(|reply| Command::InvalidateRecognition { reply })?;
        while self.recognition.try_recv().is_ok() {}
        Ok(generation)
    }

    pub fn start(&self, at: CaptureInstant) -> Result<bool> {
        self.start_capture(at, CaptureKind::Hotkey)
    }

    /// `hex dictation start --mic`: the next capture records from `device`
    /// as named, and the selection returns once it ends; `None` takes back
    /// a pin no capture started on. True when the microphone has to open
    /// for it, so the capture is pressed cold; `None` when a capture or an
    /// Annotate capture still uses the microphone.
    pub fn pin_microphone(&self, device: Option<String>) -> Result<Option<bool>> {
        self.call(|reply| Command::PinMicrophone { device, reply })
    }

    /// Starts a `/dictations` client's capture. With `partials`, the capture
    /// streams and sends the client its text so far until it ends.
    pub fn start_programmatic(
        &self,
        at: CaptureInstant,
        partials: Option<SyncSender<Partial>>,
    ) -> Result<()> {
        if self.call(|reply| Command::Start {
            at,
            kind: CaptureKind::Programmatic,
            partials,
            reply,
        })? {
            Ok(())
        } else {
            Err(eyre!("microphone-unavailable"))
        }
    }

    fn start_capture(&self, at: CaptureInstant, kind: CaptureKind) -> Result<bool> {
        self.call(|reply| Command::Start {
            at,
            kind,
            partials: None,
            reply,
        })
    }

    pub fn become_intentional(&self, at: CaptureInstant) -> Result<bool> {
        self.call(|reply| Command::BecomeIntentional { at, reply })
    }

    /// Counts the active capture as intentional now, without a hold: a
    /// `hex dictation start` has no shortcut press to judge. True when the
    /// open capture just became intentional; a capture still waiting for the
    /// microphone becomes intentional when it opens and reports
    /// `ReadyIntentional`.
    pub fn mark_intentional(&self) -> Result<bool> {
        self.call(|reply| Command::MarkIntentional { reply })
    }

    pub fn finish(&self, at: CaptureInstant) -> Result<Finish> {
        self.finish_with_tail(at, FinishTail::After(Duration::ZERO))
    }

    /// Finishes at the exact `at` boundary, first waiting a bounded time for
    /// audio through `at + tail` when the capture would be transcribed.
    pub fn finish_with_tail(&self, at: CaptureInstant, tail: FinishTail) -> Result<Finish> {
        match tail {
            FinishTail::After(tail) => self.call(|reply| Command::Finish { at, tail, reply }),
            FinishTail::Immediate => self.call(|reply| Command::FinishImmediately { at, reply }),
        }
    }

    pub fn cancel(&self) -> Result<()> {
        self.call(|reply| Command::Cancel { reply })
    }

    #[cfg(hex_capture)]
    pub fn cancel_spoken(&self, at: CaptureInstant) -> Result<Vec<f32>> {
        self.call(|reply| Command::CancelSpoken { at, reply })
    }

    #[cfg(hex_capture)]
    /// Copies the timeline's audio from `since` into `sink`, replacing any
    /// sink already open. The sink is bounded: audio it has no room for is
    /// dropped and reported as a gap, never waited on.
    pub fn open_capture_sink(
        &self,
        sink: SyncSender<CaptureAudio>,
        since: CaptureInstant,
    ) -> Result<()> {
        self.call(|reply| Command::OpenCaptureSink { sink, since, reply })
    }

    #[cfg(hex_capture)]
    /// Closes the sink once audio through `through` arrived (bounded wait),
    /// dropping its sender. `None` when no sink was open.
    pub fn close_capture_sink(&self, through: CaptureInstant) -> Result<Option<CaptureSinkClosed>> {
        self.call(|reply| Command::CloseCaptureSink { through, reply })
    }

    /// The loss of the current capture, when its event is still queued: a
    /// finish that found nothing to finish because the microphone failed
    /// first can still use the audio a programmatic capture kept. A kept
    /// clip is taken out of its event, which stays queued and still reports
    /// the failure.
    pub fn take_loss(&self) -> Option<LostCapture> {
        let generation = self.capture_generation();
        let mut deferred = self
            .deferred
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        deferred.extend(self.events.try_iter());
        deferred.iter_mut().find_map(|event| match event {
            DictationAudioEvent::OpenFailed {
                capture_generation, ..
            } if *capture_generation == generation => Some(LostCapture::Empty),
            DictationAudioEvent::Interrupted {
                was_recording,
                capture_generation,
                kept,
                ..
            }
            | DictationAudioEvent::CaptureDiscontinuity {
                was_recording,
                capture_generation,
                kept,
                ..
            } if *was_recording && *capture_generation == generation => {
                Some(kept.take().map_or(LostCapture::Empty, LostCapture::Kept))
            }
            _ => None,
        })
    }

    /// The audio a recording shortcut kept when the microphone failed, while
    /// its loss is still queued: a release or finishing press that found
    /// nothing to finish takes it here, with its own target and context,
    /// before any later start makes that notification stale. The event stays
    /// queued, still reporting the loss, with `keep_hotkey` and no clip.
    /// Near-silent audio stays in the event for a local capture, which reports
    /// the failure; for a remote-pinned shortcut (`remote_pinned`) it is kept
    /// so its model can transcribe the whole clip, as in
    /// [`DictationClip::is_near_silent_for`].
    pub fn take_kept_hotkey_for(&self, remote_pinned: bool) -> Option<DictationClip> {
        let generation = self.capture_generation();
        let mut deferred = self
            .deferred
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        deferred.extend(self.events.try_iter());
        deferred.iter_mut().find_map(|event| match event {
            DictationAudioEvent::Interrupted {
                was_recording: true,
                capture_generation,
                kept,
                keep_hotkey: true,
            }
            | DictationAudioEvent::CaptureDiscontinuity {
                was_recording: true,
                capture_generation,
                kept,
                keep_hotkey: true,
                ..
            } if *capture_generation == generation
                && kept
                    .as_ref()
                    .is_some_and(|clip| !clip.is_near_silent_for(remote_pinned)) =>
            {
                kept.take()
            }
            _ => None,
        })
    }

    pub fn try_recv_event(&self) -> Option<DictationAudioEvent> {
        loop {
            let deferred = self
                .deferred
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .pop_front();
            let event = deferred.or_else(|| self.events.try_recv().ok())?;
            let generation = match &event {
                DictationAudioEvent::OpenFailed {
                    capture_generation, ..
                }
                | DictationAudioEvent::ReadyIntentional { capture_generation }
                | DictationAudioEvent::Interrupted {
                    capture_generation, ..
                }
                | DictationAudioEvent::CaptureDiscontinuity {
                    capture_generation, ..
                }
                | DictationAudioEvent::StopPhrase {
                    capture_generation, ..
                }
                | DictationAudioEvent::MaxDuration { capture_generation } => {
                    Some(*capture_generation)
                }
                _ => None,
            };
            // Only accepted synchronous starts advance this generation. Finish/Cancel retain
            // terminal failures. The sole control caller also consumes events, so no newer
            // capture can start between this check and use.
            if let Some(generation) = generation
                && generation != self.capture_generation()
            {
                // A finish takes kept audio first, so only a cancelled or
                // near-silent capture still holds it here.
                if let DictationAudioEvent::Interrupted {
                    kept: Some(_),
                    keep_hotkey: true,
                    ..
                }
                | DictationAudioEvent::CaptureDiscontinuity {
                    kept: Some(_),
                    keep_hotkey: true,
                    ..
                } = &event
                {
                    tracing::info!(
                        capture_generation = generation,
                        "dropped kept audio of a shortcut capture that ended without a finish"
                    );
                }
                tracing::debug!(
                    capture_generation = generation,
                    "ignored stale capture notification"
                );
                continue;
            }
            return Some(event);
        }
    }

    fn call<T>(&self, command: impl FnOnce(SyncSender<T>) -> Command) -> Result<T> {
        let (reply, response) = mpsc::sync_channel(1);
        self.commands
            .send(command(reply))
            .map_err(|_| eyre!("dictation audio owner stopped"))?;
        response
            .recv()
            .map_err(|_| eyre!("dictation audio owner stopped before applying a control"))
    }
}

impl Drop for DictationAudio {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Owner {
    fn new(
        input: RecoveringAudioInput,
        device_name: String,
        recording_environment: RecordingEnvironmentController,
        pending_input: PendingInputEvents,
        release_while_idle: bool,
        engine: Option<Arc<TranscriptionEngine>>,
        wake: ListenerWake,
    ) -> (Self, DictationAudio) {
        let state = Arc::new(State {
            sample_rate: AtomicU64::new(if input.is_open() {
                u64::from(input.sample_rate())
            } else {
                0
            }),
            captured_through: AtomicU64::new(0),
            device_name: Mutex::new(device_name),
            recording: AtomicBool::new(false),
            recovering: AtomicBool::new(input.is_recovering()),
            open: AtomicBool::new(input.is_open()),
            bluetooth: AtomicBool::new(input.is_bluetooth()),
            recognition_generation: AtomicU64::new(0),
            outstanding_recognition_frames: Arc::new(AtomicU64::new(0)),
            capture_generation: AtomicU64::new(0),
        });
        let capture = new_capture(
            if input.is_open() {
                input.sample_rate()
            } else {
                CLOSED_INPUT_SAMPLE_RATE
            },
            &recording_environment,
        );
        let (command_sender, commands) = mpsc::channel();
        let (recognition_sender, recognition) = mpsc::sync_channel(RECOGNITION_QUEUE_CAPACITY);
        let (event_sender, events) = mpsc::channel();
        let stream_opened_at = input.is_open().then(Instant::now);
        let owner = Self {
            input,
            release_while_idle,
            away: false,
            linger: MicrophoneLinger::default(),
            bluetooth_policy: BluetoothPolicy::default(),
            slot: CaptureSlot::Idle,
            capture,
            recording_environment,
            commands,
            recognition: recognition_sender,
            recognition_wake: RingOnDrop(wake.clone()),
            events: event_sender,
            state: state.clone(),
            recognition_overflowed: false,
            pending_input,
            last_captured_through: None,
            engine,
            hotkey_remote: false,
            stream_opened_at,
            first_audio: FirstAudio::default(),
            discontinuity_at: None,
            stop_phrase: crate::dictation::stop_phrase::Detector::new(),
            client_partials: None,
            #[cfg(hex_capture)]
            capture_sink: None,
        };
        let audio = DictationAudio {
            commands: command_sender,
            recognition,
            wake,
            events,
            deferred: Mutex::default(),
            state,
            worker: None,
        };
        (owner, audio)
    }

    fn run(mut self) {
        loop {
            let next_command = match self.commands.try_recv() {
                Ok(command) => Some(command),
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) if !self.input.is_active() => {
                    let Ok(command) = self.commands.recv() else {
                        break;
                    };
                    Some(command)
                }
                Err(TryRecvError::Empty) => None,
            };
            if let Some(command) = next_command {
                if !self.handle(command) {
                    break;
                }
                self.reconcile_input();
                continue;
            }
            let capture_idle = self.input_idle();
            let event = self
                .input
                .recv_timeout(Duration::from_millis(10), capture_idle);
            self.handle_input(event);
            // The environment reports output suppression from its own
            // thread, so the head rises here, before the next chunk or the
            // finish finalizes the stream (#2338).
            self.capture.apply_suppression_report();
            self.reconcile_input();
        }
    }

    fn handle(&mut self, command: Command) -> bool {
        match command {
            Command::SetHotkeyRemote(remote) => self.hotkey_remote = remote,
            Command::Start {
                at,
                kind,
                partials,
                reply,
            } => {
                // Labs › Stop phrase: a new capture listens for the phrase
                // from its own words.
                self.stop_phrase = crate::dictation::stop_phrase::Detector::new();
                // Draining can discover a failure belonging to the previous capture or idle
                // period. Validate and advance the new capture only after that drain.
                if self.input.is_open() && !self.input.is_recovering() {
                    self.drain_through(at);
                }
                if self.input.is_recovering() {
                    // A stalled stream waits out a growing backoff; the press
                    // asks for the microphone now, though it still cannot
                    // capture until the stream opens.
                    self.input.retry_now();
                    let _ = reply.send(false);
                    return true;
                }
                self.state.capture_generation.fetch_add(1, Ordering::AcqRel);
                // Before the capture can stream: its demand decides whether
                // the stream publishes text.
                self.client_partials = partials.map(ClientPartials::new);
                if self.input.is_open() {
                    self.start_capture_at(kind, at);
                } else {
                    self.capture.cancel();
                    self.enter(CaptureSlot::Pending(PendingCapture {
                        at,
                        kind,
                        intentional_at: None,
                        _capture: CaptureMarker::new(),
                    }));
                    self.input.request_open();
                }
                let _ = reply.send(true);
            }
            Command::BecomeIntentional { at, reply } => {
                self.drain_through(at);
                let became_intentional = match &mut self.slot {
                    CaptureSlot::Pending(pending) => {
                        pending.mark_intentional(at);
                        false
                    }
                    CaptureSlot::Recording { .. } => {
                        let became = self.capture.become_intentional(at);
                        self.first_audio.became_intentional(became)
                    }
                    CaptureSlot::Idle => false,
                };
                let _ = reply.send(became_intentional);
            }
            Command::MarkIntentional { reply } => {
                let became_intentional = match &mut self.slot {
                    CaptureSlot::Pending(pending) => {
                        pending
                            .mark_intentional(pending.at + crate::dictation::MINIMUM_HOLD_DURATION);
                        false
                    }
                    CaptureSlot::Recording { .. } => {
                        let became = self.capture.mark_intentional();
                        self.first_audio.became_intentional(became)
                    }
                    CaptureSlot::Idle => false,
                };
                let _ = reply.send(became_intentional);
            }
            Command::Finish { at, tail, reply } => {
                self.finish_capture(at, FinishTail::After(tail), reply);
            }
            Command::FinishImmediately { at, reply } => {
                self.finish_capture(at, FinishTail::Immediate, reply);
            }
            #[cfg(hex_capture)]
            Command::CancelSpoken { at, reply } => {
                let bluetooth = self.teardowns_bluetooth();
                let environment = bluetooth
                    .then(|| self.capture.take_recording_environment())
                    .flatten();
                let samples = match self.slot {
                    CaptureSlot::Pending(_) => {
                        if !self.input.is_open() && !self.capture_sink_open() {
                            self.input.cancel_open();
                        }
                        self.capture.cancel();
                        Vec::new()
                    }
                    CaptureSlot::Recording { .. } => {
                        match self.capture.finish_with_tail(at, Duration::ZERO) {
                            Finish::Transcribe(clip) => clip.into_cancel_samples(),
                            Finish::Discard => Vec::new(),
                        }
                    }
                    CaptureSlot::Idle => Vec::new(),
                };
                self.leave();
                if bluetooth {
                    self.teardown_bluetooth_environment(environment, false);
                }
                let _ = reply.send(samples);
            }
            Command::Cancel { reply } => {
                if !self.input.is_open() && !self.capture_sink_open() {
                    self.input.cancel_open();
                }
                let bluetooth = self.teardowns_bluetooth();
                let environment = bluetooth
                    .then(|| self.capture.take_recording_environment())
                    .flatten();
                self.capture.cancel();
                self.leave();
                if bluetooth {
                    self.teardown_bluetooth_environment(environment, false);
                }
                let _ = reply.send(());
            }
            Command::SelectMicrophone { revision, device } => {
                let was_bluetooth = self.is_bluetooth();
                self.input.request_selection(revision, device.as_deref());
                self.after_selecting_microphone(was_bluetooth, device.as_deref());
            }
            Command::PinMicrophone { device, reply } => {
                let cold = match device {
                    Some(_) if !self.input_idle() => None,
                    Some(device) => {
                        let elsewhere = !self.input.is_open() || self.input.device_name() != device;
                        if elsewhere && self.input.is_active() {
                            self.close_input();
                        }
                        self.input.pin_capture_device(Some(device));
                        Some(elsewhere)
                    }
                    None => {
                        self.input.pin_capture_device(None);
                        Some(false)
                    }
                };
                let _ = reply.send(cold);
            }
            Command::SetReleaseWhileIdle(release) => {
                let turning_warm = self.release_while_idle && !release;
                self.release_while_idle = release;
                // A policy-driven reopen is a plain open, not a failed
                // stream's recovery: a press during it becomes a pending
                // capture and starts when the stream does (#1953). Bluetooth
                // stays closed until a press unless Keep Bluetooth microphone
                // warm is on.
                if turning_warm
                    && !self.closes_for_bluetooth()
                    && !self.away
                    && !self.capture_sink_open()
                {
                    self.input.request_open();
                }
            }
            Command::SetAway(away) => {
                self.away = away;
                // The lab's window never outlives the person's absence.
                self.linger.clear();
                self.bluetooth_policy.clear();
            }
            Command::ReconcilePolicy => {}
            #[cfg(test)]
            Command::InvalidateRecognition { reply } => {
                let _ = reply.send(self.next_recognition_generation());
            }
            #[cfg(hex_capture)]
            Command::OpenCaptureSink { sink, since, reply } => {
                self.capture_sink = Some(CaptureSink::new(sink, since));
                if !self.input.is_active() {
                    self.input.request_open();
                }
                let _ = reply.send(());
            }
            #[cfg(hex_capture)]
            Command::CloseCaptureSink { through, reply } => {
                if self.capture_sink.is_some() && self.input.is_open() {
                    self.drain_through(through);
                }
                let _ = reply.send(self.capture_sink.take().map(CaptureSink::close));
            }
            Command::Shutdown => return false,
        }
        true
    }

    fn drain_through(&mut self, boundary: CaptureInstant) {
        let deadline = Instant::now() + Duration::from_millis(100);
        while self.state.captured_through.load(Ordering::Acquire) < boundary.as_nanos() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let capture_idle = self.input_idle();
            if !self.input.is_open() {
                break;
            }
            let event = self
                .input
                .recv_timeout(remaining.min(Duration::from_millis(10)), capture_idle);
            self.handle_input(event);
        }
    }

    fn chunk_gap(&self, frames: usize, captured_through: CaptureInstant) -> Option<Duration> {
        let captured_from = captured_through.sub_frames(frames, self.sample_rate());
        self.last_captured_through
            .map(|previous| captured_from.duration_since(previous))
            .filter(|gap| *gap > CHUNK_GAP_TOLERANCE)
    }

    fn capture_idle(&self) -> bool {
        matches!(self.slot, CaptureSlot::Idle) && self.pending_input.oldest().is_none()
    }

    /// Moves the capture slot into an active phase (`Pending` or `Recording`)
    /// and publishes `State::recording = true`.
    fn enter(&mut self, slot: CaptureSlot) {
        debug_assert!(!matches!(slot, CaptureSlot::Idle));
        debug_assert_eq!(
            self.capture.is_recording(),
            matches!(slot, CaptureSlot::Recording { .. })
        );
        self.slot = slot;
        self.state.recording.store(true, Ordering::Release);
    }

    /// Leaves any active capture, returning the slot to `Idle` and publishing
    /// `State::recording = false`.
    fn leave(&mut self) {
        debug_assert!(!self.capture.is_recording());
        self.input.pin_capture_device(None);
        crate::audio::airpods_stereo::note_dictation_finished();
        self.first_audio = FirstAudio::default();
        // Ends the client's text: its capture is over.
        self.client_partials = None;
        self.slot = CaptureSlot::Idle;
        self.state.recording.store(false, Ordering::Release);
    }

    /// Leaves only a `Pending` capture (when its on-demand open fails). An
    /// `Idle` or live `Recording` slot stays untouched so an unrelated open
    /// failure never clears `State::recording` behind an active capture.
    fn leave_pending(&mut self) -> bool {
        if matches!(self.slot, CaptureSlot::Pending(_)) {
            self.leave();
            true
        } else {
            false
        }
    }

    /// Promotes a `Pending` capture to `Recording` on the newly opened stream
    /// without momentarily clearing `State::recording`.
    fn promote_pending(&mut self) -> Option<PendingCapture> {
        if !matches!(self.slot, CaptureSlot::Pending(_)) {
            return None;
        }
        let CaptureSlot::Pending(pending) = std::mem::replace(&mut self.slot, CaptureSlot::Idle)
        else {
            unreachable!()
        };
        self.start_capture_at(pending.kind, pending.at);
        Some(pending)
    }

    /// Whether the microphone may switch or close: no dictation capture and
    /// no capture sink depends on it.
    fn input_idle(&self) -> bool {
        self.capture_idle() && !self.capture_sink_open()
    }

    fn is_bluetooth(&self) -> bool {
        self.input.is_bluetooth()
    }

    fn releases_while_idle(&self) -> bool {
        self.release_while_idle || self.away || self.closes_for_bluetooth()
    }

    fn reconcile_input(&mut self) {
        self.reconcile_input_at(Instant::now());
    }

    /// Mirrors whether the stream is open for the listener, which decides
    /// press boundaries on its own thread.
    fn note_open(&mut self) {
        self.state
            .open
            .store(self.input.is_open(), Ordering::Release);
        self.state
            .bluetooth
            .store(self.is_bluetooth(), Ordering::Release);
    }

    fn capture_sink_open(&self) -> bool {
        #[cfg(hex_capture)]
        return self.capture_sink.is_some();
        #[cfg(not(hex_capture))]
        false
    }

    fn handle_input(&mut self, event: RecoveringAudioInputEvent) {
        match event {
            RecoveringAudioInputEvent::Chunk {
                samples,
                captured_through,
            } => {
                let mut padding = 0;
                let gap = self.chunk_gap(samples.len(), captured_through);
                if let Some(gap) = gap
                    && gap <= MAX_PADDED_GAP
                {
                    // A short hiccup (often a Bluetooth stream starting) is
                    // filled with silence on the timeline instead of failing
                    // the capture.
                    self.discontinuity_at = Some(Instant::now());
                    padding = (gap.as_secs_f64() * f64::from(self.sample_rate())).round() as usize;
                    tracing::warn!(
                        gap_ms = gap.as_millis() as u64,
                        recording = self.capture.is_recording(),
                        "microphone audio skipped briefly; filled the gap with silence"
                    );
                } else if let Some(gap) = gap {
                    self.discontinuity_at = Some(Instant::now());
                    let was_recording = matches!(self.slot, CaptureSlot::Recording { .. });
                    let capture_generation = self.state.capture_generation.load(Ordering::Acquire);
                    // A recording shortcut keeps the audio heard before the
                    // gap, as it does when the stream fails outright.
                    let kept = self.keep_lost_capture(self.last_captured_through, true);
                    let keep_hotkey = kept.is_some() && self.recording_hotkey();
                    self.capture = new_capture(self.sample_rate(), &self.recording_environment);
                    self.leave();
                    self.next_recognition_generation();
                    let _ = self.events.send(DictationAudioEvent::CaptureDiscontinuity {
                        was_recording,
                        capture_generation,
                        gap_ms: gap.as_millis() as u64,
                        kept,
                        keep_hotkey,
                    });
                }
                self.last_captured_through = Some(captured_through);
                self.state
                    .captured_through
                    .store(captured_through.as_nanos(), Ordering::Release);
                crate::audio::input_level::record(&samples);
                if padding > 0 {
                    if let Some(recording) = &mut self.capture.recording {
                        recording.max_chunk_gap =
                            recording.max_chunk_gap.max(gap.unwrap_or_default());
                    }
                    let mut padded = vec![0.0; padding];
                    padded.extend_from_slice(&samples);
                    self.capture.ingest_with_pending(
                        &padded,
                        captured_through,
                        self.pending_input.oldest(),
                    );
                } else {
                    self.capture.ingest_with_pending(
                        &samples,
                        captured_through,
                        self.pending_input.oldest(),
                    );
                }
                // Short taps and shortcut chords never reach the model; the
                // stream starts with the backlog once the hold counts.
                if self.streams()
                    && self.capture.is_intentional()
                    && let Some(engine) = &self.engine
                {
                    self.capture.begin_stream(engine);
                }
                if self.first_audio.arrived(&samples, Instant::now())
                    && matches!(self.slot, CaptureSlot::Recording { .. })
                {
                    let _ = self.events.send(DictationAudioEvent::ReadyIntentional {
                        capture_generation: self.state.capture_generation.load(Ordering::Acquire),
                    });
                }
                let partial = self.capture.report_live_text();
                if let Some(partial) = &partial
                    && let Some(client) = &self.client_partials
                    && !client.offer(partial)
                {
                    self.client_partials = None;
                }
                if let Some(partial) = partial
                    && crate::labs::stop_phrase()
                {
                    // Labs › Stop phrase: a capture whose committed words, or
                    // words read twice in a row, end with the phrase asks its
                    // listener to finish it; the listener decides whether it is
                    // still hands-free. The words ride along, read once here.
                    let phrase = crate::labs::stop_phrase_text();
                    if self
                        .stop_phrase
                        .observe(&partial.stable, &partial.tentative, &phrase)
                    {
                        let _ = self.events.send(DictationAudioEvent::StopPhrase {
                            capture_generation: self
                                .state
                                .capture_generation
                                .load(Ordering::Acquire),
                            phrase,
                        });
                    }
                }
                if matches!(
                    self.slot,
                    CaptureSlot::Recording {
                        kind: CaptureKind::Hotkey
                    }
                ) && self.capture.take_limit_reached()
                {
                    let _ = self.events.send(DictationAudioEvent::MaxDuration {
                        capture_generation: self.state.capture_generation.load(Ordering::Acquire),
                    });
                }
                #[cfg(hex_capture)]
                {
                    let sample_rate = self.sample_rate();
                    if let Some(sink) = &mut self.capture_sink
                        && !sink.offer(&samples, sample_rate, captured_through)
                    {
                        tracing::info!("capture sink disconnected; closing it");
                        self.capture_sink = None;
                    }
                }
                self.forward_recognition(samples);
            }
            RecoveringAudioInputEvent::Timeout => {}
            RecoveringAudioInputEvent::Interrupted => {
                self.discontinuity_at = Some(Instant::now());
                let lost_through = self.last_captured_through.take();
                self.next_recognition_generation();
                // A cold stream that fails before the hold threshold has lost
                // at most the press's first moments. Reopen for the same press,
                // like any other pending cold capture, instead of failing it.
                if self.releases_while_idle()
                    && let Some(at) = self.capture.tentative_start()
                {
                    tracing::warn!(
                        "microphone stream failed before the hold threshold; reopening for the same press"
                    );
                    let capture = CaptureMarker::new();
                    self.capture.cancel();
                    self.close_input();
                    self.enter(CaptureSlot::Pending(PendingCapture {
                        at,
                        kind: CaptureKind::Hotkey,
                        intentional_at: None,
                        _capture: capture,
                    }));
                    self.input.request_open();
                    return;
                }
                let was_recording = matches!(self.slot, CaptureSlot::Recording { .. });
                let capture_generation = self.state.capture_generation.load(Ordering::Acquire);
                let kept = self.keep_lost_capture(lost_through, true);
                let keep_hotkey = kept.is_some() && self.recording_hotkey();
                self.capture.cancel();
                self.leave();
                self.state.recovering.store(true, Ordering::Release);
                let _ = self.events.send(DictationAudioEvent::Interrupted {
                    was_recording,
                    capture_generation,
                    kept,
                    keep_hotkey,
                });
                if self.releases_while_idle() && !self.capture_sink_open() {
                    self.close_input();
                }
            }
            RecoveringAudioInputEvent::Reopened => {
                self.stream_opened_at = Some(Instant::now());
                self.last_captured_through = None;
                self.next_recognition_generation();
                let sample_rate = self.input.sample_rate();
                self.capture = new_capture(sample_rate, &self.recording_environment);
                self.state
                    .sample_rate
                    .store(u64::from(sample_rate), Ordering::Release);
                self.state.captured_through.store(0, Ordering::Release);
                *self
                    .state
                    .device_name
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()) =
                    self.input.device_name().to_owned();
                self.state.recovering.store(false, Ordering::Release);
                if let Some(pending) = self.promote_pending() {
                    // Its start tone waits for the stream's first audio
                    // (for Bluetooth, its first audio above silence).
                    let bluetooth = self.is_bluetooth();
                    self.first_audio.await_audio(bluetooth, Instant::now());
                    if let Some(at) = pending.intentional_at {
                        let became = self.capture.become_intentional(at);
                        self.first_audio.became_intentional(became);
                    }
                } else {
                    self.leave();
                    if self.releases_while_idle() && !self.capture_sink_open() {
                        self.close_input();
                    }
                }
                let _ = self.events.send(DictationAudioEvent::Reopened);
            }
            RecoveringAudioInputEvent::OpenFailed(error) => {
                let was_pending = self.leave_pending();
                self.on_open_failed(&error);
                if was_pending {
                    let _ = self.events.send(DictationAudioEvent::OpenFailed {
                        capture_generation: self.state.capture_generation.load(Ordering::Acquire),
                        error,
                    });
                }
            }
        }
        self.note_open();
    }

    /// Whether the capture recording now opens a live stream. A hotkey
    /// capture does, unless it waits on the screen's words or is pinned to a
    /// remote backend. A programmatic capture does only for a client that
    /// asked for its text so far (never set for a remote-pinned one).
    fn streams(&self) -> bool {
        match self.slot {
            CaptureSlot::Recording {
                kind: CaptureKind::Hotkey,
            } => !crate::dictation::screen_vocabulary::awaiting_read() && !self.hotkey_remote,
            CaptureSlot::Recording {
                kind: CaptureKind::Programmatic,
            } => self.client_partials.is_some(),
            _ => false,
        }
    }

    fn recording_hotkey(&self) -> bool {
        matches!(
            self.slot,
            CaptureSlot::Recording {
                kind: CaptureKind::Hotkey
            }
        )
    }

    fn sample_rate(&self) -> u32 {
        if self.input.is_open() {
            self.input.sample_rate()
        } else {
            CLOSED_INPUT_SAMPLE_RATE
        }
    }

    fn start_capture_at(&mut self, kind: CaptureKind, at: CaptureInstant) {
        crate::audio::airpods_stereo::note_dictation_started();
        crate::audio::airpods_stereo::note_dictation_activity();
        let while_dictating = crate::app_settings::recording_audio_behavior();
        match kind {
            CaptureKind::Hotkey => self
                .capture
                .start_hotkey_at(at, crate::dictation::hotkey_pre_roll(while_dictating)),
            CaptureKind::Programmatic => self.capture.start_programmatic_at(at),
        }
        self.enter(CaptureSlot::Recording { kind });
    }

    /// Finishes a capture the microphone cut short at the last audio delivered
    /// before the loss, as a release-tail finish keeps the audio already
    /// delivered. A programmatic capture always keeps its audio for its
    /// owner's `/finish`; `keep_hotkey` keeps a recording shortcut's instead of
    /// dropping it. Other captures are dropped by the caller. Pre-roll alone is
    /// not a usable clip: it needs audio from after the start.
    fn keep_lost_capture(
        &mut self,
        through: Option<CaptureInstant>,
        keep_hotkey: bool,
    ) -> Option<DictationClip> {
        let keep_on_loss = matches!(
            self.slot,
            CaptureSlot::Recording {
                kind: CaptureKind::Programmatic
            }
        );
        let started_at = self
            .capture
            .started_at()
            .filter(|_| keep_on_loss || (keep_hotkey && self.capture.is_intentional()))?;
        let through = through.filter(|through| *through > started_at)?;
        match self.capture.finish_with_tail(through, Duration::ZERO) {
            Finish::Transcribe(mut clip) => {
                clip.set_source(self.clip_source());
                Some(clip)
            }
            _ => None,
        }
    }

    fn clip_source(&self) -> ClipSource {
        ClipSource {
            device: self
                .state
                .device_name
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
            stream_age: self.stream_opened_at.map(|at| at.elapsed()),
            since_discontinuity: self.discontinuity_at.map(|at| at.elapsed()),
            since_glitch: crate::audio::since_last_stream_glitch(),
        }
    }

    /// A finished dictation's audio was exactly zero: the stream runs but
    /// delivers digital silence, as after some call apps release the device
    /// (#1122), and stays that way until reopened. Reopen it now, as after a
    /// stream failure, and renegotiate the device's sample rate as it opens:
    /// the device can stay on a stale clock that delivers only zeros (#1575).
    /// A cold microphone closes once idle and opens fresh for the next press
    /// anyway; a lingering one (Labs › Keep mic open after dictating) closes
    /// now for the same reason, since it would otherwise stay open on the
    /// dead stream.
    fn reopen_silent_stream(&mut self) {
        if !self.input.is_open() || self.input.is_recovering() {
            return;
        }
        if self.releases_while_idle() {
            // A capture sink is copying this microphone, so closing it would
            // leave a gap in the capture: leave the stream as always-open
            // mode does.
            if self.capture_sink_open()
                || (!self.closes_for_bluetooth() && crate::audio::linger::window().is_none())
            {
                return;
            }
            tracing::warn!(
                device = %self.input.device_name(),
                "dictation audio was digital silence; closing the lingering microphone"
            );
            self.linger.clear();
            self.bluetooth_policy.clear();
            self.close_input();
            return;
        }
        tracing::warn!(
            device = %self.input.device_name(),
            "dictation audio was digital silence; reopening the microphone"
        );
        self.discontinuity_at = Some(Instant::now());
        self.input.request_silence_recovery();
        self.state.recovering.store(true, Ordering::Release);
    }

    fn close_input(&mut self) {
        self.input.close();
        self.stream_opened_at = None;
        self.last_captured_through = None;
        self.next_recognition_generation();
        self.state.captured_through.store(0, Ordering::Release);
        self.state.recovering.store(false, Ordering::Release);
        self.note_open();
    }
}

fn new_capture(
    sample_rate: u32,
    recording_environment: &RecordingEnvironmentController,
) -> DictationCapture {
    let mut capture = DictationCapture::new(sample_rate);
    capture.enable_recording_environment(recording_environment.clone());
    capture
}

/// A real audio owner that another module's test drives one step at a time,
/// with no thread of its own.
#[cfg(test)]
pub(crate) struct OwnerForTest(Owner);

#[cfg(test)]
impl OwnerForTest {
    /// A release-while-idle shortcut capture pressed at `pressed_at` that
    /// held past the threshold, delivered 300 ms, and then lost its
    /// microphone, with the loss still unread. The next open waits on a test
    /// opener that never answers, so no real microphone opens.
    pub(crate) fn interrupted_hold(pressed_at: CaptureInstant) -> (Self, DictationAudio) {
        let (input, opened) = RecoveringAudioInput::pending_for_test();
        let (stream, _samples) = crate::audio::AudioInput::channel_for_test();
        opened
            .send((0, Ok(crate::audio::Opened::Input(Box::new(stream)))))
            .unwrap();
        let (mut owner, audio) = Owner::new(
            input,
            "Test microphone".into(),
            RecordingEnvironmentController::for_test(),
            PendingInputEvents::default(),
            true,
            None,
            ListenerWake::default(),
        );
        audio.state.recovering.store(false, Ordering::Release);
        let (reply, started) = mpsc::sync_channel(1);
        owner.handle(Command::Start {
            at: pressed_at,
            kind: CaptureKind::Hotkey,
            partials: None,
            reply,
        });
        assert!(started.recv().unwrap());
        let event = owner.input.recv_timeout(Duration::ZERO, false);
        owner.handle_input(event);
        let threshold_at = pressed_at + crate::dictation::MINIMUM_HOLD_DURATION;
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 14_400],
            captured_through: threshold_at,
        });
        assert!(owner.capture.become_intentional(threshold_at));
        assert!(matches!(
            audio.try_recv_event(),
            Some(DictationAudioEvent::Reopened)
        ));
        owner.handle_input(RecoveringAudioInputEvent::Interrupted);
        owner.input = RecoveringAudioInput::pending_for_test().0;
        (Self(owner), audio)
    }

    /// Handles the next `count` commands as the owner's thread would, minus
    /// its idle reconcile, which would open a real microphone.
    pub(crate) fn serve(&mut self, count: usize) {
        for _ in 0..count {
            let command = self
                .0
                .commands
                .recv_timeout(Duration::from_secs(5))
                .expect("the test sends each command it serves");
            assert!(self.0.handle(command));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::dictation::POST_RELEASE_TAIL;

    fn capture_time() -> CaptureInstant {
        CaptureInstant::from_nanos(60_000_000_000)
    }

    // Drive the real serialized owner without a worker so input/control ordering is exact.
    fn owner_for_test(open: bool) -> (Owner, DictationAudio, Sender<(Vec<f32>, CaptureInstant)>) {
        let (mut input, opened) = RecoveringAudioInput::pending_for_test();
        let (replacement, samples) = crate::audio::AudioInput::channel_for_test();
        opened
            .send((0, Ok(crate::audio::Opened::Input(Box::new(replacement)))))
            .unwrap();
        if open {
            assert!(matches!(
                input.recv_timeout(Duration::ZERO, true),
                RecoveringAudioInputEvent::Reopened
            ));
        }
        let (owner, input) = Owner::new(
            input,
            "Test microphone".into(),
            RecordingEnvironmentController::for_test(),
            PendingInputEvents::default(),
            false,
            None,
            ListenerWake::default(),
        );
        input.state.recovering.store(false, Ordering::Release);
        (owner, input, samples)
    }

    fn control<T>(owner: &mut Owner, command: impl FnOnce(SyncSender<T>) -> Command) -> T {
        let (reply, response) = mpsc::sync_channel(1);
        assert!(owner.handle(command(reply)));
        response
            .recv_timeout(Duration::from_secs(5))
            .expect("the owner replies to each command")
    }

    /// `hex dictation start --mic`: a stream on another device closes so the
    /// capture opens the named one cold; the same device keeps its stream,
    /// and a recording capture is never moved.
    #[test]
    fn pinning_a_microphone_closes_a_stream_on_another_device() {
        let (mut owner, _input, _samples) = owner_for_test(true);
        let open = owner.input.device_name().to_owned();
        let pin = |owner: &mut Owner, device: Option<&str>| {
            control(owner, |reply| Command::PinMicrophone {
                device: device.map(str::to_owned),
                reply,
            })
        };

        assert_eq!(pin(&mut owner, Some(&open)), Some(false));
        assert!(owner.input.is_open());
        assert_eq!(owner.input.capture_device_for_test(), Some(open.as_str()));

        assert_eq!(pin(&mut owner, Some("Foot Pedal Mic")), Some(true));
        assert!(!owner.input.is_active());
        assert_eq!(
            owner.input.capture_device_for_test(),
            Some("Foot Pedal Mic")
        );

        assert_eq!(pin(&mut owner, None), Some(false));
        assert_eq!(owner.input.capture_device_for_test(), None);

        let (mut owner, _input, _samples) = owner_for_test(true);
        start(&mut owner, capture_time());
        assert_eq!(pin(&mut owner, Some("Foot Pedal Mic")), None);
        assert!(owner.input.is_open());
        assert_eq!(owner.input.capture_device_for_test(), None);
        // Leaving the capture takes back any pin.
        owner
            .input
            .pin_capture_device(Some("Foot Pedal Mic".into()));
        control(&mut owner, |reply| Command::Cancel { reply });
        assert_eq!(owner.input.capture_device_for_test(), None);
    }

    fn start(owner: &mut Owner, at: CaptureInstant) {
        assert!(control(owner, |reply| Command::Start {
            at,
            kind: CaptureKind::Hotkey,
            partials: None,
            reply,
        }));
    }

    /// The next input event that isn't a timeout: a stream the test opens on
    /// a worker arrives a moment later.
    fn next_input_event(owner: &mut Owner) -> RecoveringAudioInputEvent {
        for _ in 0..200 {
            let event = owner.input.recv_timeout(Duration::from_millis(5), false);
            if !matches!(event, RecoveringAudioInputEvent::Timeout) {
                return event;
            }
        }
        panic!("the microphone never opened");
    }

    #[test]
    fn hotkey_and_client_partial_captures_stream_once_intentional_and_others_do_not() {
        use crate::transcription::engine::Command as EngineCommand;
        // A programmatic capture streams only for a client that asked for
        // its text so far (#4664).
        for (kind, asks) in [
            (CaptureKind::Hotkey, false),
            (CaptureKind::Programmatic, false),
            (CaptureKind::Programmatic, true),
        ] {
            for cancel in [false, true] {
                let streams = matches!(kind, CaptureKind::Hotkey) || asks;
                let (engine, commands) = TranscriptionEngine::for_test();
                let (mut owner, _input, _samples) = owner_for_test(true);
                owner.engine = Some(Arc::new(engine));
                let at = capture_time();
                let (partials, client) = asks.then(|| mpsc::sync_channel(4)).unzip();
                assert!(control(&mut owner, |reply| Command::Start {
                    at,
                    kind,
                    partials,
                    reply
                }));
                let mut through = at;
                let mut chunk = |owner: &mut Owner| {
                    through = through + Duration::from_millis(10);
                    owner.handle_input(RecoveringAudioInputEvent::Chunk {
                        samples: vec![0.25; 480],
                        captured_through: through,
                    });
                };
                chunk(&mut owner);
                // A short tap or chord never reaches the model.
                assert!(commands.try_iter().next().is_none());
                control(&mut owner, |reply| Command::BecomeIntentional {
                    at: at + crate::dictation::MINIMUM_HOLD_DURATION,
                    reply,
                });
                for _ in 0..100 {
                    chunk(&mut owner);
                }
                if let Some(client) = &client {
                    assert!(matches!(client.try_recv(), Err(TryRecvError::Empty)));
                }
                let mut stream = None;
                if cancel {
                    control(&mut owner, |reply| Command::Cancel { reply });
                } else {
                    let Finish::Transcribe(mut clip) =
                        control(&mut owner, |reply| Command::Finish {
                            tail: Duration::ZERO,
                            at: through,
                            reply,
                        })
                    else {
                        panic!("expected transcription");
                    };
                    stream = clip.take_stream();
                }
                let received = commands.try_iter().collect::<Vec<_>>();
                let count = |matches: fn(&EngineCommand) -> bool| {
                    received.iter().filter(|command| matches(command)).count()
                };
                let begun = count(|command| matches!(command, EngineCommand::Begin { .. }));
                let feeds = count(|command| matches!(command, EngineCommand::Feed { .. }));
                let cancels = count(|command| matches!(command, EngineCommand::Cancel { .. }));
                assert_eq!(begun, usize::from(streams), "{cancel}");
                assert_eq!(feeds > 0, streams, "{cancel}");
                assert_eq!(cancels, usize::from(streams && cancel), "{cancel}");
                assert_eq!(stream.is_some(), streams && !cancel, "{cancel}");
                // The capture's end ends the client's text.
                if let Some(client) = client {
                    assert!(matches!(client.try_recv(), Err(TryRecvError::Disconnected)));
                }
            }
        }
    }

    #[test]
    fn marked_captures_are_intentional_without_a_hold() {
        use crate::transcription::engine::Command as EngineCommand;
        // Open microphone: intentional at once, so it streams and a stop
        // shorter than the hold threshold still transcribes.
        let (engine, commands) = TranscriptionEngine::for_test();
        let (mut owner, _input, _samples) = owner_for_test(true);
        owner.engine = Some(Arc::new(engine));
        let at = capture_time();
        start(&mut owner, at);
        assert!(control(&mut owner, |reply| Command::MarkIntentional {
            reply
        }));
        assert!(!control(&mut owner, |reply| Command::MarkIntentional {
            reply
        }));
        let through = at + Duration::from_millis(50);
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 2_400],
            captured_through: through,
        });
        assert!(
            commands
                .try_iter()
                .any(|command| matches!(command, EngineCommand::Begin { .. }))
        );
        assert!(matches!(
            control(&mut owner, |reply| Command::Finish {
                tail: Duration::ZERO,
                at: through,
                reply,
            }),
            Finish::Transcribe(_)
        ));

        // Microphone still opening: it reports ReadyIntentional once its
        // first audio arrives, not when the stream opens (#3127).
        let (mut owner, input, _samples) = owner_for_test(false);
        start(&mut owner, at);
        assert!(!control(&mut owner, |reply| Command::MarkIntentional {
            reply
        }));
        let event = owner.input.recv_timeout(Duration::ZERO, false);
        owner.handle_input(event);
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::Reopened)
        ));
        assert!(input.try_recv_event().is_none());
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 2_400],
            captured_through: at + Duration::from_millis(50),
        });
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::ReadyIntentional { .. })
        ));
    }

    /// A capture pressed while the microphone was released holds its start
    /// tone until the stream delivers audio, even when its hold counts first,
    /// so the tone's output never opens while the microphone starts (#3127).
    #[test]
    fn a_cold_capture_reports_ready_only_once_its_first_audio_arrives() {
        let (mut owner, input, _samples) = owner_for_test(false);
        let at = capture_time();
        start(&mut owner, at);
        let event = owner.input.recv_timeout(Duration::ZERO, false);
        owner.handle_input(event);
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::Reopened)
        ));
        assert!(!control(&mut owner, |reply| Command::BecomeIntentional {
            at: at + crate::dictation::MINIMUM_HOLD_DURATION,
            reply,
        }));
        assert!(input.try_recv_event().is_none());
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 2_400],
            captured_through: at + Duration::from_millis(50),
        });
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::ReadyIntentional { .. })
        ));
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 2_400],
            captured_through: at + Duration::from_millis(100),
        });
        assert!(input.try_recv_event().is_none(), "reported once");
    }

    #[test]
    fn capture_failures_survive_terminal_controls_but_not_a_new_capture() {
        for interrupted in [false, true] {
            for recording in [false, true] {
                for boundary in ["current", "finish", "cancel", "start", "start-finish"] {
                    let (mut owner, input, _samples) = owner_for_test(true);
                    let at = capture_time();
                    owner.handle_input(RecoveringAudioInputEvent::Chunk {
                        samples: vec![0.25; 480],
                        captured_through: at,
                    });
                    if recording {
                        start(&mut owner, at);
                    }
                    if interrupted {
                        owner.handle_input(RecoveringAudioInputEvent::Interrupted);
                    } else {
                        owner.handle_input(RecoveringAudioInputEvent::Chunk {
                            samples: vec![0.25; 480],
                            captured_through: at + Duration::from_millis(1_010),
                        });
                    }
                    assert!(!input.is_recording());
                    match boundary {
                        "finish" => {
                            control(&mut owner, |reply| Command::Finish {
                                tail: Duration::ZERO,
                                at,
                                reply,
                            });
                        }
                        "cancel" => control(&mut owner, |reply| Command::Cancel { reply }),
                        "start" | "start-finish" => {
                            start(&mut owner, at);
                            if boundary == "start-finish" {
                                control(&mut owner, |reply| Command::Finish {
                                    tail: Duration::ZERO,
                                    at,
                                    reply,
                                });
                            }
                        }
                        _ => {}
                    }
                    let event = input.try_recv_event();
                    if matches!(boundary, "current" | "finish" | "cancel") {
                        assert!(matches!(
                            event,
                            Some(DictationAudioEvent::Interrupted { was_recording, .. }
                                | DictationAudioEvent::CaptureDiscontinuity { was_recording, .. })
                                if was_recording == recording
                        ));
                    } else {
                        assert!(
                            event.is_none(),
                            "interrupted={interrupted} recording={recording} {boundary}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn pending_capture_notifications_follow_control_boundaries() {
        for ready in [false, true] {
            for boundary in ["current", "finish", "cancel", "start"] {
                let (mut owner, input, _samples) = owner_for_test(false);
                let at = capture_time();
                start(&mut owner, at);
                control(&mut owner, |reply| Command::BecomeIntentional {
                    at: at + crate::dictation::MINIMUM_HOLD_DURATION,
                    reply,
                });
                if ready {
                    let event = owner.input.recv_timeout(Duration::ZERO, false);
                    owner.handle_input(event);
                    // Stream-wide events pass through; the capture's
                    // readiness waits for its first audio.
                    assert!(matches!(
                        input.try_recv_event(),
                        Some(DictationAudioEvent::Reopened)
                    ));
                    owner.handle_input(RecoveringAudioInputEvent::Chunk {
                        samples: vec![0.25; 2_400],
                        captured_through: at + Duration::from_millis(50),
                    });
                } else {
                    owner
                        .handle_input(RecoveringAudioInputEvent::OpenFailed("test failure".into()));
                }
                match boundary {
                    "finish" => {
                        control(&mut owner, |reply| Command::Finish {
                            tail: Duration::ZERO,
                            at,
                            reply,
                        });
                    }
                    "cancel" => control(&mut owner, |reply| Command::Cancel { reply }),
                    "start" => start(&mut owner, CaptureInstant::from_nanos(0)),
                    _ => {}
                }
                if boundary != "start" {
                    assert!(matches!(
                        (ready, input.try_recv_event()),
                        (true, Some(DictationAudioEvent::ReadyIntentional { .. }))
                            | (false, Some(DictationAudioEvent::OpenFailed { .. }))
                    ));
                }
                assert!(input.try_recv_event().is_none(), "ready={ready} {boundary}");
            }
        }
    }

    #[test]
    fn cold_capture_restart_rejects_late_open_results_and_closes_after_finish() {
        for cancel in [false, true] {
            let (mut owner, input, _unused_samples) = owner_for_test(false);
            owner.release_while_idle = true;
            // Substitute only the asynchronous device opener, not owner events or captures.
            let (first_input, first_opened) = RecoveringAudioInput::pending_for_test();
            owner.input = first_input;
            let at = capture_time();
            start(&mut owner, at);
            owner.reconcile_input();
            let first_generation = input.capture_generation();
            assert!(owner.input.is_opening());
            if cancel {
                control(&mut owner, |reply| Command::Cancel { reply });
            } else {
                assert!(matches!(
                    control(&mut owner, |reply| Command::Finish {
                        tail: Duration::ZERO,
                        at: at + Duration::from_millis(80),
                        reply,
                    }),
                    Finish::Discard
                ));
            }
            owner.reconcile_input();
            assert!(!input.is_recording());
            assert!(!owner.input.is_opening());
            assert!(!owner.input.is_open());
            let idle_generation = input.capture_generation();
            assert_eq!(idle_generation, first_generation);

            let (second_input, second_opened) = RecoveringAudioInput::pending_for_test();
            owner.input = second_input;
            let second_press = at + Duration::from_millis(180);
            start(&mut owner, second_press);
            owner.reconcile_input();
            let second_generation = input.capture_generation();
            assert_ne!(second_generation, idle_generation);
            assert_ne!(second_generation, first_generation);

            let (late_input, late_samples) = crate::audio::AudioInput::channel_for_test();
            assert!(
                first_opened
                    .send((0, Ok(crate::audio::Opened::Input(Box::new(late_input)))))
                    .is_err()
            );
            assert!(late_samples.send((vec![0.75; 480], second_press)).is_err());
            let event = owner.input.recv_timeout(Duration::ZERO, false);
            assert!(matches!(event, RecoveringAudioInputEvent::Timeout));
            owner.handle_input(event);
            assert!(input.try_recv_event().is_none());
            assert!(input.is_recording());

            // A locked second tap stays pending beyond its physical release. Readiness
            // occurs later, but the intentional threshold must still use this press.
            assert!(!control(&mut owner, |reply| Command::BecomeIntentional {
                at: second_press + crate::dictation::MINIMUM_HOLD_DURATION,
                reply,
            }));
            let (replacement, samples) = crate::audio::AudioInput::channel_for_test();
            second_opened
                .send((0, Ok(crate::audio::Opened::Input(Box::new(replacement)))))
                .unwrap();
            let event = owner.input.recv_timeout(Duration::ZERO, false);
            assert!(matches!(event, RecoveringAudioInputEvent::Reopened));
            owner.handle_input(event);
            owner.reconcile_input();
            assert!(owner.input.is_open());
            assert!(input.is_recording());
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::Reopened)
            ));
            // Readiness waits for the stream's first audio.
            assert!(input.try_recv_event().is_none());

            let finished_at = at + Duration::from_millis(700);
            samples.send((vec![0.25; 4_800], finished_at)).unwrap();
            let finish = control(&mut owner, |reply| Command::Finish {
                tail: Duration::ZERO,
                at: finished_at,
                reply,
            });
            let Finish::Transcribe(clip) = finish else {
                panic!("second capture must preserve its original press and produce one clip");
            };
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::ReadyIntentional { capture_generation })
                    if capture_generation == second_generation
            ));
            assert_eq!(clip.duration_ms(), 100);
            owner.reconcile_input();
            assert!(!input.is_recording());
            assert!(!owner.input.is_open());
            assert!(!owner.input.is_opening());
            assert!(samples.send((vec![0.25; 480], finished_at)).is_err());
            assert!(matches!(
                control(&mut owner, |reply| Command::Finish {
                    tail: Duration::ZERO,
                    at: finished_at,
                    reply
                }),
                Finish::Discard
            ));
            assert!(input.try_recv_event().is_none());
        }
    }

    #[test]
    fn boundary_drain_preserves_finish_failure_but_does_not_fail_a_new_capture() {
        for starting in [false, true] {
            let (mut owner, input, samples) = owner_for_test(true);
            let at = capture_time();
            owner.handle_input(RecoveringAudioInputEvent::Chunk {
                samples: vec![0.25; 480],
                captured_through: at,
            });
            start(&mut owner, at);
            owner.handle_input(RecoveringAudioInputEvent::Chunk {
                samples: vec![0.25; 19_200],
                captured_through: at + Duration::from_millis(400),
            });
            let boundary = at + Duration::from_millis(1_410);
            samples.send((vec![0.25; 480], boundary)).unwrap();
            if starting {
                start(&mut owner, boundary);
            } else {
                assert!(matches!(
                    control(&mut owner, |reply| Command::Finish {
                        tail: Duration::ZERO,
                        at: boundary,
                        reply
                    }),
                    Finish::Discard
                ));
            }
            assert_eq!(input.is_recording(), starting);
            if starting {
                assert!(input.try_recv_event().is_none());
            } else {
                assert!(matches!(
                    input.try_recv_event(),
                    Some(DictationAudioEvent::CaptureDiscontinuity {
                        was_recording: true,
                        ..
                    })
                ));
            }
        }
    }

    #[test]
    fn a_dictation_of_digital_silence_reopens_the_microphone() {
        // #1122: after a call, the stream kept running but delivered only zeros.
        for (value, reopens) in [(0.0, true), (0.25, false)] {
            let (mut owner, input, _samples) = owner_for_test(true);
            let at = capture_time();
            owner.handle_input(RecoveringAudioInputEvent::Chunk {
                samples: vec![value; 480],
                captured_through: at,
            });
            start(&mut owner, at);
            let released = at + Duration::from_millis(400);
            owner.handle_input(RecoveringAudioInputEvent::Chunk {
                samples: vec![value; 19_200],
                captured_through: released,
            });
            control(&mut owner, |reply| Command::BecomeIntentional {
                at: at + crate::dictation::MINIMUM_HOLD_DURATION,
                reply,
            });
            let Finish::Transcribe(_) = finish_after(&mut owner, released, Duration::ZERO) else {
                panic!("expected transcription");
            };
            assert_eq!(owner.input.is_recovering(), reopens, "{value}");
            assert_eq!(input.is_recovering(), reopens, "{value}");
        }
    }

    /// Starts an intentional hotkey capture at `at` with 10 ms of warm audio
    /// and 400 ms of speech at 0.25, returning the release instant.
    fn intentional_capture(owner: &mut Owner, at: CaptureInstant) -> CaptureInstant {
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: at,
        });
        start(owner, at);
        let released = at + Duration::from_millis(400);
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 19_200],
            captured_through: released,
        });
        assert!(control(owner, |reply| Command::BecomeIntentional {
            at: at + crate::dictation::MINIMUM_HOLD_DURATION,
            reply,
        }));
        released
    }

    fn finish_after(owner: &mut Owner, at: CaptureInstant, tail: Duration) -> Finish {
        control(owner, |reply| Command::Finish { at, tail, reply })
    }

    /// Drives synthetic device chunks through the real microphone timeline
    /// and the Hold shortcut's own Escape decision, without installing a tap.
    #[cfg(hex_capture)]
    pub(crate) fn cancel_fixture(pcm: &[f32], writer: crate::recognition::cancelled_words::Writer) {
        use crate::{
            app_settings::{HotkeyModifiers, RuntimeHotkey},
            suppression::{DictationHotkey, HotkeyAction, InputEvent},
        };
        let (mut owner, input, _feed) = owner_for_test(true);
        let at = capture_time();
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.; 480],
            captured_through: at,
        });
        let flags = 1 << 19;
        let mut key = DictationHotkey::with_binding(
            false,
            at,
            false,
            RuntimeHotkey {
                modifiers: HotkeyModifiers::option(),
                key_code: None,
            },
        );
        assert_eq!(
            key.process(InputEvent::Flags(flags), at),
            Some(HotkeyAction::Start)
        );
        start(&mut owner, at);
        let mut count = 0;
        for chunk in pcm.chunks(480) {
            count += chunk.len();
            owner.handle_input(RecoveringAudioInputEvent::Chunk {
                samples: chunk.to_vec(),
                captured_through: at + Duration::from_secs_f64(count as f64 / 48_000.),
            });
        }
        let boundary = at + Duration::from_secs_f64(count as f64 / 48_000.);
        assert_eq!(
            key.process(
                InputEvent::Key {
                    code: 53,
                    down: true,
                    flags
                },
                boundary
            ),
            Some(HotkeyAction::CancelShortcut)
        );
        // A delayed key delivery cannot pick up the next 100 ms of audio.
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.75; 4800],
            captured_through: boundary + Duration::from_millis(100),
        });
        std::thread::scope(|scope| {
            scope.spawn(move || {
                writer.cancel(&input, boundary).unwrap();
                assert!(!input.is_recording());
                writer.drain();
            });
            OwnerForTest(owner).serve(1);
        });
    }

    #[test]
    fn release_waits_for_its_tail_and_keeps_no_later_audio() {
        let (mut owner, input, samples) = owner_for_test(true);
        let released = intentional_capture(&mut owner, capture_time());
        for (index, value) in [0.5, 0.5, 0.75].into_iter().enumerate() {
            let through = released + Duration::from_millis(100 * (index as u64 + 1));
            samples.send((vec![value; 4_800], through)).unwrap();
        }
        let Finish::Transcribe(clip) = finish_after(&mut owner, released, POST_RELEASE_TAIL) else {
            panic!("expected transcription");
        };
        assert!(!input.is_recording());
        assert_eq!(clip.duration_ms(), 610);
        let source = clip
            .source()
            .expect("the owner records where a clip came from");
        assert_eq!(source.device, "Test microphone");
        assert!(source.stream_age.is_some());
        assert!(source.since_discontinuity.is_none());
        let clip = clip.into_transcription_samples();
        assert!((clip[clip.len() - 400] - 0.5).abs() < 0.05);
        assert!(clip.iter().all(|sample| *sample < 0.6));
    }

    /// Labs › Stop immediately in Toggle mode: a buffer straddling the press
    /// still lands its audio up to the press, and nothing after it is kept or
    /// waited for. Off, the same press keeps its adaptive tail.
    #[test]
    fn an_immediate_stop_keeps_a_straddling_buffer_through_the_press_only() {
        for immediate in [true, false] {
            let (mut owner, input, samples) = owner_for_test(true);
            let released = intentional_capture(&mut owner, capture_time());
            let pressed = released + Duration::from_millis(50);
            // 100 ms delivered late: 50 ms said before the press, 50 ms after.
            let mut straddling = vec![0.5; 2_400];
            straddling.extend([0.75; 2_400]);
            samples
                .send((straddling, released + Duration::from_millis(100)))
                .unwrap();
            for through_ms in [200, 300, 400] {
                let through = released + Duration::from_millis(through_ms);
                samples.send((vec![0.75; 4_800], through)).unwrap();
            }
            let started = Instant::now();
            let finish = if immediate {
                control(&mut owner, |reply| Command::FinishImmediately {
                    at: pressed,
                    reply,
                })
            } else {
                finish_after(&mut owner, pressed, POST_RELEASE_TAIL)
            };
            let waited = started.elapsed();
            let Finish::Transcribe(clip) = finish else {
                panic!("immediate={immediate}: expected transcription");
            };
            assert!(!input.is_recording());
            let duration = clip.duration_ms();
            let clip = clip.into_transcription_samples();
            if immediate {
                // 10 ms pre-roll, 400 ms held, and the 50 ms before the press.
                assert_eq!(duration, 460);
                assert!((clip[clip.len() - 400] - 0.5).abs() < 0.05);
                assert!(clip.iter().all(|sample| *sample < 0.6));
                assert!(waited < POST_RELEASE_TAIL, "{waited:?}");
            } else {
                // The 200 ms tail past the press, which holds what came after it.
                assert!(duration >= 660, "{duration}");
                assert!(clip.iter().any(|sample| *sample > 0.7));
            }
        }
    }

    #[test]
    fn a_short_microphone_gap_is_filled_with_silence_instead_of_failing_the_capture() {
        // #619: a Bluetooth stream skips ~140 ms while the shortcut is held.
        // #3753: a headset restarting its input for call mode skips ~285 ms.
        for gap_ms in [140, 285] {
            let (mut owner, input, _samples) = owner_for_test(true);
            let released = intentional_capture(&mut owner, capture_time());
            let resumed = released + Duration::from_millis(gap_ms + 10);
            owner.handle_input(RecoveringAudioInputEvent::Chunk {
                samples: vec![0.25; 480],
                captured_through: resumed,
            });
            assert!(
                input.is_recording(),
                "{gap_ms} ms: the held capture must survive"
            );
            assert!(
                input.try_recv_event().is_none(),
                "{gap_ms} ms: no failure is reported"
            );
            let Finish::Transcribe(clip) = finish_after(&mut owner, resumed, Duration::ZERO) else {
                panic!("{gap_ms} ms: expected transcription");
            };
            // 10 ms pre-roll, 400 ms of speech, the gap as silence, 10 ms of speech.
            let expected = 420 + gap_ms;
            assert!(
                (expected - 5..=expected + 5).contains(&clip.duration_ms()),
                "{gap_ms} ms: {}",
                clip.duration_ms()
            );
        }
    }

    #[test]
    fn a_press_inside_the_tail_starts_its_own_capture_after_the_old_one_finishes() {
        let (mut owner, input, samples) = owner_for_test(true);
        let released = intentional_capture(&mut owner, capture_time());
        let pressed = released + Duration::from_millis(100);
        for through_ms in [100, 200, 300] {
            let through = released + Duration::from_millis(through_ms);
            samples.send((vec![0.5; 4_800], through)).unwrap();
        }
        // The coordinator serializes the release before the newer press.
        let Finish::Transcribe(old) = finish_after(&mut owner, released, POST_RELEASE_TAIL) else {
            panic!("expected transcription");
        };
        assert_eq!(old.duration_ms(), 610);
        let old_generation = input.capture_generation();
        start(&mut owner, pressed);
        assert!(input.is_recording());
        assert_ne!(input.capture_generation(), old_generation);
        let second_release = pressed + Duration::from_millis(500);
        samples
            .send((vec![0.5; 14_400], released + Duration::from_millis(600)))
            .unwrap();
        for through_ms in [700, 800] {
            let through = released + Duration::from_millis(through_ms);
            samples.send((vec![0.5; 4_800], through)).unwrap();
        }
        assert!(control(&mut owner, |reply| Command::BecomeIntentional {
            at: pressed + crate::dictation::MINIMUM_HOLD_DURATION,
            reply,
        }));
        let Finish::Transcribe(new) = finish_after(&mut owner, second_release, POST_RELEASE_TAIL)
        else {
            panic!("expected transcription");
        };
        // Its own 450 ms pre-roll, 500 ms hold, and 40 ms quiet tail.
        // The constant input here is DC, not trailing speech.
        assert_eq!(new.duration_ms(), 990);
    }

    #[test]
    fn a_stalled_or_failed_stream_bounds_the_tail_wait() {
        for fails in [false, true] {
            let (mut owner, input, samples) = owner_for_test(true);
            let released = intentional_capture(&mut owner, capture_time());
            samples
                .send((vec![0.5; 2_400], released + Duration::from_millis(50)))
                .unwrap();
            if fails {
                drop(samples);
            }
            let started = Instant::now();
            let Finish::Transcribe(clip) = finish_after(&mut owner, released, POST_RELEASE_TAIL)
            else {
                panic!("fails={fails}: the tail must not discard the capture");
            };
            let waited = started.elapsed();
            assert_eq!(clip.duration_ms(), 460, "fails={fails}");
            assert!(waited < Duration::from_secs(2), "fails={fails}: {waited:?}");
            if fails {
                assert!(waited < POST_RELEASE_TAIL, "{waited:?}");
                assert!(matches!(
                    input.try_recv_event(),
                    Some(DictationAudioEvent::Interrupted {
                        was_recording: false,
                        ..
                    })
                ));
            } else {
                assert!(waited >= POST_RELEASE_TAIL, "{waited:?}");
                assert!(input.try_recv_event().is_none());
            }
        }
    }

    #[test]
    fn escape_and_short_taps_finish_without_waiting_for_a_tail() {
        for short_tap in [false, true] {
            let (mut owner, input, _samples) = owner_for_test(true);
            let at = capture_time();
            let started = Instant::now();
            if short_tap {
                owner.handle_input(RecoveringAudioInputEvent::Chunk {
                    samples: vec![0.25; 9_600],
                    captured_through: at + Duration::from_millis(200),
                });
                start(&mut owner, at);
                assert!(matches!(
                    finish_after(
                        &mut owner,
                        at + Duration::from_millis(200),
                        POST_RELEASE_TAIL
                    ),
                    Finish::Discard
                ));
            } else {
                intentional_capture(&mut owner, at);
                control(&mut owner, |reply| Command::Cancel { reply });
            }
            assert!(!input.is_recording());
            assert!(
                started.elapsed() < Duration::from_millis(100),
                "short_tap={short_tap}: {:?}",
                started.elapsed()
            );
        }
    }

    #[test]
    fn start_revalidates_microphone_after_boundary_drain() {
        let (mut owner, input, samples) = owner_for_test(true);
        let at = capture_time();
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: at,
        });
        let boundary = at + Duration::from_millis(110);
        drop(samples);
        let generation = input.capture_generation();
        assert!(!control(&mut owner, |reply| Command::Start {
            at: boundary,
            kind: CaptureKind::Hotkey,
            partials: None,
            reply,
        }));
        assert_eq!(input.capture_generation(), generation);
        assert!(!input.is_recording());
        assert!(input.try_recv_event().is_some());
    }

    #[test]
    fn capture_generation_advances_only_when_a_new_capture_is_accepted() {
        let (mut owner, input, _samples) = owner_for_test(true);
        let at = CaptureInstant::from_nanos(0);
        for _ in 0..2 {
            let generation = input.capture_generation();
            control(&mut owner, |reply| Command::Cancel { reply });
            assert_eq!(input.capture_generation(), generation);
            let generation = input.capture_generation();
            control(&mut owner, |reply| Command::Finish {
                tail: Duration::ZERO,
                at,
                reply,
            });
            assert_eq!(input.capture_generation(), generation);
        }
        let generation = input.capture_generation();
        start(&mut owner, at);
        assert_ne!(input.capture_generation(), generation);
        let generation = input.capture_generation();
        control(&mut owner, |reply| Command::Finish {
            tail: Duration::ZERO,
            at,
            reply,
        });
        control(&mut owner, |reply| Command::Cancel { reply });
        assert_eq!(input.capture_generation(), generation);
    }

    #[test]
    fn a_reader_polling_once_per_pass_keeps_the_meter_current() {
        // #769: with the microphone released while idle, each listener pass
        // can outlast a chunk. Reading one chunk per pass let the backlog
        // overflow, leaving only stale chunks for the meter.
        let (mut owner, input, _samples) = owner_for_test(true);
        let mut through = capture_time();
        for _pass in 0..50 {
            // Three 10 ms chunks arrive during each pass.
            for _ in 0..3 {
                through = through + Duration::from_millis(10);
                owner.handle_input(RecoveringAudioInputEvent::Chunk {
                    samples: vec![0.25; 480],
                    captured_through: through,
                });
            }
            let ready = input.recv_ready(Duration::ZERO).unwrap();
            assert_eq!(ready.len(), 3);
            assert!(
                ready
                    .iter()
                    .all(|audio| audio.is_current(input.recognition_generation()))
            );
        }
        assert!(input.recv_ready(Duration::ZERO).unwrap().is_empty());
    }

    #[test]
    fn an_idle_reader_wakes_for_other_work_and_for_the_owner_stopping() {
        // #4021: with the microphone released no audio comes, so a press or
        // a finished job queued elsewhere must end the wait, not its timeout.
        const LONG: Duration = Duration::from_secs(10);
        let (owner, input, _samples) = owner_for_test(false);
        let wake = input.wake.clone();
        let started = Instant::now();
        let ringer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(5));
            wake.ring();
        });
        assert!(input.recv_ready(LONG).unwrap().is_empty());
        assert!(started.elapsed() < LONG);
        ringer.join().unwrap();

        // A ring already pending (queued after the listener drained that
        // queue, before it slept) returns at once.
        input.wake.ring();
        assert!(input.recv_ready(LONG).unwrap().is_empty());
        assert!(started.elapsed() < LONG);

        // Audio taken without waiting consumes its ring, so the next pass
        // waits again instead of returning at once with nothing.
        let (mut open_owner, open_input, _open_samples) = owner_for_test(true);
        open_owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: capture_time() + Duration::from_millis(10),
        });
        assert_eq!(open_input.recv_ready(LONG).unwrap().len(), 1);
        assert!(!open_input.wake.wait(Duration::ZERO));

        drop(owner);
        assert!(input.recv_ready(LONG).is_err());
        assert!(started.elapsed() < LONG);
    }

    #[test]
    fn startup_microphone_failure_keeps_audio_owner_alive() {
        let device = "Hex nonexistent microphone for startup recovery test";
        let input = DictationAudio::with_input(
            RecoveringAudioInput::failed_for_test(device),
            device.into(),
            RecordingEnvironmentController::for_test(),
            PendingInputEvents::default(),
            false,
            None,
            ListenerWake::default(),
        )
        .expect("a missing microphone should enter recovery, not stop the listener");

        assert!(input.is_recovering());
        assert_eq!(input.sample_rate(), 0);
        assert!(
            input
                .recv_timeout(Duration::from_millis(20))
                .unwrap()
                .is_none()
        );
        assert_eq!(
            input
                .start_programmatic(capture_time(), None)
                .unwrap_err()
                .to_string(),
            "microphone-unavailable"
        );
        assert!(!input.is_recording());
        assert_eq!(input.capture_generation(), 0);
        assert!(!input.start(capture_time()).unwrap());
        assert!(!input.is_recording());
        assert!(matches!(
            input.finish(capture_time()).unwrap(),
            Finish::Discard
        ));
        input.cancel().unwrap();
        assert!(input.is_recovering());

        input.set_release_while_idle(true);
        input.cancel().unwrap();
        assert!(!input.is_recovering());
        input.set_release_while_idle(false);
        input.cancel().unwrap();
        assert!(input.is_recovering());
    }

    #[test]
    fn enabling_warm_microphone_preserves_pending_capture_and_recovers_after_cancellation() {
        for finish in [false, true] {
            let (input, _opened) = RecoveringAudioInput::pending_for_test();
            let (pending_input, acknowledge) =
                PendingInputEvents::with_pending_for_test(capture_time());
            let input = DictationAudio::with_input(
                input,
                "Test microphone".into(),
                RecordingEnvironmentController::for_test(),
                pending_input,
                false,
                None,
                ListenerWake::default(),
            )
            .unwrap();
            assert!(input.start(capture_time()).unwrap());
            assert!(input.is_recording());
            input.set_release_while_idle(true);
            input.invalidate_recognition().unwrap();

            input.set_release_while_idle(false);
            input.invalidate_recognition().unwrap();
            assert!(!input.is_recovering());
            assert!(input.is_recording());

            if finish {
                assert!(matches!(
                    input.finish(capture_time()).unwrap(),
                    Finish::Discard
                ));
            } else {
                input.cancel().unwrap();
            }
            input.invalidate_recognition().unwrap();
            assert!(!input.is_recording());
            assert!(input.is_recovering());
            acknowledge();
        }
    }

    /// The microphone is released while the person is away even with the
    /// setting off, comes back when they return, and a press during that
    /// reopen is kept instead of being refused as a failure (#1953).
    #[test]
    fn a_warm_microphone_releases_while_away_and_keeps_a_press_during_its_reopen() {
        let (mut owner, input, _samples) = owner_for_test(true);
        assert!(owner.input.is_open());
        assert!(input.is_open());
        let at = capture_time();
        start(&mut owner, at);

        // Away closes an idle microphone, never one a capture holds.
        assert!(owner.handle(Command::SetReleaseWhileIdle(true)));
        owner.reconcile_input();
        assert!(owner.input.is_open(), "a capture keeps its microphone");
        control(&mut owner, |reply| Command::Cancel { reply });
        owner.reconcile_input();
        assert!(!owner.input.is_open());
        assert!(!input.is_open(), "the listener sees the closed timeline");

        // Back opens through the plain request, not a failure's recovery: a
        // press during that open becomes a pending capture.
        let (streams, opened) = mpsc::channel();
        owner.input = RecoveringAudioInput::with_stream_opener_for_test(None, move || {
            let (stream, samples) = crate::audio::AudioInput::channel_for_test();
            let _ = streams.send(samples);
            Ok(crate::audio::Opened::Input(Box::new(stream)))
        });
        assert!(owner.handle(Command::SetReleaseWhileIdle(false)));
        assert!(owner.input.is_opening());
        assert!(!owner.input.is_recovering());
        let pressed_at = at + Duration::from_millis(200);
        start(&mut owner, pressed_at);
        assert!(input.is_recording(), "the press is kept while it reopens");
        assert!(!input.is_open());

        let event = next_input_event(&mut owner);
        assert!(matches!(event, RecoveringAudioInputEvent::Reopened));
        owner.handle_input(event);
        assert!(owner.input.is_open());
        assert!(input.is_open());
        assert!(input.is_recording());
        let samples = opened
            .recv_timeout(Duration::from_secs(1))
            .expect("the reopened stream feeds the pending capture");
        samples
            .send((vec![0.25; 4_800], pressed_at + Duration::from_millis(500)))
            .unwrap();
        owner.reconcile_input();
        assert!(owner.input.is_open(), "a warm microphone stays open");
    }

    /// Away closes the released warm microphone at once, even while Labs ›
    /// Keep mic open after dictating's window runs: that window can be half
    /// an hour, and nobody can dictate until they come back (#1953).
    #[test]
    fn an_away_release_bypasses_the_labs_linger_window() {
        let (mut owner, input, _samples) = owner_for_test(true);
        owner.release_while_idle = true;
        owner.linger.keep_open_for_test(Duration::from_secs(1_800));
        assert!(input.is_open());

        // The lab's window holds an ordinary idle pass open.
        owner.reconcile_input();
        owner.reconcile_input();
        assert!(owner.input.is_open(), "the lab's window keeps it open");

        // Away never closes a capture's microphone, whatever the window says.
        start(&mut owner, capture_time());
        assert!(owner.handle(Command::SetAway(true)));
        owner.reconcile_input();
        assert!(owner.input.is_open(), "a capture keeps its microphone");

        // Its end closes at once, not after the lab's window.
        control(&mut owner, |reply| Command::Cancel { reply });
        owner.reconcile_input();
        assert!(!owner.input.is_open());
        assert!(!input.is_open(), "the listener sees the closed timeline");

        // And a later idle pass does not bring it back.
        owner.reconcile_input();
        assert!(!owner.input.is_open());
    }

    #[test]
    fn recovered_owner_delivers_audio_and_accepts_a_new_capture() {
        let (mut input, opened) = RecoveringAudioInput::pending_for_test();
        input.request_recovery();
        let input = DictationAudio::with_input(
            input,
            "Missing microphone".into(),
            RecordingEnvironmentController::for_test(),
            PendingInputEvents::default(),
            false,
            None,
            ListenerWake::default(),
        )
        .unwrap();
        assert!(!input.start(capture_time()).unwrap());
        let (replacement, samples) = crate::audio::AudioInput::channel_for_test();
        opened
            .send((0, Ok(crate::audio::Opened::Input(Box::new(replacement)))))
            .unwrap();
        assert!(matches!(
            input.events.recv_timeout(Duration::from_secs(2)).unwrap(),
            DictationAudioEvent::Reopened
        ));
        assert!(!input.is_recovering());
        assert_eq!(input.sample_rate(), 48_000);
        assert_eq!(input.device_name(), "Test microphone");
        samples.send((vec![0.25; 480], capture_time())).unwrap();
        let audio = input.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
        assert_eq!(audio.samples, vec![0.25; 480]);
        assert!(audio.is_current(input.recognition_generation()));
        assert_eq!(input.captured_through(), capture_time());
        assert!(input.start(capture_time()).unwrap());
        assert!(input.is_recording());
        input.cancel().unwrap();
        assert!(!input.is_recording());
        assert!(!input.is_recovering());
    }

    #[test]
    fn cold_stream_failure_before_hold_threshold_reopens_for_the_same_press() {
        for mode in ["reopen", "release-pending", "release-during-drain"] {
            let (mut owner, input, first_samples) = owner_for_test(false);
            owner.release_while_idle = true;
            let pressed_at = capture_time();
            start(&mut owner, pressed_at);
            let generation = input.capture_generation();
            let event = owner.input.recv_timeout(Duration::ZERO, false);
            owner.handle_input(event);
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::Reopened)
            ));

            if mode == "release-during-drain" {
                drop(first_samples);
                assert!(matches!(
                    control(&mut owner, |reply| Command::Finish {
                        tail: Duration::ZERO,
                        at: pressed_at + Duration::from_millis(250),
                        reply,
                    }),
                    Finish::Discard
                ));
                owner.reconcile_input();
                assert!(!input.is_recording());
                assert!(!owner.input.is_opening());
                assert!(input.try_recv_event().is_none());
                continue;
            }

            // #130: the freshly opened stream fails ~150 ms into the held press.
            owner.handle_input(RecoveringAudioInputEvent::Interrupted);
            owner.reconcile_input();
            assert!(input.is_recording(), "the held press must survive");
            assert!(input.try_recv_event().is_none(), "no failure is reported");
            assert!(owner.input.is_opening(), "the press reopens the microphone");

            let (second_input, second_opened) = RecoveringAudioInput::pending_for_test();
            owner.input = second_input;
            if mode == "release-pending" {
                assert!(matches!(
                    control(&mut owner, |reply| Command::Finish {
                        tail: Duration::ZERO,
                        at: pressed_at + Duration::from_millis(250),
                        reply,
                    }),
                    Finish::Discard
                ));
                owner.reconcile_input();
                assert!(!input.is_recording());
                assert!(!owner.input.is_opening());
                assert!(second_opened.send((0, Err("late".into()))).is_err());
                continue;
            }
            assert!(!control(&mut owner, |reply| Command::BecomeIntentional {
                at: pressed_at + crate::dictation::MINIMUM_HOLD_DURATION,
                reply,
            }));
            let (second_stream, samples) = crate::audio::AudioInput::channel_for_test();
            second_opened
                .send((0, Ok(crate::audio::Opened::Input(Box::new(second_stream)))))
                .unwrap();
            let event = owner.input.recv_timeout(Duration::ZERO, false);
            owner.handle_input(event);
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::Reopened)
            ));
            let finished_at = pressed_at + Duration::from_millis(700);
            samples.send((vec![0.25; 4_800], finished_at)).unwrap();
            let Finish::Transcribe(clip) = control(&mut owner, |reply| Command::Finish {
                tail: Duration::ZERO,
                at: finished_at,
                reply,
            }) else {
                panic!("the reopened press must still produce its clip");
            };
            // Readiness waited for the reopened stream's first audio.
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::ReadyIntentional { capture_generation })
                    if capture_generation == generation
            ));
            assert_eq!(clip.duration_ms(), 100);
        }
    }

    #[test]
    fn microphone_loss_keeps_a_recording_captures_delivered_audio() {
        for programmatic in [false, true] {
            for gap in [false, true] {
                let (mut owner, input, _samples) = owner_for_test(true);
                let at = capture_time();
                owner.handle_input(RecoveringAudioInputEvent::Chunk {
                    samples: vec![0.25; 480],
                    captured_through: at,
                });
                let kind = if programmatic {
                    CaptureKind::Programmatic
                } else {
                    CaptureKind::Hotkey
                };
                assert!(control(&mut owner, |reply| Command::Start {
                    at,
                    kind,
                    partials: None,
                    reply
                }));
                let delivered = at + Duration::from_millis(400);
                owner.handle_input(RecoveringAudioInputEvent::Chunk {
                    samples: vec![0.25; 19_200],
                    captured_through: delivered,
                });
                control(&mut owner, |reply| Command::BecomeIntentional {
                    at: delivered,
                    reply,
                });
                if gap {
                    owner.handle_input(RecoveringAudioInputEvent::Chunk {
                        samples: vec![0.25; 480],
                        captured_through: delivered + Duration::from_secs(1),
                    });
                } else {
                    owner.handle_input(RecoveringAudioInputEvent::Interrupted);
                }
                assert!(!input.is_recording());
                let (was_recording, kept, keep_hotkey) = match input.try_recv_event() {
                    Some(DictationAudioEvent::CaptureDiscontinuity {
                        was_recording,
                        kept,
                        keep_hotkey,
                        ..
                    }) if gap => (was_recording, kept, keep_hotkey),
                    Some(DictationAudioEvent::Interrupted {
                        was_recording,
                        kept,
                        keep_hotkey,
                        ..
                    }) if !gap => (was_recording, kept, keep_hotkey),
                    _ => panic!("expected the loss to be reported"),
                };
                assert!(was_recording);
                // A stream failure and a gap too long to pad (#4531) both
                // keep a recording shortcut's audio; a programmatic capture
                // keeps its clip for `/finish`.
                assert!(kept.is_some(), "gap {gap}");
                assert_eq!(keep_hotkey, !programmatic, "gap {gap}");
                if let Some(clip) = kept {
                    // The 10 ms pre-roll and the 400 ms delivered before the
                    // loss; nothing from after it.
                    assert!(
                        (405..=415).contains(&clip.duration_ms()),
                        "{}",
                        clip.duration_ms()
                    );
                }
            }
        }
    }

    #[test]
    fn a_shortcut_release_after_an_unread_gap_takes_the_kept_clip() {
        let (mut owner, input, _samples) = owner_for_test(true);
        let at = capture_time();
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: at,
        });
        assert!(control(&mut owner, |reply| Command::Start {
            at,
            kind: CaptureKind::Hotkey,
            partials: None,
            reply
        }));
        let delivered = at + Duration::from_millis(400);
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 19_200],
            captured_through: delivered,
        });
        control(&mut owner, |reply| Command::BecomeIntentional {
            at: delivered,
            reply,
        });
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: delivered + Duration::from_secs(1),
        });

        // The release reaches the owner after the gap, before its event is read.
        assert!(matches!(
            control(&mut owner, |reply| Command::Finish {
                at: delivered + Duration::from_secs(1),
                tail: Duration::ZERO,
                reply,
            }),
            Finish::Discard
        ));
        let clip = input
            .take_kept_hotkey_for(false)
            .expect("the shortcut's kept clip");
        assert!(
            (405..=415).contains(&clip.duration_ms()),
            "{}",
            clip.duration_ms()
        );
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::CaptureDiscontinuity {
                was_recording: true,
                kept: None,
                keep_hotkey: true,
                ..
            })
        ));
    }

    #[test]
    fn microphone_loss_with_only_pre_roll_keeps_nothing() {
        let (mut owner, input, _samples) = owner_for_test(true);
        let at = capture_time();
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 21_600],
            captured_through: at,
        });
        assert!(control(&mut owner, |reply| Command::Start {
            at,
            kind: CaptureKind::Programmatic,
            partials: None,
            reply
        }));
        owner.handle_input(RecoveringAudioInputEvent::Interrupted);
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::Interrupted {
                was_recording: true,
                kept: None,
                ..
            })
        ));
    }

    #[test]
    fn finish_after_an_unread_microphone_loss_takes_the_kept_clip() {
        let (mut owner, input, _samples) = owner_for_test(true);
        let at = capture_time();
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: at,
        });
        assert!(control(&mut owner, |reply| Command::Start {
            at,
            kind: CaptureKind::Programmatic,
            partials: None,
            reply
        }));
        let delivered = at + Duration::from_millis(400);
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 19_200],
            captured_through: delivered,
        });
        owner.handle_input(RecoveringAudioInputEvent::Interrupted);

        // The finish reaches the owner after the loss, before its event is read.
        assert!(matches!(
            control(&mut owner, |reply| Command::Finish {
                at: delivered + Duration::from_millis(100),
                tail: Duration::ZERO,
                reply,
            }),
            Finish::Discard
        ));
        let Some(LostCapture::Kept(clip)) = input.take_loss() else {
            panic!("expected the kept clip");
        };
        assert!(
            (405..=415).contains(&clip.duration_ms()),
            "{}",
            clip.duration_ms()
        );

        // The loss is still reported, without the clip.
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::Interrupted {
                was_recording: true,
                kept: None,
                ..
            })
        ));
        assert!(input.try_recv_event().is_none());
    }

    #[test]
    fn a_shortcut_finish_takes_its_kept_clip_once_and_the_loss_stays_queued() {
        let pressed_at = capture_time();
        let (mut owner, input) = OwnerForTest::interrupted_hold(pressed_at);
        let (reply, finished) = mpsc::sync_channel(1);
        assert!(owner.0.handle(Command::Finish {
            at: pressed_at + Duration::from_millis(500),
            tail: Duration::ZERO,
            reply,
        }));
        assert!(matches!(finished.recv().unwrap(), Finish::Discard));

        let clip = input
            .take_kept_hotkey_for(false)
            .expect("the shortcut's kept clip");
        assert!(
            (295..=305).contains(&clip.duration_ms()),
            "{}",
            clip.duration_ms()
        );
        assert!(
            input.take_kept_hotkey_for(false).is_none(),
            "taken only once"
        );
        assert!(
            input
                .take_loss()
                .is_some_and(|lost| matches!(lost, LostCapture::Empty))
        );
        // The listener still reads the loss, marked as already submitted.
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::Interrupted {
                was_recording: true,
                kept: None,
                keep_hotkey: true,
                ..
            })
        ));
        assert!(input.try_recv_event().is_none());
    }

    #[test]
    fn cold_stream_failure_after_hold_threshold_still_fails_the_capture() {
        for mark_intentional in [false, true] {
            let (mut owner, input, _unused_samples) = owner_for_test(false);
            owner.release_while_idle = true;
            let pressed_at = capture_time();
            start(&mut owner, pressed_at);
            let event = owner.input.recv_timeout(Duration::ZERO, false);
            owner.handle_input(event);
            let threshold_at = pressed_at + crate::dictation::MINIMUM_HOLD_DURATION;
            if mark_intentional {
                assert!(owner.capture.become_intentional(threshold_at));
            } else {
                owner.handle_input(RecoveringAudioInputEvent::Chunk {
                    samples: vec![0.25; 14_400],
                    captured_through: threshold_at,
                });
            }
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::Reopened)
            ));

            // Neither capture has a clip to keep: the first delivered a chunk
            // but was never marked intentional, and the second was marked
            // intentional without delivering any audio. The previous failure
            // stands.
            owner.handle_input(RecoveringAudioInputEvent::Interrupted);
            assert!(!input.is_recording());
            assert!(matches!(
                input.try_recv_event(),
                Some(DictationAudioEvent::Interrupted {
                    was_recording: true,
                    kept: None,
                    keep_hotkey: false,
                    ..
                })
            ));
        }
    }

    #[test]
    fn cold_stream_failure_keeps_the_audio_a_held_capture_already_delivered() {
        let (mut owner, input, _unused_samples) = owner_for_test(false);
        owner.release_while_idle = true;
        let pressed_at = capture_time();
        start(&mut owner, pressed_at);
        let event = owner.input.recv_timeout(Duration::ZERO, false);
        owner.handle_input(event);
        let threshold_at = pressed_at + crate::dictation::MINIMUM_HOLD_DURATION;
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 14_400],
            captured_through: threshold_at,
        });
        assert!(owner.capture.become_intentional(threshold_at));
        assert!(matches!(
            input.try_recv_event(),
            Some(DictationAudioEvent::Reopened)
        ));

        owner.handle_input(RecoveringAudioInputEvent::Interrupted);
        assert!(!input.is_recording());
        let Some(DictationAudioEvent::Interrupted {
            was_recording: true,
            kept: Some(clip),
            keep_hotkey: true,
            ..
        }) = input.try_recv_event()
        else {
            panic!("a held cold capture keeps the audio delivered before the loss");
        };
        // The 300 ms delivered from the press; nothing from after the loss.
        assert!(
            (295..=305).contains(&clip.duration_ms()),
            "{}",
            clip.duration_ms()
        );
    }

    #[test]
    fn pending_open_uses_physical_press_for_intentional_threshold() {
        let pressed_at = capture_time();
        let mut pending = PendingCapture {
            at: pressed_at,
            kind: CaptureKind::Hotkey,
            intentional_at: None,
            _capture: CaptureMarker::new(),
        };

        pending.mark_intentional(pressed_at + Duration::from_millis(299));
        assert_eq!(pending.intentional_at, None);
        pending.mark_intentional(pressed_at + crate::dictation::MINIMUM_HOLD_DURATION);
        assert_eq!(
            pending.intentional_at,
            Some(pressed_at + crate::dictation::MINIMUM_HOLD_DURATION)
        );
        pending.mark_intentional(
            pressed_at + crate::dictation::MINIMUM_HOLD_DURATION + Duration::from_millis(1),
        );
        assert_eq!(
            pending.intentional_at,
            Some(pressed_at + crate::dictation::MINIMUM_HOLD_DURATION)
        );
    }

    #[cfg(hex_capture)]
    fn chunk_at(owner: &mut Owner, through: CaptureInstant) {
        owner.handle_input(RecoveringAudioInputEvent::Chunk {
            samples: vec![0.25; 480],
            captured_through: through,
        });
    }

    #[cfg(hex_capture)]
    fn open_sink(
        owner: &mut Owner,
        capacity: usize,
        since: CaptureInstant,
    ) -> Receiver<CaptureAudio> {
        let (sink, audio) = mpsc::sync_channel(capacity);
        control(owner, |reply| Command::OpenCaptureSink {
            sink,
            since,
            reply,
        });
        audio
    }

    /// Drains the events; a hold reports readiness and nothing reads
    /// recognition here, but dictation must see no failure or gap.
    #[cfg(hex_capture)]
    fn assert_no_capture_failure(input: &DictationAudio) {
        while let Some(event) = input.try_recv_event() {
            assert!(
                !matches!(
                    event,
                    DictationAudioEvent::OpenFailed { .. }
                        | DictationAudioEvent::Interrupted { .. }
                        | DictationAudioEvent::CaptureDiscontinuity { .. }
                ),
                "dictation saw a failure or gap"
            );
        }
    }

    #[cfg(hex_capture)]
    fn sample_frames(
        audio: &Receiver<CaptureAudio>,
    ) -> (usize, Vec<(CaptureInstant, CaptureInstant)>) {
        let mut frames = 0;
        let mut gaps = Vec::new();
        for item in audio.try_iter() {
            match item {
                CaptureAudio::Samples {
                    samples,
                    sample_rate,
                    ..
                } => {
                    assert_eq!(sample_rate, 48_000);
                    frames += samples.len();
                }
                CaptureAudio::Gap { from, through } => gaps.push((from, through)),
            }
        }
        (frames, gaps)
    }

    #[cfg(hex_capture)]
    #[test]
    fn capture_sink_keeps_every_frame_through_timestamp_jitter() {
        let since = capture_time();
        let (sender, audio) = mpsc::sync_channel(16);
        let mut sink = CaptureSink::new(sender, since);
        // Straddles the start: only the part after it is kept.
        assert!(sink.offer(&[0.1; 480], 48_000, since + Duration::from_millis(5)));
        // Jitter: stamped 1 ms early, overlapping the chunk before it.
        assert!(sink.offer(&[0.2; 480], 48_000, since + Duration::from_millis(14)));
        assert!(sink.offer(&[0.3; 480], 48_000, since + Duration::from_millis(25)));
        // A late stamp inside the tolerance is not a gap either.
        assert!(sink.offer(&[0.4; 480], 48_000, since + Duration::from_millis(40)));
        let mut frames = 0;
        for item in audio.try_iter() {
            match item {
                CaptureAudio::Samples { samples, .. } => frames += samples.len(),
                CaptureAudio::Gap { .. } => panic!("jitter is not a gap"),
            }
        }
        assert_eq!(frames, 240 + 3 * 480);
        let closed = sink.close();
        assert_eq!(closed.pending_gap, None);
        assert_eq!(closed.accounted_through, since + Duration::from_millis(40));
    }

    #[cfg(hex_capture)]
    #[test]
    fn capture_sink_shares_the_timeline_with_dictation() {
        let (mut owner, input, _samples) = owner_for_test(true);
        let at = capture_time();
        chunk_at(&mut owner, at);
        // The sink starts 5 ms into the next chunk and keeps only that part.
        let since = at + Duration::from_millis(5);
        let audio = open_sink(&mut owner, 1_024, since);
        let mut through = at;
        for _ in 0..20 {
            through = through + Duration::from_millis(10);
            chunk_at(&mut owner, through);
        }
        start(&mut owner, through);
        for _ in 0..50 {
            through = through + Duration::from_millis(10);
            chunk_at(&mut owner, through);
        }
        let Finish::Transcribe(clip) = control(&mut owner, |reply| Command::Finish {
            tail: Duration::ZERO,
            at: through,
            reply,
        }) else {
            panic!("dictation still transcribes while a capture records");
        };
        assert!(clip.duration_ms() >= 450, "{}", clip.duration_ms());
        for _ in 0..10 {
            through = through + Duration::from_millis(10);
            chunk_at(&mut owner, through);
        }
        assert_eq!(
            control(&mut owner, |reply| Command::CloseCaptureSink {
                through,
                reply
            }),
            Some(CaptureSinkClosed {
                pending_gap: None,
                accounted_through: through,
            })
        );
        let (frames, gaps) = sample_frames(&audio);
        assert_eq!(frames, 240 + 79 * 480, "every frame from `since`, once");
        assert!(gaps.is_empty());
        assert_no_capture_failure(&input);
        // Closed: later audio goes nowhere, and a second close is a no-op.
        chunk_at(&mut owner, through + Duration::from_millis(10));
        assert!(audio.try_recv().is_err());
        assert_eq!(
            control(&mut owner, |reply| Command::CloseCaptureSink {
                through,
                reply
            }),
            None
        );
    }

    #[cfg(hex_capture)]
    #[test]
    fn a_full_capture_sink_drops_audio_as_a_gap_and_never_stalls_dictation() {
        let (mut owner, input, _samples) = owner_for_test(true);
        let at = capture_time();
        let audio = open_sink(&mut owner, 2, at);
        start(&mut owner, at);
        let mut through = at;
        for _ in 0..100 {
            through = through + Duration::from_millis(10);
            chunk_at(&mut owner, through);
        }
        let dropped_from = at + Duration::from_millis(20);
        let Finish::Transcribe(clip) = control(&mut owner, |reply| Command::Finish {
            tail: Duration::ZERO,
            at: through,
            reply,
        }) else {
            panic!("a full sink must not stop dictation");
        };
        assert!(clip.duration_ms() >= 990, "{}", clip.duration_ms());

        // The sink drains; the next chunk sends the gap, then its own audio.
        assert_eq!(sample_frames(&audio), (960, Vec::new()));
        through = through + Duration::from_millis(10);
        chunk_at(&mut owner, through);
        let (frames, gaps) = sample_frames(&audio);
        assert_eq!(frames, 480);
        assert_eq!(
            gaps,
            [(
                dropped_from,
                through.checked_sub(Duration::from_millis(10)).unwrap()
            )]
        );

        // A gap still pending when the sink closes comes back to the caller.
        for _ in 0..5 {
            through = through + Duration::from_millis(10);
            chunk_at(&mut owner, through);
        }
        let closed = control(&mut owner, |reply| Command::CloseCaptureSink {
            through,
            reply,
        })
        .expect("the sink was open");
        assert_eq!(
            closed.pending_gap,
            Some((
                through.checked_sub(Duration::from_millis(30)).unwrap(),
                through
            ))
        );
        assert_no_capture_failure(&input);
    }

    #[cfg(hex_capture)]
    #[test]
    fn capture_sink_records_microphone_gaps() {
        let (mut owner, _input, _samples) = owner_for_test(true);
        let at = capture_time();
        let audio = open_sink(&mut owner, 64, at);
        chunk_at(&mut owner, at + Duration::from_millis(10));
        // 200 ms of audio never arrived.
        let resumed = at + Duration::from_millis(220);
        chunk_at(&mut owner, resumed);
        let (frames, gaps) = sample_frames(&audio);
        assert_eq!(frames, 960);
        assert_eq!(
            gaps,
            [(
                at + Duration::from_millis(10),
                resumed.checked_sub(Duration::from_millis(10)).unwrap()
            )]
        );
    }

    #[cfg(hex_capture)]
    #[test]
    fn capture_sink_holds_a_released_microphone_open_until_it_closes() {
        let (mut owner, _input, _samples) = owner_for_test(true);
        owner.release_while_idle = true;
        let at = capture_time();
        let audio = open_sink(&mut owner, 64, at);
        owner.reconcile_input();
        assert!(owner.input.is_open(), "the capture keeps the stream open");
        start(&mut owner, at);
        chunk_at(&mut owner, at + Duration::from_millis(10));
        control(&mut owner, |reply| Command::Cancel { reply });
        owner.reconcile_input();
        assert!(owner.input.is_open(), "dictation ending does not close it");

        // A stream failure keeps recovering instead of closing.
        owner.handle_input(RecoveringAudioInputEvent::Interrupted);
        owner.reconcile_input();
        assert!(owner.input.is_active());

        drop(audio);
        control(&mut owner, |reply| Command::CloseCaptureSink {
            through: at,
            reply,
        });
        owner.reconcile_input();
        assert!(!owner.input.is_active(), "released once the capture ends");
    }

    #[cfg(hex_capture)]
    #[test]
    fn a_dropped_capture_receiver_closes_the_sink() {
        let (mut owner, _input, _samples) = owner_for_test(true);
        let at = capture_time();
        drop(open_sink(&mut owner, 4, at));
        chunk_at(&mut owner, at + Duration::from_millis(10));
        assert!(owner.capture_sink.is_none());
    }

    #[test]
    fn unrelated_open_failed_never_clears_a_live_recording_flag() {
        let (mut owner, audio, _samples) = owner_for_test(true);
        let at = capture_time();
        start(&mut owner, at);
        assert!(audio.is_recording());

        // An OpenFailed that does not belong to a pending capture must leave
        // the live recording slot and State::recording untouched.
        owner.handle_input(RecoveringAudioInputEvent::OpenFailed(
            "unrelated failure".into(),
        ));
        assert!(audio.is_recording());
        assert!(matches!(owner.slot, CaptureSlot::Recording { .. }));
        assert!(audio.try_recv_event().is_none());

        // Finishing leaves the slot cleanly and clears State::recording.
        control(&mut owner, |reply| Command::Cancel { reply });
        assert!(!audio.is_recording());
        assert!(matches!(owner.slot, CaptureSlot::Idle));
    }

    #[test]
    fn pending_open_failed_clears_recording_flag_and_emits_failure() {
        let (mut owner, audio, _samples) = owner_for_test(false);
        owner.release_while_idle = true;
        let at = capture_time();
        start(&mut owner, at);
        assert!(audio.is_recording());
        assert!(matches!(owner.slot, CaptureSlot::Pending(_)));

        owner.handle_input(RecoveringAudioInputEvent::OpenFailed(
            "microphone unavailable".into(),
        ));
        assert!(!audio.is_recording());
        assert!(matches!(owner.slot, CaptureSlot::Idle));
        assert!(matches!(
            audio.try_recv_event(),
            Some(DictationAudioEvent::OpenFailed { error, .. }) if error == "microphone unavailable"
        ));
    }
}
