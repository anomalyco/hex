//! Dragging a card's file out, from the card itself or a button on it. The
//! drag shows the capture as the resting card does, without its buttons.

use image::imageops::{self, FilterType};
use image::{Rgba, RgbaImage};
use rune::{DragImage, DragItem, El, SurfaceFit, SurfacePlace};

use super::super::{Cards, Entry, Lent, RADIUS};
use super::picture::{COVER_BLUR, COVER_DIM, COVER_SCALE};
use crate::rune_ui::controls::Paint;

/// The blurred margins are worked out at this many pixels per point.
const COVER_DENSITY: f32 = 0.5;

/// Makes `source` drag card `id`'s file. `action` says it's a button on the
/// card, which the card then keeps mounted until the drag ends.
/// `reduced` is the system's Reduce Transparency preference.
pub(super) fn source(source: El, p: Paint, id: u64, action: bool, reduced: bool) -> El {
    let source = source
        .drag_out(move |s: &Cards| item(s, p, id, reduced))
        .on_drag_start(move |s: &mut Cards, tx| {
            s.action_drag = action;
            s.drag_began(id, tx);
        });
    ended(source, id)
}

/// Hears the end of a drag of card `id` that began on `source`.
pub(super) fn ended(source: El, id: u64) -> El {
    source.on_drag_end(move |s: &mut Cards, _, tx| s.drag_ended(id, tx))
}

/// What a drag of card `id` carries, unless it can't be dragged now.
pub(in super::super) fn item(s: &Cards, p: Paint, id: u64, reduced: bool) -> Option<DragItem> {
    if s.deletion.is_some() {
        return None;
    }
    let card = s.get(id).filter(|card| card.lent == Lent::No)?;
    let item = DragItem::new().file(card.shot.path.clone()).within_app();
    Some(match preview(p, card, reduced) {
        Some(image) => item.image(image),
        None => item,
    })
}

/// `card` as `picture::paint` draws it at rest, over the card wherever on it
/// the press landed. It works from the card's thumbnail, already in memory.
fn preview(p: Paint, card: &Entry, reduced: bool) -> Option<DragImage> {
    let [x, y, w, h] = card.flight.rect();
    let scale = p.hair.recip();
    let px = |points: f32| (points * scale).round() as u32;
    let (width, height) = (px(w), px(h));
    let (iw, ih, rgba) = card.shot.image.to_rgba()?;
    let mut capture = RgbaImage::from_raw(iw, ih, rgba)?;
    for Rgba([r, g, b, a]) in capture.pixels_mut() {
        for channel in [r, g, b] {
            *channel = (u16::from(*channel) * u16::from(*a) / 255) as u8;
        }
    }

    let ([fx, fy, fw, fh], _) =
        SurfaceFit::Fit.placement_scaled(SurfacePlace::CENTRED, [w, h], (iw, ih), scale)?;
    let base = p.k.c.bg_base;
    let base = [base.r, base.g, base.b]
        .map(|v| (rune::color::srgb_encode(v.clamp(0.0, 1.0)) * 255.0).round() as u8);
    let mut out = RgbaImage::from_pixel(width, height, Rgba([base[0], base[1], base[2], 255]));
    if !reduced && (fw < w || fh < h) {
        over(&mut out, &cover(&capture, w, h, width, height)?, 0, 0);
        for Rgba([r, g, b, _]) in out.pixels_mut() {
            for channel in [r, g, b] {
                *channel = (f32::from(*channel) * (1.0 - COVER_DIM)).round() as u8;
            }
        }
    }
    let fitted = imageops::resize(&capture, px(fw), px(fh), FilterType::Triangle);
    over(&mut out, &fitted, px(fx), px(fy));
    round(&mut out, RADIUS * scale);
    let image = DragImage::rgba(width, height, out.as_raw())?;
    // `over_element` would put it over the pressed button.
    Some(image.size(w, h).at_origin(x, y))
}

/// The capture filling the card's margins, blurred.
fn cover(capture: &RgbaImage, w: f32, h: f32, width: u32, height: u32) -> Option<RgbaImage> {
    let (iw, ih) = capture.dimensions();
    let size = [w, h].map(|side| side * COVER_SCALE * COVER_DENSITY);
    let (_, [x0, y0, x1, y1]) =
        SurfaceFit::Fill.placement(SurfacePlace::CENTRED, size, (iw, ih))?;
    let at = |fraction: f32, side: u32| (fraction * side as f32).round() as u32;
    let (left, top) = (at(x0, iw), at(y0, ih));
    let (right, bottom) = (at(x1, iw).max(left + 1), at(y1, ih).max(top + 1));
    let filled = imageops::crop_imm(capture, left, top, right - left, bottom - top).to_image();
    let [cw, ch] = size.map(|side| (side.round() as u32).max(1));
    let filled = imageops::resize(&filled, cw, ch, FilterType::Triangle);
    let blurred = imageops::fast_blur(&filled, COVER_BLUR * COVER_DENSITY);
    let [vw, vh] = [w, h].map(|side| ((side * COVER_DENSITY).round() as u32).max(1));
    let shown = imageops::crop_imm(&blurred, (cw - vw) / 2, (ch - vh) / 2, vw, vh).to_image();
    Some(imageops::resize(
        &shown,
        width,
        height,
        FilterType::Triangle,
    ))
}

/// Draws premultiplied `top` over opaque `out`.
fn over(out: &mut RgbaImage, top: &RgbaImage, x: u32, y: u32) {
    for (tx, ty, Rgba([r, g, b, a])) in top.enumerate_pixels() {
        let Some(under) = out.get_pixel_mut_checked(x + tx, y + ty) else {
            continue;
        };
        let rest = 255 - u16::from(*a);
        for (under, top) in under.0.iter_mut().zip([r, g, b]) {
            *under = (u16::from(*top) + u16::from(*under) * rest / 255).min(255) as u8;
        }
    }
}

/// Clears `image` outside its rounded corners.
fn round(image: &mut RgbaImage, radius: f32) {
    let (width, height) = image.dimensions();
    // How far a pixel's centre is into the corner's square, along one side.
    let into = |at: u32, side: u32| {
        let at = at as f32 + 0.5;
        (radius - at.min(side as f32 - at)).max(0.0)
    };
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let distance = into(x, width).hypot(into(y, height));
        pixel.0[3] = ((radius - distance + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}
