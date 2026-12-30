//! One Rune text field over the image, with soft wrapping, side width handles,
//! and viewport clamping in v11. Keep the original mark in history until
//! submission; the renderer substitutes the draft at its index.

mod layout;
#[cfg(test)]
mod tests;

use std::time::Duration;

use rune::edit::InputBudget;
use rune::tok::Family;
use rune::{Color, Cursor, Drag, El, Key, KeyEvent, Phase, TextEdit, Tx, el, text, text_input};

use super::Editor;
use super::image_layer::Snapshot;
use super::marks::{Ink, Mark, Tool};
use super::render::{HANDLE_RADIUS, HANDLE_SIZE, SELECT_PAD, STROKE_WIDTH, overlay_ink};
use super::style::{PALETTE, Style, TextStyle};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::medium;
use crate::rune_ui::controls::Paint;
use layout::{
    TEXT_HANDLE_REACH_PT, TextLayout, Wrap, clamp_caret, clamp_draft, draft_wrap_limit,
    frame_width, measure, valid_width,
};
pub(super) use layout::{bounds, clamp_move, selection_bounds};

const FIELD: &str = "screenshot-annotation-text";
const LIMIT: InputBudget = InputBudget::utf16_user(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextSide {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextWidthTarget {
    Mark(usize),
    Draft,
}

#[derive(Clone, Debug)]
pub(crate) struct TextWidthDrag {
    target: TextWidthTarget,
    side: TextSide,
    pub(super) start: [f32; 2],
    pub(super) pointer: [f32; 2],
    /// Starting content `[left, right]` in shot pixels, excluding backing padding.
    start_span: [f32; 2],
    original_points: Vec<[f32; 2]>,
    original_origin: Option<[f32; 2]>,
    original_max_width: Option<f32>,
    before: Option<Snapshot>,
}

pub(crate) struct Writing {
    pub(crate) style: Style,
    pub(crate) index: Option<usize>,
    pub(crate) max_width: Option<f32>,
    /// Original click/mark anchor in shot pixels; growing drafts shift left/up
    /// from here only by actual overflow so short labels stay near the click.
    pub(crate) origin: Option<[f32; 2]>,
    edit: TextEdit,
}

impl Default for Writing {
    fn default() -> Self {
        Self {
            style: Style::text(),
            index: None,
            max_width: None,
            origin: None,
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
        let (mut at, value, max_width) = match index {
            Some(i) => match self.marks.get(i) {
                Some(Mark::Ink(ink)) if ink.tool == Tool::Text && !ink.points.is_empty() => {
                    (ink.points[0], ink.text.clone(), ink.max_width)
                }
                _ => return,
            },
            None => (at, String::new(), None),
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
        if index.is_none() && self.shot.is_some() {
            at = clamp_caret(at, self.viewport(), style, self.scale());
        }
        let mut edit = TextEdit::new(value.clone()).with_input_budget(LIMIT);
        edit.set_single_line(false);
        edit.set_selection(0, value.len());
        edit.focused = true;
        self.writing = Writing {
            style,
            index,
            max_width,
            origin: Some(at),
            edit,
        };
        self.typing = Some((at, value));
    }

    fn draft_display(&self) -> String {
        let (display, _) = self.writing.edit.display();
        if !display.is_empty() {
            return display;
        }
        self.typing
            .as_ref()
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    }

    fn draft_wrap(&self, at: [f32; 2], scale: f32) -> Wrap {
        let explicit = valid_width(self.writing.max_width);
        if self.shot.is_some() {
            let origin_x = self.writing.origin.unwrap_or(at)[0];
            Wrap {
                limit: Some(draft_wrap_limit(
                    origin_x,
                    explicit,
                    self.viewport(),
                    self.writing.style,
                    scale,
                )),
                explicit: explicit.is_some(),
            }
        } else {
            Wrap {
                limit: explicit,
                explicit: explicit.is_some(),
            }
        }
    }

    pub(super) fn clamp_typing(&mut self) {
        if !self.v11() || self.shot.is_none() {
            return;
        }
        let Some(&(at, _)) = self.typing.as_ref() else {
            return;
        };
        let origin = self.writing.origin.unwrap_or(at);
        let sample = self.draft_display();
        let (next_at, next_width) = clamp_draft(
            origin,
            &sample,
            self.writing.style,
            self.writing.max_width,
            self.viewport(),
            self.scale(),
            false,
        );
        if let Some((pos, _)) = &mut self.typing {
            *pos = next_at;
        }
        self.writing.max_width = next_width;
    }

    pub(super) fn clamp_text_mark(&mut self, index: usize) {
        if !self.v11() || self.shot.is_none() {
            return;
        }
        let viewport = self.viewport();
        let scale = self.scale();
        let Some(Mark::Ink(ink)) = self.marks.get(index) else {
            return;
        };
        if ink.tool != Tool::Text || ink.points.is_empty() {
            return;
        }
        let (next_at, next_width) = clamp_draft(
            ink.points[0],
            &ink.text,
            ink.style,
            ink.max_width,
            viewport,
            scale,
            true,
        );
        if let Some(Mark::Ink(ink)) = self.marks.get_mut(index) {
            ink.points[0] = next_at;
            ink.max_width = next_width;
        }
    }

    fn sync_typing(&mut self) {
        if let Some((_, value)) = &mut self.typing {
            value.clone_from(&self.writing.edit.text);
        }
        self.clamp_typing();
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
            max_width,
            origin,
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
            let unchanged = |pos, width| {
                original.style == style
                    && original.text == value
                    && original.max_width == width
                    && original.points.first().copied() == Some(pos)
            };
            if original.tool != Tool::Text || unchanged(at, max_width) {
                return;
            }
            let (at, max_width) = if markup && self.shot.is_some() {
                clamp_draft(
                    origin.unwrap_or(at),
                    value,
                    style,
                    max_width,
                    self.viewport(),
                    self.scale(),
                    true,
                )
            } else {
                (at, max_width)
            };
            if unchanged(at, max_width) {
                return;
            }
            let before = self.snapshot();
            if let Mark::Ink(ink) = &mut self.marks[i] {
                ink.text = value.to_owned();
                ink.style = style;
                ink.max_width = max_width;
                if let Some(first) = ink.points.first_mut() {
                    *first = at;
                }
            }
            self.push_undo(before);
        } else {
            let (at, max_width) = if markup && self.shot.is_some() {
                clamp_draft(
                    origin.unwrap_or(at),
                    value,
                    style,
                    max_width,
                    self.viewport(),
                    self.scale(),
                    true,
                )
            } else {
                (at, max_width)
            };
            let mut ink = Ink::new(Tool::Text, at, style);
            ink.text = value.to_owned();
            ink.max_width = max_width;
            self.commit_mark(Mark::Ink(ink));
        }
    }

    fn typing_control(&mut self, key: &KeyEvent) -> bool {
        if self.writing.edit.is_composing() {
            return false;
        }
        match key.key {
            Key::Escape => {
                let empty = self
                    .typing
                    .as_ref()
                    .is_none_or(|(_, value)| value.trim().is_empty());
                if empty {
                    self.cancel_typing();
                } else {
                    self.finish_typing();
                }
            }
            Key::Enter if !key.mods.shift && !key.mods.alt => self.finish_typing(),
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
            return Some(line(*at, value, style, fit, scale, Wrap::default(), None).child(caret));
        }
        let edit = &self.writing.edit;
        let (display, _) = edit.display();
        let wrap = self.draft_wrap(*at, scale);
        let mut root = line(
            *at,
            &display,
            self.writing.style,
            fit,
            scale,
            wrap,
            Some(edit),
        );
        if !display.is_empty() || self.writing.max_width.is_some() {
            let m = measure(&display, self.writing.style, scale, wrap.limit);
            root = attach_draft_handles(root, m, wrap, fit);
        }
        Some(root)
    }
}

fn attach_draft_handles(mut root: El, m: TextLayout, wrap: Wrap, fit: f32) -> El {
    let box_w = frame_width(m, wrap) * fit;
    let height = m.height * fit;
    let [px, py] = [m.pad[0] * fit, m.pad[1] * fit];
    let x0 = -px - SELECT_PAD;
    let y0 = -py - SELECT_PAD;
    let x1 = box_w + px + SELECT_PAD;
    let y1 = height + py + SELECT_PAD;
    let my = (y0 + y1) * 0.5;
    let selection_ink = overlay_ink();
    root = root.child(
        el().key("typing-outline")
            .absolute(x0, y0)
            .size(x1 - x0, y1 - y0)
            .border(STROKE_WIDTH, selection_ink)
            .instant_changes(),
    );
    let zone = 2.0 * TEXT_HANDLE_REACH_PT;
    let inset = (zone - HANDLE_SIZE) * 0.5;
    for (i, (side, cx)) in [(TextSide::Left, x0), (TextSide::Right, x1)]
        .into_iter()
        .enumerate()
    {
        root = root.child(
            el().key(format!("typing-handle-{i}"))
                .absolute(cx - zone * 0.5, my - zone * 0.5)
                .size(zone, zone)
                .instant_changes()
                .hit()
                .preserve_focus_on_press(true)
                .cursor(Cursor::ResizeEw)
                .on_drag(move |s: &mut Editor, d: &mut Drag, tx: &mut Tx| {
                    let denom = if fit.is_finite() { fit.max(0.01) } else { 1.0 };
                    match d.phase {
                        Phase::Down => {
                            s.close_format();
                            s.begin_draft_text_width(side, [0.0, 0.0]);
                        }
                        Phase::Move => s.update_draft_text_width(d.dx / denom),
                        Phase::Up => {
                            if d.cancelled() {
                                s.cancel_gesture();
                            } else {
                                s.finish_draft_text_width(d.dx / denom);
                            }
                            if s.typing.is_some() {
                                s.writing.edit.focused = true;
                                tx.focus(FIELD, false);
                            }
                        }
                    }
                    tx.wake_after(Duration::ZERO);
                })
                .child(
                    el().absolute(inset, inset)
                        .size(HANDLE_SIZE, HANDLE_SIZE)
                        .radius(HANDLE_RADIUS)
                        .fill(Color::WHITE)
                        .border(STROKE_WIDTH, selection_ink),
                ),
        );
    }
    root
}

pub(super) fn label(ink: &Ink, fit: f32, scale: f32) -> El {
    let limit = valid_width(ink.max_width);
    let wrap = Wrap {
        limit,
        explicit: limit.is_some(),
    };
    line(ink.points[0], &ink.text, ink.style, fit, scale, wrap, None)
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
    let base = medium();
    let face = rune::TextStyle {
        size: size * factor,
        line_height: size * factor * 1.25,
        family,
        weight: if family == Family::Sans { 700.0 } else { 600.0 },
        ..base
    }
    .optical_size(size);
    // Disable macOS SF AAT tracking so glyph advances scale linearly between
    // the fitted live view and 1:1 export.
    if base.features.is_empty() {
        face.features("'trak' 0")
    } else {
        face.intern_features(&format!("{}, 'trak' 0", base.features))
    }
}

fn color([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

/// Black or white, whichever reads on a mark filled with this color.
pub(super) fn lettering([r, g, b]: [u8; 3]) -> Color {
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
    wrap: Wrap,
    edit: Option<&TextEdit>,
) -> El {
    let factor = scale * fit;
    let face = font(style, factor);
    let metrics = measure(value, style, scale, wrap.limit);
    let width = metrics.width * fit;
    let height = metrics.height * fit;
    let wrap_width = valid_width(wrap.limit).map(|w| (w * fit).max(1.0));
    let wrapping = wrap_width.filter(|_| wrap.explicit || metrics.wrapped);
    let pigment = color(style.color);
    let contrast = lettering(style.color);
    // Give an unwrapped draft extra caret/IME room without changing the
    // backing box; when wrapping, both text_input and committed text share the
    // exact wrap width so lines never reflow on commit.
    let field_width = match (edit.is_some(), wrapping) {
        (_, Some(w)) => w,
        (true, None) => {
            let slack = width + face.size.max(4.0);
            wrap_width.map_or(slack, |cap| slack.min(cap).max(1.0))
        }
        (false, None) => width,
    };
    let mut root = el().absolute(x * fit, y * fit).size(field_width, height);
    let mut origin = [0.0, 0.0];
    let mut foreground = pigment;
    if style.text.backed() && !value.is_empty() {
        let [px, py] = [metrics.pad[0] * fit, metrics.pad[1] * fit];
        let radius = match style.text {
            TextStyle::Pill => (face.line_height + 2.0 * py) * 0.5,
            TextStyle::MonoLabel => 2.0 * factor,
            _ => face.size * 0.22,
        };
        root = root.child(
            el().absolute(-px, -py)
                .size(width + 2.0 * px, height + 2.0 * py)
                .radius(radius)
                .fill(pigment.alpha(f32::from(style.background_opacity) / 100.0)),
        );
        // `rune::text::ink` lays out an unwrapped run, so only optically center
        // single-line unwrapped text. Bound mask cost at high zoom.
        if !metrics.multiline {
            let k = (face.size / 48.0).max(1.0);
            if let Some(ink) = rune::text::ink(value, font(style, factor / k)) {
                let [cx, cy] = ink.centre();
                origin = [width * 0.5 - cx * k, height * 0.5 - cy * k];
            }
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
        let input = text_input(edit, face)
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
                if s.format_key(key, tx) {
                    return true;
                }
                if key.key == Key::Escape {
                    if s.gesture.is_some() {
                        s.cancel_gesture();
                        return true;
                    }
                    return s.typing_control(key);
                }
                false
            })
            .on_submit(|s: &mut Editor, _| s.finish_typing())
            .size(field_width, height);
        if wrapping.is_some() {
            input.wrap_anywhere()
        } else {
            input.nowrap()
        }
    } else {
        let label = text(value).font(face);
        if let Some(w) = wrapping {
            label.wrap_anywhere().size(w, height)
        } else if metrics.multiline {
            label.nowrap().size(width, height)
        } else {
            label.single_line()
        }
    };
    if style.text == TextStyle::Outlined {
        glyphs = glyphs.text_stroke((face.size * 0.1).min(16.0 * fit), contrast);
    }
    root.child(glyphs.color(foreground).absolute(origin[0], origin[1]))
}
