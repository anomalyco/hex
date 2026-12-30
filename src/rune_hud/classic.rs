//! Classic dictation indicator (`Labs › Classic indicator`), restored from
//! `48b588424^` right before `#361`: the 56 × 16 pt warm red recording capsule
//! with its padded red fill, white core beam, and peak-driven red glow, which
//! morphs into a 16 × 16 pt blue transcribing / violet post-processing meridian
//! orb with queued-job dots and a 240 ms completion bloom.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use rune::compose::Frame;

use super::dot_scope::{self, AutoLevel};
use super::hud_placement::{ISLAND_INSET, ISLAND_PAD, Island, Layout};
use super::painter::clear_pass;
use super::spring::{REDUCED_FADE, Spec, Spring};
use super::{DotUniforms, Hud, HudCompositor, ISLAND_RADIUS, NOTCH_RADIUS, Target};
use crate::dictation::indicator::{DictationIndicatorEvent, IndicatorModel};

pub(crate) const CAPSULE_WIDTH: f32 = 56.0;
pub(crate) const CAPSULE_HEIGHT: f32 = 16.0;
const ENTRANCE_ANGULAR_FREQUENCY: f32 = 24.0;
const EXIT_ANGULAR_FREQUENCY: f32 = 24.0;
const GEOMETRY_ANGULAR_FREQUENCY: f32 = 24.0;
const HIDDEN_SCALE: f32 = 0.82;
const HIDDEN_SOFTNESS: f32 = 4.0;
const PROCESSING_MORPH_DURATION: Duration = Duration::from_millis(250);
const COMPLETED_VISIBLE_DURATION: Duration = Duration::from_millis(240);
const FAILED_VISIBLE_DURATION: Duration = Duration::from_millis(600);
const RECORDING_FLASH_HALF_LIFE: Duration = Duration::from_millis(280);
/// The loudness before any meter arrives, dBFS.
const SILENT: f32 = -120.0;
/// How far a speech peak sits above its RMS, dB: the capsule's peak beam
/// reads the peak through the RMS window shifted by this.
const PEAK_CREST: f32 = 9.5;
/// The capsule's auto level: release and noise floor from `48b588424^`.
const CAPSULE_AUTO_RELEASE: f32 = 3.0;
const CAPSULE_NOISE_FLOOR: f32 = -60.0;

#[derive(Clone, Copy, Debug)]
struct ClassicTuning {
    style: f32,
    line_count: f32,
    curvature: f32,
    speed: f32,
    sharpness: f32,
    glow: f32,
    depth: f32,
    light_angle: f32,
    outline: f32,
}

impl Default for ClassicTuning {
    fn default() -> Self {
        Self {
            style: 1.0,
            line_count: 2.0,
            curvature: 0.47,
            speed: 17.08,
            sharpness: 0.29,
            glow: 0.77,
            depth: 0.65,
            light_angle: 0.35,
            outline: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Hidden,
    Recording,
    Transcribing,
    Completed,
    Cancelled,
    Failed,
}

fn active_phase(capturing: bool, pending_jobs: usize) -> Option<Phase> {
    if capturing {
        Some(Phase::Recording)
    } else if pending_jobs > 0 {
        Some(Phase::Transcribing)
    } else {
        None
    }
}

impl Phase {
    fn visible_duration(self) -> Option<Duration> {
        match self {
            Self::Completed => Some(COMPLETED_VISIBLE_DURATION),
            Self::Cancelled => Some(Duration::ZERO),
            Self::Failed => Some(FAILED_VISIBLE_DURATION),
            Self::Hidden | Self::Recording | Self::Transcribing => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum JobPhase {
    Queued,
    Transcribing,
    Processing,
}

/// One classic indicator frame's resolved shader inputs (`48b588424^`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ClassicFrame {
    pub time: f32,
    pub width: f32,
    pub height: f32,
    pub opacity: f32,
    pub scale: f32,
    pub softness: f32,
    pub reveal: f32,
    pub average: f32,
    pub peak: f32,
    pub processing: f32,
    pub post_processing: f32,
    pub capturing: f32,
    pub editing: f32,
    pub queued_count: f32,
    pub line_style: f32,
    pub line_count: f32,
    pub line_curvature: f32,
    pub line_speed: f32,
    pub line_sharpness: f32,
    pub line_glow: f32,
    pub sphere_depth: f32,
    pub light_angle: f32,
    pub sphere_outline: f32,
    pub completion: f32,
    pub recording_flash: f32,
}

fn recording_flash(elapsed: Duration) -> f32 {
    2.0_f32.powf(-elapsed.as_secs_f32() / RECORDING_FLASH_HALF_LIFE.as_secs_f32())
}

fn recording_flash_for(phase: Phase, editing: bool, elapsed: Duration) -> f32 {
    if matches!(phase, Phase::Recording) && !editing {
        recording_flash(elapsed)
    } else {
        0.0
    }
}

/// Classic capsule lifecycle, springs, and auto-level meter (`48b588424^`).
pub(crate) struct ClassicModel {
    phase: Phase,
    capturing: bool,
    editing: bool,
    jobs: BTreeMap<u64, JobPhase>,
    phase_started: Instant,
    shader_time: f32,
    exiting: bool,
    completion_pending: bool,
    target_average: f32,
    target_peak: f32,
    average: Spring,
    peak: Spring,
    width: Spring,
    opacity: Spring,
    visual_scale: Spring,
    softness: Spring,
    processing: Spring,
    post_processing: Spring,
    tuning: ClassicTuning,
    loudness: f32,
    auto: AutoLevel,
    demo_voice: Option<f32>,
    active: bool,
}

impl ClassicModel {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            phase: Phase::Hidden,
            capturing: false,
            editing: false,
            jobs: BTreeMap::new(),
            phase_started: now,
            shader_time: 0.0,
            exiting: true,
            completion_pending: false,
            target_average: 0.0,
            target_peak: 0.0,
            average: Spring::at(0.0),
            peak: Spring::at(0.0),
            width: Spring::at(CAPSULE_WIDTH),
            opacity: Spring::at(0.0),
            visual_scale: Spring::at(HIDDEN_SCALE),
            softness: Spring::at(HIDDEN_SOFTNESS),
            processing: Spring::at(0.0),
            post_processing: Spring::at(0.0),
            tuning: ClassicTuning::default(),
            loudness: SILENT,
            auto: AutoLevel::default(),
            demo_voice: None,
            active: false,
        }
    }

    pub(crate) fn active(&self) -> bool {
        self.active
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn recording(&self) -> bool {
        matches!(self.phase, Phase::Recording)
    }

    /// Hard-clears state when Labs › Classic indicator is switched off.
    pub(crate) fn reset(&mut self) {
        self.capturing = false;
        self.editing = false;
        self.jobs.clear();
        self.phase = Phase::Hidden;
        self.exiting = true;
        self.completion_pending = false;
        self.loudness = SILENT;
        self.demo_voice = None;
        self.opacity.jump(0.0);
        self.visual_scale.jump(HIDDEN_SCALE);
        self.softness.jump(HIDDEN_SOFTNESS);
        self.active = false;
    }

    /// Picks up an already-running capture or transcription if the user turns
    /// Labs › Classic indicator on mid-flight.
    pub(crate) fn adopt(&mut self, model: &IndicatorModel, now: Instant, reduce: bool) {
        match model.status() {
            Some("Recording") => {
                self.handle(&DictationIndicatorEvent::Started, now, reduce);
                if model.is_demo() {
                    self.handle(&DictationIndicatorEvent::DemoVoice, now, reduce);
                }
            }
            Some("Transcribing") => {
                self.handle(&DictationIndicatorEvent::Started, now, reduce);
                self.handle(
                    &DictationIndicatorEvent::Submitted { job_id: 0 },
                    now,
                    reduce,
                );
            }
            Some("Failed") => {
                self.handle(
                    &DictationIndicatorEvent::Failed { message: None },
                    now,
                    reduce,
                );
            }
            _ => {}
        }
    }

    pub(crate) fn handle(&mut self, event: &DictationIndicatorEvent, now: Instant, reduce: bool) {
        match event {
            DictationIndicatorEvent::Holding(_) | DictationIndicatorEvent::ConfigureDotScope(_) => {
                return;
            }
            _ => {}
        }
        self.active = true;
        match event {
            DictationIndicatorEvent::Holding(_) | DictationIndicatorEvent::ConfigureDotScope(_) => {
                unreachable!()
            }
            DictationIndicatorEvent::Reset => {
                self.capturing = false;
                self.editing = false;
                self.jobs.clear();
                self.phase = Phase::Hidden;
                self.completion_pending = false;
                self.loudness = SILENT;
                self.demo_voice = None;
                self.freeze_visual_state();
            }
            DictationIndicatorEvent::DemoVoice => {
                self.demo_voice = Some(0.0);
            }
            DictationIndicatorEvent::Started => {
                // The entrance starts fully transparent and eases in. Nothing
                // of the show itself is late: Rune commits this frame and
                // draws it into the retained macOS panel at alpha zero before
                // ordering the panel in (`show_fading` → `refresh_for_reveal_at`
                // → `warm_frame`), so the first frame the screen gets is this
                // one, never a stale or blank one. The fade is the entrance,
                // and it is deliberate.
                self.demo_voice = None;
                self.capturing = true;
                self.editing = false;
                self.phase = Phase::Recording;
                self.phase_started = now;
                self.shader_time = 0.0;
                self.exiting = false;
                self.completion_pending = false;
                self.target_average = 0.0;
                self.target_peak = 0.0;
                self.average.jump(0.0);
                self.peak.jump(0.0);
                self.width.jump(CAPSULE_WIDTH);
                self.opacity.jump(0.0);
                self.visual_scale
                    .jump(if reduce { 1.0 } else { HIDDEN_SCALE });
                self.softness
                    .jump(if reduce { 0.0 } else { HIDDEN_SOFTNESS });
                self.processing.jump(0.0);
                self.post_processing.jump(0.0);
                self.loudness = SILENT;
            }
            DictationIndicatorEvent::Meter { average, peak } => {
                self.loudness = dot_scope::loudness(*average);
                if self.capturing {
                    let peak = dot_scope::loudness(*peak) - PEAK_CREST;
                    self.target_peak = self.auto.level(peak, CAPSULE_NOISE_FLOOR);
                }
            }
            DictationIndicatorEvent::Submitted { job_id } => {
                self.capturing = false;
                self.editing = false;
                self.jobs.insert(*job_id, JobPhase::Queued);
                self.show_pipeline(now);
            }
            DictationIndicatorEvent::Transcribing { job_id } => {
                if let Some(phase) = self.jobs.get_mut(job_id) {
                    *phase = JobPhase::Transcribing;
                    self.show_pipeline(now);
                }
            }
            DictationIndicatorEvent::Processing { job_id } => {
                if let Some(phase) = self.jobs.get_mut(job_id) {
                    *phase = JobPhase::Processing;
                    self.show_pipeline(now);
                }
            }
            DictationIndicatorEvent::Discarded => {
                self.finish_capture(now, Phase::Hidden);
            }
            DictationIndicatorEvent::Cancelled => {
                self.finish_capture(now, Phase::Cancelled);
            }
            DictationIndicatorEvent::JobCompleted { job_id } => {
                self.finish_job(*job_id, now, Phase::Completed);
            }
            DictationIndicatorEvent::JobCancelled { job_id } => {
                self.finish_job(*job_id, now, Phase::Cancelled);
            }
            DictationIndicatorEvent::JobFailed { job_id, .. } => {
                self.finish_job(*job_id, now, Phase::Failed);
            }
            DictationIndicatorEvent::Failed { .. } => {
                self.finish_capture(now, Phase::Failed);
            }
        }
    }

    fn finish_capture(&mut self, now: Instant, empty_phase: Phase) {
        self.capturing = false;
        self.editing = false;
        if !matches!(empty_phase, Phase::Hidden) {
            self.phase_started = now;
        }
        self.completion_pending = false;
        self.freeze_visual_state();
        if self.jobs.is_empty() {
            self.phase = empty_phase;
        } else {
            self.show_pipeline(now);
        }
    }

    fn show_pipeline(&mut self, now: Instant) {
        let Some(phase) = active_phase(self.capturing, self.jobs.len()) else {
            return;
        };
        self.phase = phase;
        if matches!(phase, Phase::Recording) {
            return;
        }
        self.phase_started = now;
        self.completion_pending = false;
        self.target_average = 0.0;
        self.target_peak = 0.0;
    }

    fn finish_job(&mut self, job_id: u64, now: Instant, terminal: Phase) {
        if self.jobs.remove(&job_id).is_none() {
            return;
        }
        if active_phase(self.capturing, self.jobs.len()).is_some() {
            self.show_pipeline(now);
            return;
        }
        if matches!(terminal, Phase::Completed) {
            self.phase = Phase::Transcribing;
            self.phase_started = now;
            self.completion_pending = true;
        } else {
            self.phase = terminal;
            self.phase_started = now;
            self.completion_pending = false;
            self.freeze_visual_state();
        }
    }

    fn freeze_visual_state(&mut self) {
        self.target_average = self.average.x;
        self.target_peak = self.peak.x;
        self.average.v = 0.0;
        self.peak.v = 0.0;
        self.width.v = 0.0;
        self.processing.v = 0.0;
        self.post_processing.v = 0.0;
    }

    pub(crate) fn step(&mut self, now: Instant, dt: f32, reduce: bool) -> ClassicFrame {
        let dt = dt.clamp(1.0 / 240.0, 1.0 / 20.0);
        if self.completion_pending
            && now.saturating_duration_since(self.phase_started) >= PROCESSING_MORPH_DURATION
        {
            self.width.jump(CAPSULE_HEIGHT);
            self.processing.jump(1.0);
            self.phase = Phase::Completed;
            self.phase_started = now;
            self.completion_pending = false;
            self.freeze_visual_state();
        }
        if !reduce {
            self.shader_time += dt;
        }
        let elapsed = now.saturating_duration_since(self.phase_started);
        let terminal_finished = self
            .phase
            .visible_duration()
            .is_some_and(|duration| elapsed >= duration);
        let visible = !matches!(self.phase, Phase::Hidden) && !terminal_finished;
        if !visible && !self.exiting {
            // Reversing an in-flight entrance velocity would briefly grow or sharpen the HUD.
            self.opacity.v = 0.0;
            self.visual_scale.v = 0.0;
            self.softness.v = 0.0;
            self.exiting = true;
        }
        let (target_width, target_processing) = match self.phase {
            Phase::Recording => (CAPSULE_WIDTH, 0.0),
            Phase::Transcribing => (CAPSULE_HEIGHT, 1.0),
            Phase::Hidden | Phase::Completed | Phase::Cancelled | Phase::Failed => {
                (self.width.x, self.processing.x)
            }
        };
        let target_post_processing = if self
            .jobs
            .first_key_value()
            .is_some_and(|(_, phase)| matches!(phase, JobPhase::Processing))
        {
            1.0
        } else {
            0.0
        };

        let loudness = match &mut self.demo_voice {
            Some(time) => {
                *time += dt;
                let db = dot_scope::demo_loudness(*time);
                if self.capturing {
                    self.target_peak = self.auto.level(db, CAPSULE_NOISE_FLOOR);
                }
                db
            }
            None => self.loudness,
        };
        if self.capturing && matches!(self.phase, Phase::Recording) {
            self.target_average =
                self.auto
                    .step(loudness, dt, CAPSULE_AUTO_RELEASE, CAPSULE_NOISE_FLOOR);
        }

        let meter_average_spec = Spec::from_omega(22.0);
        let meter_peak_spec = Spec::from_omega(26.0);
        let geometry_spec = Spec::from_omega(GEOMETRY_ANGULAR_FREQUENCY);
        let visibility_frequency = if visible {
            ENTRANCE_ANGULAR_FREQUENCY
        } else {
            EXIT_ANGULAR_FREQUENCY
        };
        let visibility_spec = Spec::from_omega(visibility_frequency);

        self.average
            .step_to(self.target_average, meter_average_spec, dt);
        self.peak.step_to(self.target_peak, meter_peak_spec, dt);
        if reduce {
            self.width.jump(target_width);
            self.processing.jump(target_processing);
            self.post_processing.jump(target_post_processing);
            self.opacity
                .step_to(if visible { 1.0 } else { 0.0 }, REDUCED_FADE, dt);
            self.visual_scale.jump(1.0);
            self.softness.jump(0.0);
        } else {
            self.width.step_to(target_width, geometry_spec, dt);
            self.processing
                .step_to(target_processing, geometry_spec, dt);
            self.post_processing
                .step_to(target_post_processing, geometry_spec, dt);
            self.opacity
                .step_to(if visible { 1.0 } else { 0.0 }, visibility_spec, dt);
            self.visual_scale.step_to(
                if visible { 1.0 } else { HIDDEN_SCALE },
                visibility_spec,
                dt,
            );
            self.softness.step_to(
                if visible { 0.0 } else { HIDDEN_SOFTNESS },
                visibility_spec,
                dt,
            );
        }
        self.target_peak *= 0.91_f32.powf(dt * 60.0);

        let opacity = self.opacity.x.clamp(0.0, 1.0);
        let frame = ClassicFrame {
            time: self.shader_time,
            width: self.width.x,
            height: CAPSULE_HEIGHT,
            opacity,
            scale: self.visual_scale.x.max(0.01),
            softness: self.softness.x.clamp(0.0, HIDDEN_SOFTNESS),
            reveal: opacity,
            average: self.average.x.clamp(0.0, 1.0),
            peak: self.peak.x.clamp(0.0, 1.0),
            processing: self.processing.x.clamp(0.0, 1.0),
            post_processing: self.post_processing.x.clamp(0.0, 1.0),
            capturing: if self.capturing { 1.0 } else { 0.0 },
            editing: if self.editing { 1.0 } else { 0.0 },
            queued_count: if self.capturing {
                self.jobs.len() as f32
            } else {
                self.jobs.len().saturating_sub(1) as f32
            },
            line_style: self.tuning.style,
            line_count: self.tuning.line_count,
            line_curvature: self.tuning.curvature,
            line_speed: if reduce { 0.0 } else { self.tuning.speed },
            line_sharpness: self.tuning.sharpness,
            line_glow: self.tuning.glow,
            sphere_depth: self.tuning.depth,
            light_angle: self.tuning.light_angle,
            sphere_outline: self.tuning.outline,
            completion: if matches!(self.phase, Phase::Completed) {
                (elapsed.as_secs_f32() / COMPLETED_VISIBLE_DURATION.as_secs_f32()).clamp(0.0, 1.0)
            } else {
                0.0
            },
            recording_flash: recording_flash_for(self.phase, self.editing, elapsed),
        };

        let exit_spec = if reduce {
            REDUCED_FADE
        } else {
            Spec::from_omega(EXIT_ANGULAR_FREQUENCY)
        };
        self.active = visible
            || !self.opacity.settled(exit_spec, 0.002)
            || (!reduce && !self.visual_scale.settled(exit_spec, 0.002))
            || (!reduce && !self.softness.settled(exit_spec, 0.02));
        frame
    }
}

fn classic_island_shape(island: Island, frame: &ClassicFrame) -> [f32; 4] {
    let [notch_width, notch_height] = island.notch;
    let pad = ISLAND_PAD as f32;
    let grow = frame.reveal;
    let half_width = notch_width / 2.0;
    let open_half_width = (frame.width / 2.0 + ISLAND_INSET as f32).max(half_width);
    let open_height = notch_height + 2.0 * pad + frame.height;
    let height = notch_height + (open_height - notch_height) * grow;
    [
        half_width + (open_half_width - half_width) * grow,
        height,
        island.top,
        (NOTCH_RADIUS + (ISLAND_RADIUS - NOTCH_RADIUS) * grow.min(1.0)).min(height / 2.0),
    ]
}

impl DotUniforms {
    /// Packs `ClassicFrame` into `DotUniforms` for `classic_indicator_fragment`
    /// without altering `DotUniforms`'s layout or `dot_scope_fragment`.
    pub(crate) fn classic(frame: &ClassicFrame, layout: Layout, target: Target) -> Self {
        let in_island = layout.island.is_some_and(|island| !island.ears);
        let mut center = layout.center;
        if layout.anchor_left {
            center[0] += frame.width * layout.fit / 2.0;
        }
        Self {
            resolution: [target.viewport[2], target.viewport[3]],
            backing_scale: target.scale.max(0.01),
            width: frame.width,
            height: frame.height,
            opacity: frame.opacity,
            scale: frame.scale,
            softness: frame.softness,
            pitch: frame.time,
            columns: frame.average,
            rows: frame.peak,
            glow: frame.processing,
            grid: frame.post_processing,
            live: frame.capturing,
            cool: frame.editing,
            dark: frame.queued_count,
            base: [
                frame.line_style,
                frame.line_count,
                frame.line_curvature,
                frame.line_speed,
            ],
            core: [
                frame.line_sharpness,
                frame.line_glow,
                frame.sphere_depth,
                frame.light_angle,
            ],
            plate: [
                frame.sphere_outline,
                frame.completion,
                frame.recording_flash,
                0.0,
            ],
            rim: [0.0; 4],
            shadow: [0.0; 4],
            plate_layout: [
                center[0],
                center[1],
                layout.fit,
                if in_island { 1.0 } else { 0.0 },
            ],
            island: layout
                .island
                .filter(|island| !island.ears)
                .map_or([0.0; 4], |island| classic_island_shape(island, frame)),
            field: [0.0; 4],
            ears: [0.0; 4],
            glass: [0.0; 4],
            wing: [0.0; 4],
        }
    }
}

/// Renders one frame of the classic indicator while Labs › Classic indicator is on.
pub(super) fn render(compositor: &mut HudCompositor, f: &mut Frame<'_, Hud>, target: Target) {
    let reduce = f.rt.reduced_motion();
    let now = Instant::now();
    let hud = &mut f.rt.state;
    hud.reduce = reduce;
    if !hud.in_classic {
        hud.in_classic = true;
        hud.classic.adopt(&hud.model, now, reduce);
    }

    #[cfg(target_os = "macos")]
    {
        let mut stale_ui = false;
        if hud.hover.ui_visible() || hud.hover.ui_built() {
            stale_ui = hud.hover.ui_built();
            hud.hover.reset(hud.this.as_ref());
        }
        let drawn = hud
            .classic
            .active()
            .then(|| hud.classic.step(now, f.dt as f32, reduce));
        let active = hud.classic.active();
        hud.animating.store(active, Ordering::Release);
        if !active {
            hud.fade_out();
            if stale_ui {
                f.rt.invalidate();
            }
            drop(clear_pass(f.encoder, f.target));
            return;
        }
        let (Some(drawn), layout) = (drawn, hud.layout) else {
            if stale_ui {
                f.rt.invalidate();
            }
            drop(clear_pass(f.encoder, f.target));
            return;
        };
        if stale_ui {
            f.rt.invalidate();
        }
        let p = super::painter(&mut compositor.gpu, f);
        let uniforms = p.write_classic(&drawn, layout, target, |buffer, data| {
            f.write_buffer(buffer, 0, data)
        });
        p.draw_classic(f.device, f.encoder, f.target, &uniforms);
    }

    #[cfg(not(target_os = "macos"))]
    {
        let drawn = if hud.classic.active() {
            #[cfg(target_os = "windows")]
            let dt = super::windows_pacing::wall_dt(hud.stepped_at, now, f.dt as f32);
            #[cfg(not(target_os = "windows"))]
            let dt = f.dt as f32;
            let frame = hud.classic.step(now, dt, reduce);
            #[cfg(target_os = "windows")]
            {
                hud.stepped_at = Some(now);
            }
            Some(frame)
        } else {
            None
        };
        let active = hud.classic.active();
        hud.animating.store(active, Ordering::Release);
        if active {
            hud.follow_pointer(Instant::now());
        }
        if !active {
            hud.fade_out();
            drop(clear_pass(f.encoder, f.target));
            return;
        }
        let (Some(drawn), layout) = (drawn, hud.layout) else {
            drop(clear_pass(f.encoder, f.target));
            return;
        };
        #[cfg(target_os = "windows")]
        {
            hud.last_drawn = Some(now);
        }
        let mut gpu = compositor
            .gpu
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        gpu.generation = gpu.generation.wrapping_add(1);
        let p = super::painter(&mut gpu.painter, f);
        let uniforms = p.write_classic(&drawn, layout, target, |buffer, data| {
            f.write_buffer(buffer, 0, data)
        });
        p.draw_classic(f.device, f.encoder, f.target, &uniforms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(model: &mut ClassicModel, start: Instant, from: f32, seconds: f32) -> Vec<ClassicFrame> {
        (0..(seconds * 60.0) as usize)
            .map(|n| {
                let at = start + Duration::from_secs_f32(from + n as f32 / 60.0);
                model.step(at, 1.0 / 60.0, false)
            })
            .collect()
    }

    #[test]
    fn a_hot_microphone_still_moves_the_classic_capsule() {
        let start = Instant::now();
        let mut model = ClassicModel::new(start);
        model.handle(&DictationIndicatorEvent::Started, start, false);
        let mut levels = Vec::new();
        for n in 0..360 {
            let t = n as f32 / 60.0;
            let now = start + Duration::from_secs_f32(t);
            let db = -18.0 + 6.0 * (t * 4.0 * std::f32::consts::TAU).sin();
            let rms = 10_f32.powf(db / 20.0);
            model.handle(
                &DictationIndicatorEvent::Meter {
                    average: rms,
                    peak: (rms * 3.0).min(1.0),
                },
                now,
                false,
            );
            let frame = model.step(now, 1.0 / 60.0, false);
            if t > 2.0 {
                levels.push(frame.average);
            }
        }
        let low = levels.iter().copied().fold(f32::MAX, f32::min);
        let high = levels.iter().copied().fold(0.0, f32::max);
        assert!(high - low > 0.35, "the level swings {low}..{high}");
    }

    #[test]
    fn classic_dictation_records_morphs_to_orb_blooms_and_settles() {
        let start = Instant::now();
        let mut model = ClassicModel::new(start);
        assert!(!model.recording());
        model.handle(&DictationIndicatorEvent::Started, start, false);
        assert!(model.recording());
        let recording = run(&mut model, start, 0.0, 0.5);
        let last = recording.last().unwrap();
        assert!((last.width - CAPSULE_WIDTH).abs() < 0.1);
        assert_eq!(last.height, CAPSULE_HEIGHT);
        assert!(last.opacity > 0.98 && last.processing == 0.0 && last.capturing == 1.0);

        let at = start + Duration::from_millis(500);
        model.handle(&DictationIndicatorEvent::Submitted { job_id: 1 }, at, false);
        model.handle(
            &DictationIndicatorEvent::Processing { job_id: 1 },
            at + Duration::from_millis(100),
            false,
        );
        let mid = run(&mut model, start, 0.6, 0.25);
        let mid_last = mid.last().unwrap();
        assert!(mid_last.width < 20.0, "morphs toward 16 pt orb");
        assert!(mid_last.processing > 0.9);
        assert!(mid_last.post_processing > 0.9, "violet post-processing");

        let done_at = start + Duration::from_millis(900);
        model.handle(
            &DictationIndicatorEvent::JobCompleted { job_id: 1 },
            done_at,
            false,
        );
        let rest = run(&mut model, start, 0.9, 2.0);
        assert!(rest.iter().any(|f| f.completion > 0.0));
        assert!(!model.active(), "settled out of sight");
    }

    #[test]
    fn recording_flash_and_queued_jobs_match_classic_contract() {
        let samples =
            [0, 70, 280, 560, 1_120].map(|millis| recording_flash(Duration::from_millis(millis)));
        assert_eq!(samples[0], 1.0);
        assert!(samples.windows(2).all(|pair| pair[0] > pair[1]));
        assert!((samples[2] - 0.5).abs() < 0.000_1);
        assert!((samples[3] - 0.25).abs() < 0.000_1);
        assert!(samples[4] < 0.07);

        let start = Instant::now();
        let mut model = ClassicModel::new(start);
        model.handle(&DictationIndicatorEvent::Started, start, false);
        model.handle(
            &DictationIndicatorEvent::Submitted { job_id: 1 },
            start,
            false,
        );
        model.handle(
            &DictationIndicatorEvent::Submitted { job_id: 2 },
            start,
            false,
        );
        let frame = model.step(start + Duration::from_millis(16), 1.0 / 60.0, false);
        assert_eq!(frame.queued_count, 1.0);
        model.handle(&DictationIndicatorEvent::Started, start, false);
        let while_capturing = model.step(start + Duration::from_millis(32), 1.0 / 60.0, false);
        assert_eq!(while_capturing.queued_count, 2.0);
    }
}
