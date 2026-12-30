//! Golden, frame and snapshot renders of the still editor.

use std::path::PathBuf;

use super::super::*;
use super::{WORDS, ink, shot, text_ink};

/// The editor over a 960 × 640 display: a 1440 × 900 shot at 2× with an
/// arrow, a box, text, and a crop, then with the Send to… list open, then
/// with words said over it while a dictation still records, then a tiny
/// 60 × 30 crop grown to twice its points, a one-pixel strip, and step
/// markers with their Lab on, against
/// `tests/golden/screenshot-editor-*.png`. `HEX_UPDATE_GOLDENS=1` rewrites
/// them and `HEX_GOLDEN_RENDERS` also writes them there. Without a GPU
/// adapter it skips. Checked on Linux only, like every golden.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "goldens are checked on Linux")]
fn editor_goldens() {
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping screenshot editor golden: no GPU adapter");
        return;
    };
    const SCREEN: [f32; 2] = [960.0, 640.0];
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut misses = Vec::new();
    for (name, send, words, trim) in [
        ("marks", false, false, false),
        ("legacy", false, false, false),
        ("send", true, false, false),
        ("words", false, true, false),
        ("trim", false, false, true),
        ("failed", false, false, false),
        ("small", false, false, false),
        ("strip", false, false, false),
        ("steps", false, false, false),
    ] {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let legacy = name == "legacy";
            let name = format!("screenshot-editor-{name}-{theme}");
            let mut editor = Editor::still(shot([1440, 900], 2.0), SCREEN);
            editor.v11_override = Some(!legacy);
            editor.pick(Tool::Arrow);
            let style = |tool| match tool {
                _ if legacy => Style::legacy(tool),
                Tool::Text => Style::text(),
                _ => Style::default(),
            };
            editor.marks = vec![
                ink(
                    Tool::Box,
                    [[300.0, 260.0], [760.0, 520.0]],
                    style(Tool::Box),
                ),
                ink(
                    Tool::Arrow,
                    [[1080.0, 770.0], [790.0, 540.0]],
                    style(Tool::Arrow),
                ),
                text_ink([1096.0, 750.0], "Too tight", style(Tool::Text)),
                // A solid block over the shot's white window, where the
                // fill has to read against what it hides.
                ink(
                    Tool::Redact,
                    [[380.0, 590.0], [700.0, 650.0]],
                    style(Tool::Redact),
                ),
            ];
            // With an editing tool selected, the applied crop is the visible
            // viewport; Crop itself below keeps the full shot and its outline.
            editor.crop = Some([160.0, 120.0, 1180.0, 720.0]);
            if trim {
                editor.marks.clear();
                editor.crop = None;
                let mut recording = super::clip();
                recording.drag(clip::Handle::Start, 2_000);
                recording.drag(clip::Handle::End, 9_000);
                editor.clip = Some(recording);
            }
            if name.starts_with("screenshot-editor-failed") {
                editor.note = Some((tr("Couldn't draw your marks").into(), 0.0));
                editor.failed = Some(Out::Copy);
            }
            // A 60 × 30 crop at 2× shows upscaled to 60 × 30 points, with a
            // crop, so a tiny shot still reads and takes marks.
            if name.starts_with("screenshot-editor-small") {
                editor = Editor::still(shot([60, 30], 2.0), SCREEN);
                editor.pick(Tool::Crop);
                editor.crop = Some([6.0, 3.0, 48.0, 24.0]);
            }
            // Fitting the width would round the strip's height to zero.
            if name.starts_with("screenshot-editor-strip") {
                editor = Editor::still(shot([4096, 1], 2.0), SCREEN);
            } else if !trim {
                // One step of history, as drawing the marks leaves it: Undo
                // lights and Redo stays grey.
                let before = editor.snapshot();
                editor.push_undo(before);
            }
            // Labs › Numbered step markers: its tool and first number, small,
            // large and multi-digit markers, on light and dark fills.
            if name.starts_with("screenshot-editor-steps") {
                editor.marks.clear();
                editor.steps_override = true;
                editor.pick(Tool::Step);
                editor.set_first_step(8);
                for (at, size, color) in [
                    ([320.0, 240.0], 24, [0xed, 0x38, 0x38]),
                    ([560.0, 240.0], 48, [0xff, 0xdc, 0x00]),
                    ([860.0, 240.0], 48, [0x24, 0x77, 0xed]),
                    ([1120.0, 240.0], 14, [0x17, 0x17, 0x17]),
                ] {
                    editor.set_style(Style {
                        size,
                        color,
                        ..Style::text()
                    });
                    editor.select_mark(None);
                    let mark = editor.next_step(at);
                    editor.commit_mark(mark);
                    editor.select_mark(None);
                }
            }
            if words {
                editor.words = WORDS.into();
                editor.listen = Listen::Recording;
            }
            if send {
                editor.send = Some(SendList {
                    query: "hex".into(),
                    sessions: Sessions::Ready(vec![
                        Dest {
                            session: "ses_a".into(),
                            name: "Hex editor".into(),
                            folder: Some("hex".into()),
                        },
                        Dest {
                            session: "ses_b".into(),
                            name: "Fix the picker crosshair".into(),
                            folder: Some("hex".into()),
                        },
                    ]),
                    selected: 0,
                });
            }
            let mut rt = crate::rune_ui::offscreen::runtime(
                editor,
                view::view,
                (SCREEN[0], SCREEN[1]),
                rune::Env {
                    system_dark: dark,
                    scale: 2.0,
                },
                rune::text::TextSystem::new(
                    rune_theme_opencode::FONTS,
                    rune_theme_opencode::FAMILIES,
                ),
            );
            let (w, h) = ((SCREEN[0] * 2.0) as u32, (SCREEN[1] * 2.0) as u32);
            let pixels = crate::rune_ui::offscreen::draw(&gpu, &mut rt, w, h);
            let path = folder.join(format!("{name}.png"));
            if let Err(miss) =
                crate::rune_ui::offscreen::compare_golden(&name, &path, w, h, &pixels)
            {
                misses.push(miss);
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}

/// `HEX_SCREENSHOT_FRAMES=<folder>` writes the editor opening over a 960 ×
/// 640 display, a box and an arrow drawn, words said over it, then
/// closing, at 60 fps, dark, to
/// `<folder>/editor/`. Without the variable or a GPU adapter it does
/// nothing.
#[test]
fn editor_frames() {
    let Some(folder) = std::env::var_os("HEX_SCREENSHOT_FRAMES") else {
        return;
    };
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        return;
    };
    const SCREEN: [f32; 2] = [960.0, 640.0];
    let out = PathBuf::from(folder).join("editor");
    std::fs::create_dir_all(&out).unwrap();
    let mut editor = Editor::still(shot([1440, 900], 2.0), SCREEN);
    editor.on = false;
    editor.pick(Tool::Box);
    let mut rt = crate::rune_ui::offscreen::runtime(
        editor,
        view::view,
        (SCREEN[0], SCREEN[1]),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    let (w, h) = ((SCREEN[0] * 2.0) as u32, (SCREEN[1] * 2.0) as u32);
    let mut renderer = crate::rune_ui::offscreen::renderer(&gpu.device);
    let target = crate::rune_ui::offscreen::target(&gpu.device, w, h);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let lerp = |a: [f32; 2], b: [f32; 2], t: f32| {
        let t = ease(t.clamp(0.0, 1.0));
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    };
    let drag = |rt: &mut rune::Runtime<Editor>, phase: Phase, at: [f32; 2]| {
        rt.update(move |s: &mut Editor, tx| {
            s.draw(phase, at);
            tx.animated();
        });
    };
    let (box_from, box_to) = ([300.0, 260.0], [760.0, 520.0]);
    let (arrow_from, arrow_to) = ([1100.0, 770.0], [790.0, 540.0]);
    for index in 0..=330usize {
        match index {
            10 => rt.update(|s: &mut Editor, tx| {
                s.on = true;
                tx.animated();
            }),
            50 => drag(&mut rt, Phase::Down, box_from),
            51..=80 => drag(
                &mut rt,
                Phase::Move,
                lerp(box_from, box_to, (index - 50) as f32 / 30.0),
            ),
            81 => drag(&mut rt, Phase::Up, box_to),
            100 => rt.update(|s: &mut Editor, tx| {
                s.pick(Tool::Arrow);
                tx.animated();
            }),
            115 => drag(&mut rt, Phase::Down, arrow_from),
            116..=140 => drag(
                &mut rt,
                Phase::Move,
                lerp(arrow_from, arrow_to, (index - 115) as f32 / 25.0),
            ),
            141 => drag(&mut rt, Phase::Up, arrow_to),
            160 => rt.update(|s: &mut Editor, tx| s.listen(Listen::Recording, tx)),
            220 => rt.update(|s: &mut Editor, tx| s.listen(Listen::Transcribing, tx)),
            240 => rt.update(|s: &mut Editor, tx| s.heard(Some(WORDS.into()), tx)),
            300 => rt.update(|s: &mut Editor, tx| s.close(tx)),
            _ => {}
        }
        rt.frame(1.0 / 60.0);
        let pixels = crate::rune_ui::offscreen::paint(&gpu, &mut renderer, &target, &mut rt);
        rune::render::write_png(&out.join(format!("{index:04}.png")), w, h, &pixels).unwrap();
    }
}

/// `HEX_SCREENSHOT_SNAPS=<folder>` writes the editor open on a recording,
/// light and dark: its bar's export size and estimate, the same bar while
/// a 1080p copy is 42% done, while a save to the path the save panel chose
/// is, and once it's saved.
#[test]
fn recording_editor_snapshots() {
    use crate::app_settings::ExportSize;
    use crate::rune_ui::offscreen;
    let Some(folder) = std::env::var_os("HEX_SCREENSHOT_SNAPS") else {
        return;
    };
    let folder = std::path::PathBuf::from(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping editor snapshots: no GPU adapter");
        return;
    };
    let size = (1280.0, 800.0);
    for (slug, export_size, exporting, note) in [
        ("editor-recording", ExportSize::Original, None, None),
        ("editor-recording-1080p", ExportSize::P1080, None, None),
        (
            "editor-recording-exporting",
            ExportSize::P1080,
            Some((Pressed::Copy, 0.42)),
            None,
        ),
        (
            "editor-recording-saving",
            ExportSize::P1080,
            Some((Pressed::Save, 0.42)),
            None,
        ),
        (
            "editor-recording-saved",
            ExportSize::P1080,
            None,
            Some("Saved"),
        ),
    ] {
        for dark in [false, true] {
            let mut recording = super::clip();
            recording.bytes = 93_000_000;
            recording.pixels = [2560, 1600];
            recording.drag(clip::Handle::Start, 1_200);
            recording.drag(clip::Handle::End, 9_800);
            recording.scrub(4_300);
            let editor = Editor {
                clip: Some(recording),
                screen: [size.0, size.1],
                on: true,
                export_size,
                exporting,
                note: note.map(|note| (tr(note).into(), 0.0)),
                ..Editor::default()
            };
            let env = rune::Env {
                system_dark: dark,
                scale: 2.0,
            };
            let text = rune::text::TextSystem::new(
                rune_theme_opencode::FONTS,
                rune_theme_opencode::FAMILIES,
            );
            let mut rt = offscreen::runtime(editor, view::view, size, env, text);
            let (w, h) = ((size.0 * 2.0) as u32, (size.1 * 2.0) as u32);
            let pixels = offscreen::draw(&gpu, &mut rt, w, h);
            let theme = if dark { "dark" } else { "light" };
            rune::render::write_png(&folder.join(format!("{slug}-{theme}.png")), w, h, &pixels)
                .unwrap();
        }
    }
}
