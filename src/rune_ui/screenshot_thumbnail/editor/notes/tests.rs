use super::super::style::Style;
use super::super::tests::shot;
use super::*;

fn editor() -> Editor {
    let mut s = Editor::still(shot([200, 100], 2.0), [900.0, 600.0]);
    let mut ink = Ink::new(Tool::Arrow, [20.0, 30.0], Style::default());
    ink.points = vec![[20.0, 30.0], [160.0, 70.0]];
    s.marks.push(Mark::Ink(ink));
    s.open_note(0);
    s
}

fn key(s: &mut Editor, key: Key) {
    let event = KeyEvent {
        key,
        mods: rune::Mods::default(),
    };
    assert!(s.note_key(&event, &mut Tx::default()));
}

fn comment(s: &Editor) -> &str {
    &arrow(&s.marks[0]).unwrap().comment
}

#[test]
fn return_commits_once_escape_discards_and_outside_press_saves() {
    let mut s = editor();
    key(&mut s, Key::Text("  Café  ".into()));
    key(&mut s, Key::Enter);
    assert_eq!(comment(&s), "Café");
    assert!(!s.note_open());
    s.open_note(0);
    assert_eq!(s.notes.field.selected(), "Café");
    key(&mut s, Key::Text("Draft".into()));
    key(&mut s, Key::Escape);
    assert_eq!(comment(&s), "Café");
    s.open_note(0);
    s.close_note(true);
    assert_eq!(s.undo_stack.len(), 1);
    s.open_note(0);
    key(&mut s, Key::Text("Revised".into()));
    s.close_note(true);
    assert_eq!(comment(&s), "Revised");
    s.undo();
    assert_eq!(comment(&s), "Café");
    s.redo();
    assert_eq!(comment(&s), "Revised");
}

#[test]
fn delete_comment_keeps_arrow_and_deleting_arrow_restores_both_on_undo() {
    let mut s = editor();
    key(&mut s, Key::Text("Remove me".into()));
    key(&mut s, Key::Enter);
    s.open_note(0);
    key(&mut s, Key::Backspace);
    assert!(!s.note_open());
    assert_eq!(comment(&s), "");
    s.undo();
    assert_eq!(comment(&s), "Remove me");
    s.open_note(0);
    key(&mut s, Key::Text("Unsaved".into()));
    s.delete_from_panel(0);
    assert!(s.marks.is_empty());
    assert!(!s.note_open());
    s.undo();
    assert_eq!(comment(&s), "Remove me");
}

#[test]
fn blank_comment_does_not_add_a_history_step_or_pin() {
    let mut s = editor();
    key(&mut s, Key::Backspace);
    assert!(s.note_open());
    key(&mut s, Key::Text("   ".into()));
    key(&mut s, Key::Enter);
    assert!(s.undo_stack.is_empty());
    assert!(overlay(&s, &s.layout()).is_empty());
    s.open_note(0);
    key(&mut s, Key::Text("a".repeat(499) + "😀"));
    key(&mut s, Key::Enter);
    assert_eq!(comment(&s), "a".repeat(499));
    assert_eq!(overlay(&s, &s.layout()).len(), 1);
}

#[test]
fn pins_follow_the_tail_and_popups_stay_inside_narrow_panels() {
    let mut s = editor();
    s.notes.set_paint(Paint::new(true, 2.0));
    let l = s.layout();
    let tail = anchor(
        &l,
        visible_tail(s.viewport(), arrow(&s.marks[0]).unwrap()).unwrap(),
    );
    assert_eq!(tail, [l.image[0] + 20.0 * l.fit, l.image[1] + 30.0 * l.fit]);
    let [_, top, width, height] = l.panel;
    for expanded in [false, true] {
        for point in [[0.0, height], [width, l.image[1]], tail] {
            let [x, y, w, h] = bubble_rect(&s, &l, point, expanded);
            assert!(x >= 0.0 && x + w <= width);
            assert!(top + y >= 0.0 && top + y + h <= s.screen[1]);
        }
    }
    assert!(bubble_rect(&s, &l, tail, false)[3] < bubble_rect(&s, &l, tail, true)[3]);
    s.toggle_notes_panel(Popup::Marks);
    assert!(!s.note_open());
    assert_eq!(overlay(&s, &l).len(), 1);
    s.toggle_help();
    assert!(s.notes.popup == Popup::Help);
    key(&mut s, Key::Escape);
    assert!(overlay(&s, &l).is_empty());
}

#[test]
fn crop_offsets_the_tail_and_hides_outside_comments_until_crop_is_reopened() {
    let mut s = editor();
    key(&mut s, Key::Text("Local".into()));
    key(&mut s, Key::Enter);
    s.crop = Some([10.0, 15.0, 60.0, 50.0]);
    let l = s.layout();
    let tail = visible_tail(s.viewport(), arrow(&s.marks[0]).unwrap()).unwrap();
    assert_eq!(
        anchor(&l, tail),
        [l.image[0] + 10.0 * l.fit, l.image[1] + 15.0 * l.fit]
    );
    assert_eq!(overlay(&s, &l).len(), 1);
    s.crop = Some([30.0, 15.0, 60.0, 50.0]);
    assert!(overlay(&s, &s.layout()).is_empty());
    s.open_note(0);
    assert!(!s.note_open());
    s.pick(Tool::Crop);
    assert_eq!(overlay(&s, &s.layout()).len(), 1);
    assert_eq!(comment(&s), "Local");
}

#[test]
fn shallow_panels_anchor_menus_to_the_trigger_and_flip_near_the_display_edge() {
    let mut s = editor();
    s.toggle_help();
    let l = s.layout();
    let [px, py, ..] = l.panel;
    for top in [8.0, s.screen[1] - 40.0] {
        s.notes.trigger = [650.0, top, 28.0, 28.0];
        let [x, y, w, h] = menus::placement(&s, &l, 12);
        assert_eq!(px + x + w, 678.0);
        assert!(py + y >= 0.0 && py + y + h <= s.screen[1]);
        if top == 8.0 {
            assert!(py + y >= top + 28.0);
        } else {
            assert!(py + y + h <= top);
        }
    }
}

fn panel(s: &Editor, _: &mut rune::Cx<Editor>) -> El {
    let l = s.layout();
    let [x, y, w, h] = l.panel;
    el().w_full().h_full().child(
        el().absolute(x, y)
            .size(w, h)
            .hit()
            .child(
                el().key("outside")
                    .absolute(4.0, 4.0)
                    .size(16.0, 16.0)
                    .hit(),
            )
            .child(more(s.notes.paint(), s).absolute(w - 64.0, 8.0))
            .children(overlay(s, &l)),
    )
}

fn click(rt: &mut rune::Runtime<Editor>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

fn runtime(s: Editor) -> rune::Runtime<Editor> {
    let mut rt = crate::rune_ui::offscreen::runtime(
        s,
        panel,
        (720.0, 300.0),
        rune::Env::new(true, 1.0),
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    rt.frame(0.0);
    rt
}

#[test]
fn comment_popup_inlines_save_when_empty_and_expands_below_when_non_empty() {
    let mut s = editor();
    s.screen = [720.0, 300.0];
    let mut rt = runtime(s);
    assert!(rt.find("delete-arrow").is_none());
    assert!(rt.find("delete-comment").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|item| item.key.as_deref() == Some("save-comment") && item.disabled)
    );
    let ([_, _, _, compact_h], _) = rt.presented("comment-0").unwrap();
    let ([ix, iy, iw, _], _) = rt.presented(FIELD).unwrap();
    let ([sx, sy, sw, sh], _) = rt.presented("save-comment").unwrap();
    assert!(sx >= ix + iw - 1.0);
    assert!((sy - iy).abs() <= 4.0);
    assert!((sw - sh).abs() <= 0.5);

    rt.update(|s: &mut Editor, tx| {
        key(s, Key::Text("Saved note".into()));
        tx.animated();
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("delete-arrow").is_none());
    assert!(rt.find("delete-comment").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|item| item.key.as_deref() == Some("save-comment") && !item.disabled)
    );
    let ([_, _, _, expanded_h], _) = rt.presented("comment-0").unwrap();
    assert!(expanded_h > compact_h);
    let ([ix, iy, iw, ih], _) = rt.presented(FIELD).unwrap();
    let ([sx, sy, sw, _], _) = rt.presented("save-comment").unwrap();
    assert!(sy >= iy + ih);
    assert!((sx + sw - (ix + iw)).abs() <= 1.0);

    click(&mut rt, "save-comment");
    assert!(!rt.state.note_open());
    assert_eq!(comment(&rt.state), "Saved note");

    rt.update(|s: &mut Editor, tx| {
        s.open_note(0);
        tx.animated();
    });
    rt.settle_all();
    rt.frame(0.0);
    assert!(rt.find("delete-arrow").is_none());
    let ([ix, iy, iw, ih], _) = rt.presented(FIELD).unwrap();
    let ([dx, dy, dw, _], _) = rt.presented("delete-comment").unwrap();
    let ([sx, sy, sw, _], _) = rt.presented("save-comment").unwrap();
    assert!(sy >= iy + ih);
    assert!(dy >= iy + ih);
    assert!(dx + dw <= sx);
    assert!((sx + sw - (ix + iw)).abs() <= 1.0);
}

#[test]
fn outside_press_commits_once_and_more_dismisses_each_panel() {
    let mut s = editor();
    s.screen = [720.0, 300.0];
    key(&mut s, Key::Text("Local".into()));
    let mut rt = runtime(s);
    assert!(rt.find("marks").is_none());
    let ([x, y, w, h], _) = rt.presented(MORE).unwrap();
    assert_eq!([w, h], [28.0, 28.0]);
    click(&mut rt, FIELD);
    assert!(rt.state.note_open());
    click(&mut rt, MORE);
    assert!(rt.state.notes.popup == Popup::More);
    let ([left, top, width, _], _) = rt.presented("markup-menu").unwrap();
    assert_eq!(left + width, x + w);
    assert!(top >= y + h);
    assert_eq!(comment(&rt.state), "Local");
    assert_eq!(rt.state.undo_stack.len(), 1);
    click(&mut rt, MORE);
    assert!(rt.state.notes.popup == Popup::Closed);
    for (name, popup) in [("marks", Popup::Marks), ("shortcuts", Popup::Help)] {
        click(&mut rt, MORE);
        click(&mut rt, name);
        assert!(rt.state.notes.popup == popup);
        click(&mut rt, MORE);
        assert!(rt.state.notes.popup == Popup::Closed);
        click(&mut rt, MORE);
        click(&mut rt, name);
        click(&mut rt, "outside");
        assert!(rt.state.notes.popup == Popup::Closed);
    }
    click(&mut rt, MORE);
    click(&mut rt, "marks");
    click(&mut rt, "pick-0");
    assert_eq!(rt.state.selected_index(), Some(0));
    assert_eq!(rt.state.undo_stack.len(), 1);
    click(&mut rt, MORE);
    click(&mut rt, "delete-mark");
    assert!(rt.state.marks.is_empty());
    assert!(rt.state.notes.popup == Popup::Closed);
    click(&mut rt, MORE);
    assert!(
        rt.elements()
            .iter()
            .any(|item| item.key.as_deref() == Some("delete-mark") && item.disabled)
    );
    rt.key(KeyEvent {
        key: Key::Down,
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(rt.presented_focus_key(), Some("shortcuts"));
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert!(rt.state.notes.popup == Popup::Closed);
    assert_eq!(rt.presented_focus_key(), Some(MORE));
}

#[test]
fn dragging_selected_arrow_comment_pin_moves_whole_arrow_not_start_handle() {
    let mut s = editor();
    s.screen = [720.0, 300.0];
    key(&mut s, Key::Text("Pin".into()));
    key(&mut s, Key::Enter);
    s.pick(Tool::Select);
    s.select_mark(Some(0));
    let mut rt = runtime(s);
    let (x, y) = rt.find("comment-pin-0").expect("missing comment pin");
    rt.pointer_down(x, y);
    rt.frame(0.0);
    rt.pointer_move(x + 20.0, y + 10.0);
    rt.frame(0.0);
    rt.pointer_up(x + 20.0, y + 10.0);
    rt.frame(0.0);
    let pts = &arrow(&rt.state.marks[0]).unwrap().points;
    let dx = pts[0][0] - 20.0;
    let dy = pts[0][1] - 30.0;
    assert!(dx > 5.0 && dy > 2.0, "pin drag moved start: {pts:?}");
    assert!(
        (pts[1][0] - (160.0 + dx)).abs() < 0.01 && (pts[1][1] - (70.0 + dy)).abs() < 0.01,
        "end moved by the same delta as start: {pts:?}"
    );
}
