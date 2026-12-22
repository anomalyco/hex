use rune::{Align, Cursor, El, InputMode, Key, TextEdit, Tx, row, text, text_input};

use super::super::contract::{HudAction, HudSelection, HudSnapshot, MIN_SELECTION_SIDE};
use super::super::placement;
use super::super::setup::{SetupHost, SetupState, editable, metrics::*};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::{ellipsize, measure};
use crate::rune_ui::controls::Paint;

pub(super) fn prompt(w: f32, h: f32, scale: f32) -> El {
    let p = Paint::new(false, scale);
    let copy = tr("Drag to select an area to record");
    let width = (measure(copy, p.strong()).ceil() + 2.0 * PROMPT_INSET).min(w);
    let mut pill = row()
        .key("hud-prompt")
        .absolute((w - width) * 0.5, (h - SOURCE_H) * 0.5)
        .size(width, SOURCE_H)
        .center()
        .radius(SOURCE_H * 0.5)
        .fill(p.k.c.bg_base)
        .role("status")
        .label(copy)
        .description(tr("Press Space to select the full screen or Esc to cancel"))
        .child(text(copy).font(p.strong()).color(p.text()).a11y_hidden());
    for shadow in &p.k.elevation.overlay {
        pill = pill.box_shadow(*shadow);
    }
    pill
}

pub(super) fn hint(p: Paint, visible: [f32; 4], crop: bool, avoid: Option<[f32; 4]>) -> Option<El> {
    let copy = if crop {
        tr("Drag a new area · Esc to restore")
    } else {
        tr("Edit the size above · Drag to reposition")
    };
    let [vx, vy, vw, vh] = visible;
    let width =
        (measure(copy, p.meta()).ceil() + 18.0).min((vw - 2.0 * placement::MARGIN).max(0.0));
    if vh < placement::HINT_H || width <= 18.0 {
        return None;
    }
    let x = vx + (vw - width) * 0.5;
    let bottom_y = (vy + vh - placement::MARGIN - placement::HINT_H).max(vy);
    let hits = |y: f32| {
        avoid.is_some_and(|panel| {
            placement::overlaps_padded(
                [x, y, width, placement::HINT_H],
                panel,
                placement::HINT_CLEARANCE,
            )
        })
    };
    let y = if !hits(bottom_y) {
        bottom_y
    } else if crop {
        // Keep the crop instruction visible when the panel sits at the bottom.
        let top_y = (vy + placement::MARGIN).min((vy + vh - placement::HINT_H).max(vy));
        if hits(top_y) {
            return None;
        }
        top_y
    } else {
        return None;
    };
    let mut tag = row()
        .key("hud-hint")
        .absolute(x, y)
        .size(width, placement::HINT_H)
        .center()
        .radius(TAG_RADIUS)
        .fill(p.k.c.bg_base)
        .role("status")
        .label(copy)
        .child(
            text(ellipsize(copy, p.meta(), width - 18.0))
                .font(p.meta())
                .color(p.text())
                .a11y_hidden(),
        );
    for shadow in &p.k.elevation.overlay {
        tag = tag.box_shadow(*shadow);
    }
    Some(tag)
}

pub(in super::super) fn position(
    [x, y, w, _]: [f32; 4],
    tag_width: f32,
    display_width: f32,
) -> [f32; 2] {
    let left = (x + TAG_INSET)
        .min(display_width - tag_width - 6.0)
        .max(0.0);
    let above = w < tag_width + 2.0 * TAG_INSET && y >= 44.0;
    [
        left,
        (if above {
            y - TAG_INSET - TAG_H
        } else {
            y + TAG_INSET
        })
        .max(0.0),
    ]
}

struct TagMetrics {
    coords: String,
    fixed: f32,
    prefix_w: f32,
    at: [f32; 2],
}

fn tag_metrics(p: Paint, hud: &HudSnapshot, frame: [f32; 4]) -> TagMetrics {
    let style = p.tabular(p.meta());
    let [x, y, ..] = frame;
    let prefix = hud
        .selection
        .window
        .as_ref()
        .filter(|win| !win.label.is_empty())
        .map(|win| format!("{} · ", win.label))
        .unwrap_or_default();
    let coords = format!("{prefix}{x:.0}, {y:.0} ·");
    let display_width = hud.selection.display.frame[2];
    let fixed = 9.0 + 2.0 * FIELD_W + 3.0 * FIELD_GAP + measure("×", style).ceil() + 6.0;
    let prefix_w = measure(&coords, style)
        .ceil()
        .min((display_width - fixed - 12.0).max(0.0));
    let [left, top] = position(frame, fixed + prefix_w, display_width);
    TagMetrics {
        coords,
        fixed,
        prefix_w,
        at: [left, top],
    }
}

/// Display-local bounds of the rendered dimension tag when it sits above `frame`.
/// Matches `view` by honoring the frozen edit layout and returning `None` while
/// waiting for a new crop drag.
pub(in super::super) fn external_tag(
    p: Paint,
    hud: &HudSnapshot,
    state: &SetupState,
    frame: [f32; 4],
) -> Option<[f32; 4]> {
    if state.crop {
        return None;
    }
    let metrics = tag_metrics(p, hud, frame);
    let [left, top, prefix_w] = state.editing.map_or(
        [metrics.at[0], metrics.at[1], metrics.prefix_w],
        |(_, frozen)| frozen,
    );
    (top < frame[1]).then_some([left, top, metrics.fixed + prefix_w, TAG_H])
}

pub(super) fn view<S: SetupHost>(
    p: Paint,
    host: &S,
    frame: [f32; 4],
    dragging: bool,
) -> (El, f32, bool) {
    let hud = host.snapshot();
    let state = host.setup();
    let style = p.tabular(p.meta());
    let [_, y, w, h] = frame;
    let metrics = tag_metrics(p, hud, frame);
    let layout = state.editing.map_or(
        [metrics.at[0], metrics.at[1], metrics.prefix_w],
        |(_, frozen)| frozen,
    );
    let [left, top, prefix_w] = layout;
    let tag_width = metrics.fixed + prefix_w;
    let mut tag = row()
        .key("hud-readout")
        .absolute(left, top)
        .size(tag_width, TAG_H)
        .radius(TAG_RADIUS)
        .fill(p.k.c.bg_base)
        .center_y()
        .pl(9.0)
        .gap(FIELD_GAP)
        .cursor(Cursor::Default)
        .hit()
        .on_background_press(|_: &mut S, tx: &mut Tx| tx.blur())
        .child(
            text(ellipsize(&metrics.coords, style, prefix_w))
                .w(prefix_w)
                .font(style)
                .color(p.muted()),
        )
        .child(field::<S>(p, host, 0, layout, dragging.then_some(w)))
        .child(text("×").font(style).color(p.text()).a11y_hidden())
        .child(field::<S>(p, host, 1, layout, dragging.then_some(h)));
    for shadow in &p.k.elevation.overlay {
        tag = tag.box_shadow(*shadow);
    }
    (tag, tag_width, top < y)
}

fn field<S: SetupHost>(
    p: Paint,
    host: &S,
    index: usize,
    layout: [f32; 3],
    preview: Option<f32>,
) -> El {
    let (key, label) = if index == 0 {
        ("hud-width", tr("Width"))
    } else {
        ("hud-height", tr("Height"))
    };
    let style = p.tabular(p.meta());
    if let Some(value) = preview {
        return text(format!("{value:.0}"))
            .key(key)
            .font(style)
            .align(Align::Center)
            .w(FIELD_W)
            .color(p.text());
    }
    // The kit's standard input insets leave less than four digits here.
    // Use its underlying single-line Rune editor, with the tag as the shell.
    let edit = &host.setup().fields[index];
    let mut input = text_input(edit, style)
        .key(key)
        .label(label)
        .single_line()
        .input_mode(InputMode::Numeric)
        .select_all_on_focus(true)
        .size(FIELD_W, FIELD_H)
        .align(Align::Center)
        .align_y(Align::Center)
        .radius(p.k.radius.sm)
        .color(p.text())
        .caret(p.text(), p.k.selection())
        .cursor(Cursor::Text)
        .hover_fill(p.k.c.layer_02)
        .focus_ring(1.0, 0.0, p.muted())
        .disabled(!editable(host.snapshot()))
        .on_edit(move |s: &mut S| &mut s.setup_mut().fields[index])
        .on_focus_change(move |s: &mut S, focused, _| {
            let frame = s.snapshot().selection.frame;
            let state = s.setup_mut();
            if focused {
                state.tooltip.hide();
                state.editing = Some((index, layout));
            } else {
                if state.editing.is_some_and(|(i, _)| i == index) {
                    state.editing = None;
                }
                state.restore_field(index, frame);
            }
        })
        .on_input_change(move |s: &mut S, tx| {
            let Some(value) = digits(&mut s.setup_mut().fields[index]) else {
                return;
            };
            s.setup_mut().crop = false;
            let action = dimension(&s.snapshot().selection, index, value);
            s.dispatch(action, tx);
        })
        .on_input_key(|_: &mut S, event, tx| {
            if matches!(event.key, Key::Escape | Key::Enter) {
                tx.blur();
                return true;
            }
            false
        })
        .on_submit(|_: &mut S, tx: &mut Tx| tx.blur());
    if edit.focused {
        input = input.fill(p.k.c.layer_02);
    }
    input
}

pub(in super::super) fn digits(edit: &mut TextEdit) -> Option<f32> {
    let filtered: String = edit
        .text
        .chars()
        .filter(char::is_ascii_digit)
        .take(4)
        .collect();
    if filtered != edit.text {
        let offset = |n| {
            edit.text
                .as_bytes()
                .iter()
                .take(n)
                .filter(|b| b.is_ascii_digit())
                .count()
                .min(4)
        };
        let selection = (offset(edit.anchor), offset(edit.focus));
        edit.replace_text(filtered);
        edit.set_selection(selection.0, selection.1);
    }
    edit.text.parse().ok()
}

pub(in super::super) fn dimension(selection: &HudSelection, index: usize, value: f32) -> HudAction {
    let mut next = selection.frame;
    let bounds = selection.display.frame;
    next[index + 2] = value;
    for axis in 0..2 {
        let end = bounds[axis] + bounds[axis + 2];
        next[axis] = next[axis].clamp(bounds[axis], (end - MIN_SELECTION_SIDE).max(bounds[axis]));
        next[axis + 2] = next[axis + 2].clamp(
            MIN_SELECTION_SIDE,
            (end - next[axis]).max(MIN_SELECTION_SIDE),
        );
    }
    // A partially off-screen window can also require an origin change.
    if next[..2] != selection.frame[..2] {
        HudAction::Area(next)
    } else {
        HudAction::Dimension {
            width: next[2],
            height: next[3],
        }
    }
}
