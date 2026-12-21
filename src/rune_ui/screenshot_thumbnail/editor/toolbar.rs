//! Contextual controls for the current annotation or drawing defaults.

mod picker;
mod preview;
mod slider;

use std::cell::Cell;

use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Switch, TextInput};
use rune_theme_opencode::icons::{CHECK, CHEVRON_DOWN, COMMENT as COMMENT_ICON};

use super::marks::Tool;
use super::style::{HIGHLIGHTERS, Redaction, Style, parse_hex};
use super::{Editor, Layout, PAD};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::surface::{self, CHIP_PX};
use crate::rune_ui::controls::Paint;
use picker::Picker;

const HEX: &str = "annotation-hex";
const APPLY: &str = "annotation-apply";
const COMMENT: &str = "annotation-comment";
const COMMENT_SWITCH: &str = "annotation-comment-switch";
const CROP_RESET: &str = "crop-reset";
const CROP_DONE: &str = "crop-done";
const MENU_WIDTH: f32 = 180.0;
const ITEM_HEIGHT: f32 = 26.0;
const CUSTOM_HEIGHT: f32 = 30.0;
const SWATCH_WIDTH: f32 = 26.0;
const GAP: f32 = 4.0;
const TOGGLE_ICON: f32 = 16.0;
const TOGGLE_SWITCH: f32 = 24.0;
const TOGGLE_GAP: f32 = 4.0;
const TOGGLE_PAD: f32 = 8.0;

#[derive(Default)]
pub(crate) struct Format {
    paint: Cell<Option<Paint>>,
    open: Option<Picker>,
    // Window coordinates include any horizontal scrolling of the options row.
    triggers: std::collections::HashMap<Picker, [f32; 4]>,
    focused_swatch: Option<usize>,
    hex: TextEdit,
}

impl Format {
    /// Set by the panel view from its current window appearance and scale.
    pub(super) fn set_paint(&self, paint: Paint) {
        self.paint.set(Some(paint));
    }

    fn paint(&self) -> Paint {
        self.paint.get().unwrap_or_else(|| Paint::new(false, 1.0))
    }
}

fn item_key(index: usize) -> String {
    format!("annotation-choice-{index}")
}

impl Editor {
    pub(super) fn close_format(&mut self) {
        self.format.open = None;
    }

    fn toggle_picker(&mut self, picker: Picker, tx: &mut Tx) {
        self.keys();
        if self.format.open == Some(picker) {
            self.close_format();
            return;
        }
        self.close_note(true);
        self.send = None;
        let style = self.active_style();
        if picker == Picker::Color {
            self.format.hex = TextEdit::new(picker::hex(style.color));
        }
        self.format.open = Some(picker);
        let index = picker.choices(style).iter().position(|v| *v == style);
        if let Some(index) = index {
            tx.focus_when_shown(item_key(index), tx.by_keys());
            tx.scroll_into_view(item_key(index));
        } else if picker == Picker::Color {
            tx.focus_when_shown_in(HEX, "input", tx.by_keys());
        } else {
            tx.focus_when_shown(item_key(0), tx.by_keys());
        }
    }

    fn dismiss_picker(&mut self, picker: Picker, tx: &mut Tx) {
        self.close_format();
        if self.typing.is_some() {
            tx.focus("screenshot-annotation-text", false);
        } else {
            tx.return_focus(picker.key(), tx.by_keys());
        }
    }

    fn apply_hex(&mut self, tx: &mut Tx) {
        if let Some(color) = parse_hex(&self.format.hex.text) {
            self.set_style(Style {
                color,
                ..self.active_style()
            });
            self.dismiss_picker(Picker::Color, tx);
        } else {
            tx.focus_in(HEX, "input", true);
        }
    }

    pub(super) fn format_key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(picker) = self.format.open else {
            return false;
        };
        if crop_options(self)
            || !picker::controls(self.active_tool(), self.active_style()).contains(&picker)
        {
            self.close_format();
            return false;
        }
        if key.key == Key::Escape {
            self.dismiss_picker(picker, tx);
            return true;
        }
        let hex = tx.focus_within(HEX);
        let apply = tx.focus_within(APPLY);
        if hex && !matches!(key.key, Key::Tab | Key::Enter) {
            // The native editor handles insertion, selection and clipboard commands.
            return true;
        }
        let style = self.active_style();
        let items = picker.choices(style);
        let count = items.len();
        let total = if picker == Picker::Color {
            count + 1 + usize::from(parse_hex(&self.format.hex.text).is_some())
        } else {
            count
        };
        let i = if hex {
            count
        } else if apply {
            count + 1
        } else {
            (0..count)
                .find(|&i| tx.focus_within(&item_key(i)))
                .unwrap_or(0)
        };
        if key.key == Key::Enter || matches!(&key.key, Key::Text(t) if t == " ") {
            if let Some(&value) = items.get(i) {
                self.set_style(value);
                self.dismiss_picker(picker, tx);
            } else {
                self.apply_hex(tx);
            }
            return true;
        }
        let next = match &key.key {
            Key::Tab if key.mods.shift => (i + total - 1) % total,
            Key::Tab => (i + 1) % total,
            Key::Up => (i + count - 1) % count,
            Key::Down => (i + 1) % count,
            Key::Home => 0,
            Key::End => count - 1,
            _ => return true,
        };
        if next == count {
            tx.focus_in(HEX, "input", true);
        } else if next > count {
            tx.focus(APPLY, true);
        } else {
            tx.focus(item_key(next), true);
            tx.scroll_into_view(item_key(next));
        }
        true
    }
}

fn button(p: Paint, key: &str, name: &str) -> El {
    row()
        .key(key)
        .role("button")
        .label(name)
        .focusable(true)
        .focus_ring(2.0, -2.0, p.k.c.border_focus)
        .radius(p.k.radius.md)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .hit()
        .center()
}

fn swatch_width(width: f32) -> f32 {
    ((width - Picker::Opacity.width() - GAP) / HIGHLIGHTERS.len() as f32)
        .floor()
        .clamp(22.0, SWATCH_WIDTH)
}

fn crop_options(s: &Editor) -> bool {
    s.v11() && s.tool == Tool::Crop
}

fn crop_button_width(label: &str) -> f32 {
    surface::measure(label, surface::medium()).ceil() + 2.0 * CHIP_PX
}

fn crop_options_width() -> f32 {
    crop_button_width(tr("Reset")) + GAP + crop_button_width(tr("Done"))
}

fn toggle_width(p: Paint) -> f32 {
    2.0 * TOGGLE_PAD
        + TOGGLE_ICON
        + TOGGLE_GAP
        + surface::measure(tr("Comment on arrows"), p.meta()).ceil()
        + TOGGLE_GAP
        + TOGGLE_SWITCH
}

fn trigger_extent(tool: Tool, style: Style, p: Paint) -> f32 {
    let controls = picker::controls(tool, style);
    let swatches = if tool == Tool::Highlight {
        SWATCH_WIDTH * HIGHLIGHTERS.len() as f32 + GAP
    } else {
        0.0
    };
    let toggle = if tool == Tool::Arrow {
        GAP + toggle_width(p)
    } else {
        0.0
    };
    swatches
        + controls.iter().map(|picker| picker.width()).sum::<f32>()
        + controls.len().saturating_sub(1) as f32 * GAP
        + toggle
}

/// Unscrolled horizontal bounds relative to the options row.
fn triggers(
    tool: Tool,
    style: Style,
    width: f32,
    p: Paint,
) -> impl Iterator<Item = (Picker, f32, f32)> {
    let start = if tool == Tool::Highlight {
        swatch_width(width) * HIGHLIGHTERS.len() as f32 + GAP
    } else {
        0.0
    };
    picker::controls(tool, style)
        .iter()
        .scan(start, move |x, &picker| {
            let mut w = picker.width();
            if picker == Picker::Text {
                w = (w - (trigger_extent(tool, style, p) - width).max(0.0)).max(120.0);
            }
            let bounds = (picker, *x, w);
            *x += w + GAP;
            Some(bounds)
        })
}

fn arrow_comment_toggle(p: Paint, on: bool) -> El {
    let title = tr("Comment on arrows");
    button(p, COMMENT, title)
        .role("switch")
        .checked(on)
        .press_on_return()
        .help(tr("Open the comment field after drawing an arrow"))
        .size(toggle_width(p), ITEM_HEIGHT)
        .px(TOGGLE_PAD)
        .gap(TOGGLE_GAP)
        .fill(if on { p.selection() } else { p.k.c.layer_02 })
        .child(
            rune::icon(&COMMENT_ICON, TOGGLE_ICON)
                .color(p.text())
                .a11y_hidden(),
        )
        .child(
            text(title)
                .font(p.meta())
                .color(p.text())
                .single_line()
                .a11y_hidden(),
        )
        .child(
            Switch::new(on)
                .web()
                .build(p.k)
                .key(COMMENT_SWITCH)
                .focusable(false)
                .a11y_hidden(),
        )
        .on_press(|s: &mut Editor| {
            s.close_format();
            s.close_note(true);
            s.send = None;
            s.keys();
            s.toggle_arrow_comment();
        })
}

fn crop_reset(p: Paint, s: &Editor) -> El {
    Button::new(tr("Reset"))
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .press_on_return(true)
        .disabled(s.crop.is_none() || s.gesture.is_some())
        .on_press(|s: &mut Editor| {
            s.close_format();
            s.close_note(true);
            s.send = None;
            s.keys();
            s.reset_crop();
        })
        .build(p.k)
        .h(ITEM_HEIGHT)
        .key(CROP_RESET)
}

fn crop_done(p: Paint, s: &Editor) -> El {
    Button::new(tr("Done"))
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Regular)
        .press_on_return(true)
        .disabled(s.gesture.is_some())
        .on_press(|s: &mut Editor| {
            s.close_format();
            s.close_note(true);
            s.send = None;
            s.keys();
            s.apply_crop();
        })
        .build(p.k)
        .h(ITEM_HEIGHT)
        .key(CROP_DONE)
}

fn highlighters(p: Paint, style: Style, focused: Option<usize>, width: f32) -> El {
    let mut group = row()
        .key("highlighters")
        .role("radiogroup")
        .label(tr("Highlight"));
    for (i, (name, color)) in HIGHLIGHTERS.into_iter().enumerate() {
        let selected = color == style.color;
        group = group.child(
            button(p, &format!("highlighter-{i}"), tr(name))
                .role("radio")
                .checked(selected)
                .size(width, ITEM_HEIGHT)
                .help(tr(name))
                .help_above()
                .help_delay(0.8)
                .help_open(focused == Some(i))
                .on_focus_change(move |s: &mut Editor, on, tx| {
                    if on || s.format.focused_swatch == Some(i) {
                        s.format.focused_swatch = (on && tx.focus_visible()).then_some(i);
                    }
                })
                .child(preview::swatch(p, color, selected, width).a11y_hidden())
                .on_key(move |s: &mut Editor, key, tx| {
                    let count = HIGHLIGHTERS.len();
                    let next = match key.key {
                        Key::Left | Key::Up => (i + count - 1) % count,
                        Key::Right | Key::Down => (i + 1) % count,
                        Key::Home => 0,
                        Key::End => count - 1,
                        _ => return false,
                    };
                    s.set_style(Style {
                        color: HIGHLIGHTERS[next].1,
                        ..s.active_style()
                    });
                    tx.focus(format!("highlighter-{next}"), true);
                    true
                })
                .on_press(move |s: &mut Editor| {
                    s.close_format();
                    s.set_style(Style {
                        color,
                        ..s.active_style()
                    });
                }),
        );
    }
    group
}

pub(super) fn has_options(s: &Editor) -> bool {
    crop_options(s) || !picker::controls(s.active_tool(), s.active_style()).is_empty()
}

/// Content only. The parent supplies the divider and clearance from the tools.
pub(super) fn options_width(s: &Editor) -> f32 {
    if crop_options(s) {
        return crop_options_width();
    }
    if !has_options(s) {
        return 0.0;
    }
    let p = s.format.paint();
    let tool = s.active_tool();
    let style = s.active_style();
    let width = trigger_extent(tool, style, p);
    let slider = picker::controls(tool, style)
        .iter()
        .find(|picker| picker.has_slider(style));
    width
        + slider.map_or(0.0, |picker| {
            GAP + slider::ideal_width(p, *picker == Picker::Spotlight)
        })
}

pub(super) fn options(s: &Editor, l: &Layout) -> El {
    let p = s.format.paint();
    let [x, y, width, height] = l.options;
    let mut bar = row()
        .key("annotation-options")
        .absolute(x, y)
        .size(width, height)
        .center_y()
        .gap(GAP);
    if crop_options(s) {
        return bar.child(crop_reset(p, s)).child(crop_done(p, s));
    }
    let tool = s.active_tool();
    let style = s.active_style();
    if tool == Tool::Highlight {
        bar = bar.child(highlighters(
            p,
            style,
            s.format.focused_swatch,
            swatch_width(width),
        ));
    }
    for (picker, offset, w) in triggers(tool, style, width, p) {
        let title = picker.title();
        let label = picker.label(style);
        let open = s.format.open == Some(picker);
        let mut trigger = button(p, picker.key(), title)
            .size(w, ITEM_HEIGHT)
            .on_layout_tx(move |s: &mut Editor, rect, tx| {
                s.format.triggers.insert(picker, rect);
                if s.format.open != Some(picker) {
                    tx.live_only();
                }
            })
            .press_on_down()
            .expanded(open)
            .a11y_value(label.clone())
            .help(format!("{title}: {label}"))
            .gap(4.0)
            .fill(if open { p.selection() } else { p.k.c.layer_02 });
        if picker != Picker::Font {
            trigger = trigger.child(
                preview::sample(p, picker, style)
                    .key(format!("{}-preview", picker.key()))
                    .a11y_hidden(),
            );
        }
        if !matches!(picker, Picker::Color | Picker::Opacity | Picker::Background) {
            trigger = trigger.child(
                text(label)
                    .key(format!("{}-name", picker.key()))
                    .font(p.meta())
                    .color(p.text())
                    .shrink()
                    .min_w(0.0)
                    .truncate()
                    .a11y_hidden(),
            );
        }
        bar = bar.child(
            trigger
                .child(
                    rune::icon(&CHEVRON_DOWN, 16.0)
                        .key(format!("{}-chevron", picker.key()))
                        .color(p.muted())
                        .a11y_hidden(),
                )
                .on_press(move |s: &mut Editor, tx: &mut Tx| s.toggle_picker(picker, tx)),
        );
        if picker.has_slider(style) {
            let available = width - offset - w - GAP;
            bar = bar.child(slider::control(
                p,
                s,
                picker == Picker::Spotlight,
                available,
            ));
        }
    }
    if tool == Tool::Arrow {
        bar = bar.child(arrow_comment_toggle(p, s.arrow_comment()));
    }
    bar
}

fn custom_color(p: Paint, s: &Editor, inner: f32) -> El {
    let valid = parse_hex(&s.format.hex.text).is_some();
    row()
        .key("annotation-custom")
        .gap(GAP)
        .center()
        .size(inner, CUSTOM_HEIGHT)
        .child(
            TextInput::new(&s.format.hex)
                .label(tr("Custom hex color"))
                .max_len(7)
                .select_all_on_focus(true)
                .text_style(p.meta())
                .height(ITEM_HEIGHT)
                .width(Some((inner - ITEM_HEIGHT - GAP).max(0.0)))
                .invalid(!valid)
                .on_edit(|s: &mut Editor| &mut s.format.hex)
                .on_key(|s: &mut Editor, key, tx| {
                    matches!(key.key, Key::Escape | Key::Tab) && s.format_key(key, tx)
                })
                .on_submit(|s: &mut Editor, tx| s.apply_hex(tx))
                .build(p.k)
                .key(HEX),
        )
        .child(
            button(p, APPLY, tr("Apply color"))
                .size(ITEM_HEIGHT, ITEM_HEIGHT)
                .help(tr("Apply color"))
                .disabled(!valid)
                .child(
                    rune::icon(&CHECK, 16.0)
                        .color(if valid { p.text() } else { p.faint() })
                        .a11y_hidden(),
                )
                .on_press(|s: &mut Editor, tx: &mut Tx| s.apply_hex(tx)),
        )
}

fn placement(
    screen: f32,
    panel_y: f32,
    y: f32,
    height: f32,
    rows: usize,
    extra: f32,
) -> (f32, f32) {
    let below = screen - panel_y - y - height - extra - 16.0;
    let above = panel_y + y - extra - 16.0;
    let desired = (rows as f32 * ITEM_HEIGHT).min(8.0 * ITEM_HEIGHT);
    if below < desired && above > below {
        let h = desired.min(above.max(ITEM_HEIGHT));
        (y - h - extra - 8.0, h)
    } else {
        (y + height, desired.min(below.max(ITEM_HEIGHT)))
    }
}

pub(super) fn popup(s: &Editor, l: &Layout) -> Option<El> {
    if crop_options(s) {
        return None;
    }
    let picker = s.format.open?;
    let p = s.format.paint();
    let style = s.active_style();
    let tool = s.active_tool();
    let [x, y, width, height] = l.options;
    let (_, offset, _) = triggers(tool, style, width, p).find(|&(kind, _, _)| kind == picker)?;
    if height <= 0.0 {
        return None;
    }
    let [panel_x, panel_y, panel_width, _] = l.panel;
    let anchor = s
        .format
        .triggers
        .get(&picker)
        .map_or(x + offset, |rect| rect[0] - panel_x);
    // A menu can extend past either end of its group, including a lone mask trigger.
    let menu_width = MENU_WIDTH.min((panel_width - 2.0 * PAD).max(8.0));
    let inner = menu_width - 8.0;
    let left = anchor.clamp(PAD, (panel_width - PAD - menu_width).max(PAD));
    let items = picker.choices(style);
    let extra = if picker == Picker::Color {
        CUSTOM_HEIGHT
    } else {
        0.0
    };
    let (top, h) = placement(s.screen[1], panel_y, y, height, items.len(), extra);
    let mut list = col()
        .key("annotation-choices")
        .size(inner, h)
        .role("radiogroup")
        .label(picker.title());
    if h < items.len() as f32 * ITEM_HEIGHT {
        list = list.scroll(ScrollSpec::default());
    }
    for (i, value) in items.into_iter().enumerate() {
        let active = value == style;
        let name = picker.label(value);
        let mut item = button(p, &item_key(i), &name)
            .role("radio")
            .checked(active)
            .size(inner, ITEM_HEIGHT)
            .justify_between()
            .px(GAP)
            .child(
                row()
                    .center_y()
                    .shrink()
                    .min_w(0.0)
                    .gap(GAP)
                    .child(preview::sample(p, picker, value))
                    .child(
                        text(name)
                            .font(p.meta())
                            .color(p.text())
                            .shrink()
                            .min_w(0.0)
                            .truncate(),
                    )
                    .a11y_hidden(),
            )
            .on_press(move |s: &mut Editor, tx: &mut Tx| {
                s.set_style(value);
                s.dismiss_picker(picker, tx);
            });
        if active {
            item = item
                .fill(p.selection())
                .child(rune::icon(&CHECK, 16.0).color(p.text()).a11y_hidden());
        }
        list = list.child(item);
    }
    // Mount as a panel sibling of the scrolling toolbar and the draggable canvas.
    // The raised surface handles the gaps around rows as well as the rows themselves.
    let mut menu = col()
        .key("annotation-popup")
        .absolute(left, top)
        .raise()
        .instant_changes()
        .size(menu_width, h + extra + 8.0)
        .px(4.0)
        .py(4.0)
        .fill(p.k.c.surface_raised)
        .radius(p.k.radius.lg)
        .border(p.hair, p.k.c.border_weak)
        .hit()
        .on_background_press(|_: &mut Editor| {})
        .on_key(Editor::format_key)
        .on_any_press(move |s: &mut Editor, _, point, _| {
            if (0.0..point.w).contains(&point.x) && (0.0..point.h).contains(&point.y) {
                return;
            }
            // Leave toggling and switching to the buttons' normal press handlers.
            let trigger = (panel_x + x..panel_x + x + width).contains(&point.window_x)
                && picker::controls(tool, style).iter().any(|key| {
                    s.format.triggers.get(key).is_some_and(|&[x, y, w, h]| {
                        (x..x + w).contains(&point.window_x) && (y..y + h).contains(&point.window_y)
                    })
                });
            if !trigger && s.format.open == Some(picker) {
                s.close_format();
            }
        })
        .child(list);
    if picker == Picker::Color {
        menu = menu.child(custom_color(p, s, inner));
    }
    for shadow in &p.k.elevation.overlay {
        menu = menu.box_shadow(*shadow);
    }
    Some(menu)
}

#[cfg(test)]
mod pointer_tests;

#[cfg(test)]
mod tests {
    use super::super::style::{TextStyle, WIDTHS};
    use super::super::{SendList, Sessions};
    use super::*;

    #[test]
    fn ideal_width_includes_only_visible_controls_and_internal_gaps() {
        let mut s = Editor::still(super::super::tests::shot([64, 64], 1.0), [1024.0, 768.0]);
        let p = s.format.paint();
        for (tool, expected) in [
            (Tool::Crop, crop_options_width()),
            (Tool::Select, 0.0),
            (Tool::Highlight, 316.0),
            (Tool::Redact, 132.0),
            (Tool::Box, 280.0),
            (Tool::Pen, 144.0),
            (Tool::Arrow, 144.0 + GAP + toggle_width(p)),
            (Tool::Text, 264.0),
        ] {
            s.pick(tool);
            assert_eq!(options_width(&s), expected, "{tool:?}");
            assert_eq!(has_options(&s), expected > 0.0);
        }
        s.set_style(Style {
            text: TextStyle::Pill,
            ..Style::text()
        });
        assert_eq!(options_width(&s), 320.0);

        s.v11_override = Some(false);
        s.pick(Tool::Crop);
        assert!(!has_options(&s));
        assert_eq!(options_width(&s), 0.0);
    }

    #[test]
    fn formatting_dismisses_send_without_committing_the_text_draft() {
        let mut editor = Editor::default();
        editor.start_text([12.0, 16.0], None);
        let draft = editor.typing.clone();
        editor.send = Some(SendList {
            query: String::new(),
            sessions: Sessions::Loading,
            selected: 0,
        });
        let mut tx = Tx::default();
        editor.toggle_picker(Picker::Text, &mut tx);
        assert!(editor.send.is_none());
        assert_eq!(editor.format.open, Some(Picker::Text));
        editor.toggle_picker(Picker::Color, &mut tx);
        assert_eq!(editor.format.open, Some(Picker::Color));
        editor.toggle_picker(Picker::Color, &mut tx);
        assert!(editor.format.open.is_none());
        assert_eq!(editor.typing, draft);
    }

    #[test]
    fn palette_keeps_the_hex_field_visible_near_either_screen_edge() {
        for panel_y in [8.0, 600.0] {
            let (top, h) = placement(768.0, panel_y, 60.0, 30.0, 10, CUSTOM_HEIGHT);
            let bottom = top + h + CUSTOM_HEIGHT + 8.0;
            assert!(top + panel_y >= 8.0);
            assert!(bottom + panel_y <= 760.0);
            assert!(top >= 90.0 || bottom <= 60.0);
        }
    }

    #[test]
    fn all_inline_choices_fit_narrow_panels() {
        let p = Paint::new(false, 1.0);
        let label = Style {
            text: TextStyle::MonoLabel,
            ..Style::text()
        };
        for inner in [304.0, 344.0, 400.0, 447.0, 448.0, 544.0] {
            for tool in [
                Tool::Arrow,
                Tool::Box,
                Tool::Highlight,
                Tool::Text,
                Tool::Spotlight,
                Tool::Redact,
            ] {
                for (_, x, w) in triggers(tool, label, inner, p) {
                    let slider = if matches!(tool, Tool::Spotlight | Tool::Redact) {
                        GAP + 112.0
                    } else {
                        0.0
                    };
                    assert!(x + w + slider <= inner, "{tool:?} at {inner}");
                }
            }
        }
        let arrow: Vec<_> = triggers(Tool::Arrow, Style::default(), 400.0, p).collect();
        assert_eq!(
            arrow,
            [(Picker::Color, 0.0, 44.0), (Picker::Width, 48.0, 96.0)]
        );
        assert_eq!(
            trigger_extent(Tool::Arrow, Style::default(), p),
            144.0 + GAP + toggle_width(p)
        );
    }

    #[test]
    fn stroke_choices_keep_custom_color_and_follow_the_bracket_steps() {
        let style = Style {
            color: [12, 34, 56],
            ..Style::default()
        };
        let choices = Picker::Width.choices(style);
        assert_eq!(choices.len(), WIDTHS.len());
        for (choice, size) in choices.into_iter().zip(WIDTHS) {
            assert_eq!(choice, Style { size, ..style });
        }
    }
}
