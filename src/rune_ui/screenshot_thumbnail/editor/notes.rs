//! Comments live on arrows in the undo history. The input, pins and menus
//! belong to the editor panel and never participate in rendering the shot.

mod menus;
#[cfg(test)]
mod tests;

use std::cell::Cell;

use rune::edit::InputBudget;
use rune::{Color, Drag, El, Key, KeyEvent, Phase, TextEdit, Tx, col, el, row};
use rune_kit::{Button, ButtonVariant, TextInput};

use super::marks::{Ink, Mark, Tool};
use super::{Editor, Layout};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{METRICS, Paint};

const LIMIT: InputBudget = InputBudget::utf16_user(500);
const FIELD: &str = "arrow-comment";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Popup {
    #[default]
    Closed,
    Comment(usize),
    Marks,
    Help,
}

#[derive(Default)]
pub(crate) struct Notes {
    popup: Popup,
    field: TextEdit,
    paint: Cell<Option<Paint>>,
    marks_trigger: [f32; 4],
    help_trigger: [f32; 4],
}

impl Notes {
    pub(super) fn set_paint(&self, p: Paint) {
        self.paint.set(Some(p));
    }

    fn paint(&self) -> Paint {
        self.paint.get().unwrap_or_else(|| Paint::new(false, 1.0))
    }

    fn on_trigger(&self, x: f32, y: f32) -> bool {
        let [left, top, width, height] = match self.popup {
            Popup::Marks => self.marks_trigger,
            Popup::Help => self.help_trigger,
            Popup::Comment(_) | Popup::Closed => return false,
        };
        (left..left + width).contains(&x) && (top..top + height).contains(&y)
    }
}

fn arrow(mark: &Mark) -> Option<&Ink> {
    match mark {
        Mark::Ink(ink) if ink.tool == Tool::Arrow => Some(ink),
        _ => None,
    }
}

impl Editor {
    pub(super) fn note_open(&self) -> bool {
        matches!(self.notes.popup, Popup::Comment(_))
    }

    fn prepare_notes_panel(&mut self) {
        self.close_note(true);
        self.close_format();
        self.finish_typing();
        self.send = None;
        self.keys();
    }

    pub(super) fn open_note(&mut self, i: usize) {
        if self.marks.get(i).and_then(arrow).is_none() {
            return;
        }
        self.prepare_notes_panel();
        self.select_mark(Some(i));
        let Some(ink) = self.marks.get(i).and_then(arrow) else {
            return;
        };
        let mut field = TextEdit::new(&ink.comment).with_input_budget(LIMIT);
        field.set_single_line(true);
        field.set_selection(0, ink.comment.len());
        self.notes.field = field;
        self.notes.popup = Popup::Comment(i);
    }

    pub(super) fn close_note(&mut self, save: bool) {
        let Popup::Comment(i) = std::mem::take(&mut self.notes.popup) else {
            return;
        };
        let field = std::mem::take(&mut self.notes.field);
        if !save {
            return;
        }
        let value = field.text.trim();
        let Some(ink) = self.marks.get(i).and_then(arrow) else {
            return;
        };
        if ink.comment == value {
            return;
        }
        let before = self.snapshot();
        if let Mark::Ink(ink) = &mut self.marks[i] {
            ink.comment = value.to_owned();
        }
        self.push_undo(before);
    }

    fn delete_comment(&mut self) {
        self.notes.field = TextEdit::default();
        self.close_note(true);
    }

    fn delete_from_panel(&mut self, i: usize) {
        self.close_note(false);
        self.remove_mark(i);
        self.pick(Tool::Select);
    }

    fn toggle_notes_panel(&mut self, popup: Popup) {
        if self.notes.popup == popup {
            self.close_note(true);
        } else {
            self.prepare_notes_panel();
            self.notes.popup = popup;
        }
    }

    pub(super) fn toggle_help(&mut self) {
        self.toggle_notes_panel(Popup::Help);
    }

    fn comment_action(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let Popup::Comment(i) = self.notes.popup else {
            return false;
        };
        let field = &self.notes.field;
        if field.is_composing() {
            return false;
        }
        match key.key {
            Key::Enter | Key::Escape => self.close_note(key.key == Key::Enter),
            Key::Backspace | Key::Delete if !tx.key_repeat() => {
                let Some(ink) = self.marks.get(i).and_then(arrow) else {
                    return false;
                };
                if ink.comment.is_empty()
                    || !(field.text.is_empty()
                        || field.text == ink.comment && field.selected() == ink.comment)
                {
                    return false;
                }
                self.delete_comment();
            }
            _ => return false,
        }
        true
    }

    pub(super) fn note_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        if self.note_open() {
            if key.key == Key::Tab {
                return false;
            }
            // The mounted field handles editing, paste and IME. Also accept
            // typing in the interval between pointer-up and field focus.
            if !self.comment_action(key, tx)
                && !tx.text_focused()
                && !self.notes.field.is_composing()
            {
                tx.focus(FIELD, false);
                if key.is_command('v') {
                    tx.request_paste();
                } else if let Some(copy) = self.notes.field.key(key, None).copy {
                    tx.copy(copy);
                }
            }
            return true;
        }
        if self.notes.popup == Popup::Closed {
            return false;
        }
        if matches!(&key.key, Key::Text(t) if t == "?") {
            self.toggle_help();
            return true;
        }
        if self.notes.popup == Popup::Marks && matches!(key.key, Key::Down | Key::Up) {
            let count = self.marks.len();
            if count > 0 {
                let current = (0..count).find(|i| tx.focus_within(&format!("mark-row-{i}")));
                let i = if key.key == Key::Down {
                    current.map_or(count - 1, |i| i.saturating_sub(1))
                } else {
                    current.map_or(0, |i| (i + 1).min(count - 1))
                };
                tx.focus(format!("pick-{i}"), true);
                tx.scroll_into_view(format!("mark-row-{i}"));
            }
            return true;
        }
        if key.key == Key::Escape {
            let trigger = if self.notes.popup == Popup::Marks {
                "marks"
            } else {
                "shortcuts"
            };
            self.close_note(false);
            tx.focus(trigger, true);
            return true;
        }
        if !matches!(key.key, Key::Tab | Key::Enter)
            && !matches!(&key.key, Key::Text(t) if t == " ")
        {
            self.close_note(false);
        }
        false
    }
}

fn surface(p: Paint, key: &str, label: &str, popup: Popup) -> El {
    let mut body = col()
        .key(key)
        .hit()
        // This observer runs on pointer-down, before a button toggles on
        // release. Let the current trigger handle its own dismissal.
        .on_any_press(move |s: &mut Editor, _, point, _| {
            if s.notes.popup != popup || s.notes.on_trigger(point.window_x, point.window_y) {
                return;
            }
            if !(0.0..point.w).contains(&point.x) || !(0.0..point.h).contains(&point.y) {
                s.close_note(true);
            }
        })
        .role("dialog")
        .label(label)
        .fill(p.k.c.bg_base)
        .border(p.hair, p.k.c.border_weak)
        .radius(p.k.radius.xl);
    for shadow in &p.k.elevation.overlay {
        body = body.box_shadow(*shadow);
    }
    body
}

fn anchor(l: &Layout, ink: &Ink) -> [f32; 2] {
    let [x, y, ..] = l.image;
    let [a, b] = ink.points[0];
    [x + a * l.fit, y + b * l.fit]
}

fn bubble_rect(l: &Layout, [x, y]: [f32; 2]) -> [f32; 4] {
    let [left, bottom, width, _] = l.footer;
    let w = width.min(METRICS.list_w);
    let h = 2.0 * METRICS.nav_h + 20.0;
    let above = y - h - METRICS.label_gap;
    let top = if above >= l.image[1] {
        above
    } else {
        y + METRICS.label_gap
    };
    [
        (x - w / 2.0).clamp(left, left + (width - w).max(0.0)),
        top.clamp(0.0, (bottom - h).max(0.0)),
        w,
        h,
    ]
}

fn bubble(p: Paint, l: &Layout, s: &Editor, i: usize, ink: &Ink) -> El {
    let [x, y, w, h] = bubble_rect(l, anchor(l, ink));
    let input = TextInput::new(&s.notes.field)
        .width(None)
        .large()
        .label(tr("Arrow comment"))
        .placeholder(tr("Add a comment…"))
        .input_budget(LIMIT)
        .on_edit(|s: &mut Editor| &mut s.notes.field)
        .on_submit(|s: &mut Editor, _| s.close_note(true))
        .build(p.k)
        .key(FIELD)
        .on_mount(|_: &mut Editor, tx: &mut Tx| tx.focus(FIELD, false))
        .on_key_preview(Editor::comment_action)
        .grow(1.0)
        .min_w(0.0);
    let save = Button::new("↵")
        .variant(ButtonVariant::Neutral)
        .help(tr("Save comment"))
        .on_press(|s: &mut Editor| s.close_note(true))
        .build(p.k)
        .label(tr("Save comment"))
        .key("save-comment");
    let mut actions = row().center_y().h(METRICS.nav_h);
    if !ink.comment.is_empty() {
        actions = actions.child(
            Button::new(tr("Delete comment"))
                .variant(ButtonVariant::Ghost)
                .on_press(|s: &mut Editor| s.delete_comment())
                .build(p.k)
                .key("delete-comment"),
        );
    }
    actions = actions.child(el().grow(1.0)).child(
        Button::new(tr("Delete arrow"))
            .variant(ButtonVariant::Ghost)
            .on_press(move |s: &mut Editor| s.delete_from_panel(i))
            .build(p.k)
            .key("delete-arrow"),
    );
    surface(
        p,
        &format!("comment-{i}"),
        tr("Arrow comment"),
        Popup::Comment(i),
    )
    .absolute(x, y)
    .size(w, h)
    .padding(8.0)
    .gap(4.0)
    .child(
        row()
            .h(METRICS.nav_h)
            .center_y()
            .gap(4.0)
            .child(input)
            .child(save),
    )
    .child(actions)
}

fn pin(p: Paint, l: &Layout, i: usize, ink: &Ink) -> El {
    let [x, y] = anchor(l, ink);
    let [r, g, b] = ink.style.color;
    let hit = METRICS.row_h_compact;
    let fit = l.fit;
    let origin = ink.points[0];
    el().key(format!("comment-pin-{i}"))
        .absolute(x - hit / 2.0, y - hit / 2.0)
        .size(hit, hit)
        .center()
        .role("button")
        .focusable(true)
        .label(format!("{}: {}", tr("Edit comment"), ink.comment))
        .help(&ink.comment)
        .radius(hit / 2.0)
        .hover(p.k.c.hover)
        .child(
            el().size(12.0, 12.0)
                .radius(12.0 / 2.0)
                .fill(Color::srgb_u8(r, g, b))
                .border(2.0, p.k.c.white),
        )
        .on_press(move |s: &mut Editor| s.open_note(i))
        .on_drag(move |s: &mut Editor, d: &mut Drag, tx: &mut Tx| {
            if d.phase == Phase::Down {
                d.set_data_xy(origin);
                s.prepare_notes_panel();
                return;
            }
            if d.cancelled() {
                s.cancel_gesture();
                return;
            }
            let origin = d.data_xy();
            if d.data == 0.0 {
                if d.dx.hypot(d.dy) <= 3.0 || s.tool == Tool::Text {
                    if d.phase == Phase::Up {
                        s.open_note(i);
                    }
                    return;
                }
                d.data = 1.0;
                s.draw_tool(Phase::Down, origin);
            }
            s.update_modifiers(tx.mods());
            if let Some(shot) = s.shot.as_ref() {
                let at = [
                    (origin[0] + d.dx / fit).clamp(0.0, shot.size[0] as f32),
                    (origin[1] + d.dy / fit).clamp(0.0, shot.size[1] as f32),
                ];
                s.draw_tool(d.phase, at);
            }
        })
}

pub(super) fn overlay(s: &Editor, l: &Layout) -> Vec<El> {
    let p = s.notes.paint();
    let mut children = Vec::new();
    let [left, top, w, h] = l.image;
    for (i, mark) in s.marks.iter().enumerate() {
        let Some(ink) = arrow(mark) else { continue };
        if ink.comment.is_empty() || s.notes.popup == Popup::Comment(i) {
            continue;
        }
        let [x, y] = anchor(l, ink);
        if (left..=left + w).contains(&x) && (top..=top + h).contains(&y) {
            children.push(pin(p, l, i, ink));
        }
    }
    match s.notes.popup {
        Popup::Closed => {}
        Popup::Comment(i) => {
            if let Some(ink) = s.marks.get(i).and_then(arrow) {
                children.push(bubble(p, l, s, i, ink));
            }
        }
        Popup::Marks => children.push(menus::marks(p, s, l)),
        Popup::Help => children.push(menus::help(p, l)),
    }
    children
}

pub(super) fn footer(s: &Editor, l: &Layout) -> El {
    menus::footer(s.notes.paint(), s, l)
}
