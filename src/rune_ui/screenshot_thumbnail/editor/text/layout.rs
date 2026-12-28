//! Shared shot-pixel measurement, viewport clamping, and side-handle geometry
//! for v11 screenshot-editor text marks.

use rune::text::RichLayoutOptions;

use super::super::Editor;
use super::super::input::Gesture;
use super::super::marks::{Ink, Mark, Rect, Tool};
use super::super::render::SELECT_PAD;
use super::super::style::{Style, TextStyle};
use super::{TextSide, TextWidthDrag, TextWidthTarget, font};

/// Clearance kept between text (including its backing) and the viewport edge, in points.
pub(in super::super) const EDGE_INSET_PT: f32 = 8.0;
/// Readable minimum wrap width when a new draft grows near the right edge, in points.
pub(super) const MIN_START_WIDTH_PT: f32 = 120.0;
/// Minimum user-resizable wrap width floor, in points.
const MIN_WIDTH_PT: f32 = 40.0;
/// Radial hit reach around a text side handle, in view points.
pub(super) const TEXT_HANDLE_REACH_PT: f32 = 8.0;

#[derive(Clone, Copy, Debug)]
pub(in super::super) struct TextLayout {
    pub(in super::super) width: f32,
    pub(in super::super) height: f32,
    pub(in super::super) pad: [f32; 2],
    pub(in super::super) wrapped: bool,
    pub(in super::super) multiline: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Wrap {
    /// Wrap column width in shot pixels.
    pub(super) limit: Option<f32>,
    /// Whether the width was explicitly chosen (or persisted on a mark).
    pub(super) explicit: bool,
}

/// Panic-proof clamp for degenerate or non-finite viewport/font dimensions.
pub(super) fn clamp_span(v: f32, lo: f32, hi: f32) -> f32 {
    if !lo.is_finite() {
        return 0.0;
    }
    if !v.is_finite() || !hi.is_finite() || hi < lo {
        return lo;
    }
    v.clamp(lo, hi)
}

pub(super) fn valid_width(width: Option<f32>) -> Option<f32> {
    width.filter(|&w| w.is_finite() && w > 0.0)
}

fn safe_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.max(0.01)
    } else {
        1.0
    }
}

/// Backing padding `[px, py]` for a backed text style at `face_size`.
pub(super) fn backing_pad(style: Style, face_size: f32) -> [f32; 2] {
    if !style.text.backed() {
        return [0.0, 0.0];
    }
    let px = face_size
        * if style.text == TextStyle::Pill {
            0.56
        } else {
            0.32
        };
    [px, face_size * 0.15]
}

fn measure_wrapped(value: &str, face: rune::TextStyle, max_width: f32) -> (f32, f32) {
    rune::text::measure_with(
        value,
        &[],
        face,
        Some(max_width),
        RichLayoutOptions::new().wrap_anywhere(),
    )
}

/// Shared text measurement in shot pixels (`scale` = shot pixels per point,
/// `max_width` in shot pixels). Live rendering multiplies the result by `fit`
/// so wrapping and backing metrics stay aligned with export (`fit == 1.0`).
pub(in super::super) fn measure(
    value: &str,
    style: Style,
    scale: f32,
    max_width: Option<f32>,
) -> TextLayout {
    let face = font(style, safe_scale(scale));
    let has_newline = value.contains('\n') || value.contains('\r');
    let (unwrapped_w, unwrapped_h) = rune::text::measure(value, &[], face, None);
    let wrap_at = valid_width(max_width).filter(|&w| unwrapped_w > w);
    let (width, mut height, wrapped) = if let Some(w) = wrap_at {
        let (mw, mh) = measure_wrapped(value, face, w);
        (mw, mh.max(face.line_height), true)
    } else if has_newline {
        (unwrapped_w, unwrapped_h.max(face.line_height), false)
    } else {
        // Keep exact single-line height so existing unwrapped goldens never drift.
        (unwrapped_w, face.line_height, false)
    };
    let trailing = value.bytes().rev().take_while(|&b| b == b'\n').count();
    if trailing > 0 {
        let trimmed = &value[..value.len() - trailing];
        let base_h = if trimmed.is_empty() {
            face.line_height
        } else if let Some(w) = wrap_at {
            measure_wrapped(trimmed, face, w).1.max(face.line_height)
        } else {
            rune::text::measure(trimmed, &[], face, None)
                .1
                .max(face.line_height)
        };
        height = height.max(base_h + trailing as f32 * face.line_height);
    }
    let pad = if value.is_empty() {
        [0.0, 0.0]
    } else {
        backing_pad(style, face.size)
    };
    let multiline = has_newline || wrapped || height > face.line_height + 0.5;
    TextLayout {
        width,
        height,
        pad,
        wrapped,
        multiline,
    }
}

/// Drawn extent `[left, top, right, bottom]` of a text mark in shot pixels.
pub(in super::super) fn bounds(
    [x, y]: [f32; 2],
    value: &str,
    style: Style,
    max_width: Option<f32>,
    scale: f32,
) -> [f32; 4] {
    let m = measure(value, style, scale, max_width);
    let [px, py] = m.pad;
    [x - px, y - py, x + m.width + px, y + m.height + py]
}

pub(super) fn frame_width(m: TextLayout, wrap: Wrap) -> f32 {
    match valid_width(wrap.limit) {
        Some(w) if wrap.explicit || m.wrapped => w.max(m.width),
        _ => m.width,
    }
}

/// Selection frame `[left, top, right, bottom]` in shot pixels. When
/// `max_width` is set, the frame spans the full wrap column so the side
/// handles track drags 1:1 instead of snapping to the longest wrapped line.
pub(in super::super) fn selection_bounds(ink: &Ink, scale: f32) -> [f32; 4] {
    let [x, y] = ink.points[0];
    let limit = valid_width(ink.max_width);
    let wrap = Wrap {
        limit,
        explicit: limit.is_some(),
    };
    let m = measure(&ink.text, ink.style, scale, wrap.limit);
    let [px, py] = m.pad;
    [
        x - px,
        y - py,
        x + frame_width(m, wrap) + px,
        y + m.height + py,
    ]
}

/// Minimum user-resizable text column width, in shot pixels.
pub(super) fn min_width(style: Style, scale: f32) -> f32 {
    let scale = safe_scale(scale);
    (MIN_WIDTH_PT * scale).max(2.0 * f32::from(style.size) * scale)
}

/// Allowed region `[left, top, right, bottom]` for text content (excluding
/// backing padding, which is already inset from the viewport edges) in shot pixels.
pub(super) fn content_bounds(viewport: Rect, style: Style, scale: f32) -> [f32; 4] {
    let vx = if viewport[0].is_finite() {
        viewport[0]
    } else {
        0.0
    };
    let vy = if viewport[1].is_finite() {
        viewport[1]
    } else {
        0.0
    };
    let vw = if viewport[2].is_finite() {
        viewport[2].max(1.0)
    } else {
        1.0
    };
    let vh = if viewport[3].is_finite() {
        viewport[3].max(1.0)
    } else {
        1.0
    };
    let scale = safe_scale(scale);
    let inset_x = (EDGE_INSET_PT * scale).min(vw * 0.25).max(0.0);
    let inset_y = (EDGE_INSET_PT * scale).min(vh * 0.25).max(0.0);
    let inner_left = vx + inset_x;
    let inner_right = (vx + vw - inset_x).max(inner_left);
    let inner_top = vy + inset_y;
    let inner_bottom = (vy + vh - inset_y).max(inner_top);
    let [px, py] = backing_pad(style, f32::from(style.size) * scale);
    let (left, right) = if 2.0 * px < inner_right - inner_left {
        (inner_left + px, inner_right - px)
    } else {
        (inner_left, inner_right)
    };
    let (top, bottom) = if 2.0 * py < inner_bottom - inner_top {
        (inner_top + py, inner_bottom - py)
    } else {
        (inner_top, inner_bottom)
    };
    [left, top, right, bottom]
}

pub(super) fn clamp_caret(at: [f32; 2], viewport: Rect, style: Style, scale: f32) -> [f32; 2] {
    let [left, top, right, bottom] = content_bounds(viewport, style, scale);
    let line_h = font(style, safe_scale(scale)).line_height;
    [
        clamp_span(at[0], left, right),
        clamp_span(at[1], top, (bottom - line_h).max(top)),
    ]
}

pub(super) fn draft_wrap_limit(
    origin_x: f32,
    explicit: Option<f32>,
    viewport: Rect,
    style: Style,
    scale: f32,
) -> f32 {
    let [left, _, right, _] = content_bounds(viewport, style, scale);
    let inner_w = (right - left).max(1.0);
    if let Some(w) = valid_width(explicit) {
        return clamp_span(w, 1.0, inner_w);
    }
    let remaining = if origin_x.is_finite() {
        (right - origin_x).max(0.0)
    } else {
        inner_w
    };
    let readable_min = (MIN_START_WIDTH_PT * safe_scale(scale)).min(inner_w);
    clamp_span(remaining.max(readable_min), 1.0, inner_w)
}

/// Positions a draft or restyled text mark inside `viewport` from `origin`,
/// shifting left/up only by actual overflow. Persists `max_width` only when
/// explicitly set or when text actually wrapped against a non-degenerate cap.
pub(super) fn clamp_draft(
    origin: [f32; 2],
    value: &str,
    style: Style,
    explicit: Option<f32>,
    viewport: Rect,
    scale: f32,
    persist_wrap: bool,
) -> ([f32; 2], Option<f32>) {
    let [left, top, right, bottom] = content_bounds(viewport, style, scale);
    let inner_w = (right - left).max(1.0);
    let explicit = valid_width(explicit).map(|w| clamp_span(w, 1.0, inner_w));
    let wrap_limit = draft_wrap_limit(origin[0], explicit, viewport, style, scale);
    let m = measure(value, style, scale, Some(wrap_limit));
    let box_w = if explicit.is_some() || m.wrapped {
        wrap_limit.max(m.width)
    } else {
        m.width
    };
    let ox = if origin[0].is_finite() {
        origin[0]
    } else {
        left
    };
    let oy = if origin[1].is_finite() {
        origin[1]
    } else {
        top
    };
    let x = clamp_span(ox.min(right - box_w), left, (right - box_w).max(left));
    let y = clamp_span(oy.min(bottom - m.height), top, (bottom - m.height).max(top));
    let saved_width = if explicit.is_some() {
        explicit
    } else if persist_wrap
        && m.wrapped
        && wrap_limit >= min_width(style, scale).min(inner_w)
        && wrap_limit > 1.0
    {
        Some(wrap_limit)
    } else {
        None
    };
    ([x, y], saved_width)
}

/// Clamps a dragged text mark's anchor inside `viewport`, keeping it anchored
/// at the top/left inset when larger than the viewport.
pub(in super::super) fn clamp_move(
    at: [f32; 2],
    value: &str,
    style: Style,
    max_width: Option<f32>,
    viewport: Rect,
    scale: f32,
) -> [f32; 2] {
    let [left, top, right, bottom] = content_bounds(viewport, style, scale);
    let max_width = valid_width(max_width);
    let m = measure(value, style, scale, max_width);
    let width = max_width.map_or(m.width, |w| w.max(m.width));
    [
        clamp_span(at[0], left, (right - width).max(left)),
        clamp_span(at[1], top, (bottom - m.height).max(top)),
    ]
}

pub(super) fn hit_width_handle(
    [left, top, right, bottom]: [f32; 4],
    at: [f32; 2],
    fit: f32,
) -> Option<TextSide> {
    let fit = if fit.is_finite() { fit.max(0.01) } else { 1.0 };
    let pad = SELECT_PAD / fit;
    let reach = TEXT_HANDLE_REACH_PT / fit;
    let my = (top + bottom) * 0.5;
    let dl = (at[0] - (left - pad)).hypot(at[1] - my);
    let dr = (at[0] - (right + pad)).hypot(at[1] - my);
    match (dl <= reach, dr <= reach) {
        (true, true) => Some(if dl <= dr {
            TextSide::Left
        } else {
            TextSide::Right
        }),
        (true, false) => Some(TextSide::Left),
        (false, true) => Some(TextSide::Right),
        (false, false) => None,
    }
}

pub(super) fn resize_width(
    drag: &TextWidthDrag,
    value: &str,
    style: Style,
    dx: f32,
    viewport: Rect,
    scale: f32,
) -> ([f32; 2], f32) {
    let [left, top, right, bottom] = content_bounds(viewport, style, scale);
    let (new_x, new_w) = match drag.side {
        TextSide::Right => {
            let x = drag.start_span[0];
            let max_w = (right - x).max(1.0);
            let min_w = min_width(style, scale).min(max_w);
            let raw_w = (drag.start_span[1] - drag.start_span[0]) + dx;
            (x, clamp_span(raw_w, min_w, max_w))
        }
        TextSide::Left => {
            let anchor_right = drag.start_span[1];
            let max_w = (anchor_right - left).max(1.0);
            let min_w = min_width(style, scale).min(max_w);
            let raw_x = drag.start_span[0] + dx;
            let x = clamp_span(raw_x, left, (anchor_right - min_w).max(left));
            (x, (anchor_right - x).max(1.0))
        }
    };
    let orig_y = drag.original_points.first().map_or(top, |p| p[1]);
    let m = measure(value, style, scale, Some(new_w));
    let new_y = if orig_y + m.height > bottom {
        (bottom - m.height).max(top)
    } else {
        orig_y
    };
    ([new_x, new_y], new_w)
}

impl Editor {
    pub(in super::super) fn text_width_handle(
        &self,
        at: [f32; 2],
        scale: f32,
        fit: f32,
    ) -> Option<(usize, TextSide)> {
        if !self.v11() || self.tool == Tool::Crop || self.typing.is_some() {
            return None;
        }
        let index = self.selected_index()?;
        let Mark::Ink(ink) = self.marks.get(index)? else {
            return None;
        };
        if ink.tool != Tool::Text || ink.points.is_empty() {
            return None;
        }
        hit_width_handle(selection_bounds(ink, scale), at, fit).map(|side| (index, side))
    }

    pub(in super::super) fn draft_text_width_handle(
        &self,
        at: [f32; 2],
        scale: f32,
        fit: f32,
    ) -> Option<TextSide> {
        if !self.v11() {
            return None;
        }
        let &(pos, _) = self.typing.as_ref()?;
        let display = self.draft_display();
        if display.is_empty() && self.writing.max_width.is_none() {
            return None;
        }
        let wrap = self.draft_wrap(pos, scale);
        let m = measure(&display, self.writing.style, scale, wrap.limit);
        let [px, py] = m.pad;
        let rect = [
            pos[0] - px,
            pos[1] - py,
            pos[0] + frame_width(m, wrap) + px,
            pos[1] + m.height + py,
        ];
        hit_width_handle(rect, at, fit)
    }

    pub(in super::super) fn begin_text_width(
        &mut self,
        index: usize,
        side: TextSide,
        at: [f32; 2],
        scale: f32,
    ) {
        if self.gesture.is_some() {
            return;
        }
        let Some(Mark::Ink(ink)) = self.marks.get(index) else {
            return;
        };
        if ink.tool != Tool::Text || ink.points.is_empty() {
            return;
        }
        let x0 = ink.points[0][0];
        let limit = valid_width(ink.max_width);
        let wrap = Wrap {
            limit,
            explicit: limit.is_some(),
        };
        let width = frame_width(measure(&ink.text, ink.style, scale, wrap.limit), wrap);
        let drag = TextWidthDrag {
            target: TextWidthTarget::Mark(index),
            side,
            start: at,
            pointer: at,
            start_span: [x0, x0 + width],
            original_points: ink.points.clone(),
            original_origin: None,
            original_max_width: ink.max_width,
            before: Some(self.snapshot()),
        };
        self.select_mark(Some(index));
        self.select_click = None;
        self.draft = None;
        self.gesture = Some(Gesture::TextWidth(drag));
    }

    pub(in super::super) fn begin_draft_text_width(&mut self, side: TextSide, at: [f32; 2]) {
        if self.gesture.is_some() || !self.v11() {
            return;
        }
        let Some(&(pos, _)) = self.typing.as_ref() else {
            return;
        };
        let scale = self.scale();
        let display = self.draft_display();
        let wrap = self.draft_wrap(pos, scale);
        let width = frame_width(
            measure(&display, self.writing.style, scale, wrap.limit),
            wrap,
        );
        self.select_click = None;
        self.draft = None;
        self.gesture = Some(Gesture::TextWidth(TextWidthDrag {
            target: TextWidthTarget::Draft,
            side,
            start: at,
            pointer: at,
            start_span: [pos[0], pos[0] + width],
            original_points: vec![pos],
            original_origin: self.writing.origin,
            original_max_width: self.writing.max_width,
            before: None,
        }));
    }

    fn has_draft_width_drag(&self) -> bool {
        matches!(
            self.gesture,
            Some(Gesture::TextWidth(TextWidthDrag {
                target: TextWidthTarget::Draft,
                ..
            }))
        )
    }

    pub(super) fn update_draft_text_width(&mut self, dx: f32) {
        if !self.has_draft_width_drag() {
            return;
        }
        if let Some(Gesture::TextWidth(mut drag)) = self.gesture.take() {
            drag.pointer = [drag.start[0] + dx, drag.start[1]];
            self.sync_text_width(&drag, dx);
            self.gesture = Some(Gesture::TextWidth(drag));
        }
    }

    pub(super) fn finish_draft_text_width(&mut self, dx: f32) {
        if !self.has_draft_width_drag() {
            return;
        }
        if let Some(Gesture::TextWidth(drag)) = self.gesture.take() {
            self.sync_text_width(&drag, dx);
        }
    }

    pub(in super::super) fn sync_text_width(&mut self, drag: &TextWidthDrag, dx: f32) {
        let Some(scale) = self.shot.as_ref().map(|shot| shot.scale) else {
            return;
        };
        let viewport = self.viewport();
        match drag.target {
            TextWidthTarget::Mark(index) => {
                if dx == 0.0 {
                    if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
                        ink.points = drag.original_points.clone();
                        ink.max_width = drag.original_max_width;
                    }
                    return;
                }
                let Some(Mark::Ink(ink)) = self.marks.get(index) else {
                    return;
                };
                let (anchor, max_width) =
                    resize_width(drag, &ink.text, ink.style, dx, viewport, scale);
                if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
                    ink.points = drag.original_points.clone();
                    if let Some(first) = ink.points.first_mut() {
                        *first = anchor;
                    }
                    ink.max_width = Some(max_width);
                }
            }
            TextWidthTarget::Draft => {
                if dx == 0.0 {
                    if let Some((pos, _)) = &mut self.typing
                        && let Some(&orig) = drag.original_points.first()
                    {
                        *pos = orig;
                    }
                    self.writing.origin = drag.original_origin;
                    self.writing.max_width = drag.original_max_width;
                    return;
                }
                let sample = self.draft_display();
                let (anchor, max_width) =
                    resize_width(drag, &sample, self.writing.style, dx, viewport, scale);
                if let Some((pos, _)) = &mut self.typing {
                    *pos = anchor;
                }
                self.writing.origin = Some(anchor);
                self.writing.max_width = Some(max_width);
            }
        }
    }

    pub(in super::super) fn finish_text_width(&mut self, drag: TextWidthDrag, at: [f32; 2]) {
        self.sync_text_width(&drag, at[0] - drag.start[0]);
        if let TextWidthTarget::Mark(index) = drag.target
            && let Some(before) = drag.before
            && matches!(
                self.marks.get(index),
                Some(Mark::Ink(ink))
                    if ink.points != drag.original_points
                        || ink.max_width != drag.original_max_width
            )
        {
            self.push_undo(before);
        }
    }

    pub(in super::super) fn cancel_text_width(&mut self, drag: TextWidthDrag) {
        match drag.target {
            TextWidthTarget::Mark(index) => {
                if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
                    ink.points = drag.original_points;
                    ink.max_width = drag.original_max_width;
                }
            }
            TextWidthTarget::Draft => {
                if let Some((pos, _)) = &mut self.typing
                    && let Some(&orig) = drag.original_points.first()
                {
                    *pos = orig;
                }
                self.writing.origin = drag.original_origin;
                self.writing.max_width = drag.original_max_width;
            }
        }
    }
}
