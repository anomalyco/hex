use std::sync::Arc;

use super::raster::{
    SlotArt, apply_redactions, assume_residency, is_drawable_with, redact_buffer, upload,
};
use super::*;
use crate::rune_ui::screenshot_thumbnail::editor::effects::Region;
use crate::rune_ui::screenshot_thumbnail::editor::export::Export;
use crate::rune_ui::screenshot_thumbnail::editor::image_layer::ImageMark;
use crate::rune_ui::screenshot_thumbnail::editor::marks::{Ink, Mark, Tool};
use crate::rune_ui::screenshot_thumbnail::editor::style::{Redaction, Shape, Style};
use crate::rune_ui::screenshot_thumbnail::editor::{Editor, Shot};

fn ink(tool: Tool, points: [[f32; 2]; 2], style: Style) -> Mark {
    let mut mark = Ink::new(tool, points[0], style);
    mark.points = points.to_vec();
    Mark::Ink(mark)
}

fn text_mark(text: &str, at: [f32; 2]) -> Mark {
    let mut mark = Ink::new(Tool::Text, at, Style::text());
    mark.text = text.to_owned();
    Mark::Ink(mark)
}

fn image_mark(id: u64, rect: [f32; 4]) -> Mark {
    let rgba = Arc::new([200u8, 80, 40, 255].repeat(4));
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(2, 2, (*rgba).clone());
    image.wait().unwrap();
    Mark::Image(ImageMark {
        id,
        rect,
        rgba,
        source_size: [2, 2],
        image,
    })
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

fn solid_export(size: [u32; 2], color: [u8; 4], marks: Vec<Mark>) -> Export {
    let rgba = Arc::new(color.repeat((size[0] * size[1]) as usize));
    let image = rune::ImageCache::new(Arc::new(|| {})).rgba(size[0], size[1], (*rgba).clone());
    image.wait().unwrap();
    Export {
        image,
        rgba,
        size,
        scale: 1.0,
        marks,
        dim: 0,
        crop: None,
    }
}

fn gpu_available() -> bool {
    if rune::render::Gpu::try_new(rune::render::Gpu::instance(), None).is_err() {
        eprintln!("skipping GPU filled-shape test: no GPU adapter");
        return false;
    }
    true
}

fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * width + x) * 4) as usize;
    rgba[at..at + 4].try_into().unwrap()
}

fn redact_style(redaction: Redaction) -> Style {
    Style {
        redaction,
        strength: 40,
        ..Style::default()
    }
}

fn spotlight_style(shape: Shape) -> Style {
    Style {
        shape,
        ..Style::default()
    }
}

fn keys(elements: &[rune::El]) -> Vec<String> {
    elements
        .iter()
        .map(|e| e.key_ref().unwrap_or("<none>").to_owned())
        .collect()
}

fn position(elements: &[rune::El], key: &str) -> usize {
    elements
        .iter()
        .position(|e| e.key_ref() == Some(key))
        .unwrap_or_else(|| panic!("missing {key} in {:?}", keys(elements)))
}

#[test]
fn raster_cache_reuses_effect_images_while_ink_changes() {
    let mut editor = Editor::still(
        solid_shot([80, 60], 1.0, [80, 90, 100, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![
        ink(
            Tool::Spotlight,
            [[10.0, 10.0], [30.0, 20.0]],
            spotlight_style(Shape::Rounded),
        ),
        ink(
            Tool::Redact,
            [[4.0, 4.0], [20.0, 20.0]],
            redact_style(Redaction::Pixelate),
        ),
        ink(Tool::Arrow, [[0.0, 0.0], [20.0, 10.0]], Style::default()),
    ];
    let _ = canvas_marks(&editor, 1.0, false);
    assert_eq!(editor.raster.plate_builds(), 1);
    assert_eq!(editor.raster.patch_builds(), 1);
    let rebuilds = editor.raster.rebuilds();
    assert!(rebuilds > 0, "the redaction raster was built");

    // Drawing ink and selecting marks does not rebuild pixel effects or uploads.
    editor
        .marks
        .push(ink(Tool::Pen, [[1.0, 1.0], [2.0, 2.0]], Style::default()));
    editor.select_mark(Some(3));
    let _ = canvas_marks(&editor, 1.0, false);
    assert_eq!(editor.raster.rebuilds(), rebuilds);
    assert_eq!(editor.raster.patch_builds(), 1);
    assert_eq!(editor.raster.plate_builds(), 1);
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
    let _ = canvas_marks(&editor, 1.0, false);
    let first = editor.raster.patch_builds();
    assert_eq!(first, 2, "separated redactions build one patch each");
    let first_rebuilds = editor.raster.rebuilds();

    let mut draft = Ink::new(
        Tool::Redact,
        [30.0, 40.0],
        redact_style(Redaction::Pixelate),
    );
    draft.points = vec![[30.0, 40.0], [38.0, 50.0]];
    editor.draft = Some(Mark::Ink(draft));
    let _ = canvas_marks(&editor, 1.0, false);
    assert_eq!(
        editor.raster.patch_builds(),
        first + 1,
        "existing patches are reused; only the new draft patch is built"
    );
    assert_eq!(
        editor.raster.rebuilds() - first_rebuilds,
        2,
        "committed cumulative raster is reused for the draft"
    );

    let mut moved = Ink::new(
        Tool::Redact,
        [32.0, 42.0],
        redact_style(Redaction::Pixelate),
    );
    moved.points = vec![[32.0, 42.0], [40.0, 52.0]];
    editor.draft = Some(Mark::Ink(moved));
    let _ = canvas_marks(&editor, 1.0, false);
    assert_eq!(
        editor.raster.patch_builds(),
        first + 2,
        "moving the draft rebuilds only its dirty patch"
    );
    assert_eq!(
        editor.raster.rebuilds() - first_rebuilds,
        4,
        "each draft frame only replays the live draft layer"
    );
}

#[test]
fn marks_added_after_a_redaction_render_above_it() {
    for redaction in Redaction::ALL {
        let mut editor = Editor::still(
            solid_shot([100, 80], 1.0, [80, 90, 100, 255]),
            [600.0, 500.0],
        );
        editor.marks = vec![
            ink(
                Tool::Redact,
                [[10.0, 10.0], [60.0, 50.0]],
                redact_style(redaction),
            ),
            text_mark("Above", [14.0, 14.0]),
            ink(Tool::Arrow, [[12.0, 12.0], [40.0, 20.0]], Style::default()),
            ink(Tool::Box, [[15.0, 15.0], [50.0, 45.0]], Style::default()),
        ];
        let elements = canvas_marks(&editor, 1.0, false);
        assert_eq!(elements[0].key_ref(), Some("shot-base"));
        let redaction_at = position(&elements, "mark-0");
        for key in ["mark-1", "mark-2", "mark-3"] {
            assert!(
                redaction_at < position(&elements, key),
                "{redaction:?} should render under {key}: {:?}",
                keys(&elements)
            );
        }

        editor.typing = Some(([20.0, 36.0], "Typing".into()));
        editor.writing.index = None;
        let elements = canvas_marks(&editor, 1.0, false);
        assert!(
            position(&elements, "mark-3") < position(&elements, "typing"),
            "{redaction:?} should render under active typing: {:?}",
            keys(&elements)
        );
    }
}

#[test]
fn marks_added_before_a_redaction_render_below_it() {
    let mut editor = Editor::still(
        solid_shot([100, 80], 1.0, [80, 90, 100, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![
        text_mark("Below", [14.0, 14.0]),
        ink(
            Tool::Redact,
            [[10.0, 10.0], [60.0, 50.0]],
            redact_style(Redaction::Pixelate),
        ),
    ];
    let elements = canvas_marks(&editor, 1.0, false);
    assert_eq!(elements[0].key_ref(), Some("shot-base"));
    assert!(position(&elements, "mark-0") < position(&elements, "mark-1"));

    // Editing that text keeps the field at its slot rather than jumping above the redaction.
    editor.typing = Some(([14.0, 14.0], "Below".into()));
    editor.writing.index = Some(0);
    let elements = canvas_marks(&editor, 1.0, false);
    assert_eq!(keys(&elements), ["shot-base", "typing", "mark-1"]);
}

#[test]
fn highlights_and_images_render_in_mark_order() {
    let mut editor = Editor::still(
        solid_shot([100, 80], 1.0, [80, 90, 100, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![
        ink(
            Tool::Highlight,
            [[4.0, 4.0], [30.0, 20.0]],
            Style::highlight(),
        ),
        image_mark(1, [10.0, 10.0, 20.0, 20.0]),
        ink(
            Tool::Highlight,
            [[20.0, 20.0], [50.0, 40.0]],
            Style::highlight(),
        ),
        image_mark(2, [30.0, 5.0, 10.0, 10.0]),
        ink(Tool::Pen, [[0.0, 0.0], [15.0, 15.0]], Style::default()),
    ];
    let elements = canvas_marks(&editor, 1.0, false);
    assert_eq!(
        keys(&elements),
        [
            "shot-base",
            "mark-0",
            "mark-1",
            "mark-2",
            "mark-3",
            "mark-4"
        ]
    );
}

#[test]
fn rectangular_spotlight_emits_gpu_dim_rects_without_a_plate() {
    let mut editor = Editor::still(
        solid_shot([300, 40], 1.0, [120, 130, 140, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![ink(
        Tool::Spotlight,
        [[50.0, 5.0], [200.0, 30.0]],
        spotlight_style(Shape::Rectangle),
    )];
    editor.set_dim(50);
    let prepared = editor.raster.prepare(&editor, true);
    assert!(matches!(&prepared.slots[0], SlotArt::None));
    let elements = canvas_marks(&editor, 1.0, true);
    assert_eq!(editor.raster.plate_builds(), 0);
    assert_eq!(editor.raster.rebuilds(), 0);
    let all = keys(&elements);
    assert_eq!(all[0], "shot-base");
    for part in ["top", "bottom", "left", "right"] {
        assert!(
            all.contains(&format!("mark-0-dim-{part}")),
            "missing {part}: {all:?}"
        );
    }
}

#[test]
fn rounded_and_ellipse_spotlights_double_buffer_their_plate() {
    let _resident = assume_residency(false);
    for shape in [Shape::Rounded, Shape::Ellipse] {
        let mut editor = Editor::still(
            solid_shot([300, 40], 1.0, [120, 130, 140, 255]),
            [600.0, 500.0],
        );
        editor.marks = vec![ink(
            Tool::Spotlight,
            [[50.0, 5.0], [200.0, 30.0]],
            spotlight_style(shape),
        )];
        editor.set_dim(50);

        // On the first-ever frame the standalone plate is not resident yet, so
        // it is omitted and the mounted shot image stays visible underneath.
        let prepared = editor.raster.prepare(&editor, true);
        assert!(matches!(&prepared.slots[0], SlotArt::None), "{shape:?}");
        let elements = canvas_marks(&editor, 1.0, true);
        assert_eq!(keys(&elements), ["shot-base"], "{shape:?}");
        assert_eq!(editor.raster.plate_builds(), 1);

        // Once drawable, the plate is promoted as shown.
        let prepared = editor.raster.prepare(&editor, false);
        let first = match &prepared.slots[0] {
            SlotArt::Plate(image) => image.pixels().signature(),
            _ => panic!("headless frame should show the built plate for {shape:?}"),
        };

        // Moving the spotlight builds a new non-resident plate; the previous
        // resident plate stays shown while the upload is in flight.
        if let Mark::Ink(ink) = &mut editor.marks[0] {
            ink.points = vec![[70.0, 8.0], [220.0, 32.0]];
        }
        let prepared = editor.raster.prepare(&editor, true);
        let shown = match &prepared.slots[0] {
            SlotArt::Plate(image) => image.pixels().signature(),
            _ => panic!("previous resident plate should stay shown for {shape:?}"),
        };
        assert_eq!(shown, first, "previous plate stays shown while uploading");
        assert_eq!(editor.raster.plate_builds(), 2);
        let elements = canvas_marks(&editor, 1.0, true);
        assert_eq!(elements[0].key_ref(), Some("shot-base"));
        assert_eq!(keys(&elements), ["shot-base", "mark-0"]);
    }
}

#[test]
fn large_redaction_patch_is_fail_closed_while_uploading() {
    let _resident = assume_residency(false);
    let mut editor = Editor::still(
        solid_shot([300, 40], 1.0, [90, 100, 110, 255]),
        [600.0, 500.0],
    );
    editor.marks = vec![ink(
        Tool::Redact,
        [[10.0, 5.0], [290.0, 35.0]],
        redact_style(Redaction::Pixelate),
    )];

    // A standalone (>256 px wide) patch is not resident on its first frame:
    // no patch artifact is emitted, and the renderer falls back to opaque black.
    let prepared = editor.raster.prepare(&editor, true);
    assert!(matches!(&prepared.slots[0], SlotArt::None));
    assert_eq!(editor.raster.patch_builds(), 1);
    let elements = canvas_marks(&editor, 1.0, true);
    assert_eq!(elements[0].key_ref(), Some("shot-base"));
    assert!(keys(&elements).iter().any(|key| key == "mark-0"));

    // Once drawable, the patch is shown and promoted.
    let prepared = editor.raster.prepare(&editor, false);
    let first = match &prepared.slots[0] {
        SlotArt::Patch(patch) => patch.image.pixels().signature(),
        _ => panic!("headless frame should show the built patch"),
    };

    // Changing strength keeps the same rect: while the new patch uploads, the
    // previous resident patch stays shown.
    if let Mark::Ink(ink) = &mut editor.marks[0] {
        ink.style.strength = 80;
    }
    let prepared = editor.raster.prepare(&editor, true);
    let shown = match &prepared.slots[0] {
        SlotArt::Patch(patch) => patch.image.pixels().signature(),
        _ => panic!("same-rect previous patch should stay shown"),
    };
    assert_eq!(shown, first);
    assert_eq!(editor.raster.patch_builds(), 2);

    // Moving to a different rect cannot reuse the previous patch: fail closed to black.
    if let Mark::Ink(ink) = &mut editor.marks[0] {
        ink.points = vec![[5.0, 5.0], [295.0, 35.0]];
    }
    let prepared = editor.raster.prepare(&editor, true);
    assert!(matches!(&prepared.slots[0], SlotArt::None));
    assert_eq!(editor.raster.patch_builds(), 3);
    let elements = canvas_marks(&editor, 1.0, true);
    assert!(keys(&elements).iter().any(|key| key == "mark-0"));
}

#[test]
fn filled_boxes_render_as_vector_marks_at_their_bounds() {
    for shape in Shape::ALL {
        let mut editor = Editor::still(
            solid_shot([80, 60], 1.0, [80, 90, 100, 255]),
            [600.0, 500.0],
        );
        editor.marks = vec![ink(
            Tool::Box,
            [[10.0, 10.0], [50.0, 30.0]],
            Style {
                shape,
                filled: true,
                ..Style::default()
            },
        )];
        let elements = canvas_marks(&editor, 1.0, false);
        assert_eq!(keys(&elements), ["shot-base", "mark-0"], "{shape:?}");
        assert_eq!(editor.raster.rebuilds(), 0, "{shape:?}");
        let Mark::Ink(mark) = &editor.marks[0] else {
            panic!("expected an ink mark");
        };
        assert_eq!(mark.bounds(1.0), [10.0, 10.0, 50.0, 30.0], "{shape:?}");
    }
}

#[test]
fn filled_shapes_export_solid_centers_with_full_opacity_and_normal_blend() {
    if !gpu_available() {
        return;
    }
    let size = [60, 40];
    let base = [40, 120, 200, 255];
    let bounds = [[10.0, 10.0], [50.0, 30.0]];
    for shape in Shape::ALL {
        let style = Style {
            color: [255, 0, 0],
            shape,
            opacity: 40,
            filled: true,
            ..Style::default()
        };
        let mark = ink(Tool::Box, bounds, style);
        let Mark::Ink(mark_ref) = &mark else {
            unreachable!();
        };
        assert_eq!(mark_ref.bounds(1.0), [10.0, 10.0, 50.0, 30.0], "{shape:?}");
        let rgba = solid_export(size, base, vec![mark])
            .render([0, 0, 60, 40])
            .unwrap();
        let center = pixel_at(&rgba, 60, 30, 20);
        assert!(
            center[0] > 240 && center[1] < 20 && center[2] < 20,
            "{shape:?} center is solid red at full opacity: {center:?}"
        );
        let corner = pixel_at(&rgba, 60, 10, 10);
        if shape == Shape::Rectangle {
            assert!(
                corner[0] > 240 && corner[1] < 20 && corner[2] < 20,
                "filled rectangle covers its corner: {corner:?}"
            );
        } else {
            assert_eq!(corner, base, "{shape:?} leaves its square corner unfilled");
        }
        assert_eq!(
            pixel_at(&rgba, 60, 5, 20),
            base,
            "{shape:?} outside stays the shot"
        );
    }

    let outlined = ink(
        Tool::Box,
        bounds,
        Style {
            color: [255, 0, 0],
            size: 4,
            ..Style::default()
        },
    );
    let rgba = solid_export(size, base, vec![outlined])
        .render([0, 0, 60, 40])
        .unwrap();
    assert_eq!(
        pixel_at(&rgba, 60, 30, 20),
        base,
        "outlined boxes stay hollow by default"
    );
    let edge = pixel_at(&rgba, 60, 10, 20);
    assert!(
        edge[0] > 180 && edge[1] < 90,
        "outlined box still draws its outline: {edge:?}"
    );
}

#[test]
fn residency_gate_only_defers_standalone_textures() {
    let large = upload(None, 300, 1, vec![0u8; 300 * 4]).unwrap();
    let tall = upload(None, 1, 300, vec![0u8; 300 * 4]).unwrap();
    let small = upload(None, 256, 256, vec![0u8; 256 * 256 * 4]).unwrap();
    assert!(!is_drawable_with(&large, true, false));
    assert!(is_drawable_with(&large, true, true));
    assert!(is_drawable_with(&large, false, false));
    assert!(!is_drawable_with(&tall, true, false));
    assert!(is_drawable_with(&small, true, false));
    assert!(is_drawable_with(&small, false, false));
}
