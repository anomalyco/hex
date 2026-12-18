use std::sync::Arc;

use super::raster::{apply_redactions, redact_buffer};
use super::*;
use crate::rune_ui::controls::Paint;
use crate::rune_ui::screenshot_thumbnail::editor::effects::Region;
use crate::rune_ui::screenshot_thumbnail::editor::marks::{Ink, Mark, Tool};
use crate::rune_ui::screenshot_thumbnail::editor::style::{Redaction, Style};
use crate::rune_ui::screenshot_thumbnail::editor::{Editor, Shot};

fn ink(tool: Tool, points: [[f32; 2]; 2], style: Style) -> Mark {
    let mut mark = Ink::new(tool, points[0], style);
    mark.points = points.to_vec();
    Mark::Ink(mark)
}

fn solid_shot(size: [u32; 2], scale: f32, color: [u8; 4]) -> Shot {
    let [w, h] = size;
    let rgba = Arc::new(color.repeat((w * h) as usize));
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(w, h, (*rgba).clone());
    image.wait().unwrap();
    Shot {
        image,
        rgba,
        size,
        scale,
    }
}

fn redact_style(redaction: Redaction) -> Style {
    Style {
        redaction,
        strength: 40,
        ..Style::default()
    }
}

#[test]
fn raster_cache_reuses_effect_images_while_ink_changes() {
    let mut editor = Editor::still(
        solid_shot([40, 30], 1.0, [80, 90, 100, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![
        ink(
            Tool::Spotlight,
            [[10.0, 10.0], [30.0, 20.0]],
            Style::default(),
        ),
        ink(Tool::Arrow, [[0.0, 0.0], [20.0, 10.0]], Style::default()),
    ];
    let _ = canvas_marks(&editor, 1.0, 1.0, Paint::new(false, 1.0));
    let first = editor.raster.rebuilds();
    assert!(first >= 2, "raw pixels and underlay were built");

    // Drawing ink and selecting marks does not rebuild pixel effects.
    editor
        .marks
        .push(ink(Tool::Pen, [[1.0, 1.0], [2.0, 2.0]], Style::default()));
    editor.select_mark(Some(1));
    let _ = canvas_marks(&editor, 1.0, 1.0, Paint::new(false, 1.0));
    assert_eq!(editor.raster.rebuilds(), first);

    // Changing dimming rebuilds only the underlay, not the raw screenshot copy.
    editor.set_dim(70);
    let _ = canvas_marks(&editor, 1.0, 1.0, Paint::new(false, 1.0));
    assert_eq!(editor.raster.rebuilds(), first + 1);
}

#[test]
fn black_redactions_premask_soft_sampling_so_hidden_pixels_never_leak() {
    let width = 32usize;
    let height = 4usize;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let color = if x < 12 && y < height {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            };
            rgba.extend_from_slice(&color);
        }
    }
    let rect = [0, 0, width as u32, height as u32];
    let regions = [
        Region {
            bounds: [0.0, 0.0, 12.0, height as f32],
            style: redact_style(Redaction::Black),
            scale: 1.0,
        },
        Region {
            bounds: [2.0, 0.0, width as f32, height as f32],
            style: redact_style(Redaction::Pixelate),
            scale: 1.0,
        },
    ];
    redact_buffer(&mut rgba, rect, &regions);
    for y in 0..height {
        for x in 0..width {
            let at = (y * width + x) * 4;
            let [r, g, _, a] = rgba[at..at + 4].try_into().unwrap();
            assert_eq!(a, 255, "all redacted pixels are opaque");
            if x < 12 {
                assert_eq!([r, g], [0, 0], "black wins its region");
            } else {
                assert!(
                    r <= g,
                    "pixelation outside the black mask sampled only premasked pixels at ({x},{y}): {r} > {g}"
                );
            }
        }
    }
}

#[test]
fn secure_redactions_stay_source_independent_and_opaque() {
    let rect = [0, 0, 24, 16];
    let style = Style {
        redaction: Redaction::Secure,
        strength: 40,
        ..Style::default()
    };
    let region = Region {
        bounds: [2.0, 2.0, 22.0, 14.0],
        style,
        scale: 1.0,
    };
    let first = apply_redactions(&[10u8, 20, 30, 255].repeat(24 * 16), rect, &[region]);
    let second = apply_redactions(&[230u8, 210, 190, 255].repeat(24 * 16), rect, &[region]);
    for y in 2..14 {
        for x in 2..22 {
            let at = (y * 24 + x) * 4;
            assert_eq!(&first[at..at + 4], &second[at..at + 4], "({x},{y})");
            assert_eq!(first[at + 3], 255, "({x},{y})");
        }
    }
}

#[test]
fn raster_reuses_unchanged_redaction_patches_when_a_draft_moves() {
    let mut editor = Editor::still(
        solid_shot([80, 60], 1.0, [100, 150, 200, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![
        ink(
            Tool::Redact,
            [[4.0, 4.0], [20.0, 20.0]],
            redact_style(Redaction::Pixelate),
        ),
        ink(
            Tool::Redact,
            [[40.0, 20.0], [70.0, 50.0]],
            redact_style(Redaction::Smooth),
        ),
    ];
    let paint = Paint::new(false, 1.0);
    let _ = canvas_marks(&editor, 1.0, 1.0, paint);
    let first = editor.raster.patch_builds();
    assert_eq!(first, 2, "separated redactions build one patch each");

    let mut draft = Ink::new(
        Tool::Redact,
        [30.0, 40.0],
        redact_style(Redaction::Pixelate),
    );
    draft.points = vec![[30.0, 40.0], [38.0, 50.0]];
    editor.draft = Some(Mark::Ink(draft));
    let _ = canvas_marks(&editor, 1.0, 1.0, paint);
    assert_eq!(
        editor.raster.patch_builds(),
        first + 1,
        "existing patches are reused; only the new draft patch is built"
    );

    let mut moved = Ink::new(
        Tool::Redact,
        [32.0, 42.0],
        redact_style(Redaction::Pixelate),
    );
    moved.points = vec![[32.0, 42.0], [40.0, 52.0]];
    editor.draft = Some(Mark::Ink(moved));
    let _ = canvas_marks(&editor, 1.0, 1.0, paint);
    assert_eq!(
        editor.raster.patch_builds(),
        first + 2,
        "moving the draft rebuilds only its dirty patch"
    );
}
