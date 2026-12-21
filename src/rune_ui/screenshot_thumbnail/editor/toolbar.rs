//! Contextual controls for the current annotation or drawing defaults.

mod picker;
mod preview;
mod slider;

use std::cell::Cell;

use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};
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
const FILL: &str = "annotation-fill";
const CROP_RESET: &str = "crop-reset";
const CROP_DONE: &str = "crop-done";
const MENU_WIDTH: f32 = 180.0;
const MAX_POPUP_H: f32 = 280.0;
const ITEM_HEIGHT: f32 = 26.0;
const CUSTOM_HEIGHT: f32 = 30.0;
const SWATCH_WIDTH: f32 = 26.0;
const GAP: f32 = 4.0;
const TRIGGER_PX: f32 = 6.0;
const CHEVRON: f32 = 16.0;
const TOGGLE_ICON: f32 = 16.0;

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
    ((width - picker::OPACITY_WIDTH - GAP) / HIGHLIGHTERS.len() as f32)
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

fn trigger_extent(tool: Tool, style: Style, p: Paint) -> f32 {
    let controls = picker::controls(tool, style);
    let swatches = if tool == Tool::Highlight {
        SWATCH_WIDTH * HIGHLIGHTERS.len() as f32 + GAP
    } else {
        0.0
    };
    let toggle = if matches!(tool, Tool::Arrow | Tool::Box) {
        GAP + ITEM_HEIGHT
    } else {
        0.0
    };
    swatches
        + controls
            .iter()
            .map(|picker| picker.width(style, p))
            .sum::<f32>()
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
            let mut w = picker.width(style, p);
            if picker == Picker::Text {
                w = (w - (trigger_extent(tool, style, p) - width).max(0.0)).max(w.min(80.0));
            }
            let bounds = (picker, *x, w);
            *x += w + GAP;
            Some(bounds)
        })
}

fn icon_toggle(
    p: Paint,
    key: &str,
    title: &str,
    help: &str,
    icon: &'static rune::Icon,
    on: bool,
) -> El {
    let mut toggle = button(p, key, title)
        .role("switch")
        .checked(on)
        .press_on_return()
        .help(help)
        .size(ITEM_HEIGHT, ITEM_HEIGHT);
    if on {
        toggle = toggle
            .fill(p.k.c.bg_icon_button_contrast)
            .hover(p.k.on(p.k.c.submit_hover, p.k.c.bg_icon_button_contrast))
            .press(p.k.on(p.k.c.contrast_pressed, p.k.c.bg_icon_button_contrast))
            .child(
                rune::icon(icon, TOGGLE_ICON)
                    .color(p.k.c.submit_icon)
                    .a11y_hidden(),
            );
    } else {
        toggle = toggle
            .fill(p.k.c.layer_02)
            .child(rune::icon(icon, TOGGLE_ICON).color(p.text()).a11y_hidden());
    }
    toggle
}

fn arrow_comment_toggle(p: Paint, on: bool) -> El {
    icon_toggle(
        p,
        COMMENT,
        tr("Comment on arrows"),
        tr("Open the comment field after drawing an arrow"),
        &COMMENT_ICON,
        on,
    )
    .on_press(|s: &mut Editor| {
        s.close_format();
        s.close_note(true);
        s.send = None;
        s.keys();
        s.toggle_arrow_comment();
    })
}

fn shape_fill_toggle(p: Paint, style: Style) -> El {
    icon_toggle(
        p,
        FILL,
        tr("Filled shape"),
        tr("Fill shapes instead of outlines"),
        preview::shape_icon(style.shape, true),
        style.filled,
    )
    .on_press(|s: &mut Editor| {
        s.close_format();
        s.close_note(true);
        s.send = None;
        s.keys();
        let style = s.active_style();
        s.set_style(Style {
            filled: !style.filled,
            ..style
        });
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
            .gap(GAP)
            .fill(if open { p.selection() } else { p.k.c.layer_02 });
        if picker.has_label() {
            trigger = trigger.px(TRIGGER_PX);
        }
        if picker != Picker::Font {
            trigger = trigger.child(
                preview::sample(p, picker, style)
                    .key(format!("{}-preview", picker.key()))
                    .a11y_hidden(),
            );
        }
        if picker.has_label() {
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
                    rune::icon(&CHEVRON_DOWN, CHEVRON)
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
    if tool == Tool::Box {
        bar = bar.child(shape_fill_toggle(p, style));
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

fn row_height(picker: Picker, style: Style) -> f32 {
    if picker == Picker::Font {
        preview::font_row_height(style.size)
    } else {
        ITEM_HEIGHT
    }
}

fn placement(
    screen: f32,
    panel_y: f32,
    y: f32,
    height: f32,
    content_h: f32,
    extra: f32,
) -> (f32, f32) {
    let below = screen - panel_y - y - height - extra - 16.0;
    let above = panel_y + y - extra - 16.0;
    let desired = content_h.min(MAX_POPUP_H);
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
    let total_h: f32 = items.iter().map(|&value| row_height(picker, value)).sum();
    let [_, sh] = s.popup_bounds(l);
    let (top, h) = placement(sh, panel_y, y, height, total_h, extra);
    let mut list = col()
        .key("annotation-choices")
        .size(inner, h)
        .role("radiogroup")
        .label(picker.title());
    if h < total_h {
        list = list.scroll(ScrollSpec::default());
    }
    let label_font = if matches!(picker, Picker::Font | Picker::Width) {
        p.tabular(p.meta())
    } else {
        p.meta()
    };
    for (i, value) in items.into_iter().enumerate() {
        let active = value == style;
        let name = picker.label(value);
        let row_h = row_height(picker, value);
        let sample = if picker == Picker::Text {
            row()
                .size(preview::TEXT_TILE_BACKED_W, preview::TEXT_TILE_H)
                .center()
                .child(preview::sample(p, picker, value))
        } else {
            preview::sample(p, picker, value)
        };
        let mut item = button(p, &item_key(i), &name)
            .role("radio")
            .checked(active)
            .size(inner, row_h)
            .justify_between()
            .px(TRIGGER_PX)
            .child(
                row()
                    .center_y()
                    .shrink()
                    .min_w(0.0)
                    .gap(GAP)
                    .child(sample)
                    .child(
                        text(name)
                            .font(label_font)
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
    use super::super::style::{FONT_SIZES, TextStyle, WIDTHS};
    use super::super::{SendList, Sessions};
    use super::*;

    #[test]
    fn ideal_width_includes_only_visible_controls_and_internal_gaps() {
        let mut s = Editor::still(super::super::tests::shot([64, 64], 1.0), [1024.0, 768.0]);
        let p = s.format.paint();
        let default = Style::default();
        let text_default = Style::text();
        let box_outlined = Picker::Shape.width(default, p)
            + GAP
            + Picker::Color.width(default, p)
            + GAP
            + Picker::Width.width(default, p)
            + GAP
            + ITEM_HEIGHT;
        let pen = Picker::Color.width(default, p) + GAP + Picker::Width.width(default, p);
        let text_standard = Picker::Color.width(text_default, p)
            + GAP
            + Picker::Font.width(text_default, p)
            + GAP
            + Picker::Text.width(text_default, p);
        for (tool, expected) in [
            (Tool::Crop, crop_options_width()),
            (Tool::Select, 0.0),
            (Tool::Highlight, 316.0),
            (Tool::Redact, Picker::Mask.width(default, p)),
            (Tool::Box, box_outlined),
            (Tool::Pen, pen),
            (Tool::Arrow, pen + GAP + ITEM_HEIGHT),
            (Tool::Text, text_standard),
        ] {
            s.pick(tool);
            assert_eq!(options_width(&s), expected, "{tool:?}");
            assert_eq!(has_options(&s), expected > 0.0);
        }
        let filled = Style {
            filled: true,
            ..default
        };
        s.pick(Tool::Box);
        s.set_style(filled);
        let box_filled = Picker::Shape.width(filled, p)
            + GAP
            + Picker::Color.width(filled, p)
            + GAP
            + ITEM_HEIGHT;
        assert_eq!(options_width(&s), box_filled);
        assert!(box_filled < box_outlined);

        let pill = Style {
            text: TextStyle::Pill,
            ..text_default
        };
        s.pick(Tool::Text);
        s.set_style(pill);
        assert_eq!(
            options_width(&s),
            Picker::Color.width(pill, p)
                + GAP
                + Picker::Font.width(pill, p)
                + GAP
                + Picker::Text.width(pill, p)
                + GAP
                + Picker::Background.width(pill, p)
        );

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
            let (top, h) = placement(
                768.0,
                panel_y,
                60.0,
                30.0,
                10.0 * ITEM_HEIGHT,
                CUSTOM_HEIGHT,
            );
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
        let default = Style::default();
        let width_w = Picker::Width.width(default, p);
        let arrow: Vec<_> = triggers(Tool::Arrow, default, 400.0, p).collect();
        assert_eq!(
            arrow,
            [(Picker::Color, 0.0, 44.0), (Picker::Width, 48.0, width_w)]
        );
        assert_eq!(
            trigger_extent(Tool::Arrow, default, p),
            44.0 + GAP + width_w + GAP + ITEM_HEIGHT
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

    #[test]
    fn font_size_picker_scales_preview_sizes_and_row_heights_monotonically() {
        assert_eq!(FONT_SIZES.len(), 16);
        for pair in FONT_SIZES.windows(2) {
            let [smaller, larger] = [pair[0], pair[1]];
            assert!(
                preview::font_preview_size(smaller) < preview::font_preview_size(larger),
                "{smaller} vs {larger}"
            );
            assert!(
                preview::font_row_height(smaller) <= preview::font_row_height(larger),
                "{smaller} vs {larger}"
            );
        }
        assert!(preview::font_row_height(10) < preview::font_row_height(24));
        assert!(preview::font_row_height(24) < preview::font_row_height(72));
        assert!(preview::font_row_height(72) < preview::font_row_height(144));
        for px in FONT_SIZES {
            let preview_h = preview::font_row_height(px) - 4.0;
            let line_h = preview::font_preview_size(px) * 1.25;
            assert!(
                preview_h >= line_h,
                "{px}px preview height {preview_h} clips line height {line_h}"
            );
        }
    }
}
