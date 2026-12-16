//! Labs › Unified capture's selection toolbar view and audio menu (macOS).
//! Its Options are [`super::unified_options`].

#[cfg(target_os = "macos")]
use rune::{Cursor, El, SpringPair, Transition, Tx, el, row, text};
#[cfg(not(target_os = "macos"))]
use rune::{El, el};

#[cfg(target_os = "macos")]
use super::super::{
    flow::Mode,
    surface::{self, Id},
    toolbar,
    view::{label, mark},
};
use super::PickerState;
use super::unified::Bar;
#[cfg(target_os = "macos")]
use super::{
    FADE,
    unified::{BarAction, Purpose, text_enabled},
};
#[cfg(target_os = "macos")]
use crate::desktop::i18n::{tr, tr_fill};
#[cfg(target_os = "macos")]
use crate::rune_ui::controls::CAPSULE;
use crate::rune_ui::controls::Paint;

#[cfg(target_os = "macos")]
const KEYCAP: f32 = 20.0;
/// The keycap sits concentric in its 32 pt button: radius 10 - 6 = `radius.sm`.
#[cfg(target_os = "macos")]
const KEYCAP_INSET: f32 = (toolbar::TOOL_H - KEYCAP) * 0.5;
#[cfg(target_os = "macos")]
const PURPOSE_PX: f32 = 12.0;
/// The compact timer toggle: its padding, icon, and the gap to its duration.
#[cfg(target_os = "macos")]
const TIMER_PX: f32 = 8.0;
#[cfg(target_os = "macos")]
const TIMER_GAP: f32 = 4.0;
#[cfg(target_os = "macos")]
const TIMER_ICON: f32 = toolbar::KIND_ICON;

/// These four labels change only with the UI language, and Text only exists in
/// developer builds. In particular the 10 Hz dock poll must not reshape them to
/// rediscover an unchanged width.
#[cfg(target_os = "macos")]
fn label_widths() -> [f32; 4] {
    type Cached = Option<([&'static str; 4], [f32; 4])>;
    thread_local! {
        static WIDTHS: std::cell::RefCell<Cached> = const { std::cell::RefCell::new(None) };
    }
    let labels = [tr("Screenshot"), tr("Record"), tr("Text"), tr("Annotate")];
    WIDTHS.with_borrow_mut(|cached| {
        if let Some((saved, widths)) = cached
            && *saved == labels
        {
            return *widths;
        }
        let widths = std::array::from_fn(|i| {
            let style = if i == 3 {
                Paint::new(true, 2.0).row_title()
            } else {
                surface::medium()
            };
            surface::measure(labels[i], style).ceil()
        });
        *cached = Some((labels, widths));
        widths
    })
}

/// Left to right when stills are available. Text remains developer-only.
#[cfg(target_os = "macos")]
pub(super) fn purposes(recording: bool, text: bool) -> &'static [Purpose] {
    const SHOT: &[Purpose] = &[Purpose::Shot];
    const SHOT_RECORD: &[Purpose] = &[Purpose::Shot, Purpose::Record];
    const SHOT_TEXT: &[Purpose] = &[Purpose::Shot, Purpose::Text];
    const ALL: &[Purpose] = &[Purpose::Shot, Purpose::Record, Purpose::Text];
    match (recording, text) {
        (true, true) => ALL,
        (true, false) => SHOT_RECORD,
        (false, true) => SHOT_TEXT,
        (false, false) => SHOT,
    }
}

/// A recording-only bar needs no switcher, even in developer builds.
#[cfg(target_os = "macos")]
fn choices(bar: &Bar) -> &'static [Purpose] {
    if bar.controls.stills {
        purposes(bar.controls.recording, text_enabled())
    } else if bar.controls.recording {
        &[Purpose::Record]
    } else {
        &[]
    }
}

/// `purpose`'s segment width: its cached label plus the padding either side.
#[cfg(target_os = "macos")]
fn purpose_width(purpose: Purpose, widths: [f32; 4]) -> f32 {
    let label = match purpose {
        Purpose::Shot => widths[0],
        Purpose::Record => widths[1],
        Purpose::Text => widths[2],
    };
    label + 2.0 * PURPOSE_PX
}

/// Whether the bar's opt-in timer control shows: developer builds only, in
/// Screenshot mode, and only when a delay is configured (zero is Off).
#[cfg(target_os = "macos")]
fn shows_timer(bar: &Bar) -> bool {
    crate::dev_build::is_dev_build()
        && bar.controls.stills
        && bar.purpose == Purpose::Shot
        && bar.timer_seconds > 0
}

#[cfg(target_os = "macos")]
fn timer_label(seconds: u32) -> String {
    tr_fill("{}s", &seconds.to_string())
}

/// The duration label's width, measured once per text so the 10 Hz dock poll
/// never reshapes it.
#[cfg(target_os = "macos")]
fn timer_label_width(label: &str) -> f32 {
    type Cached = Option<(String, f32)>;
    thread_local! {
        static WIDTH: std::cell::RefCell<Cached> = const { std::cell::RefCell::new(None) };
    }
    WIDTH.with_borrow_mut(|cached| {
        if let Some((saved, width)) = cached
            && saved == label
        {
            return *width;
        }
        let width = surface::measure(label, Paint::new(true, 2.0).clock()).ceil();
        *cached = Some((label.to_owned(), width));
        width
    })
}

#[cfg(target_os = "macos")]
fn timer_width(bar: &Bar) -> f32 {
    if !shows_timer(bar) {
        return 0.0;
    }
    2.0 * TIMER_PX + TIMER_ICON + TIMER_GAP + timer_label_width(&timer_label(bar.timer_seconds))
}

#[cfg(target_os = "macos")]
fn purpose_name(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Shot => tr("Screenshot"),
        Purpose::Record => tr("Record"),
        Purpose::Text => tr("Text"),
    }
}

#[cfg(target_os = "macos")]
fn purpose_key(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Shot => "shot",
        Purpose::Record => "record",
        Purpose::Text => "text",
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn bar(_p: Paint, _s: &PickerState, _bar: &Bar) -> El {
    el()
}

/// Width of `unified-island` in points for its current controls, so the dock
/// claim reflects the actual pill rather than a fixed wide toolbar box.
#[cfg(target_os = "macos")]
pub(super) fn bar_width(bar: &Bar) -> f32 {
    let group_step = 2.0 + toolbar::GROUP_GAP;
    let target_w = 2.0 * toolbar::TRACK_PAD + 3.0 * toolbar::SEGMENT.0;
    let widths = label_widths();
    let mut w = 2.0 * CAPSULE.chip_inset + toolbar::TOOL_H;
    if choices(bar).len() > 1 {
        let track_w = choices(bar)
            .iter()
            .map(|&purpose| purpose_width(purpose, widths))
            .sum::<f32>()
            + 2.0 * toolbar::TRACK_PAD;
        w += group_step + track_w;
    }
    w += group_step + target_w;
    if shows_timer(bar) {
        w += group_step + timer_width(bar);
    }
    if bar.shown_purpose() == Purpose::Record {
        let wave_w = if bar.system_audio {
            4.0 + toolbar::WAVEFORM
        } else {
            0.0
        };
        w += group_step + 16.0 + toolbar::ICON + wave_w + 4.0 + toolbar::CHEVRON;
        w += 2.0 + super::unified_options::button_width(bar.options);
    }
    if bar.annotate {
        let annotate_w = 2.0 * KEYCAP_INSET + KEYCAP + widths[3] + 12.0;
        w += group_step + annotate_w;
    }
    w
}

/// The unified capture bar, centred horizontally on the active display.
#[cfg(target_os = "macos")]
pub(super) fn bar(p: Paint, s: &PickerState, bar: &Bar) -> El {
    let k = p.k;
    let [w, _] = s.scene.size;
    let visible = s.bar_visible();
    let purpose = bar.shown_purpose();
    let mut island = toolbar::island_shell(p, "unified-island")
        .clip_rounded(CAPSULE.radius)
        .token_motion(k.motion.control)
        .child(close_button(p, visible));
    if choices(bar).len() > 1 {
        island =
            island.child(purpose_track(p, purpose, choices(bar), visible).ml(toolbar::GROUP_GAP));
    }
    island = island.child(target_track(p, s, purpose, visible).ml(toolbar::GROUP_GAP));
    if shows_timer(bar) {
        island = island.child(timer_button(p, bar, visible).ml(toolbar::GROUP_GAP));
    }
    if purpose == Purpose::Record {
        island = island
            .child(sound_button(p, bar, visible).ml(toolbar::GROUP_GAP))
            .child(super::unified_options::button(p, bar, visible));
    }
    if bar.annotate {
        island = island.child(annotate_button(p, visible).ml(toolbar::GROUP_GAP));
    }
    let mut island = island
        .role("group")
        .label(tr("Capture bar"))
        .opacity(if visible { 1.0 } else { 0.0 })
        .opacity_motion(FADE);
    if visible {
        island = island
            .hit()
            .cursor(Cursor::Default)
            .on_background_press(|_: &mut PickerState| {})
            .on_hover_change(|s: &mut PickerState, inside, tx| {
                if let Some(bar) = &mut s.unified
                    && bar.over != inside
                {
                    bar.over = inside;
                    tx.instant();
                }
            });
    }
    row()
        .key("unified-bar")
        .absolute(0.0, s.bar_place.top())
        .size(w, CAPSULE.island_h)
        .center()
        .token_motion(k.motion.overlay)
        .child(island)
}

#[cfg(target_os = "macos")]
fn close_button(p: Paint, visible: bool) -> El {
    let button = toolbar::close_item(p, visible);
    if visible {
        button.on_press(|s: &mut PickerState| s.bar_act(BarAction::Close))
    } else {
        button
    }
}

#[cfg(target_os = "macos")]
fn track_pill(p: Paint, key: &'static str, x: f32, w: f32) -> El {
    let c = &p.k.c;
    el().key(key)
        .absolute(x, toolbar::TRACK_PAD)
        .size(w, toolbar::SEGMENT.1)
        .radius(toolbar::SEGMENT_RADIUS)
        .fill(c.bg_base)
        .box_shadow(rune::Shadow {
            spread: 0.5,
            color: c.border_strong,
            ..Default::default()
        })
        .token_motion(p.k.motion.control)
        .a11y_hidden()
}

#[cfg(target_os = "macos")]
fn purpose_track(p: Paint, active: Purpose, items: &[Purpose], visible: bool) -> El {
    let widths = label_widths();
    let mut pill_x = toolbar::TRACK_PAD;
    let mut pill_w = items
        .first()
        .map_or(0.0, |&purpose| purpose_width(purpose, widths));
    for &purpose in items {
        if purpose == active {
            pill_w = purpose_width(purpose, widths);
            break;
        }
        pill_x += purpose_width(purpose, widths);
    }
    let mut track = toolbar::track(p, "purpose", tr("Capture")).child(track_pill(
        p,
        "purpose-pill",
        pill_x,
        pill_w,
    ));
    for &purpose in items {
        let width = purpose_width(purpose, widths);
        let name = purpose_name(purpose);
        let on = active == purpose;
        let fg = if on { p.text() } else { p.muted() };
        let mut seg = row()
            .key(purpose_key(purpose))
            .size(width, toolbar::SEGMENT.1)
            .center()
            .radius(toolbar::SEGMENT_RADIUS)
            .child(label(name, surface::medium(), fg).a11y_hidden())
            .role("radio")
            .label(name)
            .checked(on);
        if visible {
            if !on {
                seg = seg.hover(p.k.c.hover).press(p.k.c.pressed);
            }
            seg = seg.hit().on_press(move |s: &mut PickerState| {
                s.bar_act(BarAction::Purpose(purpose));
            });
        }
        track = track.child(seg);
    }
    track
}

#[cfg(target_os = "macos")]
fn target_track(p: Paint, s: &PickerState, purpose: Purpose, visible: bool) -> El {
    let active = s.want.or_else(|| s.aim.as_ref().map(|aim| aim.mode));
    let group_name = match purpose {
        Purpose::Shot => tr("Screenshot"),
        Purpose::Record => tr("Record"),
        Purpose::Text => tr("Text"),
    };
    let items = [
        (Mode::Area, "area", tr("Area")),
        (Mode::Window, "window", tr("Window")),
        (Mode::Screen, "screen", tr("Full screen")),
    ];
    let mut track = toolbar::track(p, "targets", group_name);
    if let Some(index) = items.iter().position(|(mode, ..)| active == Some(*mode)) {
        let x = toolbar::TRACK_PAD + index as f32 * toolbar::SEGMENT.0;
        track = track.child(track_pill(p, "target-pill", x, toolbar::SEGMENT.0));
    }
    for (mode, key, name) in items {
        let on = active == Some(mode);
        let fg = if on { p.text() } else { p.muted() };
        let mut seg = row()
            .key(key)
            .size(toolbar::SEGMENT.0, toolbar::SEGMENT.1)
            .center()
            .radius(toolbar::SEGMENT_RADIUS)
            .child(mark(Id::Mode(mode), toolbar::KIND_ICON, fg).a11y_hidden())
            .role("radio")
            .label(name)
            .help(name)
            .checked(on);
        if visible {
            if !on {
                seg = seg.hover(p.k.c.hover).press(p.k.c.pressed);
            }
            seg = seg.hit().on_press(move |s: &mut PickerState| {
                s.bar_act(BarAction::Target(mode));
            });
        }
        track = track.child(seg);
    }
    track
}

#[cfg(target_os = "macos")]
fn sound_button(p: Paint, bar: &Bar, visible: bool) -> El {
    let button = toolbar::sound_item(p, &bar.microphone, bar.system_audio, None, visible)
        .transition(Transition::opacity().springs(SpringPair::new(FADE, FADE)));
    if visible {
        button.on_press(|s: &mut PickerState, tx: &mut Tx| audio_menu(s, tx))
    } else {
        button
    }
}

#[cfg(target_os = "macos")]
fn audio_menu(s: &mut PickerState, tx: &mut Tx) {
    if !s.bar_visible() {
        return;
    }
    let session_id = s.session_id;
    let menu = {
        let Some(bar) = &mut s.unified else {
            return;
        };
        let microphones = bar.microphones.get_or_insert_with(bar.load_microphones);
        toolbar::audio_popup(&bar.microphone, microphones, bar.system_audio)
    };
    // AppKit positions this row over the anchor. Align the last row
    // with a bottom bar so the rest of the native menu opens upward.
    let menu = if s.bar_place.bottom()
        && let Some(rune::PopupEntry::Item(last)) = menu.entries().last()
    {
        let id = last.id().to_owned();
        menu.selected(id)
    } else {
        menu
    };
    s.set_unified_menu(true);
    tx.popup_menu(menu, "audio", move |s: &mut PickerState, picked, _| {
        if let Some(bar) = &mut s.unified {
            bar.over = false;
        }
        s.set_unified_menu(false);
        if s.session_id != session_id || !s.bar_visible() {
            return;
        }
        let Some(bar) = s
            .unified
            .as_mut()
            .filter(|bar| bar.shown_purpose() == Purpose::Record)
        else {
            return;
        };
        let action = match toolbar::audio_choice(picked, bar.system_audio) {
            Some(toolbar::AudioChoice::SystemAudio(on)) => {
                bar.system_audio = on;
                BarAction::SystemAudio(on)
            }
            Some(toolbar::AudioChoice::Microphone(name)) => {
                bar.microphone.clone_from(&name);
                BarAction::Microphone(name)
            }
            None => return,
        };
        s.bar_act(action);
    });
}

/// The compact timer toggle: its icon and duration, lit while armed for this
/// picker session. Its size never changes with the armed state, so toggling it
/// moves nothing on the bar.
#[cfg(target_os = "macos")]
fn timer_button(p: Paint, bar: &Bar, visible: bool) -> El {
    let k = p.k;
    let duration = timer_label(bar.timer_seconds);
    let name = format!("{} {}", tr("Timer"), duration);
    let armed = bar.timer_armed;
    let fg = if armed { p.accent() } else { p.muted() };
    let mut button = row()
        .key("timer")
        .h(toolbar::TOOL_H)
        .px(TIMER_PX)
        .gap(TIMER_GAP)
        .center_y()
        .radius(toolbar::TOOL_RADIUS)
        .child(
            rune::icon(&crate::rune_ui::icons::TIMER, TIMER_ICON)
                .color(fg)
                .a11y_hidden(),
        )
        .child(text(duration).font(p.clock()).color(fg).a11y_hidden())
        .role("button")
        .label(name.clone())
        .help(name)
        .checked(armed);
    if armed {
        button = button.fill(k.alpha(k.c.text_accent, 0.14));
    }
    if visible {
        button = button
            .hover(k.c.hover)
            .press(k.c.pressed)
            .hit()
            .on_press(toggle_timer);
    }
    button
}

#[cfg(target_os = "macos")]
fn toggle_timer(s: &mut PickerState, tx: &mut Tx) {
    let armed = {
        let Some(bar) = &mut s.unified else {
            return;
        };
        if !shows_timer(bar) {
            return;
        }
        bar.timer_armed = !bar.timer_armed;
        bar.timer_armed
    };
    s.bar_act(BarAction::Timer(armed));
    tx.instant();
}

#[cfg(target_os = "macos")]
fn annotate_button(p: Paint, visible: bool) -> El {
    let k = p.k;
    let keycap = row()
        .size(KEYCAP, KEYCAP)
        .center()
        .radius(k.radius.sm)
        .fill(k.c.layer_02)
        .a11y_hidden()
        .child(
            text("⇧")
                .font(k.ty.small_medium)
                .color(p.muted())
                .group_color(p.text()),
        );
    let mut button = row()
        .key("annotate")
        .h(toolbar::TOOL_H)
        .pl(KEYCAP_INSET)
        .pr(12.0)
        .gap(KEYCAP_INSET)
        .center_y()
        .radius(toolbar::TOOL_RADIUS)
        .hover_group()
        .child(keycap)
        .child(
            text(tr("Annotate"))
                .font(p.row_title())
                .color(p.muted())
                .group_color(p.text())
                .a11y_hidden(),
        )
        .role("button")
        .label(tr("Annotate"))
        .help(tr("Hold Shift to annotate"));
    if visible {
        button = button
            .hover(k.c.hover)
            .press(k.c.pressed)
            .hit()
            .on_press(|s: &mut PickerState| s.bar_act(BarAction::Annotate));
    }
    button
}
