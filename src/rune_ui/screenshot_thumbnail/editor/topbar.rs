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
/// Clearance kept between OS window controls (macOS traffic lights or
/// Windows/Linux caption buttons) and row 1 topbar controls.
pub(super) const CHROME_GAP: f32 = space::S2;

/// Row 1 horizontal insets `(left, right)` from the panel's outer edges,
/// clearing any leading or trailing OS window controls by [`CHROME_GAP`]
/// (8 pt, exceeding Rune's 4 pt traffic-light clearance invariant).
pub(super) fn bar_edges(insets: rune::ChromeInsets) -> (f32, f32) {
    let left = if insets.leading > 0.0 {
        insets.leading + CHROME_GAP
    } else {
        PAD
    };
    let right = if insets.trailing > 0.0 {
        insets.trailing + CHROME_GAP
    } else {
        PAD
    };
    (left, right)
}

/// Measured still-editor topbar layout in panel coordinates (`x = 0` at the
/// panel's left edge, `y = 0` at the panel's top edge).
///
/// Row 1 (`y = PAD`, height `TOOLS_H`) clears `insets.leading` on the left and
/// `insets.trailing` on the right via [`bar_edges`]. Wrapped rows
/// (`y >= PAD + TOOLS_H`, i.e. `y >= 40`) sit below the macOS traffic-light
/// band (`17 + 14 + 4 = 35 <= 40`) and align to `PAD` so narrow windows keep
/// full horizontal room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rows {
    pub height: f32,
    /// Panel-relative left edge of row 1 (`PAD` when `insets.leading == 0`).
    pub left: f32,
    /// Right margin of row 1 from the panel's right edge (`PAD` when `insets.trailing == 0`).
    pub right: f32,
    /// Options strip rect `[x, y, w, h]` in panel coordinates.
    pub options: Rect,
    /// Actions row rect `[x, y, w, h]` in panel coordinates.
    pub actions: Rect,
    pub history_above: bool,
    pub extras_above: bool,
}

pub(super) fn narrate(s: &Editor) -> bool {
    cfg!(target_os = "macos") && s.clip.is_none() && crate::app_settings::capture_on_now()
}

/// Measure the same localized labels and padding used by the native buttons.
/// `panel_w` is the panel's full outer width in points; all returned rects use
/// panel coordinates (`x = 0` at the panel's left edge).
/// Wrap delivery actions first, then history, then options as a last resort.
pub(super) fn rows(s: &Editor, panel_w: f32, insets: rune::ChromeInsets) -> Rows {
    let (left, right) = bar_edges(insets);
    let row1_w = (panel_w - left - right).max(1.0);
    if !s.v11() {
        return Rows {
            height: CHIP_H,
            left,
            right,
            options: [PAD, PAD, 0.0, 0.0],
            actions: [left, PAD, row1_w, CHIP_H],
            history_above: false,
            extras_above: false,
        };
    }
    let inner = (panel_w - 2.0 * PAD).max(1.0);
    let label = |name| surface::measure(tr(name), surface::medium()).ceil() + 2.0 * CHIP_PX;
    let history = 2.0 * METRICS.row_h_compact + label("Clear");
    // Native OS window controls own closing; only Copy, Send to…, and More stay here.
    let actions = label("Copy") + label("Send to…") + METRICS.row_h_compact + 2.0 * ACTION_GAP;
    let mut extras = 0.0;
    if narrate(s) {
        extras += label("Narrate") + ACTION_GAP;
    }
    if s.failed.is_some() {
        extras += label("Retry") + ACTION_GAP;
    }
    let width = toolbar::options_width(s);
    let inline = width > 0.0 && TOOLS_W + DIVIDER_W + width <= row1_w;
    let wrapped = width > 0.0 && !inline;
    // Row 2 starts at `PAD + TOOLS_H` (40 pt), below macOS traffic lights.
    // If trailing caption buttons extend deeper than row 1, clear them on row 2 too.
    let row2_right = if insets.trailing > 0.0 && insets.height > PAD + TOOLS_H {
        right
    } else {
        PAD
    };
    let row2_w = (panel_w - PAD - row2_right).max(1.0);
    let used_row1 = if inline {
        TOOLS_W + DIVIDER_W + width
    } else {
        TOOLS_W
    };
    let options = if inline {
        [
            left + TOOLS_W + DIVIDER_W,
            PAD + (TOOLS_H - OPTIONS_H) * 0.5,
            width.min(row1_w),
            OPTIONS_H,
        ]
    } else if wrapped {
        [
            PAD,
            PAD + TOOLS_H + (TOOLS_H - OPTIONS_H) * 0.5,
            width.min(row2_w),
            OPTIONS_H,
        ]
    } else {
        [PAD, PAD, 0.0, 0.0]
    };
    // The flexible status label has horizontal padding even when empty.
    let gap = 2.0 * space::S1 + 2.0 * ACTION_GAP;
    let single = !wrapped && used_row1 + gap + history + extras + actions <= row1_w;
    let history_above = !single && used_row1 + gap + history <= row1_w;
    let extras_above = wrapped
        && width + actions + gap + extras > row2_w
        && used_row1 + gap + history + extras <= row1_w;
    let needed = actions
        + gap
        + if history_above { 0.0 } else { history }
        + if extras_above { 0.0 } else { extras };
    let (actions_rect, line) = if single {
        (
            [
                left + used_row1,
                PAD,
                (row1_w - used_row1).max(0.0),
                TOOLS_H,
            ],
            0.0,
        )
    } else if wrapped && width + needed <= row2_w {
        (
            [
                PAD + width,
                PAD + TOOLS_H,
                (row2_w - width).max(0.0),
                TOOLS_H,
            ],
            1.0,
        )
    } else if wrapped {
        ([PAD, PAD + 2.0 * TOOLS_H, inner, TOOLS_H], 2.0)
    } else {
        ([PAD, PAD + TOOLS_H, row2_w, TOOLS_H], 1.0)
    };
    Rows {
        height: (line + 1.0) * TOOLS_H,
        left,
        right,
        options,
        actions: actions_rect,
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

    #[test]
    fn bar_edges_reserve_chrome_gap_only_where_insets_are_present() {
        assert_eq!(bar_edges(rune::ChromeInsets::default()), (PAD, PAD));

        let mut mac = rune::ChromeInsets::default();
        mac.leading = 78.0;
        assert_eq!(bar_edges(mac), (78.0 + CHROME_GAP, PAD));

        let mut win = rune::ChromeInsets::default();
        win.trailing = 138.0;
        assert_eq!(bar_edges(win), (PAD, 138.0 + CHROME_GAP));

        let mut both = rune::ChromeInsets::default();
        both.leading = 78.0;
        both.trailing = 138.0;
        assert_eq!(bar_edges(both), (78.0 + CHROME_GAP, 138.0 + CHROME_GAP));
    }

    #[test]
    fn rows_clear_macos_traffic_lights_on_row1_and_align_wrapped_row2_to_pad() {
        let mut s = Editor::still(shot([100, 80], 1.0), [1440.0, 900.0]);
        s.pick(Tool::Highlight);

        let mut mac = rune::ChromeInsets::default();
        mac.leading = 78.0;
        mac.height = 40.0;

        let wide = rows(&s, 1280.0, mac);
        assert_eq!(wide.left, 78.0 + CHROME_GAP);
        assert_eq!(wide.right, PAD);
        assert_eq!(wide.height, TOOLS_H);
        assert_eq!(wide.options[0], wide.left + TOOLS_W + DIVIDER_W);
        assert_eq!(wide.actions[0], wide.options[0] + wide.options[2]);
        assert!((wide.actions[0] + wide.actions[2] - (1280.0 - PAD)).abs() < 0.5);

        // Narrow enough that options wrap to row 2 (y >= PAD + TOOLS_H = 40),
        // which sits below the traffic-light band and aligns to PAD.
        let narrow = rows(&s, 560.0, mac);
        assert!(narrow.height >= 2.0 * TOOLS_H);
        assert_eq!(narrow.options[0], PAD);
        assert!(narrow.options[1] >= PAD + TOOLS_H);
        assert!(narrow.actions[1] >= PAD + TOOLS_H);

        // Trailing caption buttons leave room at the right edge of row 1.
        let mut win = rune::ChromeInsets::default();
        win.trailing = 138.0;
        win.height = 40.0;
        let win_wide = rows(&s, 1280.0, win);
        assert_eq!(win_wide.left, PAD);
        assert_eq!(win_wide.right, 138.0 + CHROME_GAP);
        assert_eq!(win_wide.height, TOOLS_H);
        assert!(
            (win_wide.actions[0] + win_wide.actions[2] - (1280.0 - win_wide.right)).abs() < 0.5
        );

        // Legacy mode also clears leading and trailing insets on row 1.
        s.v11_override = Some(false);
        let legacy_mac = rows(&s, 640.0, mac);
        assert_eq!(legacy_mac.actions[0], 78.0 + CHROME_GAP);
        assert_eq!(legacy_mac.actions[2], 640.0 - (78.0 + CHROME_GAP) - PAD);
    }
}
