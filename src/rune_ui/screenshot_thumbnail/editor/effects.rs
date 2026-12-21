//! Pixel compositing for the screenshot editor: spotlight dimming, highlights,
//! and redaction masks in absolute shot pixels over a cropped straight-alpha
//! RGBA8 buffer (`rect` is `[x, y, width, height]`), with bounded scratch buffers.

mod blur;

use std::cmp::Ordering;

use blur::{BLUR_PASSES, box_radius, horizontal_mask, horizontal_rgb, vertical_mask, vertical_rgb};

use super::style::{Redaction, Shape, Style};

/// A mark's bounds, style, and shot pixels per point.
#[derive(Clone, Copy, Debug)]
pub(super) struct Region {
    pub(super) bounds: [f32; 4],
    pub(super) style: Style,
    pub(super) scale: f32,
}

const WHITE_HIGHLIGHT: [u8; 3] = [0xff, 0xff, 0xff];
const BLACK_HIGHLIGHT: [u8; 3] = [0x17, 0x17, 0x17];
const SECURE_BACKDROP: [u8; 3] = [0xc7, 0xcb, 0xd1];
const SECURE_INK: [u8; 3] = [0x67, 0x72, 0x7f];
const ROUNDED_RADIUS: f32 = 22.0;

fn valid_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Draw the base underlay: dim outside the union of the spotlight openings,
/// then tint highlights using the original base brightness.
pub(super) fn underlay(
    rgba: &mut [u8],
    rect: [u32; 4],
    lights: &[Region],
    highlights: &[Region],
    dim: u8,
) {
    let Some((width, height)) = buffer_size(rgba.len(), rect) else {
        return;
    };
    let dim = dim.min(100);
    let active = !lights.is_empty() && dim > 0;
    let fills: Vec<Fill> = highlights.iter().filter_map(Fill::new).collect();
    if active {
        let openings: Vec<Opening> = lights.iter().map(Opening::new).collect();
        let dim_alpha = f32::from(dim) / 100.0;
        for row in 0..height {
            let py = rect[1] as f32 + row as f32 + 0.5;
            let row_start = row * width * 4;
            for col in 0..width {
                let px = rect[0] as f32 + col as f32 + 0.5;
                let offset = row_start + col * 4;
                let base = read_pixel(rgba, offset);
                let mut dst = base;
                if !openings.iter().any(|opening| opening.contains(px, py)) {
                    dst = source_over(dst, [0.0; 3], dim_alpha);
                }
                for fill in &fills {
                    if fill.contains(px, py) {
                        dst = apply_fill(dst, base, fill, true);
                    }
                }
                write_pixel(rgba, offset, dst);
            }
        }
    } else if !fills.is_empty() {
        let rect_left = i64::from(rect[0]);
        let rect_top = i64::from(rect[1]);
        let rect_right = rect_left + i64::from(rect[2]);
        let rect_bottom = rect_top + i64::from(rect[3]);
        for fill in &fills {
            let x0 = (fill.left.floor() as i64).clamp(rect_left, rect_right);
            let x1 = (fill.right.ceil() as i64).clamp(rect_left, rect_right);
            let y0 = (fill.top.floor() as i64).clamp(rect_top, rect_bottom);
            let y1 = (fill.bottom.ceil() as i64).clamp(rect_top, rect_bottom);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            for py in y0..y1 {
                let pyf = py as f32 + 0.5;
                let row_start = (py - rect_top) as usize * width * 4;
                for px in x0..x1 {
                    let pxf = px as f32 + 0.5;
                    if !fill.contains(pxf, pyf) {
                        continue;
                    }
                    let offset = row_start + (px - rect_left) as usize * 4;
                    let dst = read_pixel(rgba, offset);
                    write_pixel(rgba, offset, apply_fill(dst, dst, fill, false));
                }
            }
        }
    }
}

/// Apply one highlight fill in place, using the underlay's highlight formula.
pub(super) fn apply_highlight(pixels: &mut [u8], size: [u32; 2], region: &Region) {
    underlay(pixels, [0, 0, size[0], size[1]], &[], &[*region], 0);
}

fn visit_spotlight(size: [u32; 2], region: &Region, dim: u8, visit: &mut impl FnMut(usize, u8)) {
    let (width, height) = (size[0] as usize, size[1] as usize);
    let opening = Opening::new(region);
    for row in 0..height {
        let py = row as f32 + 0.5;
        for col in 0..width {
            let alpha = opening_alpha(&opening, col as f32 + 0.5, py, dim);
            visit((row * width + col) * 4, alpha);
        }
    }
}

/// Dim the whole buffer outside one spotlight opening in place.
pub(super) fn apply_spotlight(pixels: &mut [u8], size: [u32; 2], region: &Region, dim: u8) {
    if buffer_size(pixels.len(), [0, 0, size[0], size[1]]).is_none() {
        return;
    }
    visit_spotlight(size, region, dim, &mut |offset, alpha| {
        if alpha > 0 {
            let dst = read_pixel(pixels, offset);
            let over = source_over(dst, [0.0; 3], f32::from(alpha) / 255.0);
            write_pixel(pixels, offset, over);
        }
    });
}

/// Straight-alpha black plate for one spotlight opening.
pub(super) fn spotlight_plate(size: [u32; 2], region: &Region, dim: u8) -> Vec<u8> {
    let mut plate = vec![0u8; (size[0] as usize) * (size[1] as usize) * 4];
    visit_spotlight(size, region, dim, &mut |offset, alpha| {
        plate[offset + 3] = alpha
    });
    plate
}

fn opening_alpha(opening: &Opening, x: f32, y: f32, dim: u8) -> u8 {
    let distance = opening.signed_distance(x, y);
    let cover = distance.map_or(0.0, |d| (0.5 - d).clamp(0.0, 1.0));
    to_u8((1.0 - cover) * f32::from(dim.min(100)) / 100.0)
}

/// Replace every pixel touched by a redaction. Black and Secure are fully
/// opaque and independent of the underlying pixels; all bounds round outward
/// to whole shot pixels and overlap in a deterministic, order-safe way.
pub(super) fn redact(rgba: &mut [u8], rect: [u32; 4], regions: &[Region]) {
    let Some((width, _)) = buffer_size(rgba.len(), rect) else {
        return;
    };
    if regions.is_empty() {
        return;
    }

    let mut order: Vec<usize> = (0..regions.len()).collect();
    order.sort_by(|&a, &b| region_order(&regions[a], &regions[b]));
    let mut prepared = Vec::with_capacity(order.len());
    for index in order {
        let region = &regions[index];
        let Some(full) = rounded_bounds(region.bounds) else {
            continue;
        };
        let Some(target) = clip_to_target(full, rect) else {
            continue;
        };
        prepared.push(PreparedRegion {
            full,
            target,
            style: region.style,
            scale: valid_scale(region.scale),
        });
    }

    let soft_count = prepared
        .iter()
        .filter(|region| is_soft(region.style.redaction))
        .count();
    if soft_count > 0 {
        // Mask hard regions first so soft sampling never sees protected pixels.
        paint_hard(rgba, rect, width, &prepared);
        let snapshot = if soft_count > 1 {
            Some(rgba.to_vec())
        } else {
            None
        };
        for region in &prepared {
            if !is_soft(region.style.redaction) {
                continue;
            }
            let source: &[u8] = snapshot.as_deref().unwrap_or(rgba);
            let rgb = render_soft(source, rect, width, region);
            write_rgb(rgba, width, region.target, &rgb);
        }
    }

    // Hard redactions always paint last so soft masks cannot uncover them.
    paint_hard(rgba, rect, width, &prepared);
}

/// Apply one redaction in place, keeping Black and Secure source-independent.
pub(super) fn redact_region(pixels: &mut [u8], size: [u32; 2], region: &Region) {
    redact(pixels, [0, 0, size[0], size[1]], &[*region]);
}

fn paint_hard(rgba: &mut [u8], rect: [u32; 4], width: usize, prepared: &[PreparedRegion]) {
    for region in prepared {
        match region.style.redaction {
            Redaction::Black => fill_black(rgba, width, region.target),
            Redaction::Secure => {
                let rgb = render_secure(rect, region);
                write_rgb(rgba, width, region.target, &rgb);
            }
            Redaction::Pixelate | Redaction::Smooth => {}
        }
    }
}

fn buffer_size(len: usize, rect: [u32; 4]) -> Option<(usize, usize)> {
    let width = rect[2] as usize;
    let height = rect[3] as usize;
    let required = width.checked_mul(height)?.checked_mul(4)?;
    (width > 0 && height > 0 && len >= required).then_some((width, height))
}

fn sorted_bounds(bounds: [f32; 4]) -> [f32; 4] {
    [
        bounds[0].min(bounds[2]),
        bounds[1].min(bounds[3]),
        bounds[0].max(bounds[2]),
        bounds[1].max(bounds[3]),
    ]
}

#[derive(Clone, Copy)]
struct Opening {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    shape: Shape,
    radius: f32,
}

impl Opening {
    fn new(region: &Region) -> Self {
        let [left, top, right, bottom] = sorted_bounds(region.bounds);
        let width = right - left;
        let height = bottom - top;
        let radius = if region.style.shape == Shape::Rounded {
            let cap = ROUNDED_RADIUS * valid_scale(region.scale);
            cap.min(width / 4.0).min(height / 4.0).max(0.0)
        } else {
            0.0
        };
        Self {
            left,
            top,
            right,
            bottom,
            shape: region.style.shape,
            radius,
        }
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        self.signed_distance(x, y).is_some_and(|d| d <= 0.0)
    }

    fn rounded_distance(&self, x: f32, y: f32) -> f32 {
        let dx = (self.left + self.radius - x)
            .max(x - (self.right - self.radius))
            .max(0.0);
        let dy = (self.top + self.radius - y)
            .max(y - (self.bottom - self.radius))
            .max(0.0);
        dx.hypot(dy) - self.radius
    }

    fn signed_distance(&self, x: f32, y: f32) -> Option<f32> {
        if x < self.left || x >= self.right || y < self.top || y >= self.bottom {
            return None;
        }
        match self.shape {
            Shape::Rectangle => Some(-1.0),
            Shape::Rounded if self.radius <= 0.0 => Some(-1.0),
            Shape::Rounded => Some(self.rounded_distance(x, y)),
            Shape::Ellipse => {
                let rx = (self.right - self.left) / 2.0;
                let ry = (self.bottom - self.top) / 2.0;
                if rx <= 0.0 || ry <= 0.0 {
                    return None;
                }
                let nx = (x - (self.left + rx)) / rx;
                let ny = (y - (self.top + ry)) / ry;
                let norm = (nx / rx).hypot(ny / ry).max(f32::EPSILON);
                Some((nx * nx + ny * ny - 1.0) / (2.0 * norm))
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Fill {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    color: [f32; 3],
    alpha: f32,
    normal: bool,
}

impl Fill {
    fn new(region: &Region) -> Option<Self> {
        let alpha = f32::from(region.style.opacity.min(100)) / 100.0;
        let [left, top, right, bottom] = sorted_bounds(region.bounds);
        if alpha <= 0.0 || right <= left || bottom <= top {
            return None;
        }
        let color = [
            f32::from(region.style.color[0]) / 255.0,
            f32::from(region.style.color[1]) / 255.0,
            f32::from(region.style.color[2]) / 255.0,
        ];
        Some(Self {
            left,
            top,
            right,
            bottom,
            color,
            alpha,
            normal: is_normal_highlight(region.style.color),
        })
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

fn apply_fill(dst: [f32; 4], base: [f32; 4], fill: &Fill, active: bool) -> [f32; 4] {
    if fill.normal {
        source_over(dst, fill.color, fill.alpha)
    } else if active {
        let tint = multiply_pixel(base, fill.color, 1.0);
        source_over(dst, [tint[0], tint[1], tint[2]], fill.alpha)
    } else {
        multiply_pixel(dst, fill.color, fill.alpha)
    }
}

fn is_normal_highlight(color: [u8; 3]) -> bool {
    color == WHITE_HIGHLIGHT || color == BLACK_HIGHLIGHT
}

fn source_over(dst: [f32; 4], src: [f32; 3], src_alpha: f32) -> [f32; 4] {
    let dst_alpha = dst[3];
    let out_alpha = src_alpha + dst_alpha * (1.0 - src_alpha);
    if out_alpha <= 0.0 {
        return [0.0; 4];
    }
    let inv = 1.0 / out_alpha;
    let kept = dst_alpha * (1.0 - src_alpha);
    [
        (src[0] * src_alpha + dst[0] * kept) * inv,
        (src[1] * src_alpha + dst[1] * kept) * inv,
        (src[2] * src_alpha + dst[2] * kept) * inv,
        out_alpha,
    ]
}

fn multiply_pixel(dst: [f32; 4], src: [f32; 3], src_alpha: f32) -> [f32; 4] {
    let dst_alpha = dst[3];
    let out_alpha = src_alpha + dst_alpha * (1.0 - src_alpha);
    if out_alpha <= 0.0 {
        return [0.0; 4];
    }
    let inv = 1.0 / out_alpha;
    let channel = |backdrop: f32, source: f32| {
        let premultiplied = src_alpha * dst_alpha * (backdrop * source)
            + src_alpha * (1.0 - dst_alpha) * source
            + dst_alpha * (1.0 - src_alpha) * backdrop;
        premultiplied * inv
    };
    [
        channel(dst[0], src[0]),
        channel(dst[1], src[1]),
        channel(dst[2], src[2]),
        out_alpha,
    ]
}

fn read_pixel(rgba: &[u8], offset: usize) -> [f32; 4] {
    std::array::from_fn(|i| f32::from(rgba[offset + i]) / 255.0)
}

fn write_pixel(rgba: &mut [u8], offset: usize, pixel: [f32; 4]) {
    rgba[offset..offset + 4].copy_from_slice(&pixel.map(to_u8));
}

fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[derive(Clone, Copy, Debug)]
struct PixelBox {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl PixelBox {
    fn width(self) -> i64 {
        self.right.saturating_sub(self.left)
    }

    fn height(self) -> i64 {
        self.bottom.saturating_sub(self.top)
    }
}

#[derive(Clone, Copy, Debug)]
struct Target {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

#[derive(Clone, Copy)]
struct PreparedRegion {
    full: PixelBox,
    target: Target,
    style: Style,
    scale: f32,
}

fn rounded_bounds(bounds: [f32; 4]) -> Option<PixelBox> {
    if !bounds.iter().all(|value| value.is_finite()) {
        return None;
    }
    let [left, top, right, bottom] = sorted_bounds(bounds);
    let rounded = PixelBox {
        left: left.floor() as i64,
        top: top.floor() as i64,
        right: right.ceil() as i64,
        bottom: bottom.ceil() as i64,
    };
    (rounded.right > rounded.left && rounded.bottom > rounded.top).then_some(rounded)
}

fn clip_to_target(full: PixelBox, rect: [u32; 4]) -> Option<Target> {
    let rx = i64::from(rect[0]);
    let ry = i64::from(rect[1]);
    let right = rx + i64::from(rect[2]);
    let bottom = ry + i64::from(rect[3]);
    let x0 = full.left.clamp(rx, right);
    let y0 = full.top.clamp(ry, bottom);
    let x1 = full.right.clamp(rx, right);
    let y1 = full.bottom.clamp(ry, bottom);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    Some(Target {
        x: (x0 - rx) as usize,
        y: (y0 - ry) as usize,
        width: (x1 - x0) as usize,
        height: (y1 - y0) as usize,
    })
}

fn is_soft(redaction: Redaction) -> bool {
    matches!(redaction, Redaction::Pixelate | Redaction::Smooth)
}

fn region_order(a: &Region, b: &Region) -> Ordering {
    let rank = |redaction: Redaction| match redaction {
        Redaction::Pixelate => 0u8,
        Redaction::Smooth => 1,
        Redaction::Secure => 2,
        Redaction::Black => 3,
    };
    let a_bounds = sorted_bounds(a.bounds);
    let b_bounds = sorted_bounds(b.bounds);
    rank(a.style.redaction)
        .cmp(&rank(b.style.redaction))
        .then_with(|| a_bounds[0].total_cmp(&b_bounds[0]))
        .then_with(|| a_bounds[1].total_cmp(&b_bounds[1]))
        .then_with(|| a_bounds[2].total_cmp(&b_bounds[2]))
        .then_with(|| a_bounds[3].total_cmp(&b_bounds[3]))
        .then_with(|| a.style.strength.cmp(&b.style.strength))
        .then_with(|| a.style.opacity.cmp(&b.style.opacity))
        .then_with(|| a.style.color.cmp(&b.style.color))
}

fn fill_black(rgba: &mut [u8], width: usize, target: Target) {
    for row in 0..target.height {
        let start = ((target.y + row) * width + target.x) * 4;
        let end = start + target.width * 4;
        rgba[start..end].as_chunks_mut::<4>().0.fill([0, 0, 0, 255]);
    }
}

fn write_rgb(rgba: &mut [u8], width: usize, target: Target, rgb: &[[u8; 3]]) {
    for row in 0..target.height {
        let start = ((target.y + row) * width + target.x) * 4;
        let row_rgb = &rgb[row * target.width..(row + 1) * target.width];
        for (pixel, color) in rgba[start..start + target.width * 4]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(row_rgb)
        {
            *pixel = [color[0], color[1], color[2], 255];
        }
    }
}

fn render_soft(
    source: &[u8],
    rect: [u32; 4],
    width: usize,
    region: &PreparedRegion,
) -> Vec<[u8; 3]> {
    match region.style.redaction {
        Redaction::Pixelate => render_pixelate(source, rect, width, region),
        _ => render_smooth(source, rect, width, region),
    }
}

fn over_white(rgb: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == 255 {
        return rgb;
    }
    let alpha = u32::from(alpha);
    let backdrop = 255 * (255 - alpha);
    [
        ((u32::from(rgb[0]) * alpha + backdrop + 127) / 255) as u8,
        ((u32::from(rgb[1]) * alpha + backdrop + 127) / 255) as u8,
        ((u32::from(rgb[2]) * alpha + backdrop + 127) / 255) as u8,
    ]
}

fn render_pixelate(
    source: &[u8],
    rect: [u32; 4],
    width: usize,
    region: &PreparedRegion,
) -> Vec<[u8; 3]> {
    let PreparedRegion {
        full,
        target,
        style,
        scale,
    } = *region;
    let strength = f32::from(style.strength.min(100));
    let block = f64::from(2.0 + strength * 0.24) * f64::from(scale);
    let full_width = full.width() as f64;
    let full_height = full.height() as f64;
    let cols = (full_width / block).ceil().max(1.0);
    let rows = (full_height / block).ceil().max(1.0);
    let origin_x = (i64::from(rect[0]) + target.x as i64) as f64;
    let origin_y = (i64::from(rect[1]) + target.y as i64) as f64;

    let first_col = cell_index(origin_x + 0.5, full.left, full_width, cols);
    let last_col = cell_index(
        origin_x + target.width as f64 - 0.5,
        full.left,
        full_width,
        cols,
    );
    let first_row = cell_index(origin_y + 0.5, full.top, full_height, rows);
    let last_row = cell_index(
        origin_y + target.height as f64 - 0.5,
        full.top,
        full_height,
        rows,
    );
    let col_count = last_col - first_col + 1;
    let row_count = last_row - first_row + 1;
    let col_slot: Vec<usize> = (0..target.width)
        .map(|lx| cell_index(origin_x + lx as f64 + 0.5, full.left, full_width, cols) - first_col)
        .collect();
    let row_slot: Vec<usize> = (0..target.height)
        .map(|ly| cell_index(origin_y + ly as f64 + 0.5, full.top, full_height, rows) - first_row)
        .collect();
    let cell_len = col_count * row_count;
    let mut sums = vec![[0u64; 3]; cell_len];
    let mut counts = vec![0u32; cell_len];

    for (ly, &cell_row) in row_slot.iter().enumerate() {
        let source_row = ((target.y + ly) * width + target.x) * 4;
        let cell_row = cell_row * col_count;
        for (lx, &cell_col) in col_slot.iter().enumerate() {
            let offset = source_row + lx * 4;
            let rgb = over_white(
                [source[offset], source[offset + 1], source[offset + 2]],
                source[offset + 3],
            );
            let slot = cell_row + cell_col;
            let sum = &mut sums[slot];
            sum[0] += u64::from(rgb[0]);
            sum[1] += u64::from(rgb[1]);
            sum[2] += u64::from(rgb[2]);
            counts[slot] += 1;
        }
    }

    let mut cells = vec![[255u8; 3]; cell_len];
    for (slot, (sum, count)) in sums.iter().zip(&counts).enumerate() {
        if *count == 0 {
            continue;
        }
        let count = u64::from(*count);
        let half = count / 2;
        cells[slot] = [
            ((sum[0] + half) / count) as u8,
            ((sum[1] + half) / count) as u8,
            ((sum[2] + half) / count) as u8,
        ];
    }

    let mut rgb = vec![[0u8; 3]; target.width * target.height];
    for (ly, &cell_row) in row_slot.iter().enumerate() {
        let out_row = ly * target.width;
        let cell_row = cell_row * col_count;
        for (lx, &cell_col) in col_slot.iter().enumerate() {
            rgb[out_row + lx] = cells[cell_row + cell_col];
        }
    }
    rgb
}

fn cell_index(center: f64, origin: i64, extent: f64, cells: f64) -> usize {
    let scaled = (center - origin as f64) / extent * cells;
    scaled.floor().clamp(0.0, cells - 1.0) as usize
}

fn render_smooth(
    source: &[u8],
    rect: [u32; 4],
    width: usize,
    region: &PreparedRegion,
) -> Vec<[u8; 3]> {
    let PreparedRegion {
        full,
        target,
        style,
        scale,
    } = *region;
    let strength = f32::from(style.strength.min(100));
    let radius = box_radius((1.0 + strength * 0.24) * scale);
    let area = target.width * target.height;
    let mut buf = vec![[0u8; 3]; area];
    for (ly, out_row) in buf.chunks_exact_mut(target.width).enumerate() {
        let source_row = ((target.y + ly) * width + target.x) * 4;
        for (lx, pixel) in out_row.iter_mut().enumerate() {
            let offset = source_row + lx * 4;
            *pixel = over_white(
                [source[offset], source[offset + 1], source[offset + 2]],
                source[offset + 3],
            );
        }
    }

    let rect_left = i64::from(rect[0]);
    let rect_top = i64::from(rect[1]);
    let rect_right = rect_left + i64::from(rect[2]);
    let rect_bottom = rect_top + i64::from(rect[3]);
    let clamp_left = full.left < rect_left;
    let clamp_right = full.right > rect_right;
    let clamp_top = full.top < rect_top;
    let clamp_bottom = full.bottom > rect_bottom;

    let mut tmp = vec![[0u8; 3]; area];
    for _ in 0..BLUR_PASSES {
        horizontal_rgb(
            &buf,
            &mut tmp,
            target.width,
            radius,
            clamp_left,
            clamp_right,
        );
        vertical_rgb(
            &tmp,
            &mut buf,
            target.width,
            target.height,
            radius,
            clamp_top,
            clamp_bottom,
        );
    }
    buf
}

fn render_secure(rect: [u32; 4], region: &PreparedRegion) -> Vec<[u8; 3]> {
    let PreparedRegion {
        full,
        target,
        style,
        scale,
    } = *region;
    let strength = f32::from(style.strength.min(100));
    let radius = box_radius((3.0 + strength * 0.23) * scale);
    let pad = (radius * BLUR_PASSES) as i64;
    let rect_left = i64::from(rect[0]);
    let rect_top = i64::from(rect[1]);
    let clipped_left = rect_left + target.x as i64;
    let clipped_top = rect_top + target.y as i64;
    let clipped_right = clipped_left + target.width as i64;
    let clipped_bottom = clipped_top + target.height as i64;
    let mask_left = clipped_left.saturating_sub(pad).max(full.left);
    let mask_top = clipped_top.saturating_sub(pad).max(full.top);
    let mask_right = clipped_right.saturating_add(pad).min(full.right);
    let mask_bottom = clipped_bottom.saturating_add(pad).min(full.bottom);
    let mask_width = mask_right.saturating_sub(mask_left) as usize;
    let mask_height = mask_bottom.saturating_sub(mask_top) as usize;
    let mut mask = vec![0u8; mask_width * mask_height];

    let full_hf = full.height() as f64;
    let scale = f64::from(scale);
    let step = 12.0 * scale;
    let mut k = if mask_left > full.left {
        (((mask_left - full.left) as f64) / step) as i64
    } else {
        0
    };
    if k > 0 {
        k -= 1;
    }
    loop {
        let i = k.saturating_mul(12);
        let bar_left = full.left as f64 + i as f64 * scale;
        if bar_left >= mask_right as f64 {
            break;
        }
        let bar_width = (5 + (i % 7)) as f64 * scale;
        let bar_right = bar_left + bar_width;
        if bar_right > mask_left as f64 {
            let bar_top = full.top as f64 + full_hf * 0.25;
            let bar_height = full_hf * (0.35 + 0.2 * (i as f64).sin());
            let bar_bottom = bar_top + bar_height;
            let x_start = (bar_left.floor() as i64).max(mask_left);
            let x_end = (bar_right.ceil() as i64).min(mask_right);
            let y_start = (bar_top.floor() as i64).max(mask_top);
            let y_end = (bar_bottom.ceil() as i64).min(mask_bottom);
            for y in y_start..y_end {
                let center_y = y as f64 + 0.5;
                if center_y < bar_top || center_y >= bar_bottom {
                    continue;
                }
                let row = (y - mask_top) as usize * mask_width;
                for x in x_start..x_end {
                    let center_x = x as f64 + 0.5;
                    if center_x >= bar_left && center_x < bar_right {
                        mask[row + (x - mask_left) as usize] = 255;
                    }
                }
            }
        }
        k += 1;
    }

    let mut tmp = vec![0u8; mask.len()];
    for _ in 0..BLUR_PASSES {
        horizontal_mask(&mask, &mut tmp, mask_width, radius);
        vertical_mask(&tmp, &mut mask, mask_width, mask_height, radius);
    }

    let mut rgb = vec![[0u8; 3]; target.width * target.height];
    let mask_x = (clipped_left - mask_left) as usize;
    let mask_y = (clipped_top - mask_top) as usize;
    for (ly, out_row) in rgb.chunks_exact_mut(target.width).enumerate() {
        let mask_row = (mask_y + ly) * mask_width + mask_x;
        for (lx, pixel) in out_row.iter_mut().enumerate() {
            let alpha = u32::from(mask[mask_row + lx]);
            *pixel = [
                blend_secure_channel(SECURE_BACKDROP[0], SECURE_INK[0], alpha),
                blend_secure_channel(SECURE_BACKDROP[1], SECURE_INK[1], alpha),
                blend_secure_channel(SECURE_BACKDROP[2], SECURE_INK[2], alpha),
            ];
        }
    }
    rgb
}

fn blend_secure_channel(backdrop: u8, ink: u8, alpha: u32) -> u8 {
    ((u32::from(backdrop) * (255 - alpha) + u32::from(ink) * alpha + 127) / 255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
        let start = (y * width + x) * 4;
        rgba[start..start + 4].try_into().unwrap()
    }

    fn solid(width: usize, height: usize, color: [u8; 4]) -> Vec<u8> {
        color.repeat(width * height)
    }

    fn noise(width: usize, height: usize, seed: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(width * height * 4);
        for i in 0..(width * height) as u32 {
            rgba.extend_from_slice(&[
                ((i * 37 + seed * 11) % 256) as u8,
                ((i * 53 + seed * 29) % 256) as u8,
                ((i * 17 + seed * 47) % 256) as u8,
                ((i * 13 + seed * 7) % 256) as u8,
            ]);
        }
        rgba
    }

    fn light(bounds: [f32; 4], shape: Shape) -> Region {
        Region {
            bounds,
            style: Style {
                shape,
                ..Style::default()
            },
            scale: 1.0,
        }
    }

    fn highlight(bounds: [f32; 4], color: [u8; 3], opacity: u8) -> Region {
        Region {
            bounds,
            style: Style {
                color,
                opacity,
                ..Style::default()
            },
            scale: 1.0,
        }
    }

    fn redaction(bounds: [f32; 4], kind: Redaction, strength: u8) -> Region {
        Region {
            bounds,
            style: Style {
                redaction: kind,
                strength,
                ..Style::default()
            },
            scale: 1.0,
        }
    }

    fn scaled(mut region: Region, scale: f32) -> Region {
        region.scale = scale;
        region
    }

    #[test]
    fn spotlight_openings_are_unioned_and_dim_only_outside() {
        let rect = [0, 0, 30, 12];
        let mut rgba = solid(30, 12, [200, 210, 220, 255]);
        let lights = [
            light([0.0, 0.0, 6.0, 12.0], Shape::Rectangle),
            light([8.0, 0.0, 16.0, 10.0], Shape::Rounded),
            light([20.0, 0.0, 30.0, 12.0], Shape::Ellipse),
            light([12.0, 8.0, 24.0, 12.0], Shape::Rectangle),
        ];
        underlay(&mut rgba, rect, &lights, &[], 50);
        let lit = [200, 210, 220, 255];
        let dimmed = [100, 105, 110, 255];
        assert_eq!(pixel(&rgba, 30, 3, 5), lit, "rectangle");
        assert_eq!(pixel(&rgba, 30, 12, 5), lit, "rounded center");
        assert_eq!(pixel(&rgba, 30, 8, 0), dimmed, "rounded corner");
        assert_eq!(pixel(&rgba, 30, 17, 5), dimmed, "gap");
        assert_eq!(pixel(&rgba, 30, 17, 10), lit, "overlapping rectangle");
        assert_eq!(pixel(&rgba, 30, 25, 6), lit, "ellipse center");
        assert_eq!(pixel(&rgba, 30, 20, 0), dimmed, "ellipse corner");
        assert_eq!(pixel(&rgba, 30, 19, 7), dimmed, "ellipse left edge");
    }

    #[test]
    fn spotlight_dim_uses_absolute_shot_pixels_in_a_cropped_buffer() {
        let rect = [10, 20, 8, 4];
        let mut rgba = solid(8, 4, [200, 200, 200, 255]);
        let lights = [light([11.0, 21.0, 13.0, 23.0], Shape::Rectangle)];
        underlay(&mut rgba, rect, &lights, &[], 50);
        assert_eq!(pixel(&rgba, 8, 0, 0), [100, 100, 100, 255]);
        assert_eq!(pixel(&rgba, 8, 1, 1), [200, 200, 200, 255]);
        assert_eq!(pixel(&rgba, 8, 2, 2), [200, 200, 200, 255]);
        assert_eq!(pixel(&rgba, 8, 3, 2), [100, 100, 100, 255]);
    }

    #[test]
    fn highlights_multiply_original_brightness_and_blend_white_and_black_normally() {
        let rect = [0, 0, 16, 4];
        let mut rgba = solid(16, 4, [200, 200, 200, 255]);
        let lights = [light([0.0, 0.0, 2.0, 4.0], Shape::Rectangle)];
        let highlights = [
            highlight([4.0, 0.0, 8.0, 4.0], [255, 128, 0], 50),
            highlight([8.0, 0.0, 12.0, 4.0], [255, 255, 255], 40),
            highlight([12.0, 0.0, 16.0, 4.0], [0x17, 0x17, 0x17], 40),
        ];
        underlay(&mut rgba, rect, &lights, &highlights, 50);
        assert_eq!(pixel(&rgba, 16, 1, 0), [200, 200, 200, 255]);
        assert_eq!(pixel(&rgba, 16, 2, 0), [100, 100, 100, 255]);
        assert_eq!(
            pixel(&rgba, 16, 5, 0),
            [150, 100, 50, 255],
            "colored tint uses the original base, over the dimmed base"
        );
        assert_eq!(pixel(&rgba, 16, 9, 0), [162, 162, 162, 255]);
        assert_eq!(pixel(&rgba, 16, 13, 0), [69, 69, 69, 255]);

        let mut rgba = solid(8, 4, [200, 200, 200, 255]);
        let highlights = [highlight([0.0, 0.0, 4.0, 4.0], [255, 128, 0], 50)];
        underlay(&mut rgba, [0, 0, 8, 4], &[], &highlights, 50);
        assert_eq!(pixel(&rgba, 8, 1, 0), [200, 150, 100, 255]);
        assert_eq!(
            pixel(&rgba, 8, 6, 0),
            [200, 200, 200, 255],
            "dim is inactive without a spotlight"
        );
    }

    #[test]
    fn black_and_secure_redactions_ignore_underlays_offsets_and_strengths() {
        let rect = [7, 11, 28, 20];
        let width = rect[2] as usize;
        let mut first = noise(width, rect[3] as usize, 3);
        let mut second = noise(width, rect[3] as usize, 97);
        let first_lights = [light(
            [
                rect[0] as f32,
                rect[1] as f32,
                rect[0] as f32 + 14.0,
                rect[1] as f32 + 19.0,
            ],
            Shape::Ellipse,
        )];
        let first_highlights = [highlight(
            [
                rect[0] as f32,
                rect[1] as f32,
                rect[0] as f32 + 28.0,
                rect[1] as f32 + 20.0,
            ],
            [255, 220, 0],
            60,
        )];
        underlay(&mut first, rect, &first_lights, &first_highlights, 80);
        let second_lights = [light(
            [
                rect[0] as f32,
                rect[1] as f32,
                rect[0] as f32 + 28.0,
                rect[1] as f32 + 20.0,
            ],
            Shape::Rectangle,
        )];
        let second_highlights = [
            highlight(
                [
                    rect[0] as f32,
                    rect[1] as f32,
                    rect[0] as f32 + 14.0,
                    rect[1] as f32 + 20.0,
                ],
                [255, 255, 255],
                70,
            ),
            highlight(
                [
                    rect[0] as f32 + 12.0,
                    rect[1] as f32,
                    rect[0] as f32 + 28.0,
                    rect[1] as f32 + 20.0,
                ],
                [0x17, 0x17, 0x17],
                20,
            ),
        ];
        underlay(&mut second, rect, &second_lights, &second_highlights, 60);
        assert_ne!(first, second, "the underlying underlays differ");

        let bounds = [
            rect[0] as f32 - 1.3,
            rect[1] as f32 + 0.7,
            rect[0] as f32 + 17.2,
            rect[1] as f32 + 13.6,
        ];
        for &(kind, strength) in &[
            (Redaction::Black, 1),
            (Redaction::Black, 100),
            (Redaction::Secure, 1),
            (Redaction::Secure, 40),
            (Redaction::Secure, 100),
        ] {
            let regions = [redaction(bounds, kind, strength)];
            let mut a = first.clone();
            let mut b = second.clone();
            redact(&mut a, rect, &regions);
            redact(&mut b, rect, &regions);
            // floor(left) < rect origin and ceil(bottom) > bounds still clip
            // outward onto the first 18x14 buffer pixels.
            for ly in 0..14 {
                for lx in 0..18 {
                    let left = pixel(&a, width, lx, ly);
                    let right = pixel(&b, width, lx, ly);
                    assert_eq!(left, right, "{kind:?} {strength} ({lx}, {ly})");
                    assert_eq!(left[3], 255, "{kind:?} {strength} ({lx}, {ly})");
                    if kind == Redaction::Black {
                        assert_eq!(left, [0, 0, 0, 255]);
                    }
                }
            }
            assert_eq!(pixel(&a, width, 20, 17), pixel(&first, width, 20, 17));
            assert_eq!(pixel(&b, width, 20, 17), pixel(&second, width, 20, 17));
        }
    }

    #[test]
    fn soft_redactions_cannot_sample_pixels_hidden_by_hard_masks() {
        let width = 40usize;
        let height = 32usize;
        let (hx0, hx1, hy0, hy1) = (12usize, 25usize, 8usize, 21usize);
        let base = noise(width, height, 47);
        let mut variant = base.clone();
        for y in hy0..hy1 {
            for x in hx0..hx1 {
                let offset = (y * width + x) * 4;
                variant[offset] = 255 - variant[offset];
                variant[offset + 1] = variant[offset + 1].wrapping_add(97);
                variant[offset + 2] = variant[offset + 2].wrapping_add(53);
                variant[offset + 3] = 255;
            }
        }
        assert_ne!(base, variant);

        for &(ox, oy) in &[(0i64, 0i64), (9, 13), (17, 5)] {
            let rect = [ox as u32, oy as u32, width as u32, height as u32];
            let oxf = ox as f32;
            let oyf = oy as f32;
            let hard_bounds = [oxf + 12.3, oyf + 8.7, oxf + 24.2, oyf + 20.4];
            let soft_bounds = [oxf + 2.0, oyf + 1.0, oxf + 30.0, oyf + 29.0];
            for hard_kind in [Redaction::Black, Redaction::Secure] {
                for soft_kind in [Redaction::Smooth, Redaction::Pixelate] {
                    let regions = [
                        redaction(hard_bounds, hard_kind, 40),
                        redaction(soft_bounds, soft_kind, 60),
                    ];
                    let mut from_base = base.clone();
                    let mut from_variant = variant.clone();
                    redact(&mut from_base, rect, &regions);
                    redact(&mut from_variant, rect, &regions);
                    assert_eq!(
                        from_base, from_variant,
                        "{hard_kind:?} {soft_kind:?} offset ({ox}, {oy})"
                    );
                }
            }
        }
    }

    #[test]
    fn secure_pattern_is_anchored_to_absolute_shot_pixels() {
        let full_rect = [0, 0, 40, 32];
        let cropped_rect = [5, 7, 24, 16];
        let mut full = noise(40, 32, 5);
        let mut cropped = noise(24, 16, 31);
        let bounds = [4.2, 6.3, 29.7, 25.4];
        let regions = [redaction(bounds, Redaction::Secure, 40)];
        redact(&mut full, full_rect, &regions);
        redact(&mut cropped, cropped_rect, &regions);
        for y in 7..23 {
            for x in 5..29 {
                let from_full = pixel(&full, 40, x, y);
                let from_cropped = pixel(&cropped, 24, x - 5, y - 7);
                assert_eq!(from_full, from_cropped, "({x}, {y})");
                assert_eq!(from_full[3], 255, "({x}, {y})");
            }
        }
    }

    #[test]
    fn overlapping_redactions_are_order_safe_and_black_wins() {
        let rect = [0, 0, 32, 24];
        let base = noise(32, 24, 13);
        let black = redaction([2.2, 3.1, 16.4, 18.8], Redaction::Black, 40);
        let secure = redaction([10.0, 5.0, 26.0, 21.0], Redaction::Secure, 70);
        let smooth = redaction([4.0, 2.0, 20.0, 16.0], Redaction::Smooth, 60);
        let pixelate = redaction([8.0, 4.0, 24.0, 20.0], Redaction::Pixelate, 35);
        let orders = [
            vec![black, secure, smooth, pixelate],
            vec![pixelate, smooth, secure, black],
            vec![secure, black, pixelate, smooth],
        ];
        let mut expected = base.clone();
        let mut first = base.clone();
        redact(&mut expected, rect, &orders[0]);
        for order in &orders {
            let mut output = base.clone();
            redact(&mut output, rect, order);
            assert_eq!(output, expected, "order");
        }
        redact(&mut first, rect, &[black]);
        for y in 3..19 {
            for x in 2..17 {
                assert_eq!(pixel(&first, 32, x, y), [0, 0, 0, 255], "({x}, {y})");
                assert_eq!(pixel(&expected, 32, x, y), [0, 0, 0, 255], "({x}, {y})");
            }
        }
        for y in 5..21 {
            for x in 10..26 {
                assert_eq!(pixel(&expected, 32, x, y)[3], 255, "({x}, {y})");
            }
        }
    }

    #[test]
    fn smooth_and_pixelate_redactions_respond_to_strength() {
        let rect = [0, 0, 24, 20];
        let width = 24;
        let mut source = Vec::with_capacity(width * 20 * 4);
        for y in 0..20u32 {
            for x in 0..24u32 {
                source.extend_from_slice(&[
                    ((x * 6 + y * 3) % 256) as u8,
                    ((x * 3 + y * 9) % 256) as u8,
                    ((x * 5 + y * 7) % 256) as u8,
                    255,
                ]);
            }
        }
        let bounds = [2.0, 1.0, 18.0, 13.0];
        let unique = |strength: u8, kind: Redaction| -> usize {
            let mut output = source.clone();
            redact(&mut output, rect, &[redaction(bounds, kind, strength)]);
            let mut colors = Vec::new();
            for y in 1..13 {
                for x in 2..18 {
                    let p = pixel(&output, width, x, y);
                    assert_eq!(p[3], 255);
                    colors.push([p[0], p[1], p[2]]);
                }
            }
            colors.sort_unstable();
            colors.dedup();
            colors.len()
        };
        let low = unique(1, Redaction::Pixelate);
        let medium = unique(40, Redaction::Pixelate);
        let high = unique(100, Redaction::Pixelate);
        assert_eq!(
            high, 1,
            "strong pixelation collapses the region to one block"
        );
        assert!(low > medium && medium > high, "{low} {medium} {high}");

        let mut step = Vec::with_capacity(32 * 32 * 4);
        for _y in 0..32 {
            for x in 0..32u32 {
                let value = if x < 16 { 0 } else { 255 };
                step.extend_from_slice(&[value, value, value, 255]);
            }
        }
        let smooth = |strength: u8| -> (Vec<u8>, u8) {
            let mut output = step.clone();
            redact(
                &mut output,
                [0, 0, 32, 32],
                &[redaction(
                    [0.0, 0.0, 32.0, 32.0],
                    Redaction::Smooth,
                    strength,
                )],
            );
            let mut min = 255;
            let mut max = 0;
            for y in 8..24 {
                for x in 8..24 {
                    let p = pixel(&output, 32, x, y);
                    assert_eq!(p[3], 255);
                    min = min.min(p[0]);
                    max = max.max(p[0]);
                }
            }
            (output, max - min)
        };
        let (soft, low_range) = smooth(1);
        let (strong, high_range) = smooth(100);
        assert!(high_range < low_range, "{high_range} {low_range}");
        assert_ne!(soft, strong);
    }

    #[test]
    fn scale_scales_rounded_spotlight_radius() {
        let rect = [0, 0, 100, 100];
        let base = solid(100, 100, [200, 200, 200, 255]);
        let bounds = [0.0, 0.0, 100.0, 100.0];
        let mut at_one = base.clone();
        let mut at_two = base;
        underlay(&mut at_one, rect, &[light(bounds, Shape::Rounded)], &[], 50);
        underlay(
            &mut at_two,
            rect,
            &[scaled(light(bounds, Shape::Rounded), 2.0)],
            &[],
            50,
        );
        assert_eq!(pixel(&at_one, 100, 6, 6), [200, 200, 200, 255]);
        assert_eq!(pixel(&at_two, 100, 6, 6), [100, 100, 100, 255]);
        assert_eq!(pixel(&at_one, 100, 50, 50), [200, 200, 200, 255]);
        assert_eq!(pixel(&at_two, 100, 50, 50), [200, 200, 200, 255]);
    }

    #[test]
    fn scale_scales_pixelate_blocks() {
        let width = 24;
        let height = 20;
        let mut source = Vec::with_capacity(width * height * 4);
        for y in 0..20u32 {
            for x in 0..24u32 {
                source.extend_from_slice(&[
                    (x * 10) as u8,
                    (y * 12) as u8,
                    ((x * 3 + y * 5) % 256) as u8,
                    255,
                ]);
            }
        }
        let bounds = [2.0, 1.0, 18.0, 13.0];
        let unique = |scale: f32| -> usize {
            let mut output = source.clone();
            redact(
                &mut output,
                [0, 0, width as u32, height as u32],
                &[scaled(redaction(bounds, Redaction::Pixelate, 40), scale)],
            );
            let mut colors = Vec::new();
            for y in 1..13 {
                for x in 2..18 {
                    let p = pixel(&output, width, x, y);
                    assert_eq!(p[3], 255);
                    colors.push([p[0], p[1], p[2]]);
                }
            }
            colors.sort_unstable();
            colors.dedup();
            colors.len()
        };
        let one = unique(1.0);
        let two = unique(2.0);
        assert!(one > 1, "{one}");
        assert_eq!(two, 1, "the scale 2 block spans the whole 16x12 region");
    }

    #[test]
    fn scale_scales_smooth_redaction_radius() {
        let rect = [0, 0, 64, 64];
        let mut source = solid(64, 64, [0, 0, 0, 255]);
        let center = (32 * 64 + 32) * 4;
        source[center] = 255;
        source[center + 1] = 255;
        source[center + 2] = 255;
        let region = redaction([0.0, 0.0, 64.0, 64.0], Redaction::Smooth, 1);
        let mut at_one = source.clone();
        let mut at_two = source;
        redact(&mut at_one, rect, &[scaled(region, 1.0)]);
        redact(&mut at_two, rect, &[scaled(region, 2.0)]);
        let one = pixel(&at_one, 64, 32, 32);
        let two = pixel(&at_two, 64, 32, 32);
        assert_eq!(one[3], 255);
        assert_eq!(two[3], 255);
        assert!(one[0] > two[0], "{} {}", one[0], two[0]);
    }

    #[test]
    fn scale_scales_secure_blur_and_pattern_geometry() {
        let rect = [0, 0, 64, 48];
        let region = redaction([0.0, 0.0, 64.0, 48.0], Redaction::Secure, 40);
        let mut one = noise(64, 48, 3);
        let mut two = noise(64, 48, 8);
        let mut other = one.clone();
        redact(&mut one, rect, &[scaled(region, 1.0)]);
        redact(&mut two, rect, &[scaled(region, 2.0)]);
        redact(&mut other, rect, &[scaled(region, 2.0)]);
        assert_eq!(two, other, "scale 2 secure ignores underlying pixels");
        assert_ne!(one, two, "scale changes secure pattern and blur");
        assert!(one.chunks_exact(4).all(|p| p[3] == 255));
        assert!(two.chunks_exact(4).all(|p| p[3] == 255));
    }

    fn composite_plate(base: &[u8], plate: &[u8]) -> Vec<u8> {
        let mut out = base.to_vec();
        for (dst, src) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(plate.as_chunks::<4>().0)
        {
            let alpha = f32::from(src[3]) / 255.0;
            if alpha <= 0.0 {
                continue;
            }
            let under = [
                f32::from(dst[0]) / 255.0,
                f32::from(dst[1]) / 255.0,
                f32::from(dst[2]) / 255.0,
                f32::from(dst[3]) / 255.0,
            ];
            let over = source_over(under, [0.0; 3], alpha);
            *dst = [
                to_u8(over[0]),
                to_u8(over[1]),
                to_u8(over[2]),
                to_u8(over[3]),
            ];
        }
        out
    }

    #[test]
    fn spotlight_plate_composites_to_the_same_pixels_as_apply_spotlight() {
        let size = [48, 36];
        let base = noise(size[0] as usize, size[1] as usize, 23);
        for shape in Shape::ALL {
            for dim in [0u8, 1, 40, 50, 100] {
                let region = scaled(light([8.4, 5.7, 39.2, 30.6], shape), 1.5);
                let mut direct = base.clone();
                apply_spotlight(&mut direct, size, &region, dim);
                let plate = spotlight_plate(size, &region, dim);
                assert_eq!(plate.len(), (size[0] * size[1] * 4) as usize);
                assert_eq!(
                    composite_plate(&base, &plate),
                    direct,
                    "{shape:?} dim {dim}"
                );
            }
        }
    }

    #[test]
    fn spotlight_plate_is_clear_inside_and_dims_outside_with_soft_edges() {
        let size = [40u32, 40u32];
        let region = light([4.0, 4.0, 36.0, 36.0], Shape::Rounded);
        let plate = spotlight_plate(size, &region, 50);
        assert_eq!(pixel(&plate, 40, 20, 20), [0, 0, 0, 0], "inside is clear");
        assert_eq!(
            pixel(&plate, 40, 0, 0),
            [0, 0, 0, 128],
            "outside carries the dim alpha"
        );
        let outside = plate.chunks_exact(4).filter(|p| p[3] == 128).count();
        let inside = plate.chunks_exact(4).filter(|p| p[3] == 0).count();
        assert!(outside > 0 && inside > 0);
        assert!(
            plate.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 128),
            "the rounded edge is anti-aliased"
        );
        assert!(
            plate.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]),
            "the plate only carries black with alpha"
        );

        let rectangle = spotlight_plate(size, &light([4.0, 4.0, 36.0, 36.0], Shape::Rectangle), 50);
        assert!(
            rectangle.chunks_exact(4).all(|p| p[3] == 0 || p[3] == 128),
            "straight edges stay pixel crisp"
        );
    }

    #[test]
    fn apply_highlight_matches_one_underlay_highlight_pass() {
        let rect = [0, 0, 24, 14];
        let base = noise(24, 14, 11);
        for color in [[255, 128, 0], [255, 255, 255], [0x17, 0x17, 0x17]] {
            let region = scaled(highlight([3.2, 1.6, 20.7, 12.1], color, 55), 1.5);
            let mut single = base.clone();
            apply_highlight(&mut single, [24, 14], &region);
            let mut batch = base.clone();
            underlay(&mut batch, rect, &[], &[region], 0);
            assert_eq!(single, batch, "{color:?}");
        }
    }

    #[test]
    fn redact_region_matches_one_redaction_pass_and_forces_opaque_pixels() {
        let size = [28u32, 20u32];
        let bounds: [f32; 4] = [2.3, 1.7, 22.4, 16.2];
        let (x0, y0) = (bounds[0].floor() as i64, bounds[1].floor() as i64);
        let (x1, y1) = (bounds[2].ceil() as i64, bounds[3].ceil() as i64);
        for kind in Redaction::ALL {
            let region = redaction(bounds, kind, 60);
            let mut single = noise(size[0] as usize, size[1] as usize, 17);
            let mut batch = single.clone();
            redact_region(&mut single, size, &region);
            redact(&mut batch, [0, 0, size[0], size[1]], &[region]);
            assert_eq!(single, batch, "{kind:?}");
            for y in y0..y1 {
                for x in x0..x1 {
                    assert_eq!(
                        pixel(&single, size[0] as usize, x as usize, y as usize)[3],
                        255
                    );
                }
            }
        }
    }

    #[test]
    fn ordered_hard_then_soft_redactions_never_sample_hidden_pixels() {
        let (width, height) = (40usize, 32usize);
        let (hx0, hx1, hy0, hy1) = (12usize, 25usize, 8usize, 21usize);
        let base = noise(width, height, 47);
        let mut variant = base.clone();
        for y in hy0..hy1 {
            for x in hx0..hx1 {
                let offset = (y * width + x) * 4;
                variant[offset] = 255 - variant[offset];
                variant[offset + 1] = variant[offset + 1].wrapping_add(97);
                variant[offset + 2] = variant[offset + 2].wrapping_add(53);
                variant[offset + 3] = 255;
            }
        }
        let size = [width as u32, height as u32];
        let hard_bounds = [12.3, 8.7, 24.2, 20.4];
        let soft_bounds = [2.0, 1.0, 30.0, 29.0];
        for hard_kind in [Redaction::Black, Redaction::Secure] {
            for soft_kind in [Redaction::Smooth, Redaction::Pixelate] {
                let hard = redaction(hard_bounds, hard_kind, 40);
                let soft = redaction(soft_bounds, soft_kind, 60);
                let mut from_base = base.clone();
                let mut from_variant = variant.clone();
                redact_region(&mut from_base, size, &hard);
                redact_region(&mut from_variant, size, &hard);
                redact_region(&mut from_base, size, &soft);
                redact_region(&mut from_variant, size, &soft);
                assert_eq!(
                    from_base, from_variant,
                    "{hard_kind:?} before {soft_kind:?}"
                );
            }
        }
    }
}
