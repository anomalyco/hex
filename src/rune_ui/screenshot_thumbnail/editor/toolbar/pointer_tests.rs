use super::super::{
    marks::{Ink, Mark},
    style::{FONT_SIZES, HIGHLIGHTERS, Shape, TextStyle, WIDTHS},
    tests::shot,
    view,
};
use super::*;

fn runtime(editor: Editor) -> rune::Runtime<Editor> {
    let [w, h] = editor.screen;
    let mut rt = crate::rune_ui::offscreen::runtime(
        editor,
        view::view,
        (w, h),
        rune::Env::new(true, 2.0),
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    rt.frame(0.0);
    rt
}

fn click(rt: &mut rune::Runtime<Editor>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

fn rect(rt: &rune::Runtime<Editor>, key: &str) -> [f32; 4] {
    rt.presented(key)
        .unwrap_or_else(|| panic!("missing {key}"))
        .0
}

#[test]
fn wide_tool_clicks_open_inline_pickers_and_dismiss_without_eating_the_next_click() {
    let mut rt = runtime(Editor::still(shot([1440, 500], 1.0), [1680.0, 900.0]));
    let last_tool = format!("tool-{}", Tool::ALL.last().unwrap().shortcut());
    for (tool, picker) in [
        (Tool::Text, Picker::Text),
        (Tool::Highlight, Picker::Opacity),
        (Tool::Redact, Picker::Mask),
    ] {
        click(&mut rt, &format!("tool-{}", tool.shortcut()));
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(rt.state.active_tool(), tool);
        assert!(rt.find("annotation-popup").is_none());
        let [tx, ty, tw, th] = rect(&rt, &last_tool);
        let [gx, _, gw, _] = rect(&rt, "annotation-options");
        let [x, y, w, h] = rect(&rt, picker.key());
        assert!(gx > tx + tw && x >= gx, "{tool:?} must follow the tools");
        assert!((y + h * 0.5 - ty - th * 0.5).abs() <= 1.0, "{tool:?}");
        assert!((gw - options_width(&rt.state)).abs() <= 1.0);
        assert!((x + w - gx - gw).abs() <= 1.0, "{tool:?} trailing space");

        click(&mut rt, picker.key());
        assert_eq!(rt.state.format.open, Some(picker));
        let [px, _, pw, _] = rect(&rt, "panel");
        let [mx, my, mw, _] = rect(&rt, "annotation-popup");
        assert!((mx - x).abs() <= 1.0 && my >= y + h - 1.0);
        assert!(mx >= px && mx + mw <= px + pw);
        assert!(rt.find(&item_key(0)).is_some());
    }
    click(&mut rt, &item_key(0));
    assert_eq!(rt.state.active_style().redaction, Redaction::Pixelate);
    assert!(rt.find("annotation-popup").is_none());
    rt.settle_all();
    rt.frame(0.0);
    let [gx, _, gw, _] = rect(&rt, "annotation-options");
    let [sx, _, sw, _] = rect(&rt, "annotation-effect");
    assert!((sx + sw - gx - gw).abs() <= 1.0);
    assert_eq!(rect(&rt, "annotation-effect-slider")[2], 108.0);
}

#[test]
fn redaction_trigger_and_every_choice_receive_pointer_clicks_over_canvas() {
    for screen in [[960.0, 640.0], [560.0, 640.0]] {
        let mut editor = Editor::still(shot([640, 400], 2.0), screen);
        editor.pick(Tool::Redact);
        let mut rt = runtime(editor);
        let triggers = [
            "annotation-mask",
            "annotation-mask-preview",
            "annotation-mask-chevron",
        ];
        assert!(rt.find("annotation-mask-name").is_none());
        for (index, target) in Redaction::ALL.into_iter().enumerate() {
            let trigger = triggers[index % triggers.len()];
            click(&mut rt, trigger);
            assert_eq!(rt.state.format.open, Some(Picker::Mask), "{trigger}");
            assert!(rt.find("annotation-popup").is_some());
            let key = item_key(index);
            let nodes = rt.elements();
            let item = nodes
                .iter()
                .find(|e| e.key.as_deref() == Some(key.as_str()))
                .unwrap();
            assert_eq!(item.label.as_deref(), Some(tr(target.name())));
            assert!(item.visible[2] >= item.rect[2] - 1.0 && item.visible[3] >= ITEM_HEIGHT - 1.0);
            click(&mut rt, &key);
            assert_eq!(rt.state.active_style().redaction, target);
            assert!(rt.find("annotation-popup").is_none());
            assert_eq!(
                rt.find("annotation-effect-slider").is_some(),
                target != Redaction::Black
            );
            assert!(rt.state.marks.is_empty());
        }
    }
}

#[test]
fn selected_text_trigger_shows_a_fixed_compact_sample_after_each_choice() {
    let mut editor = Editor::still(shot([640, 400], 2.0), [720.0, 480.0]);
    editor.pick(Tool::Select);
    assert!(!has_options(&editor));
    let mut ink = Ink::new(Tool::Text, [80.0, 100.0], Style::text());
    ink.text = "Example".into();
    editor.marks.push(Mark::Ink(ink));
    editor.select_mark(Some(0));
    assert!(has_options(&editor));
    let mut rt = runtime(editor);
    for (i, style) in TextStyle::ALL.into_iter().enumerate() {
        click(&mut rt, Picker::Text.key());
        assert!(rt.state.format.open == Some(Picker::Text));
        let nodes = rt.elements();
        let row = nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(item_key(i).as_str()))
            .unwrap();
        assert_eq!(row.label.as_deref(), Some(tr(style.name())));
        click(&mut rt, &item_key(i));
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(rt.state.active_style().text, style);
        assert!(rt.find("annotation-popup").is_none());
        let nodes = rt.elements();
        assert!(rt.find("annotation-text-style-name").is_none());
        let [x, y, w, h] = rt.presented("annotation-text-style-preview").unwrap().0;
        let trigger_w = rect(&rt, Picker::Text.key())[2];
        let expected_w = Picker::Text.width(rt.state.active_style(), rt.state.format.paint());
        assert!(
            (trigger_w - expected_w).abs() <= 1.0 && (trigger_w - 52.0).abs() <= 1.0,
            "{style:?} trigger width {trigger_w} vs expected {expected_w}"
        );
        assert!(
            nodes.iter().any(|e| {
                let [left, top, width, height] = e.visible;
                e.text.as_deref() == Some("Aa")
                    && width > 0.0
                    && height > 0.0
                    && (x..x + w).contains(&(left + width * 0.5))
                    && (y..y + h).contains(&(top + height * 0.5))
            }),
            "missing {style:?} sample"
        );
        assert_eq!(rt.find("annotation-background").is_some(), style.backed());
    }
    rt.state.pick(Tool::Crop);
    assert!(has_options(&rt.state));
    rt.state.pick(Tool::Select);
    assert!(!has_options(&rt.state));
}

#[test]
fn arrow_comment_switch_toggles_preference_and_shows_for_selected_arrows() {
    let mut rt = runtime(Editor::still(shot([640, 400], 2.0), [960.0, 640.0]));
    assert_eq!(rt.state.active_tool(), Tool::Arrow);
    assert!(!rt.state.arrow_comment());

    let nodes = rt.elements();
    let toggle = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(COMMENT))
        .expect("missing arrow comment switch");
    assert_eq!(toggle.role, "switch");
    assert_eq!(toggle.label.as_deref(), Some(tr("Comment on arrows")));
    assert!(!toggle.disabled);
    assert!((toggle.rect[2] - PILL_HEIGHT).abs() <= 1.0);
    assert!((toggle.rect[3] - PILL_HEIGHT).abs() <= 1.0);
    assert!(toggle.visible[2] >= PILL_HEIGHT - 1.0 && toggle.visible[3] >= PILL_HEIGHT - 1.0);
    assert!(rt.find("annotation-comment-switch").is_none());
    assert!(
        !nodes
            .iter()
            .any(|e| e.text.as_deref() == Some(tr("Comment on arrows"))),
        "arrow comment toggle should be icon-only"
    );

    let [gx, _, gw, _] = rect(&rt, "annotation-options");
    let [cx, _, cw, _] = rect(&rt, COMMENT);
    assert!((gw - options_width(&rt.state)).abs() <= 1.0);
    assert!((cx + cw - gx - gw).abs() <= 1.0);

    click(&mut rt, Picker::Color.key());
    assert_eq!(rt.state.format.open, Some(Picker::Color));
    click(&mut rt, COMMENT);
    assert!(rt.state.arrow_comment());
    assert!(rt.state.format.open.is_none());

    click(&mut rt, COMMENT);
    assert!(!rt.state.arrow_comment());

    let mut arrow = Ink::new(Tool::Arrow, [40.0, 50.0], Style::default());
    arrow.points.push([140.0, 90.0]);
    rt.update(|s: &mut Editor, tx| {
        s.marks.push(Mark::Ink(arrow));
        s.pick(Tool::Select);
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find(COMMENT).is_none());

    rt.update(|s: &mut Editor, tx| {
        s.select_mark(Some(0));
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find(COMMENT).is_some());
    click(&mut rt, COMMENT);
    assert!(rt.state.arrow_comment());
}

#[test]
fn crop_options_reset_and_done_buttons_control_crop_state() {
    let mut editor = Editor::still(shot([640, 400], 2.0), [960.0, 640.0]);
    editor.pick(Tool::Crop);
    let mut rt = runtime(editor);
    assert!(has_options(&rt.state));

    let nodes = rt.elements();
    let reset = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(CROP_RESET))
        .expect("missing crop reset button");
    let done = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(CROP_DONE))
        .expect("missing crop done button");
    assert_eq!(reset.label.as_deref(), Some(tr("Reset")));
    assert!(reset.disabled, "reset stays disabled with no crop");
    assert_eq!(done.label.as_deref(), Some(tr("Done")));
    assert!(!done.disabled);

    let [gx, _, gw, _] = rect(&rt, "annotation-options");
    let [dx, _, dw, _] = rect(&rt, CROP_DONE);
    assert!((gw - options_width(&rt.state)).abs() <= 1.0);
    assert!(dx + dw <= gx + gw + 1.0);

    rt.update(|s: &mut Editor, tx| {
        s.crop = Some([20.0, 20.0, 180.0, 140.0]);
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(CROP_RESET) && !e.disabled)
    );
    click(&mut rt, CROP_RESET);
    assert!(rt.state.crop.is_none());
    assert_eq!(rt.state.tool, Tool::Crop);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some(CROP_RESET) && e.disabled)
    );

    rt.update(|s: &mut Editor, tx| {
        s.crop = Some([20.0, 20.0, 180.0, 140.0]);
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.0);
    click(&mut rt, CROP_DONE);
    assert_eq!(rt.state.tool, Tool::Select);
    assert_eq!(rt.state.crop, Some([20.0, 20.0, 180.0, 140.0]));
    assert!(!has_options(&rt.state));
    assert!(rt.find(CROP_RESET).is_none());
    assert!(rt.find(CROP_DONE).is_none());
}

#[test]
fn shape_fill_toggle_disables_width_in_place_and_updates_selected_shape() {
    let mut editor = Editor::still(shot([640, 400], 2.0), [960.0, 640.0]);
    editor.pick(Tool::Box);
    let mut rt = runtime(editor);
    assert!(!rt.state.active_style().filled);

    let nodes = rt.elements();
    let fill = nodes
        .iter()
        .find(|e| e.key.as_deref() == Some(FILL))
        .expect("missing shape fill switch");
    assert_eq!(fill.role, "switch");
    assert_eq!(fill.label.as_deref(), Some(tr("Filled shape")));
    assert!(!fill.disabled);
    assert!((fill.rect[2] - PILL_HEIGHT).abs() <= 1.0);
    assert!((fill.rect[3] - PILL_HEIGHT).abs() <= 1.0);
    assert!(rt.find(Picker::Width.key()).is_some());

    let [gx, _, gw, _] = rect(&rt, "annotation-options");
    let [fx, _, fw, _] = rect(&rt, FILL);
    assert!((gw - options_width(&rt.state)).abs() <= 1.0);
    assert!((fx + fw - gx - gw).abs() <= 1.0);
    let shape_before = rect(&rt, Picker::Shape.key());
    let width_before = rect(&rt, Picker::Width.key());
    let fill_before = rect(&rt, FILL);

    click(&mut rt, Picker::Color.key());
    assert_eq!(rt.state.format.open, Some(Picker::Color));
    click(&mut rt, FILL);
    rt.frame(0.0);
    assert!(rt.state.active_style().filled);
    assert!(rt.state.format.open.is_none());
    assert_eq!(rect(&rt, Picker::Shape.key()), shape_before);
    assert_eq!(rect(&rt, FILL), fill_before);
    assert_eq!(rect(&rt, Picker::Width.key()), width_before);
    let width = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(Picker::Width.key()))
        .expect("Width stays in place");
    assert!(width.disabled, "filled box disables stroke width in place");
    assert!(width.layer_opacity < 0.5, "disabled trigger is muted");
    click(&mut rt, Picker::Width.key());
    rt.frame(0.0);
    assert!(
        rt.state.format.open.is_none(),
        "disabled Width trigger does not open a popup"
    );
    assert!(rt.find("annotation-popup").is_none());

    click(&mut rt, FILL);
    rt.frame(0.0);
    assert!(!rt.state.active_style().filled);
    assert!(rt.find(Picker::Width.key()).is_some());
    let width = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(Picker::Width.key()))
        .unwrap();
    assert!(!width.disabled);

    let mut shape = Ink::new(Tool::Box, [40.0, 50.0], Style::default());
    shape.points.push([140.0, 110.0]);
    rt.update(|s: &mut Editor, tx| {
        s.marks.push(Mark::Ink(shape));
        s.pick(Tool::Select);
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find(FILL).is_none());

    rt.update(|s: &mut Editor, tx| {
        s.select_mark(Some(0));
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.0);
    assert!(rt.find(FILL).is_some());
    let width_before = rect(&rt, Picker::Width.key());
    let shape_before = rect(&rt, Picker::Shape.key());
    assert!(rt.find(Picker::Width.key()).is_some());

    click(&mut rt, FILL);
    rt.frame(0.0);
    assert!(rt.state.active_style().filled);
    assert_eq!(rect(&rt, Picker::Width.key()), width_before);
    assert_eq!(rect(&rt, Picker::Shape.key()), shape_before);
    let width = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(Picker::Width.key()))
        .unwrap();
    assert!(width.disabled);
    assert!(matches!(
        rt.state.marks.as_slice(),
        [Mark::Ink(ink)] if ink.style.filled
    ));
}

#[test]
fn font_size_picker_renders_proportional_row_heights_across_all_sizes() {
    let mut editor = Editor::still(shot([640, 400], 2.0), [960.0, 640.0]);
    editor.pick(Tool::Text);
    let mut rt = runtime(editor);
    click(&mut rt, Picker::Font.key());
    assert_eq!(rt.state.format.open, Some(Picker::Font));

    let nodes = rt.elements();
    let row_h_for = |px: u16| {
        let index = FONT_SIZES
            .iter()
            .position(|&s| s == px)
            .expect("missing font size");
        let key = item_key(index);
        let item = nodes
            .iter()
            .find(|e| e.key.as_deref() == Some(key.as_str()))
            .unwrap_or_else(|| panic!("missing choice {key}"));
        assert!(
            (item.rect[3] - preview::font_row_height(px)).abs() <= 1.0,
            "{px}px row height {} vs expected {}",
            item.rect[3],
            preview::font_row_height(px)
        );
        let sample = nodes
            .iter()
            .find(|e| {
                e.text.as_deref() == Some("Aa")
                    && e.rect[1] >= item.rect[1] - 1.0
                    && e.rect[1] + e.rect[3] <= item.rect[1] + item.rect[3] + 1.0
            })
            .unwrap_or_else(|| panic!("missing Aa sample for {px}px"));
        (item.rect[3], sample.rect[3])
    };

    let (r10, s10) = row_h_for(10);
    let (r24, s24) = row_h_for(24);
    let (r72, s72) = row_h_for(72);
    let (r144, s144) = row_h_for(144);
    assert!(r10 < r24 && r24 < r72 && r72 < r144);
    assert!(s10 < s24 && s24 < s72 && s72 < s144);
}

fn set_tool(rt: &mut rune::Runtime<Editor>, tool: Tool) {
    rt.update(|s: &mut Editor, tx: &mut Tx| {
        s.pick(tool);
        tx.animated();
    });
    rt.settle_all();
    rt.frame(0.0);
}

fn choose(rt: &mut rune::Runtime<Editor>, picker: Picker, index: usize) {
    click(rt, picker.key());
    rt.settle_all();
    rt.frame(0.0);
    click(rt, &item_key(index));
    rt.settle_all();
    rt.frame(0.0);
}

fn set_active_style(rt: &mut rune::Runtime<Editor>, style: Style) {
    rt.update(|s: &mut Editor, tx: &mut Tx| {
        s.set_style(style);
        tx.animated();
    });
    rt.settle_all();
    rt.frame(0.0);
}

#[test]
fn color_and_size_slots_stay_locked_across_tools() {
    let mut rt = runtime(Editor::still(shot([640, 400], 2.0), [1200.0, 800.0]));
    let mut color_rect = None;
    let mut size_rect = None;
    for tool in [
        Tool::Pen,
        Tool::Line,
        Tool::Arrow,
        Tool::Box,
        Tool::Highlight,
        Tool::Text,
    ] {
        set_tool(&mut rt, tool);
        let options = rect(&rt, "annotation-options");
        let color = rect(&rt, Picker::Color.key());
        assert!((color[0] - options[0]).abs() <= 1.0, "{tool:?}: {color:?}");
        assert!((color[2] - 44.0).abs() <= 1.0, "{tool:?}: {color:?}");
        assert!(rt.find("annotation-color-name").is_none());
        match color_rect {
            Some(expected) => assert_eq!(color, expected, "{tool:?} Color shifted"),
            None => color_rect = Some(color),
        }
        if tool != Tool::Highlight {
            let picker = if tool == Tool::Text {
                Picker::Font
            } else {
                Picker::Width
            };
            let size = rect(&rt, picker.key());
            assert!(
                (size[0] - (options[0] + 44.0 + GAP)).abs() <= 1.0,
                "{tool:?}: {size:?} in {options:?}"
            );
            match size_rect {
                Some(expected) => assert_eq!(size, expected, "{tool:?} Size shifted"),
                None => size_rect = Some(size),
            }
        }
    }
    assert_eq!(color_rect.unwrap()[2], 44.0);
    assert!(size_rect.unwrap()[2] > 44.0);
}

#[test]
fn style_changes_never_shift_neighboring_controls() {
    let mut rt = runtime(Editor::still(shot([640, 400], 2.0), [1200.0, 800.0]));
    set_tool(&mut rt, Tool::Box);
    let box_keys = [
        Picker::Color.key(),
        Picker::Width.key(),
        Picker::Shape.key(),
        FILL,
    ];
    let baseline: Vec<[f32; 4]> = box_keys.iter().map(|key| rect(&rt, key)).collect();
    for (index, shape) in Shape::ALL
        .into_iter()
        .enumerate()
        .skip(1)
        .chain(std::iter::once((0, Shape::Rectangle)))
    {
        choose(&mut rt, Picker::Shape, index);
        assert_eq!(rt.state.active_style().shape, shape);
        for (key, expected) in box_keys.iter().zip(&baseline) {
            assert_eq!(&rect(&rt, key), expected, "Shape {shape:?} shifted {key}");
        }
    }

    let mut style = rt.state.active_style();
    style.size = 24;
    set_active_style(&mut rt, style);
    for (key, expected) in box_keys.iter().zip(&baseline) {
        assert_eq!(&rect(&rt, key), expected, "Width 24 shifted {key}");
    }
    style.size = 1;
    set_active_style(&mut rt, style);
    for (key, expected) in box_keys.iter().zip(&baseline) {
        assert_eq!(&rect(&rt, key), expected, "Width 1 shifted {key}");
    }
    choose(
        &mut rt,
        Picker::Width,
        WIDTHS.iter().position(|&w| w == 24).unwrap(),
    );
    assert_eq!(rt.state.active_style().size, 24);
    for (key, expected) in box_keys.iter().zip(&baseline) {
        assert_eq!(&rect(&rt, key), expected, "Width picker shifted {key}");
    }
    choose(&mut rt, Picker::Width, 0);
    assert_eq!(rt.state.active_style().size, 1);
    for (key, expected) in box_keys.iter().zip(&baseline) {
        assert_eq!(&rect(&rt, key), expected, "Width picker 1 shifted {key}");
    }

    set_tool(&mut rt, Tool::Text);
    let mut style = Style {
        size: 10,
        ..rt.state.active_style()
    };
    let text_keys = [Picker::Color.key(), Picker::Font.key(), Picker::Text.key()];
    let text_baseline: Vec<[f32; 4]> = text_keys.iter().map(|key| rect(&rt, key)).collect();
    set_active_style(&mut rt, style.clone());
    for (key, expected) in text_keys.iter().zip(&text_baseline) {
        assert_eq!(&rect(&rt, key), expected, "Font 10 shifted {key}");
    }
    style.size = 144;
    set_active_style(&mut rt, style);
    assert_eq!(rt.state.active_style().size, 144);
    for (key, expected) in text_keys.iter().zip(&text_baseline) {
        assert_eq!(&rect(&rt, key), expected, "Font 144 shifted {key}");
    }

    let mono = TextStyle::ALL
        .iter()
        .position(|text| *text == TextStyle::MonoLabel)
        .unwrap();
    choose(&mut rt, Picker::Text, mono);
    assert_eq!(rt.state.active_style().text, TextStyle::MonoLabel);
    for (key, expected) in text_keys.iter().zip(&text_baseline) {
        assert_eq!(&rect(&rt, key), expected, "Text style shifted {key}");
    }
    let background = rect(&rt, Picker::Background.key());
    assert!(
        background[0] > rect(&rt, Picker::Text.key())[0],
        "Background follows Text style"
    );
    choose(&mut rt, Picker::Text, 0);
    assert_eq!(rt.state.active_style().text, TextStyle::Standard);
    for (key, expected) in text_keys.iter().zip(&text_baseline) {
        assert_eq!(&rect(&rt, key), expected, "Back to Standard shifted {key}");
    }
    assert!(rt.find(Picker::Background.key()).is_none());

    set_tool(&mut rt, Tool::Redact);
    choose(&mut rt, Picker::Mask, 0);
    assert_eq!(rt.state.active_style().redaction, Redaction::Pixelate);
    let mask = rect(&rt, Picker::Mask.key());
    let slider = rect(&rt, "annotation-effect");
    let smooth = Redaction::ALL
        .iter()
        .position(|mode| *mode == Redaction::Smooth)
        .unwrap();
    choose(&mut rt, Picker::Mask, smooth);
    assert_eq!(rt.state.active_style().redaction, Redaction::Smooth);
    assert_eq!(rect(&rt, Picker::Mask.key()), mask);
    assert_eq!(rect(&rt, "annotation-effect"), slider);
    let black = Redaction::ALL
        .iter()
        .position(|mode| *mode == Redaction::Black)
        .unwrap();
    choose(&mut rt, Picker::Mask, black);
    assert_eq!(rt.state.active_style().redaction, Redaction::Black);
    assert_eq!(rect(&rt, Picker::Mask.key()), mask);
    assert!(rt.find("annotation-effect").is_none());
}

#[test]
fn highlight_color_picker_offers_a_2x5_grid_and_keyboard_navigation() {
    let mut editor = Editor::still(shot([640, 400], 2.0), [960.0, 640.0]);
    editor.pick(Tool::Highlight);
    let mut rt = runtime(editor);
    let options = rect(&rt, "annotation-options");
    let color = rect(&rt, Picker::Color.key());
    assert!((color[0] - options[0]).abs() <= 1.0);
    assert_eq!(color[2], 44.0);
    assert!(rt.find("annotation-color-name").is_none());
    assert!(rt.find("annotation-opacity").is_some());
    assert!(
        rt.find("highlighter-0").is_none(),
        "no inline highlighter row"
    );
    click(&mut rt, Picker::Color.key());
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(rt.state.format.open, Some(Picker::Color));
    let cells: Vec<[f32; 4]> = (0..HIGHLIGHTERS.len())
        .map(|i| rect(&rt, &item_key(i)))
        .collect();
    for row in 0..2 {
        for col in 1..5 {
            let a = cells[row * 5 + col - 1];
            let b = cells[row * 5 + col];
            assert!((a[1] - b[1]).abs() <= 1.0, "row {row}: {a:?} {b:?}");
            assert!(b[0] > a[0], "row {row}: {a:?} {b:?}");
        }
    }
    assert!(cells[5][1] > cells[0][1], "second row sits below first");
    assert!(rt.find("annotation-custom").is_some());
    let key0 = item_key(0);
    let key1 = item_key(1);
    let key6 = item_key(6);
    assert_eq!(rt.presented_focus_key(), Some(key0.as_str()));
    let right = rune::KeyEvent {
        key: rune::Key::Right,
        mods: rune::Mods::NONE,
    };
    rt.key(right);
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some(key1.as_str()));
    let down = rune::KeyEvent {
        key: rune::Key::Down,
        mods: rune::Mods::NONE,
    };
    rt.key(down);
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some(key6.as_str()));
    let enter = rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::NONE,
    };
    rt.key(enter);
    rt.frame(0.0);
    assert_eq!(rt.state.active_style().color, HIGHLIGHTERS[6].1);
    assert!(rt.find("annotation-popup").is_none());
}

#[test]
fn arrow_picker_stays_open_updates_defaults_and_selected_arrow_and_navigates() {
    use super::super::style::{ArrowCap, ArrowKind};
    let mut rt = runtime(Editor::still(shot([640, 400], 2.0), [1200.0, 800.0]));
    assert_eq!(rt.state.active_tool(), Tool::Arrow);
    let trigger = rect(&rt, Picker::Arrow.key());
    assert_eq!(trigger[2], 44.0);
    assert!(rt.find("annotation-arrow-name").is_none());

    // Open and verify 3 labeled radiogroups and all 11 choices fit.
    click(&mut rt, Picker::Arrow.key());
    rt.settle_all();
    rt.frame(0.0);
    assert_eq!(rt.state.format.open, Some(Picker::Arrow));
    let groups: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.role == "radiogroup")
        .filter_map(|e| e.label)
        .collect();
    assert_eq!(
        groups,
        vec![
            tr("Style").to_owned(),
            tr("Start cap").to_owned(),
            tr("End cap").to_owned(),
        ]
    );
    let popup = rect(&rt, "annotation-popup");
    let last = rect(&rt, &item_key(10));
    assert!(
        last[1] + last[3] <= popup[1] + popup[3] + 0.5,
        "last group fits without clipping: {last:?} in {popup:?}"
    );

    // Clicking kind (Curved=1), start cap (Dot=6), end cap (Triangle=9) keeps popup open.
    click(&mut rt, &item_key(1));
    assert_eq!(rt.state.format.open, Some(Picker::Arrow));
    assert_eq!(rt.state.active_style().arrow_kind, ArrowKind::Curved);
    click(&mut rt, &item_key(6));
    assert_eq!(rt.state.format.open, Some(Picker::Arrow));
    assert_eq!(rt.state.active_style().arrow_start, ArrowCap::Dot);
    click(&mut rt, &item_key(9));
    assert_eq!(rt.state.format.open, Some(Picker::Arrow));
    assert_eq!(rt.state.active_style().arrow_end, ArrowCap::Triangle);

    // Escape closes the popover.
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert!(rt.find("annotation-popup").is_none());

    // Selecting an existing arrow updates it with 1 undo step per click and
    // leaves the Arrow tool's default unchanged when in Select.
    let mut mark = Ink::new(Tool::Arrow, [40.0, 50.0], Style::default());
    mark.points = vec![[40.0, 50.0], [180.0, 120.0]];
    rt.update(|s: &mut Editor, tx| {
        s.commit_mark(Mark::Ink(mark));
        s.pick(Tool::Select);
        s.select_mark(Some(0));
        tx.animated();
    });
    rt.settle_all();
    rt.frame(0.0);
    let history = rt.state.undo_stack.len();

    click(&mut rt, Picker::Arrow.key());
    rt.settle_all();
    rt.frame(0.0);
    // Keyboard: Right -> Curved (1), Down -> Start Chevron (4), Enter applies & stays open.
    rt.key(rune::KeyEvent {
        key: rune::Key::Right,
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some(item_key(1).as_str()));
    rt.key(rune::KeyEvent {
        key: rune::Key::Down,
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some(item_key(4).as_str()));
    rt.key(rune::KeyEvent {
        key: rune::Key::Enter,
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(rt.state.format.open, Some(Picker::Arrow));
    assert_eq!(rt.state.active_style().arrow_start, ArrowCap::Chevron);
    assert_eq!(rt.state.undo_stack.len(), history + 1);

    // Command key (Cmd+Z) closes the popup and is not swallowed by format_key.
    let cmd_z = rune::KeyEvent {
        key: rune::Key::Command('z'),
        mods: rune::Mods::CMD,
    };
    let mut tx = Tx::default();
    assert!(!rt.state.format_key(&cmd_z, &mut tx));
    assert!(rt.state.format.open.is_none());
    rt.state.undo();
    let Mark::Ink(restored) = &rt.state.marks[0] else {
        panic!("expected arrow");
    };
    assert_eq!(restored.style.arrow_start, ArrowCap::None);

    // Line tool does not show Picker::Arrow.
    set_tool(&mut rt, Tool::Line);
    assert!(rt.find(Picker::Arrow.key()).is_none());
}

#[test]
fn step_tool_places_markers_and_its_buttons_set_the_first_number() {
    let mut s = Editor::still(shot([1440, 500], 1.0), [1680.0, 900.0]);
    s.steps_override = true;
    let mut rt = runtime(s);
    click(&mut rt, "tool-N");
    assert_eq!(rt.state.active_tool(), Tool::Step);
    rt.settle_all();
    rt.frame(0.0);
    for x in [0.25, 0.5] {
        let [ix, iy, iw, ih] = rect(&rt, "shot");
        rt.pointer_down(ix + iw * x, iy + ih * 0.5);
        rt.frame(0.0);
        rt.pointer_up(ix + iw * x, iy + ih * 0.5);
        rt.frame(0.0);
    }
    for _ in 0..3 {
        click(&mut rt, "annotation-first-step-up");
    }
    click(&mut rt, "annotation-first-step-down");
    let numbers: Vec<_> = rt
        .state
        .marks
        .iter()
        .map(|mark| match mark {
            super::super::marks::Mark::Ink(ink) => ink.text.as_str(),
            super::super::marks::Mark::Image(_) => "image",
        })
        .collect();
    assert_eq!(numbers, ["3", "4"]);
    rt.settle_all();
    rt.frame(0.0);
    let [gx, _, gw, _] = rect(&rt, "annotation-options");
    let [x, _, w, _] = rect(&rt, "annotation-first-step-group");
    assert!(
        (x + w - gx - gw).abs() <= 1.0,
        "the strip fits its controls"
    );
}
