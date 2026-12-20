//! What the shot looks like: the screenshot, image layers, pixel effects,
//! ink marks, the live text draft, redactions and selection handles, shared
//! by the editor's preview and the exported file.
//!
//! The preview runs every frame, so the expensive pixel passes are cached in
//! [`Raster`] by the inputs that can change them. Drawing ink, moving
//! selection or typing never copies or uploads the screenshot again.

use rune::{Color, El, LineCap, Shape as RuneShape, canvas, el};

use super::Editor;
use super::marks::{Ink, Mark, Tool};
use super::style::{Redaction, Shape};
use crate::rune_ui::capture_capsule::ink::layer;
use crate::rune_ui::controls::Paint;

mod raster;

#[cfg(test)]
mod tests;

use raster::Patch;
pub(crate) use raster::Raster;
pub(super) use raster::{
    apply_redactions, apply_underlay, blit_redactions, compose_base, is_gpu_ink, premask_all,
    regions_for,
};

/// Selection outlines and handles sit on the picture, not in the chrome, so
/// they read the same in either appearance and over any screenshot.
const OVERLAY_INK: [u8; 3] = [0x17, 0x17, 0x17];
const HANDLE_SIZE: f32 = 8.0;
const HANDLE_RADIUS: f32 = 2.0;
const SELECT_PAD: f32 = 5.0;
const STROKE_WIDTH: f32 = 1.5;

fn overlay_ink() -> Color {
    Color::srgb_u8(OVERLAY_INK[0], OVERLAY_INK[1], OVERLAY_INK[2])
}

/// One ink mark in view points, relative to the shot's top-left corner.
pub(super) fn ink_el(ink: &Ink, fit: f32, scale: f32) -> El {
    let color = Color::srgb_u8(ink.style.color[0], ink.style.color[1], ink.style.color[2]);
    match ink.tool {
        Tool::Text => super::text::label(ink, fit, scale),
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

fn highlight_el(ink: &Ink, fit: f32, scale: f32) -> El {
    let [left, top, right, bottom] = ink.bounds(scale);
    let width = (right - left) * fit;
    let height = (bottom - top) * fit;
    if width <= 0.0 || height <= 0.0 {
        return el();
    }
    let color = Color::srgb_u8(ink.style.color[0], ink.style.color[1], ink.style.color[2]);
    let opacity = f32::from(ink.style.opacity.min(100)) / 100.0;
    if opacity <= 0.0 {
        return el();
    }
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
    let multiply = !is_normal_highlight(ink.style.color);
    let mut element = canvas(shape)
        .absolute(left * fit, top * fit)
        .size(width, height);
    if opacity < 1.0 {
        element = element.opacity(opacity);
    }
    if multiply {
        element = element.blend_mode(rune::BlendMode::Multiply);
    }
    element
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

fn base_image_el(pixels: &rune::Pixels, size: [u32; 2], fit: f32) -> El {
    el().key("shot-base")
        .absolute(0.0, 0.0)
        .size(size[0] as f32 * fit, size[1] as f32 * fit)
        .pixels_fit(pixels, rune::SurfaceFit::Fit)
}

fn patch_el(patch: &Patch, fit: f32) -> El {
    let [x, y, w, h] = patch.rect;
    el().absolute(x as f32 * fit, y as f32 * fit)
        .size(w as f32 * fit, h as f32 * fit)
        .pixels_fit(patch.image.pixels(), rune::SurfaceFit::Fill)
}

/// Every element of the editor's canvas, relative to the shot's top-left
/// corner and without the crop transform, which the caller positions/clips.
pub(super) fn canvas_marks(s: &Editor, fit: f32, scale: f32, p: Paint) -> Vec<El> {
    let Some(shot) = s.picture() else {
        return Vec::new();
    };
    let regions = regions_for(&s.marks, s.draft.as_ref(), scale);
    let prepared = s.raster.prepare(s, &regions);
    let size = shot.size;
    let underlay_ready = prepared
        .underlay
        .as_ref()
        .is_some_and(|image| image.pixels().size() == (size[0], size[1]));
    let base_ready = prepared
        .base
        .as_ref()
        .is_some_and(|image| image.pixels().size() == (size[0], size[1]));
    let composited = if underlay_ready {
        prepared.underlay.as_ref()
    } else if base_ready {
        prepared.base.as_ref()
    } else {
        None
    };
    let mut elements = Vec::new();
    match composited {
        Some(image) => elements.push(base_image_el(image.pixels(), size, fit)),
        None => {
            elements.push(base_image_el(shot.image.pixels(), size, fit));
            for (i, mark) in s.marks.iter().enumerate() {
                if let Mark::Image(img) = mark {
                    elements.push(super::layers::image_mark_el(img, fit).key(format!("mark-{i}")));
                }
            }
        }
    }

    let editing = s.writing.index;
    for (i, mark) in s.marks.iter().enumerate() {
        let Mark::Ink(ink) = mark else {
            continue;
        };
        if editing == Some(i) && ink.tool == Tool::Text {
            continue;
        }
        if is_gpu_ink(ink) {
            elements.push(ink_el(ink, fit, scale).key(format!("mark-{i}")));
        }
    }
    if let Some(Mark::Ink(ink)) = &s.draft
        && is_gpu_ink(ink)
    {
        elements.push(ink_el(ink, fit, scale).key("draft"));
    }

    if let Some(typing) = s.typing_el(fit, scale) {
        elements.push(typing.key("typing"));
    }

    let mut redaction_index = 0usize;
    for (i, mark) in s.marks.iter().enumerate() {
        let Mark::Ink(ink) = mark else {
            continue;
        };
        if ink.tool != Tool::Redact {
            continue;
        }
        let patch = prepared
            .use_patches
            .then(|| {
                prepared
                    .patches
                    .get(redaction_index)
                    .and_then(|patch| patch.as_ref())
            })
            .flatten();
        let element = if let Some(patch) = patch {
            patch_el(patch, fit).key(format!("mark-{i}"))
        } else {
            // Fail closed: if a source-dependent mask could not be built,
            // an opaque block still hides what the drag covered.
            redaction_black_el(mark, fit)
                .unwrap_or_else(el)
                .key(format!("mark-{i}"))
        };
        elements.push(element);
        redaction_index += 1;
    }
    if let Some(mark @ Mark::Ink(ink)) = &s.draft
        && ink.tool == Tool::Redact
    {
        let patch = prepared
            .use_patches
            .then(|| {
                prepared
                    .patches
                    .get(redaction_index)
                    .and_then(|patch| patch.as_ref())
            })
            .flatten();
        let element = if let Some(patch) = patch {
            patch_el(patch, fit).key("draft")
        } else {
            redaction_black_el(mark, fit)
                .unwrap_or_else(el)
                .key("draft")
        };
        elements.push(element);
    }

    elements.extend(selection_handles(s, fit, scale, p));
    elements
}

// ─── Selection handles ──────────────────────────────────────────────────────

fn selection_handles(s: &Editor, fit: f32, scale: f32, p: Paint) -> Vec<El> {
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
        Mark::Image(img) => vec![super::layers::selection_overlay(p, img.rect, fit)],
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
            let mut ends = Vec::new();
            if let Some(first) = ink.points.first() {
                ends.push(*first);
            }
            if ink.points.len() > 1
                && let Some(last) = ink.points.last()
            {
                ends.push(*last);
            }
            for (i, point) in ends.into_iter().enumerate() {
                let (cx, cy) = (point[0] * fit, point[1] * fit);
                let half = HANDLE_SIZE * 0.5;
                group = group.child(
                    el().key(format!("mark-handle-{i}"))
                        .absolute(cx - half, cy - half)
                        .size(HANDLE_SIZE, HANDLE_SIZE)
                        .radius(HANDLE_SIZE * 0.5)
                        .fill(Color::WHITE)
                        .border(STROKE_WIDTH, selection_ink),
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
            style: ink.style,
            text: String::new(),
            comment: String::new(),
        }
        .segments(scale)
    };
    geometry.into_iter().map(|(a, _, _)| a).collect()
}
