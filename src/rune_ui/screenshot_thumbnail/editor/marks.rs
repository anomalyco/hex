//! What the editor draws on a shot, in the shot's own pixels, and how each
//! mark becomes strokes: the same strokes on screen and in the file.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use scrawl_capture::sketch::smooth_ink_points;

use super::style::{Shape, Style, TextStyle};

pub(crate) use super::image_layer::ImageMark;

/// What a drag on the shot does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    Select,
    Pen,
    Line,
    #[default]
    Arrow,
    Box,
    Highlight,
    Spotlight,
    Redact,
    Text,
    Crop,
}

impl Tool {
    pub(crate) const ALL: [Tool; 10] = [
        Tool::Select,
        Tool::Pen,
        Tool::Line,
        Tool::Arrow,
        Tool::Box,
        Tool::Highlight,
        Tool::Spotlight,
        Tool::Redact,
        Tool::Text,
        Tool::Crop,
    ];

    pub(super) fn shortcut(self) -> &'static str {
        match self {
            Self::Select => "V",
            Self::Pen => "P",
            Self::Line => "L",
            Self::Arrow => "A",
            Self::Box => "B",
            Self::Highlight => "H",
            Self::Spotlight => "S",
            Self::Redact => "R",
            Self::Text => "T",
            Self::Crop => "C",
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Pen => "Pen",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::Box => "Shape",
            Self::Highlight => "Highlight",
            Self::Spotlight => "Spotlight",
            Self::Redact => "Redact",
            Self::Text => "Text",
            Self::Crop => "Crop",
        }
    }
}

/// One mark, in the shot's pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Mark {
    Ink(Ink),
    /// A pasted or dropped image layer stacked in z-order with other marks.
    Image(ImageMark),
}

/// One drawn mark, in the shot's pixels, with the style it was drawn in.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ink {
    pub(crate) tool: Tool,
    pub(crate) points: Vec<[f32; 2]>,
    pub(crate) style: Style,
    pub(crate) text: String,
    pub(crate) comment: String,
}

/// Default line widths in points: a shot's pixels per point scales them, so
/// a mark looks the same on a Retina shot as on another.
pub(crate) const PEN_PT: f32 = 4.5;
pub(crate) const LINE_PT: f32 = 4.0;
/// An arrow's head: its sides' angle from the shaft, and their length in
/// points plus a share of the line width, at most 60% of the arrow.
const HEAD_ANGLE: f32 = 0.55;
const HEAD_BASE_PT: f32 = 9.0;
const HEAD_WIDTH: f32 = 2.5;
const HEAD_FRACTION: f32 = 0.6;
/// A shape's corner radius in points, at most a quarter of either side.
const ROUNDED_RADIUS_PT: f32 = 22.0;
/// How many segments approximate a quarter circle or a whole ellipse.
const ARC_STEPS: usize = 8;
const ELLIPSE_STEPS: usize = 64;
/// How far from a mark's drawn pixels a click still picks it, in points.
const HIT_PAD_PT: f32 = 7.0;
/// A drag shorter or thinner than this, in points, was a click.
pub(super) const MIN_PT: f32 = 4.0;

/// A stroke: from, to, and its width, in the shot's pixels.
pub(crate) type Segment = ([f32; 2], [f32; 2], f32);

fn chosen_pt(size: u16, fallback: f32) -> f32 {
    if size == 0 { fallback } else { f32::from(size) }
}

impl Ink {
    pub(crate) fn new(tool: Tool, at: [f32; 2], style: Style) -> Self {
        let points = match tool {
            Tool::Pen | Tool::Text => vec![at],
            _ => vec![at, at],
        };
        Self {
            tool,
            points,
            style,
            text: String::new(),
            comment: String::new(),
        }
    }

    fn endpoints(&self) -> Option<([f32; 2], [f32; 2])> {
        Some((*self.points.first()?, *self.points.last()?))
    }

    /// Its extent `[left, top, right, bottom]` in the shot's pixels. Text
    /// runs from its anchor by the same font measurement as its label (and
    /// a backed style's padding); every other mark spans its points.
    pub(crate) fn bounds(&self, scale: f32) -> [f32; 4] {
        if self.points.is_empty() {
            return [0.0; 4];
        }
        if self.tool == Tool::Text {
            let [x, y] = self.points[0];
            let face = super::text::font(self.style, scale);
            let (width, _) = rune::text::measure(&self.text, &[], face, None);
            let mut bounds = [x, y, x + width, y + face.line_height];
            if self.style.text.backed() && !self.text.is_empty() {
                let px = face.size
                    * if self.style.text == TextStyle::Pill {
                        0.56
                    } else {
                        0.32
                    };
                let py = face.size * 0.15;
                bounds[0] -= px;
                bounds[2] += px;
                bounds[1] -= py;
                bounds[3] += py;
            }
            return bounds;
        }
        if self.tool == Tool::Pen {
            let mut x0 = f32::INFINITY;
            let mut y0 = f32::INFINITY;
            let mut x1 = f32::NEG_INFINITY;
            let mut y1 = f32::NEG_INFINITY;
            for &[x, y] in &self.points {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
            return [x0, y0, x1, y1];
        }
        let Some((a, b)) = self.endpoints() else {
            return [0.0; 4];
        };
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ]
    }

    /// Whether `at` picks this mark: near a stroke, inside a block or
    /// text, inside a filled shape, or inside a spotlight opening. `scale`
    /// is the shot's pixels per point.
    pub(crate) fn hit(&self, at: [f32; 2], scale: f32) -> bool {
        if self.points.is_empty() {
            return false;
        }
        let width_pt = chosen_pt(self.style.size, LINE_PT);
        let pad = HIT_PAD_PT.max(width_pt * 0.5) * scale;
        if !in_rect(self.bounds(scale), at, pad) {
            return false;
        }
        match self.tool {
            Tool::Select | Tool::Crop => false,
            Tool::Pen => match self.points.as_slice() {
                [only] => distance(*only, at) <= pad,
                points => points
                    .windows(2)
                    .any(|pair| distance_to_segment(at, pair[0], pair[1]) <= pad),
            },
            Tool::Line | Tool::Arrow => self
                .segments(scale)
                .iter()
                .any(|(a, b, _)| distance_to_segment(at, *a, *b) <= pad),
            Tool::Box if self.style.filled => {
                let Some((a, b)) = self.endpoints() else {
                    return false;
                };
                shape_contains(self.style.shape, normalized_rect(a, b), at, scale)
            }
            Tool::Box | Tool::Highlight | Tool::Redact | Tool::Text => true,
            Tool::Spotlight => {
                let Some((a, b)) = self.endpoints() else {
                    return false;
                };
                shape_contains(self.style.shape, normalized_rect(a, b), at, scale)
            }
        }
    }

    /// Its strokes, in the shot's pixels; effects and text have none.
    pub(crate) fn segments(&self, scale: f32) -> Vec<Segment> {
        let line = chosen_pt(self.style.size, LINE_PT) * scale;
        match self.tool {
            Tool::Pen => {
                let denom = scale.max(f32::EPSILON);
                let points: Vec<[f32; 2]> = self
                    .points
                    .iter()
                    .map(|[x, y]| [x / denom, y / denom])
                    .collect();
                let smoothed = smooth_ink_points(&points);
                let base = chosen_pt(self.style.size, PEN_PT) * scale;
                let width = |p: f32| base * p.clamp(0.55, 1.15);
                let at = |[x, y]: [f32; 2]| [x * scale, y * scale];
                if let [(only, p)] = smoothed.as_slice() {
                    return vec![(at(*only), at(*only), width(*p))];
                }
                smoothed
                    .windows(2)
                    .map(|pair| {
                        let (a, pa) = pair[0];
                        let (b, pb) = pair[1];
                        (at(a), at(b), (width(pa) + width(pb)) * 0.5)
                    })
                    .collect()
            }
            Tool::Line => {
                let Some((from, to)) = self.endpoints() else {
                    return Vec::new();
                };
                vec![(from, to, line)]
            }
            Tool::Arrow => {
                let Some((from, to)) = self.endpoints() else {
                    return Vec::new();
                };
                let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
                let length = dx.hypot(dy).max(f32::EPSILON);
                let (head, angle) = if self.style.size == 0 {
                    ((4.0 * line).min(length * 0.5), 0.5)
                } else {
                    let head = (length * HEAD_FRACTION)
                        .min((HEAD_BASE_PT + f32::from(self.style.size) * HEAD_WIDTH) * scale);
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
            Tool::Box => {
                let Some((a, b)) = self.endpoints() else {
                    return Vec::new();
                };
                shape_segments(self.style.shape, normalized_rect(a, b), line, scale)
            }
            Tool::Highlight
            | Tool::Spotlight
            | Tool::Redact
            | Tool::Text
            | Tool::Select
            | Tool::Crop => Vec::new(),
        }
    }
}

fn normalized_rect(a: [f32; 2], b: [f32; 2]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[0].max(b[0]),
        a[1].max(b[1]),
    ]
}

fn in_rect([x0, y0, x1, y1]: [f32; 4], [x, y]: [f32; 2], pad: f32) -> bool {
    x >= x0 - pad && x <= x1 + pad && y >= y0 - pad && y <= y1 + pad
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

fn shape_segments(shape: Shape, rect: [f32; 4], width: f32, scale: f32) -> Vec<Segment> {
    match shape {
        Shape::Rectangle => {
            let [x0, y0, x1, y1] = rect;
            vec![
                ([x0, y0], [x1, y0], width),
                ([x1, y0], [x1, y1], width),
                ([x1, y1], [x0, y1], width),
                ([x0, y1], [x0, y0], width),
            ]
        }
        Shape::Rounded => rounded_outline(rect, scale)
            .windows(2)
            .map(|pair| (pair[0], pair[1], width))
            .collect(),
        Shape::Ellipse => ellipse_outline(rect)
            .windows(2)
            .map(|pair| (pair[0], pair[1], width))
            .collect(),
    }
}

fn rounded_outline([x0, y0, x1, y1]: [f32; 4], scale: f32) -> Vec<[f32; 2]> {
    let radius = (ROUNDED_RADIUS_PT * scale)
        .min((x1 - x0) / 4.0)
        .min((y1 - y0) / 4.0)
        .max(0.0);
    if radius <= f32::EPSILON {
        return vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]];
    }
    let mut points = Vec::with_capacity(4 * ARC_STEPS + 5);
    points.push([x0 + radius, y0]);
    points.push([x1 - radius, y0]);
    push_arc(&mut points, x1 - radius, y0 + radius, radius, -FRAC_PI_2);
    points.push([x1, y1 - radius]);
    push_arc(&mut points, x1 - radius, y1 - radius, radius, 0.0);
    points.push([x0 + radius, y1]);
    push_arc(&mut points, x0 + radius, y1 - radius, radius, FRAC_PI_2);
    points.push([x0, y0 + radius]);
    push_arc(&mut points, x0 + radius, y0 + radius, radius, PI);
    if let Some(&first) = points.first()
        && let Some(last) = points.last_mut()
    {
        *last = first;
    }
    points
}

fn push_arc(points: &mut Vec<[f32; 2]>, cx: f32, cy: f32, radius: f32, start: f32) {
    for step in 1..=ARC_STEPS {
        let angle = start + FRAC_PI_2 * step as f32 / ARC_STEPS as f32;
        let (sin, cos) = angle.sin_cos();
        points.push([cx + cos * radius, cy + sin * radius]);
    }
}

fn ellipse_outline([x0, y0, x1, y1]: [f32; 4]) -> Vec<[f32; 2]> {
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let (rx, ry) = ((x1 - x0) * 0.5, (y1 - y0) * 0.5);
    let mut points = Vec::with_capacity(ELLIPSE_STEPS + 1);
    for step in 0..=ELLIPSE_STEPS {
        let angle = TAU * step as f32 / ELLIPSE_STEPS as f32;
        let (sin, cos) = angle.sin_cos();
        points.push([cx + cos * rx, cy + sin * ry]);
    }
    if let Some(&first) = points.first()
        && let Some(last) = points.last_mut()
    {
        *last = first;
    }
    points
}

fn shape_contains(shape: Shape, rect: [f32; 4], at: [f32; 2], scale: f32) -> bool {
    let [x0, y0, x1, y1] = rect;
    let [x, y] = at;
    if x < x0 || x > x1 || y < y0 || y > y1 {
        return false;
    }
    match shape {
        Shape::Rectangle => true,
        Shape::Rounded => {
            let radius = (ROUNDED_RADIUS_PT * scale)
                .min((x1 - x0) / 4.0)
                .min((y1 - y0) / 4.0)
                .max(0.0);
            if radius <= f32::EPSILON {
                return true;
            }
            let nx = x.clamp(x0 + radius, x1 - radius);
            let ny = y.clamp(y0 + radius, y1 - radius);
            distance([x, y], [nx, ny]) <= radius
        }
        Shape::Ellipse => {
            let (rx, ry) = ((x1 - x0) * 0.5, (y1 - y0) * 0.5);
            if rx <= f32::EPSILON || ry <= f32::EPSILON {
                return false;
            }
            let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
            let dx = (x - cx) / rx;
            let dy = (y - cy) / ry;
            dx * dx + dy * dy <= 1.0
        }
    }
}

impl Mark {
    /// A mark the drag that made it ends with, or `None` when it was only a
    /// click. `scale` is the shot's pixels per point.
    pub(crate) fn finished(self, scale: f32) -> Option<Mark> {
        let keep = match &self {
            Mark::Image(_) => true,
            Mark::Ink(ink) => {
                let far = |a: [f32; 2], b: [f32; 2]| distance(a, b) >= MIN_PT * scale;
                let sized = |a: [f32; 2], b: [f32; 2]| {
                    (a[0] - b[0]).abs() >= MIN_PT * scale && (a[1] - b[1]).abs() >= MIN_PT * scale
                };
                match ink.tool {
                    Tool::Select | Tool::Crop => false,
                    Tool::Pen => !ink.points.is_empty(),
                    Tool::Text => !ink.text.trim().is_empty(),
                    Tool::Line | Tool::Arrow => ink.endpoints().is_some_and(|(a, b)| far(a, b)),
                    Tool::Box | Tool::Highlight | Tool::Spotlight | Tool::Redact => {
                        ink.endpoints().is_some_and(|(a, b)| sized(a, b))
                    }
                }
            }
        };
        keep.then_some(self)
    }

    /// The block a redaction covers, `[left, top, right, bottom]` in the
    /// shot's pixels, for the preview and the export to paint and fill. A
    /// drag in any direction gives left ≤ right and top ≤ bottom, and the
    /// edges grow outward to whole pixels, so rounding never uncovers a
    /// pixel the drag covered. `None` for every other mark.
    pub(crate) fn redaction(&self) -> Option<[f32; 4]> {
        match self {
            Mark::Ink(ink) if ink.tool == Tool::Redact => {
                let (from, to) = ink.endpoints()?;
                Some([
                    from[0].min(to[0]).floor(),
                    from[1].min(to[1]).floor(),
                    from[0].max(to[0]).ceil(),
                    from[1].max(to[1]).ceil(),
                ])
            }
            _ => None,
        }
    }

    /// Its strokes, in the shot's pixels; text and effects have none.
    #[cfg(test)]
    pub(crate) fn segments(&self, scale: f32) -> Vec<Segment> {
        match self {
            Mark::Ink(ink) => ink.segments(scale),
            Mark::Image(_) => Vec::new(),
        }
    }
}

/// A rectangle in the shot's pixels, `[x, y, w, h]`.
pub(crate) type Rect = [f32; 4];

/// The rectangle a crop drag from `a` to `b` makes, inside a shot `size`
/// pixels, on whole pixels; `None` when it's too small to mean a crop.
pub(crate) fn crop_rect(a: [f32; 2], b: [f32; 2], size: [u32; 2], scale: f32) -> Option<Rect> {
    let clamp = |v: f32, max: u32| v.clamp(0.0, max as f32).round();
    let (x0, x1) = (
        clamp(a[0].min(b[0]), size[0]),
        clamp(a[0].max(b[0]), size[0]),
    );
    let (y0, y1) = (
        clamp(a[1].min(b[1]), size[1]),
        clamp(a[1].max(b[1]), size[1]),
    );
    let min = MIN_PT * scale;
    (x1 - x0 >= min && y1 - y0 >= min).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// `rect` as whole pixels inside a shot `size` pixels: `[x, y, w, h]`.
pub(crate) fn pixel_rect(rect: Option<Rect>, size: [u32; 2]) -> [u32; 4] {
    let Some([x, y, w, h]) = rect else {
        return [0, 0, size[0], size[1]];
    };
    let x = (x.max(0.0) as u32).min(size[0].saturating_sub(1));
    let y = (y.max(0.0) as u32).min(size[1].saturating_sub(1));
    let w = (w.max(1.0) as u32).min(size[0] - x);
    let h = (h.max(1.0) as u32).min(size[1] - y);
    [x, y, w, h]
}

/// One of the crop frame's eight resize handles, or its interior for panning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CropHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    Interior,
}

/// The eight resize handles, clockwise from the top-left corner.
pub(super) const CROP_HANDLES: [CropHandle; 8] = [
    CropHandle::TopLeft,
    CropHandle::Top,
    CropHandle::TopRight,
    CropHandle::Right,
    CropHandle::BottomRight,
    CropHandle::Bottom,
    CropHandle::BottomLeft,
    CropHandle::Left,
];

/// How near a crop handle, in points, a press still grabs it.
pub(super) const CROP_HANDLE_REACH_PT: f32 = 10.0;

/// A near tie between a corner and an edge midpoint picks the corner.
const CROP_HANDLE_TIE_EPSILON: f32 = 0.001;

/// Where `handle` sits on `rect`, in shot pixels.
pub(super) fn crop_handle_center(rect: Rect, handle: CropHandle) -> [f32; 2] {
    let [x, y, w, h] = rect;
    let (x1, y1) = (x + w, y + h);
    let (mx, my) = (x + w * 0.5, y + h * 0.5);
    match handle {
        CropHandle::TopLeft => [x, y],
        CropHandle::Top => [mx, y],
        CropHandle::TopRight => [x1, y],
        CropHandle::Right => [x1, my],
        CropHandle::BottomRight => [x1, y1],
        CropHandle::Bottom => [mx, y1],
        CropHandle::BottomLeft => [x, y1],
        CropHandle::Left => [x, my],
        CropHandle::Interior => [mx, my],
    }
}

fn is_corner_handle(handle: CropHandle) -> bool {
    matches!(
        handle,
        CropHandle::TopLeft
            | CropHandle::TopRight
            | CropHandle::BottomRight
            | CropHandle::BottomLeft
    )
}

/// The crop handle at `at`, in shot pixels. Corners win ties with edge
/// midpoints so a tiny frame stays resizable by its corners; a press inside
/// the frame that misses every handle pans it.
pub(super) fn hit_crop_handle(rect: Rect, at: [f32; 2], scale: f32) -> Option<CropHandle> {
    let reach = CROP_HANDLE_REACH_PT * scale.max(1.0);
    let mut best: Option<(CropHandle, f32)> = None;
    for handle in CROP_HANDLES {
        let d = distance(at, crop_handle_center(rect, handle));
        if d > reach {
            continue;
        }
        let score = if is_corner_handle(handle) {
            d - CROP_HANDLE_TIE_EPSILON
        } else {
            d
        };
        if best.is_none_or(|(_, best_score)| score < best_score) {
            best = Some((handle, score));
        }
    }
    if let Some((handle, _)) = best {
        return Some(handle);
    }
    let [x, y, w, h] = rect;
    let inside = (x..=x + w).contains(&at[0]) && (y..=y + h).contains(&at[1]);
    inside.then_some(CropHandle::Interior)
}

/// The crop frame after dragging `handle` from `start` to `pointer`, in shot
/// pixels, inside a shot `size` pixels. `shift` locks a corner drag to the
/// starting crop's aspect ratio.
pub(super) fn adjust_crop(
    start_crop: Rect,
    handle: CropHandle,
    start: [f32; 2],
    pointer: [f32; 2],
    size: [u32; 2],
    scale: f32,
    shift: bool,
) -> Rect {
    let (sw, sh) = (size[0] as f32, size[1] as f32);
    let [x, y, w, h] = start_crop;
    let min_edge = (MIN_PT * scale.max(1.0)).ceil().max(1.0);
    let min_w = min_edge.min(sw).min(w.max(1.0));
    let min_h = min_edge.min(sh).min(h.max(1.0));
    let px = pointer[0].clamp(0.0, sw);
    let py = pointer[1].clamp(0.0, sh);
    match handle {
        CropHandle::Interior => {
            let nx = (x + px - start[0]).round().clamp(0.0, (sw - w).max(0.0));
            let ny = (y + py - start[1]).round().clamp(0.0, (sh - h).max(0.0));
            [nx, ny, w, h]
        }
        CropHandle::Top => {
            let bottom = y + h;
            let top = py.round().clamp(0.0, (bottom - min_h).max(0.0));
            [x, top, w, bottom - top]
        }
        CropHandle::Bottom => {
            let bottom = py.round().clamp((y + min_h).min(sh), sh);
            [x, y, w, bottom - y]
        }
        CropHandle::Left => {
            let right = x + w;
            let left = px.round().clamp(0.0, (right - min_w).max(0.0));
            [left, y, right - left, h]
        }
        CropHandle::Right => {
            let right = px.round().clamp((x + min_w).min(sw), sw);
            [x, y, right - x, h]
        }
        CropHandle::TopLeft
        | CropHandle::TopRight
        | CropHandle::BottomRight
        | CropHandle::BottomLeft => {
            let (left, top, right, bottom) = (x, y, x + w, y + h);
            let moving_left = matches!(handle, CropHandle::TopLeft | CropHandle::BottomLeft);
            let moving_top = matches!(handle, CropHandle::TopLeft | CropHandle::TopRight);
            let ax = if moving_left { right } else { left };
            let ay = if moving_top { bottom } else { top };
            let (ex, ey) = if shift && w > 0.0 && h > 0.0 {
                let raw_w = (if moving_left { ax - px } else { px - ax }).max(0.0);
                let raw_h = (if moving_top { ay - py } else { py - ay }).max(0.0);
                let max_w = (if moving_left { ax } else { sw - ax }).max(0.0);
                let max_h = (if moving_top { ay } else { sh - ay }).max(0.0);
                let min_factor = (min_w / w).max(min_h / h);
                let max_factor = (max_w / w).min(max_h / h).max(min_factor);
                let factor = (raw_w / w).max(raw_h / h).max(min_factor).min(max_factor);
                let new_w = w * factor;
                let new_h = h * factor;
                let ex = if moving_left { ax - new_w } else { ax + new_w };
                let ey = if moving_top { ay - new_h } else { ay + new_h };
                (ex.round().clamp(0.0, sw), ey.round().clamp(0.0, sh))
            } else {
                let ex = if moving_left {
                    px.round().clamp(0.0, (ax - min_w).max(0.0))
                } else {
                    px.round().clamp((ax + min_w).min(sw), sw)
                };
                let ey = if moving_top {
                    py.round().clamp(0.0, (ay - min_h).max(0.0))
                } else {
                    py.round().clamp((ay + min_h).min(sh), sh)
                };
                (ex, ey)
            };
            let (x0, x1) = if moving_left { (ex, ax) } else { (ax, ex) };
            let (y0, y1) = if moving_top { (ey, ay) } else { (ay, ey) };
            [x0, y0, x1 - x0, y1 - y0]
        }
    }
}

/// The crop frame as whole shot pixels inside `size`, or `None` when it
/// covers the whole shot and leaves nothing to crop.
pub(super) fn normalize_crop(rect: Rect, size: [u32; 2]) -> Option<Rect> {
    let (sw, sh) = (size[0] as f32, size[1] as f32);
    let [x, y, w, h] = rect;
    let clamp_x = |v: f32| v.round().clamp(0.0, sw);
    let clamp_y = |v: f32| v.round().clamp(0.0, sh);
    let x0 = clamp_x(x.min(x + w));
    let x1 = clamp_x(x.max(x + w));
    let y0 = clamp_y(y.min(y + h));
    let y1 = clamp_y(y.max(y + h));
    let (w, h) = (x1 - x0, y1 - y0);
    (x0 != 0.0 || y0 != 0.0 || w != sw || h != sh).then_some([x0, y0, w, h])
}

/// `rgba` (`width` pixels wide) cut to `rect`.
pub(crate) fn crop(rgba: &[u8], width: u32, rect: [u32; 4]) -> Vec<u8> {
    let [x, y, w, h] = rect;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for row in y..y + h {
        let start = ((row * width + x) * 4) as usize;
        out.extend_from_slice(&rgba[start..start + (w * 4) as usize]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(tool: Tool, points: &[[f32; 2]], style: Style) -> Ink {
        let mut ink = Ink::new(tool, points[0], style);
        ink.points = points.to_vec();
        ink
    }

    #[test]
    fn tools_are_in_v11_order_with_names_and_shortcuts() {
        assert_eq!(Tool::default(), Tool::Arrow);
        let expected = [
            ("Select", "V"),
            ("Pen", "P"),
            ("Line", "L"),
            ("Arrow", "A"),
            ("Shape", "B"),
            ("Highlight", "H"),
            ("Spotlight", "S"),
            ("Redact", "R"),
            ("Text", "T"),
            ("Crop", "C"),
        ];
        assert_eq!(Tool::ALL.len(), expected.len());
        for (tool, (name, key)) in Tool::ALL.into_iter().zip(expected) {
            assert_eq!(tool.name(), name);
            assert_eq!(tool.shortcut(), key);
        }
    }

    #[test]
    fn ink_new_keeps_points_nonempty() {
        let at = [12.0, 34.0];
        let style = Style::default();
        let pen = Ink::new(Tool::Pen, at, style);
        assert_eq!(pen.points, vec![at]);
        assert!(pen.text.is_empty());
        assert!(pen.comment.is_empty());
        let text = Ink::new(Tool::Text, at, style);
        assert_eq!(text.points, vec![at]);
        for tool in [
            Tool::Select,
            Tool::Line,
            Tool::Arrow,
            Tool::Box,
            Tool::Highlight,
            Tool::Spotlight,
            Tool::Redact,
            Tool::Crop,
        ] {
            let drag = Ink::new(tool, at, style);
            assert_eq!(drag.points, vec![at, at], "{tool:?}");
        }
    }

    #[test]
    fn a_click_leaves_no_mark() {
        let at = [10.0, 10.0];
        let style = Style::default();
        assert!(
            Mark::Ink(ink(Tool::Arrow, &[at, [12.0, 11.0]], style))
                .finished(2.0)
                .is_none()
        );
        assert!(
            Mark::Ink(ink(Tool::Line, &[at, [12.0, 11.0]], style))
                .finished(2.0)
                .is_none()
        );
        assert!(
            Mark::Ink(ink(Tool::Box, &[at, [60.0, 12.0]], style))
                .finished(2.0)
                .is_none()
        );
        let mut blank = Ink::new(Tool::Text, at, style);
        blank.text = "  ".into();
        assert!(Mark::Ink(blank).finished(2.0).is_none());
        assert!(
            Mark::Ink(Ink::new(Tool::Pen, at, style))
                .finished(2.0)
                .is_some()
        );
        assert!(
            Mark::Ink(ink(Tool::Box, &[at, [60.0, 60.0]], style))
                .finished(2.0)
                .is_some()
        );
        assert!(
            Mark::Ink(ink(Tool::Line, &[at, [60.0, 60.0]], style))
                .finished(2.0)
                .is_some()
        );
        for tool in [Tool::Select, Tool::Crop] {
            assert!(
                Mark::Ink(ink(tool, &[at, [60.0, 60.0]], style))
                    .finished(1.0)
                    .is_none(),
                "{tool:?}"
            );
        }
    }

    #[test]
    fn a_redaction_is_whole_pixels_and_grows_outward() {
        let redact = Mark::Ink(ink(
            Tool::Redact,
            &[[50.4, 60.2], [10.1, 20.9]],
            Style::default(),
        ));
        assert_eq!(redact.redaction(), Some([10.0, 20.0, 51.0, 61.0]));
        assert!(redact.segments(2.0).is_empty());
        let highlight = Mark::Ink(ink(
            Tool::Highlight,
            &[[10.0, 20.0], [50.0, 60.0]],
            Style::default(),
        ));
        assert_eq!(highlight.redaction(), None);
    }

    #[test]
    fn an_arrows_head_points_back_along_its_shaft() {
        let style = Style {
            size: 4,
            ..Style::default()
        };
        let arrow = ink(Tool::Arrow, &[[0.0, 0.0], [200.0, 0.0]], style);
        let segments = arrow.segments(2.0);
        assert_eq!(segments.len(), 3);
        let width = f32::from(style.size) * 2.0;
        assert_eq!(segments[0], ([0.0, 0.0], [200.0, 0.0], width));
        let head = (HEAD_BASE_PT + f32::from(style.size) * HEAD_WIDTH) * 2.0;
        for (tip, end, stroke) in &segments[1..] {
            assert_eq!(*tip, [200.0, 0.0]);
            assert!(end[0] < 200.0, "{end:?}");
            assert!((distance(*tip, *end) - head).abs() < 0.001);
            assert_eq!(*stroke, width);
        }
        assert!(
            segments[1].1[1] * segments[2].1[1] < 0.0,
            "one side each way"
        );
        let short = ink(Tool::Arrow, &[[0.0, 0.0], [20.0, 0.0]], style);
        let short_segments = short.segments(1.0);
        assert!((distance(short_segments[1].0, short_segments[1].1) - 12.0).abs() < 0.001);
    }

    #[test]
    fn a_box_is_the_same_whichever_way_it_was_dragged() {
        let a = ink(Tool::Box, &[[10.0, 10.0], [50.0, 40.0]], Style::default());
        let b = ink(Tool::Box, &[[50.0, 40.0], [10.0, 10.0]], Style::default());
        let segments = a.segments(1.0);
        assert_eq!(segments.len(), 4);
        assert_eq!(segments, b.segments(1.0));
        assert!(segments.iter().all(|(_, _, width)| *width == 4.0));
    }

    #[test]
    fn shapes_outline_rounded_rectangles_and_ellipses() {
        let rect = [10.0, 20.0, 110.0, 70.0];
        let rounded_style = Style {
            shape: Shape::Rounded,
            size: 6,
            ..Style::default()
        };
        let rounded = ink(Tool::Box, &[[10.0, 20.0], [110.0, 70.0]], rounded_style);
        let segments = rounded.segments(2.0);
        assert!(segments.len() > 4);
        assert!(segments.iter().all(|(_, _, width)| *width == 12.0));
        assert_eq!(segments.first().unwrap().0, segments.last().unwrap().1);
        assert!(
            segments.iter().all(|(a, b, _)| {
                [a, b].iter().all(|p| {
                    p[0] >= rect[0] - 0.001
                        && p[0] <= rect[2] + 0.001
                        && p[1] >= rect[1] - 0.001
                        && p[1] <= rect[3] + 0.001
                })
            }),
            "outline stays inside its rectangle"
        );
        assert!(
            segments
                .iter()
                .all(|(a, b, _)| *a != [rect[0], rect[1]] && *b != [rect[0], rect[1]]),
            "rounded corners cut the square corner away"
        );

        let ellipse_style = Style {
            shape: Shape::Ellipse,
            ..Style::default()
        };
        let ellipse = ink(Tool::Box, &[[10.0, 20.0], [110.0, 70.0]], ellipse_style);
        let segments = ellipse.segments(1.0);
        assert_eq!(segments.len(), ELLIPSE_STEPS);
        assert_eq!(segments.first().unwrap().0, segments.last().unwrap().1);
        for (a, b, width) in segments {
            assert_eq!(width, 4.0);
            for p in [a, b] {
                let dx = (p[0] - 60.0) / 50.0;
                let dy = (p[1] - 45.0) / 25.0;
                assert!((dx * dx + dy * dy - 1.0).abs() < 0.0001, "{p:?}");
            }
        }
    }

    #[test]
    fn spotlight_hit_follows_its_outline() {
        let size = Style::default();
        let rect = ink(Tool::Spotlight, &[[0.0, 0.0], [100.0, 50.0]], size);
        assert_eq!(rect.bounds(2.0), [0.0, 0.0, 100.0, 50.0]);
        assert!(rect.hit([0.0, 0.0], 2.0));
        assert!(!rect.hit([-5.0, 25.0], 2.0));

        let ellipse = ink(
            Tool::Spotlight,
            &[[0.0, 0.0], [100.0, 50.0]],
            Style {
                shape: Shape::Ellipse,
                ..size
            },
        );
        assert!(ellipse.hit([50.0, 25.0], 2.0));
        assert!(!ellipse.hit([2.0, 2.0], 2.0));

        let rounded = ink(
            Tool::Spotlight,
            &[[0.0, 0.0], [100.0, 50.0]],
            Style {
                shape: Shape::Rounded,
                ..size
            },
        );
        assert!(rounded.hit([50.0, 25.0], 2.0));
        assert!(!rounded.hit([0.5, 0.5], 2.0));
    }

    #[test]
    fn strokes_hit_only_near_the_stroke() {
        let style = Style::default();
        let line = ink(Tool::Line, &[[0.0, 0.0], [100.0, 100.0]], style);
        assert_eq!(line.bounds(2.0), [0.0, 0.0, 100.0, 100.0]);
        assert!(line.hit([50.0, 50.0], 1.0));
        assert!(line.hit([52.0, 50.0], 1.0));
        assert!(!line.hit([80.0, 20.0], 1.0));

        let pen = ink(Tool::Pen, &[[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]], style);
        assert_eq!(pen.bounds(1.0), [0.0, 0.0, 50.0, 50.0]);
        assert!(pen.hit([25.0, 3.0], 1.0));
        assert!(pen.hit([49.0, 25.0], 1.0));
        assert!(!pen.hit([10.0, 40.0], 1.0));

        let arrow = ink(Tool::Arrow, &[[0.0, 0.0], [100.0, 0.0]], style);
        assert!(arrow.hit([50.0, 0.0], 1.0));
        assert!(!arrow.hit([50.0, 30.0], 1.0));
        let head = arrow.segments(1.0)[1];
        let middle = [(head.0[0] + head.1[0]) * 0.5, (head.0[1] + head.1[1]) * 0.5];
        assert!(arrow.hit(middle, 1.0));
    }

    #[test]
    fn rectangular_marks_hit_the_whole_block_and_pad() {
        let style = Style::default();
        for tool in [Tool::Box, Tool::Highlight, Tool::Redact] {
            let mark = ink(tool, &[[10.0, 20.0], [110.0, 80.0]], style);
            assert_eq!(mark.bounds(2.0), [10.0, 20.0, 110.0, 80.0]);
            assert!(mark.hit([60.0, 50.0], 2.0), "{tool:?}");
            assert!(mark.hit([5.0, 50.0], 2.0), "{tool:?}");
            assert!(!mark.hit([-20.0, 50.0], 2.0), "{tool:?}");
        }
        let reversed = ink(Tool::Box, &[[110.0, 80.0], [10.0, 20.0]], style);
        assert_eq!(reversed.bounds(1.0), [10.0, 20.0, 110.0, 80.0]);
        assert!(reversed.hit([60.0, 50.0], 1.0));
    }

    #[test]
    fn filled_shapes_hit_inside_and_outlined_boxes_keep_block_hits() {
        let rect = [[20.0, 20.0], [120.0, 80.0]];
        let filled = Style {
            filled: true,
            ..Style::default()
        };
        for shape in Shape::ALL {
            let mark = ink(Tool::Box, &rect, Style { shape, ..filled });
            assert_eq!(mark.bounds(1.0), [20.0, 20.0, 120.0, 80.0], "{shape:?}");
            assert!(mark.hit([70.0, 50.0], 1.0), "{shape:?} center");
            assert!(
                !mark.hit([15.0, 50.0], 1.0),
                "{shape:?} pad outside the shape"
            );
            assert!(
                !mark.hit([5.0, 50.0], 1.0),
                "{shape:?} outside bounds and pad"
            );
        }
        for shape in [Shape::Rounded, Shape::Ellipse] {
            let mark = ink(Tool::Box, &rect, Style { shape, ..filled });
            assert!(
                !mark.hit([22.0, 22.0], 1.0),
                "{shape:?} square corner stays outside the filled shape"
            );
        }
        let rectangle = ink(
            Tool::Box,
            &rect,
            Style {
                shape: Shape::Rectangle,
                ..filled
            },
        );
        assert!(
            rectangle.hit([22.0, 22.0], 1.0),
            "rectangle fills its corner"
        );

        let outlined = ink(Tool::Box, &rect, Style::default());
        assert!(!outlined.style.filled);
        assert!(
            outlined.hit([22.0, 22.0], 1.0),
            "outlined corner stays clickable"
        );
        assert!(
            outlined.hit([15.0, 50.0], 1.0),
            "outlined pad stays clickable"
        );
        assert!(
            !outlined.hit([5.0, 50.0], 1.0),
            "outlined bounds and pad still apply"
        );
    }

    #[test]
    fn text_bounds_match_rune_measurement_and_backed_padding() {
        let at = [20.0, 30.0];
        let style = Style::text();
        let mut plain = Ink::new(Tool::Text, at, style);
        plain.text = "Hello".into();

        let face = super::super::text::font(style, 1.0);
        let (width, _) = rune::text::measure(&plain.text, &[], face, None);
        let expected = [at[0], at[1], at[0] + width, at[1] + face.line_height];
        assert_eq!(plain.bounds(1.0), expected);
        assert!((expected[3] - expected[1] - 30.0).abs() < 0.001);
        assert!(plain.hit([25.0, 35.0], 1.0));
        assert!(!plain.hit([300.0, 35.0], 1.0));

        let face = super::super::text::font(style, 2.0);
        let (width, _) = rune::text::measure(&plain.text, &[], face, None);
        let expected = [at[0], at[1], at[0] + width, at[1] + face.line_height];
        assert_eq!(plain.bounds(2.0), expected);

        let label_style = Style {
            text: TextStyle::Label,
            ..style
        };
        let mut label = Ink::new(Tool::Text, at, label_style);
        label.text = "Hello".into();
        let face = super::super::text::font(label_style, 1.0);
        let (width, _) = rune::text::measure(&label.text, &[], face, None);
        let (px, py) = (face.size * 0.32, face.size * 0.15);
        let expected = [
            at[0] - px,
            at[1] - py,
            at[0] + width + px,
            at[1] + face.line_height + py,
        ];
        assert_eq!(label.bounds(1.0), expected);

        let pill_style = Style {
            text: TextStyle::Pill,
            ..style
        };
        let mut pill = Ink::new(Tool::Text, at, pill_style);
        pill.text = "Hello".into();
        let face = super::super::text::font(pill_style, 1.0);
        let (width, _) = rune::text::measure(&pill.text, &[], face, None);
        let (px, py) = (face.size * 0.56, face.size * 0.15);
        let expected = [
            at[0] - px,
            at[1] - py,
            at[0] + width + px,
            at[1] + face.line_height + py,
        ];
        assert_eq!(pill.bounds(1.0), expected);
    }

    #[test]
    fn text_bounds_follow_measured_wide_glyphs() {
        let at = [12.0, 18.0];
        let style = Style::text();
        let mut cjk = Ink::new(Tool::Text, at, style);
        cjk.text = "预订登机口".into();
        let face = super::super::text::font(style, 1.0);
        let (width, _) = rune::text::measure(&cjk.text, &[], face, None);
        let expected = [at[0], at[1], at[0] + width, at[1] + face.line_height];
        assert_eq!(cjk.bounds(1.0), expected);
    }

    #[test]
    fn pen_strokes_smooth_and_keep_pressure_widths() {
        let style = Style {
            size: 6,
            ..Style::default()
        };
        let pen = ink(
            Tool::Pen,
            &[
                [0.0, 0.0],
                [10.0, 0.0],
                [20.0, 10.0],
                [30.0, 10.0],
                [40.0, 0.0],
            ],
            style,
        );
        let segments = pen.segments(1.0);
        assert!(segments.len() > 4, "smoothing adds curve points");
        assert_eq!(segments.first().unwrap().0, [0.0, 0.0]);
        assert_eq!(segments.last().unwrap().1, [40.0, 0.0]);
        for (_, _, width) in &segments {
            assert!(*width >= 6.0 * 0.55 && *width <= 6.0 * 1.15, "{width}");
        }
        let scaled_pen = ink(
            Tool::Pen,
            &[
                [0.0, 0.0],
                [20.0, 0.0],
                [40.0, 20.0],
                [60.0, 20.0],
                [80.0, 0.0],
            ],
            style,
        );
        let scaled = scaled_pen.segments(2.0);
        assert_eq!(scaled.first().unwrap().0, [0.0, 0.0]);
        assert!((scaled.last().unwrap().1[0] - 80.0).abs() < 0.001);
        assert!((scaled[0].2 - segments[0].2 * 2.0).abs() < 0.001);

        let dot = Ink::new(Tool::Pen, [5.0, 6.0], Style::default());
        let dot_segments = dot.segments(2.0);
        assert_eq!(dot_segments.len(), 1);
        assert_eq!(dot_segments[0].0, [5.0, 6.0]);
        assert_eq!(dot_segments[0].1, [5.0, 6.0]);
        assert!(dot_segments[0].2 > 0.0);
    }

    #[test]
    fn a_crop_stays_inside_the_shot_on_whole_pixels() {
        assert_eq!(
            crop_rect([-20.0, 30.4], [90.6, 500.0], [100, 200], 2.0),
            Some([0.0, 30.0, 91.0, 170.0])
        );
        assert_eq!(crop_rect([10.0, 10.0], [12.0, 80.0], [100, 200], 2.0), None);
        assert_eq!(pixel_rect(None, [100, 200]), [0, 0, 100, 200]);
        assert_eq!(
            pixel_rect(Some([90.0, 10.0, 40.0, 10.0]), [100, 200]),
            [90, 10, 10, 10]
        );
    }

    #[test]
    fn cropping_keeps_the_rows_inside() {
        let rgba: Vec<u8> = (0..4 * 3 * 4).map(|v| v as u8).collect();
        let out = crop(&rgba, 4, [1, 1, 2, 2]);
        assert_eq!(out.len(), 16);
        assert_eq!(&out[..4], &rgba[20..24]);
        assert_eq!(&out[8..12], &rgba[36..40]);
    }

    #[test]
    fn crop_handles_sit_on_corners_edges_and_center() {
        assert_eq!(CROP_HANDLE_REACH_PT, 10.0);
        assert_eq!(
            CROP_HANDLES,
            [
                CropHandle::TopLeft,
                CropHandle::Top,
                CropHandle::TopRight,
                CropHandle::Right,
                CropHandle::BottomRight,
                CropHandle::Bottom,
                CropHandle::BottomLeft,
                CropHandle::Left,
            ]
        );
        let rect = [10.0, 20.0, 100.0, 60.0];
        let expected = [
            (CropHandle::TopLeft, [10.0, 20.0]),
            (CropHandle::Top, [60.0, 20.0]),
            (CropHandle::TopRight, [110.0, 20.0]),
            (CropHandle::Right, [110.0, 50.0]),
            (CropHandle::BottomRight, [110.0, 80.0]),
            (CropHandle::Bottom, [60.0, 80.0]),
            (CropHandle::BottomLeft, [10.0, 80.0]),
            (CropHandle::Left, [10.0, 50.0]),
            (CropHandle::Interior, [60.0, 50.0]),
        ];
        for (handle, point) in expected {
            assert_eq!(crop_handle_center(rect, handle), point, "{handle:?}");
        }
    }

    #[test]
    fn crop_handle_hits_handles_reach_interior_and_corners_win_ties() {
        let rect = [100.0, 100.0, 120.0, 80.0];
        for handle in CROP_HANDLES {
            let center = crop_handle_center(rect, handle);
            assert_eq!(
                hit_crop_handle(rect, center, 1.0),
                Some(handle),
                "{handle:?}"
            );
        }
        assert_eq!(
            hit_crop_handle(rect, [94.0, 94.0], 1.0),
            Some(CropHandle::TopLeft)
        );
        assert_eq!(hit_crop_handle(rect, [88.0, 88.0], 1.0), None);
        assert_eq!(
            hit_crop_handle(rect, [160.0, 92.0], 1.0),
            Some(CropHandle::Top)
        );
        assert_eq!(hit_crop_handle(rect, [160.0, 88.0], 1.0), None);
        assert_eq!(
            hit_crop_handle(rect, [228.0, 140.0], 1.0),
            Some(CropHandle::Right)
        );
        assert_eq!(
            hit_crop_handle(rect, [160.0, 188.0], 1.0),
            Some(CropHandle::Bottom)
        );
        assert_eq!(
            hit_crop_handle(rect, [92.0, 140.0], 1.0),
            Some(CropHandle::Left)
        );
        assert_eq!(hit_crop_handle(rect, [160.0, 84.0], 1.0), None);
        assert_eq!(
            hit_crop_handle(rect, [160.0, 84.0], 2.0),
            Some(CropHandle::Top)
        );
        assert_eq!(
            hit_crop_handle(rect, [160.0, 92.0], 0.25),
            Some(CropHandle::Top)
        );
        assert_eq!(
            hit_crop_handle(rect, [160.0, 140.0], 1.0),
            Some(CropHandle::Interior)
        );
        assert_eq!(
            hit_crop_handle(rect, [160.0, 112.0], 1.0),
            Some(CropHandle::Interior)
        );
        assert_eq!(hit_crop_handle(rect, [0.0, 0.0], 1.0), None);
        assert_eq!(hit_crop_handle(rect, [300.0, 300.0], 1.0), None);

        let tiny = [50.0, 50.0, 1.0, 1.0];
        assert_eq!(
            hit_crop_handle(tiny, [50.25, 50.0], 1.0),
            Some(CropHandle::TopLeft)
        );
        assert_eq!(
            hit_crop_handle(tiny, [50.75, 50.0], 1.0),
            Some(CropHandle::TopRight)
        );
        assert_eq!(
            hit_crop_handle(tiny, [50.5, 50.0], 1.0),
            Some(CropHandle::Top)
        );
        let flat = [50.0, 50.0, 0.0, 40.0];
        assert_eq!(
            hit_crop_handle(flat, [50.0, 50.0], 1.0),
            Some(CropHandle::TopLeft)
        );
    }

    #[test]
    fn edge_midpoint_drags_move_only_their_edge() {
        let start_crop = [100.0, 80.0, 200.0, 120.0];
        let drag = |handle, pointer| {
            adjust_crop(
                start_crop,
                handle,
                [150.0, 100.0],
                pointer,
                [400, 300],
                1.0,
                false,
            )
        };
        assert_eq!(
            drag(CropHandle::Top, [170.0, 50.0]),
            [100.0, 50.0, 200.0, 150.0]
        );
        assert_eq!(
            drag(CropHandle::Top, [170.0, 49.6]),
            [100.0, 50.0, 200.0, 150.0]
        );
        assert_eq!(
            drag(CropHandle::Top, [170.0, -40.0]),
            [100.0, 0.0, 200.0, 200.0]
        );
        assert_eq!(
            drag(CropHandle::Top, [170.0, 199.0]),
            [100.0, 196.0, 200.0, 4.0]
        );
        assert_eq!(
            drag(CropHandle::Bottom, [170.0, 260.0]),
            [100.0, 80.0, 200.0, 180.0]
        );
        assert_eq!(
            drag(CropHandle::Bottom, [170.0, 999.0]),
            [100.0, 80.0, 200.0, 220.0]
        );
        assert_eq!(
            drag(CropHandle::Bottom, [170.0, 81.0]),
            [100.0, 80.0, 200.0, 4.0]
        );
        assert_eq!(
            drag(CropHandle::Left, [70.0, 110.0]),
            [70.0, 80.0, 230.0, 120.0]
        );
        assert_eq!(
            drag(CropHandle::Left, [-50.0, 110.0]),
            [0.0, 80.0, 300.0, 120.0]
        );
        assert_eq!(
            drag(CropHandle::Left, [299.0, 110.0]),
            [296.0, 80.0, 4.0, 120.0]
        );
        assert_eq!(
            drag(CropHandle::Right, [350.0, 110.0]),
            [100.0, 80.0, 250.0, 120.0]
        );
        assert_eq!(
            drag(CropHandle::Right, [999.0, 110.0]),
            [100.0, 80.0, 300.0, 120.0]
        );
        assert_eq!(
            drag(CropHandle::Right, [101.0, 110.0]),
            [100.0, 80.0, 4.0, 120.0]
        );
        assert_eq!(
            adjust_crop(
                start_crop,
                CropHandle::Left,
                [150.0, 100.0],
                [295.0, 110.0],
                [400, 300],
                2.0,
                false,
            ),
            [292.0, 80.0, 8.0, 120.0]
        );
    }

    #[test]
    fn corner_drags_anchor_opposite_corner_and_clamp() {
        let start_crop = [100.0, 80.0, 200.0, 120.0];
        let drag = |handle, pointer| {
            adjust_crop(
                start_crop,
                handle,
                [150.0, 140.0],
                pointer,
                [400, 300],
                1.0,
                false,
            )
        };
        assert_eq!(
            drag(CropHandle::TopLeft, [60.0, 40.0]),
            [60.0, 40.0, 240.0, 160.0]
        );
        assert_eq!(
            drag(CropHandle::TopLeft, [60.4, 39.6]),
            [60.0, 40.0, 240.0, 160.0]
        );
        assert_eq!(
            drag(CropHandle::TopLeft, [-30.0, -20.0]),
            [0.0, 0.0, 300.0, 200.0]
        );
        assert_eq!(
            drag(CropHandle::TopLeft, [299.0, 199.0]),
            [296.0, 196.0, 4.0, 4.0]
        );

        assert_eq!(
            drag(CropHandle::TopRight, [350.0, 50.0]),
            [100.0, 50.0, 250.0, 150.0]
        );
        assert_eq!(
            drag(CropHandle::TopRight, [999.0, -10.0]),
            [100.0, 0.0, 300.0, 200.0]
        );
        assert_eq!(
            drag(CropHandle::TopRight, [101.0, 199.0]),
            [100.0, 196.0, 4.0, 4.0]
        );

        assert_eq!(
            drag(CropHandle::BottomRight, [360.0, 260.0]),
            [100.0, 80.0, 260.0, 180.0]
        );
        assert_eq!(
            drag(CropHandle::BottomRight, [999.0, 999.0]),
            [100.0, 80.0, 300.0, 220.0]
        );
        assert_eq!(
            drag(CropHandle::BottomRight, [101.0, 81.0]),
            [100.0, 80.0, 4.0, 4.0]
        );

        assert_eq!(
            drag(CropHandle::BottomLeft, [40.0, 250.0]),
            [40.0, 80.0, 260.0, 170.0]
        );
        assert_eq!(
            drag(CropHandle::BottomLeft, [-99.0, 999.0]),
            [0.0, 80.0, 300.0, 220.0]
        );
        assert_eq!(
            drag(CropHandle::BottomLeft, [299.0, 81.0]),
            [296.0, 80.0, 4.0, 4.0]
        );
    }

    #[test]
    fn interior_pan_clamps_to_shot_without_changing_size() {
        let start_crop = [100.0, 80.0, 200.0, 120.0];
        let start = [150.0, 100.0];
        let pan = |crop: Rect, start: [f32; 2], pointer: [f32; 2]| {
            adjust_crop(
                crop,
                CropHandle::Interior,
                start,
                pointer,
                [400, 300],
                1.0,
                false,
            )
        };
        assert_eq!(
            pan(start_crop, start, [180.0, 130.0]),
            [130.0, 110.0, 200.0, 120.0]
        );
        assert_eq!(
            pan(start_crop, start, [150.4, 100.6]),
            [100.0, 81.0, 200.0, 120.0]
        );
        assert_eq!(
            pan(start_crop, start, [0.0, 100.0]),
            [0.0, 80.0, 200.0, 120.0]
        );
        assert_eq!(
            pan(start_crop, start, [150.0, 0.0]),
            [100.0, 0.0, 200.0, 120.0]
        );
        assert_eq!(
            pan(start_crop, start, [400.0, 100.0]),
            [200.0, 80.0, 200.0, 120.0]
        );
        assert_eq!(
            pan(start_crop, start, [150.0, 300.0]),
            [100.0, 180.0, 200.0, 120.0]
        );
        assert_eq!(
            pan(start_crop, start, [400.0, 300.0]),
            [200.0, 180.0, 200.0, 120.0]
        );
        let full = [0.0, 0.0, 400.0, 300.0];
        assert_eq!(pan(full, [200.0, 150.0], [399.0, 299.0]), full);
        assert_eq!(pan(full, [200.0, 150.0], [0.0, 0.0]), full);
    }

    #[test]
    fn shift_locks_corner_aspect_ratio_within_bounds_and_min_size() {
        let start_crop = [100.0, 80.0, 200.0, 100.0];
        let lock = |crop: Rect, handle, pointer| {
            adjust_crop(crop, handle, [0.0, 0.0], pointer, [400, 300], 1.0, true)
        };
        assert_eq!(
            lock(start_crop, CropHandle::TopLeft, [200.0, 60.0]),
            [60.0, 60.0, 240.0, 120.0]
        );
        assert_eq!(
            lock(start_crop, CropHandle::TopRight, [250.0, 40.0]),
            [100.0, 40.0, 280.0, 140.0]
        );
        assert_eq!(
            lock(start_crop, CropHandle::BottomRight, [260.0, 160.0]),
            [100.0, 80.0, 160.0, 80.0]
        );
        assert_eq!(
            lock(start_crop, CropHandle::BottomLeft, [40.0, 200.0]),
            [40.0, 80.0, 260.0, 130.0]
        );
        assert_eq!(
            lock(start_crop, CropHandle::BottomRight, [320.0, 240.0]),
            [100.0, 80.0, 300.0, 150.0]
        );
        assert_eq!(
            lock(start_crop, CropHandle::TopLeft, [299.0, 179.0]),
            [292.0, 176.0, 8.0, 4.0]
        );
        assert_eq!(
            lock(
                [100.0, 80.0, 100.0, 100.0],
                CropHandle::BottomRight,
                [400.0, 300.0]
            ),
            [100.0, 80.0, 220.0, 220.0]
        );
        assert_eq!(
            adjust_crop(
                start_crop,
                CropHandle::TopLeft,
                [0.0, 0.0],
                [200.0, 60.0],
                [400, 300],
                1.0,
                false,
            ),
            [200.0, 60.0, 100.0, 120.0]
        );
    }

    #[test]
    fn normalize_crop_rounds_clamps_and_drops_full_bounds() {
        let size = [400, 300];
        assert_eq!(normalize_crop([0.0, 0.0, 400.0, 300.0], size), None);
        assert_eq!(normalize_crop([-0.2, 0.3, 400.4, 299.4], size), None);
        assert_eq!(
            normalize_crop([10.4, 20.6, 100.2, 50.8], size),
            Some([10.0, 21.0, 101.0, 50.0])
        );
        assert_eq!(
            normalize_crop([380.0, 280.0, 50.0, 50.0], size),
            Some([380.0, 280.0, 20.0, 20.0])
        );
        assert_eq!(
            normalize_crop([-20.0, -10.0, 100.0, 80.0], size),
            Some([0.0, 0.0, 80.0, 70.0])
        );
        assert_eq!(
            normalize_crop([110.0, 80.0, -100.0, -60.0], size),
            Some([10.0, 20.0, 100.0, 60.0])
        );
    }
}
