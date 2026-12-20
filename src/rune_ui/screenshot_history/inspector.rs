//! The time rail's selected capture. The panel owns selection and media
//! lifetime; no file is opened while building the inspector.

use rune::{El, Icon, SurfaceFit, Tx, col, el, icon, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, Slider};
use rune_theme_opencode::icons;

use super::{CaptureKey, Command, Identity, Panel, Shot, layout};
use crate::desktop::{events, i18n::tr};
use crate::rune_ui::controls::{CAPSULE, METRICS, PAUSE, PLAY, Paint};
use crate::rune_ui::icons::{MUTE, VOLUME};
use crate::rune_ui::screenshot_pin::history_pinned;
use crate::rune_ui::screenshot_thumbnail::editor::clip::{duration_label, position_label};

const COMPACT_WIDTH: f32 = 630.;
const VOLUME_WIDTH: f32 = 96.;

static PIN: Icon = Icon {
    name: "hex-history-inspector-pin",
    view: 16.,
    body: r#"<path d="M9 1.5 14.5 7M10 2.5 6 6.5 3.5 6 2 7.5 8.5 14 10 12.5 9.5 10 13.5 6M5.25 10.75 1.5 14.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub(super) fn body(s: &Panel, p: Paint) -> El {
    let Some(shot) = s.selected() else {
        return el();
    };
    let compact = s.size.0 - 2. * CAPSULE.window_inset <= COMPACT_WIDTH;
    let mut pane = col()
        .key("history-inspector")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .px(if compact {
            METRICS.label_gap
        } else {
            METRICS.row_px
        })
        .child(toolbar(s, p, shot, compact))
        .child(preview(s, p, shot));
    if shot.is_recording() {
        pane = pane.child(transport(s, p, shot, compact));
    }
    pane.child(footer(s, p, shot, compact))
}

// A drag, press or keyboard activation can finish after a listing refresh.
fn current(s: &Panel, target: &Identity) -> bool {
    s.inspecting && !s.blocked() && s.selected().is_some_and(|shot| shot.matches(target))
}

fn bar() -> El {
    row()
        .w_full()
        .h(METRICS.header_h)
        .center_y()
        .gap(METRICS.label_gap)
}

fn toolbar(s: &Panel, p: Paint, shot: &Shot, compact: bool) -> El {
    let day = layout::day_label(shot.at_ms, events::now_ms());
    let time = layout::clock(shot.at_ms, true);
    let mut stamp = format!("{day} · {time}");
    if shot.is_recording() {
        stamp.push_str(" · ");
        stamp.push_str(tr("Recording"));
    }
    let target = shot.identity();
    let back = action(
        p,
        &icons::CHEVRON_LEFT,
        tr("Time rail"),
        compact,
        s.blocked(),
        move |s, tx| {
            if current(s, &target) {
                s.back(tx);
            }
        },
    );
    let stamp_area = row().grow(1.).min_w(0.).h_full().center();
    let stamp_area = if s.blocked() {
        stamp_area
    } else {
        stamp_area.window_drag()
    };
    let mut toolbar = bar()
        .key("history-toolbar")
        .child(back.key("history-back"))
        .child(
            stamp_area.child(
                text(stamp)
                    .font(p.tabular(if compact { p.meta() } else { p.row_title() }))
                    .color(p.muted())
                    .truncate(),
            ),
        );
    for (key, glyph, label, delta, edge) in [
        (
            "history-prev",
            &icons::CHEVRON_LEFT,
            tr("Previous capture"),
            -1,
            s.cursor == 0,
        ),
        (
            "history-next",
            &icons::CHEVRON_RIGHT,
            tr("Next capture"),
            1,
            s.cursor + 1 >= s.rows.len(),
        ),
    ] {
        let target = shot.identity();
        toolbar = toolbar.child(
            action(p, glyph, label, true, s.blocked() || edge, move |s, tx| {
                if current(s, &target) {
                    s.navigate(delta, tx);
                }
            })
            .key(key),
        );
    }
    toolbar
}

fn preview(s: &Panel, p: Paint, shot: &Shot) -> El {
    let target = shot.identity();
    let recording = shot.is_recording();
    let mut stage = el()
        .key("history-preview")
        .role("img")
        .label(if recording {
            tr("Recording")
        } else {
            tr("Screenshot")
        })
        .w_full()
        .grow(1.)
        .min_h(0.)
        .center()
        .radius(p.k.radius.lg)
        .clip_rounded(p.k.radius.lg)
        .instant_changes()
        .on_secondary_press(move |s: &mut Panel, _, tx| {
            if current(s, &target) {
                s.command(&target, Command::More, tx);
            }
        });
    if let Some(image) = &s.preview {
        if image.error().is_some() {
            if !s.playback.failed {
                stage = stage.child(
                    text(tr("Couldn't open"))
                        .font(p.description())
                        .color(p.muted()),
                );
            }
        } else if image.is_ready() {
            stage = stage.pixels_fit(image.pixels(), SurfaceFit::Fit);
        }
    }
    if !recording {
        return stage;
    }
    if s.playback.failed {
        return stage.child(
            text(tr("Couldn't open"))
                .role("status")
                .font(p.strong())
                .color(p.text())
                .padding(METRICS.label_gap)
                .radius(p.k.radius.md)
                .fill(p.k.c.bg_base),
        );
    }
    s.playback.frame(stage)
}

fn transport(s: &Panel, p: Paint, shot: &Shot, compact: bool) -> El {
    let playback = &s.playback;
    let target = shot.identity();
    let (glyph, label) = if playback.playing {
        (&PAUSE, tr("Pause"))
    } else {
        (&PLAY, tr("Play"))
    };
    let play = action(p, glyph, label, true, s.blocked(), move |s, tx| {
        if current(s, &target) {
            s.playback.toggle_play(tx);
        }
    })
    .key("history-play");

    let target = shot.identity();
    let duration = playback.duration_ms;
    let position = position_label(playback.at_ms);
    let clock = format!("{position} / {}", duration_label(duration));
    // Keep room for scrubbing on the smallest panels, even with audio controls.
    let elapsed_only =
        compact && s.size.0 - 2. * (CAPSULE.window_inset + METRICS.label_gap) < METRICS.reading_w;
    let seek = Slider::new("history-seek", playback.at_ms as f32)
        .range(0.0..=duration.max(1) as f32)
        .keyboard_step(1000.)
        .label(tr("Playback position"))
        .hide_label()
        .value_text(clock.clone())
        .disabled(s.blocked() || duration == 0)
        .fill()
        .on_change(move |s: &mut Panel, ms, done| {
            if current(s, &target) {
                s.playback.seek(ms.round() as u64, done);
            }
        })
        .build(p.k);
    let bar = row()
        .key("history-transport")
        .w_full()
        .center_y()
        .h(METRICS.row_h)
        .gap(METRICS.label_gap)
        .child(play)
        .child(
            text(if elapsed_only { position } else { clock })
                .font(p.tabular(p.description()))
                .color(p.muted())
                .truncate()
                .a11y_hidden(),
        )
        .child(el().grow(1.).min_w(0.).child(seek));
    if !shot.has_audio {
        return bar;
    }

    let target = shot.identity();
    let (glyph, label) = if playback.muted {
        (&MUTE, tr("Unmute"))
    } else {
        (&VOLUME, tr("Mute"))
    };
    let mute = action(p, glyph, label, true, s.blocked(), move |s, _| {
        if current(s, &target) {
            s.playback.toggle_mute();
        }
    })
    .key("history-mute");
    let target = shot.identity();
    let cancel_target = target.clone();
    let (initial_gain, initial_mute) = (playback.volume, playback.muted);
    let volume = Slider::new("history-volume", playback.volume)
        .label(tr("Sound volume"))
        .hide_label()
        .value_text(format!("{:.0}%", playback.volume * 100.))
        .width(if compact {
            VOLUME_WIDTH / 2.
        } else {
            VOLUME_WIDTH
        })
        .disabled(s.blocked())
        .on_change(move |s: &mut Panel, gain, _| {
            if current(s, &target) {
                s.playback.set_volume(gain);
            }
        })
        .on_cancel(move |s: &mut Panel| {
            if current(s, &cancel_target) {
                s.playback.restore_audio(initial_gain, initial_mute);
            }
        })
        .build(p.k);
    bar.child(mute).child(volume)
}

fn footer(s: &Panel, p: Paint, shot: &Shot, compact: bool) -> El {
    let command =
        |key: &'static str, glyph: &'static Icon, label: &'static str, intent, icon_only| {
            let target = shot.identity();
            action(p, glyph, label, icon_only, s.blocked(), move |s, tx| {
                if current(s, &target) {
                    s.command(&target, intent, tx);
                }
            })
            .key(key)
        };
    let bar = bar().key("history-commands").child(command(
        "history-copy",
        &icons::COPY,
        tr("Copy"),
        Command::Copy,
        compact,
    ));
    let bar = match shot.key {
        CaptureKey::Screenshot(id) => {
            let pinned = history_pinned(id);
            bar.child(command(
                "history-annotate",
                &icons::EDIT,
                tr("Annotate"),
                Command::Annotate,
                compact,
            ))
            .child(command(
                "history-pin",
                if pinned { &icons::CHECK } else { &PIN },
                if pinned {
                    tr("Unpin")
                } else {
                    tr("Pin to screen")
                },
                Command::Pin,
                compact,
            ))
            .child(command(
                "history-more",
                &icons::OUTLINE_DOTS,
                tr("More"),
                Command::More,
                true,
            ))
        }
        CaptureKey::Recording(_) => bar
            .child(command(
                "history-annotate",
                &icons::EDIT,
                tr("Edit recording"),
                Command::EditRecording,
                compact,
            ))
            .child(command(
                "history-reveal",
                &icons::FOLDER,
                tr("Show in Finder"),
                Command::Reveal,
                compact,
            )),
    };
    bar.child(el().grow(1.)).child(command(
        "history-delete",
        &icons::TRASH,
        tr("Remove from history"),
        Command::Remove,
        true,
    ))
}

fn action(
    p: Paint,
    glyph: &'static Icon,
    label: &'static str,
    icon_only: bool,
    disabled: bool,
    press: impl Fn(&mut Panel, &mut Tx) + 'static,
) -> El {
    if icon_only {
        IconButton::new(glyph)
            .variant(IconButtonVariant::Ghost)
            .side(METRICS.row_h_compact)
            .label(label)
            .help(label)
            .disabled(disabled)
            .on_press(press)
            .build(p.k)
    } else {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .leading_with(move |color| icon(glyph, METRICS.icon).color(color).a11y_hidden())
            .disabled(disabled)
            .on_press(press)
            .build(p.k)
    }
}
