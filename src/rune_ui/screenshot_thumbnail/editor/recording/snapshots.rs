//! Recording editor goldens. Use the real panel layout, menu placement and
//! timeline composition with deterministic, in-memory media and no player.
//! On macOS `HEX_RECORDING_SNAPS` writes review PNGs, never Linux baselines.

use std::sync::Arc;

use rune::Env;

use super::super::recording::shell::Action;
use super::super::recording::state::{AudioSource, EditState, Layers, Visibility};
use super::super::{Clip, Dest, Editor, SendList, Sessions, Shot, view};
use crate::rune_ui::offscreen;

const STEM: &str = "Hex Recording 2026-12-18 at 16.19.04";
const PIXELS: [u32; 2] = [880, 462];
const DURATION: u64 = 4_500_000;
const FPS: u32 = 60;

/// Keep the poster and thumbnails alive across both themes. Each poster is
/// ordinary opaque video data. Pixel values here describe the source frames.
fn frames() -> Vec<(u64, Shot)> {
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/packaging/linux/icons/hicolor/128x128/apps/anomaly.hex.png"
    ));
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().unwrap();
    let mut logo = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut logo).unwrap();
    assert_eq!(info.color_type, png::ColorType::Rgba);
    let [width, height] = PIXELS;
    // Include seven adjacent source frames around the trim's midpoint.
    let mut indices: Vec<_> = (0..270)
        .step_by(30)
        .chain(132..=138)
        .chain([175, 269])
        .collect();
    indices.sort_unstable();
    indices
        .into_iter()
        .map(|frame: u64| {
            let mut rgba = Vec::with_capacity((width * height * 4) as usize);
            let cx = width / 2;
            let cy = height / 2;
            let radius = (frame * 2) as u32;
            for y in 0..height {
                for x in 0..width {
                    let distance = x.abs_diff(cx) + y.abs_diff(cy);
                    let shade = 10 + (500 - distance.min(500)) / 36;
                    let mut rgb = [shade as u8; 3];
                    if distance.abs_diff(radius) < 3 && (x + y / 2) % 37 < 24 {
                        rgb = [210; 3];
                    }
                    let u = x + info.width / 2;
                    let v = y + info.height / 2;
                    if (cx..cx + info.width).contains(&u) && (cy..cy + info.height).contains(&v) {
                        let i = ((v - cy) * info.width + u - cx) as usize * 4;
                        let a = u32::from(logo[i + 3]);
                        for c in 0..3 {
                            rgb[c] = ((u32::from(logo[i + c]) * a + shade * (255 - a)) / 255) as u8;
                        }
                    }
                    rgba.extend(rgb);
                    rgba.push(255);
                }
            }
            let image = cache.rgba(width, height, rgba.clone());
            assert_eq!(image.wait().unwrap(), PIXELS);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while image.pixels().size() == (0, 0) {
                assert!(
                    std::time::Instant::now() < deadline,
                    "poster upload timed out"
                );
                std::thread::yield_now();
            }
            (
                frame * 1000 / u64::from(FPS),
                Shot {
                    image,
                    rgba: Arc::new(rgba),
                    size: PIXELS,
                    scale: 1.0,
                },
            )
        })
        .collect()
}

fn peaks(lane: usize) -> Vec<f32> {
    (0usize..300)
        .map(|i| {
            let t = (i + 11 * lane) % 47;
            let envelope = 23 - t.abs_diff(23);
            let detail = 40 + (i * 31 + lane * 7) % 60;
            if lane == 0 && !(18..=255).contains(&i) {
                0.0
            } else {
                (envelope * detail) as f32 / 2300.0
            }
        })
        .collect()
}

fn destinations() -> SendList {
    let items = [
        ("Hex editor", "hex"),
        ("Fix the picker crosshair", "hex"),
        ("Review audio levels", "hex"),
        ("Timeline interactions", "design"),
        ("Release notes", "desktop"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, folder))| Dest {
        session: format!("fixture-{i}"),
        name: name.into(),
        folder: Some(folder.into()),
    })
    .collect();
    SendList {
        sessions: Sessions::Ready(items),
        selected: 0,
        query: String::new(),
    }
}

fn fixture(scene: &str, frames: &[(u64, Shot)]) -> Editor {
    let mut edit = EditState::new(STEM, DURATION, vec![], FPS, Some(AudioSource::Mixed));
    if scene == "layers" {
        edit.layers = Layers::new(Some(Visibility {
            camera: false,
            drawing: true,
            clicks: true,
            shortcuts: true,
        }));
    }
    if matches!(scene, "audio" | "export") {
        edit.set_audio_gain(AudioSource::Mic, 85);
        edit.set_audio_gain(AudioSource::System, 45);
    }
    if matches!(scene, "trimmed" | "trimmed-hover" | "precision") {
        edit.set_trim_us(900_000, 3_600_000);
        edit.seek_us(2_250_000);
    }
    edit.set_precision(scene == "precision");
    let frames = frames
        .iter()
        .map(|(ms, shot)| {
            (
                *ms,
                Shot {
                    image: shot.image.clone(),
                    rgba: shot.rgba.clone(),
                    size: shot.size,
                    scale: shot.scale,
                },
            )
        })
        .collect();
    let mut clip = Clip::new(
        format!("{STEM}.mp4").into(),
        DURATION / 1000,
        frames,
        vec![],
    );
    clip.pixels = PIXELS;
    clip.bytes = 1_230_000;
    let open = match scene {
        "audio" => Some(Action::Audio),
        "layers" | "baked-only" => Some(Action::Layers),
        "shortcuts" => Some(Action::Shortcuts),
        "send-to" => Some(Action::Send),
        "export" => Some(Action::Export),
        _ => None,
    };
    let hover = (scene == "trimmed-hover").then_some(2_916_667);
    // Native panel sizing reserves 16 pt per edge. Pick screen sizes
    // that yield the frozen reference's preview and timeline dimensions.
    let screen = match scene {
        "narrow" => [389.0, 548.0],
        "precision" => [1024.0, 784.5],
        _ => [1024.0, 679.0],
    };
    let mut editor = Editor {
        clip: Some(clip),
        screen,
        on: true,
        send: (scene == "send-to").then(destinations),
        ..Editor::default()
    };
    editor.set_recording_fixture(edit, FPS, std::array::from_fn(peaks), open, hover);
    editor
}

// A missing panel or an unexpected fallback must fail even on the first
// render, before there is a golden to compare against.
fn verify(rt: &rune::Runtime<Editor>, scene: &str) {
    let rect = |key: &str| {
        rt.presented(key)
            .unwrap_or_else(|| panic!("{scene}: missing {key}"))
            .0
    };
    let (width, height) = match scene {
        "narrow" => (357.0, 515.125),
        "precision" => (920.0, 752.46875),
        _ => (920.0, 647.0),
    };
    let [_, _, w, h] = rect("recording-shell");
    assert!(
        (w - width).abs() < 1.0 && (h - height).abs() < 1.0,
        "{scene}: {w} × {h}"
    );
    let [_, _, w, h] = rect("recording-preview");
    let preview_h = if scene == "narrow" { 181.125 } else { 343.0 };
    assert!((w - (width - 12.0)).abs() < 1.0 && (h - preview_h).abs() < 1.0);
    if scene == "default" {
        assert!(rt.presented("recording-reset").is_none());
    }
    assert!(
        rt.presented("recording-close").is_none(),
        "{scene}: native window controls own closing"
    );
    let [_, _, w, h] = rect("recording-precision");
    assert_eq!([w, h], [32.0, 32.0]);
    let [_, _, w, h] = rect("recording-timeline");
    assert!((w - (width - 12.0)).abs() < 1.0 && (h - 164.0).abs() < 1.0);
    let key = match scene {
        "audio" => "recording-audio",
        "layers" | "baked-only" => "recording-layers",
        "shortcuts" => "recording-shortcuts",
        "export" => "recording-export",
        "send-to" => "recording-send",
        "rename" => "recording-name-edit",
        "precision" => "recording-frame-3",
        "trimmed" | "trimmed-hover" => "recording-reset",
        _ => "recording-name",
    };
    rect(key);
}

#[test]
fn recording_v15_goldens() {
    #[cfg(target_os = "macos")]
    let folder = {
        let Some(path) = std::env::var_os("HEX_RECORDING_SNAPS").filter(|s| !s.is_empty()) else {
            return;
        };
        let path = std::path::PathBuf::from(path);
        std::fs::create_dir_all(&path).unwrap();
        assert!(
            !path.canonicalize().unwrap().starts_with(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/golden")
                    .canonicalize()
                    .unwrap()
            ),
            "Mac review PNGs must stay outside tests/golden"
        );
        path
    };
    #[cfg(target_os = "linux")]
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    #[cfg(target_os = "linux")]
    let mut misses = Vec::new();
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping recording editor goldens: no GPU adapter");
        return;
    };
    let frames = frames();
    for scene in [
        "default",
        "trimmed",
        "trimmed-hover",
        "precision",
        "audio",
        "layers",
        "baked-only",
        "shortcuts",
        "export",
        "send-to",
        "rename",
        "narrow",
    ] {
        for dark in [false, true] {
            let editor = fixture(scene, &frames);
            let [w, h] = editor.screen;
            let env = Env {
                system_dark: dark,
                scale: 2.0,
            };
            let text = rune::text::TextSystem::new(
                rune_theme_opencode::FONTS,
                rune_theme_opencode::FAMILIES,
            );
            let (width, height) = (
                (w * env.scale).round() as u32,
                (h * env.scale).round() as u32,
            );
            let mut rt = offscreen::runtime(editor, view::view, (w, h), env, text);
            rt.set_chrome_insets(rune::ChromeInsets::default());
            if scene == "rename" {
                rt.click("recording-name");
                assert!(rt.state.recording.as_ref().unwrap().rename.editing());
            }
            let pixels = offscreen::draw(&gpu, &mut rt, width, height);
            verify(&rt, scene);
            let theme = if dark { "dark" } else { "light" };
            let name = format!("recording-v15-{scene}-{theme}");
            let path = folder.join(format!("{name}.png"));
            #[cfg(target_os = "macos")]
            rune::render::write_png(&path, width, height, &pixels).unwrap();
            #[cfg(target_os = "linux")]
            if let Err(miss) = offscreen::compare_golden(&name, &path, width, height, &pixels) {
                misses.push(miss);
            }
        }
    }
    #[cfg(target_os = "linux")]
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}
