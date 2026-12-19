//! Preview transport: opens Rune's pull-mode output off-thread, checks its health/format, syncs
//! with the movie player's position, clamps speed to 0.25..=2, and applies monitor levels.

use std::sync::{Arc, Mutex};

use super::mix::{
    Clock, RenderShared, audible_ready, frame_at_us, movie_frame_at, render_into, should_reanchor,
    speed_to_q32,
};
use super::window::lock;
use super::{Level, Levels, MAX_SPEED, MIN_SPEED, OUTPUT_CHANNELS, OUTPUT_SAMPLE_RATE};

struct OutputState {
    output: Option<rune::AudioOutput>,
    error: Option<String>,
    playing: bool,
    closed: bool,
}

/// Checks that a Rune output is alive and negotiated the fixed preview format. Pure helper so
/// the failure mapping is covered by offline tests.
pub(super) fn output_health(
    state: rune::AudioOutputState,
    sample_rate: u32,
    channels: u16,
    format: rune::SampleFormat,
) -> Result<(), String> {
    match state {
        rune::AudioOutputState::Paused | rune::AudioOutputState::Playing => {}
        rune::AudioOutputState::Draining => return Err("audio output is draining".into()),
        rune::AudioOutputState::Ended => return Err("audio output ended".into()),
        rune::AudioOutputState::DeviceLost(reason) => {
            return Err(format!("audio output device lost: {reason}"));
        }
        _ => return Err("audio output is unavailable".into()),
    }
    if sample_rate != OUTPUT_SAMPLE_RATE
        || channels != OUTPUT_CHANNELS
        || format != rune::SampleFormat::F32
    {
        return Err(format!(
            "audio output format {sample_rate} Hz, {channels} channels, {format:?} does not match 48000 Hz stereo float"
        ));
    }
    Ok(())
}

/// Owns the cloneable Rune output handle separately from the callback state. Dropping the last
/// handle closes it non-blockingly; the opener thread drops any late result if the preview closed.
pub(super) struct OutputSlot {
    state: Mutex<OutputState>,
}

impl OutputSlot {
    fn new() -> Self {
        Self {
            state: Mutex::new(OutputState {
                output: None,
                error: None,
                playing: false,
                closed: false,
            }),
        }
    }

    fn complete(&self, result: Result<rune::AudioOutput, rune::AudioOutputError>) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        if state.closed {
            return;
        }
        match result {
            Ok(output) => {
                if let Err(message) = output_health(
                    output.state(),
                    output.sample_rate(),
                    output.channels(),
                    output.format(),
                ) {
                    if state.error.is_none() {
                        state.error = Some(message);
                    }
                    return;
                }
                if state.playing {
                    output.play();
                }
                state.output = Some(output);
            }
            Err(error) => {
                state.error = Some(error.to_string());
            }
        }
    }

    fn mark_spawn_failed(&self, message: String) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        if !state.closed && state.error.is_none() {
            state.error = Some(message);
        }
    }

    fn is_closed(&self) -> bool {
        lock(&self.state).closed
    }

    /// Verifies the output is present, alive (not lost/ended/draining), and still 48 kHz stereo
    /// float. Any problem is recorded as the output error and drops the unusable handle.
    fn health(&self) -> bool {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        if state.closed {
            return false;
        }
        let problem = match state.output.as_ref() {
            Some(output) => output_health(
                output.state(),
                output.sample_rate(),
                output.channels(),
                output.format(),
            )
            .err(),
            None => return false,
        };
        if let Some(message) = problem {
            if state.error.is_none() {
                state.error = Some(message);
            }
            let output = state.output.take();
            drop(guard);
            drop(output);
            return false;
        }
        true
    }

    fn is_available(&self) -> bool {
        self.health()
    }

    fn error(&self) -> Option<String> {
        let _ = self.health();
        lock(&self.state).error.clone()
    }

    fn play(&self) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        state.playing = true;
        if let Some(output) = state.output.as_ref() {
            output.play();
        }
    }

    fn pause(&self) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        state.playing = false;
        if let Some(output) = state.output.as_ref() {
            output.pause();
        }
    }

    fn seek(&self, clock: &Clock, movie_frame: i64, speed_q32: u64) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        let resume = state.playing;
        if let Some(output) = state.output.as_ref() {
            if output.is_playing() {
                output.pause();
            }
            output.flush();
            clock.store(0, movie_frame, speed_q32);
            if resume {
                output.play();
            }
        } else {
            clock.store(0, movie_frame, speed_q32);
        }
    }

    fn position(&self) -> (bool, Option<u64>) {
        let state = lock(&self.state);
        match state.output.as_ref() {
            Some(output) => (output.is_playing(), Some(output.accepted_frames())),
            None => (false, None),
        }
    }

    fn accepted_frames(&self) -> Option<u64> {
        let state = lock(&self.state);
        state.output.as_ref().map(|output| output.accepted_frames())
    }

    fn close(&self) {
        let mut guard = lock(&self.state);
        let state = &mut *guard;
        state.closed = true;
        state.playing = false;
        let output = state.output.take();
        drop(guard);
        drop(output);
    }
}

/// Shared preview transport. Callers reach it through [`RecordingAudio`](super::RecordingAudio).
pub(super) struct Preview {
    render: Arc<RenderShared>,
    slot: Arc<OutputSlot>,
}

impl Preview {
    pub(super) fn new(render: Arc<RenderShared>, start_output: bool) -> Self {
        let slot = Arc::new(OutputSlot::new());
        if start_output {
            let open_slot = slot.clone();
            let open_render = render.clone();
            let spawned = std::thread::Builder::new()
                .name("hex-recording-audio-open".into())
                .spawn(move || {
                    if open_slot.is_closed() {
                        return;
                    }
                    let render = open_render;
                    let spec = rune::AudioOutputSpec::new(
                        rune::SampleFormat::F32,
                        OUTPUT_SAMPLE_RATE,
                        OUTPUT_CHANNELS,
                    )
                    .on_render(move |dst, info| {
                        render_into(
                            render.as_ref(),
                            dst,
                            info.frame_index(),
                            info.sample_rate(),
                            info.channels(),
                            info.discontinuity(),
                        )
                    })
                    .app_name("Hex")
                    .stream_name("Recording audio");
                    let result = rune::AudioOutput::open(spec);
                    open_slot.complete(result);
                });
            if let Err(error) = spawned {
                slot.mark_spawn_failed(format!("could not start audio preview: {error}"));
            }
        }
        Self { render, slot }
    }

    pub(super) fn is_available(&self) -> bool {
        audible_ready(&self.render) && self.slot.is_available()
    }

    pub(super) fn error(&self) -> Option<String> {
        self.slot.error().or_else(|| {
            self.render
                .tracks
                .iter()
                .find_map(|track| track.shared.playback_error())
        })
    }

    pub(super) fn play(&self) {
        self.slot.play();
        self.render.notify_streams();
    }

    pub(super) fn pause(&self) {
        self.slot.pause();
    }

    pub(super) fn seek(&self, position_us: u64) {
        let frame = frame_at_us(position_us).clamp(0, self.render.duration_frames);
        let speed_q32 = self.render.speed_q32();
        self.slot.seek(&self.render.clock, frame, speed_q32);
        self.render.focus_streams(frame);
        self.render.notify_streams();
    }

    /// Follows the movie player's position in seconds. While playing, small drift is left to the
    /// shared output clock and drift over 25 ms re-anchors; while paused the clock is placed at
    /// the player's position so the next play starts there.
    pub(super) fn sync(&self, position_secs: f64) {
        if !position_secs.is_finite() {
            return;
        }
        let duration_secs = self.render.duration_us as f64 / 1_000_000.0;
        let seconds = position_secs.clamp(0.0, duration_secs);
        let requested = (seconds * f64::from(OUTPUT_SAMPLE_RATE)).round() as i64;
        let requested = requested.clamp(0, self.render.duration_frames);
        let speed_q32 = self.render.speed_q32();
        let (playing, output_frame) = self.slot.position();
        match output_frame {
            Some(output_frame) if playing => {
                if let Some((anchor_output, anchor_movie, old_q32)) = self.render.clock.snapshot() {
                    let current =
                        movie_frame_at(anchor_output, anchor_movie, old_q32, output_frame);
                    if should_reanchor(current, requested) {
                        self.render.clock.store(output_frame, requested, speed_q32);
                    }
                }
            }
            Some(output_frame) => {
                self.render.clock.store(output_frame, requested, speed_q32);
            }
            None => {
                self.render.clock.store(0, requested, speed_q32);
            }
        }
        self.render.focus_streams(requested);
        self.render.notify_streams();
    }

    pub(super) fn set_speed(&self, speed: f32) {
        if !speed.is_finite() {
            return;
        }
        let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
        let new_q32 = speed_to_q32(speed);
        let Some((anchor_output, anchor_movie, old_q32)) = self.render.clock.snapshot() else {
            return;
        };
        let output_frame = self.slot.accepted_frames().unwrap_or(anchor_output);
        let movie = movie_frame_at(anchor_output, anchor_movie, old_q32, output_frame);
        self.render.set_speed_bits(speed);
        self.render.clock.store(output_frame, movie, new_q32);
        self.render.focus_streams(movie);
        self.render.notify_streams();
    }

    pub(super) fn speed(&self) -> f32 {
        self.render.speed()
    }

    pub(super) fn set_levels(&self, levels: Levels) {
        self.render.levels.set_levels(levels);
    }

    pub(super) fn close(&self) {
        self.slot.close();
    }
}

/// Whether the movie player should be muted: only when a custom preview is available and the
/// recording is not mixed-only.
pub(super) fn preview_mutes_player(mixed_only: bool, preview_available: bool) -> bool {
    !mixed_only && preview_available
}

/// Gain for the movie player in a mixed-only recording; the mixed level applies directly without
/// dual-track headroom.
pub(super) fn mixed_player_gain(level: Level) -> f32 {
    level.gain()
}
