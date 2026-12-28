//! Capture › Screenshots › Close editor after copy: once a still's Copy has
//! put the edited picture on the clipboard, the editor closes and the card it
//! was opened from is dismissed, as its ✕ would dismiss it (a saved file
//! stays; an unsaved shot's claim is released). A failed copy never gets
//! here, so the editor stays open with its failure and the edits. Recordings
//! keep their own close rule, and off, a copy only shows "Copied".

use rune::Tx;

use super::{Editor, Listen};
use crate::desktop::i18n::tr;

impl Editor {
    /// Whether an export, save panel, or dictation the window must not cut
    /// short is still running.
    pub(super) fn busy_closing(&self) -> bool {
        self.listen != Listen::Idle || self.export_busy()
    }

    /// A still's copy for the shot open as `generation` succeeded.
    pub(super) fn copied_if(&mut self, generation: u64, tx: &mut Tx) {
        if self.generation == generation {
            self.copied(
                crate::labs::capture() && crate::app_settings::screenshot_settings().copy_closes,
                tx,
            );
        }
    }

    /// A still's copy succeeded: close with its card when `close`, the
    /// editor is still showing (not already closed or flying back), and
    /// nothing the window must not cut short is running; else say so.
    fn copied(&mut self, close: bool, tx: &mut Tx) {
        if close && self.on && self.leaving.is_none() && self.clip.is_none() && !self.busy_closing()
        {
            self.dismiss_card();
            self.close(tx);
        } else {
            self.note(tr("Copied").to_owned(), tx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::Lent;
    use super::super::super::tests::{DISMISSED, LENT};
    use super::super::tests::shot;
    use super::super::{Editor, From, Listen, zoom};
    use rune::Tx;

    fn from_card(card: u64) -> Editor {
        let mut editor = Editor::still(shot([400, 300], 2.0), [1470.0, 956.0]);
        editor.zoom = Some(zoom::Zoom::new(From {
            card,
            rect: [100.0, 100.0, 200.0, 150.0],
            reduced: false,
        }));
        editor
    }

    #[test]
    fn on_a_copy_closes_the_editor_and_dismisses_its_card() {
        DISMISSED.with(|d| d.borrow_mut().clear());
        LENT.with(|l| l.borrow_mut().clear());
        let mut editor = from_card(11);
        editor.copied(true, &mut Tx::default());
        assert!(!editor.on, "the editor closes");
        assert!(editor.zoom.is_none(), "nothing flies back");
        assert_eq!(DISMISSED.with(|d| d.borrow().clone()), vec![11]);
        assert!(
            !LENT.with(|l| l.borrow().contains(&(11, Lent::No))),
            "the card is dismissed, not returned to the stack"
        );
    }

    #[test]
    fn off_a_copy_keeps_the_editor_and_its_card() {
        DISMISSED.with(|d| d.borrow_mut().clear());
        let mut editor = from_card(12);
        editor.copied(false, &mut Tx::default());
        assert!(editor.on && editor.zoom.is_some());
        assert_eq!(
            editor.note.as_ref().map(|(n, _)| n.as_str()),
            Some("Copied")
        );
        assert!(DISMISSED.with(|d| d.borrow().is_empty()));
    }

    #[test]
    fn a_copy_landing_after_the_editor_closed_leaves_the_card_alone() {
        DISMISSED.with(|d| d.borrow_mut().clear());
        let mut editor = from_card(14);
        let mut tx = Tx::default();
        editor.close(&mut tx);
        assert!(editor.leaving.is_some(), "the editor is closing");
        editor.copied(true, &mut tx);
        assert!(
            DISMISSED.with(|d| d.borrow().is_empty()),
            "the card flying back is not dismissed"
        );
        assert!(editor.zoom.is_some(), "the fly-back keeps its card");
    }

    #[test]
    fn a_dictation_over_the_shot_keeps_the_editor_open() {
        DISMISSED.with(|d| d.borrow_mut().clear());
        let mut editor = from_card(13);
        editor.listen = Listen::Recording;
        editor.copied(true, &mut Tx::default());
        assert!(editor.on && editor.zoom.is_some());
        assert!(DISMISSED.with(|d| d.borrow().is_empty()));
    }
}
