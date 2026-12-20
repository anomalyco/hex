//! Canvas pointer gestures for drawing, selecting, moving, resizing and crop.
//!
//! A gesture keeps the raw pointer and the points it started from, so a live
//! Shift press or release can recompute the result from the original geometry
//! while the pointer stays still.

use std::f32::consts::PI;
use std::sync::OnceLock;
use std::time::Instant;

use rune::{Mods, Phase};

use super::Editor;
use super::image_layer::Snapshot;
use super::marks::{self, Ink, Mark, Tool};

/// How near a selected shape's corner, in points, a press grabs its handle.
const HANDLE_REACH_PT: f32 = 10.0;
/// A resize drag shorter than this on either axis, in points, keeps the shape.
const RESIZE_MIN_PT: f32 = 3.0;
/// Two Select clicks within this interval and distance may open text or notes.
const DOUBLE_CLICK_SECS: f64 = 0.5;
const DOUBLE_CLICK_SLOP_PT: f32 = 4.0;

/// One in-flight pointer gesture on the shot.
#[derive(Clone, Debug)]
pub(crate) enum Gesture {
    /// A two-endpoint tool being dragged out.
    Draw {
        tool: Tool,
        start: [f32; 2],
        pointer: [f32; 2],
        shift: bool,
    },
    /// A freehand pen path; its points live in the editor draft.
    Pen,
    /// Moving a selected ink mark.
    Move {
        index: usize,
        start: [f32; 2],
        pointer: [f32; 2],
        original: Vec<[f32; 2]>,
        before: Snapshot,
    },
    /// Resizing a selected box, redaction or spotlight by a corner.
    Resize {
        index: usize,
        fixed: [f32; 2],
        pointer: [f32; 2],
        original: Vec<[f32; 2]>,
        before: Snapshot,
        shift: bool,
    },
    /// Dragging out a new crop rectangle.
    Crop { start: [f32; 2], pointer: [f32; 2] },
}

#[derive(Clone, Copy)]
struct ResizeHandle {
    index: usize,
    fixed: [f32; 2],
}

#[derive(Clone, Copy)]
pub(super) struct SelectClick {
    time: f64,
    at: [f32; 2],
    index: usize,
}

static CLOCK_ORIGIN: OnceLock<Instant> = OnceLock::new();

#[cfg(test)]
thread_local! {
    static TEST_CLOCK: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

fn now_secs() -> f64 {
    #[cfg(test)]
    if let Some(seconds) = TEST_CLOCK.with(|clock| clock.get()) {
        return seconds;
    }
    CLOCK_ORIGIN
        .get_or_init(Instant::now)
        .elapsed()
        .as_secs_f64()
}

#[cfg(test)]
pub(super) fn set_test_clock(seconds: Option<f64>) {
    TEST_CLOCK.with(|clock| clock.set(seconds));
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Editor {
    /// Runs the active drawing, selection, text or crop tool at `at`.
    pub(super) fn draw_tool(&mut self, phase: Phase, at: [f32; 2]) {
        let Some((size, scale)) = self.shot.as_ref().map(|shot| (shot.size, shot.scale)) else {
            return;
        };
        let v11 = self.v11();
        match phase {
            Phase::Down => self.pointer_down(at, scale, v11),
            Phase::Move => self.pointer_move(at),
            Phase::Up => self.pointer_up(at, size, scale, v11),
        }
    }

    /// Updates the held modifiers while a gesture is active, recomputing a
    /// live shape or resize from its original geometry so stationary Shift
    /// presses and releases snap and unsnap in place.
    pub(super) fn update_modifiers(&mut self, mods: Mods) {
        let Some(mut gesture) = self.gesture.take() else {
            return;
        };
        let changed = match &mut gesture {
            Gesture::Draw { shift, .. } | Gesture::Resize { shift, .. } => {
                let changed = *shift != mods.shift;
                *shift = mods.shift;
                changed
            }
            Gesture::Pen | Gesture::Move { .. } | Gesture::Crop { .. } => false,
        };
        if changed {
            self.apply_gesture(&gesture);
        }
        self.gesture = Some(gesture);
    }

    /// Abandons the active gesture, restoring a moved or resized mark.
    pub(super) fn cancel_gesture(&mut self) {
        if let Some(gesture) = self.gesture.take() {
            match gesture {
                Gesture::Move {
                    index, original, ..
                }
                | Gesture::Resize {
                    index, original, ..
                } => {
                    if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
                        ink.points = original;
                    }
                }
                Gesture::Crop { .. } | Gesture::Draw { .. } | Gesture::Pen => {}
            }
        }
        self.draft = None;
        self.cropping = None;
        self.pending_image_click = None;
        self.select_click = None;
    }

    /// Drops any select-click left waiting for a double click.
    pub(super) fn forget_select_click(&mut self) {
        self.select_click = None;
    }

    fn pointer_down(&mut self, at: [f32; 2], scale: f32, v11: bool) {
        if self.gesture.is_some() {
            return;
        }
        if v11 && let Some(handle) = self.resize_handle(at, scale) {
            self.begin_resize(handle, at);
            return;
        }
        if v11 && self.tool == Tool::Select {
            self.select_press(at, scale);
            return;
        }
        if !v11
            && !matches!(
                self.tool,
                Tool::Pen | Tool::Arrow | Tool::Box | Tool::Text | Tool::Redact | Tool::Crop
            )
        {
            return;
        }
        self.select_click = None;
        self.draft = None;
        match self.tool {
            Tool::Text => {
                self.gesture = None;
                let mut at = at;
                if !v11 {
                    // The legacy overlay centers its first line on the click.
                    at[1] -= f32::from(self.active_style().size) * scale * 1.2 * 0.5;
                }
                self.start_text(at, None);
            }
            Tool::Crop => {
                if v11 {
                    self.select_mark(None);
                }
                self.cropping = Some((at, at));
                self.gesture = Some(Gesture::Crop {
                    start: at,
                    pointer: at,
                });
            }
            Tool::Pen => {
                if v11 {
                    self.select_mark(None);
                }
                let style = self.active_style();
                self.draft = Some(Mark::Ink(Ink::new(Tool::Pen, at, style)));
                self.gesture = Some(Gesture::Pen);
            }
            tool @ (Tool::Line
            | Tool::Arrow
            | Tool::Box
            | Tool::Highlight
            | Tool::Spotlight
            | Tool::Redact) => {
                if v11 {
                    self.select_mark(None);
                }
                let style = self.active_style();
                self.draft = Some(Mark::Ink(Ink::new(tool, at, style)));
                self.gesture = Some(Gesture::Draw {
                    tool,
                    start: at,
                    pointer: at,
                    shift: false,
                });
            }
            Tool::Select => {}
        }
    }

    fn pointer_move(&mut self, at: [f32; 2]) {
        let Some(mut gesture) = self.gesture.take() else {
            return;
        };
        match &mut gesture {
            Gesture::Draw { pointer, .. }
            | Gesture::Move { pointer, .. }
            | Gesture::Resize { pointer, .. }
            | Gesture::Crop { pointer, .. } => *pointer = at,
            Gesture::Pen => {}
        }
        if !matches!(gesture, Gesture::Pen) {
            self.apply_gesture(&gesture);
        } else if let Some(Mark::Ink(ink)) = &mut self.draft
            && ink.tool == Tool::Pen
            && ink.points.last() != Some(&at)
        {
            ink.points.push(at);
        }
        self.gesture = Some(gesture);
    }

    fn pointer_up(&mut self, at: [f32; 2], size: [u32; 2], scale: f32, v11: bool) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        match gesture {
            Gesture::Crop { start, .. } => {
                self.cropping = None;
                self.draft = None;
                let next = marks::crop_rect(start, at, size, scale);
                if next != self.crop {
                    let before = self.snapshot();
                    self.crop = next;
                    self.push_undo(before);
                }
                if v11 && next.is_some() {
                    self.pick(Tool::Select);
                }
            }
            Gesture::Pen => {
                if let Some(Mark::Ink(ink)) = &mut self.draft
                    && ink.tool == Tool::Pen
                    && ink.points.last() != Some(&at)
                {
                    ink.points.push(at);
                }
                self.finish_drawn(scale, v11);
            }
            Gesture::Draw {
                tool, start, shift, ..
            } => {
                self.sync_draw(tool, start, at, shift);
                self.finish_drawn(scale, v11);
            }
            Gesture::Move {
                index,
                start,
                original,
                before,
                ..
            } => {
                self.apply_move(index, start, at, &original);
                let changed = matches!(
                    self.marks.get(index),
                    Some(Mark::Ink(ink)) if ink.points != original
                );
                if changed {
                    self.push_undo(before);
                }
            }
            Gesture::Resize {
                index,
                fixed,
                original,
                before,
                shift,
                ..
            } => {
                self.sync_resize(index, fixed, &original, at, shift);
                let changed = matches!(
                    self.marks.get(index),
                    Some(Mark::Ink(ink)) if ink.points != original
                );
                if changed {
                    self.push_undo(before);
                }
            }
        }
    }

    fn finish_drawn(&mut self, scale: f32, v11: bool) {
        let Some(mark) = self.draft.take().and_then(|mark| mark.finished(scale)) else {
            return;
        };
        let arrow = matches!(&mark, Mark::Ink(ink) if ink.tool == Tool::Arrow);
        self.commit_mark(mark);
        if !v11 {
            self.select_mark(None);
            return;
        }
        if arrow {
            let index = self.marks.len() - 1;
            self.open_note(index);
        }
    }

    fn select_press(&mut self, at: [f32; 2], scale: f32) {
        let Some(index) = self.hit_ink(at, scale) else {
            self.select_click = None;
            self.select_mark(None);
            return;
        };
        if self
            .select_click
            .is_some_and(|last| self.selected_index() != Some(last.index))
        {
            self.select_click = None;
        }
        self.select_mark(Some(index));
        if self.record_click(at, index, scale) {
            let tool = match self.marks.get(index) {
                Some(Mark::Ink(ink)) => ink.tool,
                _ => Tool::Select,
            };
            match tool {
                Tool::Text => {
                    self.draft = None;
                    self.start_text(at, Some(index));
                    return;
                }
                Tool::Arrow => {
                    self.draft = None;
                    self.open_note(index);
                    return;
                }
                _ => {}
            }
        }
        let Some(Mark::Ink(ink)) = self.marks.get(index) else {
            return;
        };
        let original = ink.points.clone();

        let before = self.snapshot();
        self.gesture = Some(Gesture::Move {
            index,
            start: at,
            pointer: at,
            original,
            before,
        });
    }

    fn record_click(&mut self, at: [f32; 2], index: usize, scale: f32) -> bool {
        let time = now_secs();

        let double = self.select_click.is_some_and(|last| {
            last.index == index
                && time >= last.time
                && time - last.time <= DOUBLE_CLICK_SECS
                && distance(at, last.at) <= DOUBLE_CLICK_SLOP_PT * scale
        });
        self.select_click = if double {
            None
        } else {
            Some(SelectClick { time, at, index })
        };
        double
    }

    fn hit_ink(&self, at: [f32; 2], scale: f32) -> Option<usize> {
        self.marks
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, mark)| match mark {
                Mark::Ink(ink)
                    if ink.tool != Tool::Select && ink.tool != Tool::Crop && ink.hit(at, scale) =>
                {
                    Some(i)
                }
                _ => None,
            })
    }

    fn resize_handle(&self, at: [f32; 2], scale: f32) -> Option<ResizeHandle> {
        let index = self.selected_index()?;

        let Mark::Ink(ink) = self.marks.get(index)? else {
            return None;
        };
        if !matches!(ink.tool, Tool::Box | Tool::Redact | Tool::Spotlight) {
            return None;
        }
        let [left, top, right, bottom] = ink.bounds(scale);

        let corners = [[left, top], [right, top], [right, bottom], [left, bottom]];

        let reach = HANDLE_REACH_PT * scale;

        let corner = corners
            .iter()
            .position(|&point| distance(point, at) <= reach)?;
        Some(ResizeHandle {
            index,
            fixed: corners[(corner + 2) % 4],
        })
    }

    fn begin_resize(&mut self, handle: ResizeHandle, at: [f32; 2]) {
        let Some(Mark::Ink(ink)) = self.marks.get(handle.index) else {
            return;
        };
        let original = ink.points.clone();

        let before = self.snapshot();
        self.select_mark(Some(handle.index));
        self.select_click = None;
        self.draft = None;
        self.gesture = Some(Gesture::Resize {
            index: handle.index,
            fixed: handle.fixed,
            pointer: at,
            original,
            before,
            shift: false,
        });
    }

    fn apply_gesture(&mut self, gesture: &Gesture) {
        match gesture {
            Gesture::Draw {
                tool,
                start,
                pointer,
                shift,
            } => self.sync_draw(*tool, *start, *pointer, *shift),
            Gesture::Pen => {}
            Gesture::Move {
                index,
                start,
                pointer,
                original,
                ..
            } => self.apply_move(*index, *start, *pointer, original),
            Gesture::Resize {
                index,
                fixed,
                pointer,
                original,
                shift,
                ..
            } => self.sync_resize(*index, *fixed, original, *pointer, *shift),
            Gesture::Crop { start, pointer } => {
                self.cropping = Some((*start, *pointer));
            }
        }
    }

    fn sync_draw(&mut self, tool: Tool, start: [f32; 2], pointer: [f32; 2], shift: bool) {
        let mut end = pointer;
        if self.v11() && shift {
            let dx = pointer[0] - start[0];

            let dy = pointer[1] - start[1];
            match tool {
                Tool::Line | Tool::Arrow => {
                    let angle = (dy.atan2(dx) * 4.0 / PI).round() * PI / 4.0;

                    let length = dx.hypot(dy);
                    end = [
                        start[0] + length * angle.cos(),
                        start[1] + length * angle.sin(),
                    ];
                }
                Tool::Box | Tool::Spotlight => {
                    let size = dx.abs().max(dy.abs());

                    let sx = if dx < 0.0 { -1.0 } else { 1.0 };

                    let sy = if dy < 0.0 { -1.0 } else { 1.0 };
                    end = [start[0] + sx * size, start[1] + sy * size];
                }
                _ => {}
            }
        }
        if let Some(Mark::Ink(ink)) = &mut self.draft {
            if ink.points.len() >= 2 {
                ink.points[1] = end;
            } else if ink.points.len() == 1 {
                ink.points.push(end);
            } else {
                ink.points = vec![start, end];
            }
        }
    }

    fn apply_move(
        &mut self,
        index: usize,
        start: [f32; 2],
        pointer: [f32; 2],
        original: &[[f32; 2]],
    ) {
        let dx = pointer[0] - start[0];

        let dy = pointer[1] - start[1];
        if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
            ink.points = original
                .iter()
                .map(|point| [point[0] + dx, point[1] + dy])
                .collect();
        }
        let scale = self.shot.as_ref().map_or(1.0, |shot| shot.scale);
        if dx.hypot(dy) > DOUBLE_CLICK_SLOP_PT * scale.max(0.01) {
            self.select_click = None;
        }
    }

    fn sync_resize(
        &mut self,
        index: usize,
        fixed: [f32; 2],
        original: &[[f32; 2]],
        pointer: [f32; 2],
        shift: bool,
    ) {
        let Some(tool) = self.marks.get(index).and_then(|mark| match mark {
            Mark::Ink(ink) => Some(ink.tool),
            _ => None,
        }) else {
            return;
        };
        let v11 = self.v11();

        let scale = self.shot.as_ref().map_or(1.0, |shot| shot.scale);

        let mut dx = pointer[0] - fixed[0];

        let mut dy = pointer[1] - fixed[1];
        if v11 && shift && matches!(tool, Tool::Box | Tool::Spotlight) {
            let size = dx.abs().max(dy.abs());
            dx = if dx < 0.0 { -size } else { size };
            dy = if dy < 0.0 { -size } else { size };
        }
        let minimum = RESIZE_MIN_PT * scale.max(0.01);

        let points = if dx.abs() >= minimum && dy.abs() >= minimum {
            let end = [fixed[0] + dx, fixed[1] + dy];

            let mut points = original.to_vec();
            if points.len() >= 2 {
                points[0] = fixed;
                points[1] = end;
            } else {
                points = vec![fixed, end];
            }
            points
        } else {
            original.to_vec()
        };
        if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
            ink.points = points;
        }
    }
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods, Tx};

    use super::super::image_layer::DecodedImage;
    use super::super::style::Style;
    use super::super::tests::shot;
    use super::super::{Editor, on_key};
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

    fn arrow_mark() -> Mark {
        let mut mark = Ink::new(Tool::Arrow, [20.0, 30.0], Style::default());
        mark.points = vec![[20.0, 30.0], [160.0, 70.0]];
        Mark::Ink(mark)
    }

    #[test]
    fn new_drawing_tools_create_ink_with_the_active_style() {
        let mut editor = editor();
        for tool in [
            Tool::Pen,
            Tool::Line,
            Tool::Arrow,
            Tool::Box,
            Tool::Highlight,
            Tool::Spotlight,
            Tool::Redact,
        ] {
            editor.pick(tool);
            let style = editor.active_style();

            let before = editor.marks.len();
            editor.draw(Phase::Down, [40.0, 50.0]);
            editor.draw(Phase::Move, [70.0, 90.0]);
            editor.draw(Phase::Move, [180.0, 140.0]);
            editor.draw(Phase::Up, [180.0, 140.0]);
            assert_eq!(editor.marks.len(), before + 1, "{tool:?}");
            let mark = ink(&editor, before);
            assert_eq!(mark.tool, tool);
            assert_eq!(mark.style, style);
            assert!(mark.points.len() >= 2);
            if tool == Tool::Arrow {
                assert!(editor.note_open(), "arrow asks for a comment");
                editor.close_note(false);
            }
        }
    }

    #[test]
    fn stationary_shift_snaps_and_releases_from_the_raw_pointer() {
        let mut editor = editor();
        editor.pick(Tool::Arrow);
        editor.draw(Phase::Down, [100.0, 100.0]);
        editor.update_modifiers(Mods::SHIFT);
        editor.draw(Phase::Move, [300.0, 180.0]);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected arrow draft");
        };
        let length = 200.0_f32.hypot(80.0);
        assert!(
            (draft.points[1][0] - (100.0 + length)).abs() < 0.05
                && (draft.points[1][1] - 100.0).abs() < 0.05,
            "snapped along 0°: {:?}",
            draft.points[1]
        );
        editor.update_modifiers(Mods::NONE);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected arrow draft");
        };
        assert_eq!(draft.points[1], [300.0, 180.0]);

        let pressed = on_key(
            &mut editor,
            &key(
                Key::Modifier {
                    modifier: rune::Modifier::ShiftLeft,
                    pressed: true,
                },
                Mods::SHIFT,
            ),
            &mut Tx::default(),
        );
        assert!(pressed);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected arrow draft");
        };
        assert!((draft.points[1][1] - 100.0).abs() < 0.05);
        let released = on_key(
            &mut editor,
            &key(
                Key::Modifier {
                    modifier: rune::Modifier::ShiftLeft,
                    pressed: false,
                },
                Mods::NONE,
            ),
            &mut Tx::default(),
        );
        assert!(released);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected arrow draft");
        };
        assert_eq!(draft.points[1], [300.0, 180.0]);
        editor.draw(Phase::Up, [300.0, 180.0]);
        assert_eq!(ink(&editor, 0).points[1], [300.0, 180.0]);

        editor.close_note(false);
        editor.pick(Tool::Box);
        editor.draw(Phase::Down, [100.0, 100.0]);
        editor.update_modifiers(Mods::SHIFT);
        editor.draw(Phase::Move, [200.0, 140.0]);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected box draft");
        };
        assert_eq!(draft.points[1], [200.0, 200.0], "square from its start");
        editor.update_modifiers(Mods::NONE);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected box draft");
        };
        assert_eq!(draft.points[1], [200.0, 140.0]);
        editor.draw(Phase::Up, [200.0, 140.0]);
    }

    #[test]
    fn selecting_moves_a_mark_and_cancel_restores_it_without_history() {
        let mut editor = editor();
        editor.commit_mark(arrow_mark());
        editor.pick(Tool::Select);
        let history = editor.undo_stack.len();
        editor.draw(Phase::Down, [90.0, 50.0]);
        assert_eq!(editor.selected_index(), Some(0));
        editor.draw(Phase::Move, [110.0, 70.0]);
        assert_eq!(ink(&editor, 0).points, [[40.0, 50.0], [180.0, 90.0]]);
        editor.cancel_gesture();
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [160.0, 70.0]]);
        assert_eq!(editor.undo_stack.len(), history);
        assert!(editor.gesture.is_none());

        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Move, [110.0, 70.0]);
        editor.draw(Phase::Up, [110.0, 70.0]);
        assert_eq!(ink(&editor, 0).points, [[40.0, 50.0], [180.0, 90.0]]);
        assert_eq!(editor.undo_stack.len(), history + 1);
        editor.undo();
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [160.0, 70.0]]);

        editor.draw(Phase::Down, [500.0, 500.0]);
        editor.draw(Phase::Up, [500.0, 500.0]);
        assert_eq!(editor.selected_index(), None);
    }

    #[test]
    fn resizing_keeps_the_opposite_corner_supports_live_shift_and_cancels() {
        let mut editor = editor();
        editor.commit_mark(Mark::Ink(Ink::new(
            Tool::Box,
            [20.0, 30.0],
            Style::default(),
        )));
        editor.marks[0] = {
            let mut mark = Ink::new(Tool::Box, [20.0, 30.0], Style::default());
            mark.points = vec![[20.0, 30.0], [120.0, 90.0]];
            Mark::Ink(mark)
        };
        editor.pick(Tool::Select);
        editor.select_mark(Some(0));
        let history = editor.undo_stack.len();

        // Drag the top-left handle; the bottom-right stays anchored.
        editor.draw(Phase::Down, [24.0, 34.0]);
        editor.draw(Phase::Move, [10.0, 20.0]);
        assert_eq!(ink(&editor, 0).points, [[120.0, 90.0], [10.0, 20.0]]);
        editor.cancel_gesture();
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [120.0, 90.0]]);
        assert_eq!(editor.undo_stack.len(), history);

        // Drag the bottom-right handle; Shift makes it square while held live.
        editor.draw(Phase::Down, [118.0, 88.0]);
        editor.update_modifiers(Mods::SHIFT);
        editor.draw(Phase::Move, [200.0, 120.0]);
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [200.0, 210.0]]);
        editor.update_modifiers(Mods::NONE);
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [200.0, 120.0]]);
        editor.draw(Phase::Up, [200.0, 120.0]);
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [200.0, 120.0]]);
        assert_eq!(editor.undo_stack.len(), history + 1);
        editor.undo();
        assert_eq!(ink(&editor, 0).points, [[20.0, 30.0], [120.0, 90.0]]);
    }

    #[test]
    fn select_double_click_edits_text_and_arrows_by_time_and_point() {
        set_test_clock(Some(0.0));
        let mut editor = editor();

        let mut text = Ink::new(Tool::Text, [20.0, 30.0], Style::text());
        text.text = "Hi".into();
        editor.commit_mark(Mark::Ink(text));
        editor.pick(Tool::Select);
        for _ in 0..2 {
            editor.draw(Phase::Down, [28.0, 38.0]);
            editor.draw(Phase::Up, [28.0, 38.0]);
        }
        assert_eq!(editor.writing.index, Some(0));
        assert_eq!(
            editor.typing.as_ref().map(|(_, value)| value.as_str()),
            Some("Hi")
        );
        editor.cancel_typing();

        editor.marks.push(arrow_mark());
        editor.pick(Tool::Select);
        editor.select_mark(None);
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert!(!editor.note_open());
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert!(editor.note_open());
        editor.close_note(false);

        // Far apart in time is not a double click.
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        set_test_clock(Some(1.0));
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert!(!editor.note_open());
        // Far apart in points is not a double click either.
        set_test_clock(Some(1.1));
        editor.draw(Phase::Down, [110.0, 50.0]);
        editor.draw(Phase::Up, [110.0, 50.0]);
        assert!(!editor.note_open());
        set_test_clock(None);
    }

    #[test]
    fn canceling_ink_gesture_clears_pending_click_and_image_click_still_selects() {
        let mut editor = editor();
        editor.pick(Tool::Pen);
        editor.draw(Phase::Down, [100.0, 100.0]);
        editor.pending_image_click = Some((7, [100.0, 100.0]));
        editor.cancel_gesture();
        assert!(editor.pending_image_click.is_none());
        assert!(editor.gesture.is_none());
        assert!(editor.draft.is_none());

        let id = editor
            .insert_decoded_image(
                DecodedImage {
                    width: 4,
                    height: 4,
                    rgba: vec![180; 4 * 4 * 4],
                },
                Some([120.0, 100.0]),
            )
            .unwrap();
        let rect = editor.image_mark(id).unwrap().rect;

        let point = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        editor.pick(Tool::Pen);
        editor.draw(Phase::Down, point);
        assert!(editor.pending_image_click.is_some());
        assert!(editor.gesture.is_some());
        editor.draw(Phase::Up, point);
        assert_eq!(editor.selected_image, Some(id));
        assert_eq!(editor.marks.len(), 1, "no stray ink on image click");
        assert!(editor.pending_image_click.is_none());
    }

    #[test]
    fn escape_cancels_a_crop_drag_and_crop_still_commits_and_clears() {
        let mut editor = editor();
        editor.pick(Tool::Crop);
        editor.draw(Phase::Down, [10.0, 10.0]);
        editor.draw(Phase::Move, [100.0, 80.0]);
        assert!(editor.cropping.is_some());
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert!(editor.cropping.is_none());
        assert!(editor.crop.is_none());
        assert!(editor.gesture.is_none());

        editor.draw(Phase::Down, [20.0, 20.0]);
        editor.draw(Phase::Move, [200.0, 160.0]);
        editor.draw(Phase::Up, [200.0, 160.0]);
        assert_eq!(editor.crop, Some([20.0, 20.0, 180.0, 140.0]));
        assert_eq!(
            editor.tool,
            Tool::Select,
            "a valid v11 crop applies and returns to Select"
        );
        assert!(editor.selected_index().is_none());
        assert!(editor.draft.is_none());
        assert_eq!(editor.viewport(), [20.0, 20.0, 180.0, 140.0]);

        editor.pick(Tool::Crop);
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        editor.draw(Phase::Down, [60.0, 60.0]);
        editor.draw(Phase::Up, [60.0, 60.0]);
        assert_eq!(editor.crop, None, "a crop click clears the crop");
        assert_eq!(editor.tool, Tool::Crop, "a reset click stays in Crop");
    }

    #[test]
    fn v11_crop_applies_switches_to_select_and_reenters_full_shot() {
        let mut editor = editor();

        let arrow = arrow_mark();
        editor.commit_mark(arrow.clone());
        editor.pick(Tool::Crop);
        editor.select_mark(Some(0));
        editor.draw(Phase::Down, [100.0, 80.0]);
        assert!(
            editor.selected_index().is_none(),
            "starting a crop clears a stale selection"
        );
        assert!(editor.cropping.is_some());
        editor.draw(Phase::Move, [500.0, 380.0]);
        editor.draw(Phase::Up, [500.0, 380.0]);
        assert_eq!(editor.crop, Some([100.0, 80.0, 400.0, 300.0]));
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.selected_index(), None);
        assert_eq!(editor.marks, vec![arrow.clone()], "marks keep shot pixels");
        assert_eq!(editor.viewport(), [100.0, 80.0, 400.0, 300.0]);
        let layout = editor.layout();

        let ratio = layout.image[2] / layout.image[3];
        assert!(
            (ratio - 400.0 / 300.0).abs() < 0.05,
            "layout fits the cropped viewport: {ratio}"
        );

        editor.undo();
        assert_eq!(editor.crop, None);
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        editor.redo();
        assert_eq!(editor.crop, Some([100.0, 80.0, 400.0, 300.0]));
        assert_eq!(editor.viewport(), [100.0, 80.0, 400.0, 300.0]);

        editor.pick(Tool::Crop);
        assert_eq!(editor.tool, Tool::Crop);
        assert_eq!(editor.crop, Some([100.0, 80.0, 400.0, 300.0]));
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        let history = editor.undo_stack.len();
        editor.draw(Phase::Down, [100.0, 80.0]);
        editor.draw(Phase::Move, [500.0, 380.0]);
        editor.draw(Phase::Up, [500.0, 380.0]);
        assert_eq!(editor.tool, Tool::Select, "even an unchanged crop applies");
        assert_eq!(editor.crop, Some([100.0, 80.0, 400.0, 300.0]));
        assert_eq!(editor.viewport(), [100.0, 80.0, 400.0, 300.0]);
        assert_eq!(editor.undo_stack.len(), history);

        editor.pick(Tool::Crop);
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        editor.draw(Phase::Down, [200.0, 150.0]);
        editor.draw(Phase::Move, [600.0, 450.0]);
        editor.draw(Phase::Up, [600.0, 450.0]);
        assert_eq!(editor.crop, Some([200.0, 150.0, 400.0, 300.0]));
        assert_eq!(editor.tool, Tool::Select);
        assert_eq!(editor.viewport(), [200.0, 150.0, 400.0, 300.0]);
        assert_eq!(editor.marks, vec![arrow]);
    }

    #[test]
    fn viewport_drags_translate_pointer_coordinates_after_crop() {
        let editor = Editor::still(shot([800, 600], 2.0), [1440.0, 640.0]);

        let mut rt = crate::rune_ui::offscreen::runtime(
            editor,
            super::super::view::view,
            (1440.0, 640.0),
            rune::Env {
                system_dark: true,
                scale: 1.0,
            },
            rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.frame(0.0);
        rt.settle_all();
        rt.frame(0.0);
        let shot_point = |rt: &rune::Runtime<Editor>, shot_point: [f32; 2]| {
            let layout = rt.state.layout();

            let [vx, vy, ..] = rt.state.viewport();
            [
                layout.panel[0] + layout.image[0] + (shot_point[0] - vx) * layout.fit,
                layout.panel[1] + layout.image[1] + (shot_point[1] - vy) * layout.fit,
            ]
        };
        let presented_point = |rt: &rune::Runtime<Editor>, shot_point: [f32; 2]| {
            let ([x, y, w, h], _) = rt.presented("shot").expect("presented shot");

            let [vx, vy, vw, vh] = rt.state.viewport();
            [
                x + (shot_point[0] - vx) / vw * w,
                y + (shot_point[1] - vy) / vh * h,
            ]
        };
        let drag = |rt: &mut rune::Runtime<Editor>, from: [f32; 2], to: [f32; 2]| {
            rt.pointer_move(from[0], from[1]);
            rt.frame(0.0);
            rt.pointer_down(from[0], from[1]);
            rt.frame(0.0);
            rt.pointer_move((from[0] + to[0]) * 0.5, (from[1] + to[1]) * 0.5);
            rt.frame(0.0);
            rt.pointer_move(to[0], to[1]);
            rt.frame(0.0);
            rt.pointer_up(to[0], to[1]);
            rt.frame(0.0);
        };
        let close = |got: f32, want: f32| (got - want).abs() <= 1.5;

        // Removing inline options must leave the shot in place.
        assert_eq!(rt.state.layout().bar_h, super::super::TOOLS_H);
        rt.update(|s: &mut Editor, _| s.pick(Tool::Crop));
        rt.frame(0.0);
        rt.frame(0.0);
        let target = shot_point(&rt, [100.0, 80.0]);

        let presented = presented_point(&rt, [100.0, 80.0]);
        assert_eq!(rt.state.layout().bar_h, super::super::TOOLS_H);
        assert!(
            close(target[0], presented[0]) && close(target[1], presented[1]),
            "same-row tool switch moved the shot: target {target:?} presented {presented:?}"
        );
        let from = presented_point(&rt, [100.0, 80.0]);

        let to = presented_point(&rt, [500.0, 380.0]);
        drag(&mut rt, from, to);
        let crop = rt.state.crop.expect("a real crop drag applies");
        for (got, want) in crop.into_iter().zip([100.0, 80.0, 400.0, 300.0]) {
            assert!(close(got, want), "crop {crop:?}");
        }
        assert_eq!(rt.state.tool, Tool::Select);
        assert_eq!(rt.state.viewport(), crop);

        rt.settle_all();
        rt.frame(0.0);
        let settled = shot_point(&rt, [100.0, 80.0]);

        let drawn = presented_point(&rt, [100.0, 80.0]);
        assert!(
            close(settled[0], drawn[0]) && close(settled[1], drawn[1]),
            "settled layout matches presented: {settled:?} vs {drawn:?}"
        );

        rt.update(|s: &mut Editor, _| s.pick(Tool::Pen));
        rt.frame(0.0);
        let from = presented_point(&rt, [150.0, 130.0]);

        let to = presented_point(&rt, [250.0, 230.0]);
        drag(&mut rt, from, to);
        let Some(Mark::Ink(pen)) = rt.state.marks.last() else {
            panic!("expected pen ink");
        };
        assert_eq!(pen.tool, Tool::Pen);
        let first = pen.points.first().copied().unwrap();

        let last = pen.points.last().copied().unwrap();
        assert!(
            close(first[0], 150.0) && close(first[1], 130.0),
            "{first:?}"
        );
        assert!(close(last[0], 250.0) && close(last[1], 230.0), "{last:?}");

        rt.settle_all();
        rt.frame(0.0);
        rt.update(|s: &mut Editor, _| s.pick(Tool::Select));
        rt.settle_all();
        rt.frame(0.0);
        let settled = shot_point(&rt, [150.0, 130.0]);

        let drawn = presented_point(&rt, [150.0, 130.0]);
        assert!(
            close(settled[0], drawn[0]) && close(settled[1], drawn[1]),
            "settled layout matches presented: {settled:?} vs {drawn:?}"
        );
        let from = shot_point(&rt, [150.0, 130.0]);

        let to = shot_point(&rt, [170.0, 150.0]);
        drag(&mut rt, from, to);
        let Some(Mark::Ink(pen)) = rt.state.marks.last() else {
            panic!("expected pen ink");
        };
        let first = pen.points.first().copied().unwrap();

        let last = pen.points.last().copied().unwrap();
        assert!(
            close(first[0], 170.0) && close(first[1], 150.0),
            "{first:?}"
        );
        assert!(close(last[0], 270.0) && close(last[1], 250.0), "{last:?}");
    }

    #[test]
    fn escape_cancels_crop_drag_without_losing_existing_crop() {
        let mut editor = editor();
        editor.pick(Tool::Crop);
        editor.draw(Phase::Down, [100.0, 80.0]);
        editor.draw(Phase::Move, [500.0, 380.0]);
        editor.draw(Phase::Up, [500.0, 380.0]);
        let applied = Some([100.0, 80.0, 400.0, 300.0]);
        assert_eq!(editor.crop, applied);
        let history = editor.undo_stack.len();

        editor.pick(Tool::Crop);
        editor.draw(Phase::Down, [200.0, 150.0]);
        editor.draw(Phase::Move, [300.0, 250.0]);
        assert!(editor.cropping.is_some());
        assert!(on_key(
            &mut editor,
            &key(Key::Escape, Mods::NONE),
            &mut Tx::default()
        ));
        assert!(editor.on);
        assert!(editor.cropping.is_none());
        assert!(editor.gesture.is_none());
        assert_eq!(editor.crop, applied);
        assert_eq!(editor.tool, Tool::Crop);
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);
        assert_eq!(editor.undo_stack.len(), history);

        editor.draw(Phase::Down, [200.0, 150.0]);
        editor.draw(Phase::Move, [600.0, 450.0]);
        editor.draw(Phase::Up, [600.0, 450.0]);
        assert_eq!(editor.crop, Some([200.0, 150.0, 400.0, 300.0]));
        assert_eq!(editor.tool, Tool::Select);
    }

    #[test]
    fn lab_off_keeps_the_legacy_tools_and_ignores_shift_selection_and_notes() {
        let mut editor = editor();
        editor.v11_override = Some(false);
        editor.pick(Tool::Pen);
        assert_eq!(editor.active_style().size, 0, "use the 4.5 pt pen");
        editor.draw(Phase::Down, [10.0, 10.0]);
        editor.draw(Phase::Move, [40.0, 30.0]);
        editor.draw(Phase::Up, [40.0, 30.0]);

        editor.pick(Tool::Arrow);
        editor.draw(Phase::Down, [100.0, 100.0]);
        editor.update_modifiers(Mods::SHIFT);
        editor.draw(Phase::Move, [140.0, 120.0]);
        let Some(Mark::Ink(draft)) = &editor.draft else {
            panic!("expected arrow draft");
        };
        assert_eq!(draft.points[1], [140.0, 120.0], "Shift does not snap");
        editor.draw(Phase::Up, [140.0, 120.0]);
        assert!(!editor.note_open(), "no arrow comments");
        assert_eq!(editor.selected_index(), None);

        editor.pick(Tool::Box);
        editor.draw(Phase::Down, [40.0, 50.0]);
        editor.draw(Phase::Move, [180.0, 140.0]);
        editor.draw(Phase::Up, [180.0, 140.0]);
        editor.pick(Tool::Redact);
        editor.draw(Phase::Down, [60.0, 70.0]);
        editor.draw(Phase::Move, [160.0, 130.0]);
        editor.draw(Phase::Up, [160.0, 130.0]);
        assert_eq!(editor.marks.len(), 4);
        assert_eq!(
            editor
                .marks
                .iter()
                .map(|mark| match mark {
                    Mark::Ink(ink) => ink.tool,
                    _ => panic!("expected ink"),
                })
                .collect::<Vec<_>>(),
            [Tool::Pen, Tool::Arrow, Tool::Box, Tool::Redact]
        );

        editor.pick(Tool::Text);
        editor.draw(Phase::Down, [24.0, 36.0]);
        assert!(editor.typing.is_some());
        assert_eq!(editor.writing.style.size, 22);
        assert!((editor.typing.as_ref().unwrap().0[1] - 9.6).abs() < 0.001);
        editor.cancel_typing();
        editor.pick(Tool::Crop);
        editor.draw(Phase::Down, [20.0, 20.0]);
        editor.draw(Phase::Move, [200.0, 160.0]);
        editor.draw(Phase::Up, [200.0, 160.0]);
        assert_eq!(editor.crop, Some([20.0, 20.0, 180.0, 140.0]));
        assert_eq!(editor.tool, Tool::Crop, "lab-off keeps Crop active");
        assert_eq!(editor.viewport(), [0.0, 0.0, 800.0, 600.0]);

        editor.tool = Tool::Select;
        editor.draw(Phase::Down, [90.0, 50.0]);
        editor.draw(Phase::Up, [90.0, 50.0]);
        assert_eq!(editor.marks.len(), 4, "selection stays off with the lab");

        editor.v11_override = Some(true);
        editor.select_mark(Some(0));
        assert_eq!(editor.active_style().size, 4, "nearest pen width preset");
        assert_eq!(ink(&editor, 0).style.size, 0, "selection preserves the ink");
    }
}
