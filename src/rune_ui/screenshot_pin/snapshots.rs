//! Offscreen review of the actual pin view, without opening a native panel.

use super::*;
use crate::rune_ui::offscreen;
use rune::render::{Gpu, write_png};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 600;

fn synthetic_still() -> Image {
    // A synthetic chart on a shaded field. Asymmetric bars make cropping,
    // orientation and stretching easy to spot in the rendered pin.
    let bars = [80, 120, 100, 180, 150, 230, 200, 270];
    let mut rgba = Vec::with_capacity((WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let color = if (160..800).contains(&x) && (100..500).contains(&y) {
                let column = (x - 160) / 80;
                if (20..60).contains(&((x - 160) % 80))
                    && (460 - bars[column as usize]..460).contains(&y)
                {
                    [36, 104, 117, 255]
                } else {
                    [240, 243, 238, 255]
                }
            } else {
                [40 + (x / 10) as u8, 90 + (y / 6) as u8, 170, 255]
            };
            rgba.extend(color);
        }
    }
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(WIDTH, HEIGHT, rgba);
    assert_eq!(image.wait().unwrap(), [WIDTH, HEIGHT]);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while image.pixels().size() != (WIDTH, HEIGHT) {
        assert!(
            std::time::Instant::now() < deadline,
            "pin pixels unavailable"
        );
        std::thread::yield_now();
    }
    image
}

#[test]
fn pinned_screenshot_snapshots() {
    let Some(folder) = std::env::var_os("HEX_SCREENSHOT_PIN_SNAPS").filter(|p| !p.is_empty())
    else {
        return;
    };
    let folder = PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let gpu = Gpu::try_new(Gpu::instance(), None).expect("pin snapshots require a GPU adapter");
    let image = synthetic_still();
    let size = (WIDTH as f32 / 2., HEIGHT as f32 / 2.);
    for (theme, dark) in [("light", false), ("dark", true)] {
        let pin = Pin {
            image: image.clone(),
            history: None,
            frame: [0., 0., size.0.into(), size.1.into()],
            handle: None,
            observer: None,
            hovered: false,
            focused: false,
            drag: None,
        };
        let text =
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES);
        let mut rt = offscreen::runtime(pin, view, size, rune::Env::new(dark, 2.), text);
        rt.frame(0.);
        rt.pointer_move(-1., -1.);
        for (state, hover) in [("rest", false), ("hover", true)] {
            if hover {
                rt.pointer_move(size.0 / 2., size.1 / 2.);
            }
            rt.frame(0.);
            let pixels = offscreen::draw(&gpu, &mut rt, WIDTH, HEIGHT);
            assert_eq!(rt.state.hovered, hover);
            let elements = rt.elements();
            for key in ["pin-close", "pin-resize"] {
                let visible = elements.iter().any(|e| {
                    !e.exiting && e.key.as_deref().and_then(|k| k.split('#').next()) == Some(key)
                });
                assert_eq!(visible, hover, "{theme} {state}: {key}");
            }
            let path = folder.join(format!("screenshot-pin-{state}-{theme}.png"));
            write_png(&path, WIDTH, HEIGHT, &pixels).unwrap();
        }
    }
}
