//! The number the first step marker gets: minus, the number, plus. The number
//! also takes the arrow keys, Home and End.

use rune::{El, Icon, row, text};
use rune_theme_opencode::icons::{MINUS, PLUS};

use super::super::step::MAX_FIRST;
use super::{Editor, PILL_HEIGHT, Paint, TOGGLE_ICON, button, tr};
use crate::rune_ui::capture_capsule::surface;

const VALUE: &str = "annotation-first-step";

fn value_width(p: Paint) -> f32 {
    surface::measure(&MAX_FIRST.to_string(), p.tabular(p.meta())).ceil() + 4.0
}

pub(super) fn width(p: Paint) -> f32 {
    2.0 * PILL_HEIGHT + value_width(p)
}

fn step(s: &mut Editor, delta: i32) {
    let next = i32::from(s.model.first_step).saturating_add(delta);
    s.set_first_step(next.clamp(0, i32::from(MAX_FIRST)) as u16);
}

fn nudge(p: Paint, name: &str, icon: &'static Icon, delta: i32, off: bool) -> El {
    let key = if delta < 0 {
        "annotation-first-step-down"
    } else {
        "annotation-first-step-up"
    };
    let ink = if off { p.faint() } else { p.text() };
    button(p, key, name)
        .size(PILL_HEIGHT, PILL_HEIGHT)
        .radius(p.k.radius.lg)
        .press_on_return()
        .help(name)
        .disabled(off)
        .child(rune::icon(icon, TOGGLE_ICON).color(ink).a11y_hidden())
        .on_press(move |s: &mut Editor| {
            s.close_format();
            s.close_note(true);
            s.send = None;
            s.keys();
            step(s, delta);
        })
}

pub(super) fn control(p: Paint, s: &Editor) -> El {
    let first = s.model.first_step;
    let title = tr("First number");
    row()
        .key("annotation-first-step-group")
        .h(PILL_HEIGHT)
        .center_y()
        .radius(p.k.radius.lg)
        .fill(p.k.c.layer_02)
        .child(nudge(p, tr("Lower first number"), &MINUS, -1, first == 0))
        .child(
            row()
                .key(VALUE)
                .size(value_width(p), PILL_HEIGHT)
                .center()
                .role("spinbutton")
                .label(title)
                .help(title)
                .focusable(true)
                .focus_ring(2.0, -2.0, p.k.c.border_focus)
                .range_value(first.into(), 0.0, MAX_FIRST.into())
                .a11y_value(first.to_string())
                .range_step(1.0)
                .on_step(|s: &mut Editor, delta, _| step(s, delta))
                .on_step_limit(|s: &mut Editor, end, _| {
                    s.set_first_step(if end { MAX_FIRST } else { 0 });
                })
                .on_set_value(|s: &mut Editor, value, _| {
                    s.set_first_step(value.round() as u16);
                })
                .child(
                    text(first.to_string())
                        .font(p.tabular(p.meta()))
                        .color(p.text())
                        .single_line()
                        .a11y_hidden(),
                ),
        )
        .child(nudge(
            p,
            tr("Raise first number"),
            &PLUS,
            1,
            first == MAX_FIRST,
        ))
}
