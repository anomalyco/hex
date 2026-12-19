//! Drawing tools and history. Recording controls never enter this row.

use rune::{El, Icon, el, row, text, tok::space};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant};

use super::{Editor, LEGACY_TOOLS, OPTIONS_H, PAD, Rect, TOOLS_H, Tool, toolbar};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::{self, CHIP_H, CHIP_PX};
use crate::rune_ui::controls::{METRICS, Paint};
use crate::rune_ui::icons::{
    ARROW_TOOL, BOX_TOOL, CROP_TOOL, PEN, REDACT_TOOL, REDO, TEXT_TOOL, UNDO,
};

pub(super) const TOOLS_W: f32 = Tool::ALL.len() as f32 * METRICS.row_h_compact;
const DIVIDER_W: f32 = 2.0 * space::S2;
pub(super) const ACTION_GAP: f32 = space::S1 * 0.5;

pub(super) struct Rows {
    pub height: f32,
    pub options: Rect,
    pub actions: Rect,
    pub history_above: bool,
    pub extras_above: bool,
}

pub(super) fn narrate(s: &Editor) -> bool {
    cfg!(target_os = "macos") && s.clip.is_none() && crate::app_settings::capture_on_now()
}

/// Measure the same localized labels and padding used by the native buttons.
/// Wrap delivery actions first, then history, then options as a last resort.
pub(super) fn rows(s: &Editor, inner: f32) -> Rows {
    if !s.v11() {
        return Rows {
            height: CHIP_H,
            options: [PAD, PAD, 0.0, 0.0],
            actions: [PAD, PAD, inner, CHIP_H],
            history_above: false,
            extras_above: false,
        };
    }
    let label = |name| surface::measure(tr(name), surface::medium()).ceil() + 2.0 * CHIP_PX;
    let history = 2.0 * METRICS.row_h_compact + label("Clear");
    let actions =
        label("Copy") + label("Send to…") + 2.0 * METRICS.row_h_compact + 3.0 * ACTION_GAP;
    let mut extras = 0.0;
    if narrate(s) {
        extras += label("Narrate") + ACTION_GAP;
    }
    if s.failed.is_some() {
        extras += label("Retry") + ACTION_GAP;
    }
    let width = toolbar::options_width(s);
    let inline = width > 0.0 && TOOLS_W + DIVIDER_W + width <= inner;
    let offset = if inline { TOOLS_W + DIVIDER_W } else { 0.0 };
    let wrapped = width > 0.0 && !inline;
    let left = if inline { offset + width } else { TOOLS_W };
    let options = [
        PAD + offset,
        PAD + if wrapped { TOOLS_H } else { 0.0 } + (TOOLS_H - OPTIONS_H) * 0.5,
        width.min(inner),
        if width > 0.0 { OPTIONS_H } else { 0.0 },
    ];
    // The flexible status label has horizontal padding even when empty.
    let gap = 2.0 * space::S1 + 2.0 * ACTION_GAP;
    let single = !wrapped && left + gap + history + extras + actions <= inner;
    let history_above = !single && left + gap + history <= inner;
    let extras_above =
        wrapped && width + actions + gap + extras > inner && left + gap + history + extras <= inner;
    let right = actions
        + gap
        + if history_above { 0.0 } else { history }
        + if extras_above { 0.0 } else { extras };
    let (start, line) = if single {
        (left, 0.0)
    } else if wrapped && width + right <= inner {
        (width, 1.0)
    } else {
        (0.0, if wrapped { 2.0 } else { 1.0 })
    };
    Rows {
        height: (line + 1.0) * TOOLS_H,
        options,
        actions: [PAD + start, PAD + line * TOOLS_H, inner - start, TOOLS_H],
        history_above,
        extras_above,
    }
}

pub(super) fn legacy(bar: El, p: Paint, s: &Editor) -> El {
    let mut bar = bar
        .child(history(p, s, false))
        .child(history(p, s, true))
        .child(el().w(space::S1).h_full());
    for tool in LEGACY_TOOLS {
        let name = if tool == Tool::Box {
            tr("Box")
        } else {
            tr(tool.name())
        };
        bar = bar.child(
            button(tool, name)
                .variant(IconButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .expanded(s.tool == tool)
                .build(p.k)
                .key(format!("tool-{name}")),
        );
    }
    bar
}

pub(super) fn tools(p: Paint, s: &Editor, inner: f32, inline: bool) -> El {
    let mut group = row()
        .key("markup-tools")
        .center_y()
        .size(TOOLS_W.min(inner), TOOLS_H);
    for tool in Tool::ALL {
        let selected = s.tool == tool;
        let variant = if selected {
            IconButtonVariant::Contrast
        } else {
            IconButtonVariant::Ghost
        };
        group = group.child(
            button(tool, tr(tool.name()))
                .variant(variant)
                .control_size(ControlSize::Regular)
                .side(METRICS.row_h_compact)
                .pressed(selected)
                .build(p.k)
                .key(format!("tool-{}", tool.shortcut())),
        );
    }
    if inline {
        group = group.child(
            el().absolute(TOOLS_W + DIVIDER_W * 0.5, space::S2)
                .size(p.hair, TOOLS_H - 2.0 * space::S2)
                .fill(p.k.c.border_muted),
        );
    }
    if inner < TOOLS_W {
        group.scroll_x()
    } else {
        group
    }
}

pub(super) fn history_group(p: Paint, s: &Editor) -> El {
    row()
        .key("markup-history")
        .h(TOOLS_H)
        .center_y()
        .child(history(p, s, false))
        .child(history(p, s, true))
        .child(
            Button::new(tr("Clear"))
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .disabled(s.marks.is_empty() || s.gesture.is_some() || s.image_drag.is_some())
                .on_press(|s: &mut Editor| {
                    s.send = None;
                    s.finish_fields();
                    s.clear_marks();
                })
                .build(p.k)
                .h(METRICS.row_h_compact)
                .key("clear-marks"),
        )
}

pub(super) fn status(p: Paint, s: &Editor) -> El {
    let note = s.note.as_ref().map(|(note, _)| note.as_str()).unwrap_or("");
    let ink = if s.failed.is_some() {
        p.danger()
    } else {
        p.muted()
    };
    let label = text(note)
        .key("note")
        .font(p.k.ty.ui)
        .color(ink)
        .single_line()
        .truncate();
    row()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .center_y()
        .justify_end()
        .px(space::S1)
        .child(if note.is_empty() {
            label
        } else {
            label.help(note)
        })
}

fn button(tool: Tool, name: &str) -> IconButton {
    IconButton::new(icon(tool))
        .label(name)
        .help(name)
        .shortcut(tool.shortcut())
        .on_press(move |s: &mut Editor| s.pick(tool))
}

fn history(p: Paint, s: &Editor, redo: bool) -> El {
    let label = if redo { tr("Redo") } else { tr("Undo") };
    let stack = if redo { &s.redo_stack } else { &s.undo_stack };
    let mut button =
        IconButton::new(if redo { &REDO } else { &UNDO }).control_size(ControlSize::Regular);
    let disabled = if s.v11() {
        button = button.side(METRICS.row_h_compact);
        let draft = !redo
            && s.typing
                .as_ref()
                .is_some_and(|(_, value)| !value.trim().is_empty());
        (stack.is_empty() && !draft) || s.gesture.is_some() || s.image_drag.is_some()
    } else {
        stack.is_empty()
    };
    button
        .variant(IconButtonVariant::Ghost)
        .label(label)
        .help(label)
        .shortcut(if redo { "⇧⌘Z" } else { "⌘Z" })
        .disabled(disabled)
        .on_press(move |s: &mut Editor| apply_history(s, redo))
        .build(p.k)
        .key(if redo { "redo" } else { "undo" })
}

fn apply_history(s: &mut Editor, redo: bool) {
    if s.v11() {
        s.send = None;
        s.finish_fields();
    }
    if redo {
        s.redo();
    } else {
        s.undo();
    }
}

fn icon(tool: Tool) -> &'static Icon {
    match tool {
        Tool::Select => &SELECT,
        Tool::Pen => &PEN,
        Tool::Line => &LINE,
        Tool::Arrow => &ARROW_TOOL,
        Tool::Box => &BOX_TOOL,
        Tool::Highlight => &HIGHLIGHT,
        Tool::Spotlight => &SPOTLIGHT,
        Tool::Text => &TEXT_TOOL,
        Tool::Redact => &REDACT_TOOL,
        Tool::Crop => &CROP_TOOL,
    }
}

static SELECT: Icon = Icon {
    name: "hex-markup-select",
    view: 24.0,
    body: r#"<path d="M5 3l15 10-7 1-4 7Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>"#,
};
static LINE: Icon = Icon {
    name: "hex-markup-line",
    view: 24.0,
    body: r#"<path d="M5 19 19 5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"/>"#,
};
static HIGHLIGHT: Icon = Icon {
    name: "hex-markup-highlight",
    view: 24.0,
    body: r#"<path d="M5 13 15 3l6 6-10 10ZM6 14l-3 4 3 2 4-3M12 21h9" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round"/>"#,
};
static SPOTLIGHT: Icon = Icon {
    name: "hex-markup-spotlight",
    view: 24.0,
    body: r#"<path d="M2 4h20v16H2ZM6 8h12v8H6Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round"/>"#,
};

#[cfg(test)]
mod tests {
    use super::super::{Mark, tests::shot};
    use super::*;

    #[test]
    fn undoing_the_first_text_draft_keeps_it_for_redo() {
        let mut s = Editor::still(shot([100, 80], 1.0), [480.0, 640.0]);
        s.pick(Tool::Text);
        s.start_text([8.0, 8.0], None);
        s.typing.as_mut().unwrap().1 = "First".into();
        apply_history(&mut s, false);
        assert!(s.typing.is_none() && s.marks.is_empty());
        apply_history(&mut s, true);
        assert!(matches!(s.marks.as_slice(), [Mark::Ink(ink)] if ink.text == "First"));
    }

    #[test]
    fn legacy_undo_cancels_a_draft_without_creating_a_redo_step() {
        let mut s = Editor {
            v11_override: Some(false),
            ..Editor::default()
        };
        s.load(shot([100, 80], 1.0), [960.0, 640.0]);
        s.pick(Tool::Text);
        s.start_text([8.0, 8.0], None);
        s.typing.as_mut().unwrap().1 = "First".into();
        s.finish_typing();
        s.start_text([8.0, 36.0], None);
        s.typing.as_mut().unwrap().1 = "Draft".into();
        apply_history(&mut s, false);
        assert!(s.typing.is_none() && s.redo_stack.is_empty());
        assert!(matches!(s.marks.as_slice(), [Mark::Ink(ink)] if ink.text == "First"));
    }
}
