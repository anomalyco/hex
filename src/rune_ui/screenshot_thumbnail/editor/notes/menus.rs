use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
use rune_theme_opencode::icons::TRASH;

use super::super::style::Redaction;
use super::super::topbar;
use super::{Editor, Layout, METRICS, MORE, Mark, Paint, Popup, Tool, surface};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::meetings::MORE_ICON;

pub(super) fn trigger(p: Paint, s: &Editor) -> El {
    let warning = s.active_tool() == Tool::Redact
        && matches!(
            s.active_style().redaction,
            Redaction::Pixelate | Redaction::Smooth
        );
    let tip = if warning {
        tr("Details may remain visible. Use Black Out for private data.")
    } else {
        tr("More")
    };
    IconButton::new(&MORE_ICON)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .side(METRICS.row_h_compact)
        .label(tr("More"))
        .help(tip)
        .press_on_return(true)
        .expanded(s.notes.menu_open())
        .on_press(|s: &mut Editor, tx: &mut Tx| {
            if s.notes.menu_open() {
                s.close_note(false);
                tx.focus(MORE, tx.by_keys());
            } else {
                s.toggle_notes_panel(Popup::More);
                tx.focus_when_shown("marks", tx.by_keys());
            }
        })
        .build(p.k)
        .radius(p.k.radius.lg)
        .key(MORE)
        .on_layout_tx(|s: &mut Editor, rect, tx| {
            s.notes.trigger = rect;
            if !s.notes.menu_open() {
                tx.live_only();
            }
        })
}

fn can_delete(s: &Editor) -> bool {
    s.selected_index().is_some()
        && s.typing.is_none()
        && s.gesture.is_none()
        && s.image_drag.is_none()
}

fn can_clear(s: &Editor) -> bool {
    !(s.marks.is_empty() || s.gesture.is_some() || s.image_drag.is_some())
}

fn menu_actions(s: &Editor, l: &Layout) -> Vec<&'static str> {
    let mut actions = Vec::new();
    if !l.show_history {
        actions.push("undo");
        actions.push("redo");
    }
    if topbar::narrate(s) && !l.show_narrate {
        actions.push("narrate");
    }
    actions.extend(["marks", "delete-mark", "clear-marks", "shortcuts"]);
    actions
}

fn action_enabled(s: &Editor, action: &str) -> bool {
    match action {
        "undo" => topbar::can_undo(s),
        "redo" => topbar::can_redo(s),
        "delete-mark" => can_delete(s),
        "clear-marks" => can_clear(s),
        _ => true,
    }
}

fn activate(s: &mut Editor, action: &str, tx: &mut Tx) {
    match action {
        "undo" => {
            topbar::apply_history(s, false);
            tx.focus(MORE, tx.by_keys());
        }
        "redo" => {
            topbar::apply_history(s, true);
            tx.focus(MORE, tx.by_keys());
        }
        "narrate" => {
            s.close_note(false);
            s.annotate(tx);
        }
        "marks" => {
            s.toggle_notes_panel(Popup::Marks);
            if let Some(i) = s.marks.len().checked_sub(1) {
                tx.focus_when_shown(format!("pick-{i}"), tx.by_keys());
            } else {
                tx.focus_when_shown("marks-list", tx.by_keys());
            }
        }
        "delete-mark" if can_delete(s) => {
            if let Some(i) = s.selected_index() {
                s.delete_from_panel(i);
                tx.focus(MORE, tx.by_keys());
            }
        }
        "clear-marks" if can_clear(s) => {
            s.close_note(false);
            s.send = None;
            s.finish_fields();
            s.clear_marks();
            tx.focus(MORE, tx.by_keys());
        }
        "shortcuts" => s.toggle_help(),
        _ => {}
    }
}

pub(super) fn navigate(s: &Editor, key: &KeyEvent, tx: &mut Tx) -> bool {
    let l = s.layout();
    let actions = menu_actions(s, &l);
    let current = actions.iter().position(|name| tx.focus_within(name));
    let delta = match key.key {
        Key::Up => actions.len() - 1,
        Key::Down => 1,
        _ => return false,
    };
    let mut i = current.unwrap_or(if key.key == Key::Up {
        0
    } else {
        actions.len() - 1
    });
    for _ in 0..actions.len() {
        i = (i + delta) % actions.len();
        if action_enabled(s, actions[i]) {
            tx.focus(actions[i], true);
            tx.scroll_into_view(actions[i]);
            return true;
        }
    }
    false
}

pub(super) fn actions(p: Paint, s: &Editor, l: &Layout) -> El {
    let actions = menu_actions(s, l);
    let count = actions.len();
    let mac = cfg!(target_os = "macos");
    let mut list = col().key("markup-menu-scroll");
    for key in actions {
        let (label, trailing) = match key {
            "undo" => (
                tr("Undo").to_owned(),
                (if mac { "⌘Z" } else { "Ctrl+Z" }).to_owned(),
            ),
            "redo" => (
                tr("Redo").to_owned(),
                (if mac { "⇧⌘Z" } else { "Ctrl+Shift+Z" }).to_owned(),
            ),
            "narrate" => (tr("Narrate").to_owned(), String::new()),
            "marks" => (
                tr_fill("Marks ({})", &s.marks.len().to_string()),
                "›".to_owned(),
            ),
            "delete-mark" => (tr("Delete").to_owned(), "⌫".to_owned()),
            "clear-marks" => (tr("Clear").to_owned(), String::new()),
            _ => (tr("Shortcuts").to_owned(), "?".to_owned()),
        };
        let shown = trailing.clone();
        let mut button = Button::new(label.clone())
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .press_on_return(true)
            .label_with(move |font, ink| {
                let mut line = row().center_y().grow(1.0).min_w(0.0).gap(8.0).child(
                    text(label)
                        .font(font)
                        .color(ink)
                        .grow(1.0)
                        .min_w(0.0)
                        .single_line()
                        .truncate(),
                );
                if !shown.is_empty() {
                    line = line.child(text(shown).font(font).color(ink).single_line());
                }
                line
            })
            .on_press(move |s: &mut Editor, tx: &mut Tx| activate(s, key, tx));
        match key {
            "undo" => {
                button = button.disabled(!topbar::can_undo(s)).shortcut(if mac {
                    "⌘Z"
                } else {
                    "Ctrl+Z"
                });
            }
            "redo" => {
                button = button.disabled(!topbar::can_redo(s)).shortcut(if mac {
                    "⇧⌘Z"
                } else {
                    "Ctrl+Shift+Z"
                });
            }
            "narrate" => {}
            "delete-mark" => {
                button = button
                    .disabled(!can_delete(s))
                    .help(tr("Delete selected mark"))
                    .shortcut("Backspace");
            }
            "clear-marks" => {
                button = button.disabled(!can_clear(s));
            }
            "shortcuts" => {
                button = button.shortcut("?");
            }
            _ => {}
        }
        list = list.child(button.build(p.k).key(key).h(METRICS.row_h_compact).w_full());
    }
    let shell = surface(p, "markup-menu", tr("More"), Popup::More);
    popup(s, l, shell, count, list)
}

fn mark_label(i: usize, mark: &Mark) -> String {
    let (name, detail) = match mark {
        Mark::Image(_) => (tr("Image"), ""),
        Mark::Ink(ink) => {
            let detail = match ink.tool {
                Tool::Arrow => ink.comment.as_str(),
                Tool::Text | Tool::Step => ink.text.as_str(),
                Tool::Box | Tool::Spotlight => tr(ink.style.shape.name()),
                Tool::Redact => tr(ink.style.redaction.name()),
                _ => "",
            };
            (tr(ink.tool.name()), detail)
        }
    };
    let mut label = format!("{}. {name}", i + 1);
    if !detail.is_empty() {
        label.push_str(" · ");
        label.push_str(detail);
    }
    label
}

fn mark_row(p: Paint, i: usize, mark: &Mark, selected: bool) -> El {
    let label = mark_label(i, mark);
    let delete = tr_fill("Delete {}", &label);
    let mut pick = row()
        .key(format!("pick-{i}"))
        .h(METRICS.row_h_compact)
        .center_y()
        .px(8.0)
        .grow(1.0)
        .min_w(0.0)
        .role("button")
        .label(label.clone())
        .checked(selected)
        .focusable(true)
        .press_on_return()
        .radius(p.k.radius.md)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .on_press(move |s: &mut Editor, tx: &mut Tx| {
            s.close_note(false);
            s.pick(Tool::Select);
            s.select_mark(Some(i));
            tx.focus(MORE, tx.by_keys());
        })
        .child(
            text(label)
                .font(p.tabular(p.item_title(selected)))
                .color(p.text())
                .single_line()
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if selected {
        pick = pick.fill(p.selection());
    }
    row()
        .key(format!("mark-row-{i}"))
        .h(METRICS.row_h_compact)
        .center_y()
        .gap(4.0)
        .child(pick)
        .child(
            IconButton::new(&TRASH)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .press_on_return(true)
                .label(delete.clone())
                .help(delete)
                .on_press(move |s: &mut Editor, tx: &mut Tx| {
                    s.delete_from_panel(i);
                    tx.focus(MORE, tx.by_keys());
                })
                .build(p.k)
                .key(format!("delete-{i}")),
        )
}

// Measure available room inside the editor window (or overlay surface in tests),
// then return to panel coordinates just like the canvas.
pub(super) fn placement(s: &Editor, l: &Layout, rows: usize) -> [f32; 4] {
    let [px, py, pw, _] = l.panel;
    let [sw, sh] = s.popup_bounds(l);
    let [x, y, w, h] = s.notes.trigger;
    let (right, top, bottom) = if w > 0.0 && h > 0.0 {
        (x + w, y, y + h)
    } else {
        let top = py + l.actions[1];
        (px + pw - 8.0, top, top + l.actions[3])
    };
    let width = if s.notes.popup == Popup::More {
        METRICS.sidebar_w
    } else {
        METRICS.list_w
    };
    let width = width.min((sw - 8.0).max(1.0));
    let wanted = rows as f32 * METRICS.row_h_compact + 8.0;
    let below = sh - bottom - 8.0;
    let above = top - 8.0;
    let flip = below < wanted && above > below;
    let available = if flip { above } else { below };
    let height = wanted.min(available.max(METRICS.row_h_compact + 8.0));
    let y = if flip {
        top - height - 4.0
    } else {
        bottom + 4.0
    };
    [
        (right - width).clamp(4.0, (sw - width - 4.0).max(4.0)) - px,
        y.clamp(4.0, (sh - height - 4.0).max(4.0)) - py,
        width,
        height,
    ]
}

fn popup(s: &Editor, l: &Layout, shell: El, rows: usize, body: El) -> El {
    let [x, y, w, h] = placement(s, l, rows);
    shell
        .absolute(x, y)
        .size(w, h)
        .on_key(Editor::note_key)
        .padding(4.0)
        .child(body.h(h - 8.0).scroll(ScrollSpec::default()))
}

pub(super) fn marks(p: Paint, s: &Editor, l: &Layout) -> El {
    let mut list = col().key("marks-scroll");
    if s.marks.is_empty() {
        list = list.child(
            row().h(METRICS.row_h_compact).center_y().px(8.0).child(
                text(tr("No marks yet"))
                    .font(p.row_title())
                    .color(p.muted()),
            ),
        );
    }
    let selected = s.selected_index();
    for (i, mark) in s.marks.iter().enumerate().rev() {
        list = list.child(mark_row(p, i, mark, selected == Some(i)));
    }
    let shell = surface(p, "marks-list", tr("Marks"), Popup::Marks).focusable(s.marks.is_empty());
    popup(s, l, shell, s.marks.len().clamp(1, 8), list)
}

pub(super) fn help(p: Paint, s: &Editor, l: &Layout) -> El {
    let mut list = col()
        .px(8.0)
        .key("shortcut-scroll")
        .focusable(true)
        .role("region")
        .label(tr("Shortcuts"))
        .on_mount(|_: &mut Editor, tx: &mut Tx| tx.focus("shortcut-scroll", false));
    let mac = cfg!(target_os = "macos");
    let shortcuts = [
        ("[ ]", tr("Change size")),
        ("⇧", tr("Snap to 45° or draw a square or circle")),
        ("⌫", tr("Delete selected mark")),
        ("↵", tr("Save")),
        ("Esc", tr("Cancel")),
        (if mac { "⌘Z" } else { "Ctrl+Z" }, tr("Undo")),
        (if mac { "⇧⌘Z" } else { "Ctrl+Shift+Z" }, tr("Redo")),
    ];
    for (key, action) in s
        .tools()
        .iter()
        .map(|tool| (tool.shortcut(), tr(tool.name())))
        .chain(shortcuts)
    {
        list = list.child(
            row()
                .min_h(METRICS.row_h_compact)
                .center_y()
                .gap(8.0)
                .child(
                    text(action)
                        .font(p.row_title())
                        .color(p.text())
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(text(key).font(p.strong()).color(p.muted()).single_line()),
        );
    }
    for tip in [
        tr("Double-click text or an arrow with Select to edit it."),
        tr("Click a dot to edit its comment. Comments stay in this editor."),
    ] {
        list = list.child(text(tip).font(p.description()).color(p.muted()).py(4.0));
    }
    let shell = surface(p, "shortcut-help", tr("Shortcuts"), Popup::Help);
    popup(s, l, shell, 12, list)
}
