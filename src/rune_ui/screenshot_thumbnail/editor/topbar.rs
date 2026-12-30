//! Drawing tools and history. Recording controls never enter this row.

use rune::{Color, El, Icon, Tx, el, row, text, tok::space};
use rune_kit::{Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, Kit};

use super::{Editor, LEGACY_TOOLS, OPTIONS_H, PAD, Rect, TOOLS_H, Tool, toolbar};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::{self, CHIP_H, CHIP_PX};
use crate::rune_ui::controls::{METRICS, Paint};
use crate::rune_ui::icons::{
    ARROW_TOOL, BOX_TOOL, CROP_TOOL, PEN, REDACT_TOOL, REDO, TEXT_TOOL, UNDO,
};

const CLUSTER_DIVIDERS: usize = 3;
const GROUP_DIVIDER_W: f32 = space::S2;
const DIVIDER_H: f32 = METRICS.icon;
pub(super) const TOOLS_W: f32 =
    Tool::ALL.len() as f32 * METRICS.row_h_compact + CLUSTER_DIVIDERS as f32 * GROUP_DIVIDER_W;
const DIVIDER_W: f32 = 2.0 * space::S2;

/// The width of the tools `s` offers: Step's button joins them with its Lab.
fn tools_width(s: &Editor) -> f32 {
    TOOLS_W + extra_width(s)
}

/// What Step's button adds to the row, so the panel can grow by as much.
pub(super) fn extra_width(s: &Editor) -> f32 {
    if s.steps() {
        METRICS.row_h_compact
    } else {
        0.0
    }
}

pub(super) const ACTION_GAP: f32 = space::S1;
/// Clearance kept between OS window controls (macOS traffic lights or
/// Windows/Linux caption buttons) and row 1 topbar controls.
pub(super) const CHROME_GAP: f32 = space::S3;
const SEP_W: f32 = 1.0;
/// The flexible status label's minimum width plus its gap to the first action.
const STATUS_MIN_GAP: f32 = 2.0 * space::S1 + ACTION_GAP;

/// Row 1 horizontal insets `(left, right)` from the panel's outer edges,
/// clearing any leading or trailing OS window controls by [`CHROME_GAP`]
/// (12 pt, exceeding Rune's 4 pt traffic-light clearance invariant).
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
/// Row 1 sits at `y = 0` with height `TOOLS_H` in v11 and recording trim, or
/// `y = PAD` with height `CHIP_H` in legacy still mode, clearing
/// `insets.leading` on the left and `insets.trailing` on the right via
/// [`bar_edges`]. The v11 still editor is always a single row: right-side
/// actions progressively overflow into `⋯`.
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
    pub show_history: bool,
    pub show_narrate: bool,
    pub compact_copy: bool,
}

pub(super) fn narrate(s: &Editor) -> bool {
    cfg!(target_os = "macos") && s.clip.is_none() && crate::app_settings::capture_on_now()
}

fn chip_width(label: &str) -> f32 {
    surface::measure(label, surface::medium()).ceil() + 2.0 * CHIP_PX
}

fn right_width(
    failed: bool,
    history: bool,
    narrate: bool,
    compact_copy: bool,
    copy_width: f32,
) -> f32 {
    let row_h = METRICS.row_h_compact;
    let mut widths = Vec::new();
    if failed {
        widths.push(chip_width(tr("Retry")));
    }
    if history {
        widths.push(2.0 * row_h);
        widths.push(SEP_W);
    }
    if narrate {
        widths.push(row_h);
    }
    widths.push(row_h);
    widths.push(if compact_copy { row_h } else { copy_width });
    widths.push(row_h);
    let sum: f32 = widths.iter().sum();
    sum + (widths.len().saturating_sub(1)) as f32 * ACTION_GAP
}

/// Measure the same localized labels and padding used by the native buttons.
/// `panel_w` is the panel's full outer width in points; all returned rects use
/// panel coordinates (`x = 0` at the panel's left edge).
pub(super) fn rows(s: &Editor, panel_w: f32, insets: rune::ChromeInsets) -> Rows {
    let (left, right) = bar_edges(insets);
    let row1_w = (panel_w - left - right).max(1.0);
    if !s.v11() {
        let (bar_top, bar_h) = if s.clip.is_some() {
            (0.0, TOOLS_H)
        } else {
            (PAD, CHIP_H)
        };
        return Rows {
            height: bar_h,
            left,
            right,
            options: [PAD, PAD, 0.0, 0.0],
            actions: [left, bar_top, row1_w, bar_h],
            show_history: false,
            show_narrate: false,
            compact_copy: false,
        };
    }
    let copy_width = chip_width(tr("Copy"));
    let retry = s.failed.is_some();
    let can_narrate = narrate(s);
    let full_right_w = right_width(retry, true, can_narrate, false, copy_width);
    let no_narrate_w = right_width(retry, true, false, false, copy_width);
    let minimal_w = right_width(retry, false, false, false, copy_width);
    let budget_opt = toolbar::max_options_width(s.format.paint());
    let avail_right = row1_w - tools_width(s) - DIVIDER_W - budget_opt - STATUS_MIN_GAP;
    let (show_history, show_narrate, compact_copy) = if avail_right >= full_right_w {
        (true, can_narrate, false)
    } else if avail_right >= no_narrate_w {
        (true, false, false)
    } else if avail_right >= minimal_w {
        (false, false, false)
    } else {
        (false, false, true)
    };
    let right_w = right_width(retry, show_history, show_narrate, compact_copy, copy_width);
    let opt_x = left + tools_width(s) + DIVIDER_W;
    let width = toolbar::options_width(s);
    let opt_avail = (panel_w - right - right_w - opt_x - STATUS_MIN_GAP).max(0.0);
    let options = if width > 0.0 {
        [
            opt_x,
            (TOOLS_H - OPTIONS_H) * 0.5,
            width.min(opt_avail),
            OPTIONS_H,
        ]
    } else {
        [opt_x, 0.0, 0.0, 0.0]
    };
    let actions_x = opt_x + options[2];
    Rows {
        height: TOOLS_H,
        left,
        right,
        options,
        actions: [
            actions_x,
            0.0,
            (panel_w - right - actions_x).max(0.0),
            TOOLS_H,
        ],
        show_history,
        show_narrate,
        compact_copy,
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

fn starts_cluster(tool: Tool) -> bool {
    matches!(tool, Tool::Pen | Tool::Highlight | Tool::Crop)
}

fn vertical_rule(p: Paint, width: f32, height: f32) -> El {
    row()
        .size(width, height)
        .center()
        .a11y_hidden()
        .child(el().size(p.hair, DIVIDER_H).fill(p.k.c.border_muted))
}

pub(super) fn tools(p: Paint, s: &Editor, inner: f32, inline: bool) -> El {
    let tools_w = tools_width(s);
    let mut group = row()
        .key("markup-tools")
        .center_y()
        .size(tools_w.min(inner), TOOLS_H);
    for &tool in s.tools() {
        if starts_cluster(tool) {
            group = group.child(vertical_rule(p, GROUP_DIVIDER_W, TOOLS_H));
        }
        let selected = s.tool == tool;
        let mut btn = button(tool, tr(tool.name()))
            .variant(IconButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .side(METRICS.row_h_compact)
            .pressed(selected)
            .build(p.k)
            .radius(p.k.radius.lg)
            .key(format!("tool-{}", tool.shortcut()));
        if selected {
            btn = btn.fill(p.k.c.pressed).border(p.hair, p.k.c.border_base);
        }
        group = group.child(btn);
    }
    if inline {
        group = group.child(
            el().absolute(tools_w + DIVIDER_W * 0.5, (TOOLS_H - DIVIDER_H) * 0.5)
                .size(p.hair, DIVIDER_H)
                .fill(p.k.c.border_muted)
                .a11y_hidden(),
        );
    }
    if inner < tools_w {
        group.scroll_x()
    } else {
        group
    }
}

pub(super) fn divider(p: Paint) -> El {
    vertical_rule(p, SEP_W, DIVIDER_H)
}

pub(super) fn copy_button(k: &Kit, compact: bool, label: String) -> El {
    let ink = k.c.bg_base;
    let el = if compact {
        IconButton::from_el(
            rune::icon(&rune_theme_opencode::icons::OUTLINE_COPY, METRICS.icon).color(ink),
        )
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .side(METRICS.row_h_compact)
        .label(tr("Copy"))
        .help(tr("Copy"))
        .on_press(|s: &mut Editor, tx: &mut Tx| s.deliver(super::Out::Copy, tx))
        .build(k)
        .key("copy")
    } else {
        let shown = label.clone();
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .label_with(move |font, _| text(shown).font(font).color(ink).single_line())
            .on_press(|s: &mut Editor, tx: &mut Tx| s.deliver(super::Out::Copy, tx))
            .build(k)
            .h(METRICS.row_h_compact)
    };
    el.radius(k.radius.lg)
        .fill(k.c.text_base)
        .hover(Color::TRANSPARENT)
        .press(Color::TRANSPARENT)
        .hover_fill(k.alpha(k.c.text_base, 0.88))
        .press_brightness(0.87)
}

pub(super) fn history_group(p: Paint, s: &Editor) -> El {
    row()
        .key("markup-history")
        .h(TOOLS_H)
        .center_y()
        .child(history(p, s, false))
        .child(history(p, s, true))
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

pub(super) fn can_undo(s: &Editor) -> bool {
    let draft = s
        .typing
        .as_ref()
        .is_some_and(|(_, value)| !value.trim().is_empty());
    (!s.undo_stack.is_empty() || draft) && s.gesture.is_none() && s.image_drag.is_none()
}

pub(super) fn can_redo(s: &Editor) -> bool {
    !s.redo_stack.is_empty() && s.gesture.is_none() && s.image_drag.is_none()
}

fn history_variant(v11: bool) -> IconButtonVariant {
    if v11 {
        IconButtonVariant::GhostMuted
    } else {
        IconButtonVariant::Ghost
    }
}

fn history(p: Paint, s: &Editor, redo: bool) -> El {
    let label = if redo { tr("Redo") } else { tr("Undo") };
    let stack = if redo { &s.redo_stack } else { &s.undo_stack };
    let v11 = s.v11();
    let mut button = IconButton::new(if redo { &REDO } else { &UNDO })
        .control_size(ControlSize::Regular)
        .variant(history_variant(v11));
    let disabled = if v11 {
        button = button.side(METRICS.row_h_compact);
        if redo { !can_redo(s) } else { !can_undo(s) }
    } else {
        stack.is_empty()
    };
    let built = button
        .label(label)
        .help(label)
        .shortcut(if redo { "⇧⌘Z" } else { "⌘Z" })
        .disabled(disabled)
        .on_press(move |s: &mut Editor| apply_history(s, redo))
        .build(p.k)
        .key(if redo { "redo" } else { "undo" });
    if v11 {
        built.radius(p.k.radius.lg)
    } else {
        built
    }
}

pub(super) fn apply_history(s: &mut Editor, redo: bool) {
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
        Tool::Step => &STEP,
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
static STEP: Icon = Icon {
    name: "hex-markup-step",
    view: 24.0,
    body: r#"<circle cx="12" cy="12" r="9" fill="none" stroke="currentColor" stroke-width="1.75"/><path d="M10 9.5 12.5 8v8" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round"/>"#,
};
pub(super) static SEND_ICON: Icon = Icon {
    name: "hex-markup-send",
    view: 24.0,
    body: r#"<path d="M21 3 10 14M21 3l-6.5 18-3.5-7-7-3.5Z" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round"/>"#,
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
    fn v11_undo_and_redo_are_mutually_muted_in_legacy_keeps_ghost() {
        assert_eq!(history_variant(true), IconButtonVariant::GhostMuted);
        assert_eq!(history_variant(false), IconButtonVariant::Ghost);
    }

    #[test]
    fn rows_stay_single_row_and_right_side_visibility_is_tool_invariant() {
        let mut s = Editor::still(shot([100, 80], 1.0), [1440.0, 900.0]);
        for panel_w in [560.0, 680.0, 820.0, 1120.0, 1440.0] {
            let mut flags = None;
            for tool in Tool::ALL {
                s.pick(tool);
                let rows = rows(&s, panel_w, rune::ChromeInsets::default());
                assert_eq!(rows.height, TOOLS_H, "{panel_w} {tool:?}");
                let current = (rows.show_history, rows.show_narrate, rows.compact_copy);
                assert_eq!(*flags.get_or_insert(current), current, "{panel_w} {tool:?}");
                assert!(rows.options[0] >= PAD - 0.5);
                assert!(rows.options[0] + rows.options[2] <= panel_w - PAD + 0.5);
                assert_eq!(rows.actions[0], rows.options[0] + rows.options[2]);
                assert_eq!(rows.actions[1], 0.0);
                assert_eq!(rows.actions[3], TOOLS_H);
                assert!((rows.actions[0] + rows.actions[2] - (panel_w - PAD)).abs() <= 0.5);
            }
        }
        s.pick(Tool::Highlight);
        assert!(rows(&s, 560.0, rune::ChromeInsets::default()).compact_copy);
        assert!(!rows(&s, 560.0, rune::ChromeInsets::default()).show_history);
        let wide = rows(&s, 1120.0, rune::ChromeInsets::default());
        assert!(wide.show_history && !wide.compact_copy);
    }

    #[test]
    fn rows_clear_macos_traffic_lights_on_row1_and_keep_single_row() {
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

        // Narrow panels keep a single row; right-side actions overflow to More
        // and options clamp inside the row.
        let narrow = rows(&s, 560.0, mac);
        assert_eq!(narrow.height, TOOLS_H);
        assert_eq!(narrow.options[0], narrow.left + TOOLS_W + DIVIDER_W);
        assert_eq!(narrow.options[1], (TOOLS_H - OPTIONS_H) * 0.5);
        assert_eq!(narrow.actions[1], 0.0);
        assert!(narrow.actions[0] >= narrow.options[0]);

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
        assert_eq!(
            Tool::ALL.into_iter().filter(|&t| starts_cluster(t)).count(),
            CLUSTER_DIVIDERS
        );
    }
}
