//! Window screenshot styling: point padding, a soft shadow, and optionally
//! the display's own wallpaper behind the shot.
//!
//! `ScreenCaptureKit` hands back premultiplied RGBA
//! (`CGImageAlphaInfo.premultipliedLast`), so every path through here —
//! including the unstyled one — returns straight-alpha RGBA. A window with no
//! transparent pixels is unchanged byte for byte.
//!
//! The wallpaper is the image file AppKit reports for the display
//! (`NSWorkspace.desktopImageURL(for:)`), decoded and drawn as a still
//! backdrop. Nothing here asks ScreenCaptureKit or CoreGraphics for the
//! desktop, so no other window, menu, notification, desktop icon, or sticky
//! note can end up behind a shot. When the URL or image can't be read the
//! background stays transparent and a warning is logged; the desktop is never
//! captured as a fallback.

use std::path::PathBuf;

use capture_core::Image;

use crate::app_settings::ScreenshotSettings;

/// The largest `window_padding` takes effect at, in points.
const MAX_PADDING_POINTS: u32 = 128;
/// A bogus frame can make `scale` nonsense; real Retina displays stay at 2.
const MAX_DENSITY: f64 = 4.0;
/// The shadow's Gaussian-ish spread, in points.
const SHADOW_SIGMA_POINTS: f64 = 10.0;
/// How far the shadow falls below the window, in points.
const SHADOW_OFFSET_POINTS: f64 = 6.0;
/// The shadow's strength at full coverage, in hundredths.
const SHADOW_OPACITY_PERCENT: u32 = 34;
/// The most pixels a styled shot may have, so a corrupt frame can't ask for
/// an unbounded allocation. A 6K window is about 20 MP, an 8K one 33 MP.
const MAX_PIXELS: u64 = 48 * 1024 * 1024;
/// The most pixels a wallpaper may be drawn at.
const MAX_WALLPAPER_PIXELS: u64 = MAX_PIXELS;
/// The most bytes read from a wallpaper file.
const MAX_WALLPAPER_BYTES: u64 = 64 * 1024 * 1024;

/// Styles a premultiplied window shot. With every option off (`false`, `0`,
/// `false`) the window's own pixels are still made straight-alpha; an opaque
/// window keeps every byte exactly as captured.
pub(super) fn style(
    mut image: Image,
    display_id: u32,
    scale: f64,
    settings: &ScreenshotSettings,
) -> anyhow::Result<Image> {
    unpremultiply(&mut image.rgba);
    if !settings.window_wallpaper && !settings.window_shadow && settings.window_padding == 0 {
        return Ok(image);
    }
    let layout = match Layout::new(
        &image,
        scale,
        settings.window_padding,
        settings.window_shadow,
    ) {
        Ok(layout) => layout,
        Err(error) => {
            // Losing the shot over styling is worse than not styling it.
            tracing::warn!(%error, "leaving the window screenshot unstyled");
            return Ok(image);
        }
    };
    if layout.content == 0 && !settings.window_wallpaper {
        return Ok(image);
    }
    let wallpaper = settings
        .window_wallpaper
        .then(|| wallpaper_rgba(display_id, layout.width, layout.height))
        .flatten();
    compose(image, &layout, wallpaper)
}

/// Where the window, its padding, and its shadow land in the output, in
/// pixels.
#[derive(Clone, Copy, Debug)]
struct Layout {
    width: u32,
    height: u32,
    /// From the output's edge to the window: the padding, or the shadow's
    /// extent when that needs more room.
    content: u32,
    shadow: bool,
    /// The shadow silhouette's downward shift, in pixels.
    shadow_offset: isize,
    /// The box-blur radius standing in for the shadow's Gaussian spread.
    blur_radius: u32,
}

impl Layout {
    fn new(image: &Image, scale: f64, padding_points: u32, shadow: bool) -> anyhow::Result<Self> {
        anyhow::ensure!(
            image.width > 0 && image.height > 0,
            "a window shot has no pixels"
        );
        let density = density(scale);
        let padding = (f64::from(padding_points.min(MAX_PADDING_POINTS)) * density).round() as u32;
        let (shadow_extra, shadow_offset, blur_radius) = if shadow {
            let sigma = SHADOW_SIGMA_POINTS * density;
            let offset = (SHADOW_OFFSET_POINTS * density).round() as isize;
            // Three box passes reach three radii in every direction.
            let extra = (3.0 * sigma).ceil() as u32 + offset.unsigned_abs() as u32 + 1;
            let radius = (sigma.round() as u32).max(1);
            (extra, offset, radius)
        } else {
            (0, 0, 0)
        };
        // The shadow lives in the padding when it fits; with no padding it
        // still gets the room it needs, so it is never clipped.
        let content = padding.max(shadow_extra);
        let sides = content
            .checked_mul(2)
            .ok_or_else(|| anyhow::anyhow!("window screenshot padding overflowed"))?;
        let width = image
            .width
            .checked_add(sides)
            .ok_or_else(|| anyhow::anyhow!("window screenshot is too wide"))?;
        let height = image
            .height
            .checked_add(sides)
            .ok_or_else(|| anyhow::anyhow!("window screenshot is too tall"))?;
        let pixels = u64::from(width) * u64::from(height);
        anyhow::ensure!(
            pixels <= MAX_PIXELS,
            "a {width}×{height} window screenshot is too large"
        );
        Ok(Self {
            width,
            height,
            content,
            shadow,
            shadow_offset,
            blur_radius,
        })
    }
}

/// Pixels per point. A missing window frame makes `take` divide by one point,
/// so clamp rather than pad by thousands of pixels.
fn density(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale.min(MAX_DENSITY)
    } else {
        1.0
    }
}

fn compose(image: Image, layout: &Layout, wallpaper: Option<Vec<u8>>) -> anyhow::Result<Image> {
    let out_width = layout.width as usize;
    let out_height = layout.height as usize;
    let out_len = out_width
        .checked_mul(out_height)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| anyhow::anyhow!("window screenshot is too large"))?;
    let source_pixels = usize::try_from(image.width)
        .ok()
        .zip(usize::try_from(image.height).ok())
        .and_then(|(width, height)| width.checked_mul(height))
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| anyhow::anyhow!("window screenshot is too large"))?;
    anyhow::ensure!(
        image.rgba.len() == source_pixels,
        "window screenshot pixels don't match its size"
    );

    // The wallpaper is already rendered at the output's size, so it becomes
    // the canvas itself; without one the padding stays transparent.
    let mut out = match wallpaper {
        Some(rgba) if rgba.len() == out_len => rgba,
        _ => vec![0u8; out_len],
    };
    if layout.shadow {
        let mask = shadow_mask(&image, layout);
        composite_shadow(&mut out, &mask);
    }
    composite_window(&mut out, &image, layout);
    Ok(Image {
        width: layout.width,
        height: layout.height,
        rgba: out,
    })
}

/// A single-channel silhouette of the window, shifted down and blurred.
fn shadow_mask(image: &Image, layout: &Layout) -> Vec<u8> {
    let width = layout.width as usize;
    let height = layout.height as usize;
    let content = layout.content as usize;
    let image_width = image.width as usize;
    let image_height = image.height as usize;
    let mut mask = vec![0u8; width * height];
    let top = content as isize + layout.shadow_offset;
    for y in 0..image_height {
        let out_y = top + y as isize;
        if out_y < 0 || out_y >= height as isize {
            continue;
        }
        let source_row = y * image_width * 4;
        let dest_row = out_y as usize * width + content;
        for x in 0..image_width {
            let alpha = image.rgba[source_row + x * 4 + 3];
            if alpha != 0 {
                mask[dest_row + x] = alpha;
            }
        }
    }
    blur_mask(&mut mask, width, height, layout.blur_radius as usize);
    mask
}

/// Three box passes approximate a Gaussian closely enough for a shadow.
fn blur_mask(mask: &mut [u8], width: usize, height: usize, radius: usize) {
    if radius == 0 {
        return;
    }
    let longest = width.max(height);
    let mut line = vec![0u8; longest];
    let mut blurred = vec![0u8; longest];
    for _ in 0..3 {
        for row in mask.chunks_exact_mut(width) {
            line[..width].copy_from_slice(row);
            blur_line(&line[..width], row, radius);
        }
        for x in 0..width {
            for y in 0..height {
                line[y] = mask[y * width + x];
            }
            blur_line(&line[..height], &mut blurred[..height], radius);
            for y in 0..height {
                mask[y * width + x] = blurred[y];
            }
        }
    }
}

fn blur_line(source: &[u8], dest: &mut [u8], radius: usize) {
    let len = source.len();
    if len == 0 {
        return;
    }
    let window = radius.saturating_mul(2).saturating_add(1);
    let last = len as isize - 1;
    let mut sum: u32 = 0;
    for offset in -(radius as isize)..=(radius as isize) {
        sum += u32::from(source[offset.clamp(0, last) as usize]);
    }
    for (x, value) in dest.iter_mut().enumerate() {
        *value = ((sum + window as u32 / 2) / window as u32) as u8;
        let leaving = (x as isize - radius as isize).clamp(0, last) as usize;
        let entering = (x as isize + 1 + radius as isize).clamp(0, last) as usize;
        sum = sum - u32::from(source[leaving]) + u32::from(source[entering]);
    }
}

/// Draws the translucent black shadow over the backdrop, in place.
fn composite_shadow(out: &mut [u8], mask: &[u8]) {
    for (pixel, &coverage) in out.as_chunks_mut::<4>().0.iter_mut().zip(mask) {
        if coverage == 0 {
            continue;
        }
        let alpha = (u32::from(coverage) * SHADOW_OPACITY_PERCENT + 50) / 100;
        if alpha == 0 {
            continue;
        }
        let dest_alpha = u32::from(pixel[3]);
        let inverse = 255 - alpha;
        // Destination alpha after `source over`, scaled by 255.
        let out_alpha = alpha * 255 + dest_alpha * inverse;
        if out_alpha == 0 {
            continue;
        }
        for channel in &mut pixel[..3] {
            // The shadow's own colour is black, so only the destination
            // survives, weighted by how much of it the shadow leaves showing.
            let value = u32::from(*channel) * dest_alpha * inverse;
            *channel = ((value + out_alpha / 2) / out_alpha) as u8;
        }
        pixel[3] = ((out_alpha + 127) / 255) as u8;
    }
}

fn composite_window(out: &mut [u8], image: &Image, layout: &Layout) {
    let out_width = layout.width as usize;
    let content = layout.content as usize;
    let width = image.width as usize;
    for y in 0..image.height as usize {
        let source_start = y * width * 4;
        let dest_start = ((content + y) * out_width + content) * 4;
        blend_over(
            &mut out[dest_start..dest_start + width * 4],
            &image.rgba[source_start..source_start + width * 4],
        );
    }
}

/// Straight-alpha source-over, keeping transparent window pixels and their
/// colour bytes exactly as captured when there is nothing behind them.
fn blend_over(dest: &mut [u8], source: &[u8]) {
    for (pixel, incoming) in dest
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(source.as_chunks::<4>().0)
    {
        let source_alpha = u32::from(incoming[3]);
        if source_alpha == 0 {
            continue;
        }
        if source_alpha == 255 || pixel[3] == 0 {
            pixel.copy_from_slice(incoming);
            continue;
        }
        let dest_alpha = u32::from(pixel[3]);
        let inverse = 255 - source_alpha;
        let out_alpha = source_alpha * 255 + dest_alpha * inverse;
        if out_alpha == 0 {
            continue;
        }
        for (channel, incoming) in pixel[..3].iter_mut().zip(incoming) {
            let value = u32::from(*incoming) * source_alpha * 255
                + u32::from(*channel) * dest_alpha * inverse;
            *channel = ((value + out_alpha / 2) / out_alpha) as u8;
        }
        pixel[3] = ((out_alpha + 127) / 255) as u8;
    }
}

/// The display's wallpaper as output-sized straight-alpha RGBA, or `None`
/// (and a warning) when it can't be read. Never falls back to a screenshot
/// of the desktop.
fn wallpaper_rgba(display_id: u32, width: u32, height: u32) -> Option<Vec<u8>> {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    crate::macos_rune::on_main_thread(move || {
        let _ = sender.send(wallpaper_path(display_id));
    });
    let Ok(Some(path)) = receiver.recv_timeout(std::time::Duration::from_millis(500)) else {
        tracing::warn!(
            display_id,
            "no readable desktop wallpaper; leaving the screenshot background transparent"
        );
        return None;
    };
    let Some(bytes) = read_wallpaper(&path) else {
        tracing::warn!(
            display_id,
            "could not read the desktop wallpaper; leaving the screenshot background transparent"
        );
        return None;
    };
    let Some(rgba) = draw_wallpaper(&bytes, width, height) else {
        tracing::warn!(
            display_id,
            "could not draw the desktop wallpaper; leaving the screenshot background transparent"
        );
        return None;
    };
    Some(rgba)
}

/// The wallpaper URL AppKit reports for `display_id`, read on AppKit's main
/// thread. Only the image file's path is read; no screen contents are.
fn wallpaper_path(display_id: u32) -> Option<PathBuf> {
    objc2::rc::autoreleasepool(|_| {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSScreen, NSWorkspace};
        use objc2_foundation::{NSNumber, NSString};

        let marker = MainThreadMarker::new()?;
        let key = NSString::from_str("NSScreenNumber");
        for screen in NSScreen::screens(marker).iter() {
            let description = screen.deviceDescription();
            let Some(number) = description.objectForKey(&key) else {
                continue;
            };
            let Ok(number) = number.downcast::<NSNumber>() else {
                continue;
            };
            if number.unsignedIntValue() != display_id {
                continue;
            }
            let url = NSWorkspace::sharedWorkspace().desktopImageURLForScreen(&screen)?;
            let path = url.path()?;
            return Some(PathBuf::from(path.to_string()));
        }
        None
    })
}

fn read_wallpaper(path: &std::path::Path) -> Option<Vec<u8>> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_WALLPAPER_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

/// Draws the wallpaper scaled to cover `width`×`height` and centered, then
/// copies the bitmap's straight-alpha RGBA rows out. The canvas is bounded
/// before allocating.
fn draw_wallpaper(bytes: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let width = usize::try_from(width).ok()?;
    let height = usize::try_from(height).ok()?;
    let row_bytes = width.checked_mul(4)?;
    let length = row_bytes.checked_mul(height)?;
    if length == 0 || (width as u64) * (height as u64) > MAX_WALLPAPER_PIXELS {
        return None;
    }
    let mut out = vec![0u8; length];
    let drawn = objc2::rc::autoreleasepool(|_| -> Option<()> {
        use objc2::AnyThread;
        use objc2_app_kit::{
            NSBitmapFormat, NSBitmapImageRep, NSColorSpace, NSCompositingOperation,
            NSDeviceRGBColorSpace, NSGraphicsContext, NSImage, NSImageInterpolation,
        };
        use objc2_foundation::{NSData, NSPoint, NSRect, NSSize};

        let data = NSData::with_bytes(bytes);
        let image = NSImage::initWithData(NSImage::alloc(), &data)?;
        let source = image.size();
        if !source.width.is_finite()
            || !source.height.is_finite()
            || source.width <= 0.0
            || source.height <= 0.0
        {
            return None;
        }

        // SAFETY: AppKit owns the backing store (null planes). Four eight-bit
        // components per pixel fit exactly in each requested row.
        let rep = unsafe {
            NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                width as isize,
                height as isize,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                // The default premultiplied pixel format, which AppKit
                // definitely accepts; `unpremultiply` below makes it straight.
                NSBitmapFormat::empty(),
                row_bytes as isize,
                32,
            )
        }?;
        let rep = rep
            .bitmapImageRepByRetaggingWithColorSpace(&NSColorSpace::sRGBColorSpace())
            .unwrap_or(rep);

        let pixels = rep.bitmapData();
        let stride = usize::try_from(rep.bytesPerRow()).ok()?;
        if pixels.is_null() || stride < row_bytes {
            return None;
        }

        let previous = NSGraphicsContext::currentContext();
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
        NSGraphicsContext::setCurrentContext(Some(&context));
        context.setImageInterpolation(NSImageInterpolation::High);
        let canvas = (width as f64, height as f64);
        let cover = (canvas.0 / source.width).max(canvas.1 / source.height);
        let draw_width = source.width * cover;
        let draw_height = source.height * cover;
        image.drawInRect_fromRect_operation_fraction(
            NSRect::new(
                NSPoint::new(
                    (canvas.0 - draw_width) * 0.5,
                    (canvas.1 - draw_height) * 0.5,
                ),
                NSSize::new(draw_width, draw_height),
            ),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0)),
            NSCompositingOperation::Copy,
            1.0,
        );
        context.flushGraphics();
        NSGraphicsContext::setCurrentContext(previous.as_deref());

        for y in 0..height {
            // SAFETY: `rep` owns `height` readable rows of `stride` bytes;
            // `out` owns `height` writable rows of `row_bytes`.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    pixels.add(y * stride),
                    out.as_mut_ptr().add(y * row_bytes),
                    row_bytes,
                );
            }
        }
        unpremultiply(&mut out);
        Some(())
    });
    drawn.map(|()| out)
}

/// Turns premultiplied RGBA into straight alpha, rounding to the nearest
/// value (and clearing colour bytes hidden behind zero alpha).
fn unpremultiply(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel.fill(0);
        } else if alpha != 255 {
            for channel in &mut pixel[..3] {
                let value = (u32::from(*channel) * 255 + alpha / 2) / alpha;
                *channel = value.min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, color: [u8; 4]) -> Image {
        let rgba = color
            .iter()
            .copied()
            .cycle()
            .take((width * height * 4) as usize)
            .collect();
        Image {
            width,
            height,
            rgba,
        }
    }

    fn settings(padding: u32, shadow: bool, wallpaper: bool) -> ScreenshotSettings {
        ScreenshotSettings {
            window_padding: padding,
            window_shadow: shadow,
            window_wallpaper: wallpaper,
            ..ScreenshotSettings::default()
        }
    }

    #[test]
    fn defaults_leave_an_opaque_window_exactly_as_captured() {
        let original = image(8, 6, [10, 20, 30, 255]);
        let styled = style(original.clone(), 1, 2.0, &ScreenshotSettings::default()).unwrap();
        assert_eq!(styled, original);
    }

    #[test]
    fn screen_capture_premultiplied_pixels_become_straight_even_unstyled() {
        let mut original = image(2, 1, [0, 0, 0, 0]);
        // CGImageAlphaInfo.premultipliedLast: colour was scaled by 128/255.
        original.rgba[..4].copy_from_slice(&[100, 50, 25, 128]);
        // A fully transparent pixel keeps no hidden colour.
        original.rgba[4..8].copy_from_slice(&[7, 8, 9, 0]);

        let styled = style(original, 1, 2.0, &ScreenshotSettings::default()).unwrap();
        assert_eq!(&styled.rgba[..4], &[199, 100, 50, 128]);
        assert_eq!(&styled.rgba[4..8], &[0, 0, 0, 0]);
    }

    #[test]
    fn premultiplied_wallpaper_pixels_are_made_straight_too() {
        let mut rgba = vec![100, 50, 25, 128, 7, 8, 9, 0];
        unpremultiply(&mut rgba);
        assert_eq!(&rgba[..], &[199, 100, 50, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn padding_is_points_times_the_display_density() {
        let original = image(4, 3, [200, 10, 20, 255]);
        let settings = settings(10, false, false);

        let one_x = style(original.clone(), 1, 1.0, &settings).unwrap();
        assert_eq!((one_x.width, one_x.height), (24, 23));
        assert_eq!(&one_x.rgba[..4], &[0, 0, 0, 0], "the border is transparent");
        let window = (10 * one_x.width as usize + 10) * 4;
        assert_eq!(&one_x.rgba[window..window + 4], &original.rgba[..4]);

        // Retina pads by the same 10 points, so 20 pixels a side.
        let retina = style(original, 1, 2.0, &settings).unwrap();
        assert_eq!((retina.width, retina.height), (44, 43));
        let window = (20 * retina.width as usize + 20) * 4;
        assert_eq!(&retina.rgba[window..window + 4], &[200, 10, 20, 255]);
    }

    #[test]
    fn padding_clamps_to_128_points_and_bad_scales_fall_back_to_one() {
        let original = image(2, 2, [1, 2, 3, 255]);
        let huge = Layout::new(&original, 1.0, 999, false).unwrap();
        assert_eq!(huge.content, 128, "padding is clamped to 128 points");

        assert_eq!(
            Layout::new(&original, f64::NAN, 10, false).unwrap().content,
            10
        );
        assert_eq!(
            Layout::new(&original, f64::INFINITY, 10, false)
                .unwrap()
                .content,
            10
        );
        assert_eq!(
            Layout::new(&original, 10_000.0, 10, false).unwrap().content,
            40,
            "a bogus scale is bounded to 4x"
        );
    }

    #[test]
    fn padding_absorbs_the_shadow_when_it_is_large_enough() {
        let original = image(2, 2, [1, 2, 3, 255]);
        assert_eq!(Layout::new(&original, 1.0, 64, true).unwrap().content, 64);
        // A tight padding grows only enough for the 37 px shadow extent.
        assert_eq!(Layout::new(&original, 1.0, 4, true).unwrap().content, 37);
        // At 2x the shadow is measured in the same points, so 73 px.
        assert_eq!(Layout::new(&original, 2.0, 0, true).unwrap().content, 73);
    }

    #[test]
    fn a_shadow_gets_room_even_with_zero_padding() {
        let original = image(4, 4, [240, 240, 240, 255]);
        let styled = style(original.clone(), 1, 1.0, &settings(0, true, false)).unwrap();
        // 3 × 10 pt spread + 6 pt offset + 1 px, on every side.
        assert_eq!((styled.width, styled.height), (78, 78));
        let content = 37;
        let window = (content * styled.width as usize + content) * 4;
        assert_eq!(
            &styled.rgba[window..window + 4],
            &original.rgba[..4],
            "the window itself is untouched"
        );
        let below = ((content + 4 + 2) * styled.width as usize + content + 1) * 4;
        assert!(
            styled.rgba[below + 3] > 0,
            "the shadow falls below the window"
        );
        let corner = (77 * styled.width as usize + 77) * 4;
        assert_eq!(
            styled.rgba[corner + 3],
            0,
            "far corners stay clear for an image encoder"
        );
    }

    #[test]
    fn wallpaper_fills_the_canvas_behind_the_window() {
        let original = image(2, 2, [10, 20, 30, 255]);
        let layout = Layout::new(&original, 1.0, 4, false).unwrap();
        let wallpaper = [40, 50, 60, 255].repeat(layout.width as usize * layout.height as usize);
        let styled = compose(original.clone(), &layout, Some(wallpaper)).unwrap();

        assert_eq!(&styled.rgba[..4], &[40, 50, 60, 255]);
        let content = layout.content as usize;
        let window = (content * layout.width as usize + content) * 4;
        assert_eq!(&styled.rgba[window..window + 4], &original.rgba[..4]);
        assert!(
            styled
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255),
            "the wallpaper leaves no transparent border"
        );
    }

    #[test]
    fn transparent_window_pixels_show_the_wallpaper_behind_them() {
        let original = image(1, 1, [0, 0, 0, 0]);
        let layout = Layout::new(&original, 1.0, 1, false).unwrap();
        let wallpaper = [12, 34, 56, 255].repeat(layout.width as usize * layout.height as usize);
        let styled = compose(original, &layout, Some(wallpaper)).unwrap();

        let window =
            (layout.content as usize * layout.width as usize + layout.content as usize) * 4;
        assert_eq!(&styled.rgba[window..window + 4], &[12, 34, 56, 255]);
    }

    #[test]
    fn wallpaper_shows_through_a_transparent_pixel_at_zero_padding() {
        let original = image(1, 1, [0, 0, 0, 0]);
        let layout = Layout::new(&original, 1.0, 0, false).unwrap();
        assert_eq!(layout.content, 0);
        let styled = compose(original, &layout, Some(vec![5, 6, 7, 255])).unwrap();
        assert_eq!(&styled.rgba[..], &[5, 6, 7, 255]);
    }

    #[test]
    fn wallpaper_behind_the_shadow_is_darkened_not_covered() {
        // A window wide enough that the blur leaves a shadow core: a tiny
        // one blurs thin enough that its coverage rounds to no shadow.
        let original = image(40, 40, [255, 255, 255, 255]);
        let layout = Layout::new(&original, 1.0, 2, true).unwrap();
        let wallpaper = [80, 90, 100, 255].repeat(layout.width as usize * layout.height as usize);
        let styled = compose(original, &layout, Some(wallpaper)).unwrap();

        // The top-left is farther from the window than the shadow reaches.
        assert_eq!(&styled.rgba[..4], &[80, 90, 100, 255]);
        let content = layout.content as usize;
        let below = ((content + 40 + 2) * layout.width as usize + content + 1) * 4;
        assert!(
            styled.rgba[below] < 80 && styled.rgba[below + 3] == 255,
            "the shadow darkens the wallpaper and leaves it opaque"
        );
    }

    #[test]
    fn straight_alpha_window_pixels_and_clear_borders_survive_padding() {
        let mut original = image(2, 2, [0, 0, 0, 0]);
        // Premultiplied white-red at half alpha.
        original.rgba[..4].copy_from_slice(&[128, 0, 0, 128]);
        let styled = style(original, 1, 1.0, &settings(1, false, false)).unwrap();

        let content = 1;
        let window = (content * styled.width as usize + content) * 4;
        assert_eq!(
            &styled.rgba[window..window + 4],
            &[255, 0, 0, 128],
            "alpha is straight and unchanged"
        );
        assert_eq!(styled.rgba[3], 0, "the padding stays transparent");
    }

    #[test]
    fn oversized_or_empty_geometry_is_refused_before_allocating() {
        let small = image(2, 2, [0, 0, 0, 255]);
        assert!(Layout::new(&small, 1.0, 0, false).is_ok());

        let empty = Image {
            width: 0,
            height: 0,
            rgba: Vec::new(),
        };
        assert!(Layout::new(&empty, 1.0, 0, false).is_err());

        let overflowing = Image {
            width: u32::MAX,
            height: 2,
            rgba: Vec::new(),
        };
        assert!(Layout::new(&overflowing, 1.0, 0, false).is_err());

        let too_many_pixels = Image {
            width: 9_000,
            height: 7_000,
            rgba: Vec::new(),
        };
        assert!(Layout::new(&too_many_pixels, 1.0, 0, false).is_err());
    }
}
