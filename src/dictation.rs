#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod apple_cleanup;
#[allow(dead_code)]
pub(crate) mod attachment;
#[cfg(target_os = "macos")]
pub(crate) mod audio;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod browser_page;
pub(crate) mod cancel_confirm;
pub(crate) mod caret_prompt;
pub(crate) mod caret_text;
pub(crate) mod cleanup;
pub(crate) mod clipboard_phrase;
#[cfg(target_os = "macos")]
pub(crate) mod config;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
pub(crate) mod context;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod correction_pairs;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod correction_terms;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod correction_watch;
#[cfg(target_os = "macos")]
pub(crate) mod diagnostics;
pub(crate) mod english_casing;
#[cfg(target_os = "macos")]
mod environment;
pub(crate) mod filler_words;
pub(crate) mod indicator;
pub(crate) mod italian_cleanup;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod listener_wake;
pub(crate) mod live_text;
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) mod modes;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod neutral_voice;
mod numbers;
pub(crate) mod ocr;
pub(crate) mod ocr_capture;
mod opening_head;
pub(crate) mod paste_last;
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) mod paste_target;
#[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
pub(crate) mod processor;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod prompt_rewrite;
mod release_tail;
pub(crate) mod repeats;
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
pub(crate) mod screen_vocabulary;
pub(crate) mod service;
pub(crate) mod short_terms;
pub(crate) mod signature;
pub(crate) mod sound_alike;
pub(crate) mod spoken_formatting;
pub(crate) mod spoken_symbols;
pub(crate) mod stop_phrase;
mod streaming_resampler;
pub(crate) mod style;
pub(crate) mod tech_words;
pub(crate) mod text_replacements;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) mod vocabulary;
pub(crate) mod voice_prompt;
pub(crate) mod yolo_mode;

use std::collections::VecDeque;
#[cfg(target_os = "macos")]
use std::sync::mpsc;
use std::time::Duration;

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler, WindowFunction};

use crate::audio::CaptureInstant;
use crate::transcription::engine::{LiveStream, Partial, PauseChunks, TranscriptionEngine};

#[cfg(any(target_os = "macos", test))]
pub use release_tail::ReleaseTail;
#[cfg(not(target_os = "macos"))]
pub use release_tail::ReleaseWait;
use release_tail::VoiceTrack;
pub use streaming_resampler::StreamingResampler;

#[cfg(target_os = "macos")]
use crate::audio::recording_environment::RecordingEnvironmentController;
#[cfg(target_os = "macos")]
use environment::RecordingEnvironmentState;

const TIMELINE_BUFFER_DURATION: Duration = Duration::from_secs(10);
/// Upper bound on warm-ring retention when an old pending input timestamp
/// (such as a `CaptureInstant::ZERO` sentinel or a stalled consumer) sits in
/// `pending_input`, preventing unbounded audio ring growth.
const MAX_TIMELINE_BUFFER_DURATION: Duration = Duration::from_secs(60);
const PRE_ROLL_DURATION: Duration = Duration::from_millis(450);

/// How much audio a shortcut capture keeps from before its press. Muting,
/// pausing, or lowering other audio while dictating takes effect only after
/// the press, so the audio before it holds whatever was playing (#1309,
/// #1468): those captures keep none. Doing nothing keeps
/// [`PRE_ROLL_DURATION`].
pub fn hotkey_pre_roll(behavior: crate::app_settings::RecordingAudioBehavior) -> Duration {
    use crate::app_settings::RecordingAudioBehavior::{DoNothing, Duck, Mute, PauseMedia};
    match behavior {
        Mute | PauseMedia | Duck => Duration::ZERO,
        DoNothing => PRE_ROLL_DURATION,
    }
}
/// What started a dictation, and so how its transcript is handled: the
/// dictation shortcut and a local API client dictate normally, Dictate
/// without processing skips Output, and Labs › Terminal paste always pastes
/// with Ctrl+Shift+V. Only the Windows and Linux listeners use it.
#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DictationFlavour {
    #[default]
    Normal,
    /// Dictate without processing: the transcript is pasted as heard.
    Raw,
    /// Labs › Terminal paste shortcut: processed like a normal dictation,
    /// but pasted with Ctrl+Shift+V whatever Terminal paste says.
    TerminalPaste,
    /// Labs › Second dictation shortcut: another key that dictates exactly
    /// like the dictation shortcut. It is its own owner, so neither
    /// shortcut finishes or double-taps the other's capture.
    Second,
}

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
impl DictationFlavour {
    /// Whether Output's steps are skipped and History says Raw.
    pub fn raw(self) -> bool {
        self == Self::Raw
    }

    /// Whether this paste always sends Ctrl+Shift+V.
    pub fn terminal_paste(self) -> bool {
        self == Self::TerminalPaste
    }

    /// Whether the plain dictation shortcut owns the capture.
    pub fn normal(self) -> bool {
        self == Self::Normal
    }
}

pub const MINIMUM_HOLD_DURATION: Duration = Duration::from_millis(300);
/// A second press of the shortcut this soon after the first's release is a
/// double tap. Equal to the hold threshold today, but its own setting.
pub const DOUBLE_TAP_WINDOW: Duration = Duration::from_millis(300);
/// How long a modifier-only shortcut is held before a key or button joining it
/// is meant for the app in front rather than a chord (Labs › Hold through
/// other keys). Shared by macOS and Windows.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const HOLD_THROUGH_KEYS_AFTER: Duration = Duration::from_secs(1);

/// Whether a key or button joining a held modifier-only capture passes through
/// to the app in front instead of discarding it (Labs › Hold through other
/// keys).
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn holds_through_joining_keys(enabled: bool, toggle: bool, held_for: Duration) -> bool {
    enabled && !toggle && held_for >= HOLD_THROUGH_KEYS_AFTER
}
/// Base audio kept after a shortcut release that finishes a capture, because a
/// release often lands while the last word is still sounding.
pub const POST_RELEASE_TAIL: Duration = Duration::from_millis(200);
/// The longest a release tail grows while speech carries on past
/// [`POST_RELEASE_TAIL`] (a word still being said as the shortcut goes up).
pub const MAX_RELEASE_TAIL: Duration = Duration::from_millis(600);
/// How long past the tail itself a finish waits for the stream to deliver it.
pub(crate) const TAIL_DELIVERY_GRACE: Duration = Duration::from_millis(100);
/// A step in the microphone timeline larger than this is a gap.
pub(crate) const CHUNK_GAP_TOLERANCE: Duration = Duration::from_millis(50);
/// On macOS, gaps up to this long are filled with silence so the capture
/// keeps going; longer ones fail it. A Bluetooth stream's startup hiccup is
/// ~140 ms (#619), and a headset restarting its input as it switches into call
/// mode skips 250-285 ms (#3753).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) const MAX_PADDED_GAP: Duration = Duration::from_millis(500);
/// Speech frames in a row (20 ms each) that count as still talking: a key
/// click is far shorter.
const TAIL_SPEECH_FRAMES: usize = 5;
/// Quiet frames in a row that end a growing tail (160 ms).
const TAIL_QUIET_FRAMES: usize = 8;
/// Quiet frames a run of speech may skip over, as between syllables.
const TAIL_SPEECH_GAP_FRAMES: usize = 2;
/// How long after its own length the stop tone may still reach the
/// microphone (output and input latency).
const STOP_TONE_MARGIN: Duration = Duration::from_millis(60);
/// 20 ms frames of recent speech flags kept for the release tail.
const VOICE_HISTORY_FRAMES: usize = 150;
/// How far apart the two keys of a both-sides chord (both Options) may go
/// down and still count as one press. Karabiner-Elements' simultaneous
/// keys default to 50 ms, tuned against typing rollover on letter keys;
/// two thumbs on two modifiers don't roll during typing, so a little more
/// room costs no false presses and saves missed ones.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub const BOTH_SIDES_WINDOW: Duration = Duration::from_millis(80);
const MINIMUM_PARAKEET_DURATION: Duration = Duration::from_millis(1500);
const INITIAL_RECORDING_CAPACITY: Duration = Duration::from_secs(10);
pub(crate) const PARAKEET_SAMPLE_RATE: u32 = 16_000;
/// Hard ceiling on one continuous dictation capture (30 minutes / ~115 MB at
/// 16 kHz `f32`), so a hands-free capture left open cannot grow unboundedly.
pub const MAX_RECORDING_DURATION: Duration = Duration::from_secs(30 * 60);
pub const MAX_RECORDING_SAMPLES: usize = PARAKEET_SAMPLE_RATE as usize * 60 * 30;
/// A capture whose loudest 30 ms window reaches this level is transcribed, or
/// handed to the speech detector, because models hallucinate closing phrases
/// such as "thank you" on silence. Below it the clip's own noise floor decides
/// ([`SILENCE_RELATIVE_MARGIN_DB`]): a built-in microphone can record real
/// speech at -51 to -60 dBFS while its room noise sits 13-25 dB lower, which a
/// fixed cutoff would throw away.
const SILENCE_THRESHOLD_DBFS: f32 = -50.0;
/// How far a window must rise above the clip's own noise floor to count as
/// speech there. The speech detector still decides afterwards; this only
/// keeps quiet speech away from a premature discard.
const SILENCE_RELATIVE_MARGIN_DB: f32 = 12.0;
/// No window quieter than this counts as speech over the floor, however quiet
/// the floor is. It keeps a barely moving microphone and its dither from
/// passing as sustained speech.
const SILENCE_RELATIVE_FLOOR_DBFS: f32 = -66.0;
/// How much of the clip must carry energy above that relative threshold in
/// one contiguous run: at least 180 ms, six 30 ms windows. That rounds the
/// speech detector's own 160 ms shortest-speech rule up to whole windows.
const SILENCE_SUSTAINED: Duration = Duration::from_millis(180);
const SILENCE_WINDOW_SAMPLES: usize = 480;
/// The quietest level a window reports; digital silence and a constant offset
/// sit here rather than at negative infinity.
const SILENCE_LEVEL_FLOOR_DBFS: f32 = -120.0;
/// Live audio is handed to a capture's stream in blocks of at least this many
/// 16 kHz samples (160 ms), well under the model's chunk, to keep per-feed
/// overhead low.
const STREAM_FEED_SAMPLES: usize = 2_560;

pub enum Finish {
    Discard,
    Transcribe(DictationClip),
}

/// How the dictation shortcut controls a capture.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutMode {
    /// Hold the shortcut while speaking; release to finish.
    #[default]
    Hold,
    /// Press once to start and again to finish.
    Toggle,
}

#[cfg(test)]
impl ShortcutMode {
    pub const ALL: [Self; 2] = [Self::Hold, Self::Toggle];
}

/// Where a clip's audio came from, filled in by the audio owner so a
/// discarded clip's log line can tell a dead stream from a quiet room.
#[derive(Clone, Debug, Default)]
pub struct ClipSource {
    pub device: String,
    /// Since the stream last opened or reopened.
    pub stream_age: Option<Duration>,
    /// Since the last timeline gap or stream failure.
    pub since_discontinuity: Option<Duration>,
    /// Since the last overload CoreAudio reported without stopping the stream.
    pub since_glitch: Option<Duration>,
}

/// How the capture's audio lined up with its shortcut events.
#[derive(Clone, Copy, Debug, Default)]
struct ClipTimeline {
    source_rate: u32,
    /// How far the microphone timeline ran past the press when the capture
    /// started; negative when audio had not yet reached the press.
    press_lead_ms: Option<i64>,
    /// How far the recorded audio ran past the release when it finished.
    release_lead_ms: Option<i64>,
    /// The largest step between consecutive chunks, including steps below
    /// the gap that fails a capture.
    max_chunk_gap: Duration,
}

/// Evidence logged when a clip is discarded as near-silent.
struct SilenceEvidence {
    zero_fraction: f32,
    peak: f32,
    pre_press_dbfs: f32,
    post_press_dbfs: f32,
}

fn signed_ms(later: CaptureInstant, earlier: CaptureInstant) -> i64 {
    let nanos = i128::from(later.as_nanos()) - i128::from(earlier.as_nanos());
    (nanos / 1_000_000) as i64
}

pub struct DictationClip {
    samples: Vec<f32>,
    /// How many trailing samples were captured after the release. The stop
    /// tone sounds during them, so the silence gate ignores them.
    tail_samples: usize,
    /// How many leading samples were captured before the press.
    press_samples: usize,
    timeline: ClipTimeline,
    source: Option<Box<ClipSource>>,
    /// The live stream fed with this clip's audio during capture, if any.
    stream: Option<Box<LiveStream>>,
    /// Background pause-chunk encoder active during capture when no live
    /// stream ran, if any.
    pause_chunks: Option<Box<PauseChunks>>,
    /// Keeps background work deferring until the clip is submitted.
    #[cfg(target_os = "macos")]
    capture: Option<crate::audio::recording_environment::CaptureMarker>,
}

impl DictationClip {
    pub fn duration_ms(&self) -> u64 {
        self.samples.len() as u64 * 1_000 / u64::from(PARAKEET_SAMPLE_RATE)
    }

    /// Takes the clip's live stream; finish it with the complete clip.
    pub fn take_stream(&mut self) -> Option<LiveStream> {
        self.stream.take().map(|stream| *stream)
    }

    /// Takes the clip's background pause-chunk encoder, if one ran.
    pub fn take_pause_chunks(&mut self) -> Option<PauseChunks> {
        self.pause_chunks.take().map(|chunks| *chunks)
    }

    /// Takes the marker that defers background work; hold it until the clip
    /// is submitted.
    #[cfg(target_os = "macos")]
    pub fn take_capture_marker(
        &mut self,
    ) -> Option<crate::audio::recording_environment::CaptureMarker> {
        self.capture.take()
    }

    pub fn set_source(&mut self, source: ClipSource) {
        self.source = Some(Box::new(source));
    }

    #[cfg(test)]
    pub fn source(&self) -> Option<&ClipSource> {
        self.source.as_deref()
    }

    #[cfg(test)]
    pub fn for_test(samples: Vec<f32>) -> Self {
        Self {
            samples,
            tail_samples: 0,
            press_samples: 0,
            timeline: ClipTimeline::default(),
            source: None,
            stream: None,
            pause_chunks: None,
            #[cfg(target_os = "macos")]
            capture: None,
        }
    }

    /// The captured audio through the release (before the tail and any
    /// model padding).
    fn released(&self) -> &[f32] {
        &self.samples[..self.samples.len().saturating_sub(self.tail_samples)]
    }

    /// The loudest 30 ms window's DC-removed RMS level in dBFS, over the
    /// captured audio through the release.
    #[cfg(test)]
    fn loudest_window_dbfs(&self) -> f32 {
        loudest_window_dbfs(self.released())
    }

    fn silence_evidence(&self) -> SilenceEvidence {
        let released = self.released();
        let (pre_press, post_press) = released.split_at(self.press_samples.min(released.len()));
        let zeros = released.iter().filter(|&&sample| sample == 0.0).count();
        SilenceEvidence {
            zero_fraction: if released.is_empty() {
                1.0
            } else {
                zeros as f32 / released.len() as f32
            },
            peak: released
                .iter()
                .fold(0.0, |peak: f32, sample| peak.max(sample.abs())),
            pre_press_dbfs: loudest_window_dbfs(pre_press),
            post_press_dbfs: loudest_window_dbfs(post_press),
        }
    }

    /// Whether every sample through the release is exactly zero. A real
    /// microphone always carries some noise, so this is a stream still
    /// running but delivering digital silence (#1122), not a quiet room.
    pub fn is_digital_silence(&self) -> bool {
        let released = self.released();
        !released.is_empty() && released.iter().all(|&sample| sample == 0.0)
    }

    /// Whether the clip's live stream showed words while recording.
    fn live_text_heard_words(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|stream| stream.heard_words())
    }

    /// Whether the capture holds no speech worth transcribing: its loudest
    /// window stays below the fixed threshold with no sustained run over the
    /// clip's own noise floor, or, once the speech detector is installed, the
    /// detector finds no speech in it (a key click, the start tone, a noisy
    /// room, or a microphone turned down too far). A quiet clip that only
    /// passed the relative path also needs the detector to confirm speech;
    /// without one, it is discarded as before. A detector's "no speech" is
    /// overruled when the live stream already showed words (#4084), or when a
    /// second of the clip is voiced over a raised steady background such as a
    /// fan (#4284); a stock phrase decoded from such a clip is dropped. Such a
    /// capture is discarded quietly, with no tone or note; the log has the
    /// measured level, noise floor, relative threshold, and run length.
    pub fn is_near_silent(&self) -> bool {
        let gate = LevelGate::measure(self.released());
        let level_dbfs = gate.loudest_dbfs;
        if !gate.passes() {
            let evidence = self.silence_evidence();
            let source = self.source.as_deref();
            let ms =
                |duration: Option<Duration>| duration.map(|duration| duration.as_millis() as u64);
            let (noise_floor_dbfs, relative_threshold_dbfs) = gate.logged_levels();
            tracing::info!(
                level_dbfs,
                threshold_dbfs = SILENCE_THRESHOLD_DBFS,
                noise_floor_dbfs,
                relative_threshold_dbfs,
                sustained_ms = gate.sustained_ms(),
                audio_ms = self.duration_ms(),
                pre_press_ms = self.press_samples as u64 * 1_000 / u64::from(PARAKEET_SAMPLE_RATE),
                pre_press_dbfs = evidence.pre_press_dbfs,
                post_press_dbfs = evidence.post_press_dbfs,
                zero_fraction = evidence.zero_fraction,
                peak = evidence.peak,
                device = source.map(|source| source.device.as_str()),
                sample_rate = self.timeline.source_rate,
                press_lead_ms = self.timeline.press_lead_ms,
                release_lead_ms = self.timeline.release_lead_ms,
                max_chunk_gap_ms = self.timeline.max_chunk_gap.as_millis() as u64,
                stream_age_ms = ms(source.and_then(|source| source.stream_age)),
                since_discontinuity_ms = ms(source.and_then(|source| source.since_discontinuity)),
                since_glitch_ms = ms(source.and_then(|source| source.since_glitch)),
                "discarded near-silent dictation without transcribing it"
            );
            return true;
        }
        let released = self.samples.len().saturating_sub(self.tail_samples);
        let started = std::time::Instant::now();
        match crate::transcription::speech_detector::contains_speech(&self.samples[..released]) {
            // The detector can miss a whisper the live stream already heard
            // as words (#4084). The model's own words over audio that passed
            // the level gate outweigh its verdict; an empty final transcript
            // still ends as one.
            Some(false) if self.live_text_heard_words() => {
                tracing::info!(
                    level_dbfs,
                    speech_threshold = crate::transcription::speech_detector::THRESHOLD,
                    audio_ms = self.duration_ms(),
                    vad_ms = started.elapsed().as_millis() as u64,
                    "kept dictation the speech detector heard no speech in: its live text has words"
                );
                false
            }
            // Speech a few dB over steady background noise (#4284).
            Some(false)
                if crate::transcription::noisy_speech::keeps_clip(
                    &self.samples[..released],
                    level_dbfs,
                    started,
                ) =>
            {
                false
            }
            Some(false) => {
                let peak = self.samples[..released]
                    .iter()
                    .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
                tracing::info!(
                    level_dbfs,
                    silence_threshold_dbfs = SILENCE_THRESHOLD_DBFS,
                    peak_dbfs = 20.0 * peak.max(f32::MIN_POSITIVE).log10(),
                    speech_threshold = crate::transcription::speech_detector::THRESHOLD,
                    audio_ms = self.duration_ms(),
                    vad_ms = started.elapsed().as_millis() as u64,
                    "discarded dictation without detected speech"
                );
                true
            }
            Some(true) => {
                tracing::debug!(
                    audio_ms = self.duration_ms(),
                    vad_ms = started.elapsed().as_millis() as u64,
                    "speech detected in dictation"
                );
                false
            }
            None if !gate.reaches_fixed_threshold() => {
                let (noise_floor_dbfs, relative_threshold_dbfs) = gate.logged_levels();
                tracing::info!(
                    level_dbfs,
                    threshold_dbfs = SILENCE_THRESHOLD_DBFS,
                    noise_floor_dbfs,
                    relative_threshold_dbfs,
                    sustained_ms = gate.sustained_ms(),
                    audio_ms = self.duration_ms(),
                    "discarded quiet dictation: no speech detector to confirm it"
                );
                true
            }
            None => false,
        }
    }

    #[cfg(test)]
    pub fn into_parakeet_samples(self) -> Vec<f32> {
        let mut samples = self.samples;
        pad_for_parakeet(&mut samples);
        samples
    }

    pub fn into_transcription_samples(self) -> Vec<f32> {
        self.samples
    }

    /// A cancel keeps neither warm pre-roll nor a live stream that may have
    /// heard beyond the physical key event. Never hand it to normal output.
    #[cfg(all(target_os = "macos", hex_capture))]
    fn into_cancel_samples(mut self) -> Vec<f32> {
        self.samples
            .truncate(self.samples.len().saturating_sub(self.tail_samples));
        self.samples
            .drain(..self.press_samples.min(self.samples.len()));
        self.samples
    }
}

/// The level gate over one release: the fixed cutoff is met outright, or the
/// clip carries a contiguous run of sustained energy above its own noise
/// floor to be worth the speech detector's attention.
#[derive(Clone, Copy, Debug)]
struct LevelGate {
    /// The loudest 30 ms window's DC-removed RMS level.
    loudest_dbfs: f32,
    /// The clip's own noise floor: its 10th-percentile window level, ignoring
    /// windows at the level floor. `None` when every window sits there.
    noise_floor_dbfs: Option<f32>,
    /// The level a window must reach to count as speech over that floor.
    relative_threshold_dbfs: Option<f32>,
    /// The longest run of windows at `relative_threshold_dbfs`. One quiet
    /// window between loud ones is bridged but doesn't count toward its
    /// length; two in a row end the run.
    sustained_run_windows: usize,
}

/// One 30 ms window in milliseconds at 16 kHz.
fn silence_window_ms() -> u64 {
    SILENCE_WINDOW_SAMPLES as u64 * 1_000 / u64::from(PARAKEET_SAMPLE_RATE)
}

impl LevelGate {
    /// How many 30 ms windows [`SILENCE_SUSTAINED`] spans: six, 180 ms.
    fn sustained_windows_needed() -> usize {
        (SILENCE_SUSTAINED.as_millis() as u64).div_ceil(silence_window_ms()) as usize
    }

    fn measure(samples: &[f32]) -> Self {
        let levels: Vec<f32> = window_levels_dbfs(samples).collect();
        let loudest_dbfs = levels
            .iter()
            .copied()
            .fold(SILENCE_LEVEL_FLOOR_DBFS, f32::max);
        let noise_floor_dbfs = noise_floor_dbfs(&levels);
        let relative_threshold_dbfs = noise_floor_dbfs
            .map(|floor| (floor + SILENCE_RELATIVE_MARGIN_DB).max(SILENCE_RELATIVE_FLOOR_DBFS));
        let sustained_run_windows =
            relative_threshold_dbfs.map_or(0, |threshold| longest_run_windows(&levels, threshold));
        Self {
            loudest_dbfs,
            noise_floor_dbfs,
            relative_threshold_dbfs,
            sustained_run_windows,
        }
    }

    /// Whether the clip meets the fixed cutoff, so it needs no detector to be
    /// transcribed.
    fn reaches_fixed_threshold(&self) -> bool {
        self.loudest_dbfs >= SILENCE_THRESHOLD_DBFS
    }

    fn passes(&self) -> bool {
        self.reaches_fixed_threshold()
            || self.sustained_run_windows >= Self::sustained_windows_needed()
    }

    /// The longest run's above-threshold span in milliseconds.
    fn sustained_ms(&self) -> u64 {
        self.sustained_run_windows as u64 * silence_window_ms()
    }

    /// The floor and relative threshold as plain numbers for logs. With no
    /// noise floor (only digital silence or a constant offset), both report
    /// the level floor.
    fn logged_levels(&self) -> (f32, f32) {
        (
            self.noise_floor_dbfs.unwrap_or(SILENCE_LEVEL_FLOOR_DBFS),
            self.relative_threshold_dbfs
                .unwrap_or(SILENCE_LEVEL_FLOOR_DBFS),
        )
    }
}

/// The most above-threshold windows in one contiguous run. A single quiet
/// window between loud ones is bridged but not counted; two in a row end the
/// run, and leading quiet windows don't consume the bridge.
fn longest_run_windows(levels: &[f32], threshold: f32) -> usize {
    let (mut run, mut longest, mut bridged) = (0, 0, false);
    for &level in levels {
        if level >= threshold {
            run += 1;
            longest = longest.max(run);
            bridged = false;
        } else if run == 0 {
            // A leading quiet window doesn't consume the next gap's bridge.
            bridged = false;
        } else if bridged {
            // Two quiet windows in a row end the run.
            run = 0;
            bridged = false;
        } else {
            bridged = true;
        }
    }
    longest
}

/// The 10th-percentile 30 ms window level, the clip's own noise floor.
/// Windows at the level floor (digital silence or a constant offset, such as a
/// device warming up) don't define a floor, so audio with no other windows has
/// none.
fn noise_floor_dbfs(levels: &[f32]) -> Option<f32> {
    let mut audible: Vec<f32> = levels
        .iter()
        .copied()
        .filter(|&level| level > SILENCE_LEVEL_FLOOR_DBFS)
        .collect();
    if audible.is_empty() {
        return None;
    }
    audible.sort_by(f32::total_cmp);
    Some(audible[(audible.len() - 1) / 10])
}

/// The DC-removed RMS level of each 30 ms window of 16 kHz `samples`; a short
/// final window is measured on the samples it has.
fn window_levels_dbfs(samples: &[f32]) -> impl Iterator<Item = f32> + '_ {
    samples.chunks(SILENCE_WINDOW_SAMPLES).map(|window| {
        let count = window.len() as f64;
        let mean = window.iter().map(|&sample| f64::from(sample)).sum::<f64>() / count;
        let variance = window
            .iter()
            .map(|&sample| (f64::from(sample) - mean).powi(2))
            .sum::<f64>()
            / count;
        ((20.0 * variance.sqrt().max(1e-6).log10()) as f32).max(SILENCE_LEVEL_FLOOR_DBFS)
    })
}

fn loudest_window_dbfs(samples: &[f32]) -> f32 {
    window_levels_dbfs(samples).fold(SILENCE_LEVEL_FLOOR_DBFS, f32::max)
}

pub(crate) fn pad_for_parakeet(samples: &mut Vec<f32>) {
    samples.resize(
        samples
            .len()
            .max(samples_for(MINIMUM_PARAKEET_DURATION, PARAKEET_SAMPLE_RATE)),
        0.0,
    );
}

pub fn resample_for_parakeet(samples: &[f32], source_rate: u32) -> Vec<f32> {
    try_resample_for_parakeet(samples, source_rate)
        .expect("microphone sample rate must be resampleable")
}

pub fn try_resample_for_parakeet(samples: &[f32], source_rate: u32) -> Result<Vec<f32>, String> {
    let mut recording = Recording::try_new(CaptureInstant::ZERO, source_rate)?;
    recording.push(samples);
    Ok(recording.finish(None))
}

pub struct DictationCapture {
    sample_rate: u32,
    ring: VecDeque<f32>,
    ring_captured_through: Option<CaptureInstant>,
    recording: Option<Recording>,
    #[cfg(target_os = "macos")]
    recording_environment: Option<RecordingEnvironmentController>,
}

struct Recording {
    started_at: CaptureInstant,
    intentional: bool,
    samples: Vec<f32>,
    source_samples: usize,
    source_rate: u32,
    recorded_through: Option<CaptureInstant>,
    /// How much of the recording precedes the press.
    pre_press: Duration,
    /// Clip samples through which Hex's output suppression has actually
    /// reached the microphone, as the environment reported it. Zero when
    /// nothing was suppressed or the report has not arrived.
    output_suppression_through: usize,
    /// Source samples still to arrive that precede the pre-roll, dropped as
    /// they come (a press ahead of the newest audio).
    skip_samples: usize,
    press_lead_ms: Option<i64>,
    max_chunk_gap: Duration,
    input_buffer: Vec<f32>,
    resampler: Option<Fft<f32>>,
    stream: Option<LiveStream>,
    pause_chunks: Option<Box<PauseChunks>>,
    /// Clip samples a live stream may hear once a finish begins. The clip is
    /// authoritative; audio fed before the finish can still sit past its end,
    /// which the engine's overfeed tolerance covers.
    feed_limit: Option<usize>,
    /// This capture already logged why it has no live stream, so the retry
    /// on every audio chunk never repeats it.
    stream_refusal_logged: bool,
    /// When this capture last asked the engine to warm an idle model.
    prewarm_sent: Option<std::time::Instant>,
    pub(super) limit_reached: bool,
    limit_notified: bool,
    /// Whether this recording's stream should show the live text plate,
    /// decided once when the stream opens so toggling Labs › Live text
    /// mid-capture changes nothing.
    show_live_text: bool,
    voice: VoiceTrack,
    /// This recording's hold on the HUDs' live text, from its first text;
    /// dropping the recording clears it.
    live_text: Option<crate::dictation::live_text::Publisher>,
    #[cfg(target_os = "macos")]
    environment: RecordingEnvironmentState,
    /// Moments "While dictating" actually changed the environment, from its
    /// own thread. Kept after the environment ends, so a report that lands
    /// during the release tail still reaches the finish.
    #[cfg(target_os = "macos")]
    suppression_reports: Option<mpsc::Receiver<CaptureInstant>>,
    #[cfg(target_os = "macos")]
    capture: Option<crate::audio::recording_environment::CaptureMarker>,
    /// Keeps Apple's on-device model loaded for Labs › Clean up with Apple
    /// Intelligence from the moment this recording is intentional (at start,
    /// or when it passes the hold threshold) until it is dropped.
    #[cfg(target_os = "macos")]
    apple_warmth: Option<crate::dictation::apple_cleanup::warmth::Warmth>,
    /// Filters Hex Microphone from the hold threshold until the recording
    /// ends (macOS follows its recording environment instead).
    #[cfg(target_os = "linux")]
    voice_filter: Option<crate::audio::hex_microphone::Dictation>,
}

impl Recording {
    const CHUNK_SIZE: usize = 1024;

    fn new(started_at: CaptureInstant, source_rate: u32) -> Self {
        Self::try_new(started_at, source_rate).expect("microphone sample rate must be resampleable")
    }

    fn try_new(started_at: CaptureInstant, source_rate: u32) -> Result<Self, String> {
        let resampler = (source_rate != PARAKEET_SAMPLE_RATE)
            .then(|| {
                Fft::new_custom(
                    source_rate as usize,
                    PARAKEET_SAMPLE_RATE as usize,
                    Self::CHUNK_SIZE,
                    1,
                    1,
                    WindowFunction::BlackmanHarris2,
                    FixedSync::Input,
                )
                .map_err(|error| error.to_string())
            })
            .transpose()?;
        Ok(Self {
            started_at,
            intentional: false,
            samples: Vec::with_capacity(samples_for(
                INITIAL_RECORDING_CAPACITY,
                PARAKEET_SAMPLE_RATE,
            )),
            source_samples: 0,
            source_rate,
            recorded_through: None,
            pre_press: Duration::ZERO,
            output_suppression_through: 0,
            skip_samples: 0,
            press_lead_ms: None,
            max_chunk_gap: Duration::ZERO,
            input_buffer: Vec::with_capacity(Self::CHUNK_SIZE),
            resampler,
            stream: None,
            pause_chunks: None,
            feed_limit: None,
            stream_refusal_logged: false,
            prewarm_sent: None,
            limit_reached: false,
            limit_notified: false,
            show_live_text: false,
            voice: VoiceTrack::default(),
            live_text: None,
            #[cfg(target_os = "macos")]
            environment: RecordingEnvironmentState::Disabled,
            #[cfg(target_os = "macos")]
            suppression_reports: None,
            #[cfg(target_os = "macos")]
            capture: None,
            #[cfg(target_os = "macos")]
            apple_warmth: None,
            #[cfg(target_os = "linux")]
            voice_filter: None,
        })
    }

    fn max_source_samples(&self) -> usize {
        self.source_rate as usize * 60 * 30
    }

    fn push(&mut self, samples: &[f32]) -> usize {
        let max_source = self.max_source_samples();
        let accepted = samples
            .len()
            .min(max_source.saturating_sub(self.source_samples));
        let mut samples = &samples[..accepted];
        self.source_samples += accepted;
        if let Some(resampler) = &mut self.resampler {
            let max_buf = MAX_RECORDING_SAMPLES + resampler.output_delay();
            while !samples.is_empty() {
                let take = samples
                    .len()
                    .min(Self::CHUNK_SIZE - self.input_buffer.len());
                self.input_buffer.extend_from_slice(&samples[..take]);
                samples = &samples[take..];
                if self.input_buffer.len() == Self::CHUNK_SIZE {
                    let out = resample_chunk(resampler, &self.input_buffer, false);
                    let room = max_buf.saturating_sub(self.samples.len());
                    self.samples.extend_from_slice(&out[..out.len().min(room)]);
                    self.input_buffer.clear();
                }
            }
        } else {
            let room = MAX_RECORDING_SAMPLES.saturating_sub(self.samples.len());
            self.samples
                .extend_from_slice(&samples[..samples.len().min(room)]);
        }
        if self.source_samples >= max_source || self.recorded_samples() >= MAX_RECORDING_SAMPLES {
            self.limit_reached = true;
        }
        accepted
    }

    fn push_through(&mut self, samples: &[f32], captured_through: CaptureInstant) {
        if self.limit_reached {
            return;
        }
        if let Some(previous) = self.recorded_through {
            let captured_from = captured_through.sub_frames(samples.len(), self.source_rate);
            self.max_chunk_gap = self
                .max_chunk_gap
                .max(captured_from.duration_since(previous));
        }
        let skip = self.skip_samples.min(samples.len());
        self.skip_samples -= skip;
        let candidate = &samples[skip..];
        let accepted = self.push(candidate);
        self.track_voice();
        let unaccepted = candidate.len() - accepted;
        self.recorded_through = Some(captured_through.sub_frames(unaccepted, self.source_rate));
    }

    /// Classifies the 16 kHz audio the voice track has not seen, in
    /// final-clip coordinates.
    fn track_voice(&mut self) {
        let delay = self.resampler.as_ref().map_or(0, Fft::output_delay);
        let recorded = &self.samples[delay.min(self.samples.len())..];
        let fresh = &recorded[self.voice.consumed.min(recorded.len())..];
        self.voice.extend(fresh);
    }

    /// Clip samples recorded so far, past the resampler's output delay.
    fn recorded_samples(&self) -> usize {
        let delay = self.resampler.as_ref().map_or(0, Fft::output_delay);
        self.samples.len().saturating_sub(delay)
    }

    /// Counts this recording as intentional, starting the environment that
    /// may report output suppression later.
    fn become_intentional(&mut self) -> bool {
        if self.intentional {
            return false;
        }
        self.intentional = true;
        #[cfg(target_os = "macos")]
        {
            self.begin_apple_warmth();
            self.environment.activate(&mut self.suppression_reports);
        }
        #[cfg(target_os = "linux")]
        {
            self.voice_filter = Some(crate::audio::hex_microphone::Dictation::begin());
        }
        true
    }

    /// Starts keeping Apple's on-device model loaded for this recording, once
    /// it is intentional. Only the app's own capture has a recording
    /// environment, so tests and resamplers never prewarm the model.
    #[cfg(target_os = "macos")]
    fn begin_apple_warmth(&mut self) {
        if self.apple_warmth.is_none()
            && !matches!(self.environment, RecordingEnvironmentState::Disabled)
        {
            self.apple_warmth = crate::dictation::apple_cleanup::warmth::Warmth::begin();
        }
    }

    /// Raises the head for the moment output suppression actually took
    /// effect, mapped onto the recorded timeline. Returns the head a stream
    /// should now ignore, or `None` when the report does not move it.
    fn note_suppression_through(&mut self, at: CaptureInstant) -> Option<usize> {
        let through =
            opening_head::effective_through(self.recorded_samples(), self.recorded_through, at);
        if through <= self.output_suppression_through {
            return None;
        }
        self.output_suppression_through = through;
        Some(self.head_ignored())
    }

    /// Clip samples of Hex's own audio at the capture's head, which a stream
    /// that hears it has not lost any speech over.
    fn head_ignored(&self) -> usize {
        opening_head::ignored_head(self.pre_press, self.output_suppression_through)
    }

    /// The 20 ms clip frame `at` falls in.
    fn frame_at(&self, at: CaptureInstant) -> usize {
        let from_start = self.pre_press + at.duration_since(self.started_at);
        samples_for(from_start, PARAKEET_SAMPLE_RATE) / VoiceTrack::FRAME
    }

    /// How far past `ended_at` clip frame `frame` begins.
    fn after(&self, ended_at: CaptureInstant, frame: usize) -> Duration {
        let offset = Duration::from_secs_f64(
            (frame * VoiceTrack::FRAME) as f64 / f64::from(PARAKEET_SAMPLE_RATE),
        );
        offset.saturating_sub(self.pre_press + ended_at.duration_since(self.started_at))
    }

    /// Hands the stream (or background pause-chunk encoder) every complete
    /// block of audio it has not seen, in final-clip coordinates (after the
    /// resampler delay), and never past the clip a finish will keep: the limit
    /// is in those same coordinates.
    fn feed_stream(&mut self) {
        let delay = self.resampler.as_ref().map_or(0, Fft::output_delay);
        let recorded = &self.samples[delay.min(self.samples.len())..];
        let available = self
            .feed_limit
            .map_or(recorded.len(), |limit| limit.min(recorded.len()));
        if let Some(stream) = &mut self.stream {
            let fresh = &recorded[stream.fed().min(available)..available];
            if fresh.len() >= STREAM_FEED_SAMPLES {
                stream.feed(fresh);
            }
        } else if let Some(chunks) = &mut self.pause_chunks {
            chunks.observe(&recorded[..available]);
        }
    }

    fn finish(mut self, ended_at: Option<CaptureInstant>) -> Vec<f32> {
        if let (Some(ended_at), Some(recorded_through)) = (ended_at, self.recorded_through)
            && let Some(post_release) = recorded_through.checked_duration_since(ended_at)
        {
            self.source_samples = self
                .source_samples
                .saturating_sub(samples_for(post_release, self.source_rate));
        }
        if let Some(resampler) = &mut self.resampler {
            let expected_samples = ((self.source_samples as u64 * u64::from(PARAKEET_SAMPLE_RATE)
                / u64::from(self.source_rate)) as usize)
                .min(MAX_RECORDING_SAMPLES);
            if !self.input_buffer.is_empty() {
                self.samples
                    .extend(resample_chunk(resampler, &self.input_buffer, true));
            }
            let output_delay = resampler.output_delay();
            for _ in 0..8 {
                if self.samples.len() >= expected_samples + output_delay {
                    break;
                }
                self.samples.extend(resample_chunk(resampler, &[], true));
            }
            self.samples.drain(..output_delay.min(self.samples.len()));
            self.samples.truncate(expected_samples);
        } else {
            self.samples
                .truncate(self.source_samples.min(MAX_RECORDING_SAMPLES));
        }
        self.samples
    }
}

/// Resamples one mono chunk. A partial chunk is padded with silence, so an
/// empty partial chunk flushes the resampler's delay.
fn resample_chunk(resampler: &mut Fft<f32>, samples: &[f32], partial: bool) -> Vec<f32> {
    let input =
        InterleavedSlice::new(samples, 1, samples.len()).expect("mono chunk fits its slice");
    let indexing = partial.then(|| Indexing {
        partial_len: Some(samples.len()),
        ..Indexing::default()
    });
    resampler
        .process(&input, indexing.as_ref())
        .expect("fixed-rate resampling must succeed")
        .take_data()
}

impl DictationCapture {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            ring: VecDeque::with_capacity(samples_for(TIMELINE_BUFFER_DURATION, sample_rate)),
            ring_captured_through: None,
            recording: None,
            #[cfg(target_os = "macos")]
            recording_environment: None,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn enable_recording_environment(&mut self, controller: RecordingEnvironmentController) {
        self.recording_environment = Some(controller);
    }

    #[cfg(test)]
    pub fn keep_warm(&mut self, samples: &[f32]) {
        self.keep_warm_for(samples, TIMELINE_BUFFER_DURATION);
    }

    fn keep_warm_for(&mut self, samples: &[f32], retention: Duration) {
        let capacity = samples_for(retention, self.sample_rate);
        if samples.len() >= capacity {
            self.ring.clear();
            self.ring.extend(&samples[samples.len() - capacity..]);
            return;
        }
        self.ring.drain(
            ..self
                .ring
                .len()
                .saturating_add(samples.len())
                .saturating_sub(capacity),
        );
        self.ring.extend(samples);
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Applies a report that "While dictating" output suppression actually
    /// took effect, raising the live stream's ignored head if it already
    /// opened. macOS only: the recording environment is there.
    #[cfg(target_os = "macos")]
    pub fn apply_suppression_report(&mut self) {
        if let Some(recording) = &mut self.recording {
            recording.apply_suppression_report();
        }
    }

    #[cfg(any(test, target_os = "linux"))]
    pub fn start(&mut self, now: CaptureInstant) {
        self.start_with_pre_roll(now, PRE_ROLL_DURATION, false);
    }

    #[cfg(test)]
    pub fn start_at(&mut self, occurred_at: CaptureInstant) {
        self.start_hotkey_at(occurred_at, PRE_ROLL_DURATION)
    }

    /// Starts a shortcut recording at `occurred_at`, keeping `pre_roll` of
    /// the audio before it (see [`hotkey_pre_roll`]).
    pub fn start_hotkey_at(&mut self, occurred_at: CaptureInstant, pre_roll: Duration) {
        self.start_from_timeline(occurred_at, pre_roll, false)
    }

    /// Starts a shortcut recording at `pressed_at`, which may lie past the
    /// newest audio: a microphone that delivers large chunks has not yet
    /// handed over what it captured before the press (#1309). Exactly
    /// `pre_roll` before the press is kept, however large the chunks; what
    /// precedes it in audio still to arrive is dropped as it comes.
    #[cfg(any(test, target_os = "linux"))]
    pub fn start_at_press(&mut self, pressed_at: CaptureInstant, pre_roll: Duration) {
        let Some(through) = self.ring_captured_through else {
            return self.start(pressed_at);
        };
        let Some(ahead) = pressed_at.checked_duration_since(through) else {
            return self.start_hotkey_at(pressed_at, pre_roll);
        };
        self.start_with_pre_roll(pressed_at, pre_roll.saturating_sub(ahead), false);
        let skip = samples_for(ahead.saturating_sub(pre_roll), self.sample_rate);
        if let Some(recording) = &mut self.recording {
            recording.pre_press += ahead.min(pre_roll);
            recording.skip_samples = skip;
            recording.recorded_through = Some(through);
            recording.press_lead_ms = Some(signed_ms(through, pressed_at));
        }
    }

    pub fn start_programmatic_at(&mut self, occurred_at: CaptureInstant) {
        self.start_from_timeline(occurred_at, PRE_ROLL_DURATION, true)
    }

    #[cfg(target_os = "linux")]
    pub fn start_programmatic_from(&mut self, occurred_at: CaptureInstant) {
        self.start_from_timeline(occurred_at, Duration::ZERO, true)
    }

    fn start_from_timeline(
        &mut self,
        occurred_at: CaptureInstant,
        pre_roll: Duration,
        intentional: bool,
    ) {
        let delayed_audio = self
            .ring_captured_through
            .and_then(|through| through.checked_duration_since(occurred_at))
            .unwrap_or_default();
        self.start_with_pre_roll(
            occurred_at,
            pre_roll.saturating_add(delayed_audio),
            intentional,
        );
        if let (Some(recording), Some(through)) = (&mut self.recording, self.ring_captured_through)
        {
            recording.recorded_through = Some(through);
            recording.pre_press = recording.pre_press.saturating_sub(delayed_audio);
            recording.press_lead_ms = Some(signed_ms(through, occurred_at));
        }
    }

    fn start_with_pre_roll(&mut self, now: CaptureInstant, duration: Duration, intentional: bool) {
        let pre_roll = samples_for(duration, self.sample_rate).min(self.ring.len());
        let mut recording = Recording::new(now, self.sample_rate);
        recording.intentional = intentional;
        #[cfg(target_os = "linux")]
        {
            recording.voice_filter =
                intentional.then(crate::audio::hex_microphone::Dictation::begin);
        }
        #[cfg(target_os = "macos")]
        {
            let (environment, reports) = match &self.recording_environment {
                Some(controller) if intentional => {
                    let (report, reports) = mpsc::channel();
                    let session = controller.begin_reporting(report);
                    (
                        RecordingEnvironmentState::Active { _session: session },
                        Some(reports),
                    )
                }
                Some(controller) => (RecordingEnvironmentState::Pending(controller.clone()), None),
                None => (RecordingEnvironmentState::Disabled, None),
            };
            recording.environment = environment;
            recording.suppression_reports = reports;
            recording.capture = self
                .recording_environment
                .is_some()
                .then(crate::audio::recording_environment::CaptureMarker::new);
            // Like the environment, the prewarm waits for intent: a tap or
            // chord that never holds loads no model.
            if intentional {
                recording.begin_apple_warmth();
            }
        }
        recording.pre_press = crate::audio::duration_for_frames(pre_roll, self.sample_rate);
        let skip = self.ring.len() - pre_roll;
        let (front, back) = self.ring.as_slices();
        if skip < front.len() {
            recording.push(&front[skip..]);
            recording.push(back);
        } else {
            recording.push(&back[skip - front.len()..]);
        }
        recording.track_voice();
        self.recording = Some(recording);
    }

    #[cfg(test)]
    pub fn push(&mut self, samples: &[f32], now: CaptureInstant) -> bool {
        let became_intentional = self.become_intentional(now);
        if let Some(recording) = &mut self.recording {
            recording.push(samples);
        }
        became_intentional
    }

    #[cfg(any(test, target_os = "linux"))]
    pub fn ingest(&mut self, samples: &[f32], captured_through: CaptureInstant) {
        self.ingest_with_pending(samples, captured_through, None)
    }

    pub fn ingest_with_pending(
        &mut self,
        samples: &[f32],
        captured_through: CaptureInstant,
        oldest_pending: Option<CaptureInstant>,
    ) {
        if let Some(recording) = &mut self.recording {
            recording.push_through(samples, captured_through);
            recording.feed_stream();
        }
        let retention = oldest_pending
            .map(|pending| {
                captured_through
                    .duration_since(pending)
                    .saturating_add(PRE_ROLL_DURATION)
                    .clamp(TIMELINE_BUFFER_DURATION, MAX_TIMELINE_BUFFER_DURATION)
            })
            .unwrap_or(TIMELINE_BUFFER_DURATION);
        self.keep_warm_for(samples, retention);
        self.ring_captured_through = Some(captured_through);
    }

    pub fn become_intentional(&mut self, now: CaptureInstant) -> bool {
        let Some(recording) = &mut self.recording else {
            return false;
        };
        if now.duration_since(recording.started_at) < MINIMUM_HOLD_DURATION {
            return false;
        }
        recording.become_intentional()
    }

    /// Counts the active recording as intentional now, whatever its length.
    pub fn mark_intentional(&mut self) -> bool {
        let Some(recording) = &mut self.recording else {
            return false;
        };
        recording.become_intentional()
    }

    /// Ends the active recording's environment (mute, paused media, idle-sleep
    /// prevention) before the capture finishes, and runs `then` once a muted
    /// output is audible again. A recording that never became intentional
    /// cannot start the environment afterwards.
    /// Takes the active recording's environment session, if one started, so a
    /// Bluetooth finish can drain the tail and close the microphone before
    /// resuming paused media.
    #[cfg(target_os = "macos")]
    pub(crate) fn take_recording_environment(
        &mut self,
    ) -> Option<crate::audio::recording_environment::RecordingEnvironmentSession> {
        let environment = self.recording.as_mut().map(|recording| {
            std::mem::replace(
                &mut recording.environment,
                RecordingEnvironmentState::Disabled,
            )
        });
        match environment {
            Some(RecordingEnvironmentState::Active { _session: session }) => Some(session),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn end_recording_environment_then(&mut self, then: impl FnOnce() + Send + Sync + 'static) {
        match self.take_recording_environment() {
            Some(session) => session.end_then(then),
            None => then(),
        }
    }

    /// The start of an active recording that has not yet passed the hold threshold.
    pub fn tentative_start(&self) -> Option<CaptureInstant> {
        self.recording
            .as_ref()
            .filter(|recording| {
                !recording.intentional
                    && recording.recorded_through.is_none_or(|through| {
                        through.duration_since(recording.started_at) < MINIMUM_HOLD_DURATION
                    })
            })
            .map(|recording| recording.started_at)
    }

    pub fn cancel(&mut self) {
        self.recording = None;
    }

    /// When the active recording started, without its pre-roll.
    pub fn started_at(&self) -> Option<CaptureInstant> {
        self.recording
            .as_ref()
            .map(|recording| recording.started_at)
    }

    /// 16 kHz audio recorded so far, from `start` in final-clip coordinates.
    /// The resampler's tail is only flushed by finishing, so the clip may end
    /// slightly later than what this has returned.
    #[cfg(test)]
    pub fn recorded_from(&self, start: usize) -> &[f32] {
        let Some(recording) = &self.recording else {
            return &[];
        };
        let delay = recording.resampler.as_ref().map_or(0, Fft::output_delay);
        let available = &recording.samples[delay.min(recording.samples.len())..];
        &available[start.min(available.len())..]
    }

    /// Whether the active recording has passed the hold threshold (or never
    /// needed one).
    pub fn is_intentional(&self) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|recording| recording.intentional)
    }

    #[cfg(test)]
    pub fn is_streaming(&self) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|recording| recording.stream.is_some())
    }

    /// The active recording's text so far when its live stream published a
    /// change since the last call: only while something asks the engine for
    /// partials (Labs › Live text, Live typing, a `/dictations` client, the
    /// first run's practice, or Stop phrase), and only for display or Stop
    /// phrase's matching. The finished clip's transcript replaces it.
    pub fn take_partial(&mut self) -> Option<Partial> {
        self.recording.as_mut()?.stream.as_mut()?.take_partial()
    }

    /// Shows the live text on the HUDs when it changed and Labs › Live text
    /// (or the first run's practice) wants it, and logs at debug how far it
    /// has got: word counts against the audio fed, never the words (the
    /// engine logs each stream's count of changes). Every OS's capture loop
    /// calls it after ingesting audio; it takes nothing without a live stream.
    /// The change is also returned, so a host can send it to Live typing's
    /// input method, a `/dictations` client, or Stop phrase's matching, without
    /// showing the plate.
    pub fn report_live_text(&mut self) -> Option<Partial> {
        let partial = self.take_partial()?;
        let recording = self.recording.as_mut()?;
        tracing::debug!(
            fed_ms = recording
                .stream
                .as_ref()
                .map_or(0, |stream| stream.fed() / 16),
            stable_words = partial.stable.split_whitespace().count(),
            tentative_words = partial.tentative.split_whitespace().count(),
            "live text"
        );
        if recording.show_live_text {
            recording
                .live_text
                .get_or_insert_with(crate::dictation::live_text::Publisher::new)
                .show(&partial);
        }
        Some(partial)
    }

    /// Opens a live stream for the active recording when the engine's model
    /// can stream. The stream receives the recording's 16 kHz audio from its
    /// first sample (pre-roll included) as it arrives, travels with the
    /// finished clip, and is cancelled with the recording.
    pub fn begin_stream(&mut self, engine: &TranscriptionEngine) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        // The hold counts, so the clip will reach the model: a model idle
        // since before a sleep or a long pause warms while the user speaks,
        // not after they stop (#3718). On macOS ggml lets Metal weights go
        // after about three minutes idle, so the first dictation after a
        // break paid over a second to bring them back (#3961). The ask
        // repeats every few seconds while recording: a discrete GPU can
        // suspend itself after about 8 s idle and take 2 s to resume, so a
        // long offline recording keeps it awake until release (#4045). The
        // engine skips a repeat on a model that ran recently, and a live
        // stream ignores it.
        let now = std::time::Instant::now();
        if crate::transcription::gguf_session::prewarm_due(recording.prewarm_sent, now) {
            recording.prewarm_sent = Some(now);
            engine.prewarm();
        }
        // A local OCR capture decodes the whole clip with its OCR prompt;
        // background pause chunks would decode without it.
        let local_ocr_prompt =
            crate::labs::local_ocr() && crate::dictation::vocabulary::uses_ocr_prompt();
        if recording.pause_chunks.is_some()
            || local_ocr_prompt
            || recording.stream.as_ref().is_some_and(|stream| {
                recording.feed_limit.is_some() || !stream.needs_screen_terms()
            })
        {
            return;
        }
        recording.stream = None;
        recording.stream = engine.begin_ignoring_head(recording.head_ignored());
        // The capture retries the stream on each audio chunk; say once, and
        // only when it would have shown live words, why there is none.
        if recording.stream.is_none()
            && !recording.stream_refusal_logged
            && (crate::labs::live_text() || crate::dictation::live_text::demanded())
        {
            recording.stream_refusal_logged = true;
            tracing::info!(
                reason = engine
                    .stream_refusal()
                    .unwrap_or("no live stream is available"),
                "no live stream has opened yet; provisional words show only if one opens later"
            );
        }
        if recording.stream.is_none() {
            recording.pause_chunks = engine.begin_pause_chunks().map(Box::new);
        }
        recording.show_live_text = recording.stream.is_some()
            && (crate::labs::live_text() || crate::dictation::live_text::board_demanded());
        recording.feed_stream();
    }

    /// Whether the active recording has reached [`MAX_RECORDING_SAMPLES`].
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_at_limit(&self) -> bool {
        self.recording
            .as_ref()
            .is_some_and(|recording| recording.limit_reached)
    }

    /// Returns `true` once when the active recording reaches
    /// [`MAX_RECORDING_SAMPLES`], so a hands-free host auto-finishes it.
    pub fn take_limit_reached(&mut self) -> bool {
        let Some(recording) = &mut self.recording else {
            return false;
        };
        if recording.limit_reached && !recording.limit_notified {
            recording.limit_notified = true;
            true
        } else {
            false
        }
    }

    /// Finishes the active recording cleanly once it reaches
    /// [`MAX_RECORDING_SAMPLES`], returning the capped 30-minute clip.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn finish_if_at_limit(&mut self) -> Option<DictationClip> {
        let ended_at = self
            .recording
            .as_ref()
            .filter(|r| r.limit_reached)
            .map(|r| {
                r.recorded_through
                    .unwrap_or(r.started_at + MAX_RECORDING_DURATION)
            })?;
        match self.finish_with_tail(ended_at, Duration::ZERO) {
            Finish::Transcribe(clip) => Some(clip),
            Finish::Discard => None,
        }
    }

    #[cfg(test)]
    pub fn finish(&mut self, now: CaptureInstant) -> Finish {
        self.finish_with_tail(now, Duration::ZERO)
    }

    /// Whether finishing at `ended_at` would produce a clip rather than a
    /// short-tap discard.
    pub fn would_transcribe(&self, ended_at: CaptureInstant) -> bool {
        self.recording.as_ref().is_some_and(|recording| {
            recording.intentional
                || ended_at.duration_since(recording.started_at) >= MINIMUM_HOLD_DURATION
        })
    }

    /// Caps the live stream at the audio this finish keeps: everything through
    /// the shortest possible tail, in final-clip coordinates. A longer tail, and audio
    /// captured while the tail decides, arrive from the finished clip instead,
    /// so the stream is never fed past the clip from here on. What it heard
    /// before the finish can still sit past the clip's end, which the engine's
    /// overfeed tolerance covers.
    pub fn limit_stream_to(&mut self, ended_at: CaptureInstant, tail: Duration) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let through = recording.pre_press
            + ended_at.duration_since(recording.started_at)
            + tail.min(release_tail::MIN_RELEASE_TAIL);
        recording.feed_limit = Some(samples_for(through, PARAKEET_SAMPLE_RATE));
    }

    /// Finishes at the exact `ended_at` event, keeping audio through
    /// `ended_at + tail`. The hold threshold is judged on `ended_at` alone.
    pub fn finish_with_tail(&mut self, ended_at: CaptureInstant, tail: Duration) -> Finish {
        if !self.would_transcribe(ended_at) {
            self.recording = None;
            return Finish::Discard;
        }
        let Some(mut recording) = self.recording.take() else {
            return Finish::Discard;
        };

        let stream = recording.stream.take();
        let pause_chunks = recording.pause_chunks.take();
        let kept_tail = recording
            .recorded_through
            .and_then(|through| through.checked_duration_since(ended_at))
            .map_or(Duration::ZERO, |after| after.min(tail));
        let timeline = ClipTimeline {
            source_rate: recording.source_rate,
            press_lead_ms: recording.press_lead_ms,
            release_lead_ms: recording
                .recorded_through
                .map(|through| signed_ms(through, ended_at)),
            max_chunk_gap: recording.max_chunk_gap,
        };
        let pre_press = recording.pre_press;
        #[cfg(target_os = "macos")]
        let capture = recording.capture.take();
        let samples = recording.finish(Some(ended_at + tail));
        Finish::Transcribe(DictationClip {
            tail_samples: samples_for(kept_tail, PARAKEET_SAMPLE_RATE).min(samples.len()),
            press_samples: samples_for(pre_press, PARAKEET_SAMPLE_RATE).min(samples.len()),
            timeline,
            source: None,
            samples,
            stream: stream.map(Box::new),
            pause_chunks,
            #[cfg(target_os = "macos")]
            capture,
        })
    }
}

fn samples_for(duration: Duration, sample_rate: u32) -> usize {
    (duration.as_secs_f64() * f64::from(sample_rate)).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: f32, samples: usize) -> impl Iterator<Item = f32> {
        (0..samples).map(move |index| {
            amplitude * (2.0 * std::f32::consts::PI * 220.0 * index as f32 / 16_000.0).sin()
        })
    }

    /// Deterministic, DC-free noise at `dbfs` RMS: alternating signs keep the
    /// mean at zero, and every 30 ms window measures the same level.
    fn noise(dbfs: f32, samples: usize) -> Vec<f32> {
        let amplitude = 10.0_f32.powf(dbfs / 20.0);
        (0..samples)
            .map(|index| {
                if index % 2 == 0 {
                    amplitude
                } else {
                    -amplitude
                }
            })
            .collect()
    }

    /// A sine whose 30 ms RMS level is `dbfs`.
    fn speech_at(dbfs: f32, samples: usize) -> impl Iterator<Item = f32> {
        tone(2.0_f32.sqrt() * 10.0_f32.powf(dbfs / 20.0), samples)
    }

    #[test]
    fn streaming_resampler_matches_whole_buffer_conversion() {
        for rate in [16_000, 44_100, 48_000] {
            let source: Vec<f32> = (0..rate as usize * 3 + 777)
                .map(|index| (index as f32 * 0.013).sin() * 0.4)
                .collect();
            let whole = resample_for_parakeet(&source, rate);
            let mut streaming = StreamingResampler::new(rate).unwrap();
            let mut output = Vec::new();
            for block in source.chunks(1_337) {
                output.extend(streaming.push(block));
            }
            output.extend(streaming.finish());
            assert_eq!(output.len(), whole.len(), "rate {rate}");
            assert!(
                output
                    .iter()
                    .zip(&whole)
                    .all(|(left, right)| (left - right).abs() < 1e-5),
                "rate {rate}"
            );
        }
    }

    #[test]
    fn recorded_audio_is_a_prefix_of_the_finished_clip() {
        for rate in [16_000, 44_100, 48_000] {
            let mut capture = DictationCapture::new(rate);
            let origin = CaptureInstant::from_nanos(1_000_000_000);
            capture.start(origin);
            let source: Vec<f32> = (0..rate as usize * 2)
                .map(|index| (index as f32 * 0.021).sin() * 0.3)
                .collect();
            let mut streamed = Vec::new();
            for (index, block) in source.chunks(480).enumerate() {
                let through = origin + crate::audio::duration_for_frames((index + 1) * 480, rate);
                capture.ingest(block, through);
                let fresh = capture.recorded_from(streamed.len()).to_vec();
                streamed.extend(fresh);
            }
            let Finish::Transcribe(clip) = capture.finish(origin + Duration::from_secs(5)) else {
                panic!("a two-second hold transcribes");
            };
            let clip = clip.into_transcription_samples();
            assert!(streamed.len() <= clip.len(), "rate {rate}");
            assert!(clip.len() - streamed.len() < 1_024, "rate {rate}");
            assert_eq!(&clip[..streamed.len()], &streamed[..], "rate {rate}");
        }
    }

    #[test]
    fn silence_gate_discards_only_near_silent_captures() {
        let clip = |samples: Vec<f32>| DictationClip::for_test(samples);

        assert!(clip(vec![0.0; 16_000]).is_near_silent());
        assert!(clip(Vec::new()).is_near_silent());
        // A -66 dBFS noise floor and a constant DC offset carry no speech.
        assert!(clip(tone(0.000_7, 16_000).collect()).is_near_silent());
        assert!(clip(vec![0.2; 16_000]).is_near_silent());

        // 100 ms of whisper-level (-43 dBFS RMS) audio inside a second of
        // silence is kept.
        let mut quiet_speech = vec![0.0; 8_000];
        quiet_speech.extend(tone(0.01, 1_600));
        quiet_speech.extend(vec![0.0; 6_400]);
        let quiet_speech = clip(quiet_speech);
        assert!(!quiet_speech.is_near_silent());
        assert!((quiet_speech.loudest_window_dbfs() - -43.0).abs() < 0.5);
        assert!(!clip(tone(0.1, 16_000).collect()).is_near_silent());
    }

    #[test]
    fn relative_level_gate_keeps_quiet_speech_above_the_noise_floor() {
        // A built-in microphone records real speech around -54 dBFS while
        // the room noise floor sits 18 dB lower. The fixed cutoff alone would
        // discard it before the speech detector sees it.
        let mut samples = noise(-72.0, 16_000);
        samples.extend(speech_at(-54.0, 16_000));
        let clip = DictationClip::for_test(samples);
        let gate = LevelGate::measure(clip.released());

        assert!(gate.passes(), "the relative path keeps it");
        assert!(gate.sustained_ms() >= SILENCE_SUSTAINED.as_millis() as u64);
        assert!(clip.loudest_window_dbfs() < SILENCE_THRESHOLD_DBFS);
        assert!((clip.loudest_window_dbfs() - -54.0).abs() < 1.0);
        {
            let _detector = crate::transcription::speech_detector::override_for_test(None);
            assert!(
                clip.is_near_silent(),
                "a quiet clip without a detector is discarded"
            );
        }
        let _detector = crate::transcription::speech_detector::override_for_test(Some(true));
        assert!(!clip.is_near_silent(), "the detector confirms the speech");
    }

    #[test]
    fn speech_over_steady_noise_is_kept_when_the_detector_misses_it() {
        // A fan at -27 dBFS with two seconds of speech 5 dB over it (#4284).
        let mut samples = noise(-27.0, 16_000);
        samples.extend(noise(-22.0, 32_000));
        samples.extend(noise(-27.0, 16_000));
        let _detector = crate::transcription::speech_detector::override_for_test(Some(false));
        assert!(!DictationClip::for_test(samples).is_near_silent());
        // The fan alone, or typing over it, is still discarded.
        let mut typing = noise(-27.0, 16_000);
        for _ in 0..20 {
            typing.extend(noise(-10.0, 640));
            typing.extend(noise(-27.0, 1_280));
        }
        assert!(DictationClip::for_test(typing).is_near_silent());
        assert!(DictationClip::for_test(noise(-27.0, 64_000)).is_near_silent());
    }

    #[test]
    fn relative_level_gate_discards_clicks_and_constant_floors() {
        // One 30 ms window at -54 dBFS over the same floor is not sustained.
        let mut click = noise(-72.0, 16_320);
        click.extend(speech_at(-54.0, SILENCE_WINDOW_SAMPLES));
        assert!(DictationClip::for_test(click).is_near_silent());

        // A constant -60 dBFS floor alone never moves a window above its own
        // floor, so it stays discarded too.
        assert!(DictationClip::for_test(noise(-60.0, 32_000)).is_near_silent());
    }

    #[test]
    fn relative_level_gate_ignores_scattered_clicks() {
        // Six 10 ms clicks at -52 dBFS, far apart in 3 s of room noise, never
        // form one sustained run.
        let mut samples = noise(-72.0, 3 * 16_000);
        for window in [10, 25, 40, 55, 70, 85] {
            let start = window * SILENCE_WINDOW_SAMPLES;
            let click: Vec<f32> = speech_at(-52.0, 160).collect();
            samples[start..start + click.len()].copy_from_slice(&click);
        }
        let gate = LevelGate::measure(&samples);
        assert!(gate.sustained_run_windows < LevelGate::sustained_windows_needed());
        assert!(!gate.passes());
        assert!(DictationClip::for_test(samples).is_near_silent());
    }

    #[test]
    fn relative_level_gate_ignores_a_zero_lead_before_room_noise() {
        // A device that warms up with 400 ms of exact zeros must not set a
        // -120 dBFS floor that makes all the room noise look like speech.
        let mut samples = vec![0.0; 6_400];
        samples.extend(noise(-62.0, 32_000));
        let clip = DictationClip::for_test(samples);
        let gate = LevelGate::measure(clip.released());

        assert!(!gate.passes(), "the noise must not count against itself");
        assert!(gate.noise_floor_dbfs.is_some_and(|floor| floor > -70.0));
        {
            let _detector = crate::transcription::speech_detector::override_for_test(None);
            assert!(clip.is_near_silent());
        }
        let _detector = crate::transcription::speech_detector::override_for_test(Some(true));
        assert!(clip.is_near_silent(), "the level gate discards it first");
    }

    #[test]
    fn relative_level_gate_clamps_its_threshold_at_minus_66_dbfs() {
        // Speech at -70 dBFS over a -82 dBFS floor is 12 dB above it, but the
        // clamp keeps the threshold at -66, so it never counts.
        let mut too_quiet = noise(-82.0, 16_000);
        too_quiet.extend(speech_at(-70.0, 16_000));
        assert!(!LevelGate::measure(&too_quiet).passes());

        // The same floor with speech at -62 dBFS clears the clamp.
        let mut audible = noise(-82.0, 16_000);
        audible.extend(speech_at(-62.0, 16_000));
        assert!(LevelGate::measure(&audible).passes());
    }

    #[test]
    fn relative_level_gate_requires_six_contiguous_windows() {
        let needed = LevelGate::sustained_windows_needed();
        assert_eq!(needed, 6);
        // Window-aligned segments: five windows are 150 ms, six are 180 ms.
        for (windows, passes) in [(needed - 1, false), (needed, true)] {
            let mut samples = noise(-72.0, 40 * SILENCE_WINDOW_SAMPLES);
            samples.extend(speech_at(-54.0, windows * SILENCE_WINDOW_SAMPLES));
            assert_eq!(
                LevelGate::measure(&samples).passes(),
                passes,
                "{windows} windows"
            );
        }
    }

    #[test]
    fn relative_level_gate_bridges_one_quiet_window_per_gap() {
        let window = SILENCE_WINDOW_SAMPLES;
        for lead in [40, 41] {
            // Three speech windows, one quiet window, three more: one bridge
            // keeps the run at six, with an odd or even lead-in.
            let mut bridged = noise(-72.0, lead * window);
            bridged.extend(speech_at(-54.0, 3 * window));
            bridged.extend(noise(-72.0, window));
            bridged.extend(speech_at(-54.0, 3 * window));
            assert!(LevelGate::measure(&bridged).passes(), "{lead} lead windows");

            // Two quiet windows in a row end the run, leaving only three.
            let mut broken = noise(-72.0, lead * window);
            broken.extend(speech_at(-54.0, 3 * window));
            broken.extend(noise(-72.0, 2 * window));
            broken.extend(speech_at(-54.0, 3 * window));
            assert!(!LevelGate::measure(&broken).passes(), "{lead} lead windows");

            // Two separate single quiet windows are bridged independently:
            // 3 + 2 + 3 loud windows.
            let mut bridged_twice = noise(-72.0, lead * window);
            bridged_twice.extend(speech_at(-54.0, 3 * window));
            bridged_twice.extend(noise(-72.0, window));
            bridged_twice.extend(speech_at(-54.0, 2 * window));
            bridged_twice.extend(noise(-72.0, window));
            bridged_twice.extend(speech_at(-54.0, 3 * window));
            assert!(
                LevelGate::measure(&bridged_twice).passes(),
                "{lead} lead windows"
            );
        }
    }

    #[test]
    fn longest_run_bridges_one_quiet_window_per_gap() {
        let threshold = -60.0;
        let loud = -40.0;
        let quiet = -80.0;

        // Leading quiet windows, odd or even, don't consume the bridge.
        assert_eq!(
            longest_run_windows(&[quiet, quiet, quiet, loud, loud], threshold),
            2
        );
        assert_eq!(
            longest_run_windows(&[quiet, quiet, quiet, loud, quiet, loud], threshold),
            2
        );
        assert_eq!(
            longest_run_windows(&[quiet, quiet, quiet, quiet, loud, quiet, loud], threshold),
            2
        );

        // Each gap gets its own bridge.
        assert_eq!(
            longest_run_windows(
                &[loud, loud, quiet, loud, quiet, loud, loud, loud],
                threshold
            ),
            6
        );

        // Two quiet windows in a row end the run.
        assert_eq!(
            longest_run_windows(&[loud, loud, quiet, quiet, loud, loud, loud], threshold),
            3
        );
    }

    #[test]
    fn speech_detector_discards_loud_captures_without_speech() {
        let clip = |samples: Vec<f32>| DictationClip::for_test(samples);
        // A loud clip needs no detector to be transcribed.
        assert!(!clip(tone(0.1, 16_000).collect()).is_near_silent());
        {
            let _detector = crate::transcription::speech_detector::override_for_test(Some(false));
            assert!(clip(tone(0.1, 16_000).collect()).is_near_silent());
        }
        let _detector = crate::transcription::speech_detector::override_for_test(Some(true));
        assert!(!clip(tone(0.1, 16_000).collect()).is_near_silent());
        // The level gate runs first: a silent capture never reaches the
        // detector.
        assert!(clip(vec![0.0; 16_000]).is_near_silent());
    }

    #[test]
    fn live_text_words_overrule_a_speech_detector_that_heard_none() {
        use crate::transcription::engine::Command;
        let (engine, commands) = TranscriptionEngine::for_test();
        let engine = engine.with_live_text();
        let with_stream = |samples: Vec<f32>| {
            let mut clip = DictationClip::for_test(samples);
            clip.stream = Some(Box::new(engine.begin().unwrap()));
            let partials = commands
                .try_iter()
                .find_map(|command| match command {
                    Command::Begin { partials, .. } => partials,
                    _ => None,
                })
                .expect("live text gives the stream a slot");
            (clip, partials)
        };
        let said = |tentative: &str| Partial {
            stable: String::new(),
            tentative: tentative.into(),
        };
        let _detector = crate::transcription::speech_detector::override_for_test(Some(false));

        let (clip, partials) = with_stream(tone(0.1, 16_000).collect());
        assert!(clip.is_near_silent(), "no live text yet");
        partials.publish(said(" ."));
        assert!(clip.is_near_silent(), "punctuation alone is not a word");
        partials.publish(said("hello there"));
        assert!(!clip.is_near_silent(), "the live text heard words");
        // The engine clears an interrupted stream's text.
        partials.publish(Partial::default());
        assert!(clip.is_near_silent());

        // The level gate still runs first.
        let (silent, partials) = with_stream(vec![0.0; 16_000]);
        partials.publish(said("hello"));
        assert!(silent.is_near_silent());
    }

    #[test]
    fn silence_evidence_separates_the_pre_roll_from_audio_after_the_press() {
        let silent = DictationClip::for_test(vec![0.0; 16_000]).silence_evidence();
        assert_eq!(silent.zero_fraction, 1.0);
        assert_eq!(silent.peak, 0.0);

        // The press is handled 200 ms after it happened: the pre-roll still
        // covers 450 ms before it, and the timeline ran 200 ms past it.
        let origin = CaptureInstant::from_nanos(10_000_000_000);
        let press = origin.checked_sub(Duration::from_millis(200)).unwrap();
        let mut capture = DictationCapture::new(16_000);
        capture.ingest(&tone(0.1, 16_000).collect::<Vec<_>>(), origin);
        capture.start_at(press);
        capture.ingest(&[0.0; 8_000], origin + Duration::from_millis(500));
        // 30 ms of audio never arrived: below a capture discontinuity.
        capture.ingest(&[0.0; 8_000], origin + Duration::from_millis(1_030));
        let Finish::Transcribe(clip) = capture.finish(origin + Duration::from_millis(1_000)) else {
            panic!("a held capture transcribes");
        };

        assert_eq!(clip.press_samples, 7_200);
        assert_eq!(clip.timeline.press_lead_ms, Some(200));
        assert_eq!(clip.timeline.release_lead_ms, Some(30));
        assert_eq!(clip.timeline.max_chunk_gap, Duration::from_millis(30));
        let evidence = clip.silence_evidence();
        // A 0.1 sine is -23 dBFS RMS; the 200 ms after the press still carry it.
        assert!((evidence.pre_press_dbfs - -23.0).abs() < 0.5);
        assert!((evidence.post_press_dbfs - -23.0).abs() < 0.5);
        assert!(evidence.zero_fraction > 0.5);
        assert!((evidence.peak - 0.1).abs() < 1e-3);
    }

    fn capture_time() -> CaptureInstant {
        CaptureInstant::from_nanos(60_000_000_000)
    }

    #[test]
    fn quick_option_tap_discards() {
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        capture.start(start);
        let _ = capture.push(&vec![0.5; 1_600], start + Duration::from_millis(100));
        assert!(matches!(
            capture.finish(start + Duration::from_millis(100)),
            Finish::Discard
        ));
    }

    #[test]
    fn explicit_programmatic_capture_is_not_a_shortcut_tap() {
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        capture.start_programmatic_at(start);
        capture.ingest(&[0.5; 1_600], start + Duration::from_millis(100));

        let Finish::Transcribe(clip) = capture.finish(start + Duration::from_millis(100)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 100);
    }

    #[test]
    fn modifier_capture_becomes_intentional_only_after_the_hold_threshold() {
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        capture.start(start);

        assert!(!capture.push(&[0.5; 80], start + Duration::from_millis(299)));
        assert!(capture.push(&[0.5; 80], start + MINIMUM_HOLD_DURATION));
        assert!(!capture.push(&[0.5; 80], start + Duration::from_millis(301)));
    }

    #[test]
    fn release_can_commit_the_intentional_transition_between_audio_chunks() {
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        capture.start(start);

        assert!(!capture.push(&[0.5; 80], start + Duration::from_millis(299)));
        assert!(capture.become_intentional(start + MINIMUM_HOLD_DURATION));
        assert!(!capture.become_intentional(start + Duration::from_millis(301)));
    }

    #[test]
    fn delayed_press_reconstructs_audio_from_the_original_boundary() {
        let mut capture = DictationCapture::new(16_000);
        let origin = capture_time();
        for index in 1..=16 {
            capture.ingest(
                &vec![index as f32; 1_600],
                origin + Duration::from_millis(index * 100),
            );
        }

        capture.start_at(origin + Duration::from_secs(1));
        for index in 17..=20 {
            capture.ingest(
                &vec![index as f32; 1_600],
                origin + Duration::from_millis(index * 100),
            );
        }

        let Finish::Transcribe(clip) = capture.finish(origin + Duration::from_millis(1_800)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 1_250);
        assert_eq!(clip.samples.first(), Some(&6.0));
    }

    /// Ingests `count` chunks of `chunk` length after `from`, chunk `n`
    /// filled with `first + n`; returns the end of the last.
    fn ingest_chunks(
        capture: &mut DictationCapture,
        from: CaptureInstant,
        chunk: Duration,
        first: usize,
        count: usize,
    ) -> CaptureInstant {
        let mut through = from;
        for index in 0..count {
            through = through + chunk;
            let samples = samples_for(chunk, 16_000);
            capture.ingest(&vec![(first + index) as f32; samples], through);
        }
        through
    }

    #[test]
    fn a_press_inside_a_large_chunk_keeps_exactly_the_pre_roll() {
        // 500 ms chunks: the press is 300 ms past the newest audio, so 150 ms
        // of it is kept and the rest of the pre-roll arrives next.
        let chunk = Duration::from_millis(500);
        let mut capture = DictationCapture::new(16_000);
        let through = ingest_chunks(&mut capture, capture_time(), chunk, 1, 2);
        let pressed = through + Duration::from_millis(300);
        capture.start_at_press(pressed, PRE_ROLL_DURATION);
        assert_eq!(capture.recorded_from(0), [2.0; 2_400]);
        let through = ingest_chunks(&mut capture, through, chunk, 3, 2);
        let Finish::Transcribe(clip) = capture.finish(through) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 450 + 700);
        assert_eq!(clip.press_samples, 7_200);
        assert_eq!(clip.samples.iter().filter(|&&s| s == 2.0).count(), 2_400);

        // 1 s chunks: the press is 800 ms past the newest audio, so nothing
        // buffered is kept and the next chunk loses its first 350 ms.
        let chunk = Duration::from_secs(1);
        let mut capture = DictationCapture::new(16_000);
        let through = ingest_chunks(&mut capture, capture_time(), chunk, 1, 1);
        let pressed = through + Duration::from_millis(800);
        capture.start_at_press(pressed, PRE_ROLL_DURATION);
        assert!(capture.recorded_from(0).is_empty());
        ingest_chunks(&mut capture, through, chunk, 2, 2);
        let Finish::Transcribe(clip) = capture.finish(pressed + Duration::from_secs(1)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 450 + 1_000);
        assert_eq!(clip.samples.first(), Some(&2.0));
        assert_eq!(clip.samples.iter().filter(|&&s| s == 2.0).count(), 10_400);
    }

    #[test]
    fn a_press_ahead_of_large_chunks_measures_the_hold_from_the_press() {
        let chunk = Duration::from_secs(1);
        let mut tap = DictationCapture::new(16_000);
        let through = ingest_chunks(&mut tap, capture_time(), chunk, 1, 1);
        let pressed = through + Duration::from_millis(800);
        tap.start_at_press(pressed, PRE_ROLL_DURATION);
        // The next chunk ends 200 ms after the press: not yet a hold.
        let through = ingest_chunks(&mut tap, through, chunk, 2, 1);
        assert!(!tap.become_intentional(through));
        assert!(matches!(
            tap.finish(pressed + Duration::from_millis(299)),
            Finish::Discard
        ));

        let mut held = DictationCapture::new(16_000);
        let through = ingest_chunks(&mut held, capture_time(), chunk, 1, 1);
        held.start_at_press(pressed, PRE_ROLL_DURATION);
        // Released before the next chunk arrives, yet held long enough.
        assert!(held.would_transcribe(pressed + MINIMUM_HOLD_DURATION));
        let through = ingest_chunks(&mut held, through, chunk, 2, 1);
        assert!(!held.become_intentional(through));
        assert!(held.become_intentional(pressed + MINIMUM_HOLD_DURATION));
    }

    #[test]
    fn suppressing_audio_while_dictating_keeps_no_pre_roll() {
        use crate::app_settings::RecordingAudioBehavior::{DoNothing, Duck, Mute, PauseMedia};
        for (behavior, kept) in [(Mute, 0), (PauseMedia, 0), (Duck, 0), (DoNothing, 7_200)] {
            let pre_roll = hotkey_pre_roll(behavior);
            let origin = capture_time();
            let mut warm = DictationCapture::new(16_000);
            warm.ingest(&[0.25; 16_000], origin);
            warm.start_hotkey_at(origin, pre_roll);
            assert_eq!(warm.recorded_from(0).len(), kept, "{behavior:?}");

            // A press 200 ms past the newest audio: with no pre-roll, the
            // audio still to arrive before the press is dropped too.
            let mut ahead = DictationCapture::new(16_000);
            ahead.ingest(&[0.25; 16_000], origin);
            let pressed = origin + Duration::from_millis(200);
            ahead.start_at_press(pressed, pre_roll);
            ahead.ingest(&[0.5; 8_000], origin + Duration::from_millis(500));
            let Finish::Transcribe(clip) = ahead.finish(origin + Duration::from_millis(500)) else {
                panic!("expected transcription")
            };
            assert_eq!(clip.press_samples, kept, "{behavior:?}");
            assert_eq!(clip.samples.len(), kept + 4_800, "{behavior:?}");
        }
    }

    #[test]
    fn a_reported_effect_raises_the_head_from_the_recorded_timeline() {
        let origin = capture_time();
        let mut capture = DictationCapture::new(16_000);
        capture.start_hotkey_at(origin, Duration::ZERO);
        capture.ingest(&[0.0; 8_000], origin + Duration::from_millis(500));
        let recording = capture.recording.as_mut().unwrap();

        // The effect landed 400 ms into the clip: 6,400 samples plus the
        // 40 ms speaker-to-microphone margin.
        let head = recording
            .note_suppression_through(origin + Duration::from_millis(400))
            .expect("the head grows");
        assert_eq!(recording.output_suppression_through, 7_040);
        assert_eq!(head, opening_head::ignored_head(Duration::ZERO, 7_040));
        // A report at or behind it changes nothing.
        assert_eq!(
            recording.note_suppression_through(origin + Duration::from_millis(400)),
            None
        );
        // A report handled before its audio arrived projects forward (bounded).
        assert_eq!(
            recording.note_suppression_through(origin + Duration::from_millis(600)),
            Some(opening_head::ignored_head(Duration::ZERO, 10_240))
        );
    }

    #[test]
    fn delayed_release_removes_audio_captured_after_the_physical_release() {
        let mut capture = DictationCapture::new(16_000);
        let origin = capture_time();
        capture.ingest(&vec![0.25; 16_000], origin);
        capture.start_at(origin);
        for index in 1..=12 {
            capture.ingest(
                &vec![index as f32; 1_600],
                origin + Duration::from_millis(index * 100),
            );
        }

        let Finish::Transcribe(clip) = capture.finish(origin + Duration::from_secs(1)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 1_450);
        assert!(!clip.samples.contains(&11.0));
        assert!(!clip.samples.contains(&12.0));
    }

    #[test]
    fn release_tail_keeps_audio_through_the_tail_and_no_further() {
        let mut capture = DictationCapture::new(16_000);
        let origin = capture_time();
        capture.ingest(&vec![0.25; 16_000], origin);
        capture.start_at(origin);
        for index in 1..=14 {
            capture.ingest(
                &vec![index as f32; 1_600],
                origin + Duration::from_millis(index * 100),
            );
        }

        let Finish::Transcribe(clip) =
            capture.finish_with_tail(origin + Duration::from_secs(1), POST_RELEASE_TAIL)
        else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 1_650);
        assert_eq!(clip.samples.last(), Some(&12.0));
        assert!(!clip.samples.contains(&13.0));
        assert_eq!(clip.tail_samples, 3_200);
        // Press to release: no pre-roll, no tail.
    }

    #[test]
    fn a_long_release_tail_never_feeds_the_stream_past_the_clip() {
        // A release whose last word runs into the tail makes the audio owner
        // wait for the stop tone plus speech after it before it keeps the base
        // tail (the default Classic stop sound is 428 ms). Everything captured
        // meanwhile is audio the clip trims, so the stream must not hear it:
        // the engine refuses a stream fed well past the clip and transcribes
        // the whole clip instead.
        let (engine, commands) = TranscriptionEngine::for_test();
        let origin = capture_time();
        let mut capture = DictationCapture::new(16_000);
        capture.ingest(&vec![0.0; 16_000], origin);
        capture.start_at(origin);
        let released = origin + Duration::from_secs(1);
        let mut through = origin;
        while through < released {
            through = through + Duration::from_millis(20);
            capture.ingest(&tone(0.3, 320).collect::<Vec<_>>(), through);
        }
        assert!(capture.become_intentional(origin + MINIMUM_HOLD_DURATION));
        capture.begin_stream(&engine);
        // The finish begins here, as the audio owner's does.
        capture.limit_stream_to(released, POST_RELEASE_TAIL);
        let stop_tone = Duration::from_millis(428);
        while through < released + stop_tone {
            through = through + Duration::from_millis(20);
            capture.ingest(&tone(0.3, 320).collect::<Vec<_>>(), through);
        }
        let mut tail = None;
        while through < released + MAX_RELEASE_TAIL {
            if let ReleaseTail::Through(kept) = capture.release_tail(released, stop_tone) {
                tail = Some(kept);
                break;
            }
            through = through + Duration::from_millis(20);
            capture.ingest(&vec![0.0; 320], through);
        }
        // Speech ran into the tail, and the tail still settled on its base
        // once the tone was over.
        assert_eq!(tail, Some(POST_RELEASE_TAIL));
        let Finish::Transcribe(clip) = capture.finish_with_tail(released, POST_RELEASE_TAIL) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 1_650);
        let (fed, begun, _) = stream_traffic(&commands);
        assert_eq!(begun, 1);
        assert!(
            fed.len() <= clip.samples.len(),
            "the stream heard {} samples but the clip keeps {}",
            fed.len(),
            clip.samples.len()
        );
    }

    /// Records `sound(ms)` (milliseconds from the release, which is 1 s after
    /// the press) in 20 ms chunks and asks for the release tail after each
    /// one, as a capture loop does. Returns the tail it settled on, where the
    /// audio had reached when it did, and the finished clip.
    fn release_tail_for(
        sound: impl Fn(f64) -> f32,
        stop_tone: Duration,
    ) -> (Duration, Duration, DictationClip) {
        let mut capture = DictationCapture::new(16_000);
        let origin = capture_time();
        capture.ingest(&vec![0.0; 16_000], origin);
        capture.start_at(origin);
        let released = origin + Duration::from_secs(1);
        for chunk in 1..=100_u64 {
            let start = (chunk - 1) * 320;
            let samples = (start..start + 320)
                .map(|index| sound(index as f64 / 16.0 - 1_000.0))
                .collect::<Vec<_>>();
            let through = origin + Duration::from_millis(chunk * 20);
            capture.ingest(&samples, through);
            if through < released {
                continue;
            }
            match capture.release_tail(released, stop_tone) {
                ReleaseTail::Waiting { growing } => {
                    assert!(
                        growing || through < released + POST_RELEASE_TAIL,
                        "the base tail waits for its own audio only"
                    );
                }
                ReleaseTail::Through(tail) => {
                    let Finish::Transcribe(clip) = capture.finish_with_tail(released, tail) else {
                        panic!("expected transcription");
                    };
                    return (tail, through.duration_since(released), clip);
                }
            }
        }
        panic!("the tail never settled");
    }

    /// A 180 Hz voice at -13 dBFS between `from` and `to` ms.
    fn voice(from: f64, to: f64) -> impl Fn(f64) -> f32 {
        move |ms| {
            if (from..to).contains(&ms) {
                0.3 * (2.0 * std::f64::consts::PI * 180.0 * ms / 1_000.0).sin() as f32
            } else {
                0.0
            }
        }
    }

    #[test]
    fn a_word_said_through_the_release_keeps_the_tail_open_until_it_ends() {
        // #1101: the last word ran 350 ms past the release.
        let (tail, waited, clip) = release_tail_for(voice(-800.0, 350.0), Duration::ZERO);
        assert!(
            (Duration::from_millis(500)..=Duration::from_millis(540)).contains(&tail),
            "{tail:?}"
        );
        assert!(waited <= tail + Duration::from_millis(40), "{waited:?}");
        // The whole word is in the clip: 450 ms pre-roll, 1 s, then the tail.
        let word_end = (450 + 1_000 + 340) * 16;
        assert!(clip.samples.len() > word_end);
        assert!(
            clip.samples[word_end - 320..word_end]
                .iter()
                .any(|sample| sample.abs() > 0.1)
        );
    }

    #[test]
    fn a_release_after_the_speech_keeps_the_base_tail_without_waiting_longer() {
        let (tail, waited, clip) = release_tail_for(voice(-800.0, -60.0), Duration::ZERO);
        assert_eq!(tail, POST_RELEASE_TAIL);
        assert_eq!(waited, POST_RELEASE_TAIL);
        assert_eq!(clip.duration_ms(), 1_650);
    }

    #[test]
    fn a_quiet_release_saves_at_least_120_ms_of_tail_wait() {
        let (tail, waited, clip) = release_tail_for(voice(-800.0, -220.0), Duration::ZERO);
        assert_eq!(tail, Duration::from_millis(40));
        assert!(waited <= Duration::from_millis(80), "{waited:?}");
        assert_eq!(clip.duration_ms(), 1_490);
        // The last voiced samples remain in the finished clip.
        assert!(
            clip.samples[(450 + 760) * 16..(450 + 780) * 16]
                .iter()
                .any(|sample| sample.abs() > 0.1)
        );
    }

    /// Deterministic latency benchmark: elapsed microphone time, not build
    /// time or scheduler jitter. End-to-end paste latency is a separate bench.
    #[test]
    fn release_tail_latency_budget() {
        let mut waits = Vec::new();
        for pause_ms in [180.0, 200.0, 220.0, 250.0, 300.0] {
            let (tail, waited, _) = release_tail_for(voice(-800.0, -pause_ms), Duration::ZERO);
            assert_eq!(tail, Duration::from_millis(40));
            waits.push(waited);
        }
        waits.sort();
        assert!(waits[waits.len() / 2] <= Duration::from_millis(80));
        assert!(POST_RELEASE_TAIL - waits[waits.len() - 1] >= Duration::from_millis(120));
    }

    #[test]
    fn a_short_release_tail_never_feeds_the_stream_past_the_clip() {
        let (engine, commands) = TranscriptionEngine::for_test();
        let origin = capture_time();
        let released = origin + Duration::from_secs(1);
        let mut capture = DictationCapture::new(16_000);
        capture.ingest(&vec![0.0; 16_000], origin);
        capture.start_at(origin);
        for chunk in 1..=50_u64 {
            let samples: Vec<_> = ((chunk - 1) * 320..chunk * 320)
                .map(|index| voice(-800.0, -220.0)(index as f64 / 16.0 - 1_000.0))
                .collect();
            capture.ingest(&samples, origin + Duration::from_millis(chunk * 20));
        }
        assert!(capture.become_intentional(origin + MINIMUM_HOLD_DURATION));
        capture.begin_stream(&engine);
        capture.limit_stream_to(released, POST_RELEASE_TAIL);
        // A whole 200 ms callback arrives at once. The stream must stop
        // at the shortest possible tail even before the decision is made.
        capture.ingest(&[0.0; 3_200], released + POST_RELEASE_TAIL);
        let ReleaseTail::Through(tail) = capture.release_tail(released, Duration::ZERO) else {
            panic!("quiet tail should be decided");
        };
        assert_eq!(tail, Duration::from_millis(40));
        let Finish::Transcribe(clip) = capture.finish_with_tail(released, tail) else {
            panic!("expected transcription");
        };
        let (fed, begun, _) = stream_traffic(&commands);
        assert_eq!(begun, 1);
        assert!(fed.len() <= clip.samples.len());
        assert_eq!(clip.duration_ms(), 1_490);
    }

    /// A person who finished speaking before releasing waits only the
    /// silence they already had. Talking right up to the release keeps the
    /// base tail, and speech that carries on still grows it.
    #[test]
    fn release_tail_follows_the_silence_before_the_release() {
        let (tail, waited, _) = release_tail_for(voice(-800.0, 0.0), Duration::ZERO);
        assert_eq!(tail, POST_RELEASE_TAIL, "talking up to key-up keeps 200 ms");
        assert_eq!(waited, POST_RELEASE_TAIL);
        let (tail, _, _) = release_tail_for(voice(-800.0, 350.0), Duration::ZERO);
        assert!(
            tail > POST_RELEASE_TAIL && tail <= MAX_RELEASE_TAIL,
            "speech past the release grows the tail: {tail:?}"
        );
    }

    /// A pause before the release is credited against the base tail: 100 ms
    /// of quiet leaves about 100 ms to wait, and a full base tail of quiet
    /// leaves only the shortest fresh-audio tail.
    #[test]
    fn a_pause_before_the_release_shortens_the_wait_by_that_much() {
        let (tail, waited, _) = release_tail_for(voice(-800.0, -100.0), Duration::ZERO);
        assert!(
            (Duration::from_millis(60)..=Duration::from_millis(120)).contains(&tail),
            "{tail:?}"
        );
        assert!(waited <= tail + Duration::from_millis(40), "{waited:?}");
        for pause_ms in [200.0, 220.0] {
            let (tail, waited, _) = release_tail_for(voice(-800.0, -pause_ms), Duration::ZERO);
            assert_eq!(tail, release_tail::MIN_RELEASE_TAIL, "pause {pause_ms} ms");
            assert!(waited <= Duration::from_millis(80), "{waited:?}");
        }
    }

    /// Silence alone is never evidence that a phrase ended: with no speech
    /// heard, the base tail stays and nothing is clipped early.
    #[test]
    fn a_silent_clip_never_shortens_its_tail() {
        let (tail, waited, clip) = release_tail_for(|_| 0.0, Duration::ZERO);
        assert_eq!(tail, POST_RELEASE_TAIL);
        assert_eq!(waited, POST_RELEASE_TAIL);
        assert_eq!(clip.duration_ms(), 1_650);
    }

    #[test]
    fn a_short_pause_only_receives_its_measured_silence_credit() {
        let (tail, waited, _) = release_tail_for(voice(-800.0, -120.0), Duration::ZERO);
        assert!((Duration::from_millis(80)..=Duration::from_millis(120)).contains(&tail));
        assert!(waited >= tail && waited <= tail + Duration::from_millis(40));
    }

    #[test]
    fn renewed_energy_after_key_up_cancels_the_short_tail() {
        let (tail, _, clip) = release_tail_for(
            |ms| voice(-800.0, -220.0)(ms) + voice(20.0, 170.0)(ms),
            Duration::ZERO,
        );
        assert!(tail >= POST_RELEASE_TAIL);
        assert!(
            clip.samples[(450 + 1_140) * 16..(450 + 1_160) * 16]
                .iter()
                .any(|sample| sample.abs() > 0.1)
        );
    }

    #[test]
    fn low_snr_trailing_consonants_are_not_treated_as_quiet() {
        // Room at -78 dBFS, trailing energy at -67 dBFS: below the speech
        // cutoff, but clearly above the stricter quiet threshold.
        let oscillation = |ms: f64, db: f64, hz: f64| {
            (10_f64.powf(db / 20.0)
                * 2_f64.sqrt()
                * (2.0 * std::f64::consts::PI * hz * ms / 1_000.0).sin()) as f32
        };
        for onset in [-80.0, 0.0, 20.0] {
            let (tail, waited, clip) = release_tail_for(
                |ms| {
                    oscillation(ms, -78.0, 90.0)
                        + voice(-800.0, -220.0)(ms)
                        + if (onset..170.0).contains(&ms) {
                            oscillation(ms, -67.0, 2_400.0)
                        } else {
                            0.0
                        }
                },
                Duration::ZERO,
            );
            assert_eq!(tail, POST_RELEASE_TAIL, "onset {onset}");
            assert!(waited >= POST_RELEASE_TAIL);
            assert!(
                clip.samples[(450 + 1_140) * 16..(450 + 1_160) * 16]
                    .iter()
                    .any(|sample| sample.abs() > 0.0004)
            );
        }
    }

    #[test]
    fn quiet_tail_waits_for_classified_audio_at_every_input_rate() {
        for rate in [8_000, 16_000, 44_100, 48_000] {
            let mut capture = DictationCapture::new(rate);
            let origin = capture_time();
            capture.start_at(origin);
            let released = origin + Duration::from_secs(1);
            let mut decided = None;
            for chunk in 1..=65_u64 {
                let frames = rate as u64 / 50;
                let samples: Vec<_> = ((chunk - 1) * frames..chunk * frames)
                    .map(|index| {
                        voice(-800.0, -220.0)(index as f64 * 1_000.0 / rate as f64 - 1_000.0)
                    })
                    .collect();
                let through = origin + Duration::from_millis(chunk * 20);
                capture.ingest(&samples, through);
                if through >= released
                    && let ReleaseTail::Through(tail) =
                        capture.release_tail(released, Duration::ZERO)
                {
                    decided = Some((tail, through.duration_since(released)));
                    break;
                }
            }
            let (tail, waited) = decided.expect("resampled quiet audio settles");
            assert_eq!(tail, Duration::from_millis(40), "rate {rate}");
            assert!(
                waited <= Duration::from_millis(160),
                "rate {rate}: {waited:?}"
            );
        }
    }

    #[test]
    fn speech_that_carries_on_stops_the_tail_at_its_cap() {
        let (tail, waited, clip) = release_tail_for(voice(-800.0, 5_000.0), Duration::ZERO);
        assert_eq!(tail, MAX_RELEASE_TAIL);
        assert_eq!(waited, MAX_RELEASE_TAIL);
        assert_eq!(clip.duration_ms(), 2_050);
    }

    #[test]
    fn the_stop_tone_or_a_key_click_never_grows_the_tail() {
        let speech = voice(-800.0, -60.0);
        // The wood stop sound (225 ms), loud and late through the output.
        let stop_tone = Duration::from_millis(225);
        let with_tone = |ms: f64| {
            let tone = if (30.0..255.0).contains(&ms) {
                let decay = 1.0 - (ms - 30.0) / 225.0;
                (0.4 * decay * (2.0 * std::f64::consts::PI * 880.0 * ms / 1_000.0).sin()) as f32
            } else {
                0.0
            };
            speech(ms) + tone
        };
        let (tail, _, _) = release_tail_for(with_tone, stop_tone);
        assert_eq!(tail, POST_RELEASE_TAIL);
        // A key click: 15 ms of noise right at the end of the base tail.
        let with_click = |ms: f64| {
            let click = if (185.0..200.0).contains(&ms) {
                if (ms * 16.0) as i64 % 2 == 0 {
                    0.8
                } else {
                    -0.8
                }
            } else {
                0.0
            };
            speech(ms) + click
        };
        let (tail, waited, _) = release_tail_for(with_click, stop_tone);
        assert_eq!(tail, POST_RELEASE_TAIL);
        assert_eq!(waited, POST_RELEASE_TAIL);
        // Speech still going once the tone is over does grow the tail.
        let (tail, _, _) =
            release_tail_for(|ms| with_tone(ms) + voice(150.0, 450.0)(ms), stop_tone);
        assert!(tail > Duration::from_millis(450), "{tail:?}");
    }

    #[test]
    fn the_stop_tone_in_the_tail_does_not_make_silence_transcribe() {
        let mut capture = DictationCapture::new(16_000);
        let origin = capture_time();
        capture.start_at(origin);
        let released = origin + Duration::from_secs(1);
        capture.ingest(&vec![0.0; 16_000], released);
        capture.ingest(
            &tone(0.1, 3_200).collect::<Vec<_>>(),
            released + POST_RELEASE_TAIL,
        );
        let Finish::Transcribe(clip) = capture.finish_with_tail(released, POST_RELEASE_TAIL) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 1_200);
        assert!(clip.is_near_silent());
    }

    #[test]
    fn short_tap_discards_on_its_physical_release_despite_the_tail() {
        let origin = capture_time();
        let mut capture = DictationCapture::new(16_000);
        capture.start_at(origin);
        capture.ingest(&vec![0.5; 16_000], origin + Duration::from_secs(1));
        // The tail would carry the boundary past the hold threshold.
        assert!(!capture.would_transcribe(origin + Duration::from_millis(299)));
        assert!(matches!(
            capture.finish_with_tail(origin + Duration::from_millis(299), POST_RELEASE_TAIL),
            Finish::Discard
        ));
        assert!(!capture.is_recording());
    }

    #[test]
    fn minimum_hold_uses_source_event_times_after_a_processing_stall() {
        let origin = capture_time();
        let mut short = DictationCapture::new(16_000);
        short.start_at(origin);
        short.ingest(&vec![0.5; 16_000], origin + Duration::from_secs(2));
        assert!(matches!(
            short.finish(origin + Duration::from_millis(299)),
            Finish::Discard
        ));

        let mut accepted = DictationCapture::new(16_000);
        accepted.start_at(origin);
        accepted.ingest(&vec![0.5; 16_000], origin + Duration::from_secs(2));
        assert!(matches!(
            accepted.finish(origin + MINIMUM_HOLD_DURATION),
            Finish::Transcribe(_)
        ));
    }

    #[test]
    fn pending_input_extends_history_for_an_arbitrary_coordinator_stall() {
        let mut capture = DictationCapture::new(16_000);
        let origin = capture_time();
        capture.ingest(&vec![0.25; 16_000], origin + Duration::from_secs(1));
        let pressed_at = origin + Duration::from_secs(1);
        for second in 2..=31 {
            capture.ingest_with_pending(
                &vec![second as f32; 16_000],
                origin + Duration::from_secs(second),
                Some(pressed_at),
            );
        }

        capture.start_at(pressed_at);
        capture.ingest(&vec![32.0; 16_000], origin + Duration::from_secs(32));
        assert_eq!(capture.ring.len(), 160_000);
        assert_eq!(capture.ring.front(), Some(&23.0));
        assert_eq!(capture.ring.back(), Some(&32.0));

        let Finish::Transcribe(clip) = capture.finish(origin + Duration::from_secs(31)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 30_450);
        assert_eq!(clip.samples.first(), Some(&0.25));
    }

    #[test]
    fn pending_zero_sentinel_caps_warm_ring_retention() {
        let mut capture = DictationCapture::new(16_000);
        // Simulate hours of machine uptime with a CaptureInstant::ZERO sentinel
        // (e.g. from TapDisabled) sitting in oldest_pending.
        let uptime = CaptureInstant::from_nanos(10 * 3_600 * 1_000_000_000);
        for second in 0..75 {
            capture.ingest_with_pending(
                &vec![second as f32; 16_000],
                uptime + Duration::from_secs(second),
                Some(CaptureInstant::ZERO),
            );
        }
        assert_eq!(
            capture.ring.len(),
            samples_for(MAX_TIMELINE_BUFFER_DURATION, 16_000)
        );
        assert_eq!(capture.ring.front(), Some(&15.0));
        assert_eq!(capture.ring.back(), Some(&74.0));
    }

    #[test]
    fn warm_buffer_accepts_chunks_before_reaching_capacity() {
        let mut capture = DictationCapture::new(16_000);
        capture.keep_warm(&[0.25; 480]);
        capture.keep_warm(&[0.5; 480]);
        assert_eq!(capture.ring.len(), 960);
    }

    #[test]
    fn intentional_hold_includes_pre_roll_and_parakeet_padding() {
        let mut capture = DictationCapture::new(16_000);
        capture.keep_warm(&vec![0.25; 16_000]);
        let start = capture_time();
        capture.start(start);
        let _ = capture.push(&vec![0.5; 8_000], start + Duration::from_millis(500));
        let Finish::Transcribe(clip) = capture.finish(start + Duration::from_millis(500)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 950);
        let samples = clip.into_parakeet_samples();
        assert_eq!(samples.len(), 24_000);
        assert_eq!(samples[0], 0.25);
        assert!(samples.contains(&0.5));
    }

    #[test]
    fn capture_continues_past_sixty_seconds_until_explicitly_finished() {
        let mut capture = DictationCapture::new(16_000);
        let start = capture_time();
        capture.start(start);
        let _ = capture.push(&vec![0.5; 61 * 16_000], start + Duration::from_secs(61));

        let Finish::Transcribe(clip) = capture.finish(start + Duration::from_secs(61)) else {
            panic!("expected transcription")
        };
        assert_eq!(clip.duration_ms(), 61_000);
    }

    #[test]
    fn resampling_flushes_the_end_of_the_recording() {
        for (sample_rate, input_len) in [
            (44_100, 1_337),
            (44_100, 4_410),
            (48_000, 1_024),
            (48_000, 4_800),
        ] {
            let mut recording = Recording::new(capture_time(), sample_rate);
            recording.push(&vec![0.5; input_len]);
            let samples = recording.finish(None);
            let expected = input_len * PARAKEET_SAMPLE_RATE as usize / sample_rate as usize;

            assert_eq!(samples.len(), expected);
            assert!(samples.last().is_some_and(|sample| *sample > 0.25));
        }
    }

    /// Speech with pauses ending near 4.3 s and 9.3 s, at `sample_rate`.
    fn paused_speech(sample_rate: u32) -> Vec<f32> {
        let speech = crate::transcription::pause_segmenter::tests::utterance(
            &[(4_000, 1_000), (4_000, 1_000), (2_000, 0)],
            -70.0,
        );
        let ratio = f64::from(PARAKEET_SAMPLE_RATE) / f64::from(sample_rate);
        let frames = speech.len() * sample_rate as usize / PARAKEET_SAMPLE_RATE as usize;
        (0..frames)
            .map(|frame| {
                let position = frame as f64 * ratio;
                let index = position as usize;
                let next = speech.get(index + 1).copied().unwrap_or(speech[index]);
                let fraction = (position - index as f64) as f32;
                speech[index] * (1.0 - fraction) + next * fraction
            })
            .collect()
    }

    /// Audio handed to streams, in order, and the streams cancelled.
    fn stream_traffic(
        commands: &std::sync::mpsc::Receiver<crate::transcription::engine::Command>,
    ) -> (Vec<f32>, usize, usize) {
        use crate::transcription::engine::Command;
        let (mut fed, mut begun, mut cancelled) = (Vec::new(), 0, 0);
        for command in commands.try_iter() {
            match command {
                Command::Begin { .. } => begun += 1,
                Command::Feed { samples, .. } => fed.extend(samples),
                Command::Cancel { .. } => cancelled += 1,
                _ => {}
            }
        }
        (fed, begun, cancelled)
    }

    #[test]
    fn resampled_clips_keep_the_last_word_through_a_delayed_release() {
        for sample_rate in [44_100, 48_000] {
            let audio = paused_speech(sample_rate);
            // Release 300 ms before the audio ends, inside the final word,
            // after the chunk carrying that audio and its tail has arrived.
            let released_ms = audio.len() as u64 * 1_000 / u64::from(sample_rate) - 300;
            let kept_ms = released_ms + POST_RELEASE_TAIL.as_millis() as u64;
            let kept = kept_ms as usize * sample_rate as usize / 1_000;
            let expected = resample_for_parakeet(&audio[..kept], sample_rate);
            let mut clips = Vec::new();
            for streamed in [false, true] {
                let (engine, commands) = TranscriptionEngine::for_test();
                let mut capture = DictationCapture::new(sample_rate);
                let start = capture_time();
                capture.start(start);
                assert!(capture.become_intentional(start + MINIMUM_HOLD_DURATION));
                if streamed {
                    capture.begin_stream(&engine);
                }
                let mut through = start;
                for chunk in audio.chunks(sample_rate as usize / 100) {
                    through = through + Duration::from_millis(10);
                    capture.ingest(chunk, through);
                }
                let Finish::Transcribe(mut clip) = capture.finish_with_tail(
                    start + Duration::from_millis(released_ms),
                    POST_RELEASE_TAIL,
                ) else {
                    panic!("expected transcription")
                };
                let stream = clip.take_stream();
                assert_eq!(stream.is_some(), streamed);
                let (fed, begun, cancelled) = stream_traffic(&commands);
                drop(stream);
                assert_eq!((begun, cancelled), (usize::from(streamed), 0));
                // The stream saw exactly the clip's audio, in order, plus at
                // most the audio captured after the release's tail.
                let shared = fed.len().min(clip.samples.len());
                assert_eq!(fed[..shared], clip.samples[..shared], "{sample_rate} Hz");
                assert!(fed.len() <= clip.samples.len() + 16_000 / 4);
                assert_eq!(fed.len() > clip.samples.len() / 2, streamed);
                assert_eq!(clip.samples.len(), expected.len(), "{sample_rate} Hz");
                // Only the final 10 ms may differ: the clip's resampler saw the
                // real audio after the tail where the reference saw silence.
                let settled = expected.len() - 160;
                assert!(
                    clip.samples[..settled]
                        .iter()
                        .zip(&expected[..settled])
                        .all(|(clip, expected)| (clip - expected).abs() < 1e-4),
                    "{sample_rate} Hz streamed={streamed} lost audio before the tail ended"
                );
                clips.push(clip.samples);
            }
            assert!(
                clips[0] == clips[1],
                "{sample_rate} Hz: streaming changed the clip"
            );
        }
    }

    #[test]
    fn a_stream_starts_with_the_backlog_and_feeds_in_blocks() {
        let (engine, commands) = TranscriptionEngine::for_test();
        let mut capture = DictationCapture::new(16_000);
        capture.keep_warm(&vec![0.25; 16_000]);
        let start = capture_time();
        capture.start(start);
        assert!(!capture.is_streaming());
        // Toggle and Linux open the stream before the hold threshold.
        capture.begin_stream(&engine);
        capture.begin_stream(&engine);
        assert!(capture.is_streaming());
        let (fed, begun, _) = stream_traffic(&commands);
        assert_eq!(begun, 1, "a recording opens one stream");
        assert_eq!(fed.len(), 7_200, "the 450 ms pre-roll is fed at once");
        capture.ingest(&[0.5; 1_600], start + Duration::from_millis(100));
        assert!(
            stream_traffic(&commands).0.is_empty(),
            "100 ms waits for a block"
        );
        capture.ingest(&[0.5; 1_600], start + Duration::from_millis(200));
        assert_eq!(stream_traffic(&commands).0.len(), 3_200);
    }

    #[test]
    fn live_text_follows_the_recording_and_never_outlives_it() {
        use crate::transcription::engine::Command;
        let said = |stable: &str| Partial {
            stable: stable.into(),
            tentative: String::new(),
        };
        let begun = |commands: &std::sync::mpsc::Receiver<Command>| {
            commands
                .try_iter()
                .find_map(|command| match command {
                    Command::Begin { partials, .. } => partials,
                    _ => None,
                })
                .expect("live text gives the stream a slot")
        };
        let (engine, commands) = TranscriptionEngine::for_test();
        let engine = engine.with_live_text();
        let start = capture_time();
        let mut capture = DictationCapture::new(16_000);
        assert_eq!(capture.take_partial(), None, "no recording, no text");
        capture.start(start);
        assert!(capture.become_intentional(start + MINIMUM_HOLD_DURATION));
        capture.begin_stream(&engine);
        let first = begun(&commands);
        capture.ingest(&[0.5; 16_000], start + Duration::from_secs(1));
        assert_eq!(
            capture.take_partial(),
            None,
            "nothing until the model publishes"
        );
        first.publish(said("so the plan"));
        assert_eq!(capture.take_partial(), Some(said("so the plan")));
        assert_eq!(capture.take_partial(), None);

        // Finishing hands the stream to the clip; the capture shows nothing,
        // even when the old stream publishes again while it finishes.
        let Finish::Transcribe(mut clip) = capture.finish(start + Duration::from_secs(1)) else {
            panic!("expected transcription")
        };
        first.publish(say_more());
        assert_eq!(capture.take_partial(), None);

        // The next capture starts empty and shows only its own text.
        capture.start(start + Duration::from_secs(2));
        assert!(capture.become_intentional(start + Duration::from_secs(3)));
        capture.begin_stream(&engine);
        let second = begun(&commands);
        assert_eq!(capture.take_partial(), None, "no text carried over");
        first.publish(said("stale"));
        assert_eq!(capture.take_partial(), None);
        second.publish(said("next"));
        assert_eq!(capture.take_partial(), Some(said("next")));

        // A cancelled recording (a lost microphone) drops its text.
        second.publish(said("next one"));
        capture.cancel();
        assert_eq!(capture.take_partial(), None);
        drop(clip.take_stream());

        fn say_more() -> Partial {
            Partial {
                stable: "so the plan for today".into(),
                tentative: " is".into(),
            }
        }
    }

    #[test]
    fn the_plate_follows_the_decision_made_when_the_stream_opened() {
        use crate::transcription::engine::Command;
        let (engine, commands) = TranscriptionEngine::for_test();
        let engine = engine.with_live_text();
        let start = capture_time();
        let mut capture = DictationCapture::new(16_000);
        capture.start(start);
        assert!(capture.become_intentional(start + MINIMUM_HOLD_DURATION));
        capture.begin_stream(&engine);
        let partials = commands
            .try_iter()
            .find_map(|command| match command {
                Command::Begin { partials, .. } => partials,
                _ => None,
            })
            .expect("a stream");
        capture.ingest(&[0.5; 16_000], start + Duration::from_secs(1));
        // The decision is the recording's, captured when the stream opened;
        // a later toggle never re-decides it.
        capture
            .recording
            .as_mut()
            .expect("recording")
            .show_live_text = false;
        partials.publish(Partial {
            stable: "hello".into(),
            tentative: String::new(),
        });
        assert_eq!(
            capture.report_live_text().map(|partial| partial.stable),
            Some("hello".into())
        );
        assert!(
            capture
                .recording
                .as_ref()
                .expect("recording")
                .live_text
                .is_none(),
            "the plate needs the decision made when the stream opened"
        );
    }

    #[test]
    fn short_taps_cancellation_and_unstreamable_models_end_the_stream() {
        let (engine, commands) = TranscriptionEngine::for_test();
        let start = capture_time();
        let mut short = DictationCapture::new(16_000);
        short.start(start);
        short.begin_stream(&engine);
        short.ingest(&[0.5; 1_600], start + Duration::from_millis(100));
        assert!(matches!(
            short.finish(start + Duration::from_millis(100)),
            Finish::Discard
        ));
        assert_eq!(stream_traffic(&commands).2, 1, "a short tap cancels");

        let mut cancelled = DictationCapture::new(16_000);
        cancelled.start(start);
        assert!(cancelled.become_intentional(start + MINIMUM_HOLD_DURATION));
        cancelled.begin_stream(&engine);
        cancelled.ingest(&[0.5; 16_000], start + Duration::from_secs(1));
        cancelled.cancel();
        assert!(!cancelled.is_streaming());
        let (_, _, cancels) = stream_traffic(&commands);
        assert_eq!(cancels, 1, "a cancelled recording cancels its stream");

        let (offline, commands) = TranscriptionEngine::for_test_without_streaming();
        let mut capture = DictationCapture::new(16_000);
        capture.start(start);
        capture.begin_stream(&offline);
        assert!(!capture.is_streaming());
        capture.ingest(&[0.5; 16_000], start + Duration::from_secs(1));
        let Finish::Transcribe(mut clip) = capture.finish(start + Duration::from_secs(1)) else {
            panic!("expected transcription")
        };
        assert!(clip.take_stream().is_none());
        assert!(clip.take_pause_chunks().is_none());
        assert!(commands.try_iter().next().is_none());
    }

    #[test]
    fn each_counted_capture_warms_the_model_once_before_its_audio() {
        use crate::transcription::engine::Command;
        use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

        let (engine, commands) = TranscriptionEngine::for_test_with_selection(
            TranscriptionSelection {
                model: TranscriptionModelId::ParakeetUnifiedEnglish,
                language: "en".into(),
            },
            true,
        );
        let engine = engine.with_prewarm();
        let start = capture_time();
        let mut capture = DictationCapture::new(16_000);
        for round in 0..2 {
            let started = start + Duration::from_secs(10 * round);
            capture.start(started);
            assert!(capture.become_intentional(started + MINIMUM_HOLD_DURATION));
            capture.begin_stream(&engine);
            capture.ingest(&[0.1; 1_600], started + Duration::from_millis(500));
            capture.begin_stream(&engine);
            let queued: Vec<_> = commands.try_iter().collect();
            assert!(
                matches!(queued.as_slice(), [Command::Prewarm]),
                "one warm-up per capture, before any audio"
            );
            capture.cancel();
            let _ = commands.try_iter().count();
        }
    }

    #[test]
    fn unified_english_without_live_text_uses_pause_chunks_only_for_long_captures() {
        use crate::transcription::engine::Command;
        use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};
        use crate::transcription::pause_segmenter::tests::utterance;

        let (engine, commands) = TranscriptionEngine::for_test_with_selection(
            TranscriptionSelection {
                model: TranscriptionModelId::ParakeetUnifiedEnglish,
                language: "en".into(),
            },
            true,
        );
        let start = capture_time();

        // Short capture (~6 s): PauseChunks attaches, sends ZERO commands,
        // and clip finishes on the single-clip path.
        let mut capture = DictationCapture::new(16_000);
        capture.start(start);
        assert!(capture.become_intentional(start + MINIMUM_HOLD_DURATION));
        capture.begin_stream(&engine);
        assert!(!capture.is_streaming());
        let short_audio = utterance(&[(3_000, 600), (2_500, 0)], -70.0);
        let mut through = start;
        for chunk in short_audio.chunks(1_600) {
            through = through + Duration::from_millis(100);
            capture.ingest(chunk, through);
        }
        assert!(
            commands.try_iter().next().is_none(),
            "short dictation must send zero commands before release"
        );
        let Finish::Transcribe(mut clip) = capture.finish(through) else {
            panic!("expected transcription")
        };
        assert!(clip.take_stream().is_none());
        let short_chunks = clip.take_pause_chunks().expect("pause chunks handle");
        assert_eq!(short_chunks.submitted_chunks(), 0);
        drop(short_chunks);
        assert!(
            commands.try_iter().next().is_none(),
            "dropping unused pause chunks sends no CancelChunks"
        );

        // Medium capture (~7.5 s with an 800 ms pause after 5.2 s): seals 1
        // chunk while held rather than waiting for key-up.
        let med_start = through + Duration::from_secs(1);
        capture.start(med_start);
        assert!(capture.become_intentional(med_start + MINIMUM_HOLD_DURATION));
        capture.begin_stream(&engine);
        let med_audio = utterance(&[(5_200, 800), (1_500, 0)], -70.0);
        let mut through = med_start;
        for chunk in med_audio.chunks(1_600) {
            through = through + Duration::from_millis(100);
            capture.ingest(chunk, through);
        }
        let queued: Vec<_> = commands.try_iter().collect();
        assert_eq!(queued.len(), 1);
        assert!(matches!(queued[0], Command::PreEncodeChunk(_)));

        // Cancelling aborts and notifies the engine cleanly.
        capture.cancel();
        assert!(matches!(
            commands.try_recv(),
            Ok(Command::CancelChunks { .. })
        ));
    }

    #[test]
    fn early_live_stream_reopens_from_sample_zero_when_screen_terms_land() {
        use crate::transcription::engine::Command;
        use crate::transcription::models::{TranscriptionModelId, TranscriptionSelection};

        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
        let (engine, commands) = TranscriptionEngine::for_test_with_selection(
            TranscriptionSelection {
                model: TranscriptionModelId::ParakeetUnifiedEnglish,
                language: "en".into(),
            },
            true,
        );
        let engine = engine.with_live_text();
        let start = capture_time();
        let mut capture = DictationCapture::new(16_000);
        capture.start(start);
        assert!(capture.become_intentional(start + MINIMUM_HOLD_DURATION));
        capture.ingest(&vec![0.1; 3_200], start + Duration::from_millis(200));
        capture.begin_stream(&engine);

        // Screen read lands 200 ms into hold, before any partial or 1 s cutoff.
        crate::dictation::screen_vocabulary::set_live_for_test(&["Qdrant", "OpenCode"]);
        capture.ingest(&vec![0.2; 3_200], start + Duration::from_millis(400));
        capture.begin_stream(&engine);

        let Finish::Transcribe(mut clip) = capture.finish(start + Duration::from_millis(400))
        else {
            panic!("expected transcription");
        };
        let stream = clip.take_stream().expect("reopened stream");
        assert_eq!(stream.heard_screen_terms(), ["Qdrant", "OpenCode"]);
        assert_eq!(stream.fed(), 6_400);

        let events: Vec<_> = commands.try_iter().collect();
        assert!(
            events
                .iter()
                .any(|cmd| matches!(cmd, Command::Cancel { stream: 1 })),
            "empty first stream should be cancelled"
        );
        assert!(
            events.iter().any(|cmd| matches!(
                cmd,
                Command::Begin { stream: 2, screen_terms, .. }
                    if screen_terms == &["Qdrant", "OpenCode"]
            )),
            "second stream should open with screen terms"
        );
        drop(stream);
        crate::dictation::screen_vocabulary::set_live_for_test(&[]);
    }

    #[test]
    fn hands_free_capture_caps_samples_at_thirty_minutes_and_auto_finishes_cleanly() {
        assert_eq!(MAX_RECORDING_SAMPLES, 16_000 * 60 * 30);
        let mut capture = DictationCapture::new(16_000);
        let origin = CaptureInstant::from_nanos(1_000_000_000);
        capture.start_programmatic_at(origin);
        assert!(capture.is_recording());
        assert!(!capture.is_at_limit());

        // Feed 29 minutes in 1-minute blocks: still below the 30-minute cap.
        let minute = vec![0.25_f32; 16_000 * 60];
        for m in 1..=29u64 {
            capture.ingest(&minute, origin + Duration::from_secs(m * 60));
        }
        assert!(!capture.is_at_limit());
        assert!(!capture.take_limit_reached());
        assert!(capture.finish_if_at_limit().is_none());

        // Minute 30 hits the cap; extra audio beyond 30 minutes is ignored.
        capture.ingest(&minute, origin + Duration::from_secs(30 * 60));
        assert!(capture.is_at_limit());
        assert!(capture.take_limit_reached());
        assert!(
            !capture.take_limit_reached(),
            "auto-finish notification fires once per capture"
        );
        capture.ingest(&minute, origin + Duration::from_secs(31 * 60));
        assert_eq!(capture.recorded_from(0).len(), MAX_RECORDING_SAMPLES);

        let clip = capture
            .finish_if_at_limit()
            .expect("auto-finishes cleanly at 30 minutes");
        assert!(!capture.is_recording());
        let samples = clip.into_transcription_samples();
        assert_eq!(samples.len(), MAX_RECORDING_SAMPLES);
    }
}
