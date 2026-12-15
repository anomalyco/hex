//! Single-letter shortcuts belong to the still canvas only.
use rune::{Key, KeyEvent, Mods, Tx};

use super::{Editor, Tool};

impl Editor {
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
    use crate::rune_ui::screenshot_thumbnail::editor::{SendList, Sessions, on_key, tests::shot};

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
