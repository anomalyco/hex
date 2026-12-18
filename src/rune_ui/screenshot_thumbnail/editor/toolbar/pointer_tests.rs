use super::super::{
    marks::{Ink, Mark},
    style::TextStyle,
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
    assert!(!has_options(&rt.state));
}
