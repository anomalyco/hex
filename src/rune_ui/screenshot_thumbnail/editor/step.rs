//! Labs › Numbered step markers: a click places the next number in a filled
//! circle. A marker's number is its place among the markers plus the first
//! number, so deleting one or changing where they start renumbers the rest.

use rune::{Color, El, el, text};

use super::Editor;
use super::marks::{Ink, Mark, Tool};
use super::style::Style;
use super::text::{font, lettering};

/// The highest number the first marker can have.
pub(super) const MAX_FIRST: u16 = 999;
/// A marker's radius as a share of its number's font size.
const RADIUS: f32 = 0.8;
/// The widest a number gets, as a share of its circle, before it shrinks.
const NUMBER_WIDTH: f32 = 0.74;

/// A marker's radius in shot pixels, at `scale` pixels per point.
pub(super) fn radius(style: Style, scale: f32) -> f32 {
    f32::from(style.size) * RADIUS * scale
}

/// A marker's circle `[left, top, right, bottom]`, centered on its point.
pub(super) fn bounds([x, y]: [f32; 2], style: Style, scale: f32) -> [f32; 4] {
    let r = radius(style, scale);
    [x - r, y - r, x + r, y + r]
}

/// One marker in view points: the circle, then its number centered by the
/// glyphs' ink and shrunk to fit when it has several digits.
pub(super) fn marker(ink: &Ink, fit: f32, scale: f32) -> El {
    let Some(&at) = ink.points.first() else {
        return el();
    };
    let [left, top, right, _] = bounds(at, ink.style, scale).map(|v| v * fit);
    let side = right - left;
    let [r, g, b] = ink.style.color;
    let circle = el()
        .absolute(left, top)
        .size(side, side)
        .radius(side * 0.5)
        .fill(Color::srgb_u8(r, g, b));
    if ink.text.is_empty() {
        return circle;
    }
    let factor = scale * fit;
    let full = rune::text::measure(&ink.text, &[], font(ink.style, factor), None).0;
    let factor = factor * (side * NUMBER_WIDTH / full.max(f32::EPSILON)).min(1.0);
    let face = font(ink.style, factor);
    // Bound the mask cost of measuring a large number, as text labels do.
    let k = (face.size / 48.0).max(1.0);
    let [cx, cy] = rune::text::ink(&ink.text, font(ink.style, factor / k)).map_or_else(
        || {
            let width = rune::text::measure(&ink.text, &[], face, None).0;
            [width * 0.5, face.line_height * 0.5]
        },
        |glyphs| glyphs.centre().map(|v| v * k),
    );
    circle.child(
        text(ink.text.clone())
            .font(face)
            .single_line()
            .color(lettering(ink.style.color))
            .absolute(side * 0.5 - cx, side * 0.5 - cy),
    )
}

fn is_step(mark: &Mark) -> bool {
    matches!(mark, Mark::Ink(ink) if ink.tool == Tool::Step)
}

impl Editor {
    /// Whether the editor offers the Step marker tool. Markers already on a
    /// shot stay drawn and editable when it doesn't.
    pub(super) fn steps(&self) -> bool {
        if !self.v11() {
            return false;
        }
        #[cfg(test)]
        {
            self.steps_override
        }
        #[cfg(not(test))]
        crate::labs::step_markers()
    }

    /// The tools the still editor offers, in toolbar order.
    pub(super) fn tools(&self) -> &'static [Tool] {
        if self.steps() {
            &Tool::WITH_STEPS
        } else {
            &Tool::ALL
        }
    }

    pub(super) fn is_step_mark(&self, index: usize) -> bool {
        self.marks.get(index).is_some_and(is_step)
    }

    /// The marker a click at `at` places.
    pub(super) fn next_step(&self, at: [f32; 2]) -> Mark {
        let placed = self.marks.iter().filter(|mark| is_step(mark)).count();
        let mut ink = Ink::new(Tool::Step, at, self.active_style());
        ink.text = (usize::from(self.model.first_step) + placed).to_string();
        Mark::Ink(ink)
    }

    /// Numbers the markers in the order they were placed.
    pub(super) fn renumber_steps(&mut self) {
        let mut next = u32::from(self.model.first_step);
        for mark in &mut self.marks {
            if let Mark::Ink(ink) = mark
                && ink.tool == Tool::Step
            {
                ink.text = next.to_string();
                next += 1;
            }
        }
    }

    /// Sets the first marker's number and renumbers the rest. Changes in a
    /// row are one undo step, so holding an arrow key can't push earlier
    /// edits out of history; with no marker placed there is nothing to undo.
    pub(super) fn set_first_step(&mut self, first: u16) {
        let first = first.min(MAX_FIRST);
        if self.model.first_step == first {
            return;
        }
        if self.marks.iter().any(is_step) && !self.model.first_step_changing {
            let before = self.snapshot();
            self.push_undo(before);
            self.model.first_step_changing = true;
        }
        self.model.first_step = first;
        self.renumber_steps();
    }
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods, Phase, Tx};

    use super::super::tests::shot;
    use super::super::{on_key, poll};
    use super::*;

    fn editor() -> Editor {
        let mut editor = Editor::still(shot([400, 300], 1.0), [1440.0, 900.0]);
        editor.steps_override = true;
        editor.pick(Tool::Step);
        editor
    }

    fn click(editor: &mut Editor, at: [f32; 2]) {
        editor.draw(Phase::Down, at);
        editor.draw(Phase::Up, at);
    }

    fn numbers(editor: &Editor) -> Vec<&str> {
        editor
            .marks
            .iter()
            .filter_map(|mark| match mark {
                Mark::Ink(ink) if ink.tool == Tool::Step => Some(ink.text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn placed() -> Editor {
        let mut editor = editor();
        for x in [50.0, 150.0, 250.0] {
            click(&mut editor, [x, 60.0]);
        }
        editor
    }

    #[test]
    fn each_click_places_the_next_number_and_deleting_renumbers() {
        let mut editor = placed();
        assert_eq!(numbers(&editor), ["1", "2", "3"]);
        editor.remove_mark(1);
        assert_eq!(numbers(&editor), ["1", "2"]);
        click(&mut editor, [150.0, 160.0]);
        assert_eq!(numbers(&editor), ["1", "2", "3"]);
        editor.undo();
        editor.undo();
        assert_eq!(numbers(&editor), ["1", "2", "3"]);
        editor.redo();
        assert_eq!(numbers(&editor), ["1", "2"]);
    }

    #[test]
    fn the_first_number_renumbers_as_one_undo_step() {
        let mut editor = editor();
        editor.set_first_step(4);
        assert!(editor.undo_stack.is_empty(), "nothing placed to undo");
        click(&mut editor, [50.0, 60.0]);
        click(&mut editor, [150.0, 60.0]);
        assert_eq!(numbers(&editor), ["4", "5"]);

        let history = editor.undo_stack.len();
        for first in 5..=9 {
            editor.set_first_step(first);
        }
        assert_eq!(numbers(&editor), ["9", "10"]);
        assert_eq!(editor.undo_stack.len(), history + 1);
        editor.undo();
        assert_eq!(numbers(&editor), ["4", "5"]);
        assert_eq!(editor.model.first_step, 4);

        editor.set_first_step(u16::MAX);
        assert_eq!(numbers(&editor), ["999", "1000"]);
    }

    #[test]
    fn dragging_a_marker_moves_it_with_either_tool() {
        for tool in [Tool::Step, Tool::Select] {
            let mut editor = placed();
            editor.pick(tool);
            editor.draw(Phase::Down, [152.0, 60.0]);
            editor.draw(Phase::Move, [172.0, 100.0]);
            editor.draw(Phase::Up, [172.0, 100.0]);
            assert_eq!(numbers(&editor), ["1", "2", "3"], "{tool:?}");
            let Mark::Ink(ink) = &editor.marks[1] else {
                panic!("expected a marker");
            };
            assert_eq!(ink.points, [[170.0, 100.0]], "{tool:?}");
        }
    }

    #[test]
    fn color_and_size_apply_to_the_selected_marker_and_the_next() {
        let mut editor = editor();
        click(&mut editor, [50.0, 60.0]);
        let style = Style {
            color: [36, 119, 237],
            size: 48,
            ..editor.active_style()
        };
        editor.set_style(style);
        click(&mut editor, [250.0, 60.0]);
        for mark in &editor.marks {
            assert!(matches!(mark, Mark::Ink(ink) if ink.style == style));
        }
        let Mark::Ink(ink) = &editor.marks[0] else {
            panic!("expected a marker");
        };
        let r = radius(style, 1.0);
        assert_eq!(ink.bounds(1.0), [50.0 - r, 60.0 - r, 50.0 + r, 60.0 + r]);
        assert!(ink.hit([50.0 + r - 1.0, 60.0], 1.0));
        assert!(!ink.hit([50.0 + r - 1.0, 60.0 + r - 1.0], 1.0), "a circle");
    }

    #[test]
    fn off_the_editor_offers_no_marker_tool_but_keeps_placed_markers() {
        let n = KeyEvent {
            key: Key::Text("n".into()),
            mods: Mods::NONE,
        };
        let mut editor = Editor::still(shot([400, 300], 1.0), [1440.0, 900.0]);
        assert_eq!(editor.tools(), Tool::ALL);
        assert!(!on_key(&mut editor, &n, &mut Tx::default()));
        editor.pick(Tool::Step);
        assert_eq!(editor.tool, Tool::Arrow);

        editor.steps_override = true;
        assert!(on_key(&mut editor, &n, &mut Tx::default()));
        assert_eq!(editor.tool, Tool::Step);
        click(&mut editor, [50.0, 60.0]);
        editor.steps_override = false;
        poll(&mut editor, 0.0, &mut Tx::default());
        assert_eq!(editor.tool, Tool::Arrow);
        assert_eq!(numbers(&editor), ["1"]);
    }
}
