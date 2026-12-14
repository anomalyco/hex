//! Freezes the display a unified screenshot picker opens on, so the picker
//! shows the pixels a shot will save and the shot is cut from that same frame.
//!
//! The freeze is session-scoped: [`start`] captures one display off the main
//! thread for a picker session, [`take`] consumes the frozen frame a pick
//! needs, and [`cancel`] drops whatever a cancelled or superseded session
//! still holds. A window pick, a recording, and Annotate never take a frozen
//! frame, and a session that outlives its capture stores nothing stale.

use std::sync::{Mutex, MutexGuard};

use crate::capture_host::CaptureTarget;

/// One frozen display: the pixels ScreenCaptureKit took and the global frame
/// in points they cover.
pub(super) struct Frozen {
    pub(super) display_id: u32,
    pub(super) frame: [f64; 4],
    pub(super) image: capture_core::Image,
}

struct Session {
    id: u64,
    frozen: Option<Frozen>,
}

fn current() -> MutexGuard<'static, Option<Session>> {
    static SESSION: Mutex<Option<Session>> = Mutex::new(None);
    SESSION.lock().unwrap_or_else(|error| error.into_inner())
}

/// Starts freezing the display under `at` for picker session `id`. `ready`
/// runs on the capture thread once the display's pixels are in hand and the
/// session is still open, so the picker can show them.
///
/// Repeated calls for the same picker keep the original frame.
pub(super) fn start(id: u64, at: [f64; 2], ready: impl FnOnce(u32, rune::Pixels) + Send + 'static) {
    {
        let mut session = current();
        if session.as_ref().is_some_and(|s| s.id == id) {
            return;
        }
        *session = Some(Session { id, frozen: None });
    }
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-freeze".into())
        .spawn(move || {
            let Some(display) = display_at(at) else {
                cancel(id);
                return;
            };
            let source = capture_core::Source::Display(display.id);
            let image = match capture_core::screenshot_with(
                &source,
                &super::take::exclusions(),
                None,
                false,
            ) {
                Ok(image) => image,
                Err(error) => {
                    tracing::debug!(%error, "could not freeze the screenshot picker's display");
                    cancel(id);
                    return;
                }
            };
            let pixels = rune::Pixels::from_rgba(image.width, image.height, image.rgba.clone());
            let mut session = current();
            let Some(active) = session.as_mut().filter(|s| s.id == id) else {
                return;
            };
            active.frozen = Some(Frozen {
                display_id: display.id,
                frame: display.frame,
                image,
            });
            drop(session);
            ready(display.id, pixels);
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start freezing the screenshot picker's display");
        cancel(id);
    }
}

/// Move the frame to the worker. Never crop a 5K frame on the event tap.
pub(super) fn take(id: u64, target: CaptureTarget) -> Option<Frozen> {
    if !matches!(
        target,
        CaptureTarget::Area { .. } | CaptureTarget::Display { .. }
    ) {
        return None;
    }
    current().as_mut().filter(|s| s.id == id)?.frozen.take()
}

/// Releases everything session `id` froze, including frames a worker is still
/// capturing (their result is dropped instead of stored).
pub(super) fn cancel(id: u64) {
    let mut session = current();
    if session.as_ref().is_some_and(|s| s.id == id) {
        *session = None;
    }
}

/// `rect`, global points, cut from `image`, which covers `display_frame`,
/// also global points, as a pure pixel copy.
///
/// ScreenCaptureKit's own region capture samples at fractional `sourceRect`
/// coordinates and softens the result. Cutting a whole-display image here
/// instead keeps every saved pixel one of the frozen frame's own; the edges
/// land on the nearest whole pixel, so odd crop sizes are kept as they fall.
pub(super) fn crop(
    image: &capture_core::Image,
    display_frame: [f64; 4],
    rect: [f64; 4],
) -> Option<capture_core::Image> {
    let [dx, dy, dw, dh] = display_frame;
    let [x, y, width, height] = rect;
    if !display_frame.into_iter().chain(rect).all(f64::is_finite)
        || dw <= 0.0
        || dh <= 0.0
        || width <= 0.0
        || height <= 0.0
    {
        return None;
    }
    if image.width == 0
        || image.height == 0
        || image.rgba.len()
            != (image.width as usize)
                .checked_mul(image.height as usize)?
                .checked_mul(4)?
    {
        return None;
    }
    let (image_w, image_h) = (f64::from(image.width), f64::from(image.height));
    let sx = image_w / dw;
    let sy = image_h / dh;
    if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
        return None;
    }
    let edge = |v: f64, scale: f64, limit: f64| (v * scale).round().clamp(0.0, limit) as u32;
    let x0 = edge(x - dx, sx, image_w);
    let y0 = edge(y - dy, sy, image_h);
    let x1 = edge(x + width - dx, sx, image_w);
    let y1 = edge(y + height - dy, sy, image_h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let stride = image.width as usize * 4;
    let row_len = (x1 - x0) as usize * 4;
    let mut rgba = Vec::with_capacity(row_len * (y1 - y0) as usize);
    for row in y0..y1 {
        let start = row as usize * stride + x0 as usize * 4;
        rgba.extend_from_slice(&image.rgba[start..start + row_len]);
    }
    Some(capture_core::Image {
        width: x1 - x0,
        height: y1 - y0,
        rgba,
    })
}

fn display_at(at: [f64; 2]) -> Option<scrawl_capture::screens::Screen> {
    let displays = scrawl_capture::screens::displays();
    scrawl_capture::screens::index_at(&displays, at).map(|index| displays[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `width` × `height` pixels whose red and green channels name their
    /// column and row, so a cut's origin and size are both visible.
    fn image(width: u32, height: u32) -> capture_core::Image {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[x as u8, y as u8, (x + y) as u8, 255]);
            }
        }
        capture_core::Image {
            width,
            height,
            rgba,
        }
    }

    fn pixel(image: &capture_core::Image, x: u32, y: u32) -> [u8; 4] {
        let at = (y as usize * image.width as usize + x as usize) * 4;
        image.rgba[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn a_whole_display_crop_keeps_the_frozen_pixels() {
        let image = image(8, 4);
        assert_eq!(
            crop(&image, [0.0, 0.0, 4.0, 2.0], [0.0, 0.0, 4.0, 2.0]),
            Some(image.clone()),
            "2× display, whole frame: identity"
        );
        assert_eq!(
            crop(&image, [100.0, 50.0, 4.0, 2.0], [100.0, 50.0, 4.0, 2.0]),
            Some(image),
            "a display away from the origin still crops to itself"
        );
    }

    #[test]
    fn an_area_crop_takes_its_frozen_pixels_and_keeps_odd_sizes() {
        let image = image(8, 4);
        // At 2×, a one-point square from (1, 1) is pixels (2, 2)-(3, 3).
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [1.0, 1.0, 1.0, 1.0]).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(pixel(&cut, 0, 0), [2, 2, 4, 255]);
        // Fractional edges round to the nearest whole pixel; the width may
        // be odd when only one edge rounds outward.
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [1.1, 0.4, 1.3, 0.5]).unwrap();
        assert_eq!((cut.width, cut.height), (3, 1));
        assert_eq!(pixel(&cut, 0, 0), [2, 1, 3, 255]);
        assert_eq!(cut.rgba, image.rgba[40..52]);
    }

    #[test]
    fn a_crop_is_clipped_to_the_display_edges() {
        let image = image(8, 4);
        let cut = crop(&image, [0.0, 0.0, 4.0, 2.0], [-1.0, -1.0, 2.0, 2.0]).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(pixel(&cut, 0, 0), [0, 0, 0, 255]);
        assert_eq!(
            crop(&image, [0.0, 0.0, 4.0, 2.0], [5.0, 3.0, 1.0, 1.0]),
            None,
            "nothing of the area is on the display"
        );
    }

    #[test]
    fn a_crop_from_another_display_frame_uses_the_rects_global_points() {
        let image = image(8, 4);
        let cut = crop(&image, [100.0, 50.0, 4.0, 2.0], [101.0, 51.0, 1.0, 1.0]).unwrap();
        assert_eq!((cut.width, cut.height), (2, 2));
        assert_eq!(pixel(&cut, 0, 0), [2, 2, 4, 255]);
    }

    #[test]
    fn a_bad_frame_or_rect_never_panics_and_crops_nothing() {
        let image = image(8, 4);
        for (frame, rect) in [
            ([0.0, 0.0, 0.0, 2.0], [0.0, 0.0, 1.0, 1.0]),
            ([0.0, 0.0, 4.0, 2.0], [0.0, 0.0, 0.0, 1.0]),
            ([0.0, 0.0, f64::NAN, 2.0], [0.0, 0.0, 1.0, 1.0]),
            ([0.0, 0.0, 4.0, 2.0], [f64::INFINITY, 0.0, 1.0, 1.0]),
        ] {
            assert_eq!(crop(&image, frame, rect), None);
        }
        let broken = capture_core::Image {
            width: 8,
            height: 4,
            rgba: vec![0; 3],
        };
        assert_eq!(
            crop(&broken, [0.0, 0.0, 4.0, 2.0], [0.0, 0.0, 1.0, 1.0]),
            None
        );
    }
}
