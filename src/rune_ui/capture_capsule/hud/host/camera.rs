//! Camera pixels stay in the excluded HUD. No separate window, input region,
//! image cache, or recording decisions.
use rune::{El, Pixels, SurfaceFit, el};
use scrawl_capture::hud_fx::DEFAULT_CAMERA_TOP_PT;

use super::super::contract::HudCameraFrame;
use super::{HudSnapshot, Paint};

const INSET: f64 = 12.0;
const STROKE: f32 = 2.0;

struct Geometry {
    rect: [f32; 4],
    radius: f32,
}

// HudFxRenderer.cameraGeometry before output scaling. Use CGFloat precision
// through floor/round, including at integral width and height thresholds.
fn geometry(hud: &HudSnapshot) -> Option<Geometry> {
    let [x, y, w, h] = hud.selection.frame;
    let [dx, dy, ..] = hud.selection.display.frame;
    if ![x, y, w, h, dx, dy].iter().all(|v| v.is_finite()) {
        return None;
    }
    let n = 84.0_f64
        .min(0.18 * f64::from(w))
        .min(0.22 * f64::from(h))
        .min(f64::from(h) - DEFAULT_CAMERA_TOP_PT - INSET)
        .floor();
    if n < 24.0 {
        return None;
    }
    let width = match hud.camera_frame {
        HudCameraFrame::Portrait => (0.72 * n).round(),
        HudCameraFrame::Circle | HudCameraFrame::Square => n,
    };
    let radius = if hud.camera_frame == HudCameraFrame::Circle {
        n / 2.0
    } else {
        width * 0.18
    };
    Some(Geometry {
        rect: [
            x - dx + INSET as f32,
            y - dy + h - INSET as f32 - n as f32,
            width as f32,
            n as f32,
        ],
        radius: radius as f32,
    })
}

/// The camera preview rect in display-local points while the camera is on.
pub(in super::super) fn preview_rect(hud: &HudSnapshot) -> Option<[f32; 4]> {
    hud.devices
        .camera_on
        .then(|| geometry(hud).map(|g| g.rect))
        .flatten()
}

#[derive(Default)]
pub(super) struct Preview {
    pixels: Pixels,
    #[cfg(all(target_os = "macos", hex_capture))]
    stamp: Option<(u64, u64, u64)>,
}

impl Preview {
    pub(super) fn clear(&mut self) -> bool {
        #[cfg(all(target_os = "macos", hex_capture))]
        {
            self.stamp = None;
        }
        if self.pixels.size() == (0, 0) {
            return false;
        }
        // Clear any clones still held by Rune's previous frame, too.
        self.pixels.set(0, 0, Vec::new());
        true
    }

    pub(super) fn view(&self, root: El, p: Paint, hud: &HudSnapshot) -> El {
        if !hud.devices.camera_on || self.pixels.size() == (0, 0) {
            return root;
        }
        let Some(Geometry {
            rect: [x, y, w, h],
            radius,
        }) = geometry(hud)
        else {
            return root;
        };
        // Rune clips the centered aspect-fill pixels to the element radius.
        // Its border is inside, so expand the ring by half the CG stroke.
        let half = STROKE / 2.0;
        root.child(
            el().key("hud-camera-preview")
                .absolute(x, y)
                .size(w, h)
                .radius(radius)
                .shadow(4.0, 10.0, p.k.c.black.alpha(0.35))
                .fill(p.k.c.layer_02)
                .pixels_fit(&self.pixels, SurfaceFit::Fill)
                .child(
                    el().absolute(-half, -half)
                        .size(w + STROKE, h + STROKE)
                        .radius(radius + half)
                        .border(STROKE, p.k.c.bg_base),
                ),
        )
    }
}

#[cfg(all(target_os = "macos", hex_capture))]
mod native {
    use std::io::Cursor;
    use std::time::Duration;

    use image::{DynamicImage, ImageDecoder, codecs::jpeg::JpegDecoder};
    use scrawl_capture::capture::hud_camera::{
        CameraPreviewFrame, PREVIEW_MAX_EDGE, PREVIEW_MIN_INTERVAL_NS,
    };

    use super::super::{Scene, Tx};
    use super::{Preview, geometry};

    // Stop showing a frozen frame even if the worker stalls before disconnect.
    const MAX_AGE_NS: u64 = 1_000_000_000;

    impl Preview {
        pub(in super::super) fn poll(&mut self, scene: &Scene, now: u64, tx: &mut Tx) -> bool {
            let hud = &scene.hud;
            if !hud.devices.camera_on || geometry(hud).is_none() {
                return self.clear();
            }
            tx.wake_after(Duration::from_nanos(PREVIEW_MIN_INTERVAL_NS));
            let frame = crate::screenshots::hud::camera_frame(hud.session_id, scene.generation);
            self.update(scene, now, frame)
        }

        fn update(&mut self, scene: &Scene, now: u64, frame: Option<CameraPreviewFrame>) -> bool {
            // A new sample can arrive between reading the clock and the slot.
            let Some(frame) = frame.filter(|f| {
                now.saturating_sub(f.host_ns) < MAX_AGE_NS
                    && f.host_ns.saturating_sub(now) <= PREVIEW_MIN_INTERVAL_NS
            }) else {
                return self.clear();
            };
            let stamp = (scene.hud.session_id, scene.generation, frame.host_ns);
            if self.stamp.is_some_and(|(session, generation, time)| {
                (session, generation) == (stamp.0, stamp.1) && time >= frame.host_ns
            }) {
                return false;
            }
            let Some(rgba) = decode(&frame) else {
                let dirty = self.clear();
                self.stamp = Some(stamp);
                return dirty;
            };
            self.stamp = Some(stamp);
            let appeared = self.pixels.size() == (0, 0);
            // Streaming Pixels wakes the renderer itself on subsequent frames.
            self.pixels.set(frame.width, frame.height, rgba);
            appeared
        }
    }

    fn decode(frame: &CameraPreviewFrame) -> Option<Vec<u8>> {
        if frame.width.max(frame.height) > PREVIEW_MAX_EDGE {
            return None;
        }
        let decoder = JpegDecoder::new(Cursor::new(frame.jpeg())).ok()?;
        // Check the JPEG header before allocating the decoded image.
        if decoder.dimensions() != (frame.width, frame.height) {
            return None;
        }
        Some(
            DynamicImage::from_decoder(decoder)
                .ok()?
                .into_rgba8()
                .into_raw(),
        )
    }

    #[test]
    fn jpeg_is_bounded_decoded_once_and_expires() {
        use std::sync::Arc;

        let scene = Scene::new(super::super::tests::snapshot(), 7, Arc::from([]));
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, 90)
            .encode(&[128; 12], 2, 2, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        let mut preview = Preview::default();
        let frame = CameraPreviewFrame::new(10, 2, 2, jpeg.clone());
        assert!(preview.update(&scene, 10, frame.clone()));
        assert_eq!(preview.pixels.size(), (2, 2));
        let signature = preview.pixels.signature();
        assert!(!preview.update(&scene, 11, frame));
        assert_eq!(preview.pixels.signature(), signature);
        assert!(!preview.update(&scene, 11, CameraPreviewFrame::new(9, 2, 2, vec![0])));
        assert_eq!(preview.pixels.signature(), signature);
        let mismatch = CameraPreviewFrame::new(12, 1, 2, jpeg.clone());
        assert!(preview.update(&scene, 12, mismatch));
        assert_eq!(preview.pixels.size(), (0, 0));
        assert!(!preview.update(&scene, 13, CameraPreviewFrame::new(13, 2, 2, vec![0])));
        let oversized = CameraPreviewFrame::new(14, PREVIEW_MAX_EDGE + 1, 2, jpeg.clone());
        assert!(!preview.update(&scene, 14, oversized));
        assert!(preview.update(&scene, 15, CameraPreviewFrame::new(15, 2, 2, jpeg.clone())));
        assert!(preview.update(&scene, 16, None));
        assert_eq!(preview.pixels.size(), (0, 0));
        let frame = CameraPreviewFrame::new(17, 2, 2, jpeg);
        assert!(preview.update(&scene, 17, frame.clone()));
        assert!(preview.update(&scene, 17 + MAX_AGE_NS, frame));
        assert_eq!(preview.pixels.size(), (0, 0));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Host, HudPhase, Scene, tests::snapshot, view};
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::Arc;

    fn fixture(phase: HudPhase, frame: HudCameraFrame) -> Runtime<Host> {
        let mut hud = snapshot();
        hud.phase = phase;
        hud.camera_frame = frame;
        hud.devices.camera_on = true;
        hud.devices.camera = "fixture".into();
        let host = Host::fixture(hud, 100);
        // A centered red square with green wings. A stretched or off-center
        // crop shows green inside the preview.
        let rgba = (0..128 * 64)
            .flat_map(|i| {
                if (32..96).contains(&(i % 128)) {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 255]
                }
            })
            .collect();
        host.camera.pixels.set(128, 64, rgba);
        let mut rt = Runtime::new(host, view, (960.0, 700.0), Env::new(false, 1.0));
        rt.frame(0.0);
        rt
    }

    #[test]
    fn preview_is_passive_and_drops_pixels_on_generation_change_or_hide() {
        for phase in [HudPhase::Setup, HudPhase::Recording] {
            let mut rt = fixture(phase, HudCameraFrame::Portrait);
            let elements = rt.elements();
            let preview = elements
                .iter()
                .find(|e| e.key.as_deref() == Some("hud-camera-preview"))
                .unwrap();
            assert_eq!(preview.rect, [112.0, 322.0, 48.0, 66.0]);
            assert!(!preview.focusable);
            if phase == HudPhase::Recording {
                assert!(
                    !rt.hit_regions().iter().any(|&[l, t, r, b]| {
                        l <= 136.0 && r > 136.0 && t <= 355.0 && b > 355.0
                    })
                );
            }
            let pixels = rt.state.camera.pixels.clone();
            rt.update(|host, tx| {
                let hud = (*host.scene.as_ref().unwrap().hud).clone();
                host.apply(Some(Scene::new(hud, 1, Arc::from([]))), tx);
            });
            rt.frame(0.0);
            assert_eq!(pixels.size(), (0, 0));
            assert!(rt.find("hud-camera-preview").is_none());
            pixels.set(1, 1, vec![255; 4]);
            rt.update(|host, tx| host.hide(tx));
            assert_eq!(pixels.size(), (0, 0));
        }
    }

    #[test]
    fn camera_render_clips_centered_pixels_to_each_mask() {
        use crate::rune_ui::offscreen;
        use rune::render::Gpu;

        let Ok(gpu) = Gpu::try_new(Gpu::instance(), None) else {
            assert!(std::env::var_os("HEX_REQUIRE_GPU").is_none());
            return;
        };
        for frame in HudCameraFrame::ALL {
            let mut rt = fixture(HudPhase::Recording, frame);
            let rgba = offscreen::draw(&gpu, &mut rt, 960, 700);
            let red = |x: usize, y: usize| {
                let offset = ((322 + y) * 960 + 112 + x) * 4;
                rgba[offset] > 230 && rgba[offset + 1] < 25
            };
            assert!(red(4, 33) && red(33, 33));
            assert!(!red(0, 0));
            assert_eq!(red(6, 6), frame != HudCameraFrame::Circle);
            assert_eq!(red(60, 33), frame != HudCameraFrame::Portrait);
        }
    }

    #[test]
    fn geometry_matches_bake_in_display_local_points() {
        let mut hud = snapshot();
        let circle = geometry(&hud).unwrap();
        assert_eq!(circle.rect, [112.0, 322.0, 66.0, 66.0]);
        assert_eq!(circle.radius, 33.0);
        hud.camera_frame = HudCameraFrame::Square;
        let square = geometry(&hud).unwrap();
        assert_eq!(square.rect, circle.rect);
        assert_eq!(square.radius, 11.88);
        hud.camera_frame = HudCameraFrame::Portrait;
        let portrait = geometry(&hud).unwrap();
        assert_eq!(portrait.rect, [112.0, 322.0, 48.0, 66.0]);
        assert_eq!(portrait.radius, 8.64);
        hud.selection.frame = hud.selection.display.frame;
        assert_eq!(geometry(&hud).unwrap().rect, [12.0, 604.0, 60.0, 84.0]);
        hud.selection.frame = [-960.0, 100.0, 134.0, 110.0];
        assert_eq!(geometry(&hud).unwrap().rect, [12.0, 74.0, 17.0, 24.0]);
        for (w, h) in [(133.0, 110.0), (134.0, 109.0), (f32::NAN, 200.0)] {
            hud.selection.frame = [0.0, 0.0, w, h];
            assert!(geometry(&hud).is_none());
        }
    }
}
