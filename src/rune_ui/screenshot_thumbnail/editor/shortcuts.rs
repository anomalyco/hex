//! Route keyboard input to the active editor before handling legacy shortcuts.
use rune::{Key, KeyEvent, Mods, Tx};
use std::time::Duration;

use super::{Editor, Tool, cancel_talking};

pub(super) fn on_key(s: &mut Editor, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.on {
        return false;
    }
    #[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
    if s.recording.is_some() && s.clip.is_some() {
        return s.recording_key(key, tx);
    }
    tx.animated();
    if s.command_key(key, tx) {
        return true;
    }
    if let Some((_, typed)) = &mut s.typing {
        match &key.key {
            Key::Text(t) if !key.mods.cmd => typed.extend(t.chars().filter(|c| !c.is_control())),
            Key::Backspace => {
                typed.pop();
            }
            Key::Enter | Key::Escape => s.finish_typing(),
            _ => return false,
        }
        return true;
    }
    if s.send.is_some() {
        return s.send_key(key, tx);
    }
    if s.pick_shortcut(key, tx) {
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
    if matches!(key.key, Key::Backspace | Key::Delete) && s.selected_image.is_some() {
        s.delete_selected_image();
        return true;
    }
    if key.key == Key::Escape {
        // Escape first cancels a dictation over the shot, then deselects any
        // active image layer, before closing the panel.
        if s.cancel_listening() {
            cancel_talking();
        } else if s.selected_image.take().is_some() {
            s.image_drag = None;
        } else {
            s.close(tx);
        }
        return true;
    }
    false
}

impl Editor {
    fn command_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if key.is_command('z') {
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
        let Some(tool) = Tool::ALL
            .into_iter()
            .find(|tool| text.eq_ignore_ascii_case(tool.shortcut()))
        else {
            return false;
        };
        self.pick(tool);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::screenshot_thumbnail::editor::{SendList, Sessions, tests::shot};

    fn press(editor: &mut Editor, text: &str, mods: Mods) -> bool {
        let event = KeyEvent {
            key: Key::Text(text.into()),
            mods,
        };
        on_key(editor, &event, &mut Tx::default())
    }

    #[test]
    fn tool_hints_match_the_keys_that_select_them() {
        let mut editor = Editor::still(shot([64, 48], 1.0), [960.0, 640.0]);
        editor.pick(Tool::Crop);
        for (tool, hint) in Tool::ALL.into_iter().zip(["P", "A", "B", "T", "R", "C"]) {
            assert_eq!(tool.shortcut(), hint);
            assert!(press(&mut editor, &hint.to_ascii_lowercase(), Mods::NONE));
            assert_eq!(editor.tool, tool);
        }
    }

    #[test]
    fn tool_keys_leave_text_search_chords_and_drags_alone() {
        let mut editor = Editor::still(shot([64, 48], 1.0), [960.0, 640.0]);
        for mods in [Mods::SHIFT, Mods::ALT, Mods::CTRL, Mods::LOGO, Mods::CMD] {
            assert!(!press(&mut editor, "a", mods));
        }
        for text in ["", "at", "a\u{301}", "あ"] {
            assert!(!press(&mut editor, text, Mods::NONE));
        }
        editor.draw(rune::Phase::Down, [4.0, 4.0]);
        assert!(!press(&mut editor, "c", Mods::NONE));
        assert_eq!(editor.tool, Tool::Pen);
        editor.draw(rune::Phase::Up, [8.0, 8.0]);

        editor.pick(Tool::Text);
        editor.typing = Some(([0.0, 0.0], String::new()));
        assert!(press(&mut editor, "b", Mods::NONE));
        assert_eq!(editor.typing.take().unwrap().1, "b");
        editor.send = Some(SendList {
            sessions: Sessions::Loading,
            query: String::new(),
            selected: 0,
        });
        assert!(press(&mut editor, "r", Mods::NONE));
        assert_eq!(editor.send.unwrap().query, "r");
        assert_eq!(editor.tool, Tool::Text);
    }
}
