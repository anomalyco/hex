//! Deterministic headless fixtures for v11 styles, spotlight/highlights,
//! comments/marks and the narrow panel. The golden test only renders them;
//! a separate pass writes and reviews the PNGs.

use super::super::style::{HIGHLIGHTERS, PALETTE, Redaction, Shape, Style, TextStyle};
use super::super::*;
use super::{button_rect, close_rect, element_rect, ink, key, shot, text_ink};

const WIDE_SCREEN: [f32; 2] = [1360.0, 900.0];
const FIXTURE_SCREEN: [f32; 2] = [960.0, 640.0];
const NARROW_SCREEN: [f32; 2] = [600.0, 640.0];

fn draw(tool: Tool, from: [f32; 2], to: [f32; 2], style: Style) -> Mark {
    ink(tool, [from, to], style)
}

pub(super) fn styles_editor() -> Editor {
    let mut editor = Editor::still(shot([1200, 1000], 2.0), WIDE_SCREEN);
    let mut marks = Vec::new();
    for (i, text) in TextStyle::ALL.into_iter().enumerate() {
        let style = Style {
            color: PALETTE[1 + i % 8].1,
            text,
            ..Style::text()
        };
        marks.push(text_ink(
            [250.0, 200.0 + i as f32 * 82.0],
            text.name(),
            style,
        ));
    }
    for (i, shape) in Shape::ALL.into_iter().enumerate() {
        let y = 260.0 + i as f32 * 160.0;
        let style = Style {
            color: PALETTE[3 + i * 2].1,
            shape,
            size: 6,
            ..Style::default()
        };
        marks.push(draw(Tool::Box, [680.0, y], [920.0, y + 110.0], style));
    }
    // Cross the fixture window's lower-left corner (200, 800) so Pixelate
    // samples both the white window and the blue desktop.
    for (i, redaction) in Redaction::ALL.into_iter().enumerate() {
        let x = 130.0 + i as f32 * 240.0;
        let style = Style {
            redaction,
            strength: 40,
            ..Style::default()
        };
        marks.push(draw(Tool::Redact, [x, 770.0], [x + 190.0, 860.0], style));
    }
    editor.marks = marks;
    editor.pick(Tool::Text);
    let before = editor.snapshot();
    editor.push_undo(before);
    editor
}

pub(super) fn spotlight_editor() -> Editor {
    let mut editor = Editor::still(shot([1200, 800], 2.0), FIXTURE_SCREEN);
    let rounded = Style {
        shape: Shape::Rounded,
        ..Style::default()
    };
    let ellipse = Style {
        shape: Shape::Ellipse,
        ..Style::default()
    };
    let blue = Style {
        color: HIGHLIGHTERS[5].1,
        ..Style::highlight()
    };
    editor.marks = vec![
        draw(
            Tool::Highlight,
            [280.0, 340.0],
            [640.0, 400.0],
            Style::highlight(),
        ),
        draw(Tool::Highlight, [290.0, 430.0], [760.0, 472.0], blue),
        draw(Tool::Spotlight, [230.0, 180.0], [780.0, 520.0], rounded),
        draw(Tool::Spotlight, [820.0, 560.0], [1090.0, 720.0], ellipse),
        text_ink([300.0, 245.0], "Focus", Style::text()),
    ];
    editor.set_dim(40);
    editor.pick(Tool::Spotlight);
    let before = editor.snapshot();
    editor.push_undo(before);
    editor
}

pub(super) fn comments_editor() -> Editor {
    let mut editor = Editor::still(shot([1200, 800], 2.0), FIXTURE_SCREEN);
    let mut first = Ink::new(Tool::Arrow, [520.0, 300.0], Style::default());
    first.points = vec![[520.0, 300.0], [300.0, 620.0]];
    first.comment = "Align with the label".into();
    let mut second = Ink::new(Tool::Arrow, [760.0, 300.0], Style::default());
    second.points = vec![[760.0, 300.0], [900.0, 540.0]];
    second.comment = "Too tight".into();
    editor.marks = vec![
        text_ink([250.0, 210.0], "Check spacing", Style::text()),
        Mark::Ink(first),
        Mark::Ink(second),
        draw(Tool::Box, [660.0, 560.0], [880.0, 680.0], Style::default()),
    ];
    editor.open_note(1);
    editor
}

pub(super) fn marks_editor() -> Editor {
    let mut editor = Editor::still(shot([1200, 800], 2.0), FIXTURE_SCREEN);
    let mut arrow = Ink::new(Tool::Arrow, [330.0, 250.0], Style::default());
    arrow.points = vec![[330.0, 250.0], [760.0, 500.0]];
    arrow.comment = "Move this up".into();
    editor.marks = vec![
        draw(
            Tool::Highlight,
            [270.0, 300.0],
            [620.0, 360.0],
            Style::highlight(),
        ),
        Mark::Ink(arrow),
        text_ink([690.0, 560.0], "Note", Style::text()),
        draw(
            Tool::Box,
            [240.0, 450.0],
            [500.0, 620.0],
            Style {
                color: PALETTE[6].1,
                shape: Shape::Rounded,
                size: 6,
                ..Style::default()
            },
        ),
        draw(
            Tool::Redact,
            [820.0, 590.0],
            [1060.0, 680.0],
            Style::default(),
        ),
    ];
    editor.pick(Tool::Select);
    editor.select_mark(Some(3));
    editor
}

pub(super) fn narrow_editor() -> Editor {
    let mut editor = Editor::still(shot([1200, 800], 2.0), NARROW_SCREEN);
    let mut arrow = Ink::new(Tool::Arrow, [220.0, 240.0], Style::default());
    arrow.points = vec![[220.0, 240.0], [720.0, 470.0]];
    arrow.comment = "Too wide".into();
    editor.marks = vec![
        draw(
            Tool::Highlight,
            [280.0, 300.0],
            [620.0, 360.0],
            Style::highlight(),
        ),
        Mark::Ink(arrow),
        text_ink([420.0, 520.0], "Narrow", Style::text()),
    ];
    editor.pick(Tool::Highlight);
    let before = editor.snapshot();
    editor.push_undo(before);
    editor
}

pub(super) fn crop_editor() -> Editor {
    let mut editor = Editor::still(shot([1200, 800], 2.0), FIXTURE_SCREEN);
    editor.crop = Some([220.0, 160.0, 760.0, 480.0]);
    editor.pick(Tool::Crop);
    editor
}

fn runtime(editor: Editor, screen: [f32; 2]) -> rune::Runtime<Editor> {
    crate::rune_ui::offscreen::runtime(
        editor,
        super::super::view::view,
        (screen[0], screen[1]),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    )
}

fn has_key(rt: &rune::Runtime<Editor>, key: &str) -> bool {
    rt.elements().iter().any(|e| e.key.as_deref() == Some(key))
}

fn arrow_comment(editor: &Editor, index: usize) -> &str {
    let Some(Mark::Ink(ink)) = editor.marks.get(index) else {
        panic!("expected an ink mark at {index}");
    };
    &ink.comment
}

#[test]
fn styles_fixture_is_deterministic_and_covers_every_new_style() {
    let first = styles_editor();
    let second = styles_editor();
    assert_eq!(first.marks, second.marks, "fixtures are deterministic");
    let mut texts = Vec::new();
    let mut shapes = Vec::new();
    let mut redactions = Vec::new();
    for mark in &first.marks {
        let Mark::Ink(ink) = mark else {
            panic!("styles fixture uses ink marks only");
        };
        match ink.tool {
            Tool::Text => texts.push(ink.style.text),
            Tool::Box => shapes.push(ink.style.shape),
            Tool::Redact => redactions.push(ink.style.redaction),
            other => panic!("unexpected style fixture tool: {other:?}"),
        }
    }
    assert_eq!(texts, TextStyle::ALL.to_vec());
    assert_eq!(shapes, Shape::ALL.to_vec());
    assert_eq!(redactions, Redaction::ALL.to_vec());
    assert_eq!(first.active_tool(), Tool::Text);
    assert_eq!(first.undo_stack.len(), 1);
    assert_eq!(first.layout().fit, 0.5);
    let options_width = toolbar::options_width(&first);
    assert!(options_width > 0.0);
    assert_eq!(first.layout().options[3], OPTIONS_H);
    assert_eq!(first.layout().options[2], options_width);

    let mut rt = runtime(first, WIDE_SCREEN);
    rt.frame(0.0);
    assert!(has_key(&rt, "panel"));
    assert!(has_key(&rt, "shot"));
    assert!(has_key(&rt, "annotation-options"));
    assert!(has_key(&rt, "markup-more"));
    assert!(
        rt.elements()
            .iter()
            .all(|e| e.rect.iter().all(|v| v.is_finite()))
    );
    let rect = |key: &str| element_rect(&rt, key).unwrap_or_else(|| panic!("no {key}"));
    let button =
        |label: &str| button_rect(&rt, label).unwrap_or_else(|| panic!("no button {label}"));
    let panel = rect("panel");
    let toolbar_center = panel[1] + PAD + TOOLS_H * 0.5;
    let last_tool = rect("tool-C");
    let options = rect("annotation-options");
    assert!(
        last_tool[0] + last_tool[2] <= options[0] + 0.5,
        "wide styles fixture keeps options right of the last tool"
    );
    let history = [rect("undo"), rect("redo")];
    let actions = [rect("send-to"), button(tr("Copy")), rect("markup-more")];
    assert!(!has_key(&rt, "clear-marks"), "Clear lives in the More menu");
    for r in [last_tool, options]
        .into_iter()
        .chain(history)
        .chain(actions)
    {
        assert!(
            (r[1] + r[3] * 0.5 - toolbar_center).abs() <= 1.5,
            "wide styles fixture toolbar is one row: {r:?}, center {toolbar_center}"
        );
    }
    assert!(!has_key(&rt, "close"), "native window controls own closing");
}

#[test]
fn crop_fixture_shows_eight_handles_reset_and_done_without_clipping() {
    let editor = crop_editor();
    assert_eq!(editor.active_tool(), Tool::Crop);
    assert_eq!(editor.crop, Some([220.0, 160.0, 760.0, 480.0]));
    assert!(editor.cropping.is_none());

    let mut rt = runtime(editor, FIXTURE_SCREEN);
    rt.frame(0.0);
    assert!(has_key(&rt, "annotation-options"));
    assert!(has_key(&rt, "crop-overlay"));
    assert!(has_key(&rt, "crop-outline"));
    assert!(has_key(&rt, "crop-reset"));
    assert!(has_key(&rt, "crop-done"));
    assert!(!has_key(&rt, "close"));
    let panel = element_rect(&rt, "panel").expect("panel");
    for handle in [
        "crop-handle-nw",
        "crop-handle-n",
        "crop-handle-ne",
        "crop-handle-e",
        "crop-handle-se",
        "crop-handle-s",
        "crop-handle-sw",
        "crop-handle-w",
    ] {
        let rect = element_rect(&rt, handle).unwrap_or_else(|| panic!("missing {handle}"));
        let [x, y, w, h] = rect;
        assert!(w > 0.0 && h > 0.0, "{handle}: {w}×{h}");
        assert!(
            x >= panel[0] - 0.5
                && y >= panel[1] - 0.5
                && x + w <= panel[0] + panel[2] + 0.5
                && y + h <= panel[1] + panel[3] + 0.5,
            "{handle} is clipped: {rect:?} in {panel:?}"
        );
    }
}

#[test]
fn spotlight_fixture_dims_outside_two_openings_and_tints_highlights() {
    let editor = spotlight_editor();
    assert_eq!(editor.model.dim, 40);
    assert_eq!(editor.active_tool(), Tool::Spotlight);
    let spotlights: Vec<_> = editor
        .marks
        .iter()
        .filter_map(|mark| match mark {
            Mark::Ink(ink) if ink.tool == Tool::Spotlight => Some(ink.style.shape),
            _ => None,
        })
        .collect();
    assert_eq!(spotlights, [Shape::Rounded, Shape::Ellipse].to_vec());
    let highlights: Vec<_> = editor
        .marks
        .iter()
        .filter_map(|mark| match mark {
            Mark::Ink(ink) if ink.tool == Tool::Highlight => Some(ink.style.color),
            _ => None,
        })
        .collect();
    assert_eq!(highlights, [HIGHLIGHTERS[0].1, HIGHLIGHTERS[5].1].to_vec());

    let mut rt = runtime(editor, FIXTURE_SCREEN);
    rt.frame(0.0);
    assert!(has_key(&rt, "annotation-options"));
    assert!(has_key(&rt, "annotation-spotlight"));
    assert!(has_key(&rt, "annotation-effect-slider"));
}

#[test]
fn comments_fixture_opens_notes_renders_pins_and_strips_comments_only_from_exports() {
    let mut editor = comments_editor();
    assert!(editor.note_open());
    assert_eq!(arrow_comment(&editor, 1), "Align with the label");
    assert_eq!(arrow_comment(&editor, 2), "Too tight");

    let exported = editor.export_marks();
    for mark in &exported {
        if let Mark::Ink(ink) = mark {
            assert_eq!(ink.comment, "", "exports never carry comments");
        }
    }
    assert_eq!(
        arrow_comment(&editor, 1),
        "Align with the label",
        "snapshotting leaves the live comment intact"
    );
    assert_eq!(arrow_comment(&editor, 2), "Too tight");

    let mut rt = runtime(comments_editor(), FIXTURE_SCREEN);
    rt.frame(0.0);
    assert!(has_key(&rt, "comment-1"), "the open comment bubble");
    assert!(
        has_key(&rt, "comment-pin-2"),
        "the other commented arrow's pin"
    );
    assert!(has_key(&rt, "markup-more"));

    let mut tx = Tx::default();
    assert!(on_key(&mut editor, &key(Key::Escape), &mut tx));
    assert!(editor.on, "Escape closes the note, not the editor");
    assert!(!editor.note_open());
    assert_eq!(arrow_comment(&editor, 1), "Align with the label");
}

#[test]
fn more_menu_offers_marks_delete_shortcuts_and_marks_list_by_index() {
    let editor = marks_editor();
    assert_eq!(editor.active_tool(), Tool::Box);
    assert_eq!(editor.selected_index(), Some(3));
    assert_eq!(arrow_comment(&editor, 1), "Move this up");

    let mut rt = runtime(marks_editor(), FIXTURE_SCREEN);
    rt.frame(0.0);
    assert!(has_key(&rt, "markup-more"));
    assert!(!has_key(&rt, "marks-list"));
    rt.click("markup-more");
    rt.frame(0.0);
    assert!(has_key(&rt, "markup-menu"));
    for button in ["marks", "delete-mark", "shortcuts"] {
        assert!(has_key(&rt, button), "{button}");
    }
    let delete = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("delete-mark"))
        .expect("Delete action");
    assert!(!delete.disabled, "a selected mark can be deleted from More");
    rt.click("marks");
    rt.frame(0.0);
    assert!(has_key(&rt, "marks-list"));
    for i in 0..5 {
        assert!(has_key(&rt, &format!("mark-row-{i}")), "row {i}");
        assert!(has_key(&rt, &format!("delete-{i}")), "delete {i}");
    }
    assert!(has_key(&rt, "pick-3"), "selected mark row");
}

#[test]
fn more_menu_disables_delete_without_selection_and_opens_shortcuts() {
    let mut editor = Editor::still(shot([800, 600], 2.0), FIXTURE_SCREEN);
    editor.pick(Tool::Select);
    assert!(
        !toolbar::has_options(&editor),
        "empty Select has no controls"
    );
    let mut rt = runtime(editor, FIXTURE_SCREEN);
    rt.frame(0.0);
    assert!(!has_key(&rt, "annotation-options"));
    assert!(has_key(&rt, "markup-more"));
    rt.click("markup-more");
    rt.frame(0.0);
    let delete = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("delete-mark"))
        .expect("Delete action");
    assert!(delete.disabled, "Delete needs a selection");
    rt.click("shortcuts");
    rt.frame(0.0);
    assert!(has_key(&rt, "shortcut-help"));
}

#[test]
fn narrow_fixture_fits_without_clipping_or_fixed_row_count() {
    let editor = narrow_editor();
    let layout = editor.layout();
    assert_eq!(layout.options[3], OPTIONS_H);
    let width = toolbar::options_width(&editor);
    assert!(width > 0.0);
    let [x, y, w, h] = layout.panel;
    assert!(x >= 0.0 && y >= 0.0, "{:?}", layout.panel);
    assert!(
        x + w <= NARROW_SCREEN[0] + 0.5 && y + h <= NARROW_SCREEN[1] + 0.5,
        "{:?}",
        layout.panel
    );
    let inner = w - 2.0 * PAD;
    assert_eq!(layout.options[2], width.min(inner));
    assert!(
        layout.options[0] >= PAD - 0.5 && layout.options[0] + layout.options[2] <= w - PAD + 0.5,
        "{:?}",
        layout.options
    );
    assert!(
        layout.options[1] >= PAD - 0.5 && layout.options[1] + layout.options[3] <= h - PAD + 0.5,
        "{:?}",
        layout.options
    );
    assert_eq!(layout.words[3], 0.0);
    assert_eq!(
        h,
        layout.image[1] + layout.image[3] + GAP + PAD,
        "no trailing row below the shot"
    );
    assert!(
        layout.image[0] >= PAD - 0.5 && layout.image[0] + layout.image[2] <= w - PAD + 0.5,
        "shot stays inside the panel padding"
    );

    let minimum = Editor::still(shot([1200, 800], 2.0), [MIN_W, 640.0]).layout();
    let [mx, my, mw, mh] = minimum.panel;
    assert!(mw >= 1.0 && mx >= 0.0 && my >= 0.0);
    assert!(mx + mw <= MIN_W + 0.5 && my + mh <= 640.0 + 0.5);
    assert!(minimum.options[2] <= mw - 2.0 * PAD + 0.5);
    assert!(minimum.options[0] >= PAD - 0.5);
    assert!(minimum.options[1] >= PAD - 0.5);

    let mut rt = runtime(narrow_editor(), NARROW_SCREEN);
    rt.frame(0.0);
    assert!(has_key(&rt, "panel"));
    assert!(has_key(&rt, "markup-tools"));
    assert!(has_key(&rt, "markup-actions"));
    assert!(has_key(&rt, "annotation-options"));
    assert!(has_key(&rt, "markup-more"));
    assert!(has_key(&rt, "shot"));
    assert!(has_key(&rt, "annotation-opacity"));
    let panel = element_rect(&rt, "panel").expect("panel");
    let options = element_rect(&rt, "annotation-options").expect("options");
    assert!(close_rect(
        options,
        [
            panel[0] + layout.options[0],
            panel[1] + layout.options[1],
            layout.options[2],
            layout.options[3],
        ]
    ));
    let mut controls = vec![options];
    for key in [
        "tool-V",
        "tool-P",
        "tool-L",
        "tool-A",
        "tool-B",
        "tool-H",
        "tool-S",
        "tool-R",
        "tool-T",
        "tool-C",
        "markup-more",
    ] {
        controls.push(element_rect(&rt, key).unwrap_or_else(|| panic!("missing {key}")));
    }
    if layout.show_history {
        for key in ["undo", "redo"] {
            controls.push(element_rect(&rt, key).unwrap_or_else(|| panic!("missing {key}")));
        }
    } else {
        assert!(element_rect(&rt, "undo").is_none());
        assert!(element_rect(&rt, "redo").is_none());
    }
    controls.push(element_rect(&rt, "send-to").expect("missing Send to…"));
    if layout.compact_copy {
        controls.push(element_rect(&rt, "copy").expect("missing compact Copy"));
    } else {
        controls.push(button_rect(&rt, tr("Copy")).expect("missing Copy"));
    }
    for r in &controls {
        assert!(r[2] > 0.0 && r[3] > 0.0, "{r:?}");
        assert!(
            r[0] >= panel[0] - 0.5 && r[0] + r[2] <= panel[0] + panel[2] + 0.5,
            "horizontal clipping: {r:?} in {panel:?}"
        );
        assert!(
            r[1] >= panel[1] - 0.5 && r[1] + r[3] <= panel[1] + panel[3] + 0.5,
            "vertical clipping: {r:?} in {panel:?}"
        );
    }
}

/// The v11 fixture set in light and dark, against
/// `tests/golden/screenshot-editor-v11-*.png`. `HEX_UPDATE_GOLDENS=1`
/// rewrites them; the golden pass copies and reviews them separately.
/// Without a GPU adapter it skips. Checked on Linux only.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "goldens are checked on Linux")]
fn editor_v11_goldens() {
    let Ok(gpu) = rune::render::Gpu::try_new(rune::render::Gpu::instance(), None) else {
        eprintln!("skipping screenshot editor v11 goldens: no GPU adapter");
        return;
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut misses = Vec::new();
    for slug in ["styles", "spotlight", "comments", "marks", "narrow", "crop"] {
        for dark in [false, true] {
            let theme = if dark { "dark" } else { "light" };
            let name = format!("screenshot-editor-v11-{slug}-{theme}");
            let (editor, screen) = match slug {
                "styles" => (styles_editor(), WIDE_SCREEN),
                "spotlight" => (spotlight_editor(), FIXTURE_SCREEN),
                "comments" => (comments_editor(), FIXTURE_SCREEN),
                "marks" => (marks_editor(), FIXTURE_SCREEN),
                "narrow" => (narrow_editor(), NARROW_SCREEN),
                "crop" => (crop_editor(), FIXTURE_SCREEN),
                _ => unreachable!(),
            };
            let mut rt = crate::rune_ui::offscreen::runtime(
                editor,
                super::super::view::view,
                (screen[0], screen[1]),
                rune::Env {
                    system_dark: dark,
                    scale: 2.0,
                },
                rune::text::TextSystem::new(
                    rune_theme_opencode::FONTS,
                    rune_theme_opencode::FAMILIES,
                ),
            );
            if slug == "marks" {
                rt.frame(0.0);
                rt.click("markup-more");
                rt.frame(0.0);
                rt.click("marks");
            }
            let (w, h) = ((screen[0] * 2.0) as u32, (screen[1] * 2.0) as u32);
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

#[test]
fn switching_tools_keeps_single_row_and_same_right_side_at_every_width() {
    for width in [MIN_W, 680.0, 820.0, 1120.0, 1440.0] {
        let mut editor = Editor::still(shot([1200, 800], 2.0), [width, 900.0]);
        let mut expected = None;
        for tool in Tool::ALL {
            editor.pick(tool);
            let layout = editor.layout();
            assert_eq!(layout.bar_h, TOOLS_H, "{width} {tool:?}");
            let flags = (
                layout.show_history,
                layout.show_narrate,
                layout.compact_copy,
            );
            assert_eq!(
                *expected.get_or_insert(flags),
                flags,
                "{width} {tool:?} right-side visibility"
            );
            assert_eq!(layout.actions[1], PAD);
            assert_eq!(layout.actions[3], TOOLS_H);
            assert_eq!(layout.actions[0], layout.options[0] + layout.options[2]);
        }
    }
}

#[test]
fn switching_to_crop_keeps_panel_size_and_all_handles_inside() {
    let mut editor = Editor::still(shot([1200, 800], 2.0), FIXTURE_SCREEN);
    editor.pick(Tool::Arrow);
    let arrow = editor.layout();
    editor.pick(Tool::Crop);
    let crop = editor.layout();
    assert_eq!(crop.panel[2], arrow.panel[2], "panel width stays put");
    assert_eq!(crop.panel[3], arrow.panel[3], "panel height stays put");
    assert_eq!(arrow.crop_pad, 0.0);
    assert!(crop.crop_pad > 0.0, "crop retains handle clearance");

    let mut rt = runtime(editor, FIXTURE_SCREEN);
    rt.frame(0.0);
    let panel = element_rect(&rt, "panel").expect("panel");
    let overlay = element_rect(&rt, "crop-overlay").expect("crop overlay");
    assert!(
        overlay[0] >= panel[0] - 0.5
            && overlay[1] >= panel[1] - 0.5
            && overlay[0] + overlay[2] <= panel[0] + panel[2] + 0.5
            && overlay[1] + overlay[3] <= panel[1] + panel[3] + 0.5,
        "overlay {overlay:?} stays in panel {panel:?}"
    );
    for handle in [
        "crop-handle-nw",
        "crop-handle-n",
        "crop-handle-ne",
        "crop-handle-e",
        "crop-handle-se",
        "crop-handle-s",
        "crop-handle-sw",
        "crop-handle-w",
    ] {
        let rect = element_rect(&rt, handle).unwrap_or_else(|| panic!("missing {handle}"));
        let [x, y, w, h] = rect;
        assert!(w > 0.0 && h > 0.0, "{handle}: {w}×{h}");
        assert!(
            x >= panel[0] - 0.5
                && y >= panel[1] - 0.5
                && x + w <= panel[0] + panel[2] + 0.5
                && y + h <= panel[1] + panel[3] + 0.5,
            "{handle} is clipped: {rect:?} in {panel:?}"
        );
    }
}

#[test]
fn overflowed_history_and_clear_work_from_the_more_menu() {
    let mut editor = Editor::still(shot([800, 600], 2.0), [MIN_W, 640.0]);
    editor.pick(Tool::Highlight);
    assert!(!editor.layout().show_history);
    let mut rt = runtime(editor, [MIN_W, 640.0]);
    rt.frame(0.0);
    let mut ink = Ink::new(Tool::Highlight, [100.0, 100.0], Style::highlight());
    ink.points = vec![[100.0, 100.0], [300.0, 140.0]];
    rt.update(|s: &mut Editor, _| {
        s.marks.push(Mark::Ink(ink));
    });
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(0.0);
    assert!(!has_key(&rt, "undo"), "history overflows at minimum width");
    assert!(!has_key(&rt, "clear-marks"));

    rt.click("markup-more");
    rt.frame(0.0);
    for key in [
        "undo",
        "redo",
        "marks",
        "delete-mark",
        "clear-marks",
        "shortcuts",
    ] {
        assert!(has_key(&rt, key), "More offers {key}");
    }
    let node = |rt: &rune::Runtime<Editor>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    assert!(node(&rt, "undo").disabled, "no history step yet");
    assert!(!node(&rt, "clear-marks").disabled, "marks can be cleared");
    rt.click("clear-marks");
    rt.frame(0.0);
    assert!(rt.state.marks.is_empty(), "Clear cleared marks");

    rt.click("markup-more");
    rt.frame(0.0);
    assert!(!node(&rt, "undo").disabled, "Clear created an undo step");
    rt.click("undo");
    rt.frame(0.0);
    assert_eq!(rt.state.marks.len(), 1, "Undo restored the mark");

    rt.click("markup-more");
    rt.frame(0.0);
    assert!(!node(&rt, "redo").disabled, "Undo created a redo step");
    rt.click("redo");
    rt.frame(0.0);
    assert!(rt.state.marks.is_empty(), "Redo cleared it again");
}
