//! Freezes the display a unified screenshot picker opens on, so the picker
//! shows the pixels a shot will save and the shot is cut from that same frame.
//!
//! The freeze is session-scoped: [`start`] captures one display off the main
//! thread for a picker session, [`take`] consumes the frozen frame a pick
//! needs, and [`cancel`] drops whatever a cancelled or superseded session
//! still holds. A window pick, a recording, and Annotate never take a frozen
//! frame, and a session that outlives its capture stores nothing stale.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::Duration;

use crate::capture_host::CaptureTarget;

/// One frozen display: the pixels ScreenCaptureKit took and the global frame
/// in points they cover.
pub(super) struct Pending {
    display_id: u32,
    frame: [f64; 4],
    image: mpsc::Receiver<anyhow::Result<rune::Pixels>>,
}

impl Pending {
    /// The capture worker can outlive the picker. Never wait on the event tap
    /// or substitute a live image if an early selection beats the frozen frame.
    pub(super) fn resolve(
        self,
        display: u32,
        bounds: [f64; 4],
        target: CaptureTarget,
    ) -> anyhow::Result<(capture_core::Image, f64)> {
        anyhow::ensure!(
            self.display_id == display && same_frame(self.frame, bounds),
            "display changed during selection"
        );
        let pixels = self.image.recv_timeout(Duration::from_secs(5))??;
        let rect = match target {
            CaptureTarget::Area { rect } => rect,
            CaptureTarget::Display { .. } => self.frame,
            _ => anyhow::bail!("unexpected frozen target"),
        };
        // Borrow the same buffer Rune displays. Only the selected rows are copied.
        pixels
            .with_rgba(|w, h, rgba| {
                let image = crop_pixels(w, h, rgba, self.frame, rect)?;
                Some((image, f64::from(w) / self.frame[2]))
            })
            .flatten()
            .ok_or_else(|| anyhow::anyhow!("invalid frozen selection"))
    }
}

struct Session {
    id: u64,
    token: u64,
    pending: Pending,
}

fn current() -> MutexGuard<'static, Option<Session>> {
    static SESSION: Mutex<Option<Session>> = Mutex::new(None);
    SESSION.lock().unwrap_or_else(|error| error.into_inner())
}

fn same_frame(a: [f64; 4], b: [f64; 4]) -> bool {
    a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// An obsolete capture loses its receiver when the display changes. The
/// token also fences a preview already queued on the main thread.
pub(super) fn start(
    id: u64,
    display_id: u32,
    frame: [f64; 4],
    ready: impl FnOnce(u64, u32, [f64; 4], rune::Pixels) + Send + 'static,
) -> u64 {
    static TOKEN: AtomicU64 = AtomicU64::new(1);
    let (send, image) = mpsc::sync_channel(1);
    let mut session = current();
    if let Some(previous) = session.as_ref()
        && previous.id == id
        && previous.pending.display_id == display_id
        && same_frame(previous.pending.frame, frame)
    {
        return previous.token;
    }
    let token = TOKEN.fetch_add(1, Ordering::Relaxed);
    *session = Some(Session {
        id,
        token,
        pending: Pending {
            display_id,
            frame,
            image,
        },
    });
    drop(session);
    let spawned = std::thread::Builder::new()
        .name("hex-screenshot-freeze".into())
        .spawn(move || {
            let result = capture_core::screenshot_with(
                &capture_core::Source::Display(display_id),
                &super::take::exclusions(),
                None,
                false,
            )
            .map(|image| rune::Pixels::from_rgba(image.width, image.height, image.rgba))
            .map_err(anyhow::Error::from);
            let preview = result.as_ref().ok().cloned();
            if send.send(result).is_ok()
                && let Some(pixels) = preview
            {
                ready(token, display_id, frame, pixels);
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start freezing the screenshot picker's display");
    }
    token
}

/// Move the frame to the worker. Never crop a 5K frame on the event tap.
pub(super) fn take(id: u64, target: CaptureTarget) -> Option<Pending> {
    if !matches!(
        target,
        CaptureTarget::Area { .. } | CaptureTarget::Display { .. }
    ) {
        return None;
    }
    current().take_if(|s| s.id == id).map(|s| s.pending)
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
    crop_pixels(image.width, image.height, &image.rgba, display_frame, rect)
}

fn crop_pixels(
    w: u32,
    h: u32,
    bytes: &[u8],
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
    if w == 0 || h == 0 || bytes.len() != (w as usize).checked_mul(h as usize)?.checked_mul(4)? {
        return None;
    }
    let (image_w, image_h) = (f64::from(w), f64::from(h));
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
    let stride = w as usize * 4;
    let row_len = (x1 - x0) as usize * 4;
    let mut rgba = Vec::with_capacity(row_len * (y1 - y0) as usize);
    for row in y0..y1 {
        let start = row as usize * stride + x0 as usize * 4;
        rgba.extend_from_slice(&bytes[start..start + row_len]);
    }
    Some(capture_core::Image {
        width: x1 - x0,
        height: y1 - y0,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_pick_uses_the_original_capture_and_never_recaptures_on_failure() {
        let frame = [0.0, 0.0, 4.0, 2.0];
        let target = CaptureTarget::Area {
            rect: [1.0, 0.0, 2.0, 2.0],
        };
        let (send, receiver) = mpsc::sync_channel(1);
        let pending = Pending {
            display_id: 7,
            frame,
            image: receiver,
        };
        let worker = std::thread::spawn(move || pending.resolve(7, frame, target));
        let original = image(8, 4);
        let expected = crop(&original, frame, [1.0, 0.0, 2.0, 2.0]).unwrap();
        send.send(Ok(rune::Pixels::from_rgba(8, 4, original.rgba)))
            .unwrap();
        assert_eq!(worker.join().unwrap().unwrap(), (expected, 2.0));
        for display in [7, 8] {
            let (send, image) = mpsc::sync_channel(1);
            send.send(Err(anyhow::anyhow!("capture failed"))).unwrap();
            assert!(
                Pending {
                    display_id: 7,
                    frame,
                    image
                }
                .resolve(display, frame, target)
                .is_err()
            );
        }
    }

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
