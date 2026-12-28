use rune::Mods;

use super::layout::{EDGE_INSET_PT, MIN_START_WIDTH_PT, clamp_span, content_bounds, min_width};
use super::*;

fn key(editor: &mut Editor, key: Key) {
    key_mods(editor, key, Mods::default());
}

fn key_mods(editor: &mut Editor, key: Key, mods: Mods) {
    let event = KeyEvent { key, mods };
    assert!(editor.text_key(&event, &mut Tx::default()));
}

fn draft_with_lab(enabled: bool) -> Editor {
    let mut editor = Editor {
        v11_override: Some(enabled),
        ..Editor::default()
    };
    editor.load(super::super::tests::shot([400, 160], 1.0), [960.0, 640.0]);
    editor.pick(Tool::Text);
    editor.start_text([30.0, 40.0], None);
    editor
}

fn draft() -> Editor {
    draft_with_lab(true)
}

fn runtime(editor: Editor) -> rune::Runtime<Editor> {
    crate::rune_ui::offscreen::runtime(
        editor,
        |s, _| el().size(400.0, 160.0).children(s.typing_el(1.0, 1.0)),
        (400.0, 160.0),
        rune::Env::new(false, 1.0),
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    )
}

fn ink_at(editor: &Editor, index: usize) -> &Ink {
    let Some(Mark::Ink(ink)) = editor.marks.get(index) else {
        panic!("expected ink at {index}");
    };
    ink
}

#[test]
fn legacy_draft_leaves_commit_and_undo_to_the_overlay() {
    let mut rt = runtime(draft_with_lab(false));
    let send = |rt: &mut rune::Runtime<Editor>, key: Key| {
        let mods = if matches!(key, Key::Command(_)) {
            Mods::CMD
        } else {
            Mods::NONE
        };
        rt.update(move |s, tx| {
            assert!(super::super::on_key(s, &KeyEvent { key, mods }, tx));
        });
        rt.frame(0.0);
    };
    rt.frame(0.0);
    for (i, end) in [Key::Enter, Key::Escape, Key::Command('z')]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            rt.update(|s, _| s.start_text([30.0, 40.0], None));
        }
        send(&mut rt, Key::Text("Hi!".into()));
        send(&mut rt, Key::Backspace);
        assert_eq!(rt.state.typing.as_ref().unwrap().1, "Hi");
        assert!(!rt.state.writing.edit.focused);
        assert!(rt.find(FIELD).is_none());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("Hi"))
        );
        send(&mut rt, end);
        assert!(rt.state.typing.is_none());
        assert_eq!(rt.state.marks.len(), (i + 1).min(2));
    }
    assert!(
        rt.state
            .marks
            .iter()
            .all(|m| matches!(m, Mark::Ink(ink) if ink.text == "Hi"))
    );
}

#[test]
fn rune_focuses_the_empty_field_and_return_submits_only_after_ime_commit() {
    let mut rt = runtime(draft());
    let enter = KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    };
    let field = |rt: &rune::Runtime<Editor>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(FIELD))
            .expect("mounted text field")
    };
    rt.frame(0.0);
    let empty = field(&rt);
    assert!(empty.focused);
    assert!(empty.caret.is_some());
    rt.ime(rune::Ime::Preedit("に".into(), Some((3, 3)), vec![]));
    rt.frame(0.0);
    assert!(rt.state.writing.edit.is_composing());
    assert_eq!(field(&rt).preedit_range, Some([0, 3]));
    rt.key(enter.clone());
    assert!(rt.state.marks.is_empty());
    rt.ime(rune::Ime::Commit("日".into()));
    rt.frame(0.0);
    assert_eq!(rt.state.typing.as_ref().unwrap().1, "日");
    assert_eq!(field(&rt).edit_range, Some([3, 3]));
    rt.key(enter);
    rt.frame(0.0);
    assert!(rt.find(FIELD).is_none());
    assert!(matches!(rt.state.marks.as_slice(), [Mark::Ink(ink)] if ink.text == "日"));
}

#[test]
fn selection_replaces_unicode_and_escape_commits_or_reverts_when_cleared() {
    let mut editor = draft();
    key(&mut editor, Key::Text("日👩‍💻".into()));
    key(&mut editor, Key::Backspace);
    assert_eq!(editor.typing.as_ref().unwrap().1, "日");
    key(&mut editor, Key::Enter);
    let saved = editor.marks.clone();

    // Re-editing and clearing to whitespace then pressing Escape reverts.
    editor.pick(Tool::Select);
    editor.start_text([0.0; 2], Some(0));
    assert_eq!(editor.writing.edit.selected(), "日");
    key(&mut editor, Key::Text("   ".into()));
    editor.writing.style.text = TextStyle::Pill;
    key(&mut editor, Key::Escape);
    assert!(editor.typing.is_none());
    assert_eq!(editor.writing.index, None);
    assert_eq!(editor.tool, Tool::Select);
    assert_eq!(editor.marks, saved);
    assert_eq!(editor.undo_stack.len(), 1);

    // Re-editing to non-empty text then pressing Escape commits and keeps Select.
    editor.start_text([0.0; 2], Some(0));
    key(&mut editor, Key::Text("replacement".into()));
    editor.writing.style.text = TextStyle::Pill;
    key(&mut editor, Key::Escape);
    assert!(editor.typing.is_none());
    assert_eq!(editor.tool, Tool::Select);
    assert_eq!(ink_at(&editor, 0).text, "replacement");
    assert_eq!(ink_at(&editor, 0).style.text, TextStyle::Pill);
    assert_eq!(editor.undo_stack.len(), 2);
}

#[test]
fn committing_a_revision_preserves_anchor_and_undo_restores_the_original() {
    let mut editor = draft();
    key(&mut editor, Key::Text("first".into()));
    editor.finish_typing();
    let saved = editor.marks.clone();
    editor.pick(Tool::Select);
    editor.start_text([200.0; 2], Some(0));
    key(&mut editor, Key::Text(" second ".into()));
    editor.writing.style.text = TextStyle::MonoLabel;
    editor.finish_typing();
    let mark = ink_at(&editor, 0);
    assert_eq!(mark.points[0], [30.0, 40.0]);
    assert_eq!(mark.text, "second");
    assert_eq!(mark.style.text, TextStyle::MonoLabel);
    editor.undo();
    assert_eq!(editor.marks, saved);
}

#[test]
fn composition_stays_live_and_commit_obeys_utf16_limit() {
    let mut editor = draft();
    key(&mut editor, Key::Text("a".repeat(499)));
    editor
        .writing
        .edit
        .ime(&rune::Ime::Preedit("かな".into(), None, vec![]));
    key(&mut editor, Key::Enter);
    assert!(editor.writing.edit.display().0.ends_with("かな"));
    assert!(editor.marks.is_empty());
    // Escape during IME composition is also ignored.
    key(&mut editor, Key::Escape);
    assert!(editor.typing.is_some());
    assert!(editor.marks.is_empty());
    editor.finish_typing();
    let mark = ink_at(&editor, 0);
    assert_eq!(mark.text.encode_utf16().count(), 500);
    assert!(mark.text.ends_with('か'));
}

#[test]
fn blank_drafts_discard_and_nonempty_escape_commits_keeping_text_tool() {
    let mut editor = draft();
    key(&mut editor, Key::Text("   ".into()));
    key(&mut editor, Key::Enter);
    assert!(editor.marks.is_empty());
    assert!(editor.undo_stack.is_empty());

    // Empty/whitespace Escape discards draft and its style change without history.
    editor.start_text([30.0, 40.0], None);
    editor.set_style(Style {
        text: TextStyle::Pill,
        ..editor.active_style()
    });
    key(&mut editor, Key::Text("  ".into()));
    key(&mut editor, Key::Escape);
    assert!(editor.typing.is_none());
    assert!(editor.marks.is_empty());
    assert!(editor.undo_stack.is_empty());
    assert_eq!(editor.tool, Tool::Text);
    assert_eq!(editor.active_style().text, Style::text().text);

    // Non-empty Escape commits, pushes undo, and keeps Tool::Text selected.
    editor.start_text([30.0, 40.0], None);
    key(&mut editor, Key::Text("keep me".into()));
    key(&mut editor, Key::Escape);
    assert!(editor.typing.is_none());
    assert_eq!(editor.tool, Tool::Text);
    assert_eq!(editor.marks.len(), 1);
    assert_eq!(ink_at(&editor, 0).text, "keep me");
    assert_eq!(editor.undo_stack.len(), 1);
}

#[test]
fn shift_and_alt_enter_insert_newline_and_enter_commits_both_paths() {
    // Unfocused `text_key` path.
    let mut editor = draft();
    key(&mut editor, Key::Text("one".into()));
    key_mods(&mut editor, Key::Enter, Mods::SHIFT);
    key(&mut editor, Key::Text("two".into()));
    key_mods(&mut editor, Key::Enter, Mods::ALT);
    key(&mut editor, Key::Text("three".into()));
    assert_eq!(editor.typing.as_ref().unwrap().1, "one\ntwo\nthree");
    key(&mut editor, Key::Enter);
    assert_eq!(ink_at(&editor, 0).text, "one\ntwo\nthree");

    // Focused Rune `text_input` path.
    let mut rt = runtime(draft());
    rt.frame(0.0);
    rt.key(KeyEvent {
        key: Key::Text("alpha".into()),
        mods: Mods::NONE,
    });
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::SHIFT,
    });
    rt.key(KeyEvent {
        key: Key::Text("beta".into()),
        mods: Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(rt.state.typing.as_ref().unwrap().1, "alpha\nbeta");
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(0.0);
    assert!(rt.state.typing.is_none());
    assert_eq!(ink_at(&rt.state, 0).text, "alpha\nbeta");
}

#[test]
fn wrapping_layout_bounds_hit_test_and_trailing_newline() {
    let style = Style::text();
    let face = font(style, 1.0);
    let sample = "alpha beta gamma delta epsilon zeta";
    let wide = measure(sample, style, 1.0, None);
    assert!(!wide.wrapped && !wide.multiline);
    assert_eq!(wide.height, face.line_height);

    let wrapped = measure(sample, style, 1.0, Some(120.0));
    assert!(wrapped.wrapped && wrapped.multiline);
    assert!(wrapped.width <= 121.0, "got {}", wrapped.width);
    assert!(wrapped.height >= face.line_height * 2.0 - 0.5);

    // Long unbroken URL breaks inside max_width via wrap_anywhere.
    let url = "https://example.com/very/long/unbroken/path/segment/without/spaces";
    let url_m = measure(url, style, 1.0, Some(140.0));
    assert!(url_m.wrapped && url_m.width <= 141.0, "{url_m:?}");

    // Non-positive and non-finite widths never invoke CSS min-content.
    assert!(!measure(sample, style, 1.0, Some(0.0)).wrapped);
    assert!(!measure(sample, style, 1.0, Some(f32::NAN)).wrapped);

    // Trailing newline immediately reserves the next line for the caret.
    let trailing = measure("alpha\n", style, 1.0, None);
    assert!(trailing.multiline);
    assert!(trailing.height >= face.line_height * 2.0 - 0.5);

    // Backed styles include padding around the wrapped box and update hit-testing.
    for (kind, px_ratio) in [(TextStyle::Label, 0.32), (TextStyle::Pill, 0.56)] {
        let backed = Style {
            text: kind,
            ..style
        };
        let mut ink = Ink::new(Tool::Text, [40.0, 50.0], backed);
        ink.text = sample.into();
        ink.max_width = Some(120.0);
        let b = ink.bounds(1.0);
        let m = measure(sample, backed, 1.0, Some(120.0));
        let px = face.size * px_ratio;
        let py = face.size * 0.15;
        assert_eq!(
            b,
            [
                40.0 - px,
                50.0 - py,
                40.0 + m.width + px,
                50.0 + m.height + py
            ]
        );
        assert!(ink.hit([60.0, 50.0 + face.line_height * 1.4], 1.0));
        assert!(!ink.hit([40.0 + wide.width, 55.0], 1.0));
    }
}

#[test]
fn side_width_handles_resize_clamp_cancel_and_undo() {
    let mut editor = Editor::still(super::super::tests::shot([600, 300], 1.0), [1200.0, 800.0]);
    let mut mark = Ink::new(Tool::Text, [100.0, 60.0], Style::text());
    mark.text = "alpha beta gamma delta epsilon".into();
    editor.commit_mark(Mark::Ink(mark));
    editor.pick(Tool::Select);
    editor.select_mark(Some(0));
    let fit = editor.layout().fit;
    let initial = selection_bounds(ink_at(&editor, 0), 1.0);
    let my = (initial[1] + initial[3]) * 0.5;
    let right_handle = [initial[2] + SELECT_PAD / fit, my];
    let history = editor.undo_stack.len();

    // Drag right handle inward and cancel with Escape -> restores without undo.
    editor.draw(Phase::Down, right_handle);
    editor.draw(Phase::Move, [right_handle[0] - 80.0, my]);
    assert!(ink_at(&editor, 0).max_width.is_some());
    assert!(super::super::on_key(
        &mut editor,
        &KeyEvent {
            key: Key::Escape,
            mods: Mods::NONE,
        },
        &mut Tx::default(),
    ));
    assert_eq!(ink_at(&editor, 0).max_width, None);
    assert_eq!(ink_at(&editor, 0).points[0], [100.0, 60.0]);
    assert_eq!(editor.undo_stack.len(), history);

    // Drag right handle past min width -> clamps to min_width and pushes one undo.
    let min_w = min_width(Style::text(), 1.0);
    editor.draw(Phase::Down, right_handle);
    editor.draw(Phase::Move, [10.0, my]);
    editor.draw(Phase::Up, [10.0, my]);
    assert_eq!(ink_at(&editor, 0).max_width, Some(min_w));
    assert_eq!(ink_at(&editor, 0).points[0][0], 100.0);
    assert_eq!(editor.undo_stack.len(), history + 1);

    // Undo restores original auto width.
    editor.undo();
    assert_eq!(ink_at(&editor, 0).max_width, None);

    // Drag left handle outward -> moves x left, keeps right edge anchored.
    editor.select_mark(Some(0));
    let before_bounds = selection_bounds(ink_at(&editor, 0), 1.0);
    let left_handle = [before_bounds[0] - SELECT_PAD / fit, my];
    editor.draw(Phase::Down, left_handle);
    editor.draw(Phase::Move, [left_handle[0] - 40.0, my]);
    editor.draw(Phase::Up, [left_handle[0] - 40.0, my]);
    let after = ink_at(&editor, 0);
    assert!((after.points[0][0] - 60.0).abs() < 0.01);
    let right_edge = after.points[0][0] + after.max_width.unwrap();
    assert!((right_edge - before_bounds[2]).abs() < 0.01);

    // Handles also work while Tool::Text stays active right after commit.
    editor.pick(Tool::Text);
    editor.start_text([80.0, 140.0], None);
    key(&mut editor, Key::Text("one two three four five".into()));
    key(&mut editor, Key::Escape);
    assert_eq!(editor.tool, Tool::Text);
    assert_eq!(editor.selected_index(), Some(1));
    let b = selection_bounds(ink_at(&editor, 1), 1.0);
    let rh = [b[2] + SELECT_PAD / fit, (b[1] + b[3]) * 0.5];
    assert_eq!(
        editor.text_width_handle(rh, 1.0, fit),
        Some((1, TextSide::Right))
    );
}

#[test]
fn draft_width_handle_drags_without_committing_or_undo_and_escape_keeps_typing() {
    let mut editor = draft();
    key(&mut editor, Key::Text("alpha beta gamma delta".into()));
    let mut rt = runtime(editor);
    rt.frame(0.0);
    let handle = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("typing-handle-1"))
        .expect("right typing handle");
    let [hx, hy, hw, hh] = handle.rect;
    let (cx, cy) = (hx + hw * 0.5, hy + hh * 0.5);

    // Drag and press Escape mid-drag: restores draft width, keeps typing alive.
    rt.pointer_move(cx, cy);
    rt.pointer_down(cx, cy);
    rt.pointer_move(cx - 60.0, cy);
    rt.frame(0.0);
    assert!(rt.state.typing.is_some());
    assert!(rt.state.writing.max_width.is_some());
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::NONE,
    });
    rt.frame(0.0);
    assert!(rt.state.typing.is_some(), "Escape cancels drag, not typing");
    assert_eq!(rt.state.writing.max_width, None);
    assert!(rt.state.marks.is_empty());
    rt.pointer_up(cx - 60.0, cy);
    rt.frame(0.0);
    assert_eq!(rt.state.writing.max_width, None);

    // Drag and release: updates draft max_width, no undo pushed, focus stays on field.
    rt.settle_all();
    rt.frame(0.0);
    let handle = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("typing-handle-1"))
        .expect("right typing handle");
    let [hx, hy, hw, hh] = handle.rect;
    let (cx, cy) = (hx + hw * 0.5, hy + hh * 0.5);
    rt.pointer_move(cx, cy);
    rt.pointer_down(cx, cy);
    rt.pointer_move(cx - 60.0, cy);
    rt.pointer_up(cx - 60.0, cy);
    rt.frame(0.0);
    assert!(rt.state.typing.is_some());
    let chosen = rt.state.writing.max_width.expect("draft width set");
    assert!(rt.state.undo_stack.is_empty(), "draft drag pushes no undo");
    let field = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(FIELD))
        .expect("field still mounted");
    assert!(field.focused);

    // Committing persists the chosen width as a single undo step.
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(ink_at(&rt.state, 0).max_width, Some(chosen));
    assert_eq!(rt.state.undo_stack.len(), 1);
}

#[test]
fn edge_clamping_grows_left_only_by_overflow_wraps_and_respects_crop() {
    let mut editor = Editor::still(super::super::tests::shot([400, 160], 1.0), [960.0, 640.0]);
    editor.pick(Tool::Text);
    let [_, top, right, bottom] = content_bounds(editor.viewport(), Style::text(), 1.0);
    assert_eq!(right, 400.0 - EDGE_INSET_PT);

    // Clicking near the right edge does NOT teleport the empty caret 120 pt left.
    editor.start_text([398.0, 155.0], None);
    let (caret_at, _) = editor.typing.as_ref().unwrap();
    assert_eq!(caret_at[0], right);
    assert_eq!(caret_at[1], bottom - font(Style::text(), 1.0).line_height);

    // Typing a short label shifts left only by its own width and stays unwrapped.
    key(&mut editor, Key::Text("OK".into()));
    let ok_w = measure("OK", Style::text(), 1.0, None).width;
    let (ok_at, _) = editor.typing.as_ref().unwrap();
    assert!((ok_at[0] - (right - ok_w)).abs() < 0.05, "{ok_at:?}");
    key(&mut editor, Key::Enter);
    assert_eq!(ink_at(&editor, 0).max_width, None);

    // Typing a multi-line sentence near the right/bottom edge grows left to the
    // readable minimum, wraps, shifts up from the bottom, and persists max_width.
    editor.start_text([395.0, 150.0], None);
    key(&mut editor, Key::Text("alpha beta gamma".into()));
    key(&mut editor, Key::Enter);
    let long = ink_at(&editor, 1);
    assert_eq!(long.max_width, Some(MIN_START_WIDTH_PT));
    let lb = long.bounds(1.0);
    assert!(lb[2] <= right + 0.5, "right overflow: {lb:?}");
    assert!(
        lb[1] >= top && lb[3] <= bottom + 0.5,
        "bottom overflow: {lb:?}"
    );

    // Text taller than the viewport clamps its top to the top inset.
    editor.start_text([395.0, 150.0], None);
    key(
        &mut editor,
        Key::Text("alpha beta gamma delta epsilon zeta eta".into()),
    );
    key(&mut editor, Key::Enter);
    assert_eq!(ink_at(&editor, 2).points[0][1], top);

    // Active crop rect defines the viewport; moving text clamps inside it.
    editor.crop = Some([50.0, 20.0, 200.0, 100.0]);
    editor.start_text([245.0, 115.0], None);
    let [c_left, c_top, c_right, c_bottom] = content_bounds(editor.viewport(), Style::text(), 1.0);
    assert_eq!(editor.typing.as_ref().unwrap().0[0], c_right);
    key(&mut editor, Key::Text("Hi".into()));
    key(&mut editor, Key::Enter);
    editor.pick(Tool::Select);
    let idx = editor.marks.len() - 1;
    let start = ink_at(&editor, idx).points[0];
    editor.draw(Phase::Down, [start[0] + 2.0, start[1] + 2.0]);
    editor.draw(Phase::Move, [0.0, 0.0]);
    editor.draw(Phase::Up, [0.0, 0.0]);
    let moved = ink_at(&editor, idx).points[0];
    assert_eq!(moved, [c_left, c_top]);
    assert!(moved[1] <= c_bottom);

    // Double-clicking an existing out-of-inset mark and committing untouched does not shift it.
    let mut edge = Ink::new(Tool::Text, [1.0, 1.0], Style::text());
    edge.text = "Pinned".into();
    editor.marks.push(Mark::Ink(edge));
    let edge_idx = editor.marks.len() - 1;
    let history = editor.undo_stack.len();
    editor.start_text([1.0, 1.0], Some(edge_idx));
    assert_eq!(editor.typing.as_ref().unwrap().0, [1.0, 1.0]);
    key(&mut editor, Key::Enter);
    assert_eq!(ink_at(&editor, edge_idx).points[0], [1.0, 1.0]);
    assert_eq!(editor.undo_stack.len(), history);
}

#[test]
fn clamp_span_and_tiny_viewports_never_panic() {
    assert_eq!(clamp_span(5.0, 10.0, 2.0), 10.0);
    assert_eq!(clamp_span(f32::NAN, 3.0, 9.0), 3.0);
    assert_eq!(clamp_span(5.0, f32::NAN, 9.0), 0.0);

    let mut editor = Editor::still(super::super::tests::shot([4, 3], 1.0), [600.0, 400.0]);
    editor.crop = Some([1.0, 2.0, 10.0, 10.0]);
    editor.pick(Tool::Text);
    editor.set_style(Style {
        size: 144,
        text: TextStyle::Pill,
        ..Style::text()
    });
    editor.start_text([4.0, 4.0], None);
    key(&mut editor, Key::Text("Huge".into()));
    key(&mut editor, Key::Enter);
    let pos = ink_at(&editor, 0).points[0];
    assert!(pos[0].is_finite() && pos[1].is_finite());
}
