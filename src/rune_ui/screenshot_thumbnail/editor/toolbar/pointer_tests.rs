use super::super::{
    marks::{Ink, Mark},
    style::{FONT_SIZES, TextStyle},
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
    for screen in [[960.0, 640.0], [400.0, 360.0]] {
        let mut editor = Editor::still(shot([640, 400], 2.0), screen);
        editor.pick(Tool::Redact);
        let mut rt = runtime(editor);
        let triggers = [
            "annotation-mask",
            "annotation-mask-preview",
            "annotation-mask-name",
            "annotation-mask-chevron",
        ];
        for (index, target) in Redaction::ALL.into_iter().enumerate() {
            let trigger = triggers[index];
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
fn selected_text_trigger_shows_current_sample_and_name_after_each_choice() {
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
        click(&mut rt, &item_key(i));
        rt.settle_all();
        rt.frame(0.0);
        assert_eq!(rt.state.active_style().text, style);
        assert!(rt.find("annotation-popup").is_none());
        let nodes = rt.elements();
        let name = nodes
            .iter()
            .find(|e| e.key.as_deref() == Some("annotation-text-style-name"))
            .unwrap();
        assert_eq!(name.text.as_deref(), Some(tr(style.name())));
        assert!(name.visible[2] > 0.0 && !name.text_cut);
        let [x, y, w, h] = rt.presented("annotation-text-style-preview").unwrap().0;
        let trigger_w = rect(&rt, Picker::Text.key())[2];
        let expected_w = Picker::Text.width(rt.state.active_style(), rt.state.format.paint());
        assert!(
            (trigger_w - expected_w).abs() <= 1.0 && trigger_w < 144.0,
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
    assert!((toggle.rect[2] - ITEM_HEIGHT).abs() <= 1.0);
    assert!((toggle.rect[3] - ITEM_HEIGHT).abs() <= 1.0);
    assert!(toggle.visible[2] >= ITEM_HEIGHT - 1.0 && toggle.visible[3] >= ITEM_HEIGHT - 1.0);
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
fn shape_fill_toggle_hides_width_and_updates_selected_shape() {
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
    assert!((fill.rect[2] - ITEM_HEIGHT).abs() <= 1.0);
    assert!((fill.rect[3] - ITEM_HEIGHT).abs() <= 1.0);
    assert!(rt.find(Picker::Width.key()).is_some());

    let [gx, _, gw, _] = rect(&rt, "annotation-options");
    let [fx, _, fw, _] = rect(&rt, FILL);
    assert!((gw - options_width(&rt.state)).abs() <= 1.0);
    assert!((fx + fw - gx - gw).abs() <= 1.0);

    click(&mut rt, Picker::Color.key());
    assert_eq!(rt.state.format.open, Some(Picker::Color));
    click(&mut rt, FILL);
    assert!(rt.state.active_style().filled);
    assert!(rt.state.format.open.is_none());
    assert!(rt.find(Picker::Width.key()).is_none());

    click(&mut rt, FILL);
    assert!(!rt.state.active_style().filled);
    assert!(rt.find(Picker::Width.key()).is_some());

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
    assert!(rt.find(Picker::Width.key()).is_some());

    click(&mut rt, FILL);
    assert!(rt.state.active_style().filled);
    assert!(rt.find(Picker::Width.key()).is_none());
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
