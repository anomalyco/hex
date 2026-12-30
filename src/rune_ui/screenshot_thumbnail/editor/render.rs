//! What the shot looks like: the screenshot, image layers, pixel effects,
//! ink marks, the live text draft, redactions and selection handles, shared
//! by the editor's preview and the exported file.
//!
//! The preview keeps the shot image mounted underneath and draws every layer
//! in the canonical stack order, so adding or moving a mark never replaces
//! the screenshot and pixel effects are cached in [`Raster`] by the exact
//! inputs that can change them.

use rune::{Color, El, LineCap, Shape as RuneShape, canvas, el};

use super::Editor;
use super::marks::{Ink, Mark, Tool};
use super::stack::{self, LayerKind, StackItem};
use super::style::{Redaction, Shape};
use crate::rune_ui::capture_capsule::ink::layer;
use crate::rune_ui::controls::Paint;

mod raster;

#[cfg(test)]
mod tests;

pub(crate) use raster::Raster;
use raster::{Patch, SlotArt, is_gpu_ink};

/// Selection outlines and handles sit on the picture, not in the chrome, so
/// they read the same in either appearance and over any screenshot.
const OVERLAY_INK: [u8; 3] = [0x17, 0x17, 0x17];
pub(super) const HANDLE_SIZE: f32 = 8.0;
pub(super) const HANDLE_RADIUS: f32 = 2.0;
pub(super) const SELECT_PAD: f32 = 5.0;
pub(super) const STROKE_WIDTH: f32 = 1.5;

pub(super) fn overlay_ink() -> Color {
    Color::srgb_u8(OVERLAY_INK[0], OVERLAY_INK[1], OVERLAY_INK[2])
}

/// One ink mark in view points, relative to the shot's top-left corner.
pub(super) fn ink_el(ink: &Ink, fit: f32, scale: f32) -> El {
    let color = Color::srgb_u8(ink.style.color[0], ink.style.color[1], ink.style.color[2]);
    match ink.tool {
        Tool::Text => super::text::label(ink, fit, scale),
        Tool::Step => super::step::marker(ink, fit, scale),
        Tool::Box if ink.style.filled => filled_shape_el(ink, fit, scale),
        Tool::Arrow if !super::arrow::is_default_straight(ink.style) => {
            super::arrow::render(ink, fit, scale, color)
        }
        Tool::Pen | Tool::Line | Tool::Arrow | Tool::Box => {
            let segments = ink.segments(scale);
            if segments.is_empty() {
                return el();
            }
            let at = |p: [f32; 2]| [p[0] * fit, p[1] * fit];
            layer(
                segments
                    .into_iter()
                    .map(|(a, b, width)| (at(a), at(b), width * fit)),
                color,
                1.0,
            )
            .unwrap_or_else(el)
        }
        Tool::Highlight => highlight_el(ink, fit, scale),
        Tool::Redact => match ink.style.redaction {
            Redaction::Black => redaction_black_el(&Mark::Ink(ink.clone()), fit).unwrap_or_else(el),
            _ => el(),
        },
        Tool::Spotlight | Tool::Select | Tool::Crop => el(),
    }
}

fn filled_shape_el(ink: &Ink, fit: f32, scale: f32) -> El {
    shape_canvas(ink, fit, scale).unwrap_or_else(el)
}

fn highlight_el(ink: &Ink, fit: f32, scale: f32) -> El {
    let opacity = f32::from(ink.style.opacity.min(100)) / 100.0;
    if opacity <= 0.0 {
        return el();
    }
    let Some(mut element) = shape_canvas(ink, fit, scale) else {
        return el();
    };
    if opacity < 1.0 {
        element = element.opacity(opacity);
    }
    if !is_normal_highlight(ink.style.color) {
        element = element.blend_mode(rune::BlendMode::Multiply);
    }
    element
}

/// A solid filled shape over `ink`'s bounds, shared by highlights and filled
/// shape marks.
fn shape_canvas(ink: &Ink, fit: f32, scale: f32) -> Option<El> {
    let [left, top, right, bottom] = ink.bounds(scale);
    let width = (right - left) * fit;
    let height = (bottom - top) * fit;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let color = Color::srgb_u8(ink.style.color[0], ink.style.color[1], ink.style.color[2]);
    let shape = match ink.style.shape {
        Shape::Rectangle => RuneShape::new().rounded_rect([0.0, 0.0, width, height], 0.0, color),
        Shape::Rounded | Shape::Ellipse => {
            let local: Vec<[f32; 2]> = shape_outline(ink, scale)
                .into_iter()
                .map(|[x, y]| [(x - left) * fit, (y - top) * fit])
                .collect();
            RuneShape::new().fill(local, color)
        }
    };
    Some(
        canvas(shape)
            .absolute(left * fit, top * fit)
            .size(width, height),
    )
}

fn is_normal_highlight(color: [u8; 3]) -> bool {
    color == [0xff, 0xff, 0xff] || color == [0x17, 0x17, 0x17]
}

fn redaction_black_el(mark: &Mark, fit: f32) -> Option<El> {
    let [left, top, right, bottom] = mark.redaction()?;
    Some(
        el().absolute(left * fit, top * fit)
            .size((right - left) * fit, (bottom - top) * fit)
            .fill(Color::BLACK),
    )
}

fn base_image_el(shot: &super::Shot, fit: f32) -> El {
    let size = shot.size;
    el().key("shot-base")
        .absolute(0.0, 0.0)
        .size(size[0] as f32 * fit, size[1] as f32 * fit)
        .pixels_fit(shot.image.pixels(), rune::SurfaceFit::Fit)
}

fn plate_el(image: &rune::Image, size: [u32; 2], fit: f32) -> El {
    el().absolute(0.0, 0.0)
        .size(size[0] as f32 * fit, size[1] as f32 * fit)
        .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
}

fn patch_el(patch: &Patch, fit: f32) -> El {
    let [x, y, w, h] = patch.rect;
    el().absolute(x as f32 * fit, y as f32 * fit)
        .size(w as f32 * fit, h as f32 * fit)
        .pixels_fit(patch.image.pixels(), rune::SurfaceFit::Fill)
}

fn spotlight_dim_els(
    ink: &Ink,
    size: [u32; 2],
    fit: f32,
    scale: f32,
    dim: u8,
    key: &str,
) -> Vec<El> {
    let alpha = (f32::from(dim.min(100)) / 100.0).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return Vec::new();
    }
    let [sw, sh] = [size[0] as f32, size[1] as f32];
    let [left, top, right, bottom] = ink.bounds(scale);
    let left = left.clamp(0.0, sw);
    let top = top.clamp(0.0, sh);
    let right = right.clamp(0.0, sw);
    let bottom = bottom.clamp(0.0, sh);
    let parts: Vec<(&str, f32, f32, f32, f32)> = if right <= left || bottom <= top {
        vec![("full", 0.0, 0.0, sw, sh)]
    } else {
        vec![
            ("top", 0.0, 0.0, sw, top),
            ("bottom", 0.0, bottom, sw, sh - bottom),
            ("left", 0.0, top, left, bottom - top),
            ("right", right, top, sw - right, bottom - top),
        ]
    };
    let color = Color::BLACK.alpha(alpha);
    let mut elements = Vec::new();
    for (name, x, y, w, h) in parts {
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        elements.push(
            el().key(format!("{key}-dim-{name}"))
                .absolute(x * fit, y * fit)
                .size(w * fit, h * fit)
                .fill(color),
        );
    }
    elements
}

/// Every element of the editor's canvas, relative to the shot's top-left
/// corner and without the crop transform, which the caller positions/clips.
pub(super) fn canvas_marks(s: &Editor, fit: f32, gpu_live: bool) -> Vec<El> {
    let Some(shot) = s.picture() else {
        return Vec::new();
    };
    let scale = shot.scale;
    let size = shot.size;
    let dim = s.model.dim;
    let prepared = s.raster.prepare(s, gpu_live);
    let mut elements = vec![base_image_el(shot, fit)];
    for (slot, item) in stack::build(s).into_iter().enumerate() {
        match item {
            StackItem::Typing { .. } => {
                if let Some(typing) = s.typing_el(fit, scale) {
                    elements.push(typing.key("typing"));
                }
            }
            StackItem::Mark { index } => {
                let Some(mark) = s.marks.get(index) else {
                    continue;
                };
                let key = format!("mark-{index}");
                emit_mark(
                    mark,
                    fit,
                    scale,
                    size,
                    dim,
                    slot,
                    &key,
                    &prepared,
                    &mut elements,
                );
            }
            StackItem::Draft => {
                let Some(mark) = s.draft.as_ref() else {
                    continue;
                };
                emit_mark(
                    mark,
                    fit,
                    scale,
                    size,
                    dim,
                    slot,
                    "draft",
                    &prepared,
                    &mut elements,
                );
            }
        }
    }
    elements.extend(selection_handles(s, fit, scale));
    elements
}

#[allow(clippy::too_many_arguments)]
fn emit_mark(
    mark: &Mark,
    fit: f32,
    scale: f32,
    size: [u32; 2],
    dim: u8,
    slot: usize,
    key: &str,
    prepared: &raster::Prepared,
    elements: &mut Vec<El>,
) {
    match stack::layer_kind(mark) {
        LayerKind::Vector => {
            if let Mark::Ink(ink) = mark
                && is_gpu_ink(ink)
            {
                elements.push(ink_el(ink, fit, scale).key(key.to_owned()));
            }
        }
        LayerKind::Highlight => {
            if let Mark::Ink(ink) = mark {
                elements.push(highlight_el(ink, fit, scale).key(key.to_owned()));
            }
        }
        LayerKind::Image => {
            if let Mark::Image(img) = mark {
                elements.push(super::layers::image_mark_el(img, fit).key(key.to_owned()));
            }
        }
        LayerKind::Spotlight => {
            let Mark::Ink(ink) = mark else {
                return;
            };
            if ink.style.shape == Shape::Rectangle {
                elements.extend(spotlight_dim_els(ink, size, fit, scale, dim, key));
            } else if let Some(SlotArt::Plate(image)) = prepared.slots.get(slot) {
                elements.push(plate_el(image, size, fit).key(key.to_owned()));
            }
        }
        LayerKind::Redact => {
            let Mark::Ink(ink) = mark else {
                return;
            };
            match ink.style.redaction {
                Redaction::Black => {
                    elements.push(
                        redaction_black_el(mark, fit)
                            .unwrap_or_else(el)
                            .key(key.to_owned()),
                    );
                }
                _ => match prepared.slots.get(slot) {
                    Some(SlotArt::Patch(patch)) => {
                        elements.push(patch_el(patch, fit).key(key.to_owned()));
                    }
                    _ => {
                        // Fail closed while a standalone patch uploads or when it
                        // could not be built: an opaque block still hides the drag.
                        elements.push(
                            redaction_black_el(mark, fit)
                                .unwrap_or_else(el)
                                .key(key.to_owned()),
                        );
                    }
                },
            }
        }
    }
}

// ─── Selection handles ──────────────────────────────────────────────────────

fn selection_handles(s: &Editor, fit: f32, scale: f32) -> Vec<El> {
    if s.typing.is_some() {
        return Vec::new();
    }
    let Some(index) = s.selected_index() else {
        return Vec::new();
    };
    let Some(mark) = s.marks.get(index) else {
        return Vec::new();
    };
    match mark {
        Mark::Image(img) => {
            let p = Paint::new(false, 1.0);
            vec![super::layers::selection_overlay(p, img.rect, fit)]
        }
        Mark::Ink(ink) if s.v11() => ink_selection(ink, fit, scale, s.tool == Tool::Select),
        Mark::Ink(_) => Vec::new(),
    }
}

fn ink_selection(ink: &Ink, fit: f32, scale: f32, selecting: bool) -> Vec<El> {
    let [left, top, right, bottom] = ink.bounds(scale);
    let (x0, y0, x1, y1) = (left * fit, top * fit, right * fit, bottom * fit);
    let selection_ink = overlay_ink();
    match ink.tool {
        Tool::Box | Tool::Redact | Tool::Spotlight => {
            let mut group = el().key("mark-selection").absolute(0.0, 0.0);
            if ink.tool == Tool::Redact {
                group = group.child(
                    el().key("mark-outline")
                        .absolute(x0, y0)
                        .size(x1 - x0, y1 - y0)
                        .border(STROKE_WIDTH, selection_ink),
                );
            } else if ink.tool == Tool::Spotlight {
                let points: Vec<[f32; 2]> = shape_outline(ink, scale)
                    .into_iter()
                    .map(|[x, y]| [x * fit, y * fit])
                    .collect();
                group = group.child(
                    stroke_el(&points, true, STROKE_WIDTH, selection_ink).key("mark-outline"),
                );
            }
            let half = HANDLE_SIZE * 0.5;
            for (i, [cx, cy]) in [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                .into_iter()
                .enumerate()
            {
                group = group.child(
                    el().key(format!("mark-handle-{i}"))
                        .absolute(cx - half, cy - half)
                        .size(HANDLE_SIZE, HANDLE_SIZE)
                        .radius(HANDLE_RADIUS)
                        .fill(Color::WHITE)
                        .border(STROKE_WIDTH, selection_ink),
                );
            }
            vec![group]
        }
        Tool::Line | Tool::Arrow if selecting => {
            let mut group = el().key("mark-selection").absolute(0.0, 0.0);
            let half = HANDLE_SIZE * 0.5;
            for (i, (kind, point)) in super::arrow::handles(ink).into_iter().enumerate() {
                let (cx, cy) = (point[0] * fit, point[1] * fit);
                let (fill, border) = if kind == super::arrow::LineHandle::Bend {
                    (selection_ink, Color::WHITE)
                } else {
                    (Color::WHITE, selection_ink)
                };
                group = group.child(
                    el().key(format!("mark-handle-{i}"))
                        .absolute(cx - half, cy - half)
                        .size(HANDLE_SIZE, HANDLE_SIZE)
                        .radius(half)
                        .fill(fill)
                        .border(STROKE_WIDTH, border),
                );
            }
            vec![group]
        }
        Tool::Text => {
            let [left, top, right, bottom] = super::text::selection_bounds(ink, scale);
            let (x0, y0, x1, y1) = (left * fit, top * fit, right * fit, bottom * fit);
            let mut group = el().key("mark-selection").absolute(0.0, 0.0).child(
                el().key("mark-outline")
                    .absolute(x0 - SELECT_PAD, y0 - SELECT_PAD)
                    .size((x1 - x0) + 2.0 * SELECT_PAD, (y1 - y0) + 2.0 * SELECT_PAD)
                    .border(STROKE_WIDTH, selection_ink),
            );
            let half = HANDLE_SIZE * 0.5;
            let my = (y0 + y1) * 0.5;
            for (i, cx) in [x0 - SELECT_PAD, x1 + SELECT_PAD].into_iter().enumerate() {
                group = group.child(
                    el().key(format!("mark-handle-{i}"))
                        .absolute(cx - half, my - half)
                        .size(HANDLE_SIZE, HANDLE_SIZE)
                        .radius(HANDLE_RADIUS)
                        .fill(Color::WHITE)
                        .border(STROKE_WIDTH, selection_ink)
                        .cursor(rune::Cursor::ResizeEw),
                );
            }
            vec![group]
        }
        _ if selecting => vec![
            el().key("mark-selection").absolute(0.0, 0.0).child(
                el().key("mark-outline")
                    .absolute(x0 - SELECT_PAD, y0 - SELECT_PAD)
                    .size((x1 - x0) + 2.0 * SELECT_PAD, (y1 - y0) + 2.0 * SELECT_PAD)
                    .border(STROKE_WIDTH, selection_ink),
            ),
        ],
        _ => Vec::new(),
    }
}

fn stroke_el(points: &[[f32; 2]], closed: bool, width: f32, color: Color) -> El {
    if points.len() < 2 {
        return el();
    }
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for p in points {
        min = [min[0].min(p[0]), min[1].min(p[1])];
        max = [max[0].max(p[0]), max[1].max(p[1])];
    }
    let reach = width * 0.5 + 1.0;
    let origin = [min[0] - reach, min[1] - reach];
    let local: Vec<[f32; 2]> = points
        .iter()
        .map(|[x, y]| [x - origin[0], y - origin[1]])
        .collect();
    let shape = RuneShape::new().stroke_with(local, closed, width, LineCap::Round, color);
    canvas(shape).absolute(origin[0], origin[1]).size(
        (max[0] - min[0]) + 2.0 * reach,
        (max[1] - min[1]) + 2.0 * reach,
    )
}

/// The opening outline of a shape mark in shot pixels, using the same
/// geometry as a Shape mark's strokes.
fn shape_outline(ink: &Ink, scale: f32) -> Vec<[f32; 2]> {
    let geometry = if ink.tool == Tool::Box {
        ink.segments(scale)
    } else {
        Ink {
            tool: Tool::Box,
            points: ink.points.clone(),
            bend: None,
            style: ink.style,
            text: String::new(),
            comment: String::new(),
            max_width: None,
        }
        .segments(scale)
    };
    geometry.into_iter().map(|(a, _, _)| a).collect()
}
