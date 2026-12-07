use std::io::Cursor;
#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, WrapErr, eyre};
use rodio::buffer::SamplesBuffer;
use rodio::cpal::BufferSize;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Source};
use serde::{Deserialize, Serialize};

pub(crate) use crate::audio::audio_output_disabled;

mod audible;
mod imessage;

/// Auditionable key-sound styles for the onboarding typing demo.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum KeySoundStyle {
    /// A real mechanical keyboard, presses cut from a CC0 recording of an IBM
    /// Model M, each at one of three pitches (default).
    #[default]
    Clack,
    /// Dry, crisp 13 ms Apple Taptic-style micro-pulse.
    #[cfg_attr(not(test), allow(dead_code))]
    Taptic,
    /// Whisper-quiet 28 ms felt-damped Magic Keyboard tap.
    #[cfg_attr(not(test), allow(dead_code))]
    Felt,
    /// Rounded 22 ms low-pitch warm droplet.
    #[cfg_attr(not(test), allow(dead_code))]
    Soft,
    /// Silent typing (only Hex's dictation tones play).
    #[cfg_attr(not(test), allow(dead_code))]
    Silent,
}

/// A Messages tapback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tapback {
    Heart,
    ThumbsUp,
    ThumbsDown,
    Haha,
    Exclamation,
    Question,
}

impl Tapback {
    pub const ALL: [Self; 6] = [
        Self::Heart,
        Self::ThumbsUp,
        Self::ThumbsDown,
        Self::Haha,
        Self::Exclamation,
        Self::Question,
    ];
}

/// Soft, varied tactile and motion cues for first-run onboarding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OnboardingTone {
    /// One of `style`'s distinct key taps: six for most styles, and for
    /// [`KeySoundStyle::Clack`] eight presses at three pitches
    /// ([`CLACK_KEYS`]` * pitch + press`).
    Key(KeySoundStyle, u8),
    /// Deeper stabilized space / return bar tap in `style`.
    KeySpace(KeySoundStyle),
    /// Soft delete / backspace tap in `style`.
    KeyBackspace(KeySoundStyle),
    /// Dictation shortcut keycap pressed down.
    ShortcutDown,
    /// Dictation shortcut keycap released.
    ShortcutUp,
    /// The single-hexagon mark arriving or settling.
    Hexagon,
    /// The Accessibility helper detaching and docking beside System Settings.
    PanelEscape,
    /// A permission row ticking to `Allowed`.
    PermissionTick,
    /// `"Almost ready"` appearing while finishing a slow model download.
    AlmostReady,
    /// One of the Hex logo's three hexagons landing on `"Hex is ready"`,
    /// outside in (`0..3`), rising to resolve on the last.
    Build(u8),
    /// A message arriving in the `"Without Hex"` conversation.
    Incoming,
    /// A reply leaving the field.
    Sent,
    /// The deadpan `"Read"` under a reply that should not have been sent.
    Read,
    /// The comedy winding back to before it went wrong.
    Rewind,
    /// A tapback landing on a message, each kind with its own sound.
    Tapback(Tapback),
    /// One low heartbeat under panicked typing.
    Heartbeat,
    /// The heartbeat stretched lower in slow motion.
    HeartbeatSlow,
    /// Time slowing hard: the clicks smear down.
    SlowDown,
    /// A comic title slamming onto the stage: a heavy bass hit.
    Slam,
    /// Confetti bursting over `"With Hex"`: a popper and falling paper.
    Confetti,
    /// Fireworks over `"With Hex"`: a whistle, a boom, and crackle.
    Fireworks,
    /// The triumphant sting as `"With Hex"` peaks: one of the candidates
    /// (`0..TRIUMPHS`) still being chosen between.
    Triumph(u8),
    /// A word shooting out of the HUD, one of three (`0..3`) so a burst
    /// never repeats one.
    Word(u8),
    /// A card struck by lightning and dissolving.
    Burn,
    /// `"Voice-first mode"` called as `"With Hex"` takes over: a rising
    /// whoosh into a bright chord.
    ModeVoice,
}

/// [`KeySoundStyle::Clack`]'s distinct presses, each also played a little
/// higher and lower.
pub const CLACK_KEYS: u8 = 8;
/// The pitches each clack plays at, in cents.
const CLACK_CENTS: [f64; 3] = [0.0, 45.0, -45.0];
/// The triumph candidates, `triumph_1.wav` onwards.
pub const TRIUMPHS: u8 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Error,
    DictationStart,
    DictationStop,
    /// A dictation pasted at least [`DONE_MIN_AFTER_STOP`] after its stop
    /// sound, such as after a slow rewrite.
    DictationDone,
    /// Toggle's cancel shortcut discarded a recording.
    Cancel,
    /// The first-run tour reached its last step. The first run's Ready plays
    /// its own rising notes, so only the sound sets' tests still ask for it.
    #[cfg_attr(not(test), allow(dead_code))]
    OnboardingSuccess,
    /// A first-run onboarding cue (typing clacks, shortcut keycap, motion landings).
    Onboarding(OnboardingTone),
    /// A Scrawl capture started recording.
    #[cfg(hex_capture)]
    CaptureStart,
    /// It stopped and is being written.
    #[cfg(hex_capture)]
    CaptureStop,
    /// Its auto-send went, once Undo ran out.
    #[cfg(hex_capture)]
    CaptureSent,
    /// A send was taken back.
    #[cfg(hex_capture)]
    CaptureUndo,
}

/// A request to the playback worker. The start tone of a shortcut press is
/// provisional: the press may still become a chord or short tap, which
/// retracts it before or while it sounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Request {
    /// A tone at a percentage of its level.
    Play(Tone, u8),
    Audition(SoundSet, Audition),
    StopAudition,
    ProvisionalStart,
    RetractStart,
    Prepare,
    Refresh,
}

static DICTATION_PLAYER: OnceLock<SyncSender<Request>> = OnceLock::new();
static LOADER_STARTED: AtomicBool = AtomicBool::new(false);
static ENABLED: AtomicBool = AtomicBool::new(true);
pub(crate) const DEFAULT_VOLUME: f32 = 0.5;
static VOLUME: AtomicU32 = AtomicU32::new(DEFAULT_VOLUME.to_bits());

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        enqueue(DICTATION_PLAYER.get(), Request::Refresh);
    }
}

pub fn set_volume(volume: f32) {
    let clamped = volume.clamp(0.0, 1.0);
    VOLUME.store(clamped.to_bits(), Ordering::Relaxed);
    if clamped == 0.0 {
        enqueue(DICTATION_PLAYER.get(), Request::Refresh);
    }
}

fn volume() -> f32 {
    f32::from_bits(VOLUME.load(Ordering::Relaxed))
}

fn sounds_enabled() -> bool {
    feedback_volume().is_some()
}

fn feedback_volume() -> Option<f32> {
    let level = volume();
    (ENABLED.load(Ordering::Relaxed) && level > 0.0).then_some(level)
}

/// How long the output device stays open after the last tone finishes. Holding
/// an open output costs something on every platform, so an idle app releases
/// it, while a tone implies recent user activity and a short grace spares
/// bursts of dictation the cold device reopen.
///
/// On macOS an open output is a live CoreAudio IO client: coreaudiod services
/// its render callbacks and keeps an idle-sleep assertion for it. coreaudiod
/// logged client timeouts against Hex's open output (#1531), and a
/// shorter grace reduces how long such a client exists, so macOS releases the
/// output about ten seconds after the last tone. Ten seconds still covers a
/// quick start-tone to stop-tone dictation, though a dictation held past about
/// ten seconds pays a cold output open for its stop tone; the tone is delayed,
/// not dropped. Cold-open time on Bluetooth outputs is unmeasured.
///
/// On Linux an open output is a listed stream in the desktop's sound controls
/// (PipeWire, PulseAudio), so it closes about a second after the last tone
/// (#720); the start tone still opens the device during its chord grace.
/// Windows keeps its five-minute grace.
#[cfg(target_os = "macos")]
const IDLE_RELEASE_GRACE: Duration = Duration::from_secs(10);
#[cfg(target_os = "linux")]
const IDLE_RELEASE_GRACE: Duration = Duration::from_secs(1);
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const IDLE_RELEASE_GRACE: Duration = Duration::from_secs(5 * 60);
const OPEN_RETRY_BACKOFF: Duration = Duration::from_secs(2);

/// One opened output and the flag its stream error callback sets. The callback
/// may run on a CoreAudio thread, so it only flips this flag. The flag is per
/// sink: a late error from a dropped sink must never close a newer one.
struct Opened<S> {
    sink: S,
    failed: Arc<AtomicBool>,
}

// Only the playback worker owns a device. It opens lazily for a tone, stays
// open through the idle grace, and drops within one observation interval once
// sounds turn off or the grace expires. Opening never blocks capture or UI.
struct FeedbackOutput<S> {
    sink: Option<Opened<S>>,
    retry_at: Instant,
    playing_until: Option<Instant>,
    /// The output route generation the device was opened (or last tried)
    /// under. A newer one means the default output changed or disappeared.
    route: u64,
}

impl<S> FeedbackOutput<S> {
    fn new() -> Self {
        Self {
            sink: None,
            retry_at: Instant::now(),
            playing_until: None,
            route: 0,
        }
    }

    /// Opens the device for a tone unless a recent failure is still backing off.
    /// An output opened under an older `route` is dropped and the current
    /// default opens at once, without the failure backoff, so tones follow a
    /// default output that changed or went away instead of feeding a dead one.
    fn open_for_tone(
        &mut self,
        now: Instant,
        route: u64,
        open: impl FnOnce() -> Result<Opened<S>>,
    ) -> Result<()> {
        self.drop_failed(now);
        if self.route != route {
            self.route = route;
            if self.sink.take().is_some() {
                tracing::debug!("default output changed; reopening feedback output");
            }
            self.retry_at = now;
        }
        if self.sink.is_none() && now >= self.retry_at {
            self.retry_at = now + OPEN_RETRY_BACKOFF;
            self.sink = Some(open()?);
        }
        Ok(())
    }

    fn mark_playing(&mut self, now: Instant, duration: Duration) {
        let until = now + duration;
        self.playing_until = Some(self.playing_until.unwrap_or(until).max(until));
    }

    /// Drops a sink whose stream reported a fatal error so the next tone opens
    /// a fresh one. The stream error callback may run on a CoreAudio thread and
    /// only sets the per-sink flag; this worker thread clears it and logs the
    /// one warning.
    fn drop_failed(&mut self, now: Instant) {
        let failed = self
            .sink
            .as_ref()
            .is_some_and(|opened| opened.failed.load(Ordering::Acquire));
        if failed {
            if let Some(opened) = self.sink.take() {
                opened.failed.store(false, Ordering::Release);
            }
            self.playing_until = None;
            self.retry_at = now;
            tracing::warn!("feedback output stream failed; dropped it for the next tone");
        }
    }

    /// When an open output should be checked for idle release; `None` once
    /// no output stream is held, so the worker can sleep until the next tone.
    fn idle_deadline(&self, now: Instant) -> Option<Instant> {
        self.sink.as_ref()?;
        Some(
            self.playing_until
                .map_or(now, |until| until + IDLE_RELEASE_GRACE),
        )
    }

    /// Releases the device when sounds are off or nothing has played within the
    /// idle grace. A released device reopens immediately for the next tone.
    fn release_when_idle(&mut self, enabled: bool, now: Instant) {
        self.drop_failed(now);
        let idle = self
            .playing_until
            .is_none_or(|until| now >= until + IDLE_RELEASE_GRACE);
        if !enabled || idle {
            self.playing_until = None;
            if self.sink.take().is_some() {
                self.retry_at = now;
                tracing::info!("released feedback output");
            }
        }
    }
}

/// Maps the admission wait outcome to an error. A timeout does not stop the
/// loader thread: the audio stack may simply be cold, and the loader keeps
/// running so tones recover once the default output finally opens.
fn admission_error(outcome: Result<Result<()>, mpsc::RecvTimeoutError>) -> Result<()> {
    match outcome {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(error),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(eyre!("timed out preloading feedback audio")),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(eyre!("feedback audio loader exited before initializing"))
        }
    }
}

fn publish_player(
    player: &OnceLock<SyncSender<Request>>,
    sender: SyncSender<Request>,
    ready: SyncSender<Result<()>>,
    outcome: Result<()>,
) {
    let _ = player.set(sender);
    let _ = ready.send(outcome);
}

pub fn preload() -> Result<()> {
    if audio_output_disabled() || DICTATION_PLAYER.get().is_some() {
        return Ok(());
    }
    if LOADER_STARTED.swap(true, Ordering::AcqRel) {
        // A loader is already running from an earlier admission; it registers
        // the player itself, so report the same slow-audio outcome.
        return Err(eyre!("feedback audio is still initializing"));
    }
    let (sender, receiver) = mpsc::sync_channel::<Request>(32);
    let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
    let spawned = thread::Builder::new()
        .name("feedback".into())
        .spawn(move || {
            let sounds = match Sounds::load() {
                Ok(sounds) => sounds,
                Err(error) => {
                    let _ = ready_sender.send(Err(error));
                    LOADER_STARTED.store(false, Ordering::Release);
                    return;
                }
            };
            let mut output = FeedbackOutput::new();
            // The device opens for the first tone, not at startup, so an idle app
            // holds no output stream. Publish before any tone arrives.
            publish_player(&DICTATION_PLAYER, sender, ready_sender, Ok(()));
            let mut start_tone = ProvisionalStart::default();
            let mut audition = Auditioning::default();
            loop {
                let request =
                    match next_feedback_wait(Instant::now(), &start_tone, &output, &audition) {
                        Some(timeout) => match receiver.recv_timeout(timeout) {
                            Ok(request) => Some(request),
                            Err(mpsc::RecvTimeoutError::Timeout) => None,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        },
                        None => match receiver.recv() {
                            Ok(request) => Some(request),
                            Err(mpsc::RecvError) => break,
                        },
                    };
                let received_at = Instant::now();
                let timed_out = request.is_none();
                let level = feedback_volume();
                let keep_output = audition.keep_output(level.is_some(), received_at);
                output.release_when_idle(keep_output, received_at);
                if level.is_none() {
                    start_tone.retract();
                }
                let tone = match request {
                    Some(Request::Audition(set, what)) => {
                        audition.play(&sounds, set, what, level, |cue, sound| {
                            output.prepare(Instant::now());
                            output.add(sound, (set, cue));
                        });
                        None
                    }
                    Some(Request::StopAudition) => {
                        audition.stop();
                        None
                    }
                    _ if level.is_none() => continue,
                    Some(Request::Play(tone, percent)) => {
                        if tone == Tone::DictationStart {
                            start_tone.cancel_pending();
                        }
                        Some((tone, percent))
                    }
                    Some(Request::ProvisionalStart) => {
                        start_tone.request(received_at);
                        // Opening during the chord grace keeps a cold device off
                        // the path to the audible tone.
                        output.prepare(received_at);
                        None
                    }
                    Some(Request::RetractStart) => {
                        start_tone.retract();
                        None
                    }
                    Some(Request::Prepare) => {
                        output.prepare(received_at);
                        None
                    }
                    Some(Request::Refresh) | None => None,
                };
                if let Some((tone, percent)) = tone {
                    if let Some(sound) = sounds.get(sound_set(), tone) {
                        output.play(sound.clone().amplify(f32::from(percent) / 100.0), tone);
                    }
                } else if timed_out && start_tone.is_due(Instant::now()) {
                    // Only an empty queue reaches here, so a retraction sent while
                    // the device opened always wins over the tone.
                    let start = sounds.set(sound_set()).start.clone();
                    let (sound, retracted) = Retractable::new(start);
                    if output.play(sound, Tone::DictationStart) {
                        start_tone.sounding(retracted);
                    } else {
                        start_tone.retract();
                    }
                }
            }
        });
    if let Err(error) = spawned {
        LOADER_STARTED.store(false, Ordering::Release);
        return Err(eyre!("could not start feedback audio: {error}"));
    }
    let outcome = ready_receiver.recv_timeout(Duration::from_secs(2));
    admission_error(outcome)?;
    Ok(())
}

/// The least time between the stop sound and a paste for the done sound to
/// play. A dictation that pastes at once is already over when stop sounds.
pub const DONE_MIN_AFTER_STOP: Duration = Duration::from_secs(2);

static LAST_STOP: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether a done sound asked for now follows a stop sound by
/// [`DONE_MIN_AFTER_STOP`]; without a stop sound there is nothing to follow.
fn done_is_late(stopped: Option<Instant>, now: Instant) -> bool {
    stopped.is_none_or(|at| now.saturating_duration_since(at) >= DONE_MIN_AFTER_STOP)
}

pub fn play(tone: Tone) {
    play_at(tone, 100);
}

/// Stop tones counted from release until their output is restored (Lower
/// audio ramping back up, or a mute lifting) and so still unheard.
static PENDING_STOPS: PendingStops = PendingStops::new();

/// A done sound waits out any stop sound still waiting on its output: a
/// dictation pasted before that stop gets the stop sound alone, never a done
/// before it.
fn done_plays(pending_stops: usize, stopped: Option<Instant>, now: Instant) -> bool {
    pending_stops == 0 && done_is_late(stopped, now)
}

/// The stop tones counted until they play.
struct PendingStops(AtomicUsize);

// Windows restores a lowered output before the stop tone, so none ever waits.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
impl PendingStops {
    const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }

    /// Counts one stop tone now and returns the closure that plays it. The
    /// guard ends the count whether the closure plays, finds sounds off, or is
    /// dropped uncalled.
    fn defer<'a>(
        &'a self,
        play_stop: impl FnOnce() + Send + Sync + 'a,
    ) -> impl FnOnce() + Send + Sync + 'a {
        let stop = self.begin();
        move || {
            play_stop();
            drop(stop);
        }
    }

    /// Counts one stop tone from now until its guard drops.
    fn begin(&self) -> PendingStop<'_> {
        self.0.fetch_add(1, Ordering::AcqRel);
        PendingStop(self)
    }

    fn get(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }
}

/// One counted stop tone, ended whether it plays or is dropped instead.
struct PendingStop<'a>(&'a PendingStops);

impl Drop for PendingStop<'_> {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Counts a stop tone from now, before a lowered or muted output is restored,
/// and returns what plays it once the output is back. Counting from now keeps
/// a dictation pasted during the restore to the stop tone alone.
#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
pub fn deferred_stop() -> impl FnOnce() + Send + Sync + 'static {
    PENDING_STOPS.defer(|| play(Tone::DictationStop))
}

/// [`play`] at `percent` of the tone's own level, such as a keystroke typed
/// softly.
pub fn play_at(tone: Tone, percent: u8) {
    if !sounds_enabled() {
        return;
    }
    match tone {
        Tone::DictationStop => {
            *LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        }
        Tone::DictationDone => {
            let stopped = *LAST_STOP.lock().unwrap_or_else(|e| e.into_inner());
            if !done_plays(PENDING_STOPS.get(), stopped, Instant::now()) {
                return;
            }
        }
        _ => {}
    }
    if audio_output_disabled() {
        return;
    }
    match tone {
        #[cfg(target_os = "macos")]
        Tone::Error if !sound_set().has_own_error() => play_system_sound(tone),
        _ => dispatch(Request::Play(tone, percent)),
    }
}

/// A set of feedback sounds, chosen in Settings. Every set has its own start,
/// stop and cancel, and all are level-matched, so a volume sounds the same in
/// each. `scripts/sounds/synth.py` makes their files.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum SoundSet {
    /// One kalimba-like voice playing one motif across a dictation.
    Signature = 0,
    /// The sounds Hex played before the signature set. It has no done tone,
    /// and errors play macOS Basso as they did.
    #[default]
    Classic = 1,
    Click = 2,
    Soft = 3,
    Wood = 4,
    Analog = 5,
    /// The team vote's winner (2026-10): one mechanical key's thock.
    Thock = 6,
    /// Soft tone's rising start and a stop an octave under Soft tone's,
    /// with Classic's cancel and error and no done sound. Listed and played
    /// only while Labs › Rise and fall sounds is on; Classic plays instead.
    RiseAndFall = 7,
}

impl SoundSet {
    /// In picker order, not the numeric order used by the playback worker.
    pub const ALL: [Self; 8] = [
        Self::Classic,
        Self::Signature,
        Self::Click,
        Self::Soft,
        Self::RiseAndFall,
        Self::Wood,
        Self::Analog,
        Self::Thock,
    ];

    /// Whether the sound picker lists it and dictation plays it: every set
    /// but Rise and fall, which needs Labs › Rise and fall sounds.
    pub fn available(self, rise_and_fall: bool) -> bool {
        self != Self::RiseAndFall || rise_and_fall
    }

    /// The set that plays for a saved choice: Classic while the saved set
    /// isn't available, keeping the choice for when it is.
    pub fn playing(self, rise_and_fall: bool) -> Self {
        if self.available(rise_and_fall) {
            self
        } else {
            Self::Classic
        }
    }

    /// The English name Settings shows, translated where it is shown.
    pub fn name(self) -> &'static str {
        match self {
            Self::Signature => "Kalimba",
            Self::Classic => "Classic keys",
            Self::Click => "Click",
            Self::Soft => "Soft tone",
            Self::Wood => "Wood",
            Self::Analog => "Warm synth",
            Self::Thock => "Thock",
            Self::RiseAndFall => "Rise and fall",
        }
    }

    /// What the set sounds like, in a few words, as the sound picker lists it.
    pub fn character(self) -> &'static str {
        match self {
            Self::Signature => "A kalimba motif that rises and comes home",
            Self::Classic => "Two clicks to start, a swish to stop",
            Self::Click => "Mechanical key clicks",
            Self::Soft => "Warm, rounded blips",
            Self::Wood => "Soft marimba and hollow wood blocks",
            Self::Analog => "A mellow analogue synth",
            Self::Thock => "A deep, creamy keyboard key",
            Self::RiseAndFall => "A rising start and a lower, falling stop",
        }
    }

    /// Whether the set plays a sound for `cue`. Classic, Thock and Rise and
    /// fall have no done sound.
    #[cfg(test)]
    pub fn has(self, cue: Cue) -> bool {
        cue != Cue::Done || BUNDLED_SETS[self as usize].done.is_some()
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn has_own_error(self) -> bool {
        BUNDLED_SETS[self as usize].error.is_some()
    }

    fn decode(value: u8) -> Self {
        Self::ALL
            .into_iter()
            .find(|&set| set as u8 == value)
            .unwrap_or_default()
    }
}

/// A moment of dictation that has its own sound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cue {
    Start,
    Stop,
    Done,
}

/// What the sound picker plays of a set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Audition {
    /// A short dictation: start, a moment of speaking, stop, a moment of
    /// transcribing, then done.
    Dictation,
}

/// When a dictation audition plays each sound, from its start.
const DICTATION_CUES: [(Cue, Duration); 3] = [
    (Cue::Start, Duration::ZERO),
    (Cue::Stop, Duration::from_millis(1_400)),
    (Cue::Done, Duration::from_millis(2_100)),
];

impl Audition {
    /// Each cue it plays and when, from its start. A cue the set has no
    /// sound for keeps its moment and plays nothing.
    pub fn cues(self) -> &'static [(Cue, Duration)] {
        match self {
            Self::Dictation => &DICTATION_CUES,
        }
    }

    /// How long its moments show, past its last sound.
    pub fn length(self) -> Duration {
        match self {
            Self::Dictation => Duration::from_millis(2_900),
        }
    }
}

static SOUND_SET: AtomicU8 = AtomicU8::new(SoundSet::Classic as u8);

pub fn set_sound_set(set: SoundSet) {
    SOUND_SET.store(set as u8, Ordering::Relaxed);
}

/// The saved set, or Classic while Labs › Rise and fall sounds is off and
/// it saved Rise and fall.
fn sound_set() -> SoundSet {
    SoundSet::decode(SOUND_SET.load(Ordering::Relaxed)).playing(crate::labs::rise_and_fall_sounds())
}

/// How long the current set's stop sound stays audible, or zero while sounds
/// are off. A dictation's release tail must not take it for speech. Classic's
/// file runs 428 ms, but its click is under -40 dBFS after about 100 ms;
/// counting the silent decay kept a release tail from ever growing.
pub fn stop_tone_length() -> Duration {
    if !sounds_enabled() {
        return Duration::ZERO;
    }
    audible::length(BUNDLED_SETS[sound_set() as usize].stop)
}

/// How long the current set's start sound lasts, or zero while sounds are
/// off. The clip's head holds it, and it is not speech a stream lost.
pub fn start_tone_length() -> Duration {
    tone_length(BUNDLED_SETS[sound_set() as usize].start)
}

fn tone_length(sound: &[u8]) -> Duration {
    if !sounds_enabled() {
        return Duration::ZERO;
    }
    hound::WavReader::new(std::io::Cursor::new(sound)).map_or(
        Duration::from_millis(450),
        |reader| {
            Duration::from_secs_f64(
                f64::from(reader.duration()) / f64::from(reader.spec().sample_rate),
            )
        },
    )
}

/// Plays `what` of `set` in the picker, at the usual level or the default
/// while feedback is off. It ends the audition still sounding, if any.
pub fn audition(set: SoundSet, what: Audition) {
    dispatch(Request::Audition(set, what));
}

/// Ends the audition still sounding, fading it out over [`RETRACT_FADE`].
pub fn stop_audition() {
    dispatch(Request::StopAudition);
}

/// The worker's view of the audition sounding, if any.
#[derive(Default)]
struct Auditioning {
    stopped: Option<Arc<AtomicBool>>,
    /// Only a preview started while Off may keep the muted output open.
    while_off_until: Option<Instant>,
}

type AuditionSource = rodio::source::Amplify<Retractable<rodio::source::Delay<SamplesBuffer>>>;

impl Auditioning {
    fn play(
        &mut self,
        sounds: &Sounds,
        set: SoundSet,
        what: Audition,
        level: Option<f32>,
        mut add: impl FnMut(Cue, AuditionSource),
    ) {
        self.stop();
        let stopped = self.begin();
        let gain = level.unwrap_or(DEFAULT_VOLUME);
        for (sound, at, cue) in sounds.audition(set, what) {
            let (sound, _) = Retractable::with_flag(sound.delay(at), stopped.clone());
            add(cue, sound.amplify(gain));
        }
        if level.is_none() {
            self.while_off_until = Some(Instant::now() + what.length());
        }
    }

    fn release_deadline(&self) -> Option<Instant> {
        self.while_off_until
    }

    fn keep_output(&mut self, enabled: bool, now: Instant) -> bool {
        if enabled {
            self.while_off_until = None;
        } else if self.while_off_until.is_none_or(|until| now >= until) {
            self.stop();
            return false;
        }
        true
    }

    /// The flag that stops the audition beginning now.
    fn begin(&mut self) -> Arc<AtomicBool> {
        self.stopped
            .insert(Arc::new(AtomicBool::new(false)))
            .clone()
    }

    fn stop(&mut self) {
        self.while_off_until = None;
        if let Some(stopped) = self.stopped.take() {
            stopped.store(true, Ordering::Release);
        }
    }
}

macro_rules! bundled_sound {
    ($set:literal, $name:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/audio/sounds/",
            $set,
            "/",
            $name,
            ".wav"
        ))
        .as_slice()
    };
}

/// A set `synth.py` makes whole.
macro_rules! synthesized_set {
    ($set:literal) => {
        BundledSet {
            start: bundled_sound!($set, "start"),
            stop: bundled_sound!($set, "stop"),
            cancel: bundled_sound!($set, "cancel"),
            done: Some(bundled_sound!($set, "done")),
            error: Some(bundled_sound!($set, "error")),
            success: Some(bundled_sound!($set, "success")),
        }
    };
}

mod sets;
use sets::{BUNDLED_SETS, SetSounds};

mod onboarding;
use onboarding::OnboardingSounds;

/// The decoded sounds the playback worker plays, every set at once so a new
/// choice plays at once.
struct Sounds {
    /// In [`BUNDLED_SETS`]' order.
    sets: Vec<SetSounds>,
    onboarding: OnboardingSounds,
    #[cfg(hex_capture)]
    capture: CaptureSounds,
}

impl Sounds {
    fn load() -> Result<Self> {
        Ok(Self {
            sets: BUNDLED_SETS
                .iter()
                .map(SetSounds::load)
                .collect::<Result<_>>()?,
            onboarding: OnboardingSounds::load()?,
            #[cfg(hex_capture)]
            capture: CaptureSounds::load()?,
        })
    }

    fn set(&self, set: SoundSet) -> &SetSounds {
        &self.sets[set as usize]
    }

    /// The sounds `what` plays of `set`, each with when it starts.
    fn audition(&self, set: SoundSet, what: Audition) -> Vec<(SamplesBuffer, Duration, Cue)> {
        let sounds = self.set(set);
        what.cues()
            .iter()
            .filter_map(|&(cue, at)| {
                let sound = match cue {
                    Cue::Start => Some(&sounds.start),
                    Cue::Stop => Some(&sounds.stop),
                    Cue::Done => sounds.done.as_ref(),
                };
                sound.map(|sound| (sound.clone(), at, cue))
            })
            .collect()
    }

    /// `tone` in `set`, or `None` when it plays nothing (or a system sound).
    fn get(&self, set: SoundSet, tone: Tone) -> Option<&SamplesBuffer> {
        let sounds = self.set(set);
        Some(match tone {
            Tone::DictationStart => &sounds.start,
            Tone::DictationStop => &sounds.stop,
            Tone::Cancel => &sounds.cancel,
            Tone::DictationDone => return sounds.done.as_ref(),
            Tone::OnboardingSuccess => {
                return sounds.success.as_ref().or(Some(&sounds.stop));
            }
            Tone::Onboarding(cue) => return self.onboarding.get(cue),
            Tone::Error => return sounds.error.as_ref(),
            #[cfg(hex_capture)]
            Tone::CaptureStart => &sounds.start,
            #[cfg(hex_capture)]
            Tone::CaptureStop => &sounds.stop,
            #[cfg(hex_capture)]
            Tone::CaptureSent => sounds.done.as_ref().unwrap_or(&self.capture.sent),
            #[cfg(hex_capture)]
            Tone::CaptureUndo => &self.capture.undo,
        })
    }
}

/// The capture tones no set has: a send for sets without a done sound,
/// so a send is never silent, and a taken-back send.
#[cfg(hex_capture)]
struct CaptureSounds {
    sent: SamplesBuffer,
    undo: SamplesBuffer,
}

#[cfg(hex_capture)]
impl CaptureSounds {
    fn load() -> Result<Self> {
        macro_rules! sound {
            ($name:literal) => {
                decode(include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/resources/audio/",
                    $name
                )))?
            };
        }
        Ok(Self {
            sent: sound!("captureSent.mp3"),
            undo: sound!("captureUndo.mp3"),
        })
    }
}

/// Plays the start tone for a shortcut press that may still become a chord or
/// short tap. It sounds after [`CHORD_GRACE`] unless [`retract_start`] arrives
/// first, so modifiers pressed together for another shortcut stay silent.
pub fn play_provisional_start() {
    if sounds_enabled() {
        dispatch(Request::ProvisionalStart);
    }
}

/// Withdraws a provisional start tone: drops it before it sounds, or fades it
/// out over [`RETRACT_FADE`]. Has no effect on a tone that already finished.
pub fn retract_start() {
    dispatch(Request::RetractStart);
}

/// Opens the output ahead of a tone expected soon, without playing anything.
/// macOS never warms it: a cold press waits for the microphone first (#3127).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn prepare() {
    if sounds_enabled() {
        dispatch(Request::Prepare);
    }
}

fn dispatch(request: Request) {
    if !audio_output_disabled() {
        enqueue(DICTATION_PLAYER.get(), request);
    }
}

fn enqueue(player: Option<&SyncSender<Request>>, request: Request) {
    if let Some(player) = player {
        let _ = player.try_send(request);
    }
}

/// How long a provisional start tone waits before sounding. Modifiers pressed
/// together for another application's shortcut arrive within this window, so
/// those chords stay silent while a deliberate press still sounds at once.
pub(crate) const CHORD_GRACE: Duration = Duration::from_millis(40);
/// How quickly a retracted start tone fades out instead of clicking off.
const RETRACT_FADE: Duration = Duration::from_millis(20);
#[cfg(test)]
const OBSERVATION_INTERVAL: Duration = Duration::from_millis(250);
/// The output buffer, about 10 ms at 48 kHz. Rodio's default 50 ms buffer adds
/// that much again to every tone.
const OUTPUT_BUFFER_FRAMES: u32 = 512;

/// The worker's view of the provisional start tone: due while waiting out the
/// chord grace, then retractable while it sounds.
#[derive(Default)]
struct ProvisionalStart {
    due: Option<Instant>,
    sounding: Option<Arc<AtomicBool>>,
}

/// Earliest wait before the feedback worker needs to wake on its own.
/// Returns `None` when no provisional tone, audition, or open audio stream is
/// active, so the thread blocks in `recv()` with zero idle wakeups.
fn next_feedback_wait<S>(
    now: Instant,
    start_tone: &ProvisionalStart,
    output: &FeedbackOutput<S>,
    audition: &Auditioning,
) -> Option<Duration> {
    let earliest = [
        start_tone.due(),
        output.idle_deadline(now),
        audition.release_deadline(),
    ]
    .into_iter()
    .flatten()
    .min()?;
    Some(earliest.saturating_duration_since(now))
}

impl ProvisionalStart {
    fn request(&mut self, at: Instant) {
        self.retract();
        self.due = Some(at + CHORD_GRACE);
    }

    /// Earliest deadline at which the worker must wake for a pending tone,
    /// audition release, or open output idle grace; `None` at rest so the
    /// thread blocks with zero wakeups.
    fn due(&self) -> Option<Instant> {
        self.due
    }

    #[cfg(test)]
    fn wait(&self, now: Instant, observation: Duration) -> Duration {
        self.due
            .map_or(observation, |due| due.saturating_duration_since(now))
            .min(observation)
    }

    fn is_due(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| now >= due)
    }

    fn sounding(&mut self, retracted: Arc<AtomicBool>) {
        self.due = None;
        self.sounding = Some(retracted);
    }

    fn cancel_pending(&mut self) {
        self.due = None;
    }

    fn retract(&mut self) {
        self.due = None;
        if let Some(retracted) = self.sounding.take() {
            retracted.store(true, Ordering::Release);
        }
    }
}

/// A sound that fades out over [`RETRACT_FADE`] once its flag is set.
struct Retractable<S> {
    inner: S,
    retracted: Arc<AtomicBool>,
    gain: f32,
    step: f32,
    channel: u16,
}

impl<S: Source> Retractable<S> {
    fn new(inner: S) -> (Self, Arc<AtomicBool>) {
        Self::with_flag(inner, Arc::new(AtomicBool::new(false)))
    }

    /// Fades out once `retracted` is set, with every other sound sharing it.
    fn with_flag(inner: S, retracted: Arc<AtomicBool>) -> (Self, Arc<AtomicBool>) {
        let fade_frames = RETRACT_FADE.as_secs_f32() * inner.sample_rate().get() as f32;
        let sound = Self {
            inner,
            retracted: retracted.clone(),
            gain: 1.0,
            step: 1.0 / fade_frames.max(1.0),
            channel: 0,
        };
        (sound, retracted)
    }
}

impl<S: Source> Iterator for Retractable<S> {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        let channels = self.inner.channels().get();
        if self.channel == 0 && self.retracted.load(Ordering::Acquire) {
            if self.gain <= 0.0 {
                return None;
            }
            self.gain = (self.gain - self.step).max(0.0);
        }
        self.channel = (self.channel + 1) % channels;
        self.inner.next().map(|sample| sample * self.gain)
    }
}

impl<S: Source> Source for Retractable<S> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> rodio::ChannelCount {
        self.inner.channels()
    }

    fn sample_rate(&self) -> rodio::SampleRate {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

/// Whether a stream error leaves the output unusable. An underrun or overrun
/// is a glitch on a stream that keeps running. A default-output change is only
/// safe on macOS, where cpal reports `DeviceChanged` after the default-output
/// unit has already rerouted the stream. On Windows Hex opens one of the
/// listed devices, never the default-output handle, so a default change never
/// invalidates this stream; a removed device arrives as `DeviceNotAvailable`
/// and drops the sink for a cold reopen at the next tone. Other kinds are
/// treated as an output that may no longer work, at the same cost.
fn stream_error_is_fatal(kind: rodio::cpal::ErrorKind) -> bool {
    !matches!(
        kind,
        rodio::cpal::ErrorKind::Xrun | rodio::cpal::ErrorKind::DeviceChanged
    )
}

/// The stream error callback. It may run on a CoreAudio thread, so it only
/// flips `failed` on a fatal error: no logging, allocation, or locks. The
/// playback worker reads the flag, drops the sink, and logs once from its own
/// thread.
fn fatal_error_callback(
    failed: Arc<AtomicBool>,
) -> impl FnMut(rodio::cpal::Error) + Send + 'static {
    move |error: rodio::cpal::Error| {
        if stream_error_is_fatal(error.kind()) {
            failed.store(true, Ordering::Release);
        }
    }
}

fn open_output() -> Result<Opened<MixerDeviceSink>> {
    if audio_output_disabled() {
        return Err(eyre!("audio output is disabled"));
    }
    open_output_device()
}

/// Tones open the resolved default output or another listed output, never
/// cpal's default handle: the handle's default-device monitor leaves Windows
/// thread-pool threads STA, which later fails every default-handle activation
/// in the process (`audio::default_endpoint`), including during the Bluetooth
/// churn that opens this path.
#[cfg(target_os = "windows")]
fn open_output_device() -> Result<Opened<MixerDeviceSink>> {
    let mut last_error = eyre!("no audio output device is available");
    for device in crate::audio::default_output_candidates() {
        // A fresh flag per attempt keeps a late error from a failed open from
        // closing a later sink.
        let failed = Arc::new(AtomicBool::new(false));
        match open_listed_output(device, failed) {
            Ok(mut opened) => {
                opened.sink.log_on_drop(false);
                return Ok(opened);
            }
            Err(error) => {
                tracing::debug!(%error, "a listed audio output would not open; trying the next");
                last_error = error;
            }
        }
    }
    Err(last_error)
}

/// Opens one of cpal's output devices with the tone buffer and the sink's
/// failure flag.
#[cfg(target_os = "windows")]
fn open_listed_output(
    device: rodio::cpal::Device,
    failed: Arc<AtomicBool>,
) -> Result<Opened<MixerDeviceSink>> {
    DeviceSinkBuilder::from_device(device)
        .and_then(|builder| {
            builder
                .with_buffer_size(BufferSize::Fixed(OUTPUT_BUFFER_FRAMES))
                .with_error_callback(fatal_error_callback(failed.clone()))
                .open_stream()
        })
        .map(|sink| Opened { sink, failed })
        .wrap_err("could not open the audio output")
}

#[cfg(not(target_os = "windows"))]
fn open_output_device() -> Result<Opened<MixerDeviceSink>> {
    let failed = Arc::new(AtomicBool::new(false));
    let mut opened = DeviceSinkBuilder::from_default_device()
        .and_then(|builder| {
            builder
                .with_buffer_size(BufferSize::Fixed(OUTPUT_BUFFER_FRAMES))
                .with_error_callback(fatal_error_callback(failed.clone()))
                .open_stream()
                .map(|sink| Opened {
                    sink,
                    failed: failed.clone(),
                })
        })
        // rodio's all-device fallback (`open_default_sink`) takes no error
        // callback, so a sink opened there keeps rodio's default callback and
        // never flags a failure.
        .or_else(|_| {
            DeviceSinkBuilder::open_default_sink().map(|sink| Opened {
                sink,
                failed: Arc::new(AtomicBool::new(false)),
            })
        })
        .wrap_err("could not open the audio output")?;
    opened.sink.log_on_drop(false);
    Ok(opened)
}

/// Opening an output device that also records (a USB headset, a Mac VM's one
/// sound device) makes macOS show its microphone prompt, so until Hex has
/// asked for the microphone, tones stay silent on such a device.
#[cfg(target_os = "macos")]
fn output_waits_for_microphone() -> bool {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    crate::desktop::onboarding::microphone_state()
        == crate::desktop::onboarding::PermissionState::NeedsRequest
        && rodio::cpal::default_host()
            .default_output_device()
            .and_then(|device| device.supported_input_configs().ok())
            .is_some_and(|mut inputs| inputs.next().is_some())
}

#[cfg(not(target_os = "macos"))]
const fn output_waits_for_microphone() -> bool {
    false
}

impl FeedbackOutput<MixerDeviceSink> {
    /// Opens the output and starts its idle grace without playing anything.
    fn prepare(&mut self, now: Instant) {
        if audio_output_disabled() {
            return;
        }
        let opening = Instant::now();
        self.drop_failed(now);
        let cold = self.sink.is_none();
        if cold && output_waits_for_microphone() {
            return;
        }
        let route = crate::audio::output_route_generation();
        if let Err(error) = self.open_for_tone(now, route, open_output) {
            tracing::warn!(%error, "recording audio output unavailable; retrying");
        }
        if cold && self.sink.is_some() {
            tracing::info!(
                open_ms = opening.elapsed().as_millis(),
                "opened feedback output"
            );
        }
        self.mark_playing(Instant::now(), Duration::ZERO);
    }

    /// Plays a sound, opening the output first if needed. Returns whether it
    /// reached the mixer.
    fn play(&mut self, sound: impl Source + Send + 'static, tone: impl std::fmt::Debug) -> bool {
        self.prepare(Instant::now());
        // Opening may have been slow; recheck the latest preference before
        // retaining the output or playing the queued sound.
        let Some(level) = feedback_volume() else {
            self.release_when_idle(false, Instant::now());
            return false;
        };
        self.add(sound.amplify(level), tone)
    }

    fn add(&mut self, sound: impl Source + Send + 'static, tone: impl std::fmt::Debug) -> bool {
        let Some(opened) = self.sink.as_ref() else {
            return false;
        };
        let duration = sound.total_duration().unwrap_or(Duration::ZERO);
        opened.sink.mixer().add(sound);
        tracing::debug!(?tone, "playing feedback tone");
        self.mark_playing(Instant::now(), duration);
        true
    }
}

#[cfg(target_os = "macos")]
fn play_system_sound(tone: Tone) {
    if audio_output_disabled() {
        return;
    }
    let sound = match tone {
        Tone::Error => "Basso",
        _ => return,
    };
    if let Some(mut child) = spawn_system_sound(sound, volume()) {
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Starts `/System/Library/Sounds/<sound>.aiff` at the requested level. The
/// caller waits for it.
#[cfg(target_os = "macos")]
fn spawn_system_sound(sound: &str, level: f32) -> Option<std::process::Child> {
    if audio_output_disabled() {
        return None;
    }
    let volume = level.to_string();
    Command::new("/usr/bin/afplay")
        .args([
            "-v",
            &volume,
            &format!("/System/Library/Sounds/{sound}.aiff"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

/// Mixes a timed `(at_secs, Tone, percent)` timeline offline into a 48 kHz 16-bit mono
/// WAV file at `path` using the exact bundled `Sounds` without opening any
/// audio output device. Used by headless `--video` renders and tests.
pub(crate) fn mix_offline_wav(
    path: &std::path::Path,
    cues: &[(f64, Tone, u8)],
    set: SoundSet,
    gain: f32,
    duration_secs: f64,
) -> Result<()> {
    const OUT_SR: u32 = 48_000;
    let total_samples = ((duration_secs.max(0.1) * f64::from(OUT_SR)).round() as usize).max(1);
    let mut mix = vec![0.0_f32; total_samples];
    let gain = gain.clamp(0.0, 1.0);
    if gain > 0.0 && !cues.is_empty() {
        let sounds = Sounds::load()?;
        for &(at, tone, percent) in cues {
            if at < 0.0 {
                continue;
            }
            let gain = gain * f32::from(percent) / 100.0;
            let Some(buf) = sounds.get(set, tone) else {
                continue;
            };
            let src_channels = usize::from(buf.channels().get());
            let src_rate = buf.sample_rate().get();
            let raw: Vec<f32> = buf.clone().collect();
            let frames = raw.len() / src_channels.max(1);
            let start_idx = (at * f64::from(OUT_SR)).round() as usize;
            if start_idx >= total_samples {
                continue;
            }
            if src_rate == OUT_SR {
                for f in 0..frames {
                    let dst = start_idx + f;
                    if dst >= total_samples {
                        break;
                    }
                    let mut mono = 0.0_f32;
                    for ch in 0..src_channels {
                        mono += raw[f * src_channels + ch];
                    }
                    mix[dst] += (mono / src_channels as f32) * gain;
                }
            } else {
                let out_frames = ((frames as f64 * f64::from(OUT_SR) / f64::from(src_rate)).round()
                    as usize)
                    .max(1);
                for of in 0..out_frames {
                    let dst = start_idx + of;
                    if dst >= total_samples {
                        break;
                    }
                    let sf = (of as f64 * f64::from(src_rate) / f64::from(OUT_SR))
                        .min((frames.saturating_sub(1)) as f64);
                    let i0 = sf.floor() as usize;
                    let i1 = (i0 + 1).min(frames.saturating_sub(1));
                    let frac = (sf - i0 as f64) as f32;
                    let sample_at = |idx: usize| -> f32 {
                        (0..src_channels)
                            .map(|ch| raw[idx * src_channels + ch])
                            .sum::<f32>()
                            / src_channels as f32
                    };
                    let val = sample_at(i0) * (1.0 - frac) + sample_at(i1) * frac;
                    mix[dst] += val * gain;
                }
            }
        }
    }

    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: OUT_SR,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .wrap_err_with(|| format!("could not create {}", path.display()))?;
    for sample in mix {
        // Gentle tanh knee above 0.85 so overlapping tones never hard-clip.
        let a = sample.abs();
        let soft = if a <= 0.85 {
            sample
        } else {
            sample.signum() * (0.85 + 0.14 * ((a - 0.85) / 0.14).tanh())
        };
        let pcm = (soft.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
        writer
            .write_sample(pcm)
            .wrap_err("could not write WAV sample")?;
    }
    writer.finalize().wrap_err("could not finalize WAV")?;
    Ok(())
}

/// Decodes one of Hex's bundled 16-bit PCM sounds.
/// `sound` played `cents` higher: the same samples at a faster rate.
fn detune(sound: &SamplesBuffer, cents: f64) -> SamplesBuffer {
    let rate = f64::from(sound.sample_rate().get()) * 2f64.powf(cents / 1200.0);
    let rate = std::num::NonZero::new(rate.round() as u32).unwrap_or(sound.sample_rate());
    SamplesBuffer::new(sound.channels(), rate, sound.clone().collect::<Vec<_>>())
}

fn decode_wav(bytes: &'static [u8]) -> Result<SamplesBuffer> {
    let reader =
        hound::WavReader::new(Cursor::new(bytes)).wrap_err("could not decode feedback audio")?;
    let spec = reader.spec();
    let channels = std::num::NonZero::new(spec.channels)
        .ok_or_else(|| eyre!("feedback audio has no channels"))?;
    let sample_rate = std::num::NonZero::new(spec.sample_rate)
        .ok_or_else(|| eyre!("feedback audio has no sample rate"))?;
    let samples = reader
        .into_samples::<i16>()
        .map(|sample| sample.map(|sample| f32::from(sample) / f32::from(i16::MAX)))
        .collect::<Result<Vec<_>, _>>()
        .wrap_err("could not decode feedback audio")?;
    Ok(SamplesBuffer::new(channels, sample_rate, samples))
}

#[cfg(hex_capture)]
fn decode(bytes: &'static [u8]) -> Result<SamplesBuffer> {
    let decoder =
        rodio::Decoder::new(Cursor::new(bytes)).wrap_err("could not decode feedback audio")?;
    let channels = decoder.channels();
    let sample_rate = decoder.sample_rate();
    Ok(SamplesBuffer::new(
        channels,
        sample_rate,
        decoder.collect::<Vec<_>>(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    impl<S> FeedbackOutput<S> {
        fn is_open(&self) -> bool {
            self.sink.is_some()
        }
    }

    /// An opened output whose stream has not reported an error.
    fn opened<S>(sink: S) -> Opened<S> {
        Opened {
            sink,
            failed: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Every bundled sound of `set` with the longest it may run. The
    /// classic sounds keep their original lengths, Rise and fall's cancel
    /// among them.
    fn bundled(set: SoundSet) -> Vec<(&'static str, &'static [u8], Duration)> {
        let bundled = &BUNDLED_SETS[set as usize];
        let classic = set == SoundSet::Classic;
        let budget = |synthesized: u64, classic_ms: u64| {
            Duration::from_millis(if classic { classic_ms } else { synthesized })
        };
        let cancel = if set == SoundSet::RiseAndFall {
            Duration::from_millis(2_100)
        } else {
            budget(250, 2_100)
        };
        let mut sounds = vec![
            ("start", bundled.start, budget(130, 300)),
            ("stop", bundled.stop, budget(250, 450)),
            ("cancel", bundled.cancel, cancel),
        ];
        let optional = [
            ("done", bundled.done, budget(350, 0)),
            ("error", bundled.error, budget(300, 300)),
            ("onboarding success", bundled.success, budget(1_200, 0)),
        ];
        for (name, bytes, budget) in optional {
            if let Some(bytes) = bytes {
                sounds.push((name, bytes, budget));
            }
        }
        sounds
    }

    fn leading_silence(sound: SamplesBuffer) -> Duration {
        let channels = usize::from(sound.channels().get());
        let rate = sound.sample_rate().get();
        let samples = sound.collect::<Vec<f32>>();
        let first = samples
            .iter()
            .position(|sample| sample.abs() > 0.01)
            .unwrap_or(samples.len());
        Duration::from_secs_f64((first / channels) as f64 / f64::from(rate))
    }

    /// Every start sounds at once. The classic stop and cancel keep their
    /// original soft onsets, and Rise and fall plays Classic's cancel.
    #[test]
    fn bundled_sounds_are_short_and_sound_immediately() {
        for set in SoundSet::ALL {
            for (name, bytes, budget) in bundled(set) {
                let sound = decode_wav(bytes).unwrap();
                let length = sound.total_duration().unwrap();
                assert!(
                    length <= budget,
                    "{set:?} {name} runs {length:?}, over {budget:?}"
                );
                let classic_sound = match set {
                    SoundSet::Classic => name != "start",
                    SoundSet::RiseAndFall => name == "cancel",
                    _ => false,
                };
                if classic_sound {
                    continue;
                }
                let silence = leading_silence(sound);
                assert!(
                    silence <= Duration::from_millis(1),
                    "{set:?} {name} starts after {silence:?} of silence"
                );
            }
        }
    }

    #[test]
    fn every_set_but_classic_has_every_sound() {
        let classic_like = [SoundSet::Classic, SoundSet::RiseAndFall];
        for set in SoundSet::ALL {
            let bundled = &BUNDLED_SETS[set as usize];
            let own = bundled.error.is_some() && bundled.success.is_some();
            assert_eq!(own, !classic_like.contains(&set), "{set:?}");
            let done = ![SoundSet::Classic, SoundSet::Thock, SoundSet::RiseAndFall].contains(&set);
            assert_eq!(bundled.done.is_some(), done, "{set:?}");
        }
        // Rise and fall plays Soft tone's start and Classic's cancel and error.
        let rise = &BUNDLED_SETS[SoundSet::RiseAndFall as usize];
        let soft = &BUNDLED_SETS[SoundSet::Soft as usize];
        let classic = &BUNDLED_SETS[SoundSet::Classic as usize];
        assert_eq!(rise.start, soft.start);
        assert_eq!(rise.cancel, classic.cancel);
        assert_eq!(rise.error, classic.error);
        assert_ne!(rise.stop, soft.stop);
    }

    /// A release tail waits out only the audible part of the stop tone, so
    /// speech carried past the release can still grow it. Classic's file
    /// runs 428 ms, but its click is over by about 100 ms.
    #[test]
    fn stop_tones_count_only_their_audible_part() {
        for set in SoundSet::ALL {
            let stop = BUNDLED_SETS[set as usize].stop;
            let audible = audible::length(stop);
            assert!(!audible.is_zero(), "{set:?}");
            let reader = hound::WavReader::new(std::io::Cursor::new(stop)).unwrap();
            let file = Duration::from_secs_f64(
                f64::from(reader.duration()) / f64::from(reader.spec().sample_rate),
            );
            assert!(audible <= file + Duration::from_millis(10), "{set:?}");
        }
        let classic = audible::length(BUNDLED_SETS[SoundSet::Classic as usize].stop);
        assert!(
            classic <= Duration::from_millis(150),
            "Classic's stop counts as {classic:?}"
        );
    }

    /// Rise and fall is listed and plays only with its lab on; a saved
    /// choice of it plays Classic meanwhile and is kept.
    #[test]
    fn rise_and_fall_needs_its_lab() {
        for set in SoundSet::ALL {
            assert!(set.available(true), "{set:?}");
            assert_eq!(set.playing(true), set);
            let off = set != SoundSet::RiseAndFall;
            assert_eq!(set.available(false), off, "{set:?}");
            let plays = if off { set } else { SoundSet::Classic };
            assert_eq!(set.playing(false), plays);
        }
    }

    #[test]
    fn onboarding_cues_decode_stay_compact_and_respect_zero_volume_mix() {
        let sounds = Sounds::load().unwrap();
        for (style, keys, longest) in [
            (KeySoundStyle::Clack, CLACK_KEYS * 3, 100),
            (KeySoundStyle::Taptic, 6, 60),
            (KeySoundStyle::Felt, 6, 60),
            (KeySoundStyle::Soft, 6, 60),
        ] {
            for i in 0..keys {
                let buf = sounds
                    .get(
                        SoundSet::Signature,
                        Tone::Onboarding(OnboardingTone::Key(style, i)),
                    )
                    .expect("key cue present");
                assert!(buf.total_duration().unwrap() <= Duration::from_millis(longest));
            }
            assert!(
                sounds
                    .get(
                        SoundSet::Signature,
                        Tone::Onboarding(OnboardingTone::KeySpace(style))
                    )
                    .is_some()
            );
        }
        assert!(
            sounds
                .get(
                    SoundSet::Signature,
                    Tone::Onboarding(OnboardingTone::Key(KeySoundStyle::Silent, 0))
                )
                .is_none(),
            "Silent typing plays no key clacks"
        );
        for cue in [
            OnboardingTone::ShortcutDown,
            OnboardingTone::ShortcutUp,
            OnboardingTone::Hexagon,
            OnboardingTone::PanelEscape,
            OnboardingTone::PermissionTick,
            OnboardingTone::AlmostReady,
            OnboardingTone::Build(0),
            OnboardingTone::Build(1),
            OnboardingTone::Read,
            OnboardingTone::Rewind,
            OnboardingTone::Heartbeat,
            OnboardingTone::Word(0),
            OnboardingTone::Word(1),
            OnboardingTone::Word(2),
        ] {
            let buf = sounds
                .get(SoundSet::Signature, Tone::Onboarding(cue))
                .expect("onboarding cue present");
            assert!(buf.total_duration().unwrap() <= Duration::from_millis(400));
        }
        // The slow-motion and comic-hit cues, and the Messages sounds, ring
        // longer, but not for long.
        let tapbacks = Tapback::ALL.map(OnboardingTone::Tapback);
        for cue in [
            OnboardingTone::Incoming,
            OnboardingTone::Sent,
            OnboardingTone::HeartbeatSlow,
            OnboardingTone::SlowDown,
            OnboardingTone::Slam,
            OnboardingTone::Burn,
            OnboardingTone::ModeVoice,
        ]
        .iter()
        .chain(&tapbacks)
        {
            let buf = sounds
                .get(SoundSet::Signature, Tone::Onboarding(*cue))
                .expect("onboarding cue present");
            assert!(buf.total_duration().unwrap() <= Duration::from_millis(1200));
        }
        // The celebration rings longest of all.
        let triumphs = (0..TRIUMPHS).map(OnboardingTone::Triumph);
        for cue in [OnboardingTone::Confetti, OnboardingTone::Fireworks]
            .into_iter()
            .chain(triumphs)
        {
            let buf = sounds
                .get(SoundSet::Signature, Tone::Onboarding(cue))
                .expect("onboarding cue present");
            assert!(buf.total_duration().unwrap() <= Duration::from_millis(1600));
        }
        let land = sounds
            .get(
                SoundSet::Signature,
                Tone::Onboarding(OnboardingTone::Build(2)),
            )
            .expect("the logo's last note");
        assert!(land.total_duration().unwrap() <= Duration::from_millis(500));

        let k0: Vec<f32> = sounds.onboarding.felt_keys[0].clone().collect();
        let k1: Vec<f32> = sounds.onboarding.felt_keys[1].clone().collect();
        assert_ne!(k0, k1, "adjacent key clacks must differ");

        // Offline mix with gain 0.0 writes pure silence; gain 0.5 writes audible cues.
        let dir = std::env::temp_dir().join(format!(
            "hex-sfx-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let silent = dir.join("silent.wav");
        let audible = dir.join("audible.wav");
        let timeline = [
            (
                0.05,
                Tone::Onboarding(OnboardingTone::Key(KeySoundStyle::Taptic, 0)),
                100,
            ),
            (0.20, Tone::DictationStart, 100),
        ];
        mix_offline_wav(&silent, &timeline, SoundSet::Signature, 0.0, 0.5).unwrap();
        mix_offline_wav(&audible, &timeline, SoundSet::Signature, 0.5, 0.5).unwrap();
        let max_abs = |p: &std::path::Path| -> i16 {
            hound::WavReader::open(p)
                .unwrap()
                .into_samples::<i16>()
                .map(|s| s.unwrap().saturating_abs())
                .max()
                .unwrap_or(0)
        };
        assert_eq!(max_abs(&silent), 0, "volume 0 means silent");
        assert!(max_abs(&audible) > 400, "non-zero volume mixes cues");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sound_set_round_trips_by_name_and_index() {
        // The picker lists Classic first, but its stored tag is still 1.
        let expected = [
            (1, "classic"),
            (0, "signature"),
            (2, "click"),
            (3, "soft"),
            (7, "rise_and_fall"),
            (4, "wood"),
            (5, "analog"),
            (6, "thock"),
        ];
        for (set, (tag, id)) in SoundSet::ALL.into_iter().zip(expected) {
            assert_eq!(set as u8, tag);
            assert_eq!(SoundSet::decode(tag), set);
            assert_eq!(serde_json::to_value(set).unwrap(), id);
            assert_eq!(serde_json::from_value::<SoundSet>(id.into()).unwrap(), set);
        }
        assert_eq!(SoundSet::decode(u8::MAX), SoundSet::Classic);
    }

    #[test]
    fn provisional_start_sounds_after_the_chord_grace_unless_retracted() {
        let now = Instant::now();
        let observation = Duration::from_millis(250);
        let mut start = ProvisionalStart::default();
        assert_eq!(start.wait(now, observation), observation);
        assert!(!start.is_due(now + Duration::from_secs(1)));

        // A press waits out the grace, then is due.
        start.request(now);
        assert_eq!(start.wait(now, observation), CHORD_GRACE);
        assert!(!start.is_due(now + CHORD_GRACE - Duration::from_millis(1)));
        assert!(start.is_due(now + CHORD_GRACE));
        assert_eq!(
            start.wait(now + CHORD_GRACE * 2, observation),
            Duration::ZERO
        );

        // A chord inside the grace never sounds.
        start.retract();
        assert!(!start.is_due(now + CHORD_GRACE));
        assert_eq!(start.wait(now, observation), observation);

        // A chord after the tone began fades that tone, and only once.
        start.request(now);
        let (_, sounding) = Retractable::new(SamplesBuffer::new(
            std::num::NonZero::new(1).unwrap(),
            std::num::NonZero::new(48_000).unwrap(),
            vec![1.0; 10],
        ));
        start.sounding(sounding.clone());
        assert!(!start.is_due(now + CHORD_GRACE));
        start.retract();
        assert!(sounding.load(Ordering::Acquire));

        // A later press supersedes an earlier pending one; a definitive start
        // tone cancels the provisional one instead of doubling it.
        start.request(now);
        start.request(now + Duration::from_millis(10));
        assert!(!start.is_due(now + CHORD_GRACE));
        start.cancel_pending();
        assert!(!start.is_due(now + Duration::from_secs(1)));
    }

    #[test]
    fn retracted_tone_fades_out_without_a_click_or_channel_skew() {
        let rate = 48_000_u32;
        let frames = rate as usize;
        let buffer = || {
            SamplesBuffer::new(
                std::num::NonZero::new(2).unwrap(),
                std::num::NonZero::new(rate).unwrap(),
                vec![1.0; frames * 2],
            )
        };
        let (untouched, _) = Retractable::new(buffer());
        assert_eq!(untouched.count(), frames * 2);

        let (mut sound, retracted) = Retractable::new(buffer());
        for _ in 0..101 {
            assert_eq!(sound.next(), Some(1.0));
        }
        // Retracting mid-frame finishes that frame at full gain first.
        retracted.store(true, Ordering::Release);
        assert_eq!(sound.next(), Some(1.0));
        let rest = sound.collect::<Vec<_>>();
        let fade_frames = (RETRACT_FADE.as_secs_f32() * rate as f32) as usize;
        assert_eq!(rest.len() % 2, 0, "the fade ends on a frame boundary");
        assert!(rest.len().abs_diff(fade_frames * 2) <= 4, "{}", rest.len());
        for frame in rest.chunks(2) {
            assert_eq!(frame[0], frame[1]);
        }
        assert!(rest.windows(2).all(|pair| pair[1] <= pair[0]));
        assert!(rest[0] < 1.0 && *rest.last().unwrap() < 0.01);
    }

    #[test]
    fn timed_out_admission_still_publishes_a_usable_player() {
        let player = OnceLock::new();
        let (sender, receiver) = mpsc::sync_channel(8);
        let (ready, waiting) = mpsc::sync_channel(1);
        assert!(admission_error(waiting.recv_timeout(Duration::ZERO)).is_err());
        drop(waiting);
        publish_player(&player, sender, ready, Ok(()));
        enqueue(player.get(), Request::Play(Tone::DictationStart, 100));
        assert_eq!(
            receiver.try_recv().unwrap(),
            Request::Play(Tone::DictationStart, 100)
        );
    }

    #[test]
    fn output_opens_for_a_tone_and_releases_after_the_idle_grace() {
        use std::cell::Cell;
        struct Sink<'a>(&'a Cell<usize>);
        impl Drop for Sink<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        let live = Cell::new(0);
        let opens = Cell::new(0);
        let open = || {
            live.set(live.get() + 1);
            opens.set(opens.get() + 1);
            Ok(opened(Sink(&live)))
        };
        let mut output = FeedbackOutput::new();
        let now = Instant::now();
        let tone = Duration::from_secs(1);

        // Idle observation without a tone never opens the device.
        output.release_when_idle(true, now);
        assert_eq!(opens.get(), 0);

        output.open_for_tone(now, 0, open).unwrap();
        output.mark_playing(now, tone);
        output.open_for_tone(now, 0, open).unwrap();
        assert_eq!((opens.get(), live.get()), (1, 1));

        // Retained while playing and through the grace, released afterwards.
        output.release_when_idle(true, now + tone);
        output.release_when_idle(true, now + tone + IDLE_RELEASE_GRACE / 2);
        assert!(output.is_open());
        output.release_when_idle(true, now + tone + IDLE_RELEASE_GRACE);
        assert!(!output.is_open());
        assert_eq!(live.get(), 0);

        // The next tone reopens immediately, without a failure backoff.
        let later = now + tone + IDLE_RELEASE_GRACE;
        output.open_for_tone(later, 0, open).unwrap();
        assert_eq!((opens.get(), live.get()), (2, 1));

        // Turning sounds off releases even while a tone is nominally playing.
        output.mark_playing(later, tone);
        output.release_when_idle(false, later);
        assert!(!output.is_open());
        drop(output);
        assert_eq!(live.get(), 0);
    }

    /// Only an output that became unavailable or invalid drops the sink. A
    /// glitch on a stream that keeps running must not, and neither must the
    /// macOS default-output `DeviceChanged` that cpal reports after the unit
    /// has already rerouted.
    #[test]
    fn only_an_unavailable_output_is_a_fatal_stream_error() {
        use rodio::cpal::ErrorKind;
        assert!(!stream_error_is_fatal(ErrorKind::Xrun));
        assert!(!stream_error_is_fatal(ErrorKind::DeviceChanged));
        assert!(stream_error_is_fatal(ErrorKind::DeviceNotAvailable));
    }

    /// A stream error is recorded in its sink's own flag; the worker drops
    /// that sink, logs once, and the next tone opens a fresh one instead of
    /// feeding a dead stream.
    #[test]
    fn an_errored_sink_is_dropped_and_reopened_on_the_next_tone() {
        use std::cell::{Cell, RefCell};
        struct Sink<'a>(&'a Cell<usize>);
        impl Drop for Sink<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        let live = Cell::new(0);
        let opens = Cell::new(0);
        let flags: RefCell<Vec<Arc<AtomicBool>>> = RefCell::new(Vec::new());
        let open = || {
            live.set(live.get() + 1);
            opens.set(opens.get() + 1);
            let failed = Arc::new(AtomicBool::new(false));
            flags.borrow_mut().push(failed.clone());
            Ok(Opened {
                sink: Sink(&live),
                failed,
            })
        };
        let mut output = FeedbackOutput::new();
        let now = Instant::now();
        output.open_for_tone(now, 0, open).unwrap();
        assert_eq!((opens.get(), live.get()), (1, 1));

        // The audio callback set the open sink's flag. A tone arriving before
        // the next idle observation drops that sink and reopens at once.
        flags.borrow()[0].store(true, Ordering::Release);
        output.open_for_tone(now, 0, open).unwrap();
        assert_eq!((opens.get(), live.get()), (2, 1));
        assert_eq!(output.playing_until, None);
        assert!(
            !flags.borrow()[0].load(Ordering::Acquire),
            "the dropped sink's flag is cleared"
        );

        // A stale error from the dropped sink cannot close the newer one.
        output.mark_playing(now, Duration::from_secs(1));
        flags.borrow()[0].store(true, Ordering::Release);
        output.release_when_idle(true, now);
        assert!(output.is_open());

        // The new sink's own error is noticed on the next idle observation,
        // even without a tone.
        flags.borrow()[1].store(true, Ordering::Release);
        output.release_when_idle(true, now);
        assert!(!output.is_open());
        assert_eq!(live.get(), 0);

        // The next tone opens again.
        output.open_for_tone(now, 0, open).unwrap();
        assert_eq!((opens.get(), live.get()), (3, 1));
    }

    #[test]
    fn overlapping_tones_extend_playback_instead_of_truncating_it() {
        let mut output = FeedbackOutput::new();
        let now = Instant::now();
        output.open_for_tone(now, 0, || Ok(opened(()))).unwrap();
        output.mark_playing(now, Duration::from_secs(2));
        output.mark_playing(now + Duration::from_millis(300), Duration::from_secs(1));
        assert_eq!(output.playing_until, Some(now + Duration::from_secs(2)));

        output.release_when_idle(true, now + Duration::from_secs(1) + IDLE_RELEASE_GRACE);
        assert!(output.is_open());
        output.release_when_idle(true, now + Duration::from_secs(2) + IDLE_RELEASE_GRACE);
        assert!(!output.is_open());
    }

    #[test]
    fn failed_output_initialization_retries_with_a_bounded_backoff() {
        let mut output = FeedbackOutput::new();
        let now = Instant::now();
        assert!(
            output
                .open_for_tone(now, 0, || Err(eyre!("device unavailable")))
                .is_err()
        );
        output
            .open_for_tone(now + Duration::from_secs(1), 0, || -> Result<Opened<()>> {
                panic!("must not spin on device failure")
            })
            .unwrap();
        assert!(!output.is_open());
        output
            .open_for_tone(now + OPEN_RETRY_BACKOFF, 0, || Ok(opened(())))
            .unwrap();
        assert!(output.is_open());
    }

    /// Unplugging the default output leaves a warm stream feeding a dead
    /// device. A route change drops it and the next tone opens the current
    /// default at once, even inside a failure backoff.
    #[test]
    fn a_route_change_reopens_the_output_on_the_current_default() {
        use std::cell::Cell;
        let opens = Cell::new(0_u32);
        let open = || {
            opens.set(opens.get() + 1);
            Ok(opened(opens.get()))
        };
        let opened_sink =
            |output: &FeedbackOutput<u32>| output.sink.as_ref().map(|opened| opened.sink);
        let mut output = FeedbackOutput::new();
        let now = Instant::now();
        output.open_for_tone(now, 0, open).unwrap();
        output.open_for_tone(now, 0, open).unwrap();
        assert_eq!(opened_sink(&output), Some(1));

        // The default output went away: the old stream is dropped and the
        // new default opens for the next tone.
        output.open_for_tone(now, 1, open).unwrap();
        assert_eq!(opened_sink(&output), Some(2));

        // A failed reopen backs off, but a later route change retries at once.
        assert!(
            output
                .open_for_tone(now, 2, || Err(eyre!("device unavailable")))
                .is_err()
        );
        assert!(!output.is_open());
        output
            .open_for_tone(now + Duration::from_millis(10), 3, open)
            .unwrap();
        assert_eq!(opened_sink(&output), Some(3));
    }

    #[test]
    #[ignore = "opens the native default output and inspects pmset assertions"]
    #[cfg(target_os = "macos")]
    fn native_output_release_clears_the_idle_sleep_assertion() {
        fn assertion_for_this_process() -> bool {
            let output = Command::new("/usr/bin/pmset")
                .args(["-g", "assertions"])
                .output()
                .unwrap();
            let report = String::from_utf8_lossy(&output.stdout);
            let marker = format!("Created for PID: {}", std::process::id());
            report
                .split("PreventUserIdleSystemSleep")
                .skip(1)
                .any(|section| section.lines().take(3).any(|line| line.contains(&marker)))
        }

        let mut sink = DeviceSinkBuilder::open_default_sink().unwrap();
        sink.log_on_drop(false);
        thread::sleep(Duration::from_millis(500));
        assert!(
            assertion_for_this_process(),
            "an open output should hold the coreaudiod sleep assertion"
        );
        drop(sink);
        let released = (0..20).any(|_| {
            thread::sleep(Duration::from_millis(250));
            !assertion_for_this_process()
        });
        assert!(released, "releasing the output should clear the assertion");
    }

    /// Times the default output's tone path without recording it: from the
    /// request to the mixer's first pull of the tone, plus one output buffer
    /// until that sample is presented. Route the default output to a virtual
    /// device first so nothing sounds aloud.
    #[test]
    #[ignore = "opens the native default output; route it to a silent device or set HEX_TONE_MUTED"]
    fn native_start_tone_path_latency() {
        use std::sync::Mutex;

        struct Probe<S> {
            inner: S,
            pulled: Arc<Mutex<Option<Instant>>>,
        }
        impl<S: Source> Iterator for Probe<S> {
            type Item = rodio::Sample;
            fn next(&mut self) -> Option<Self::Item> {
                self.pulled.lock().unwrap().get_or_insert_with(Instant::now);
                self.inner.next()
            }
        }
        impl<S: Source> Source for Probe<S> {
            fn current_span_len(&self) -> Option<usize> {
                None
            }
            fn channels(&self) -> rodio::ChannelCount {
                self.inner.channels()
            }
            fn sample_rate(&self) -> rodio::SampleRate {
                self.inner.sample_rate()
            }
            fn total_duration(&self) -> Option<Duration> {
                self.inner.total_duration()
            }
        }

        // A muted probe times a real speaker path without sounding.
        let gain = if std::env::var_os("HEX_TONE_MUTED").is_some() {
            0.0
        } else {
            1.0
        };
        let device =
            rodio::cpal::traits::HostTrait::default_output_device(&rodio::cpal::default_host())
                .and_then(|device| rodio::DeviceTrait::description(&device).ok())
                .map(|description| description.name().to_owned());
        eprintln!("default output: {device:?}");
        let start = decode_wav(BUNDLED_SETS[SoundSet::Signature as usize].start).unwrap();
        let open = || open_output_device().unwrap();
        let measure = |sink: &mut Option<Opened<MixerDeviceSink>>, label: &str| {
            let requested = Instant::now();
            let sink = sink.get_or_insert_with(open);
            let opened = requested.elapsed();
            let config = sink.sink.config();
            let buffer = match config.buffer_size() {
                BufferSize::Fixed(frames) => Duration::from_secs_f64(
                    f64::from(*frames) / f64::from(config.sample_rate().get()),
                ),
                BufferSize::Default => Duration::ZERO,
            };
            let pulled = Arc::new(Mutex::new(None));
            sink.sink.mixer().add(
                Probe {
                    inner: start.clone(),
                    pulled: pulled.clone(),
                }
                .amplify(gain),
            );
            while pulled.lock().unwrap().is_none() {
                thread::sleep(Duration::from_micros(200));
            }
            let pulled = pulled.lock().unwrap().unwrap();
            let latency = pulled - requested + buffer;
            eprintln!(
                "{label}: open {} ms, buffer {} ms, presented ~{} ms after request",
                opened.as_millis(),
                buffer.as_millis(),
                latency.as_millis()
            );
            thread::sleep(Duration::from_millis(1_200));
            latency
        };
        let mut sink = None;
        let cold = measure(&mut sink, "cold");
        let warm: Vec<_> = (0..5)
            .map(|_| measure(&mut sink, "warm").as_millis())
            .collect();
        eprintln!(
            "current path: cold {} ms, warm {warm:?} ms",
            cold.as_millis()
        );
    }

    #[test]
    fn bundled_sounds_decode_without_an_audio_device() {
        let sounds = Sounds::load().unwrap();
        for set in SoundSet::ALL {
            for (name, bytes, _) in bundled(set) {
                let mut sound = decode_wav(bytes).unwrap();
                assert!(
                    sound.total_duration().unwrap() > Duration::ZERO,
                    "{set:?} {name}"
                );
                assert!(sound.any(|sample| sample.abs() > 0.0), "{set:?} {name}");
            }
            // Every set plays onboarding success; Classic's is its stop sound.
            assert!(
                sounds.get(set, Tone::OnboardingSuccess).is_some(),
                "{set:?}"
            );
        }
        assert!(
            sounds
                .get(SoundSet::Signature, Tone::DictationDone)
                .is_some()
        );
        assert!(sounds.get(SoundSet::Classic, Tone::DictationDone).is_none());
        assert!(std::ptr::eq(
            sounds
                .get(SoundSet::Classic, Tone::OnboardingSuccess)
                .unwrap(),
            sounds.get(SoundSet::Classic, Tone::DictationStop).unwrap()
        ));
    }

    #[test]
    fn done_plays_only_after_a_slow_paste() {
        let stop = Instant::now();
        assert!(!done_is_late(Some(stop), stop + Duration::from_millis(300)));
        assert!(!done_is_late(
            Some(stop),
            stop + DONE_MIN_AFTER_STOP - Duration::from_millis(1)
        ));
        assert!(done_is_late(Some(stop), stop + DONE_MIN_AFTER_STOP));
        assert!(done_is_late(None, stop));
    }

    /// A dictation pasted while its stop tone still waits on the output gets
    /// the stop tone alone, so done never sounds before stop.
    #[test]
    fn done_never_plays_before_a_delayed_stop_tone() {
        let stop = Instant::now();
        assert!(done_plays(0, None, stop));
        assert!(done_plays(0, Some(stop), stop + DONE_MIN_AFTER_STOP));
        assert!(!done_plays(1, None, stop));
        assert!(!done_plays(1, Some(stop), stop + DONE_MIN_AFTER_STOP));
        assert!(!done_plays(2, None, stop));

        // The count ends whether the deferred stop plays or is dropped uncalled.
        let pending = PendingStops::new();
        let played = AtomicBool::new(false);
        pending.defer(|| played.store(true, Ordering::Release))();
        assert!(played.load(Ordering::Acquire));
        assert_eq!(pending.get(), 0);

        let uncalled = pending.defer(|| panic!("must not play"));
        assert_eq!(pending.get(), 1);
        drop(uncalled);
        assert_eq!(pending.get(), 0);
    }

    /// A dictation audition plays start, stop and done at their moments,
    /// each finished before the next.
    #[test]
    fn auditions_play_each_sound_at_its_moment() {
        let sounds = Sounds::load().unwrap();
        for set in SoundSet::ALL {
            let dictation = sounds.audition(set, Audition::Dictation);
            let cues: Vec<_> = dictation.iter().map(|&(_, at, cue)| (cue, at)).collect();
            let expected: Vec<_> = DICTATION_CUES
                .into_iter()
                .filter(|&(cue, _)| set.has(cue))
                .collect();
            assert_eq!(cues, expected, "{set:?}");
            for pair in dictation.windows(2) {
                let ends = pair[0].1 + pair[0].0.total_duration().unwrap();
                assert!(ends < pair[1].1, "{set:?} {:?} overlaps", pair[0].2);
            }
            assert!(Audition::Dictation.length() > DICTATION_CUES[2].1);
        }
        assert!(!SoundSet::Classic.has(Cue::Done));
    }

    #[test]
    fn picker_previews_render_at_the_default_only_while_off() {
        let sounds = Sounds::load().unwrap();
        let mut audition = Auditioning::default();
        let set = SoundSet::Signature;
        let what = Audition::Dictation;
        let render = |audition: &mut Auditioning, level| {
            let mut peaks = Vec::new();
            audition.play(&sounds, set, what, level, |cue, source| {
                peaks.push((cue, source.map(f32::abs).fold(0.0, f32::max)));
            });
            peaks
        };
        let off = render(&mut audition, None);
        let now = Instant::now();
        assert!(audition.keep_output(false, now + OBSERVATION_INTERVAL));
        assert!(!audition.keep_output(false, now + what.length()));
        assert_eq!(off.len(), what.cues().len());
        assert!(off.iter().all(|(_, peak)| *peak > 0.0));
        assert_eq!(render(&mut audition, Some(DEFAULT_VOLUME)), off);
        for ((cue, quiet), (expected, peak)) in render(&mut audition, Some(DEFAULT_VOLUME / 4.0))
            .into_iter()
            .zip(off)
        {
            assert_eq!((cue, quiet), (expected, peak / 4.0));
        }
        // Turning ordinary feedback off releases even a sounding output.
        assert!(!audition.keep_output(false, now));
    }

    /// Stopping fades every sound of the audition, even one still waiting
    /// out its delay, and the next audition starts unstopped.
    #[test]
    fn stopping_an_audition_fades_all_of_it() {
        let mut audition = Auditioning::default();
        let stopped = audition.begin();
        let sound = || {
            SamplesBuffer::new(
                std::num::NonZero::new(1).unwrap(),
                std::num::NonZero::new(48_000).unwrap(),
                vec![1.0; 48_000],
            )
        };
        let (now, _) = Retractable::with_flag(sound(), stopped.clone());
        let (later, _) =
            Retractable::with_flag(sound().delay(Duration::from_secs(1)), stopped.clone());
        audition.stop();
        let fade = (RETRACT_FADE.as_secs_f32() * 48_000.0) as usize;
        assert!(now.count() <= fade + 2);
        assert!(later.count() <= fade + 2);
        assert!(!audition.begin().load(Ordering::Acquire));
    }

    #[test]
    fn feedback_admission_never_waits_for_playback() {
        let (sender, receiver) = mpsc::sync_channel(2);
        enqueue(Some(&sender), Request::ProvisionalStart);
        enqueue(Some(&sender), Request::RetractStart);
        enqueue(Some(&sender), Request::Play(Tone::DictationStop, 100));
        assert_eq!(receiver.try_recv().unwrap(), Request::ProvisionalStart);
        assert_eq!(receiver.try_recv().unwrap(), Request::RetractStart);
        assert!(receiver.try_recv().is_err());
        drop(receiver);
        enqueue(Some(&sender), Request::Play(Tone::DictationStop, 100));
        enqueue(None, Request::ProvisionalStart);
    }

    #[test]
    fn timeout_and_loader_exit_report_distinct_errors() {
        // A silent channel models a loader still warming the audio stack; a
        // dropped one models a loader that exited before loading.
        assert_eq!(
            admission_error(Err(mpsc::RecvTimeoutError::Timeout))
                .unwrap_err()
                .to_string(),
            "timed out preloading feedback audio"
        );
        assert_eq!(
            admission_error(Err(mpsc::RecvTimeoutError::Disconnected))
                .unwrap_err()
                .to_string(),
            "feedback audio loader exited before initializing"
        );

        // Real channels exercise the same admission wait the loader drives.
        let (slow_sender, slow_receiver) = mpsc::sync_channel::<Result<()>>(1);
        assert!(admission_error(slow_receiver.recv_timeout(Duration::ZERO)).is_err());
        drop(slow_sender);

        let (done_sender, done_receiver) = mpsc::sync_channel::<Result<()>>(1);
        done_sender.send(Ok(())).unwrap();
        assert!(admission_error(done_receiver.recv_timeout(Duration::ZERO)).is_ok());

        let (failed_sender, failed_receiver) = mpsc::sync_channel::<Result<()>>(1);
        failed_sender
            .send(Err(eyre!("could not open the audio output")))
            .unwrap();
        assert_eq!(
            admission_error(failed_receiver.recv_timeout(Duration::ZERO))
                .unwrap_err()
                .to_string(),
            "could not open the audio output"
        );
    }

    #[test]
    fn playback_and_system_sounds_are_silent_no_ops_in_tests() {
        assert!(audio_output_disabled());
        preload().unwrap();
        assert!(
            DICTATION_PLAYER.get().is_none(),
            "preload never starts the audio worker under #[cfg(test)]"
        );
        assert!(
            open_output().is_err(),
            "open_output never opens an audio device under #[cfg(test)]"
        );

        let mut output = FeedbackOutput::<MixerDeviceSink>::new();
        output.prepare(Instant::now());
        assert!(!output.is_open());

        set_enabled(true);
        set_volume(1.0);
        set_sound_set(SoundSet::Classic);
        *LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()) = None;

        play(Tone::Error);
        play(Tone::DictationStart);
        play_at(
            Tone::Onboarding(OnboardingTone::Key(KeySoundStyle::Clack, 0)),
            80,
        );
        audition(SoundSet::Signature, Audition::Dictation);
        stop_audition();
        play_provisional_start();
        retract_start();
        prepare();
        play(Tone::DictationStop);
        assert!(
            LAST_STOP
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some(),
            "in-memory stop timing updates still run while audio output is disabled"
        );
        assert!(DICTATION_PLAYER.get().is_none());

        #[cfg(target_os = "macos")]
        {
            play_system_sound(Tone::Error);
            assert!(
                spawn_system_sound("Basso", 1.0).is_none(),
                "spawn_system_sound never spawns afplay under #[cfg(test)]"
            );
        }

        *LAST_STOP.lock().unwrap_or_else(|e| e.into_inner()) = None;
        set_volume(DEFAULT_VOLUME);
        set_sound_set(SoundSet::default());
    }
}
