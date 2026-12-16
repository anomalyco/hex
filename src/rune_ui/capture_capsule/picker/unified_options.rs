//! The unified capture bar's Options (macOS): how a recording is made, in a
//! panel that opens beside the bar, and the bar's button for it, which names
//! whatever makes the recording smaller than the display shows.

use rune::{Cursor, El, SpringPair, Transition, Tx, col, el, row, text};
use rune_kit::SegmentedControl;

use super::super::{glass, surface, toolbar, view::label};
use super::unified::{Bar, RecordOption, RecordOptions};
use super::{FADE, PickerState};
use crate::app_settings::{MaxResolution, RecordingCodec, RecordingQuality};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, Paint};

/// The frame rates, smoothest first.
const RATES: [u32; 2] = [60, 30];
const PAD: f32 = 12.0;
/// A row is as tall as its control.
const ROW_H: f32 = 28.0;
const ROW_GAP: f32 = 8.0;
/// Between the longest label and the controls.
const LABEL_GAP: f32 = 16.0;
/// Every control is this wide, so their edges line up whatever they hold.
const CONTROL_W: f32 = 320.0;
/// What the chosen codec is for, under its control.
const NOTE_H: f32 = 16.0;
const NOTE_GAP: f32 = 4.0;
/// Under the bar.
const DROP: f32 = 8.0;
/// Never nearer the display's edge than this.
const MARGIN: f32 = 8.0;
/// The button's override: a chip between its icon and chevron.
const CHIP_H: f32 = 18.0;
const CHIP_PX: f32 = 6.0;

/// The rows' names, in order.
fn names() -> [&'static str; 5] {
    [
        tr("Resolution"),
        tr("Max resolution"),
        tr("Frame rate"),
        tr("Codec"),
        tr("Quality"),
    ]
}

/// The widest row name. It changes only with the UI language, so the view
/// doesn't shape five labels each time the pointer moves.
fn label_width() -> f32 {
    type Cached = Option<([&'static str; 5], f32)>;
    thread_local! {
        static WIDTH: std::cell::RefCell<Cached> = const { std::cell::RefCell::new(None) };
    }
    let names = names();
    WIDTH.with_borrow_mut(|cached| {
        if let Some((saved, width)) = cached
            && *saved == names
        {
            return *width;
        }
        let style = Paint::new(true, 2.0).row_title();
        let width = names
            .iter()
            .map(|name| surface::measure(name, style).ceil())
            .fold(0.0, f32::max);
        *cached = Some((names, width));
        width
    })
}

/// How wide the override chip is for `reduced`, measured once per text: the
/// 10 Hz dock poll asks for the bar's width and must not reshape it.
fn chip_width(reduced: &str) -> f32 {
    thread_local! {
        static WIDTH: std::cell::RefCell<Option<(String, f32)>> =
            const { std::cell::RefCell::new(None) };
    }
    WIDTH.with_borrow_mut(|cached| {
        if let Some((saved, width)) = cached
            && saved == reduced
        {
            return *width;
        }
        let width = surface::measure(reduced, chip_style()).ceil() + 2.0 * CHIP_PX;
        *cached = Some((reduced.to_owned(), width));
        width
    })
}

fn chip_style() -> rune::TextStyle {
    surface::small().features("'tnum' 1")
}

/// The Options button's width on the bar: its icon and chevron, and the
/// override chip while the recording is reduced.
pub(super) fn button_width(options: RecordOptions) -> f32 {
    let chip = options
        .reduced()
        .map_or(0.0, |reduced| 4.0 + chip_width(&reduced));
    16.0 + toolbar::ICON + chip + 4.0 + toolbar::CHEVRON
}

/// The bar's Options button. While the recording is smaller or choppier than
/// the display (1×, a max resolution, 30 fps, less than High), it says so in
/// a quiet chip, so a recording never comes out reduced unannounced.
pub(super) fn button(p: Paint, bar: &Bar, visible: bool) -> El {
    let k = p.k;
    let reduced = bar.options.reduced();
    let name = match &reduced {
        Some(reduced) => format!("{}: {reduced}", tr("Options")),
        None => tr("Options").to_owned(),
    };
    let mut button = toolbar::menu_button(p, "options", name, visible)
        .transition(Transition::opacity().springs(SpringPair::new(FADE, FADE)))
        .child(
            rune::icon(&rune_theme_opencode::icons::SLIDERS, toolbar::ICON)
                .color(p.text())
                .a11y_hidden(),
        );
    if let Some(reduced) = &reduced {
        button = button.child(
            row()
                .key("reduced")
                .size(chip_width(reduced), CHIP_H)
                .center()
                .radius(k.radius.sm)
                .fill(k.c.layer_02)
                .child(label(reduced, chip_style(), p.muted()))
                .a11y_hidden(),
        );
    }
    button = button.child(toolbar::chevron(p).a11y_hidden());
    if bar.options_open {
        button = button.fill(k.c.pressed);
    }
    if visible {
        button.on_press(|s: &mut PickerState, tx: &mut Tx| {
            let open = s.unified.as_ref().is_some_and(|bar| bar.options_open);
            s.set_options_open(!open);
            tx.animated();
        })
    } else {
        button
    }
}

/// Covers the picker while the Options are open: a press outside them closes
/// them rather than taking a screenshot of whatever is under it.
pub(super) fn scrim(s: &PickerState) -> El {
    let [w, h] = s.scene.size;
    el().key("options-scrim")
        .absolute(0.0, 0.0)
        .size(w, h)
        .cursor(Cursor::Default)
        .a11y_hidden()
        .hit()
        .on_background_press(|s: &mut PickerState, tx: &mut Tx| {
            s.set_options_open(false);
            tx.animated();
        })
}

fn panel_size() -> (f32, f32) {
    (
        2.0 * PAD + label_width() + LABEL_GAP + CONTROL_W,
        2.0 * PAD + 5.0 * ROW_H + 4.0 * ROW_GAP + NOTE_GAP + NOTE_H,
    )
}

fn panel_top(top: f32, bottom: bool, display_h: f32, h: f32) -> f32 {
    let below = top + CAPSULE.island_h + DROP;
    let above = top - DROP - h;
    let max = (display_h - h - MARGIN).max(MARGIN);
    if bottom || (below > max && above >= MARGIN) {
        above.clamp(MARGIN, max)
    } else {
        below.clamp(MARGIN, max)
    }
}

/// The Options, centred horizontally and opening inward from either edge.
pub(super) fn popover(p: Paint, s: &PickerState, bar: &Bar) -> El {
    let k = p.k;
    let [display_w, display_h] = s.scene.size;
    let (w, h) = panel_size();
    let x = ((display_w - w) * 0.5).max(MARGIN).round();
    let y = panel_top(s.bar_place.top(), s.bar_place.bottom(), display_h, h);
    let options = bar.options;
    let [resolution, max_resolution, frame_rate, codec, quality] = names();

    let sizes: Vec<&str> = MaxResolution::ALL
        .iter()
        .map(|size| tr(size.name()))
        .collect();
    let rates = RATES.map(|fps| {
        if fps == 60 {
            tr("60 fps")
        } else {
            tr("30 fps")
        }
    });
    let codecs = RecordingCodec::ALL.map(RecordingCodec::name);
    let qualities: Vec<&str> = RecordingQuality::ALL
        .iter()
        .map(|quality| tr(quality.name()))
        .collect();
    let codec_control = RecordingCodec::ALL.into_iter().enumerate().fold(
        choices(
            codec,
            &codecs,
            position(&RecordingCodec::ALL, options.codec),
        ),
        |control, (index, codec)| {
            control.help(index, format!("{} ({})", codec.name(), tr(codec.hint())))
        },
    );
    let note = row().key("codec-note").h(NOTE_H).center_y().child(
        text(tr(options.codec.hint()))
            .font(p.description())
            .color(p.muted()),
    );

    let mut panel = col()
        .key("record-options")
        .absolute(x, y)
        .size(w, h)
        .padding(PAD)
        .gap(ROW_GAP)
        .radius(CAPSULE.radius)
        .transition(Transition::opacity().springs(SpringPair::new(FADE, FADE)));
    if glass::on() {
        panel = glass::shell(panel, glass::Lift::Card);
    } else {
        panel = panel.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.overlay {
            panel = panel.box_shadow(*shadow);
        }
    }
    panel
        .child(option(
            p,
            "options-resolution",
            resolution,
            picked(
                choices(
                    resolution,
                    &[tr("Retina 2×"), tr("1× (half size)")],
                    Some(usize::from(options.one_x)),
                ),
                p,
                |index| RecordOption::OneX(index == 1),
            ),
        ))
        .child(option(
            p,
            "options-max-resolution",
            max_resolution,
            picked(
                choices(
                    max_resolution,
                    &sizes,
                    position(&MaxResolution::ALL, options.max_resolution),
                ),
                p,
                |index| RecordOption::MaxResolution(MaxResolution::ALL[index]),
            ),
        ))
        .child(option(
            p,
            "options-frame-rate",
            frame_rate,
            picked(
                choices(frame_rate, &rates, position(&RATES, options.fps)),
                p,
                |index| RecordOption::Fps(RATES[index]),
            ),
        ))
        .child(
            col()
                .key("options-codec")
                .gap(NOTE_GAP)
                .child(option(
                    p,
                    "choices",
                    codec,
                    picked(codec_control, p, |index| {
                        RecordOption::Codec(RecordingCodec::ALL[index])
                    }),
                ))
                .child(note.pl(label_width() + LABEL_GAP)),
        )
        .child(option(
            p,
            "options-quality",
            quality,
            picked(
                choices(
                    quality,
                    &qualities,
                    position(&RecordingQuality::ALL, options.quality),
                ),
                p,
                |index| RecordOption::Quality(RecordingQuality::ALL[index]),
            ),
        ))
        .role("group")
        .label(tr("Options"))
        .cursor(Cursor::Default)
        .hit()
        .on_background_press(|_: &mut PickerState| {})
}

fn position<T: PartialEq>(all: &[T], chosen: T) -> Option<usize> {
    all.iter().position(|item| *item == chosen)
}

/// One option's choices, named for assistive technology.
fn choices(name: &str, labels: &[&str], chosen: Option<usize>) -> SegmentedControl {
    SegmentedControl::new(labels, chosen)
        .width(Some(CONTROL_W))
        .label(name)
}

/// `control`, built, with a pick making the choice `option` names.
fn picked(
    control: SegmentedControl,
    p: Paint,
    option: impl Fn(usize) -> RecordOption + Clone + 'static,
) -> El {
    control
        .on_pick(move |s: &mut PickerState, index, tx: &mut Tx| choose(s, option(index), tx))
        .build(p.k)
        .key("control")
}

/// One row: the option's name, and its choices at the panel's right edge.
fn option(p: Paint, key: &'static str, name: &str, control: El) -> El {
    row()
        .key(key)
        .h(ROW_H)
        .center_y()
        .child(
            row()
                .w(label_width() + LABEL_GAP)
                .child(label(name, p.row_title(), p.muted()).a11y_hidden()),
        )
        .child(control)
}

/// Shows the choice at once, and has the controller save it. The bar's
/// override chip, and so its width in the overlay dock, follow.
fn choose(s: &mut PickerState, option: RecordOption, tx: &mut Tx) {
    let Some(bar) = &mut s.unified else {
        return;
    };
    bar.options.set(option);
    (bar.act)(super::unified::BarAction::Option(option));
    s.dock_bar();
    tx.animated();
}
