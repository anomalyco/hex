use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};
use rune_theme_opencode::icons::TRASH;

use super::super::style::Redaction;
use super::{Editor, Layout, METRICS, Mark, Paint, Popup, Tool, surface};
use crate::desktop::i18n::{tr, tr_fill};

fn hint(s: &Editor) -> &'static str {
    if s.note_open() || s.typing.is_some() {
        return tr("Return saves. Esc cancels.");
    }
    match s.active_tool() {
        Tool::Select => tr("Drag a mark to move it"),
        Tool::Pen => tr("Use [ and ] to change size"),
        Tool::Line | Tool::Arrow => tr("Hold Shift to snap to 45° increments"),
        Tool::Box | Tool::Spotlight => tr("Hold Shift for a square or circle"),
        Tool::Highlight => tr("Drag to highlight"),
        Tool::Text => tr("Click to type"),
        Tool::Crop => tr("Drag to crop"),
        Tool::Redact => match s.active_style().redaction {
            Redaction::Black => tr("Drag to cover private details"),
            Redaction::Secure => tr("An opaque texture replaces the covered area"),
            Redaction::Pixelate | Redaction::Smooth => {
                tr("Details may remain visible. Use Black Out for private data.")
            }
        },
    }
}

pub(super) fn footer(p: Paint, s: &Editor, l: &Layout) -> El {
    let [x, y, w, h] = l.footer;
    let selected = s.selected_index().filter(|_| s.typing.is_none());
    let hint = hint(s);
    let shortcuts = if w < 2.0 * METRICS.list_w {
        "?".to_owned()
    } else {
        format!("{}  ?", tr("Shortcuts"))
    };
    row()
        .key("marks-footer")
        .absolute(x, y)
        .size(w, h)
        .center_y()
        .gap(4.0)
        .child(
            text(hint)
                .key("marks-hint")
                .font(p.description())
                .color(p.muted())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .max_lines(2)
                .help(hint),
        )
        .child(
            Button::new(tr_fill("Marks ({})", &s.marks.len().to_string()))
                .variant(ButtonVariant::Outline)
                .expanded(s.notes.popup == Popup::Marks)
                .on_press(|s: &mut Editor| s.toggle_notes_panel(Popup::Marks))
                .build(p.k)
                .on_layout_tx(|s: &mut Editor, rect, tx| {
                    s.notes.marks_trigger = rect;
                    tx.live_only();
                })
                .key("marks"),
        )
        .child(
            Button::new(tr("Delete"))
                .variant(ButtonVariant::Ghost)
                .disabled(selected.is_none())
                .help(tr("Delete selected mark"))
                .on_press(|s: &mut Editor| {
                    if let Some(i) = s.selected_index() {
                        s.delete_from_panel(i);
                    }
                })
                .build(p.k)
                .key("delete-mark"),
        )
        .child(
            Button::new(shortcuts)
                .variant(ButtonVariant::Ghost)
                .help(tr("Shortcuts"))
                .expanded(s.notes.popup == Popup::Help)
                .on_press(|s: &mut Editor| s.toggle_help())
                .build(p.k)
                .label(tr("Shortcuts"))
                .on_layout_tx(|s: &mut Editor, rect, tx| {
                    s.notes.help_trigger = rect;
                    tx.live_only();
                })
                .key("shortcuts"),
        )
}

fn mark_label(i: usize, mark: &Mark) -> String {
    let (name, detail) = match mark {
        Mark::Image(_) => (tr("Image"), ""),
        Mark::Ink(ink) => {
            let detail = match ink.tool {
                Tool::Arrow => ink.comment.as_str(),
                Tool::Text => ink.text.as_str(),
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
        .h(METRICS.nav_h)
        .center_y()
        .px(8.0)
        .grow(1.0)
        .min_w(0.0)
        .role("button")
        .label(label.clone())
        .checked(selected)
        .focusable(true)
        .radius(p.k.radius.md)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .on_press(move |s: &mut Editor, tx: &mut Tx| {
            s.close_note(false);
            s.pick(Tool::Select);
            s.select_mark(Some(i));
            tx.focus("marks", false);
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
        .h(METRICS.nav_h)
        .center_y()
        .gap(4.0)
        .child(pick)
        .child(
            IconButton::new(&TRASH)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Large)
                .label(delete.clone())
                .help(delete)
                .on_press(move |s: &mut Editor, tx: &mut Tx| {
                    s.delete_from_panel(i);
                    tx.focus("marks", false);
                })
                .build(p.k)
                .key(format!("delete-{i}")),
        )
}

fn popup(l: &Layout, shell: El, rows: usize, body: El) -> El {
    let [x, y, width, _] = l.footer;
    let w = width.min(METRICS.list_w);
    let h = (rows as f32 * METRICS.nav_h).min((y - 16.0).max(METRICS.nav_h));
    shell
        .absolute(x + width - w, y - h - 12.0)
        .size(w, h + 8.0)
        .padding(4.0)
        .child(body.key("scroll").h(h).scroll(ScrollSpec::default()))
}

pub(super) fn marks(p: Paint, s: &Editor, l: &Layout) -> El {
    let mut list = col();
    if s.marks.is_empty() {
        list = list.child(
            row().h(METRICS.nav_h).center_y().px(8.0).child(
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
    let shell = surface(p, "marks-list", tr("Marks"), Popup::Marks);
    popup(l, shell, s.marks.len().clamp(1, 8), list)
}

pub(super) fn help(p: Paint, l: &Layout) -> El {
    let mut list = col().px(8.0);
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
    for (key, action) in Tool::ALL
        .into_iter()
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
    popup(l, shell, 12, list)
}
