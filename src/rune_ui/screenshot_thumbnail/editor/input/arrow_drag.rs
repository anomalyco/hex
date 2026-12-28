//! Endpoint and curve-bend handle gestures for selected lines and arrows, plus
//! direct whole-mark move entry for comment-pin drags.

use super::super::Editor;
use super::super::arrow::{self, LineHandle};
use super::super::marks::{Mark, Tool};
use super::{Gesture, HANDLE_REACH_PT, RESIZE_MIN_PT};

impl Editor {
    /// Starts moving ink mark `index` directly, bypassing handle hit-testing
    /// (used when dragging an arrow's comment pin anchored at its tail).
    pub(in super::super) fn begin_mark_move(&mut self, index: usize, at: [f32; 2]) {
        if self.gesture.is_some() {
            return;
        }
        let Some(Mark::Ink(ink)) = self.marks.get(index) else {
            return;
        };
        let original = ink.points.clone();
        let before = self.snapshot();
        self.select_mark(Some(index));
        self.select_click = None;
        self.draft = None;
        self.gesture = Some(Gesture::Move {
            index,
            start: at,
            pointer: at,
            original,
            before,
        });
    }

    pub(super) fn arrow_handle(&self, at: [f32; 2], scale: f32) -> Option<(usize, LineHandle)> {
        if self.tool != Tool::Select {
            return None;
        }
        let index = self.selected_index()?;
        let Mark::Ink(ink) = self.marks.get(index)? else {
            return None;
        };
        arrow::hit_handle(ink, at, scale, HANDLE_REACH_PT).map(|handle| (index, handle))
    }

    pub(super) fn begin_arrow_handle(&mut self, index: usize, handle: LineHandle, at: [f32; 2]) {
        let Some(Mark::Ink(ink)) = self.marks.get(index) else {
            return;
        };
        let (original, original_bend) = (ink.points.clone(), ink.bend);
        let before = self.snapshot();
        self.select_mark(Some(index));
        self.select_click = None;
        self.draft = None;
        self.gesture = Some(Gesture::ArrowHandle {
            index,
            handle,
            start: at,
            pointer: at,
            original,
            original_bend,
            before,
            shift: false,
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync_arrow_handle(
        &mut self,
        index: usize,
        handle: LineHandle,
        start: [f32; 2],
        original: &[[f32; 2]],
        original_bend: Option<[f32; 2]>,
        pointer: [f32; 2],
        shift: bool,
    ) {
        let scale = self.shot.as_ref().map_or(1.0, |shot| shot.scale);
        let min_len = RESIZE_MIN_PT * scale.max(0.01);
        let snap = self.v11() && shift;
        let (points, bend) = arrow::adjust_handle(
            handle,
            original,
            original_bend,
            start,
            pointer,
            snap,
            min_len,
        );
        if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
            ink.points = points;
            ink.bend = bend;
        }
    }
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods, Phase, Tx};

    use super::super::super::image_layer::DecodedImage;
    use super::super::super::marks::Ink;
    use super::super::super::on_key;
    use super::super::super::style::{ArrowKind, Style};
    use super::super::super::tests::shot;
    use super::*;

    fn editor() -> Editor {
        Editor::still(shot([800, 600], 2.0), [1470.0, 956.0])
    }

    fn key(event: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key: event, mods }
    }

    fn ink(editor: &Editor, index: usize) -> &Ink {
        let Some(Mark::Ink(mark)) = editor.marks.get(index) else {
            panic!("expected ink at {index}");
        };
        mark
    }

    #[test]
    fn line_and_arrow_endpoint_drags_snap_cancel_and_round_trip_history() {
        for tool in [Tool::Arrow, Tool::Line] {
            let mut editor = editor();
            let mut mark = Ink::new(tool, [100.0, 100.0], Style::default());
            mark.points = vec![[100.0, 100.0], [300.0, 100.0]];
            editor.commit_mark(Mark::Ink(mark));
            editor.pick(Tool::Select);
            editor.select_mark(Some(0));
            let history = editor.undo_stack.len();

            // Drag start handle (pure horizontal move), then Esc cancel.
            editor.draw(Phase::Down, [102.0, 101.0]);
            assert!(matches!(
                editor.gesture,
                Some(Gesture::ArrowHandle {
                    handle: LineHandle::Start,
                    ..
                })
            ));
            editor.draw(Phase::Move, [60.0, 100.0]);
            assert_eq!(ink(&editor, 0).points, [[60.0, 100.0], [300.0, 100.0]]);
            assert!(on_key(
                &mut editor,
                &key(Key::Escape, Mods::NONE),
                &mut Tx::default()
            ));
            assert_eq!(ink(&editor, 0).points, [[100.0, 100.0], [300.0, 100.0]]);
            assert_eq!(editor.undo_stack.len(), history);

            // Drag start handle and commit.
            editor.draw(Phase::Down, [100.0, 100.0]);
            editor.draw(Phase::Move, [80.0, 160.0]);
            editor.draw(Phase::Up, [80.0, 160.0]);
            assert_eq!(ink(&editor, 0).points, [[80.0, 160.0], [300.0, 100.0]]);
            assert_eq!(editor.undo_stack.len(), history + 1);

            // Drag end handle with live Shift 45° snap and release.
            editor.draw(Phase::Down, [300.0, 100.0]);
            editor.draw(Phase::Move, [280.0, 200.0]);
            editor.update_modifiers(Mods::SHIFT);
            let len = 200.0_f32.hypot(40.0);
            let snapped = ink(&editor, 0).points[1];
            assert!(
                (snapped[0] - (80.0 + len)).abs() < 0.05 && (snapped[1] - 160.0).abs() < 0.05,
                "{tool:?} snapped to {snapped:?}"
            );
            editor.update_modifiers(Mods::NONE);
            assert_eq!(ink(&editor, 0).points[1], [280.0, 200.0]);
            editor.update_modifiers(Mods::SHIFT);
            editor.draw(Phase::Up, [280.0, 200.0]);
            assert!((ink(&editor, 0).points[1][1] - 160.0).abs() < 0.05);
            assert_eq!(editor.undo_stack.len(), history + 2);

            editor.undo();
            assert_eq!(ink(&editor, 0).points, [[80.0, 160.0], [300.0, 100.0]]);
            editor.undo();
            assert_eq!(ink(&editor, 0).points, [[100.0, 100.0], [300.0, 100.0]]);
            editor.redo();
            assert_eq!(ink(&editor, 0).points, [[80.0, 160.0], [300.0, 100.0]]);
        }
    }

    #[test]
    fn curved_arrow_bend_handle_drags_one_to_one_cancels_and_survives_body_move() {
        let mut editor = editor();
        let style = Style {
            arrow_kind: ArrowKind::Curved,
            ..Style::default()
        };
        let mut mark = Ink::new(Tool::Arrow, [100.0, 200.0], style);
        mark.points = vec![[100.0, 200.0], [300.0, 200.0]];
        editor.commit_mark(Mark::Ink(mark));
        editor.pick(Tool::Select);
        editor.select_mark(Some(0));
        let history = editor.undo_stack.len();

        let default_mid = arrow::curve_midpoint([100.0, 200.0], [300.0, 200.0], None);
        // Clicking the bend handle without moving records no undo step.
        editor.draw(Phase::Down, default_mid);
        editor.draw(Phase::Up, default_mid);
        assert_eq!(ink(&editor, 0).bend, None);
        assert_eq!(editor.undo_stack.len(), history);

        // Dragging the bend handle and cancelling restores `bend == None`.
        editor.draw(Phase::Down, default_mid);
        editor.draw(Phase::Move, [220.0, 120.0]);
        let live_mid = arrow::curve_midpoint([100.0, 200.0], [300.0, 200.0], ink(&editor, 0).bend);
        assert!((live_mid[0] - 220.0).abs() < 1e-3 && (live_mid[1] - 120.0).abs() < 1e-3);
        editor.cancel_gesture();
        assert_eq!(ink(&editor, 0).bend, None);
        assert_eq!(editor.undo_stack.len(), history);

        // Commit bend drag, then undo/redo.
        editor.draw(Phase::Down, default_mid);
        editor.draw(Phase::Move, [220.0, 120.0]);
        editor.draw(Phase::Up, [220.0, 120.0]);
        let saved_bend = ink(&editor, 0).bend;
        assert!(saved_bend.is_some());
        assert_eq!(editor.undo_stack.len(), history + 1);
        editor.undo();
        assert_eq!(ink(&editor, 0).bend, None);
        editor.redo();
        assert_eq!(ink(&editor, 0).bend, saved_bend);

        // Moving the whole arrow preserves chord-local bend and shifts the arc.
        editor.select_mark(Some(0));
        let geom = arrow::geometry(ink(&editor, 0), 2.0).unwrap();
        let body = geom.raw_shaft[geom.raw_shaft.len() / 4];
        editor.draw(Phase::Down, body);
        assert!(matches!(editor.gesture, Some(Gesture::Move { .. })));
        editor.draw(Phase::Move, [body[0] + 40.0, body[1] + 30.0]);
        editor.draw(Phase::Up, [body[0] + 40.0, body[1] + 30.0]);
        assert_eq!(ink(&editor, 0).points, [[140.0, 230.0], [340.0, 230.0]]);
        assert_eq!(ink(&editor, 0).bend, saved_bend);
        let moved_mid = arrow::curve_midpoint([140.0, 230.0], [340.0, 230.0], ink(&editor, 0).bend);
        assert!((moved_mid[0] - 260.0).abs() < 1e-3 && (moved_mid[1] - 150.0).abs() < 1e-3);
    }

    #[test]
    fn arrow_handles_are_gated_to_select_and_beat_overlapping_images() {
        let mut editor = editor();
        let mut mark = Ink::new(Tool::Arrow, [20.0, 30.0], Style::default());
        mark.points = vec![[20.0, 30.0], [160.0, 70.0]];
        editor.commit_mark(Mark::Ink(mark));
        assert_eq!(editor.tool, Tool::Arrow);
        assert_eq!(editor.selected_index(), Some(0));
        assert!(
            !editor.hits_selected_ink_handle([20.0, 30.0], 2.0),
            "invisible handles must not capture presses outside Select"
        );

        let _id = editor
            .insert_decoded_image(
                DecodedImage {
                    width: 200,
                    height: 200,
                    rgba: vec![180; 200 * 200 * 4],
                },
                Some([160.0, 70.0]),
            )
            .unwrap();
        editor.pick(Tool::Select);
        editor.select_mark(Some(0));
        assert!(editor.hits_selected_ink_handle([160.0, 70.0], 2.0));
        editor.draw(Phase::Down, [160.0, 70.0]);
        assert!(editor.image_drag.is_none());
        assert!(matches!(
            editor.gesture,
            Some(Gesture::ArrowHandle {
                handle: LineHandle::End,
                ..
            })
        ));
        editor.cancel_gesture();
    }
}
