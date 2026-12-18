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
    let tail = anchor(&l, arrow(&s.marks[0]).unwrap());
    assert_eq!(tail, [l.image[0] + 20.0 * l.fit, l.image[1] + 30.0 * l.fit]);
    let [left, bottom, width, _] = l.footer;
    for point in [[left, bottom], [left + width, l.image[1]], tail] {
        let [x, y, w, h] = bubble_rect(&l, point);
        assert!(x >= left && x + w <= left + width);
        assert!(y >= 0.0 && y + h <= bottom);
    }
    s.toggle_notes_panel(Popup::Marks);
    assert!(!s.note_open());
    assert_eq!(overlay(&s, &l).len(), 1);
    s.toggle_help();
    assert!(s.notes.popup == Popup::Help);
    key(&mut s, Key::Escape);
    assert!(overlay(&s, &l).is_empty());
}

#[test]
fn outside_press_commits_once_and_footer_triggers_toggle_once() {
    fn panel(s: &Editor, _: &mut rune::Cx<Editor>) -> El {
        let l = s.layout();
        let [x, y, w, h] = l.panel;
        el().w_full().h_full().child(
            el().absolute(x, y)
                .size(w, h)
                .hit()
                .child(footer(s, &l))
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

    let mut s = editor();
    s.screen = [720.0, 300.0];
    key(&mut s, Key::Text("Local".into()));
    let mut rt = crate::rune_ui::offscreen::runtime(
        s,
        panel,
        (720.0, 300.0),
        rune::Env::new(true, 1.0),
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.frame(0.0);
    rt.frame(0.0);
    let ([left, top, w, h], _) = rt.presented("marks-footer").unwrap();
    let mut edge = left;
    for name in ["marks-hint", "marks", "delete-mark", "shortcuts"] {
        let ([x, y, width, height], _) = rt.presented(name).unwrap();
        assert!(width > 0.0 && x >= edge && x + width <= left + w, "{name}");
        assert!(height > 0.0 && y >= top && y + height <= top + h, "{name}");
        edge = x + width;
    }
    click(&mut rt, FIELD);
    assert!(rt.state.note_open());
    click(&mut rt, "marks-hint");
    assert_eq!(comment(&rt.state), "Local");
    assert_eq!(rt.state.undo_stack.len(), 1);
    for (name, popup) in [("marks", Popup::Marks), ("shortcuts", Popup::Help)] {
        click(&mut rt, name);
        assert!(rt.state.notes.popup == popup);
        click(&mut rt, name);
        assert!(rt.state.notes.popup == Popup::Closed);
        click(&mut rt, name);
        click(&mut rt, "marks-hint");
        assert!(rt.state.notes.popup == Popup::Closed);
    }
    click(&mut rt, "marks");
    click(&mut rt, "shortcuts");
    assert!(rt.state.notes.popup == Popup::Help);
    assert_eq!(rt.state.undo_stack.len(), 1);
}
