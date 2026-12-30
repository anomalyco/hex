//! Editable annotation selection, per-tool defaults and live style state.
//!
//! The marks themselves stay in the editor's existing `marks` vector so other
//! modules can keep using stable z-order indexes. Selection is an index for
//! ink marks and the image layer's stable id for `Mark::Image`, with both
//! exposed through [`Editor::selected_index`].

use super::Editor;
use super::image_layer::Snapshot;
use super::marks::{Mark, Tool};
use super::style::{Redaction, Style};

/// The default dimming around spotlight openings, in percent.
const DEFAULT_DIM: u8 = 40;
/// Keep dimming inside an opaque range even if a caller bypasses the slider.
const MAX_DIM: u8 = 100;
/// Maximum number of undo snapshots retained per open editor session.
const HISTORY_LIMIT: usize = 100;

#[derive(Clone, Debug)]
pub(crate) struct Model {
    /// Selected annotation index, mirrored for image layers in
    /// `Editor::selected_image` while one is selected.
    pub(crate) selected: Option<usize>,
    /// How much the area outside Spotlight openings is dimmed.
    pub(crate) dim: u8,
    /// The number the first step marker gets.
    pub(super) first_step: u16,
    /// The last history step is a first-number change more can join.
    pub(super) first_step_changing: bool,
    /// Remembered drawing options for each tool during this editor session.
    styles: [Style; Tool::WITH_STEPS.len()],
    /// Whether drawing an arrow opens its comment field automatically.
    arrow_comment: bool,
    /// Slider adjustments coalesce into one history step from press to release.
    adjusting: bool,
    adjust_before: Option<Snapshot>,
    /// The redaction style and strength saved for the next screenshot, while
    /// Labs › Remember redaction style is on.
    saved_redaction: Option<(Redaction, u8)>,
}

impl Default for Model {
    fn default() -> Self {
        let mut styles = [Style::default(); Tool::WITH_STEPS.len()];
        for (slot, tool) in styles.iter_mut().zip(Tool::WITH_STEPS) {
            *slot = default_style(tool);
        }
        Self {
            selected: None,
            dim: DEFAULT_DIM,
            first_step: 1,
            first_step_changing: false,
            styles,
            arrow_comment: false,
            adjusting: false,
            adjust_before: None,
            saved_redaction: None,
        }
    }
}

fn default_style(tool: Tool) -> Style {
    match tool {
        Tool::Highlight => Style::highlight(),
        Tool::Text | Tool::Step => Style::text(),
        _ => Style::default(),
    }
}

fn slot(tool: Tool) -> usize {
    Tool::WITH_STEPS
        .iter()
        .position(|&candidate| candidate == tool)
        .unwrap_or(0)
}

impl Model {
    fn style(&self, tool: Tool) -> Style {
        self.styles[slot(tool)]
    }

    fn set_default(&mut self, tool: Tool, style: Style) {
        self.styles[slot(tool)] = style;
    }

    /// Start Redact with the style and strength saved from an earlier
    /// screenshot, and watch for a new choice.
    pub(super) fn restore_redaction(&mut self, redaction: Redaction, strength: u8) {
        let strength = strength.clamp(1, 100);
        let style = &mut self.styles[slot(Tool::Redact)];
        style.redaction = redaction;
        style.strength = strength;
        self.saved_redaction = Some((redaction, strength));
    }

    /// The Redact tool's style and strength when they changed since they were
    /// last saved. A slider drag counts once, when it ends.
    fn take_redaction_choice(&mut self) -> Option<(Redaction, u8)> {
        let saved = self.saved_redaction?;
        let style = self.style(Tool::Redact);
        let chosen = (style.redaction, style.strength);
        if self.adjusting || chosen == saved {
            return None;
        }
        self.saved_redaction = Some(chosen);
        Some(chosen)
    }

    pub(super) fn cancel_adjust(&mut self) {
        self.first_step_changing = false;
        self.adjusting = false;
        self.adjust_before = None;
    }
}

impl Editor {
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            marks: self.marks.clone(),
            crop: self.crop,
            dim: self.model.dim,
            first_step: self.model.first_step,
            selected_image: self.selected_image,
        }
    }

    pub(super) fn push_undo(&mut self, before: Snapshot) {
        self.model.cancel_adjust();
        self.undo_stack.push(before);
        if self.undo_stack.len() > HISTORY_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn sync_selected_image(&mut self) {
        if let Some(id) = self.selected_image
            && !self
                .marks
                .iter()
                .any(|mark| matches!(mark, Mark::Image(image) if image.id == id))
        {
            self.selected_image = None;
        }
    }

    pub(super) fn restore_snapshot(&mut self, snap: Snapshot) {
        self.marks = snap.marks;
        self.crop = snap.crop;
        self.model.dim = snap.dim;
        self.model.first_step = snap.first_step;
        // Index selection cannot survive restoring or reordering marks; the
        // image layer keeps its stable selection id as before.
        self.model.selected = None;
        self.selected_image = snap.selected_image;
        self.sync_selected_image();
        self.gesture = None;
        self.image_drag = None;
        self.pending_image_click = None;
        self.draft = None;
        self.cropping = None;
    }

    pub(super) fn undo(&mut self) {
        self.model.cancel_adjust();
        self.gesture = None;
        self.image_drag = None;
        self.pending_image_click = None;
        self.cropping = None;
        if self.typing.is_some() {
            self.cancel_typing();
            return;
        }
        if let Some(prev) = self.undo_stack.pop() {
            let current = self.snapshot();
            self.redo_stack.push(current);
            self.restore_snapshot(prev);
            return;
        }
        // Backwards compatibility if marks/crop were set directly in tests.
        let current = self.snapshot();
        if self.marks.pop().is_some() {
            self.redo_stack.push(current);
            self.model.selected = None;
            self.sync_selected_image();
        } else if self.crop.take().is_some() {
            self.redo_stack.push(current);
        }
    }

    pub(super) fn redo(&mut self) {
        self.model.cancel_adjust();
        self.gesture = None;
        self.image_drag = None;
        self.pending_image_click = None;
        self.cropping = None;
        if self.typing.is_some() {
            return;
        }
        if let Some(next) = self.redo_stack.pop() {
            let current = self.snapshot();
            self.undo_stack.push(current);
            self.restore_snapshot(next);
        }
    }

    /// The selected mark, including an image layer selected by its stable id.
    pub(super) fn selected_index(&self) -> Option<usize> {
        if let Some(id) = self.selected_image {
            return self
                .marks
                .iter()
                .position(|mark| matches!(mark, Mark::Image(image) if image.id == id));
        }
        let index = self
            .model
            .selected
            .filter(|&index| index < self.marks.len())?;
        // Image layers are selected by their stable id in `selected_image`;
        // an index left behind after clearing that field is stale.
        matches!(self.marks.get(index), Some(Mark::Ink(_))).then_some(index)
    }

    /// Select mark `index`, or clear every selection. Image layers also set
    /// `selected_image`; selecting ink or clearing clears it again.
    pub(super) fn select_mark(&mut self, index: Option<usize>) {
        let index = index.filter(|&index| index < self.marks.len());
        self.model.selected = index;
        self.selected_image = match index.and_then(|index| self.marks.get(index)) {
            Some(Mark::Image(image)) => Some(image.id),
            _ => None,
        };
    }

    /// The drawing kind driving contextual options. While editing text or
    /// when an ink mark is selected, its own kind wins over the active tool so
    /// selecting an arrow or a redaction shows that mark's controls.
    pub(super) fn active_tool(&self) -> Tool {
        if self.typing.is_some() {
            return Tool::Text;
        }
        if let Some(Mark::Ink(ink)) = self
            .selected_index()
            .and_then(|index| self.marks.get(index))
        {
            return ink.tool;
        }
        self.tool
    }

    /// Style for the active context: draft text while typing, the selected
    /// ink mark when one is selected, or the active tool's remembered default.
    pub(super) fn active_style(&self) -> Style {
        if !self.v11() {
            return Style::legacy(self.tool);
        }
        if self.typing.is_some() {
            return self.writing.style;
        }
        if let Some(Mark::Ink(ink)) = self
            .selected_index()
            .and_then(|index| self.marks.get(index))
        {
            let mut style = ink.style;
            if style.size == 0 {
                // Show the nearest preset without changing legacy ink on selection.
                style.size = Style::default().size;
            }
            return style;
        }
        self.model.style(self.tool)
    }

    /// Apply a style change to what the options currently describe: the draft
    /// text's style, the selected ink mark, or the active tool's default.
    /// Restyling a selected mark is one undoable edit, coalesced during slider
    /// adjustments. The tool default follows only when restyling a mark of the
    /// active drawing tool, matching the reference editor.
    pub(super) fn set_style(&mut self, style: Style) {
        self.apply_style(style);
        self.save_redaction_choice();
    }

    fn apply_style(&mut self, style: Style) {
        if self.typing.is_some() {
            let reflow =
                self.writing.style.size != style.size || self.writing.style.text != style.text;
            self.writing.style = style;
            if reflow {
                self.clamp_typing();
            }
            return;
        }
        if let Some(index) = self.selected_index() {
            let Some(Mark::Ink(ink)) = self.marks.get(index) else {
                self.model.set_default(self.tool, style);
                return;
            };
            if ink.style == style {
                return;
            }
            let ink_tool = ink.tool;
            let reflow = ink_tool == Tool::Text
                && (ink.style.size != style.size || ink.style.text != style.text);
            let before = self.snapshot();
            if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
                ink.style = style;
            }
            if reflow {
                self.clamp_text_mark(index);
            }
            if ink_tool == self.tool {
                self.model.set_default(ink_tool, style);
            }
            self.record_change(before);
            return;
        }
        self.model.set_default(self.tool, style);
    }

    /// Save a newly chosen redaction style and strength as
    /// `screenshots.redaction_style` and `screenshots.redaction_strength`.
    fn save_redaction_choice(&mut self) {
        let Some((redaction, strength)) = self.model.take_redaction_choice() else {
            return;
        };
        #[cfg(target_os = "macos")]
        if crate::labs::remember_redaction() {
            crate::rune_ui::capture_capsule::toolbar::remember("redaction", move |settings| {
                settings.redaction_style = redaction;
                settings.redaction_strength = strength;
            });
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (redaction, strength);
    }

    /// Whether drawing an arrow opens its comment field automatically.
    pub(super) fn arrow_comment(&self) -> bool {
        self.model.arrow_comment
    }

    /// Flip the Arrow tool's comment preference without touching history.
    pub(super) fn toggle_arrow_comment(&mut self) {
        self.model.arrow_comment = !self.model.arrow_comment;
    }

    /// Set the Arrow tool's comment preference without touching history.
    #[cfg(test)]
    pub(super) fn set_arrow_comment(&mut self, on: bool) {
        self.model.arrow_comment = on;
    }

    /// Set background dimming for spotlight openings. Dimming joins history
    /// only while a Spotlight mark exists; changing it before one is drawn only
    /// updates the live value (the new mark's own snapshot captures it).
    pub(super) fn set_dim(&mut self, dim: u8) {
        let dim = dim.min(MAX_DIM);
        if self.model.dim == dim {
            return;
        }
        let undoable = self
            .marks
            .iter()
            .any(|mark| matches!(mark, Mark::Ink(ink) if ink.tool == Tool::Spotlight));
        if undoable {
            let before = self.snapshot();
            self.model.dim = dim;
            self.record_change(before);
        } else {
            self.model.dim = dim;
        }
    }

    /// Start a slider interaction. Changes made until [`Editor::end_adjust`]
    /// are recorded as one snapshot, and only if something actually changed.
    pub(super) fn begin_adjust(&mut self) {
        if !self.model.adjusting {
            self.model.adjusting = true;
            self.model.adjust_before = None;
        }
    }

    /// Finish a slider interaction, committing its coalesced history step.
    pub(super) fn end_adjust(&mut self) {
        if !self.model.adjusting {
            return;
        }
        self.model.adjusting = false;
        self.save_redaction_choice();
        if let Some(before) = self.model.adjust_before.take()
            && before != self.snapshot()
        {
            self.push_undo(before);
        }
    }

    fn record_change(&mut self, before: Snapshot) {
        if self.model.adjusting {
            if self.model.adjust_before.is_none() {
                self.model.adjust_before = Some(before);
            }
        } else {
            self.push_undo(before);
        }
    }

    /// Remove mark `index` as one history step. Index-based selection and any
    /// image selection clear because z-order indexes after it shift.
    pub(super) fn remove_mark(&mut self, index: usize) {
        if index >= self.marks.len() {
            return;
        }
        let before = self.snapshot();
        self.marks.remove(index);
        self.renumber_steps();
        self.select_mark(None);
        self.image_drag = None;
        self.pending_image_click = None;
        self.push_undo(before);
    }

    /// Remove every mark as one history step, leaving crop and tool choices
    /// alone. Clearing an already-empty canvas records nothing.
    pub(super) fn clear_marks(&mut self) {
        if self.marks.is_empty() {
            self.select_mark(None);
            return;
        }
        let before = self.snapshot();
        self.marks.clear();
        self.select_mark(None);
        self.image_drag = None;
        self.pending_image_click = None;
        self.push_undo(before);
    }

    /// Append a newly finished mark, record one history step and select it.
    pub(super) fn commit_mark(&mut self, mark: Mark) {
        let before = self.snapshot();
        self.marks.push(mark);
        self.push_undo(before);
        let last = self.marks.len() - 1;
        self.select_mark(Some(last));
    }
}

#[cfg(test)]
mod tests {
    use super::super::marks::Ink;
    use super::super::tests::shot;
    use super::*;

    fn editor() -> Editor {
        Editor::still(shot([200, 100], 2.0), [900.0, 600.0])
    }

    fn ink(tool: Tool, style: Style) -> Mark {
        let mut ink = Ink::new(tool, [20.0, 30.0], style);
        ink.points = vec![[20.0, 30.0], [140.0, 70.0]];
        Mark::Ink(ink)
    }

    #[test]
    fn each_tool_remembers_its_own_style_and_defaults_to_arrow() {
        let mut s = editor();
        assert_eq!(s.active_tool(), Tool::Arrow);
        assert_eq!(s.active_style(), Style::default());

        s.pick(Tool::Pen);
        let pen = Style {
            size: 16,
            color: [0, 120, 255],
            ..Style::default()
        };
        s.set_style(pen);
        assert_eq!(s.active_style(), pen);

        s.pick(Tool::Text);
        assert_eq!(s.active_style(), Style::text());
        s.pick(Tool::Highlight);
        assert_eq!(s.active_style(), Style::highlight());
        s.pick(Tool::Arrow);
        assert_eq!(s.active_style(), Style::default());
        s.pick(Tool::Pen);
        assert_eq!(s.active_style(), pen);
    }

    #[test]
    fn a_remembered_redaction_starts_redact_and_only_new_choices_are_saved() {
        let mut s = editor();
        s.pick(Tool::Redact);
        assert_eq!(s.active_style(), Style::default(), "the lab off: black");
        s.set_style(Style {
            redaction: Redaction::Pixelate,
            ..Style::default()
        });
        assert_eq!(s.model.saved_redaction, None, "the lab off saves nothing");

        let mut s = editor();
        s.model.restore_redaction(Redaction::Pixelate, 70);
        s.pick(Tool::Redact);
        let pixelate = Style {
            redaction: Redaction::Pixelate,
            strength: 70,
            ..Style::default()
        };
        assert_eq!(s.active_style(), pixelate);
        s.pick(Tool::Arrow);
        assert_eq!(s.active_style(), Style::default(), "other tools stay put");

        s.pick(Tool::Redact);
        s.set_style(Style {
            redaction: Redaction::Smooth,
            ..pixelate
        });
        assert_eq!(s.model.saved_redaction, Some((Redaction::Smooth, 70)));

        // A strength drag is saved once, at the value it ends on.
        s.begin_adjust();
        for strength in [60, 25] {
            s.set_style(Style {
                strength,
                ..s.active_style()
            });
            assert_eq!(s.model.saved_redaction, Some((Redaction::Smooth, 70)));
        }
        s.end_adjust();
        assert_eq!(s.model.saved_redaction, Some((Redaction::Smooth, 25)));
    }

    #[test]
    fn selecting_an_ink_mark_uses_its_kind_and_style_for_options() {
        let mut s = editor();
        let red = Style::default();
        s.commit_mark(ink(Tool::Arrow, red));
        assert_eq!(s.selected_index(), Some(0));
        assert_eq!(s.active_tool(), Tool::Arrow);

        s.pick(Tool::Select);
        assert_eq!(s.selected_index(), None);
        s.select_mark(Some(0));
        assert_eq!(s.active_tool(), Tool::Arrow);
        assert_eq!(s.active_style(), red);

        let blue = Style {
            color: [0, 80, 255],
            ..red
        };
        s.set_style(blue);
        assert_eq!(s.active_style(), blue);
        let [Mark::Ink(mark)] = s.marks.as_slice() else {
            panic!("expected one ink mark");
        };
        assert_eq!(mark.style, blue);
        assert_eq!(s.undo_stack.len(), 2, "commit + restyle");

        // Restyling with Select does not overwrite the Arrow tool's default.
        s.pick(Tool::Arrow);
        assert_eq!(s.active_style(), red);
        assert_eq!(s.selected_index(), None);
    }

    #[test]
    fn restyling_with_the_same_active_tool_updates_its_default() {
        let mut s = editor();
        s.pick(Tool::Arrow);
        s.commit_mark(ink(Tool::Arrow, s.active_style()));
        assert_eq!(s.selected_index(), Some(0));
        let green = Style {
            color: [20, 180, 60],
            ..s.active_style()
        };
        s.set_style(green);
        s.select_mark(None);
        assert_eq!(s.active_tool(), Tool::Arrow);
        assert_eq!(s.active_style(), green);
    }

    #[test]
    fn typing_uses_writing_style_without_rewriting_defaults_or_marks() {
        let mut s = editor();
        s.pick(Tool::Text);
        s.start_text([30.0, 40.0], None);
        assert_eq!(s.active_tool(), Tool::Text);
        let changed = Style {
            color: [0, 160, 90],
            ..s.active_style()
        };
        s.set_style(changed);
        assert_eq!(s.writing.style, changed);
        assert_eq!(s.active_style(), changed);
        assert!(s.marks.is_empty());
        s.cancel_typing();
        assert_eq!(s.active_style(), Style::text());
        assert!(s.marks.is_empty());
    }

    #[test]
    fn remove_and_clear_clear_selection_and_round_trip_through_history() {
        let mut s = editor();
        s.commit_mark(ink(Tool::Arrow, Style::default()));
        s.commit_mark(ink(Tool::Pen, Style::default()));
        assert_eq!(s.selected_index(), Some(1));

        s.remove_mark(0);
        assert_eq!(s.marks.len(), 1);
        assert_eq!(s.selected_index(), None);
        s.undo();
        assert_eq!(s.marks.len(), 2);
        assert_eq!(s.selected_index(), None);
        s.redo();
        assert_eq!(s.marks.len(), 1);

        s.clear_marks();
        assert!(s.marks.is_empty());
        assert_eq!(s.selected_index(), None);
        s.undo();
        assert_eq!(s.marks.len(), 1);
        assert_eq!(s.selected_index(), None);

        s.clear_marks();
        let history = s.undo_stack.len();
        s.clear_marks();
        assert_eq!(s.undo_stack.len(), history, "empty clear records nothing");
    }

    #[test]
    fn arrow_comment_is_a_session_preference_outside_history() {
        let mut s = editor();
        assert!(!s.arrow_comment(), "defaults off");
        assert!(s.undo_stack.is_empty());

        s.toggle_arrow_comment();
        assert!(s.arrow_comment());
        assert!(s.undo_stack.is_empty(), "toggling records no history");
        assert!(s.redo_stack.is_empty());

        s.set_arrow_comment(false);
        assert!(!s.arrow_comment());
        s.set_arrow_comment(true);
        s.toggle_arrow_comment();
        assert!(!s.arrow_comment());

        s.commit_mark(ink(Tool::Arrow, Style::default()));
        let history = s.undo_stack.len();
        s.toggle_arrow_comment();
        assert!(s.arrow_comment());
        assert_eq!(s.undo_stack.len(), history, "toggle adds no undo step");
        s.undo();
        assert!(s.marks.is_empty());
        assert!(s.arrow_comment(), "undo leaves the preference alone");
        s.redo();
        assert_eq!(s.marks.len(), 1);
        assert!(s.arrow_comment(), "redo leaves the preference alone");
    }

    #[test]
    fn spotlight_dim_is_one_undo_step_and_slider_adjustments_coalesce() {
        let mut s = editor();
        s.set_dim(70);
        assert_eq!(s.model.dim, 70);
        assert!(s.undo_stack.is_empty(), "dim precedes any spotlight");

        s.commit_mark(ink(Tool::Spotlight, Style::default()));
        let history = s.undo_stack.len();
        s.begin_adjust();
        s.set_dim(60);
        s.set_dim(50);
        s.end_adjust();
        assert_eq!(s.model.dim, 50);
        assert_eq!(s.undo_stack.len(), history + 1);
        s.undo();
        assert_eq!(s.model.dim, 70);
        assert_eq!(s.marks.len(), 1);
        s.redo();
        assert_eq!(s.model.dim, 50);
        assert_eq!(s.selected_index(), None, "redo clears index selection");

        let after_redo = s.undo_stack.len();
        s.set_style(Style {
            color: [10, 20, 30],
            ..s.active_style()
        });
        assert_eq!(
            s.undo_stack.len(),
            after_redo,
            "default style is per-session"
        );
    }

    #[test]
    fn selected_mark_slider_adjustment_coalesces_and_noop_records_nothing() {
        let mut s = editor();
        s.pick(Tool::Redact);
        let mut mark = ink(Tool::Redact, s.active_style());
        if let Mark::Ink(ink) = &mut mark {
            ink.style.strength = 40;
        }
        s.commit_mark(mark);
        assert_eq!(s.selected_index(), Some(0));
        let history = s.undo_stack.len();

        s.begin_adjust();
        s.end_adjust();
        assert_eq!(s.undo_stack.len(), history, "no movement, no step");

        s.begin_adjust();
        let a = Style {
            strength: 55,
            ..s.active_style()
        };
        s.set_style(a);
        let b = Style {
            strength: 75,
            ..s.active_style()
        };
        s.set_style(b);
        s.end_adjust();
        assert_eq!(s.undo_stack.len(), history + 1);
        assert_eq!(s.active_style().strength, 75);
        s.undo();
        assert_eq!(s.marks.len(), 1);
        let [Mark::Ink(mark)] = s.marks.as_slice() else {
            panic!("expected redaction mark");
        };
        assert_eq!(mark.style.strength, 40);
        assert_eq!(s.selected_index(), None, "undo clears index selection");
        s.redo();
        let [Mark::Ink(mark)] = s.marks.as_slice() else {
            panic!("expected redaction mark");
        };
        assert_eq!(mark.style.strength, 75);
    }
}
