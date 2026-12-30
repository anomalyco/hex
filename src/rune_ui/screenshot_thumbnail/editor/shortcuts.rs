//! Keyboard routing for the still annotation editor and the recording editor:
//! editing fields first, then selection, history, tools and size shortcuts.

use rune::{Key, KeyEvent, Mods, Tx};
use std::time::Duration;

use super::marks::Tool;
use super::style::{FONT_SIZES, Style, WIDTHS};
use super::{Editor, Listen, cancel_talking};

pub(super) fn on_key(s: &mut Editor, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.on {
        return false;
    }
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    if s.recording.is_some() && s.clip.is_some() {
        if is_close_shortcut(key) {
            if s.ready_to_close() {
                tx.blur();
                s.close(tx);
            }
            return true;
        }
        return s.recording_key(key, tx);
    }
    tx.animated();
    let markup = s.v11();
    if matches!(key.key, Key::Modifier { .. }) {
        return markup && s.markup_key(key, tx);
    }
    if key.key == Key::Escape
        && s.send.is_none()
        && s.typing.is_none()
        && !s.note_open()
        && s.gesture.is_none()
        && s.cancel_listening()
    {
        cancel_talking();
        return true;
    }
    // Restore the image before either tool set can discard its drag snapshot.
    if key.key == Key::Escape
        && s.send.is_none()
        && (s.image_drag.is_some() || s.pending_image_click.is_some())
    {
        s.cancel_image_drag();
        if s.gesture.is_some() {
            s.cancel_gesture();
        }
        s.select_mark(None);
        if markup {
            s.pick(Tool::Select);
        }
        return true;
    }
    if markup && s.send.is_none() {
        if s.markup_key(key, tx) {
            return true;
        }
        if s.note_open() || (tx.text_focused() && !key.is_command('s')) {
            return false;
        }
    }
    if s.command_key(key, tx) {
        return true;
    }
    if !markup && s.typing.is_some() {
        if key.key == Key::Escape {
            s.finish_typing();
            return true;
        }
        return s.text_key(key, tx);
    }
    if s.send.is_some() {
        return s.send_key(key, tx);
    }
    if !markup && s.pick_shortcut(key, tx) {
        return true;
    }
    if let (Key::Text(t), Some(clip)) = (&key.key, &mut s.clip)
        && t == " "
        && !key.mods.cmd
    {
        clip.toggle_play();
        tx.wake_after(Duration::ZERO);
        return true;
    }
    if !markup && matches!(key.key, Key::Backspace | Key::Delete) && s.selected_image.is_some() {
        s.delete_selected_image();
        return true;
    }
    if key.key == Key::Escape {
        // Escape first cancels a dictation over the shot, then deselects any
        // active image layer, before closing the panel.
        if s.cancel_listening() {
            cancel_talking();
        } else if s.selected_image.is_some() {
            s.select_mark(None);
        } else if !s.export_busy() {
            s.close(tx);
        }
        return true;
    }
    false
}

impl Editor {
    /// Whether the editor can close from a shortcut right now: no dictation,
    /// save panel, export, field or drag is still in flight.
    fn ready_to_close(&self) -> bool {
        #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
        let recording_ready = self
            .recording
            .as_ref()
            .is_none_or(|rec| !rec.blocking_close() && self.send.is_none());
        #[cfg(not(any(target_os = "macos", all(test, target_os = "linux"))))]
        let recording_ready = true;
        self.on
            && self.listen == Listen::Idle
            && self.saving.is_none()
            && self.exporting.is_none()
            && !self.export_in_flight
            && self.typing.is_none()
            && !self.note_open()
            && self.gesture.is_none()
            && self.cropping.is_none()
            && self.image_drag.is_none()
            && self.pending_image_click.is_none()
            && recording_ready
    }

    fn command_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if key.is_command('z') {
            if self.v11() || self.clip.is_some() {
                return false;
            }
            if key.mods.shift {
                self.redo();
            } else {
                self.undo();
            }
        } else if key.is_command('v')
            && self.typing.is_none()
            && self.send.is_none()
            && self.clip.is_none()
        {
            self.request_paste(tx);
        } else if key.is_command('c') && self.typing.is_none() {
            self.deliver(super::Out::Copy, tx);
        } else if key.is_command('s') {
            self.choose_save(tx);
        } else if is_close_shortcut(key) {
            if self.ready_to_close() {
                self.close(tx);
            }
        } else {
            return false;
        }
        true
    }

    fn send_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        use super::{Out, Sessions, matching};
        let Some(list) = &mut self.send else {
            return false;
        };
        match &key.key {
            Key::Text(t) if !key.mods.cmd => {
                list.query.extend(t.chars().filter(|c| !c.is_control()));
                list.selected = 0;
            }
            Key::Backspace => {
                list.query.pop();
                list.selected = 0;
            }
            Key::Up => list.selected = list.selected.saturating_sub(1),
            Key::Down | Key::Enter => {
                let shown = match &list.sessions {
                    Sessions::Ready(dests) => matching(dests, &list.query),
                    _ => Vec::new(),
                };
                if key.key == Key::Down {
                    list.selected = (list.selected + 1).min(shown.len().saturating_sub(1));
                } else if let Some(dest) = shown.get(list.selected).copied().cloned() {
                    self.deliver(Out::Send(dest), tx);
                }
            }
            Key::Escape => self.send = None,
            _ => return false,
        }
        if let Some(list) = &self.send {
            tx.scroll_into_view(super::view::send_key(list.selected));
        }
        true
    }

    /// Called after text marks and session search have handled their keys.
    /// Leave focused Rune fields (including IME preedit) and drags alone.
    pub(super) fn pick_shortcut(&mut self, key: &KeyEvent, tx: &Tx) -> bool {
        let Key::Text(text) = &key.key else {
            return false;
        };
        if key.mods != Mods::NONE
            || tx.text_focused()
            || tx.key_repeat()
            || self.shot.is_none()
            || self.clip.is_some()
            || self.saving.is_some()
            || self.draft.is_some()
            || self.cropping.is_some()
            || self.image_drag.is_some()
            || self.pending_image_click.is_some()
        {
            return false;
        }
        let Some(tool) = super::LEGACY_TOOLS
            .into_iter()
            .find(|tool| text.eq_ignore_ascii_case(tool.shortcut()))
        else {
            return false;
        };
        self.pick(tool);
        true
    }

    /// Handles keys that belong to still markup without stealing focused
    /// editing or IME input. Returns whether the key was consumed.
    pub(super) fn markup_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if !self.v11() {
            return false;
        }
        if matches!(key.key, Key::Modifier { .. }) {
            self.update_modifiers(key.mods);
            return true;
        }
        if self.format_key(key, tx) {
            return true;
        }
        if key.key == Key::Escape && (self.gesture.is_some() || self.cropping.is_some()) {
            self.cancel_gesture();
            return true;
        }
        if self.note_key(key, tx) {
            return true;
        }
        if self.text_key(key, tx) {
            return true;
        }
        if tx.text_focused() && !key.is_command('s') {
            return false;
        }
        if key.key == Key::Escape {
            if self.gesture.is_some() || self.cropping.is_some() {
                self.cancel_gesture();
                return true;
            }
            if self.tool == Tool::Crop {
                self.apply_crop();
                return true;
            }
            let had_image_work = self.image_drag.is_some() || self.pending_image_click.is_some();
            self.cancel_image_drag();
            let had_selection = self.selected_image.is_some() || self.selected_index().is_some();
            if had_selection || had_image_work {
                if had_selection {
                    self.select_mark(None);
                }
                self.forget_select_click();
                self.pick(Tool::Select);
                return true;
            }
            return false;
        }
        if self.gesture.is_some() || self.cropping.is_some() {
            return true;
        }
        if self.tool == Tool::Crop && key.key == Key::Enter {
            self.apply_crop();
            return true;
        }
        if key.is_command('z') {
            if key.mods.shift {
                self.redo();
            } else {
                self.undo();
            }
            self.forget_select_click();
            return true;
        }
        if key.mods.alt {
            return false;
        }
        if let Key::Text(text) = &key.key
            && text == "?"
            && !key.mods.cmd
            && !key.mods.ctrl
            && !key.mods.logo
        {
            if !tx.key_repeat() {
                self.toggle_help();
            }
            return true;
        }
        if key.mods == Mods::NONE
            && let Key::Text(text) = &key.key
            && !tx.key_repeat()
            && self.shot.is_some()
            && self.clip.is_none()
            && self.saving.is_none()
            && self.draft.is_none()
            && self.cropping.is_none()
            && self.image_drag.is_none()
            && self.pending_image_click.is_none()
            && let Some(tool) = self
                .tools()
                .iter()
                .copied()
                .find(|tool| text.eq_ignore_ascii_case(tool.shortcut()))
        {
            self.pick(tool);
            return true;
        }
        if key.mods == Mods::NONE
            && let Key::Text(text) = &key.key
            && let Some(delta) = match text.as_str() {
                "[" => Some(-1),
                "]" => Some(1),
                _ => None,
            }
        {
            let tool = self.active_tool();
            if matches!(
                tool,
                Tool::Pen | Tool::Line | Tool::Arrow | Tool::Box | Tool::Text | Tool::Step
            ) {
                let style = self.active_style();

                let next = next_size(tool, style.size, delta);
                if next != style.size {
                    self.set_style(Style {
                        size: next,
                        ..style
                    });
                }
                return true;
            }
        }
        if matches!(key.key, Key::Backspace | Key::Delete)
            && !key.mods.cmd
            && !key.mods.ctrl
            && !key.mods.alt
            && !key.mods.logo
            && let Some(index) = self.selected_index()
        {
            if !tx.key_repeat() {
                self.remove_mark(index);
            }
            self.forget_select_click();
            return true;
        }
        false
    }
}

/// Cmd+W on macOS, Ctrl+W elsewhere: Rune reports a command chord as
/// `Key::Command('w')`, and some hosts may forward it as command-modified text.
fn is_close_shortcut(key: &KeyEvent) -> bool {
    if key.mods.alt {
        return false;
    }
    if key.is_command('w') {
        return !cfg!(target_os = "macos") || !key.mods.ctrl;
    }
    if !matches!(&key.key, Key::Text(text) if text.eq_ignore_ascii_case("w")) {
        return false;
    }
    if cfg!(target_os = "macos") {
        key.mods.cmd && !key.mods.ctrl
    } else {
        key.mods.cmd || key.mods.ctrl
    }
}

fn next_size(tool: Tool, current: u16, delta: i32) -> u16 {
    let sizes: &[u16] = if matches!(tool, Tool::Text | Tool::Step) {
        &FONT_SIZES
    } else {
        &WIDTHS
    };
    if let Some(index) = sizes.iter().position(|size| *size == current) {
        let next = (index as isize + delta as isize).clamp(0, sizes.len() as isize - 1) as usize;
        return sizes[next];
    }
    if delta < 0 {
        sizes
            .iter()
            .rev()
            .copied()
            .find(|size| *size < current)
            .unwrap_or(current)
    } else {
        sizes
            .iter()
            .copied()
            .find(|size| *size > current)
            .unwrap_or(current)
    }
}

#[cfg(test)]
mod tests {
    use rune::Phase;

    use super::super::image_layer::DecodedImage;
    use super::super::input::set_test_clock;
    use super::super::marks::{Ink, Mark};
    use super::super::tests::shot;
    use super::super::{Editor, SendList, Sessions, on_key};
    use super::*;

    fn key(event: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key: event, mods }
    }

    fn press(editor: &mut Editor, text: &str, mods: Mods) -> bool {
        on_key(
            editor,
            &key(Key::Text(text.into()), mods),
            &mut Tx::default(),
        )
    }

    fn cmd(editor: &mut Editor, shift: bool) -> bool {
        on_key(
            editor,
            &key(
                Key::Command('z'),
                Mods {
                    cmd: true,
                    shift,
                    ..Mods::default()
                },
            ),
            &mut Tx::default(),
        )
    }

    #[test]
    fn every_tool_key_picks_its_tool_and_other_keys_are_left_alone() {
        let mut editor = Editor::still(shot([64, 48], 1.0), [960.0, 640.0]);
        editor.pick(Tool::Crop);
        for tool in Tool::ALL {
            let hint = tool.shortcut().to_ascii_lowercase();
            assert!(press(&mut editor, &hint, Mods::NONE), "{hint}");
            assert_eq!(editor.tool, tool);
        }
        for mods in [Mods::SHIFT, Mods::ALT, Mods::CTRL, Mods::LOGO, Mods::CMD] {
            assert!(!press(&mut editor, "a", mods));
        }
        for text in ["", "at", "a\u{301}", "あ"] {
            assert!(!press(&mut editor, text, Mods::NONE));
        }
        let tool = editor.tool;
        for mods in [Mods::SHIFT, Mods::ALT, Mods::CTRL, Mods::LOGO, Mods::CMD] {
            let hint = if tool == Tool::Text { "p" } else { "t" };
            assert!(!press(&mut editor, hint, mods));
        }
    }

    #[test]
    fn tool_keys_leave_text_search_and_drags_alone() {
        let mut editor = Editor::still(shot([64, 48], 1.0), [960.0, 640.0]);
        assert!(!editor.arrow_comment(), "arrow comments default off");
        editor.pick(Tool::Arrow);
        editor.draw(Phase::Down, [4.0, 4.0]);
        assert!(press(&mut editor, "c", Mods::NONE));
        assert_eq!(editor.tool, Tool::Arrow, "drawing keeps its tool");
        editor.draw(Phase::Up, [24.0, 20.0]);
        assert_eq!(editor.marks.len(), 1);
        assert!(
            !editor.note_open(),
            "an arrow waits for the toggle or a double-click"
        );

        editor.pick(Tool::Arrow);
        editor.set_arrow_comment(true);
        editor.draw(Phase::Down, [4.0, 28.0]);
        editor.draw(Phase::Move, [24.0, 40.0]);
        editor.draw(Phase::Up, [24.0, 40.0]);
        assert_eq!(editor.marks.len(), 2);
        assert!(
            editor.note_open(),
            "the arrow comment toggle opens its comment field"
        );
        editor.close_note(false);

        editor.pick(Tool::Text);
        editor.start_text([0.0, 0.0], None);
        assert!(press(&mut editor, "b", Mods::NONE));
        assert_eq!(editor.typing.as_ref().unwrap().1, "b");
        assert_eq!(editor.tool, Tool::Text);
        editor.cancel_typing();

        editor.send = Some(SendList {
            sessions: Sessions::Loading,
            query: String::new(),
            selected: 0,
        });
        assert!(press(&mut editor, "r", Mods::NONE));
        assert_eq!(editor.send.unwrap().query, "r");
        assert_eq!(editor.tool, Tool::Text);
    }

    #[test]
    fn open_text_and_notes_receive_keys_before_shortcuts() {
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        editor.pick(Tool::Text);
        editor.start_text([22.0, 30.0], None);
        assert!(press(&mut editor, "p", Mods::NONE));
        assert_eq!(editor.tool, Tool::Text);
        assert_eq!(editor.typing.as_ref().unwrap().1, "p");
        editor.cancel_typing();

        let mut ink = Ink::new(Tool::Arrow, [20.0, 30.0], Style::default());
        ink.points = vec![[20.0, 30.0], [140.0, 70.0]];
        editor.commit_mark(Mark::Ink(ink));
        editor.pick(Tool::Select);
        editor.open_note(0);
        assert!(press(&mut editor, "b", Mods::NONE));
        assert_eq!(
            editor.tool,
            Tool::Select,
            "comment typing is not a shortcut"
        );
        assert!(on_key(
            &mut editor,
            &key(Key::Enter, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(!editor.note_open());
        let Some(Mark::Ink(arrow)) = editor.marks.get(0) else {
            panic!("expected the arrow");
        };
        assert_eq!(arrow.comment, "b");
    }

    #[test]
    fn brackets_step_the_active_size_and_respect_tool_kinds() {
        let mut editor = Editor::still(shot([64, 48], 1.0), [960.0, 640.0]);
        editor.pick(Tool::Pen);
        assert_eq!(editor.active_style().size, 4);
        assert!(press(&mut editor, "]", Mods::NONE));
        assert_eq!(editor.active_style().size, 6);
        assert!(press(&mut editor, "[", Mods::NONE));
        assert_eq!(editor.active_style().size, 4);
        for _ in 0..12 {
            press(&mut editor, "[", Mods::NONE);
        }
        assert_eq!(editor.active_style().size, WIDTHS[0]);
        assert!(press(&mut editor, "]", Mods::NONE));
        assert_eq!(editor.active_style().size, WIDTHS[1]);

        editor.pick(Tool::Text);
        assert_eq!(editor.active_style().size, 24);
        assert!(press(&mut editor, "]", Mods::NONE));
        assert_eq!(editor.active_style().size, 30);
        assert!(press(&mut editor, "[", Mods::NONE));
        assert_eq!(editor.active_style().size, 24);

        editor.pick(Tool::Highlight);
        let before = editor.active_style();
        assert!(!press(&mut editor, "]", Mods::NONE));
        assert_eq!(editor.active_style(), before);
    }

    #[test]
    fn delete_undo_redo_and_escape_cancel_a_gesture() {
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);

        let mark = Mark::Ink(Ink::new(Tool::Arrow, [10.0, 10.0], Style::default()));
        editor.commit_mark(mark);
        assert_eq!(editor.selected_index(), Some(0));
        assert!(on_key(
            &mut editor,
            &key(Key::Delete, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.marks.is_empty());
        assert!(cmd(&mut editor, false));
        assert_eq!(editor.marks.len(), 1);
        assert!(cmd(&mut editor, true));
        assert!(editor.marks.is_empty());

        editor.pick(Tool::Arrow);
        editor.draw(Phase::Down, [20.0, 20.0]);
        editor.draw(Phase::Move, [80.0, 60.0]);
        assert!(editor.gesture.is_some());
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on, "Escape cancels the gesture, not the editor");
        assert!(editor.gesture.is_none());
        assert!(editor.draft.is_none());
        assert!(editor.marks.is_empty());
    }

    #[test]
    fn escape_clears_ink_selection_and_click_cache_then_selects_tool() {
        set_test_clock(Some(0.0));
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);

        let mut arrow = Ink::new(Tool::Arrow, [20.0, 30.0], Style::default());
        arrow.points = vec![[20.0, 30.0], [160.0, 70.0]];
        editor.commit_mark(Mark::Ink(arrow));
        assert_eq!(editor.tool, Tool::Arrow);
        assert_eq!(editor.selected_index(), Some(0));
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert_eq!(editor.selected_index(), None);
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.marks.len(), 1);

        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert_eq!(editor.selected_index(), Some(0));
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert_eq!(editor.selected_index(), None);
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert!(
            !editor.note_open(),
            "Escape cleared the pending double click"
        );
        assert_eq!(editor.selected_index(), Some(0));

        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert_eq!(editor.selected_index(), None);
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(!editor.on, "Escape without a selection closes the editor");
        set_test_clock(None);
    }

    #[test]
    fn picking_a_tool_clears_the_pending_select_click() {
        set_test_clock(Some(0.0));
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);

        let mut arrow = Ink::new(Tool::Arrow, [20.0, 30.0], Style::default());
        arrow.points = vec![[20.0, 30.0], [160.0, 70.0]];
        editor.commit_mark(Mark::Ink(arrow));
        editor.pick(Tool::Select);
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert!(press(&mut editor, "p", Mods::NONE));
        assert!(press(&mut editor, "v", Mods::NONE));
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert!(!editor.note_open(), "picking a tool cleared the click");
        assert_eq!(editor.selected_index(), Some(0));
        set_test_clock(None);
    }

    #[test]
    fn escape_cancels_image_drag_and_pending_click_before_deselecting() {
        let mut editor = Editor::still(shot([400, 300], 2.0), [960.0, 640.0]);

        let id = editor
            .insert_decoded_image(
                DecodedImage {
                    width: 4,
                    height: 4,
                    rgba: vec![200; 4 * 4 * 4],
                },
                Some([100.0, 100.0]),
            )
            .unwrap();
        let rect = editor.image_mark(id).unwrap().rect;

        let start = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        editor.handle_canvas_drag(Phase::Down, start, 1.0);
        editor.handle_canvas_drag(Phase::Move, [start[0] + 20.0, start[1] + 20.0], 1.0);
        assert!(editor.image_drag.is_some());
        assert_ne!(editor.image_mark(id).unwrap().rect, rect);
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert!(editor.image_drag.is_none());
        assert_eq!(editor.image_mark(id).unwrap().rect, rect);
        assert_eq!(editor.selected_image, None);
        assert_eq!(editor.tool, Tool::Select);

        editor.pick(Tool::Arrow);
        editor.handle_canvas_drag(Phase::Down, start, 1.0);
        assert!(editor.pending_image_click.is_some());
        assert!(editor.gesture.is_some());
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert!(editor.pending_image_click.is_none());
        assert!(editor.gesture.is_none());
        assert!(editor.draft.is_none());
        assert!(editor.selected_image.is_none());
        assert_eq!(editor.marks.len(), 1);

        editor.pending_image_click = Some((id, start));
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert!(editor.pending_image_click.is_none());
        assert_eq!(editor.tool, Tool::Select);
    }

    #[test]
    fn crop_shortcut_undo_redo_and_reentry_use_the_viewport() {
        let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
        assert!(press(&mut editor, "c", Mods::NONE));
        editor.draw(Phase::Down, [800.0, 600.0]);
        editor.draw(Phase::Move, [500.0, 380.0]);
        editor.draw(Phase::Up, [500.0, 380.0]);
        assert_eq!(editor.tool, Tool::Crop, "releasing stays in Crop");
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);

        assert!(on_key(
            &mut editor,
            &key(Key::Enter, Mods::NONE),
            &mut Tx::default()
        ));
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.viewport(), [0.0, 0.0, 500.0, 380.0]);

        assert!(cmd(&mut editor, false));
        assert_eq!(editor.crop, None);
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        assert!(cmd(&mut editor, true));
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        assert_eq!(editor.viewport(), [0.0, 0.0, 500.0, 380.0]);

        assert!(press(&mut editor, "c", Mods::NONE));
        assert_eq!(editor.tool, Tool::Crop);
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        // Interior pan, then Escape leaves Crop and a second Escape closes.
        editor.draw(Phase::Down, [250.0, 190.0]);
        editor.draw(Phase::Move, [300.0, 240.0]);
        editor.draw(Phase::Up, [300.0, 240.0]);
        assert_eq!(editor.crop, Some([50.0, 50.0, 500.0, 380.0]));
        assert_eq!(editor.tool, Tool::Crop);
        assert!(cmd(&mut editor, false));
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        assert_eq!(editor.tool, Tool::Crop);

        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.viewport(), [0.0, 0.0, 500.0, 380.0]);
    }

    #[test]
    fn crop_escape_restores_drag_and_exits_before_closing_and_enter_applies() {
        let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
        assert!(press(&mut editor, "c", Mods::NONE));
        editor.draw(Phase::Down, [800.0, 600.0]);
        editor.draw(Phase::Move, [500.0, 380.0]);
        editor.draw(Phase::Up, [500.0, 380.0]);
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        let history = editor.undo_stack.len();

        // Escape during a handle drag restores the pre-drag crop, staying in Crop.
        editor.draw(Phase::Down, [500.0, 380.0]);
        editor.draw(Phase::Move, [400.0, 300.0]);
        assert_eq!(editor.crop, Some([0.0, 0.0, 400.0, 300.0]));
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert!(editor.gesture.is_none());
        assert_eq!(editor.tool, Tool::Crop);
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        assert_eq!(editor.undo_stack.len(), history);

        // An idle Escape exits Crop for Select first, then the next closes.
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(!editor.on);

        // Enter applies Crop without closing the editor.
        let mut editor = Editor::still(shot([800, 600], 2.0), [1470.0, 956.0]);
        assert!(press(&mut editor, "c", Mods::NONE));
        editor.draw(Phase::Down, [800.0, 600.0]);
        editor.draw(Phase::Move, [500.0, 380.0]);
        editor.draw(Phase::Up, [500.0, 380.0]);
        assert!(on_key(
            &mut editor,
            &key(Key::Enter, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on, "Enter applies Crop, it does not close");
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.crop, Some([0.0, 0.0, 500.0, 380.0]));
        assert_eq!(editor.viewport(), [0.0, 0.0, 500.0, 380.0]);
    }

    #[test]
    fn close_shortcut_closes_the_editor_unless_busy() {
        let close = key(Key::Command('w'), Mods::CMD);
        let mut tx = Tx::default();
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(!editor.on, "Cmd+W / Ctrl+W closes the editor");

        // An active dictation blocks closing.
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        editor.listen = super::super::Listen::Recording;
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(editor.on, "an active dictation blocks closing");
        assert_eq!(editor.listen, super::super::Listen::Recording);
        assert!(editor.cancel_listening());
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(!editor.on);

        // An export or save panel blocks closing too.
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        editor.exporting = Some((super::super::Pressed::Copy, 0.5));
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(editor.on, "an export blocks closing");
        editor.exporting = None;
        editor.export_in_flight = true;
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(editor.on, "an in-flight export blocks closing");
        editor.export_in_flight = false;
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(!editor.on);

        // Option+Cmd+W is not the close chord.
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        let alt_close = key(
            Key::Command('w'),
            Mods {
                alt: true,
                ..Mods::CMD
            },
        );
        assert!(!on_key(&mut editor, &alt_close, &mut tx));
        assert!(editor.on, "Option+Cmd+W leaves the editor open");
    }

    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    fn recording_editor() -> Editor {
        let mut clip = super::super::Clip::new(
            "Example.mp4".into(),
            4_500,
            vec![(0, super::super::tests::shot([88, 46], 1.0))],
            Vec::new(),
        );
        clip.pixels = [880, 460];
        let mut editor = Editor::default();
        editor.load_clip(clip, [960.0, 640.0]);
        editor.start_recording_editor();
        editor
    }

    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    #[test]
    fn recording_close_shortcut_waits_for_rename_and_panels() {
        let close = key(Key::Command('w'), Mods::CMD);
        let mut tx = Tx::default();

        let mut editor = recording_editor();
        assert!(editor.recording.is_some());
        editor.send = Some(SendList {
            query: String::new(),
            sessions: Sessions::Loading,
            selected: 0,
        });
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(editor.on, "a recording send panel blocks closing");
        editor.send = None;
        assert!(on_key(&mut editor, &close, &mut tx));
        assert!(!editor.on, "the shortcut closes once the panel is gone");

        let mut rt = crate::rune_ui::offscreen::runtime(
            recording_editor(),
            super::super::view::view,
            (960.0, 640.0),
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        rt.click("recording-name");
        rt.frame(0.0);
        assert!(rt.state.recording.as_ref().unwrap().rename.editing());
        assert!(on_key(&mut rt.state, &close, &mut tx));
        assert!(rt.state.on, "Cmd+W does not close while renaming");
        rt.update(|s: &mut Editor, _| {
            s.recording.as_mut().unwrap().rename = Default::default();
        });
        assert!(on_key(&mut rt.state, &close, &mut tx));
        assert!(!rt.state.on);
    }

    #[test]
    fn lab_off_keeps_the_legacy_keys_and_ignores_new_ones() {
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        editor.v11_override = Some(false);
        editor.pick(Tool::Pen);
        assert!(!press(&mut editor, "v", Mods::NONE));
        assert!(!press(&mut editor, "l", Mods::NONE));
        assert!(!press(&mut editor, "h", Mods::NONE));
        assert!(!press(&mut editor, "s", Mods::NONE));
        assert_eq!(editor.tool, Tool::Pen);
        assert!(press(&mut editor, "a", Mods::NONE));
        assert_eq!(editor.tool, Tool::Arrow);
        let size = editor.active_style().size;
        assert!(!press(&mut editor, "]", Mods::NONE));
        assert_eq!(editor.active_style().size, size);
        assert!(!press(&mut editor, "?", Mods::SHIFT));
    }

    #[test]
    fn arrow_comments_stay_off_with_the_lab_off() {
        let mut editor = Editor::still(shot([200, 120], 2.0), [960.0, 640.0]);
        editor.v11_override = Some(false);
        editor.pick(Tool::Arrow);
        editor.draw(Phase::Down, [20.0, 20.0]);
        editor.draw(Phase::Move, [150.0, 90.0]);
        editor.draw(Phase::Up, [150.0, 90.0]);
        assert_eq!(editor.marks.len(), 1);
        assert!(!editor.note_open());
        assert_eq!(editor.selected_index(), None);
    }
}
