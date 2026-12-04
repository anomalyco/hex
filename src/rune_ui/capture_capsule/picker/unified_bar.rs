//! Labs › Unified capture's top-center capture bar view and audio menu (macOS).

#[cfg(target_os = "macos")]
use rune::{Cursor, El, Tx, el, row, text};
#[cfg(not(target_os = "macos"))]
use rune::{El, el};

#[cfg(target_os = "macos")]
use super::super::{
    flow::Mode,
    glass,
    surface::{self, Id},
    toolbar,
    view::{label, mark},
};
use super::PickerState;
use super::unified::Bar;
#[cfg(target_os = "macos")]
use super::{
    FADE,
    unified::{BarAction, BarPurpose},
};
#[cfg(target_os = "macos")]
use crate::app_settings::{RECORD_MICROPHONE_DEFAULT, RECORD_MICROPHONE_NONE};
#[cfg(target_os = "macos")]
use crate::desktop::i18n::tr;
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

#[cfg(not(target_os = "macos"))]
pub(super) fn bar(_p: Paint, _s: &PickerState, _bar: &Bar) -> El {
    el()
}

/// The unified capture bar, centred under the menu bar.
#[cfg(target_os = "macos")]
pub(super) fn bar(p: Paint, s: &PickerState, bar: &Bar) -> El {
    let k = p.k;
    let [w, _] = s.scene.size;
    let visible = s.scene.on && s.aim.as_ref().is_none_or(|aim| aim.drag.is_none());
    let mut island = row()
        .key("unified-island")
        .h(CAPSULE.island_h)
        .px(CAPSULE.chip_inset)
        .gap(2.0)
        .center_y()
        .radius(CAPSULE.radius)
        .token_motion(k.motion.control);
    if glass::on() {
        island = glass::shell(island, glass::Lift::Pill);
    } else {
        island = island.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.overlay {
            island = island.box_shadow(*shadow);
        }
    }
    let purpose = if bar.annotate {
        bar.purpose
    } else {
        BarPurpose::Shot
    };
    island = island.child(close_button(p));
    if bar.annotate {
        island = island.child(purpose_track(p, purpose).ml(toolbar::GROUP_GAP));
    }
    island = island.child(target_track(p, s, purpose).ml(toolbar::GROUP_GAP));
    if bar.annotate && purpose == BarPurpose::Record {
        island = island.child(sound_button(p, bar).ml(toolbar::GROUP_GAP));
    }
    if bar.annotate {
        island = island.child(annotate_button(p).ml(toolbar::GROUP_GAP));
    }
    let island = island
        .role("group")
        .label(tr("Capture bar"))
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
        })
        .opacity(if visible { 1.0 } else { 0.0 })
        .opacity_motion(FADE);
    row()
        .key("unified-bar")
        .absolute(0.0, s.bar_place.top())
        .size(w, CAPSULE.island_h)
        .center()
        .token_motion(k.motion.overlay)
        .child(island)
}

#[cfg(target_os = "macos")]
fn close_button(p: Paint) -> El {
    row()
        .key("close")
        .size(toolbar::TOOL_H, toolbar::TOOL_H)
        .center()
        .radius(toolbar::TOOL_RADIUS)
        .hover(p.k.c.hover)
        .press(p.k.c.pressed)
        .child(
            rune::icon(p.k.glyph.close, toolbar::ICON)
                .color(p.muted())
                .a11y_hidden(),
        )
        .role("button")
        .label(tr("Close"))
        .help(tr("Close"))
        .hit()
        .on_press(|s: &mut PickerState| s.bar_act(BarAction::Close))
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
fn purpose_track(p: Paint, active: BarPurpose) -> El {
    let items = [
        (BarPurpose::Shot, "shot", tr("Screenshot")),
        (BarPurpose::Record, "record", tr("Record")),
    ];
    let widths = items
        .map(|(_, _, name)| surface::measure(name, surface::medium()).ceil() + 2.0 * PURPOSE_PX);
    let (pill_x, pill_w) = match active {
        BarPurpose::Shot => (toolbar::TRACK_PAD, widths[0]),
        BarPurpose::Record => (toolbar::TRACK_PAD + widths[0], widths[1]),
    };
    let mut track = toolbar::track(p, "purpose", tr("Capture")).child(track_pill(
        p,
        "purpose-pill",
        pill_x,
        pill_w,
    ));
    for ((purpose, key, name), width) in items.into_iter().zip(widths) {
        let on = active == purpose;
        let fg = if on { p.text() } else { p.muted() };
        let mut seg = row()
            .key(key)
            .size(width, toolbar::SEGMENT.1)
            .center()
            .radius(toolbar::SEGMENT_RADIUS)
            .child(label(name, surface::medium(), fg).a11y_hidden());
        if !on {
            seg = seg.hover(p.k.c.hover).press(p.k.c.pressed);
        }
        track = track.child(seg.role("radio").label(name).checked(on).hit().on_press(
            move |s: &mut PickerState| {
                s.bar_act(BarAction::Purpose(purpose));
            },
        ));
    }
    track
}

#[cfg(target_os = "macos")]
fn target_track(p: Paint, s: &PickerState, purpose: BarPurpose) -> El {
    let active = s.want.or_else(|| s.aim.as_ref().map(|aim| aim.mode));
    let group_name = match purpose {
        BarPurpose::Shot => tr("Screenshot"),
        BarPurpose::Record => tr("Record"),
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
            .child(mark(Id::Mode(mode), toolbar::KIND_ICON, fg).a11y_hidden());
        if !on {
            seg = seg.hover(p.k.c.hover).press(p.k.c.pressed);
        }
        track = track.child(
            seg.role("radio")
                .label(name)
                .help(name)
                .checked(on)
                .hit()
                .on_press(move |s: &mut PickerState| {
                    s.bar_act(BarAction::Target(mode));
                }),
        );
    }
    track
}

#[cfg(target_os = "macos")]
fn sound_button(p: Paint, bar: &Bar) -> El {
    let microphone = bar.microphone != RECORD_MICROPHONE_NONE;
    let mic_label = match bar.microphone.as_str() {
        RECORD_MICROPHONE_NONE => tr("No microphone"),
        RECORD_MICROPHONE_DEFAULT => tr("Microphone"),
        name => name,
    };
    let name = match (microphone, bar.system_audio) {
        (true, true) => format!("{mic_label}, {}", tr("Computer audio")),
        (true, false) => mic_label.to_owned(),
        (false, true) => tr("Computer audio").to_owned(),
        (false, false) => tr("No microphone").to_owned(),
    };
    let fg = if microphone || bar.system_audio {
        p.text()
    } else {
        p.muted()
    };
    let glyph = if microphone {
        &crate::rune_ui::icons::MIC
    } else {
        &crate::rune_ui::icons::MIC_OFF
    };
    let mut button = toolbar::menu_button(p, "audio", name)
        .child(rune::icon(glyph, toolbar::ICON).color(fg).a11y_hidden());
    if bar.system_audio {
        button = button.child(
            rune::icon(&rune_theme_opencode::icons::WAVEFORM, toolbar::WAVEFORM)
                .color(fg)
                .a11y_hidden(),
        );
    }
    button
        .child(toolbar::chevron(p).a11y_hidden())
        .on_press_tx(|s: &mut PickerState, tx| audio_menu(s, tx))
}

#[cfg(target_os = "macos")]
fn audio_menu(s: &mut PickerState, tx: &mut Tx) {
    let menu = {
        let Some(bar) = &mut s.unified else {
            return;
        };
        let microphones = bar.microphones.as_deref().unwrap_or(&[]);
        let menu = toolbar::audio_popup(&bar.microphone, microphones, bar.system_audio);
        bar.menu_open = true;
        menu
    };
    s.bar_act(BarAction::MenuOpen(true));
    tx.popup_menu(menu, "audio", |s: &mut PickerState, picked, _| {
        if let Some(bar) = &mut s.unified {
            bar.menu_open = false;
        }
        s.bar_act(BarAction::MenuOpen(false));
        let Some(bar) = &mut s.unified else {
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

#[cfg(target_os = "macos")]
fn annotate_button(p: Paint) -> El {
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
    row()
        .key("annotate")
        .h(toolbar::TOOL_H)
        .pl(KEYCAP_INSET)
        .pr(12.0)
        .gap(KEYCAP_INSET)
        .center_y()
        .radius(toolbar::TOOL_RADIUS)
        .hover_group()
        .hover(k.c.hover)
        .press(k.c.pressed)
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
        .help(tr("Hold Shift to annotate"))
        .hit()
        .on_press(|s: &mut PickerState| s.bar_act(BarAction::Annotate))
}
