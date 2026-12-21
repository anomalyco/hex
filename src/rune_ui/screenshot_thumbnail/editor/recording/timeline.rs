//! Recording timeline. All times are microseconds in the original recording.
//! Coordinates are local to the well. The shell positions the optional frame row separately.

use rune::{Color, Cursor, Drag, El, Phase, Tx, el, row, text};

use super::super::Shot;
use crate::rune_ui::capture_capsule::ink::layer;
use crate::rune_ui::capture_capsule::surface::measure;
use crate::rune_ui::controls::Paint;

const HANDLE_INSET: f32 = 6.0;
const RULER: f32 = 24.0 + 8.0;
const HANDLE_WIDTH: f32 = 10.0;
const PLAYHEAD_RISE: f32 = 9.0;
const PREVIEW_PAD: f32 = 5.0;
const PREVIEW_LABEL: f32 = 20.0;
const VIDEO: f32 = 56.0;
const GAP: f32 = 4.0;
const WAVE: f32 = 26.0;
const REACH: f32 = 12.0;
const FRAME_LABEL: f32 = 19.0;
const FRAME_PAD: f32 = 2.0;
const SECOND: u64 = 1_000_000;

#[derive(Clone, Copy)]
pub(crate) struct Frame<'a> {
    pub at_us: u64,
    pub shot: Option<&'a Shot>,
    /// Localized frame number or hover time. Unused for filmstrip cells.
    pub label: &'a str,
}

#[derive(Clone, Copy)]
pub(crate) struct Wave<'a> {
    /// Uniform buckets covering the entire recording, normalized to 0..=1.
    pub peaks: &'a [f32],
    /// Effective gain in 0..=1, zero when muted.
    pub level: f32,
    pub label: &'a str,
}

pub(crate) struct View<'a> {
    pub width: f32,
    pub duration_us: u64,
    pub trim: [u64; 2],
    pub playhead_us: u64,
    pub step_us: u64,
    pub zoom: f32,
    /// Time at the left edge of the visible track.
    pub pan_us: u64,
    /// Sorted by timestamp. Missing pictures leave the track surface visible.
    pub frames: &'a [Frame<'a>],
    /// Microphone then system; None means the source was not recorded.
    pub waves: [Option<Wave<'a>>; 2],
    pub precision: Option<&'a [Frame<'a>; 7]>,
    pub hover: Option<Frame<'a>>,
    /// Distance from the top of the well to the bottom of the preview.
    pub preview_offset: f32,
    /// Also reveal grips during a drag or while stepping with the keyboard.
    pub show_grips: bool,
    /// Accessible names: playhead, trim start, trim end.
    pub labels: [&'a str; 3],
}

impl View<'_> {
    pub(crate) fn geometry(&self) -> Geometry {
        Geometry::new(
            self.width,
            self.duration_us,
            self.zoom,
            self.pan_us,
            self.waves.iter().flatten().count(),
            self.precision.is_some(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Playhead,
    Start,
    End,
}

impl Target {
    fn key(self) -> &'static str {
        match self {
            Self::Playhead => "recording-playhead",
            Self::Start => "recording-trim-start",
            Self::End => "recording-trim-end",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Hover(Option<u64>),
    /// New absolute left edge, in microseconds.
    Pan(u64),
    /// Keyboard, assistive technology, or a precision frame press.
    Set(Target, u64),
    /// Restore pre-gesture state on a cancelled Up.
    Drag {
        target: Target,
        at_us: u64,
        phase: Phase,
        cancelled: bool,
    },
}

#[derive(Clone, Copy, Debug)]
struct Well {
    edge: f32,
    pad: f32,
    grip: f32,
    border: f32,
    stroke: u8,
}

impl Well {
    fn current() -> Self {
        #[cfg(all(hex_live_knobs, target_os = "macos"))]
        if let Some(tuning) = crate::rune_ui::knobs::recording::current() {
            return Self {
                edge: tuning.well_x + HANDLE_INSET,
                pad: tuning.well_y,
                grip: tuning.grip,
                border: tuning.border,
                stroke: tuning.stroke,
            };
        }
        Self {
            edge: 6.0 + HANDLE_INSET,
            pad: rune::tok::space::S2,
            grip: 64.0,
            border: 0.5,
            stroke: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Geometry {
    well: Well,
    width: f32,
    duration: u64,
    span: u64,
    left: u64,
    tracks: f32,
    precision: Option<f32>,
}

impl Geometry {
    pub(crate) fn new(
        width: f32,
        duration_us: u64,
        zoom: f32,
        pan_us: u64,
        lanes: usize,
        precision: bool,
    ) -> Self {
        let well = Well::current();
        let width = width.max(2.0 * well.edge + 1.0);
        let zoom = if zoom.is_nan() {
            1.0
        } else {
            zoom.clamp(1.0, 8.0)
        };
        let span = ((duration_us as f64 / f64::from(zoom)).round() as u64)
            .max(1)
            .min(duration_us);
        let frame_w = (width - 6.0 * GAP) / 7.0;
        let picture = (frame_w - 2.0 * FRAME_PAD).max(0.0) * 116.0 / 220.0;
        let frame_h = picture + 3.0 * FRAME_PAD + FRAME_LABEL;
        Self {
            well,
            width,
            duration: duration_us,
            span,
            left: pan_us.min(duration_us - span),
            tracks: VIDEO + lanes.min(2) as f32 * (GAP + WAVE),
            precision: precision.then_some(frame_h),
        }
    }

    pub(crate) fn precision_height(self) -> Option<f32> {
        self.precision
    }

    pub(crate) fn height(self) -> f32 {
        2.0 * self.well.pad + RULER + self.tracks
    }

    fn track_width(self) -> f32 {
        self.width - 2.0 * self.well.edge
    }

    /// Intentionally returns offscreen coordinates for cropped edges.
    pub(crate) fn x(self, at_us: u64) -> f32 {
        let delta = i128::from(at_us) - i128::from(self.left);
        self.well.edge
            + (delta as f64 / self.span.max(1) as f64 * f64::from(self.track_width())) as f32
    }

    /// Includes the right boundary for the exclusive end handle.
    pub(crate) fn time(self, x: f32) -> u64 {
        let fraction = f64::from(((x - self.well.edge) / self.track_width()).clamp(0.0, 1.0));
        self.left + ((fraction * self.span as f64).round() as u64).min(self.span)
    }

    /// Left edge for a newly zoomed view centered on `at_us`.
    pub(crate) fn centered(self, at_us: u64) -> u64 {
        at_us
            .saturating_sub(self.span / 2)
            .min(self.duration - self.span)
    }

    fn pan(self, delta: f32) -> u64 {
        let offset = (f64::from(delta / self.track_width()) * self.span as f64).round() as i128;
        (i128::from(self.left) - offset).clamp(0, i128::from(self.duration - self.span)) as u64
    }

    fn visible(self, at: u64) -> bool {
        (self.left..=self.left + self.span).contains(&at)
    }

    /// The ruler always seeks, even above overlapping trim handles. On the
    /// tracks, choose the nearer visible handle; split exact ties at center.
    pub(crate) fn hit(self, x: f32, y: f32, trim: [u64; 2]) -> Option<Target> {
        if self.duration == 0
            || !(0.0..=self.width).contains(&x)
            || !(0.0..=self.height()).contains(&y)
        {
            return None;
        }
        if y >= self.well.pad + RULER {
            let distance = |at| {
                if self.visible(at) {
                    (x - self.x(at)).abs()
                } else {
                    f32::INFINITY
                }
            };
            let [a, b] = trim.map(distance);
            if a.min(b) <= REACH {
                return Some(if a < b || (a == b && x <= self.x(trim[0])) {
                    Target::Start
                } else {
                    Target::End
                });
            }
        }
        Some(Target::Playhead)
    }
}

fn bounds(target: Target, [start, end]: [u64; 2], duration: u64) -> [u64; 2] {
    match target {
        Target::Start => [0, end.saturating_sub(1)],
        Target::End => [start.saturating_add(1).min(duration), duration],
        Target::Playhead => [start, end.saturating_sub(1).max(start)],
    }
}

fn seek(trim: [u64; 2], at: u64) -> u64 {
    at.clamp(trim[0], trim[1].saturating_sub(1).max(trim[0]))
}

fn tick_step(g: Geometry) -> u64 {
    // v15 uses whole seconds at fit, then finer divisions while zooming.
    let spacing = if g.span == g.duration { 60.0 } else { 92.0 };
    let minimum = (g.span as f64 * spacing / f64::from(g.track_width())).ceil() as u64;
    let mut scale = 1;
    loop {
        for base in [
            100_000_u64,
            250_000,
            500_000,
            SECOND,
            2 * SECOND,
            5 * SECOND,
        ] {
            let step = base.saturating_mul(scale);
            if step >= minimum && (g.span != g.duration || step >= SECOND) {
                return step;
            }
        }
        scale *= 10;
    }
}

fn ruler(p: Paint, g: Geometry) -> El {
    let step = tick_step(g);
    let font = p.tabular(p.meta());
    let mut ticks = el()
        .absolute(g.well.edge, g.well.pad)
        .size(g.track_width(), RULER)
        .clip_soft(0.0)
        .a11y_hidden();
    let mut at = g.left.div_ceil(step).saturating_mul(step);
    while g.visible(at) && at < g.duration {
        let x = g.x(at) - g.well.edge;
        let seconds = at / SECOND;
        let mut label = format!("{:02}:{:02}", seconds / 60, seconds % 60);
        if step < SECOND {
            label.push_str(&format!(".{:02}", at % SECOND / 10_000));
        }
        let width = measure(&label, font).ceil();
        let left = if at == 0 { x } else { x - width / 2.0 };
        if left >= 0.0 && left + width <= g.track_width() {
            ticks = ticks
                .child(
                    text(label)
                        .absolute(left, 0.0)
                        .font(font)
                        .single_line()
                        .color(p.muted()),
                )
                .child(
                    el().absolute(x, 17.0)
                        .size(1.0, 6.0)
                        .fill(p.k.alpha(p.muted(), 0.32)),
                );
        }
        at = at.saturating_add(step);
    }
    ticks
}

fn nearest<'a>(frames: &[Frame<'a>], at: u64) -> Option<&'a Shot> {
    let i = frames.partition_point(|f| f.at_us < at);
    frames[i.saturating_sub(1)..(i + 1).min(frames.len())]
        .iter()
        .min_by_key(|f| f.at_us.abs_diff(at))
        .and_then(|f| f.shot)
}

fn filmstrip(p: Paint, g: Geometry, frames: &[Frame<'_>]) -> El {
    let w = g.track_width();
    let radius = p.k.radius.sm;
    let mut strip = el()
        .absolute(0.0, 0.0)
        .size(w, VIDEO)
        .radius(radius)
        .fill(p.k.c.layer_02)
        .clip_rounded(radius)
        .a11y_hidden();
    if frames.is_empty() || g.span == 0 {
        return strip;
    }
    // Anchor cells to the recording, not the viewport: panning slides the
    // same thumbnails across the viewport, including partial edge cells.
    let full = g.x(g.duration) - g.x(0);
    let count = (full / 106.0).round().max(4.0) as usize;
    let cell = full / count as f32;
    let origin = g.x(0) - g.well.edge;
    for i in ((-origin / cell).floor() as usize)..count {
        let x = origin + i as f32 * cell;
        if x >= w {
            break;
        }
        let at = (g.duration as f64 * (i as f64 + 0.5) / count as f64) as u64;
        if let Some(shot) = nearest(frames, at) {
            strip = strip.child(
                el().absolute(x.floor(), 0.0)
                    .size((x + cell).ceil() - x.floor(), VIDEO)
                    .pixels_fit(shot.image.pixels(), rune::SurfaceFit::Fill),
            );
        }
    }
    strip
}

fn inset(p: Paint) -> Color {
    let c = p.k.c;
    if p.k.dark {
        c.bg_deep.mix(c.bg_base, 0.5)
    } else {
        c.bg_deep.mix(c.layer_02, 0.625)
    }
}

/// Mix the two status hues toward each other for the quieter blue and teal
/// tracks. Tint the inset from the same ink so the lanes stay distinct.
fn wave_colors(p: Paint, system: bool) -> (Color, Color) {
    let c = p.k.c;
    let blue = c.info.fg;
    let green = c.success.fg;
    match (p.k.dark, system) {
        (true, false) => {
            let hue = blue.mix(green, 0.2);
            (inset(p).mix(hue, 0.07), hue.mix(c.white, 0.1))
        }
        (true, true) => {
            let hue = green.mix(blue, 0.2);
            (inset(p).mix(hue, 0.055), hue.mix(c.white, 0.2))
        }
        (false, false) => {
            let tint = c.info.bg.mix(c.success.bg, 0.25);
            let ink = blue.mix(green, 0.45).mix(c.text_muted, 0.4);
            (tint.mix(ink, 0.025), ink)
        }
        (false, true) => {
            let tint = c.success.bg.mix(c.info.bg, 0.25);
            let ink = green.mix(blue, 0.12).mix(c.text_base, 0.45);
            (tint.mix(ink, 0.04), ink)
        }
    }
}

fn waveform(p: Paint, g: Geometry, wave: Wave<'_>, system: bool, top: f32) -> El {
    let (background, ink) = wave_colors(p, system);
    let w = g.track_width();
    let mut lane = el()
        .absolute(0.0, top)
        .size(w, WAVE)
        .radius(p.k.radius.sm)
        .fill(background)
        .clip_rounded(p.k.radius.sm)
        .role("img")
        .label(wave.label);
    let gain = wave.level.clamp(0.0, 1.0);
    if gain == 0.0 {
        lane = lane.opacity(0.25);
    }
    if wave.peaks.is_empty() || g.duration == 0 {
        return lane;
    }
    let bucket = |x| g.time(g.well.edge + x) as f64 / g.duration as f64 * wave.peaks.len() as f64;
    let bars = (0..(w / 3.0).ceil() as usize).map(|i| {
        let x = i as f32 * 3.0;
        let first = bucket(x).floor() as usize;
        let last = (bucket(x + 3.0).ceil() as usize).min(wave.peaks.len());
        let peak = wave.peaks[first.min(last)..last]
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .min(1.0);
        let mid = WAVE / 2.0;
        let half = (peak * (0.25 + 0.75 * gain) * (mid - 1.0)).max(0.25);
        ([x + 0.75, mid - half], [x + 0.75, mid + half], 1.5)
    });
    lane.children(layer(bars, ink, 0.0))
}

fn tracks(p: Paint, g: Geometry, data: &View<'_>) -> El {
    let w = g.track_width();
    let mut tracks = el()
        .absolute(g.well.edge, g.well.pad + RULER)
        .size(w, g.tracks)
        .child(filmstrip(p, g, data.frames));
    let mut top = VIDEO;
    for (i, wave) in data.waves.iter().enumerate() {
        if let Some(wave) = wave {
            tracks = tracks.child(waveform(p, g, *wave, i == 1, top + GAP));
            top += WAVE + GAP;
        }
    }
    let [a, b] = data.trim.map(|at| (g.x(at) - g.well.edge).clamp(0.0, w));
    for (x, width) in [(0.0, a), (b, w - b)] {
        if width > 0.0 {
            tracks = tracks.child(
                el().absolute(x, 0.0)
                    .size(width, g.tracks)
                    .fill(p.k.alpha(inset(p), if p.k.dark { 0.72 } else { 0.66 })),
            );
        }
    }
    tracks
}

fn needle(p: Paint, g: Geometry, at: u64, ghost: bool) -> El {
    let c = p.k.c;
    let (ink, halo) = if p.k.dark {
        (c.white, p.k.alpha(c.black, 0.33))
    } else {
        (c.bg_contrast, p.k.alpha(c.white, 0.53))
    };
    let height = g.tracks + PLAYHEAD_RISE;
    let mut line = el()
        .absolute(g.x(at) - 1.0, g.well.pad + RULER - PLAYHEAD_RISE)
        .size(2.0, height)
        .fill(halo)
        .child(el().absolute(0.5, 0.0).size(1.0, height).fill(ink))
        .a11y_hidden();
    if ghost {
        return line.opacity(0.45);
    }
    let cap = el()
        .absolute(-4.0, -8.0)
        .size(10.0, 7.0)
        .radius(p.k.radius.xs)
        .fill(ink);
    line = line.child(cap);
    for i in 0..4 {
        let inset = i as f32;
        line = line.child(
            el().absolute(-3.0 + inset, -1.0 + inset)
                .size(8.0 - inset * 2.0, 1.0)
                .fill(ink),
        );
    }
    line
}

fn grip(p: Paint, g: Geometry, at: u64) -> El {
    let h = g.well.grip.min(g.tracks);
    el().absolute(
        g.x(at) - HANDLE_WIDTH / 2.0,
        g.well.pad + RULER + (g.tracks - h) / 2.0,
    )
    .size(HANDLE_WIDTH, h)
    .radius(p.k.radius.md)
    .fill(if p.k.dark {
        p.text()
    } else {
        p.k.c.bg_contrast
    })
    .border(0.5, p.k.c.border_strong)
    .a11y_hidden()
    .child(
        el().absolute(4.0, (h - 12.0) / 2.0)
            .size(2.0, 12.0)
            .fill(p.k.c.bg_base),
    )
}

fn preview(p: Paint, g: Geometry, frame: Frame<'_>, offset: f32) -> El {
    let width = g.width.min(164.0);
    let x = (g.x(frame.at_us) - width / 2.0).clamp(0.0, g.width - width);
    let image_width = width - 2.0 * PREVIEW_PAD;
    let h = if frame.shot.is_some() {
        image_width * 162.0 / 308.0
    } else {
        0.0
    };
    // Float inside the preview, without increasing allocated height.
    let height = h + PREVIEW_LABEL + 2.0 * PREVIEW_PAD;
    let mut bubble = el()
        .absolute(x, -offset - 8.0 - height)
        .size(width, height)
        .radius(p.k.radius.lg)
        .fill(p.k.c.surface_raised)
        .border(0.5, p.k.c.border_base)
        .a11y_hidden();
    for shadow in &p.k.elevation.overlay {
        bubble = bubble.box_shadow(*shadow);
    }
    if let Some(shot) = frame.shot {
        bubble = bubble.child(
            el().absolute(PREVIEW_PAD, PREVIEW_PAD)
                .size(image_width, h)
                .pixels_fit(shot.image.pixels(), rune::SurfaceFit::Fit)
                .clip_rounded(p.k.radius.sm),
        );
    }
    bubble.child(
        row()
            .absolute(0.0, h + PREVIEW_PAD)
            .size(width, PREVIEW_LABEL)
            .center()
            .child(
                text(frame.label)
                    .font(p.tabular(p.k.ty.text_xsmall))
                    .color(p.text())
                    .single_line()
                    .truncate(),
            ),
    )
}

type Handler<S> = fn(&mut S, Event, &mut Tx);

pub(crate) fn precision_view<S: 'static>(
    p: Paint,
    data: &View<'_>,
    emit: Handler<S>,
) -> Option<El> {
    let frames = data.precision?;
    let g = data.geometry();
    let h = g.precision_height()?;
    let w = (g.width - 6.0 * GAP) / 7.0;
    let mut strip = row().absolute(0.0, 0.0).size(g.width, h).gap(GAP);
    for (i, frame) in frames.iter().enumerate() {
        let at = frame.at_us;
        let mut cell = el()
            .key(format!("recording-frame-{i}"))
            .size(w, h)
            .role("button")
            .label(frame.label)
            .focusable(true)
            .cursor(Cursor::Pointer)
            .focus_ring(2.0, 0.0, p.k.c.border_focus)
            .radius(p.k.radius.md)
            .hover(p.k.c.hover)
            .on_press(move |s: &mut S, tx: &mut Tx| emit(s, Event::Set(Target::Playhead, at), tx));
        if i == 3 {
            cell = cell
                .fill(p.k.c.hover)
                .border(1.0, p.text())
                .a11y_selected(true);
        }
        if let Some(shot) = frame.shot {
            cell = cell.child(
                el().absolute(FRAME_PAD, FRAME_PAD)
                    .size(
                        (w - 2.0 * FRAME_PAD).max(0.0),
                        h - FRAME_LABEL - 3.0 * FRAME_PAD,
                    )
                    .pixels_fit(shot.image.pixels(), rune::SurfaceFit::Fit)
                    .clip_rounded(p.k.radius.sm),
            );
        }
        let font = p.tabular(p.meta());
        strip = strip.child(
            cell.child(
                row()
                    .absolute(0.0, h - FRAME_LABEL - FRAME_PAD)
                    .size(w, FRAME_LABEL)
                    .center()
                    .child(
                        text(frame.label)
                            .font(font)
                            .color(if i == 3 { p.text() } else { p.muted() })
                            .single_line()
                            .truncate(),
                    ),
            ),
        );
    }
    Some(strip)
}

fn sliders<S: 'static>(
    mut well: El,
    p: Paint,
    g: Geometry,
    data: &View<'_>,
    emit: Handler<S>,
) -> El {
    let step = data.step_us.max(1);
    let [start, end] = data.trim;
    let [play_label, start_label, end_label] = data.labels;
    for (target, at, label) in [
        (Target::Playhead, data.playhead_us, play_label),
        (Target::Start, start, start_label),
        (Target::End, end, end_label),
    ] {
        let [lo, hi] = bounds(target, data.trim, g.duration);
        let x = g.x(at).clamp(g.well.edge, g.width - g.well.edge);
        let set = move |s: &mut S, value: u64, tx: &mut Tx| {
            emit(s, Event::Set(target, value.clamp(lo, hi)), tx)
        };
        let seconds = |us: u64| us as f64 / SECOND as f64;
        well = well.child(
            el().key(target.key())
                .absolute(x - REACH, g.well.pad + RULER)
                .size(REACH * 2.0, g.tracks)
                .role("slider")
                .label(label)
                .range_value(seconds(at), seconds(lo), seconds(hi))
                .range_step(seconds(step))
                .focusable(true)
                .focus_ring(2.0, 0.0, p.k.c.border_focus)
                .on_step(move |s: &mut S, n, tx| {
                    let delta = step.saturating_mul(u64::from(n.unsigned_abs()));
                    let next = if n < 0 {
                        at.saturating_sub(delta)
                    } else {
                        at.saturating_add(delta)
                    };
                    set(s, next, tx)
                })
                .on_step_limit(move |s: &mut S, end, tx| set(s, if end { hi } else { lo }, tx))
                .on_set_value(move |s: &mut S, value, tx| {
                    set(s, (value * SECOND as f64).round() as u64, tx)
                }),
        );
    }
    well
}

fn input<S: 'static>(g: Geometry, trim: [u64; 2], emit: Handler<S>) -> El {
    el().key("recording-timeline-input")
        .absolute(0.0, 0.0)
        .size(g.width, g.height())
        .hit()
        .cursor(Cursor::ResizeColumn)
        .on_pointer_move_local(move |s: &mut S, e, tx| {
            if !e.pressing {
                emit(s, Event::Hover(Some(seek(trim, g.time(e.x)))), tx);
            }
        })
        .on_hover_change(move |s: &mut S, inside, tx| {
            if !inside {
                emit(s, Event::Hover(None), tx);
            }
        })
        .on_wheel(move |s: &mut S, e, tx| {
            let delta = if e.dx.abs() > e.dy.abs() { e.dx } else { e.dy };
            let left = g.pan(delta);
            if left == g.left || e.cancelled {
                return false;
            }
            emit(s, Event::Pan(left), tx);
            true
        })
        .on_drag(move |s: &mut S, d: &mut Drag, tx| {
            if d.phase == Phase::Down {
                let Some(target) = g.hit(d.x, d.y, trim) else {
                    return;
                };
                tx.focus(target.key(), false);
                // Preserve both the original target and grab offset across
                // redraws, even when handles meet or the viewport pans.
                d.set_data_xy(match target {
                    Target::Start => [1.0, g.x(trim[0]) - d.x],
                    Target::End => [2.0, g.x(trim[1]) - d.x],
                    Target::Playhead => [0.0, 0.0],
                });
            }
            let [kind, offset] = d.data_xy();
            let target = match kind as u8 {
                1 => Target::Start,
                2 => Target::End,
                _ => Target::Playhead,
            };
            let [lo, hi] = bounds(target, trim, g.duration);
            let at_us = match (d.phase, target) {
                (Phase::Down, Target::Start) => trim[0],
                (Phase::Down, Target::End) => trim[1],
                _ => g.time(d.x + offset).clamp(lo, hi),
            };
            let event = Event::Drag {
                target,
                at_us,
                phase: d.phase,
                cancelled: d.cancelled(),
            };
            tx.instant();
            emit(s, event, tx);
        })
}

/// Place in the shell's timeline slot. Leave overflow visible for the peek.
pub(crate) fn view<S: 'static>(p: Paint, data: &View<'_>, emit: Handler<S>) -> El {
    let g = data.geometry();
    let mut root = el()
        .key("recording-timeline")
        .size(g.width, g.height())
        .instant_changes();
    let mut well = el()
        .key("recording-well")
        .absolute(0.0, 0.0)
        .size(g.width, g.height())
        .radius(p.k.radius.lg)
        .fill(inset(p))
        .border(
            g.well.border,
            match g.well.stroke {
                1 => p.k.c.border_base,
                2 => p.k.c.border_strong,
                _ => p.k.c.border_muted,
            },
        )
        .child(ruler(p, g))
        .child(tracks(p, g, data));
    if let Some(frame) = data.hover.filter(|f| g.visible(f.at_us)) {
        let x = g.x(frame.at_us);
        if [data.trim[0], data.trim[1], data.playhead_us]
            .iter()
            .all(|&at| (g.x(at) - x).abs() >= 7.0)
        {
            well = well.child(needle(p, g, frame.at_us, true));
        }
    }
    if g.visible(data.playhead_us) {
        well = well.child(needle(p, g, data.playhead_us, false));
    }
    if data.show_grips || data.hover.is_some() {
        for at in data.trim {
            if g.visible(at) {
                well = well.child(grip(p, g, at));
            }
        }
    }
    if g.duration > 0 {
        // Rune captures the topmost focusable hit without bubbling the drag.
        // Keep one stationary pointer surface above all three moving sliders.
        well = sliders(well, p, g, data, emit).child(input(g, data.trim, emit));
    }
    root = root.child(well);
    if let Some(frame) = data.hover.filter(|f| g.visible(f.at_us)) {
        root = root.child(preview(p, g, frame, data.preview_offset));
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_narrow_track_geometry() {
        let g = Geometry::new(908.0, 4_500_000, 1.0, 0, 2, false);
        assert_eq!(g.height(), 164.0);
        assert_eq!(g.x(0), 12.0);
        assert_eq!(g.x(4_500_000), 896.0);
        assert_eq!(g.time(454.0), 2_250_000);
        assert_eq!(tick_step(g), SECOND);
        let narrow = Geometry::new(345.0, 4_500_000, 1.0, 0, 0, false);
        assert_eq!(narrow.height(), 104.0);
        assert_eq!(narrow.track_width(), 321.0);
        let fine = Geometry::new(908.0, 4_500_000, 1.0, 0, 1, true);
        assert_eq!(fine.height(), 134.0);
        assert!((fine.precision_height().unwrap() - 89.47).abs() < 0.05);
        assert_eq!(fine.hit(12.0, -50.0, [0, 4_500_000]), None);
    }

    #[test]
    fn zoom_clamps_pan_and_preserves_exclusive_end() {
        let g = Geometry::new(908.0, 4_500_000, 2.0, u64::MAX, 2, false);
        assert_eq!(g.time(-50.0), 2_250_000);
        assert_eq!(g.time(1000.0), 4_500_000);
        assert_eq!(g.centered(2_250_000), 1_125_000);
        assert_eq!(g.pan(442.0), 1_125_000);
        assert_eq!(g.pan(-442.0), 2_250_000);
        assert_eq!(seek([900_000, 3_600_000], g.time(1000.0)), 3_599_999);
        assert_eq!(tick_step(g), 250_000);
        for at in [2_250_000, 2_876_543, 4_500_000] {
            assert!(g.time(g.x(at)).abs_diff(at) <= 1);
        }
    }

    #[test]
    fn overlapping_grips_ruler_and_offscreen_edges() {
        let g = Geometry::new(324.0, 300_000, 1.0, 0, 0, false);
        let trim = [100_000, 104_000];
        assert_eq!(g.hit(113.0, 55.0, trim), Some(Target::Start));
        assert_eq!(g.hit(115.0, 55.0, trim), Some(Target::End));
        assert_eq!(g.hit(115.0, 16.0, trim), Some(Target::Playhead));
        let zoomed = Geometry::new(324.0, 300_000, 2.0, 101_000, 0, false);
        assert_eq!(
            zoomed.hit(12.0, 55.0, [100_000, 300_000]),
            Some(Target::Playhead)
        );
    }

    #[test]
    fn empty_and_single_microsecond_recordings() {
        let empty = Geometry::new(0.0, 0, 8.0, 10, 0, false);
        assert_eq!(empty.hit(12.0, 55.0, [0, 0]), None);
        assert_eq!(empty.time(50.0), 0);
        let one = Geometry::new(100.0, 1, 8.0, 1, 0, false);
        assert_eq!(one.time(100.0), 1);
        assert_eq!(seek([0, 1], 1), 0);
        assert_eq!(bounds(Target::End, [0, 1], 1), [1, 1]);
    }
}
