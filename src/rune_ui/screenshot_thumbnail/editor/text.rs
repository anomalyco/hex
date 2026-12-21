//! One single-line Rune field over the image. Keep the original mark in
//! history until submission; the renderer substitutes the draft at its index.

use rune::edit::InputBudget;
use rune::tok::Family;
use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, el, text, text_input};

use super::Editor;
use super::marks::{Ink, Mark, Tool};
use super::style::{PALETTE, Style, TextStyle};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::medium;
use crate::rune_ui::controls::Paint;

const FIELD: &str = "screenshot-annotation-text";
const LIMIT: InputBudget = InputBudget::utf16_user(90);

pub(crate) struct Writing {
    pub(crate) style: Style,
    pub(crate) index: Option<usize>,
    edit: TextEdit,
}

impl Default for Writing {
    fn default() -> Self {
        Self {
            style: Style::text(),
            index: None,
            edit: TextEdit::default(),
        }
    }
}

impl Writing {
    pub(super) fn editing_index(&self) -> Option<usize> {
        self.index
    }
}

impl Editor {
    pub(super) fn start_text(&mut self, at: [f32; 2], index: Option<usize>) {
        self.finish_typing();
        let (at, value) = match index {
            Some(i) => match self.marks.get(i) {
                Some(Mark::Ink(ink)) if ink.tool == Tool::Text => (ink.points[0], ink.text.clone()),
                _ => return,
            },
            None => (at, String::new()),
        };
        self.select_mark(index);
        let style = self.active_style();
        if !self.v11() {
            // The legacy overlay owns every keystroke, including undo.
            self.writing = Writing {
                style,
                ..Writing::default()
            };
            self.typing = Some((at, value));
            return;
        }
        let mut edit = TextEdit::new(value.clone()).with_input_budget(LIMIT);
        edit.set_single_line(true);
        edit.set_selection(0, value.len());
        edit.focused = true;
        self.writing = Writing { style, index, edit };
        self.typing = Some((at, value));
    }

    fn sync_typing(&mut self) {
        if let Some((_, value)) = &mut self.typing {
            value.clone_from(&self.writing.edit.text);
        }
    }

    pub(super) fn cancel_typing(&mut self) {
        self.typing = None;
        self.writing = Writing::default();
    }

    pub(super) fn finish_typing(&mut self) {
        let Some((at, mut value)) = self.typing.take() else {
            return;
        };
        let Writing {
            style,
            index,
            mut edit,
        } = std::mem::take(&mut self.writing);
        let markup = self.v11();
        if markup && edit.finish_composition() {
            value.clone_from(&edit.text);
        }
        // Update the Text tool's defaults without restyling a selected mark.
        if self.tool == Tool::Text {
            self.select_mark(None);
            self.set_style(style);
            self.select_mark(index);
        }
        if value.trim().is_empty() {
            return;
        }
        let value = if markup { value.trim() } else { value.as_str() };
        if let Some(i) = index {
            let Some(Mark::Ink(original)) = self.marks.get(i) else {
                return;
            };
            if original.tool != Tool::Text || (original.style == style && original.text == value) {
                return;
            }
            let before = self.snapshot();
            if let Mark::Ink(ink) = &mut self.marks[i] {
                ink.text = value.to_owned();
                ink.style = style;
            }
            self.push_undo(before);
        } else {
            let mut ink = Ink::new(Tool::Text, at, style);
            ink.text = value.to_owned();
            self.commit_mark(Mark::Ink(ink));
        }
    }

    fn typing_control(&mut self, key: &KeyEvent) -> bool {
        if self.writing.edit.is_composing() {
            return false;
        }
        match key.key {
            Key::Escape => self.cancel_typing(),
            Key::Enter => self.finish_typing(),
            _ => return false,
        }
        true
    }

    /// The focused input handles editing natively. Keys can also arrive at
    /// the overlay before the first layout or after using the style picker.
    pub(super) fn text_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if key.is_command('s') {
            return false;
        }
        let markup = self.v11();
        let Some((_, value)) = &mut self.typing else {
            return false;
        };
        if !markup {
            match &key.key {
                Key::Text(t) if !key.mods.cmd => {
                    value.extend(t.chars().filter(|c| !c.is_control()))
                }
                Key::Backspace => {
                    value.pop();
                }
                Key::Enter | Key::Escape => self.finish_typing(),
                _ => return false,
            }
            return true;
        }
        if self.typing_control(key) || self.writing.edit.is_composing() {
            return true;
        }
        self.writing.edit.focused = true;
        tx.focus(FIELD, false);
        if key.is_command('v') {
            tx.request_paste();
        } else {
            let outcome = self.writing.edit.key(key, None);
            if let Some(copy) = outcome.copy {
                tx.copy(copy);
            }
            self.sync_typing();
        }
        true
    }

    pub(super) fn typing_el(&self, fit: f32, scale: f32) -> Option<El> {
        let (at, value) = self.typing.as_ref()?;
        if !self.v11() {
            let style = self.writing.style;
            let face = font(style, fit * scale);
            let width = rune::text::measure(value, &[], face, None).0;
            let caret = el()
                .absolute(width, 0.0)
                .size((2.0 * fit * scale).max(1.5), face.line_height)
                .fill(color(style.color));
            return Some(line(*at, value, style, fit, scale, None).child(caret));
        }
        let edit = &self.writing.edit;
        let (display, _) = edit.display();
        Some(line(
            *at,
            &display,
            self.writing.style,
            fit,
            scale,
            Some(edit),
        ))
    }
}

pub(super) fn label(ink: &Ink, fit: f32, scale: f32) -> El {
    line(ink.points[0], &ink.text, ink.style, fit, scale, None)
}

pub(super) fn font(style: Style, factor: f32) -> rune::TextStyle {
    let family = match style.text {
        TextStyle::Mono | TextStyle::MonoLabel => Family::SystemMono,
        // Rune resolves the hidden macOS family from SFNSRounded.ttf. Quote
        // the leading dot in the CSS list; Rune appends the app's sans face.
        TextStyle::Rounded => Family::Named(r#"".SF NS Rounded", "Arial Rounded MT Bold", Nunito"#),
        _ => Family::Sans,
    };
    let size = f32::from(style.size);
    rune::TextStyle {
        size: size * factor,
        line_height: size * factor * 1.25,
        family,
        weight: if family == Family::Sans { 700.0 } else { 600.0 },
        ..medium()
    }
    .optical_size(size)
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

fn lettering([r, g, b]: [u8; 3]) -> Color {
    if 30 * u16::from(r) + 59 * u16::from(g) + 11 * u16::from(b) > 15000 {
        color(PALETTE[0].1)
    } else {
        Color::WHITE
    }
}

fn line(
    [x, y]: [f32; 2],
    value: &str,
    style: Style,
    fit: f32,
    scale: f32,
    edit: Option<&TextEdit>,
) -> El {
    let factor = scale * fit;
    let face = font(style, factor);
    let (width, _) = rune::text::measure(value, &[], face, None);
    let height = face.line_height;
    let pigment = color(style.color);
    let contrast = lettering(style.color);
    // Give even the empty draft a visible layout box for Rune's focus and
    // IME target. Keep the extra caret space out of the background metrics.
    let field_width = if edit.is_some() {
        width + face.size.max(4.0)
    } else {
        width
    };
    let mut root = el().absolute(x * fit, y * fit).size(field_width, height);
    let mut origin = [0.0, 0.0];
    let mut foreground = pigment;
    if style.text.backed() && !value.is_empty() {
        let pill = style.text == TextStyle::Pill;
        let px = face.size * if pill { 0.56 } else { 0.32 };
        let py = face.size * 0.15;
        let radius = match style.text {
            TextStyle::Pill => (height + 2.0 * py) * 0.5,
            TextStyle::MonoLabel => 2.0 * factor,
            _ => face.size * 0.22,
        };
        root = root.child(
            el().absolute(-px, -py)
                .size(width + 2.0 * px, height + 2.0 * py)
                .radius(radius)
                .fill(pigment.alpha(f32::from(style.background_opacity) / 100.0)),
        );
        // Rune oversamples glyph masks. Bound the cost at high zoom, keeping
        // the same optical size, bearings and descenders as the drawn run.
        let k = (face.size / 48.0).max(1.0);
        if let Some(ink) = rune::text::ink(value, font(style, factor / k)) {
            let [cx, cy] = ink.centre();
            origin = [width * 0.5 - cx * k, height * 0.5 - cy * k];
        }
        foreground = contrast;
    }
    let mut glyphs = if let Some(edit) = edit {
        let paint = Paint::new(false, scale);
        let caret = if value.is_empty() {
            paint.text()
        } else {
            foreground
        };
        text_input(edit, face)
            .key(FIELD)
            .label(tr("Text"))
            .input_budget(LIMIT)
            .caret(caret, paint.faint().alpha(0.45))
            .on_edit_opt(|s: &mut Editor| {
                s.typing.as_ref()?;
                Some(&mut s.writing.edit)
            })
            .on_input_change(|s: &mut Editor, _| s.sync_typing())
            .on_input_key(|s: &mut Editor, key, tx| {
                s.format_key(key, tx) || (key.key == Key::Escape && s.typing_control(key))
            })
            .on_submit(|s: &mut Editor, _| s.finish_typing())
            .size(field_width, height)
    } else {
        text(value).font(face)
    };
    if style.text == TextStyle::Outlined {
        glyphs = glyphs.text_stroke(face.size * 0.1, contrast);
    }
    root.child(
        glyphs
            .single_line()
            .color(foreground)
            .absolute(origin[0], origin[1]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(editor: &mut Editor, key: Key) {
        let event = KeyEvent {
            key,
            mods: rune::Mods::default(),
        };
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

    #[test]
    fn legacy_draft_leaves_commit_and_undo_to_the_overlay() {
        let mut rt = runtime(draft_with_lab(false));
        let send = |rt: &mut rune::Runtime<Editor>, key: Key| {
            let mods = if matches!(key, Key::Command(_)) {
                rune::Mods::CMD
            } else {
                rune::Mods::NONE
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
            mods: rune::Mods::default(),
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
    fn selection_replaces_unicode_and_escape_discards_text_and_style() {
        let mut editor = draft();
        key(&mut editor, Key::Text("日👩‍💻".into()));
        key(&mut editor, Key::Backspace);
        assert_eq!(editor.typing.as_ref().unwrap().1, "日");
        key(&mut editor, Key::Enter);
        let saved = editor.marks.clone();
        editor.pick(Tool::Select);
        editor.start_text([0.0; 2], Some(0));
        assert_eq!(editor.writing.edit.selected(), "日");
        key(&mut editor, Key::Text("replacement".into()));
        assert_eq!(editor.typing.as_ref().unwrap().1, "replacement");
        editor.writing.style.text = TextStyle::Pill;
        key(&mut editor, Key::Escape);
        assert!(editor.typing.is_none());
        assert_eq!(editor.writing.index, None);
        assert_eq!(editor.marks, saved);
        assert_eq!(editor.undo_stack.len(), 1);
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
        let [Mark::Ink(mark)] = editor.marks.as_slice() else {
            panic!()
        };
        assert_eq!(mark.points[0], [30.0, 40.0]);
        assert_eq!(mark.text, "second");
        assert_eq!(mark.style.text, TextStyle::MonoLabel);
        editor.undo();
        assert_eq!(editor.marks, saved);
    }

    #[test]
    fn composition_stays_live_and_commit_obeys_utf16_limit() {
        let mut editor = draft();
        key(&mut editor, Key::Text("a".repeat(89)));
        editor
            .writing
            .edit
            .ime(&rune::Ime::Preedit("かな".into(), None, vec![]));
        key(&mut editor, Key::Enter);
        assert!(editor.writing.edit.display().0.ends_with("かな"));
        assert!(editor.marks.is_empty());
        editor.finish_typing();
        let Mark::Ink(mark) = &editor.marks[0] else {
            panic!()
        };
        assert_eq!(mark.text.encode_utf16().count(), 90);
        assert!(mark.text.ends_with('か'));
    }

    #[test]
    fn blank_and_cancelled_drafts_do_not_create_history() {
        let mut editor = draft();
        key(&mut editor, Key::Text("   ".into()));
        key(&mut editor, Key::Enter);
        editor.start_text([0.0; 2], None);
        key(&mut editor, Key::Text("discard".into()));
        key(&mut editor, Key::Escape);
        assert!(editor.marks.is_empty());
        assert!(editor.undo_stack.is_empty());
    }
}
