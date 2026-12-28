//! Arrow geometry, handle hit-testing, and vector rendering for the still
//! screenshot editor.
//!
//! Default `Straight` arrows with `None` start and `Chevron` end keep the
//! original three-segment `capture_capsule::ink::layer` path and exact
//! arithmetic order so existing renders and goldens stay unchanged.

use std::f32::consts::PI;

use rune::{Color, El, LineCap, Shape as RuneShape, canvas, el};

use super::marks::{Ink, LINE_PT, Segment, Tool};
use super::style::{ArrowCap, ArrowKind, Style};

/// An arrow's head: its sides' angle from the shaft, and their length in
/// points plus a share of the line width, at most 60% of the arrow.
const HEAD_ANGLE: f32 = 0.55;
pub(super) const HEAD_BASE_PT: f32 = 9.0;
pub(super) const HEAD_WIDTH: f32 = 2.5;
const HEAD_FRACTION: f32 = 0.6;
/// Default dimensionless chord-local `(u, v)` bend for a curved arrow
/// (negative `v` arches upward in screen coordinates for left-to-right arrows,
/// matching the picker icon).
pub(super) const DEFAULT_BEND: [f32; 2] = [0.0, -0.18];
const MIN_CURVE_STEPS: usize = 24;
const MAX_CURVE_STEPS: usize = 64;
const TRIM_SCAN_STEPS: usize = 64;
const TRIM_BISECT_ITERS: usize = 16;
const SHORT_ARROW_PT: f32 = 24.0;
const SHORT_HANDLE_REACH_PT: f32 = 7.0;
const ELBOW_MIN_MINOR_PT: f32 = 6.0;
const DIR_EPS: f32 = 1e-4;

/// A draggable handle on a selected line or arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LineHandle {
    Start,
    End,
    Bend,
}

/// Resolved arrow primitives in shot pixels.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ArrowGeometry {
    pub(super) width: f32,
    /// Untrimmed shaft polyline, used for hit-testing.
    pub(super) raw_shaft: Vec<[f32; 2]>,
    /// Shaft polyline trimmed back from filled triangle caps so round stroke
    /// caps never poke past a triangle tip.
    pub(super) shaft: Vec<[f32; 2]>,
    /// Exact quadratic curve `(p0, ctrl, p1)` when `ArrowKind::Curved`.
    quad: Option<([f32; 2], [f32; 2], [f32; 2])>,
    /// Outward unit tangent at the start endpoint (pointing away from shaft).
    pub(super) start_dir: [f32; 2],
    /// Outward unit tangent at the end endpoint (pointing along travel).
    pub(super) end_dir: [f32; 2],
    /// Open chevron wing strokes `(tip, wing_end)`.
    pub(super) chevrons: Vec<([f32; 2], [f32; 2])>,
    /// Filled triangle caps `[tip, left, right]`.
    pub(super) triangles: Vec<[[f32; 2]; 3]>,
    /// Filled dot caps `(center, radius)`.
    pub(super) dots: Vec<([f32; 2], f32)>,
}

/// Whether `style` uses the original straight, single-chevron arrow geometry.
pub(super) fn is_default_straight(style: Style) -> bool {
    style.arrow_kind == ArrowKind::Straight
        && style.arrow_start == ArrowCap::None
        && style.arrow_end == ArrowCap::Chevron
}

/// Snaps `pointer` to the nearest 45° ray from `anchor`, preserving distance.
pub(super) fn snap_angle_45(anchor: [f32; 2], pointer: [f32; 2]) -> [f32; 2] {
    let dx = pointer[0] - anchor[0];
    let dy = pointer[1] - anchor[1];
    let angle = (dy.atan2(dx) * 4.0 / PI).round() * PI / 4.0;
    let length = dx.hypot(dy);
    [
        anchor[0] + length * angle.cos(),
        anchor[1] + length * angle.sin(),
    ]
}

/// Point-on-curve midpoint `B(0.5)` from dimensionless chord-local `(u, v)`.
/// Division-free and NaN-safe even when `from == to`.
pub(super) fn curve_midpoint(from: [f32; 2], to: [f32; 2], bend: Option<[f32; 2]>) -> [f32; 2] {
    let [u, v] = bend.unwrap_or(DEFAULT_BEND);
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let mx = (from[0] + to[0]) * 0.5;
    let my = (from[1] + to[1]) * 0.5;
    // R(D) = [-D.y, D.x]
    [mx + u * dx - v * dy, my + u * dy + v * dx]
}

/// Quadratic Bézier control point `C` from dimensionless chord-local `(u, v)`
/// such that `B(0.5) == curve_midpoint(from, to, bend)`.
pub(super) fn curve_control(from: [f32; 2], to: [f32; 2], bend: Option<[f32; 2]>) -> [f32; 2] {
    let [u, v] = bend.unwrap_or(DEFAULT_BEND);
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let mx = (from[0] + to[0]) * 0.5;
    let my = (from[1] + to[1]) * 0.5;
    [
        mx + 2.0 * u * dx - 2.0 * v * dy,
        my + 2.0 * u * dy + 2.0 * v * dx,
    ]
}

/// Converts a world-space curve midpoint `target` back into dimensionless
/// chord-local `(u, v)`, keeping `fallback` when the chord is degenerate.
pub(super) fn bend_from_point(
    from: [f32; 2],
    to: [f32; 2],
    target: [f32; 2],
    fallback: Option<[f32; 2]>,
) -> Option<[f32; 2]> {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let len2 = dx * dx + dy * dy;
    if len2 <= DIR_EPS {
        return fallback;
    }
    let ex = target[0] - (from[0] + to[0]) * 0.5;
    let ey = target[1] - (from[1] + to[1]) * 0.5;
    let u = (ex * dx + ey * dy) / len2;
    let v = (dx * ey - dy * ex) / len2;
    Some([u, v])
}

/// Visible handles for a selected line or arrow, in shot pixels, ordered
/// `Start`, `End`, and (for `Curved` arrows only) `Bend`.
pub(super) fn handles(ink: &Ink) -> Vec<(LineHandle, [f32; 2])> {
    if !matches!(ink.tool, Tool::Line | Tool::Arrow) {
        return Vec::new();
    }
    let Some(&from) = ink.points.first() else {
        return Vec::new();
    };
    if ink.points.len() < 2 {
        return vec![(LineHandle::Start, from)];
    }
    let to = *ink.points.last().unwrap_or(&from);
    let mut out = vec![(LineHandle::Start, from), (LineHandle::End, to)];
    if ink.tool == Tool::Arrow && ink.style.arrow_kind == ArrowKind::Curved {
        out.push((LineHandle::Bend, curve_midpoint(from, to, ink.bend)));
    }
    out
}

/// Nearest line/arrow handle within reach in shot pixels, tie-breaking
/// `End > Start > Bend`. Tightens reach on short arrows so double-clicking
/// the body still opens an arrow's comment.
pub(super) fn hit_handle(
    ink: &Ink,
    at: [f32; 2],
    scale: f32,
    default_reach_pt: f32,
) -> Option<LineHandle> {
    if ink.points.len() < 2 || !matches!(ink.tool, Tool::Line | Tool::Arrow) {
        return None;
    }
    let from = ink.points[0];
    let to = *ink.points.last().unwrap_or(&from);
    let chord = distance(from, to);
    let reach_pt = if chord < SHORT_ARROW_PT * scale {
        SHORT_HANDLE_REACH_PT.min(default_reach_pt)
    } else {
        default_reach_pt
    };
    let reach = reach_pt * scale;
    let priority = |h: LineHandle| match h {
        LineHandle::End => 0u8,
        LineHandle::Start => 1,
        LineHandle::Bend => 2,
    };
    let mut best: Option<(LineHandle, f32)> = None;
    for (handle, point) in handles(ink) {
        let d = distance(point, at);
        if d > reach {
            continue;
        }
        let wins = match best {
            None => true,
            Some((best_h, best_d)) => {
                d < best_d - 1e-4
                    || ((d - best_d).abs() <= 1e-4 && priority(handle) < priority(best_h))
            }
        };
        if wins {
            best = Some((handle, d));
        }
    }
    best.map(|(handle, _)| handle)
}

/// Computes updated `(points, bend)` for a line/arrow handle drag.
pub(super) fn adjust_handle(
    handle: LineHandle,
    original: &[[f32; 2]],
    original_bend: Option<[f32; 2]>,
    start: [f32; 2],
    pointer: [f32; 2],
    shift: bool,
    min_len: f32,
) -> (Vec<[f32; 2]>, Option<[f32; 2]>) {
    let (Some(&old_from), Some(&old_to)) = (original.first(), original.last()) else {
        return (original.to_vec(), original_bend);
    };
    if handle == LineHandle::Bend {
        if pointer == start {
            return (original.to_vec(), original_bend);
        }
        let bend = bend_from_point(old_from, old_to, pointer, original_bend);
        return (original.to_vec(), bend);
    }
    if pointer == start && !shift {
        return (original.to_vec(), original_bend);
    }
    let (new_from, new_to) = match handle {
        LineHandle::Start => {
            let next = if shift {
                snap_angle_45(old_to, pointer)
            } else {
                pointer
            };
            (next, old_to)
        }
        LineHandle::End => {
            let next = if shift {
                snap_angle_45(old_from, pointer)
            } else {
                pointer
            };
            (old_from, next)
        }
        LineHandle::Bend => unreachable!(),
    };
    if distance(new_from, new_to) < min_len {
        return (original.to_vec(), original_bend);
    }
    // Chord-local `bend` adapts automatically to the new endpoints.
    (vec![new_from, new_to], original_bend)
}

fn line_pt(style: Style) -> f32 {
    if style.size == 0 {
        LINE_PT
    } else {
        f32::from(style.size)
    }
}

fn clamp_span(value: f32, lo: f32, hi: f32) -> f32 {
    if lo <= hi { value.clamp(lo, hi) } else { hi }
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = vx * vx + vy * vy;
    if len2 <= f32::EPSILON {
        return distance(p, a);
    }
    let t = (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / len2).clamp(0.0, 1.0);
    distance(p, [a[0] + vx * t, a[1] + vy * t])
}

fn unit(dx: f32, dy: f32) -> Option<[f32; 2]> {
    let len = dx.hypot(dy);
    (len.is_finite() && len > DIR_EPS).then_some([dx / len, dy / len])
}

fn lerp(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn eval_quad(a: [f32; 2], c: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    [
        u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0],
        u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1],
    ]
}

/// Splits quadratic `(p0, c, p1)` to the sub-curve `[t0, t1]` via de Casteljau.
fn split_quad(
    p0: [f32; 2],
    c: [f32; 2],
    p1: [f32; 2],
    t0: f32,
    t1: f32,
) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let a = lerp(p0, c, t1);
    let b = lerp(c, p1, t1);
    let q1 = lerp(a, b, t1);
    if t0 <= 0.0 || t1 <= DIR_EPS {
        return (p0, a, q1);
    }
    let s = (t0 / t1).clamp(0.0, 1.0);
    let d = lerp(p0, a, s);
    let qc = lerp(a, q1, s);
    let q0 = lerp(d, qc, s);
    (q0, qc, q1)
}

fn sample_quad(p0: [f32; 2], c: [f32; 2], p1: [f32; 2], scale: f32) -> Vec<[f32; 2]> {
    let approx = distance(p0, c) + distance(c, p1);
    let steps =
        ((approx / (8.0 * scale.max(0.5))).ceil() as usize).clamp(MIN_CURVE_STEPS, MAX_CURVE_STEPS);
    (0..=steps)
        .map(|i| eval_quad(p0, c, p1, i as f32 / steps as f32))
        .collect()
}

/// Finds the parameter `t` where `B(t)` clears `trim_d` behind `tip` along
/// `-out_dir` (and clears the triangle's slant edges by `half_w`), falling
/// back to arc length on sharp hairpins.
#[allow(clippy::too_many_arguments)]
fn solve_curve_trim(
    p0: [f32; 2],
    c: [f32; 2],
    p1: [f32; 2],
    tip: [f32; 2],
    out_dir: [f32; 2],
    trim_d: f32,
    base_depth: f32,
    half_w: f32,
    angle: f32,
    from_start: bool,
) -> f32 {
    if trim_d <= 0.0 {
        return if from_start { 0.0 } else { 1.0 };
    }
    let (sin_a, cos_a) = angle.sin_cos();
    let param = |s: f32| if from_start { s } else { 1.0 - s };
    let clears = |s: f32| {
        let p = eval_quad(p0, c, p1, param(s));
        let (rx, ry) = (p[0] - tip[0], p[1] - tip[1]);
        let depth = -(rx * out_dir[0] + ry * out_dir[1]);
        if depth < trim_d {
            return false;
        }
        if depth >= base_depth + half_w {
            return true;
        }
        let perp = (rx * (-out_dir[1]) + ry * out_dir[0]).abs();
        depth * sin_a - perp * cos_a >= half_w - 1e-3
    };
    let mut prev_s = 0.0;
    for step in 1..=TRIM_SCAN_STEPS {
        let s = step as f32 / TRIM_SCAN_STEPS as f32;
        if clears(s) {
            let (mut lo, mut hi) = (prev_s, s);
            for _ in 0..TRIM_BISECT_ITERS {
                let mid = (lo + hi) * 0.5;
                if clears(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return param(hi);
        }
        prev_s = s;
    }
    // Arc-length fallback for degenerate/hairpin curves.
    let mut acc = 0.0;
    let mut prev_p = tip;
    for step in 1..=TRIM_SCAN_STEPS {
        let s = step as f32 / TRIM_SCAN_STEPS as f32;
        let p = eval_quad(p0, c, p1, param(s));
        let seg = distance(prev_p, p);
        if acc + seg >= trim_d && seg > 1e-6 {
            let frac = (trim_d - acc) / seg;
            let s0 = (step - 1) as f32 / TRIM_SCAN_STEPS as f32;
            return param(s0 + frac * (s - s0));
        }
        acc += seg;
        prev_p = p;
    }
    param(1.0)
}

/// Orthogonal L-path with the final leg on the dominant axis. Collapses to a
/// straight chord when the minor axis is too short to avoid tiny 90° stubs.
pub(super) fn elbow_path(from: [f32; 2], to: [f32; 2], width_pt: f32, scale: f32) -> Vec<[f32; 2]> {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let min_minor = ELBOW_MIN_MINOR_PT.max(2.0 * width_pt) * scale;
    if dx.abs().min(dy.abs()) < min_minor {
        return vec![from, to];
    }
    let corner = if dx.abs() >= dy.abs() {
        [from[0], to[1]]
    } else {
        [to[0], from[1]]
    };
    vec![from, corner, to]
}

fn polyline_length(points: &[[f32; 2]]) -> f32 {
    points
        .windows(2)
        .map(|pair| distance(pair[0], pair[1]))
        .sum()
}

fn trim_polyline(points: &[[f32; 2]], start_trim: f32, end_trim: f32) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return Vec::new();
    }
    let s = start_trim.max(0.0);
    let e = end_trim.max(0.0);
    if s == 0.0 && e == 0.0 {
        return points.to_vec();
    }
    let total = polyline_length(points);
    if s + e >= total - DIR_EPS {
        return Vec::new();
    }
    let end_dist = total - e;
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(points.len());
    let mut acc = 0.0;
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let seg = distance(a, b);
        if seg <= 1e-6 {
            continue;
        }
        let next = acc + seg;
        if next <= s {
            acc = next;
            continue;
        }
        if acc >= end_dist {
            break;
        }
        let t0 = ((s - acc) / seg).clamp(0.0, 1.0);
        let t1 = ((end_dist - acc) / seg).clamp(0.0, 1.0);
        let p0 = lerp(a, b, t0);
        let p1 = lerp(a, b, t1);
        if out.is_empty() {
            out.push(p0);
        }
        if out.last().is_none_or(|&prev| distance(prev, p1) > DIR_EPS) {
            out.push(p1);
        }
        acc = next;
    }
    if out.len() < 2 { Vec::new() } else { out }
}

fn cap_wings(tip: [f32; 2], dir: [f32; 2], head: f32, angle: f32) -> ([f32; 2], [f32; 2]) {
    let [ux, uy] = dir;
    let side = |turn: f32| {
        let (sin, cos) = turn.sin_cos();
        let (bx, by) = (-ux * cos + uy * sin, -ux * sin - uy * cos);
        [tip[0] + bx * head, tip[1] + by * head]
    };
    (side(angle), side(-angle))
}

/// Exact prior `marks.rs` arithmetic and segment order for default arrows.
fn default_straight_segments(
    from: [f32; 2],
    to: [f32; 2],
    style: Style,
    scale: f32,
) -> Vec<Segment> {
    let line = line_pt(style) * scale;
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let length = dx.hypot(dy).max(f32::EPSILON);
    let (head, angle) = if style.size == 0 {
        ((4.0 * line).min(length * 0.5), 0.5)
    } else {
        let head = (length * HEAD_FRACTION)
            .min((HEAD_BASE_PT + f32::from(style.size) * HEAD_WIDTH) * scale);
        (head, HEAD_ANGLE)
    };
    let (ux, uy) = (dx / length, dy / length);
    let side = |turn: f32| {
        let (sin, cos) = turn.sin_cos();
        let (bx, by) = (-ux * cos + uy * sin, -ux * sin - uy * cos);
        [to[0] + bx * head, to[1] + by * head]
    };
    vec![
        (from, to, line),
        (to, side(angle), line),
        (to, side(-angle), line),
    ]
}

/// Resolves an arrow mark's shaft, tangents, and caps in shot pixels.
pub(super) fn geometry(ink: &Ink, scale: f32) -> Option<ArrowGeometry> {
    let from = *ink.points.first()?;
    let to = *ink.points.last()?;
    let style = ink.style;
    let width_pt = line_pt(style);
    let width = width_pt * scale;
    let chord = unit(to[0] - from[0], to[1] - from[1]).unwrap_or([1.0, 0.0]);
    let (raw_shaft, quad, start_dir, end_dir) = match style.arrow_kind {
        ArrowKind::Straight => (vec![from, to], None, [-chord[0], -chord[1]], chord),
        ArrowKind::Curved => {
            let ctrl = curve_control(from, to, ink.bend);
            let pts = sample_quad(from, ctrl, to, scale);
            let raw_start = [2.0 * (ctrl[0] - from[0]), 2.0 * (ctrl[1] - from[1])];
            let raw_end = [2.0 * (to[0] - ctrl[0]), 2.0 * (to[1] - ctrl[1])];
            let fwd_start = unit(raw_start[0], raw_start[1]).unwrap_or(chord);
            let fwd_end = unit(raw_end[0], raw_end[1]).unwrap_or(chord);
            (
                pts,
                Some((from, ctrl, to)),
                [-fwd_start[0], -fwd_start[1]],
                fwd_end,
            )
        }
        ArrowKind::Elbow => {
            let pts = elbow_path(from, to, width_pt, scale);
            let n = pts.len();
            let s_dir = unit(pts[0][0] - pts[1][0], pts[0][1] - pts[1][1])
                .unwrap_or([-chord[0], -chord[1]]);
            let e_dir =
                unit(pts[n - 1][0] - pts[n - 2][0], pts[n - 1][1] - pts[n - 2][1]).unwrap_or(chord);
            (pts, None, s_dir, e_dir)
        }
    };

    let length = polyline_length(&raw_shaft);
    let legacy = style.size == 0;
    let angle = if legacy { 0.5 } else { HEAD_ANGLE };
    let natural_head = if legacy {
        4.0 * width
    } else {
        (HEAD_BASE_PT + f32::from(style.size) * HEAD_WIDTH) * scale
    };
    let natural_dot = ((3.5 + width_pt * 0.85) * scale).max(width * 0.75);
    let natural_of = |cap: ArrowCap| match cap {
        ArrowCap::None => 0.0,
        ArrowCap::Chevron | ArrowCap::Triangle => natural_head,
        ArrowCap::Dot => natural_dot,
    };
    let sum_natural = natural_of(style.arrow_start) + natural_of(style.arrow_end);
    let fraction = if legacy { 0.5 } else { HEAD_FRACTION };
    let k = if sum_natural > 0.0 {
        (length * fraction / sum_natural).min(1.0)
    } else {
        0.0
    };
    let head = natural_head * k;
    let dot_r = if length > DIR_EPS {
        (natural_dot * k).max(width * 0.5)
    } else {
        0.0
    };

    let (sin_a, cos_a) = angle.sin_cos();
    let base_depth = head * cos_a;
    let tri_min_depth = width * (1.0 - sin_a) / (2.0 * sin_a);
    let tri_ok = base_depth >= tri_min_depth && head > DIR_EPS;
    let trim_of = |cap: ArrowCap| match cap {
        ArrowCap::Triangle if tri_ok => {
            clamp_span(base_depth, width / (2.0 * sin_a), base_depth + width * 0.5)
        }
        // Dots have `r >= width * 0.5`, covering the round shaft cap directly.
        ArrowCap::None | ArrowCap::Chevron | ArrowCap::Dot | ArrowCap::Triangle => 0.0,
    };
    let start_trim = trim_of(style.arrow_start);
    let end_trim = trim_of(style.arrow_end);

    let shaft = if let Some((p0, ctrl, p1)) = quad {
        if start_trim == 0.0 && end_trim == 0.0 {
            raw_shaft.clone()
        } else {
            let half_w = width * 0.5;
            let t0 = solve_curve_trim(
                p0, ctrl, p1, from, start_dir, start_trim, base_depth, half_w, angle, true,
            );
            let t1 = solve_curve_trim(
                p0, ctrl, p1, to, end_dir, end_trim, base_depth, half_w, angle, false,
            );
            if t0 >= t1 - DIR_EPS {
                Vec::new()
            } else {
                let (q0, qc, q1) = split_quad(p0, ctrl, p1, t0, t1);
                sample_quad(q0, qc, q1, scale)
            }
        }
    } else {
        trim_polyline(&raw_shaft, start_trim, end_trim)
    };

    let mut chevrons = Vec::new();
    let mut triangles = Vec::new();
    let mut dots = Vec::new();
    for (cap, tip, dir) in [
        (style.arrow_start, from, start_dir),
        (style.arrow_end, to, end_dir),
    ] {
        match cap {
            ArrowCap::None => {}
            ArrowCap::Chevron => {
                if head > DIR_EPS {
                    let (left, right) = cap_wings(tip, dir, head, angle);
                    chevrons.push((tip, left));
                    chevrons.push((tip, right));
                }
            }
            ArrowCap::Triangle => {
                if tri_ok {
                    let (left, right) = cap_wings(tip, dir, head, angle);
                    triangles.push([tip, left, right]);
                }
            }
            ArrowCap::Dot => {
                if dot_r > 0.0 {
                    dots.push((tip, dot_r));
                }
            }
        }
    }
    Some(ArrowGeometry {
        width,
        raw_shaft,
        shaft,
        quad,
        start_dir,
        end_dir,
        chevrons,
        triangles,
        dots,
    })
}

/// Stroked segments of an arrow in shot pixels (shaft plus any open chevrons).
pub(super) fn segments(ink: &Ink, scale: f32) -> Vec<Segment> {
    let (Some(&from), Some(&to)) = (ink.points.first(), ink.points.last()) else {
        return Vec::new();
    };
    if is_default_straight(ink.style) {
        return default_straight_segments(from, to, ink.style, scale);
    }
    let Some(geom) = geometry(ink, scale) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(geom.shaft.len() + geom.chevrons.len());
    for pair in geom.shaft.windows(2) {
        out.push((pair[0], pair[1], geom.width));
    }
    for (a, b) in geom.chevrons {
        out.push((a, b, geom.width));
    }
    out
}

fn geometry_bounds(geom: &ArrowGeometry) -> [f32; 4] {
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    let mut include = |[x, y]: [f32; 2]| {
        if x.is_finite() && y.is_finite() {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    };
    for &p in &geom.raw_shaft {
        include(p);
    }
    if let Some((p0, c, p1)) = geom.quad {
        for axis in 0..2 {
            let denom = p0[axis] - 2.0 * c[axis] + p1[axis];
            if denom.abs() > 1e-6 {
                let t = (p0[axis] - c[axis]) / denom;
                if t > 0.0 && t < 1.0 {
                    include(eval_quad(p0, c, p1, t));
                }
            }
        }
    }
    for &(a, b) in &geom.chevrons {
        include(a);
        include(b);
    }
    for tri in &geom.triangles {
        for &p in tri {
            include(p);
        }
    }
    for &([cx, cy], r) in &geom.dots {
        include([cx - r, cy - r]);
        include([cx + r, cy + r]);
    }
    if x0.is_finite() {
        [x0, y0, x1, y1]
    } else {
        [0.0; 4]
    }
}

/// Bounding box `[left, top, right, bottom]` of an arrow, covering its shaft
/// (with exact quadratic extrema or elbow corner) and both caps.
pub(super) fn bounds(ink: &Ink, scale: f32) -> [f32; 4] {
    geometry(ink, scale).map_or([0.0; 4], |geom| geometry_bounds(&geom))
}

fn point_in_triangle(p: [f32; 2], [a, b, c]: [[f32; 2]; 3]) -> bool {
    let cross = |o: [f32; 2], u: [f32; 2], v: [f32; 2]| {
        (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0])
    };
    let d1 = cross(p, a, b);
    let d2 = cross(p, b, c);
    let d3 = cross(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// Whether `at` hits an arrow's shaft or either cap within `pad` shot pixels.
pub(super) fn hit(ink: &Ink, at: [f32; 2], scale: f32, pad: f32) -> bool {
    let Some(geom) = geometry(ink, scale) else {
        return false;
    };
    if geom
        .raw_shaft
        .windows(2)
        .any(|pair| distance_to_segment(at, pair[0], pair[1]) <= pad)
    {
        return true;
    }
    if geom
        .chevrons
        .iter()
        .any(|&(a, b)| distance_to_segment(at, a, b) <= pad)
    {
        return true;
    }
    if geom.triangles.iter().any(|&tri| {
        point_in_triangle(at, tri)
            || distance_to_segment(at, tri[0], tri[1]) <= pad
            || distance_to_segment(at, tri[1], tri[2]) <= pad
            || distance_to_segment(at, tri[2], tri[0]) <= pad
    }) {
        return true;
    }
    geom.dots
        .iter()
        .any(|&(center, r)| distance(at, center) <= r + pad)
}

/// Renders a non-default arrow into a single padded `canvas` in view points,
/// relative to the shot's origin (safe for horizontal/vertical arrows and
/// coordinates near `[0, 0]`).
pub(super) fn render(ink: &Ink, fit: f32, scale: f32, color: Color) -> El {
    let Some(geom) = geometry(ink, scale) else {
        return el();
    };
    let [x0, y0, x1, y1] = geometry_bounds(&geom);
    let w = geom.width * fit;
    let reach = w * 0.5 + 1.0;
    let origin = [x0 * fit - reach, y0 * fit - reach];
    let local = |p: [f32; 2]| [p[0] * fit - origin[0], p[1] * fit - origin[1]];
    let mut shape = RuneShape::new();
    if geom.shaft.len() >= 2 {
        if ink.style.arrow_kind == ArrowKind::Elbow {
            for pair in geom.shaft.windows(2) {
                shape = shape.line(local(pair[0]), local(pair[1]), w, LineCap::Round, color);
            }
        } else {
            let pts: Vec<[f32; 2]> = geom.shaft.iter().copied().map(local).collect();
            shape = shape.stroke_with(pts, false, w, LineCap::Round, color);
        }
    }
    for (a, b) in geom.chevrons {
        shape = shape.line(local(a), local(b), w, LineCap::Round, color);
    }
    for [tip, left, right] in geom.triangles {
        shape = shape.fill(vec![local(tip), local(left), local(right)], color);
    }
    for (center, r) in geom.dots {
        let [cx, cy] = local(center);
        let rv = r * fit;
        shape = shape.rounded_rect([cx - rv, cy - rv, 2.0 * rv, 2.0 * rv], rv, color);
    }
    let cw = ((x1 - x0) * fit + 2.0 * reach).max(1.0);
    let ch = ((y1 - y0) * fit + 2.0 * reach).max(1.0);
    canvas(shape)
        .absolute(origin[0], origin[1])
        .size(cw, ch)
        .instant_changes()
        .instant_entrances()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrow(from: [f32; 2], to: [f32; 2], style: Style) -> Ink {
        let mut ink = Ink::new(Tool::Arrow, from, style);
        ink.points = vec![from, to];
        ink
    }

    #[test]
    fn default_straight_matches_prior_three_segment_output() {
        for (size, scale) in [(0, 1.0), (0, 2.0), (4, 1.0), (4, 2.0), (12, 2.0)] {
            let style = Style {
                size,
                ..Style::default()
            };
            assert!(is_default_straight(style));
            let ink = arrow([10.0, 20.0], [210.0, 100.0], style);
            let segs = ink.segments(scale);
            assert_eq!(segs.len(), 3);
            let line = line_pt(style) * scale;
            assert_eq!(segs[0], ([10.0, 20.0], [210.0, 100.0], line));
            let (dx, dy) = (200.0_f32, 80.0_f32);
            let len = dx.hypot(dy);
            let (head, angle): (f32, f32) = if size == 0 {
                ((4.0 * line).min(len * 0.5), 0.5)
            } else {
                ((len * 0.6).min((9.0 + f32::from(size) * 2.5) * scale), 0.55)
            };
            let (ux, uy) = (dx / len, dy / len);
            for (seg, turn) in [(&segs[1], angle), (&segs[2], -angle)] {
                let (sin, cos) = turn.sin_cos();
                let want = [
                    210.0 + (-ux * cos + uy * sin) * head,
                    100.0 + (-ux * sin - uy * cos) * head,
                ];
                assert_eq!(seg.0, [210.0, 100.0]);
                assert_eq!(seg.1, want);
                assert_eq!(seg.2, line);
            }
        }
    }

    #[test]
    fn curved_arrow_uses_chord_local_bend_and_hits_arc_not_chord() {
        let style = Style {
            arrow_kind: ArrowKind::Curved,
            ..Style::default()
        };
        let ink = arrow([0.0, 100.0], [200.0, 100.0], style);
        let mid = curve_midpoint([0.0, 100.0], [200.0, 100.0], None);
        assert!((mid[0] - 100.0).abs() < 0.001);
        assert!((mid[1] - 64.0).abs() < 0.001, "default v=-0.18: {mid:?}");

        let b = ink.bounds(1.0);
        assert!(b[1] <= mid[1] + 1e-4, "exact extrema cover peak: {b:?}");
        assert!(ink.hit(mid, 1.0), "hits the curved arc midpoint");
        assert!(!ink.hit([100.0, 100.0], 1.0), "misses the empty chord");

        // Tangents follow the curve, not the horizontal chord.
        let geom = geometry(&ink, 1.0).unwrap();
        let ctrl = curve_control([0.0, 100.0], [200.0, 100.0], None);
        let want_end = unit(2.0 * (200.0 - ctrl[0]), 2.0 * (100.0 - ctrl[1])).unwrap();
        let want_start = unit(2.0 * (0.0 - ctrl[0]), 2.0 * (100.0 - ctrl[1])).unwrap();
        assert!((geom.end_dir[0] - want_end[0]).abs() < 1e-4);
        assert!((geom.end_dir[1] - want_end[1]).abs() < 1e-4);
        assert!((geom.start_dir[0] - want_start[0]).abs() < 1e-4);
        assert!((geom.start_dir[1] - want_start[1]).abs() < 1e-4);
        assert!(geom.end_dir[1] > 0.3);
    }

    #[test]
    fn chord_local_bend_round_trips_and_is_nan_safe_at_zero_length() {
        let from = [10.0, 20.0];
        let to = [210.0, 20.0];
        let target = [130.0, -40.0];
        let bend = bend_from_point(from, to, target, None);
        let mid = curve_midpoint(from, to, bend);
        assert!((mid[0] - target[0]).abs() < 1e-4);
        assert!((mid[1] - target[1]).abs() < 1e-4);
        let ctrl = curve_control(from, to, bend);
        let at_half = eval_quad(from, ctrl, to, 0.5);
        assert!((at_half[0] - target[0]).abs() < 1e-4);
        assert!((at_half[1] - target[1]).abs() < 1e-4);

        // Zero-length chord produces finite points and preserves fallback bend.
        assert_eq!(curve_midpoint(from, from, bend), from);
        assert_eq!(curve_control(from, from, bend), from);
        assert_eq!(bend_from_point(from, from, target, bend), bend);

        // Degenerate control point equal to `from` falls back to chord tangent.
        let mut deg = arrow(
            [0.0, 0.0],
            [200.0, 0.0],
            Style {
                arrow_kind: ArrowKind::Curved,
                ..Style::default()
            },
        );
        deg.bend = Some([-0.25, 0.0]); // C = 100 + 2*(-0.25)*200 = 0 == from
        let geom = geometry(&deg, 1.0).unwrap();
        assert_eq!(geom.start_dir, [-1.0, 0.0]);
        assert_eq!(geom.end_dir, [1.0, 0.0]);

        // Zero-length arrow falls back to [1, 0] with no NaNs.
        let zero = arrow([0.0, 0.0], [0.0, 0.0], deg.style);
        let zg = geometry(&zero, 1.0).unwrap();
        assert_eq!(zg.end_dir, [1.0, 0.0]);
        assert!(zero.bounds(1.0).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn curved_triangle_trim_stays_on_original_curve_and_clears_tip() {
        let style = Style {
            size: 8,
            arrow_kind: ArrowKind::Curved,
            arrow_start: ArrowCap::Triangle,
            arrow_end: ArrowCap::Triangle,
            ..Style::default()
        };
        let ink = arrow([0.0, 100.0], [200.0, 100.0], style);
        let geom = geometry(&ink, 1.0).unwrap();
        assert_eq!(geom.triangles.len(), 2);
        assert!(geom.shaft.len() >= 2);
        let first = *geom.shaft.first().unwrap();
        let last = *geom.shaft.last().unwrap();
        assert!(distance(first, [0.0, 100.0]) > geom.width * 0.5 + 10.0);
        assert!(distance(last, [200.0, 100.0]) > geom.width * 0.5 + 10.0);
        // Trimmed midpoint still lies on the original arc (y ≈ 64).
        let mid = geom.shaft[geom.shaft.len() / 2];
        assert!(
            (mid[1] - 64.0).abs() < 1.0,
            "de Casteljau kept arc: {mid:?}"
        );
    }

    #[test]
    fn elbow_arrow_puts_final_leg_on_dominant_axis_and_collapses_tiny_stubs() {
        let style = Style {
            arrow_kind: ArrowKind::Elbow,
            arrow_start: ArrowCap::Chevron,
            arrow_end: ArrowCap::Chevron,
            ..Style::default()
        };
        let wide = arrow([0.0, 0.0], [200.0, 100.0], style);
        let geom = geometry(&wide, 1.0).unwrap();
        assert_eq!(
            geom.raw_shaft,
            vec![[0.0, 0.0], [0.0, 100.0], [200.0, 100.0]]
        );
        assert_eq!(geom.start_dir, [0.0, -1.0]);
        assert_eq!(geom.end_dir, [1.0, 0.0]);
        assert!(wide.hit([0.0, 50.0], 1.0));
        assert!(wide.hit([100.0, 100.0], 1.0));
        assert!(!wide.hit([150.0, 20.0], 1.0), "misses empty corner");
        let b = wide.bounds(1.0);
        assert!(b[0] < 0.0 && b[2] >= 200.0 && b[1] <= 0.0 && b[3] > 100.0);

        let tall = arrow([0.0, 0.0], [80.0, 200.0], style);
        let tall_geom = geometry(&tall, 1.0).unwrap();
        assert_eq!(
            tall_geom.raw_shaft,
            vec![[0.0, 0.0], [80.0, 0.0], [80.0, 200.0]]
        );
        assert_eq!(tall_geom.start_dir, [-1.0, 0.0]);
        assert_eq!(tall_geom.end_dir, [0.0, 1.0]);

        // Minor axis below max(6, 2 * line_pt) * scale collapses to straight chord.
        assert_eq!(
            elbow_path([0.0, 10.0], [100.0, 15.0], 4.0, 1.0),
            vec![[0.0, 10.0], [100.0, 15.0]]
        );
        assert_eq!(
            elbow_path([0.0, 10.0], [100.0, 20.0], 4.0, 1.0),
            vec![[0.0, 10.0], [0.0, 20.0], [100.0, 20.0]]
        );
    }

    #[test]
    fn all_arrow_caps_work_independently_and_short_double_heads_share_budget() {
        for start in ArrowCap::ALL {
            for end in ArrowCap::ALL {
                let style = Style {
                    size: 8,
                    arrow_start: start,
                    arrow_end: end,
                    ..Style::default()
                };
                let ink = arrow([0.0, 50.0], [200.0, 50.0], style);
                let geom = geometry(&ink, 1.0).unwrap();
                let want_chevrons = usize::from(start == ArrowCap::Chevron) * 2
                    + usize::from(end == ArrowCap::Chevron) * 2;
                let want_tris = usize::from(start == ArrowCap::Triangle)
                    + usize::from(end == ArrowCap::Triangle);
                let want_dots =
                    usize::from(start == ArrowCap::Dot) + usize::from(end == ArrowCap::Dot);
                assert_eq!(geom.chevrons.len(), want_chevrons, "{start:?}/{end:?}");
                assert_eq!(geom.triangles.len(), want_tris, "{start:?}/{end:?}");
                assert_eq!(geom.dots.len(), want_dots, "{start:?}/{end:?}");

                let shaft_start = geom.shaft.first().unwrap()[0];
                let shaft_end = geom.shaft.last().unwrap()[0];
                if start == ArrowCap::Triangle {
                    assert!(shaft_start >= geom.width * 0.5 + 10.0);
                }
                if end == ArrowCap::Triangle {
                    assert!(shaft_end <= 200.0 - (geom.width * 0.5 + 10.0));
                }
                if start == ArrowCap::Dot {
                    assert!(geom.dots[0].1 >= geom.width * 0.5);
                    assert!(ink.bounds(1.0)[0] < 0.0);
                }
                if end == ArrowCap::Dot {
                    assert!(ink.bounds(1.0)[2] > 200.0);
                }
                assert!(ink.hit([0.0, 50.0], 1.0));
                assert!(ink.hit([200.0, 50.0], 1.0));
            }
        }

        // Double-headed short arrow shares the 0.6 budget (0.3 * 30 = 9 each).
        let short = arrow(
            [0.0, 0.0],
            [30.0, 0.0],
            Style {
                size: 4,
                arrow_start: ArrowCap::Chevron,
                arrow_end: ArrowCap::Chevron,
                ..Style::default()
            },
        );
        let sg = geometry(&short, 1.0).unwrap();
        assert_eq!(sg.chevrons.len(), 4);
        for (tip, wing) in &sg.chevrons {
            assert!((distance(*tip, *wing) - 9.0).abs() < 1e-3);
        }

        // Outer tip of a horizontal arrow's chevron is now inside bounds & hit.
        let flat = arrow([0.0, 0.0], [100.0, 0.0], Style::default());
        let wing = flat.segments(1.0)[1].1;
        assert!(wing[1].abs() > 7.0);
        assert!(flat.hit(wing, 1.0));
    }

    #[test]
    fn handle_hit_tie_breaks_end_over_start_and_tightens_on_short_arrows() {
        let short = arrow([0.0, 0.0], [20.0, 0.0], Style::default());
        // Midpoint is 10 pt from both ends; short reach (7 pt) leaves it free.
        assert_eq!(hit_handle(&short, [10.0, 0.0], 1.0, 10.0), None);
        assert_eq!(
            hit_handle(&short, [15.0, 0.0], 1.0, 10.0),
            Some(LineHandle::End)
        );
        let tiny = arrow([0.0, 0.0], [10.0, 0.0], Style::default());
        assert_eq!(
            hit_handle(&tiny, [5.0, 0.0], 1.0, 10.0),
            Some(LineHandle::End)
        );
    }
}
