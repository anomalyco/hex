use rune::tok::space;
use rune::{El, Icon, Tx, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Slider};
use rune_theme_opencode::icons::{MINUS, PLUS};

use super::{Action, BUTTON, Bindings, COMPACT, Data, Layout, STACKED, TRANSPORT};
use crate::rune_ui::controls::{PAUSE, PLAY, Paint};

const STEP: f32 = 26.0;
const PLAY_WIDTH: f32 = 30.0;
const GROUP: f32 = 2.0 * STEP + PLAY_WIDTH;
const INSET: f32 = 6.0;
const ZOOM_GAP: f32 = 2.0;
const ZOOM_MIN: f32 = 72.0;
const MAX_ZOOM: f32 = 8.0;

macro_rules! glyph {
    ($name:literal, $path:literal) => {
        Icon {
            name: $name,
            view: 24.0,
            body: concat!(
                "<path d=\"", $path,
                "\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            ),
        }
    };
}

static PREVIOUS: Icon = glyph!("recording-previous", "M5 5v14M19 5 8 12l11 7Z");
static NEXT: Icon = glyph!("recording-next", "M19 5v14M5 5l11 7-11 7Z");
static LOOP: Icon = glyph!(
    "recording-loop",
    "m15 2 4 4-4 4M19 6H7a4 4 0 0 0-4 4v2m6 10-4-4 4-4m-4 4h12a4 4 0 0 0 4-4v-2"
);
static PRECISION: Icon = glyph!(
    "recording-precision",
    "M2 6h3v12H2zM8 4h8v16H8zM19 6h3v12h-3z"
);

fn control<S: 'static>(
    b: &Bindings<S>,
    glyph: &'static Icon,
    size: f32,
    label: &str,
    action: Action,
) -> IconButton {
    let dispatch = b.dispatch;
    let label = (b.tr)(label);
    IconButton::from_el_with(move |ink| icon(glyph, size).color(ink))
        .variant(IconButtonVariant::Ghost)
        .size_px(STEP, TRANSPORT)
        .label(label)
        .help(label)
        .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, action.clone(), tx))
}

fn toggle(p: Paint, glyph: &'static Icon, selected: bool) -> IconButton {
    let ink = if selected { p.text() } else { p.muted() };
    IconButton::from_el(icon(glyph, 18.0).color(ink))
        .variant(IconButtonVariant::GhostMuted)
        .side(TRANSPORT)
        .pressed(selected)
}

fn playback<S: 'static>(p: Paint, d: &Data<'_>, b: &Bindings<S>) -> El {
    let (glyph, label) = if d.playing {
        (&PAUSE, "Pause")
    } else {
        (&PLAY, "Play")
    };
    row()
        .key("recording-playback")
        .size(GROUP, TRANSPORT)
        .center_y()
        .child(
            control(b, &PREVIOUS, 18.0, "Previous frame", Action::Previous)
                .shortcut(",")
                .build(p.k)
                .key("recording-previous"),
        )
        .child(
            control(
                b,
                glyph,
                if d.playing { 22.0 } else { PLAY_WIDTH },
                label,
                Action::PlayPause,
            )
            .width(PLAY_WIDTH)
            .shortcut("Space")
            .build(p.k)
            .key("play"),
        )
        .child(
            control(b, &NEXT, 18.0, "Next frame", Action::Next)
                .shortcut(".")
                .build(p.k)
                .key("recording-next"),
        )
}

fn time(ms: u64) -> String {
    format!("{}:{:02}.{:02}", ms / 60_000, ms / 1000 % 60, ms / 10 % 100)
}

fn clock<S: 'static>(p: Paint, width: f32, d: &Data<'_>, b: &Bindings<S>) -> El {
    let dispatch = b.dispatch;
    let compact = width <= COMPACT;
    let stacked = width <= STACKED;
    let font = p.tabular(if compact {
        p.meta()
    } else {
        p.k.ty.text_xsmall
    });
    let speed_font = if stacked {
        p.k.ty.text_xsmall
    } else {
        p.k.ty.ui_compact
    };
    let speed = format!("{}×", d.rate);
    let label = (b.tr)("Playback speed");
    let loop_label = (b.tr)("Loop selection");
    let mut clock = row().center_y().min_w(0.0).shrink().child(
        text(time(d.at_ms))
            .font(font)
            .color(p.text())
            .single_line()
            .truncate()
            .min_w(0.0)
            .shrink(),
    );
    if !compact {
        clock = clock.child(
            text(format!(" / {}", time(d.duration_ms)))
                .font(font)
                .color(p.muted())
                .single_line()
                .truncate()
                .min_w(0.0)
                .shrink(),
        );
    }
    row()
        .key("recording-clock")
        .center_y()
        .gap(if stacked { 0.0 } else { space::S1 })
        .child(clock)
        .child(
            Button::new(&speed)
                .variant(ButtonVariant::Ghost)
                .label_with({
                    let shown = speed.clone();
                    move |_, ink| text(shown).font(speed_font).color(ink).single_line()
                })
                .help(label)
                .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, Action::Rate, tx))
                .build(p.k)
                .key("recording-speed")
                .label(format!("{label}: {speed}"))
                .px(0.0)
                .size(
                    if stacked && d.rate.fract() == 0.0 {
                        34.0
                    } else {
                        46.0
                    },
                    BUTTON,
                ),
        )
        .child(
            toggle(p, &LOOP, d.looping)
                .label(loop_label)
                .help(loop_label)
                .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, Action::Loop, tx))
                .shortcut("L")
                .build(p.k)
                .key("recording-loop"),
        )
}

fn zoom<S: 'static>(p: Paint, layout: Layout, d: &Data<'_>, b: &Bindings<S>) -> El {
    let dispatch = b.dispatch;
    let narrow = layout.size[0] <= STACKED;
    let zoom = d.zoom.clamp(1.0, MAX_ZOOM);
    let side = if narrow { 16.0 } else { space::S6 };
    let slider = if narrow {
        // Reserve both step buttons, their gaps and the square Precision toggle.
        let available = (layout.transport[2] - GROUP) * 0.5 - INSET;
        (available - 2.0 * side - 3.0 * ZOOM_GAP - TRANSPORT).clamp(side, 44.0)
    } else if layout.size[0] <= COMPACT {
        ZOOM_MIN
    } else {
        (layout.size[0] * 0.1).clamp(ZOOM_MIN, 120.0)
    };
    let glyph = if narrow { 8.0 } else { 14.0 };
    let step = |increase: bool| {
        let (mark, label, key, value) = if increase {
            (
                &PLUS,
                "Zoom in",
                "recording-zoom-in",
                (zoom + 1.0).min(MAX_ZOOM),
            )
        } else {
            (
                &MINUS,
                "Zoom out",
                "recording-zoom-out",
                (zoom - 1.0).max(1.0),
            )
        };
        control(b, mark, glyph, label, Action::Zoom(value))
            .variant(IconButtonVariant::GhostMuted)
            .size_px(side, BUTTON)
            .disabled(value == zoom)
            .build(p.k)
            .key(key)
    };
    let precision = layout.precision.is_some();
    row()
        .key("recording-zoom-tools")
        .center_y()
        .justify_end()
        .child(
            row()
                .center_y()
                .gap(ZOOM_GAP)
                .child(step(false))
                .child(
                    Slider::new("recording-zoom", zoom)
                        .range(1.0..=MAX_ZOOM)
                        .step(0.25)
                        .label((b.tr)("Timeline zoom"))
                        .hide_label()
                        .value_text(format!("{zoom}×"))
                        .width(slider)
                        .on_change_tx(move |s: &mut S, value, _, tx| {
                            dispatch(s, Action::Zoom(value), tx)
                        })
                        .build(p.k),
                )
                .child(step(true)),
        )
        .child(el().w(if narrow { ZOOM_GAP } else { space::S3 }))
        .child(
            toggle(p, &PRECISION, precision)
                .label((b.tr)("Precision"))
                .on_press(move |s: &mut S, tx: &mut Tx| dispatch(s, Action::Precision, tx))
                .help((b.tr)(if precision {
                    "Hide neighboring frames"
                } else {
                    "Show neighboring frames"
                }))
                .shortcut("P")
                .build(p.k)
                .key("recording-precision"),
        )
}

pub(super) fn view<S: 'static>(p: Paint, layout: Layout, d: &Data<'_>, b: &Bindings<S>) -> El {
    let width = layout.size[0];
    let available = layout.transport[2];
    let side = ((available - GROUP) * 0.5 - INSET).max(0.0);
    el().key("transport")
        .child(
            clock(p, width, d, b)
                .absolute(INSET, 0.0)
                .size(side, TRANSPORT),
        )
        .child(playback(p, d, b).absolute((available - GROUP) * 0.5, 0.0))
        .child(
            zoom(p, layout, d, b)
                .absolute(available - side - INSET, 0.0)
                .size(side, TRANSPORT),
        )
}
