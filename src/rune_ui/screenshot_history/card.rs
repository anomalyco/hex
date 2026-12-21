//! Visible capture cells. Only the inspector needs the original image.
use std::time::Duration;

use rune::{Cursor, El, Icon, ImageLimits, SurfaceFit, Tx, col, el, icon, row, text};
use rune_theme_opencode::icons;

use super::{CaptureKey, Command, Panel, Shot, layout, view};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint};
use crate::rune_ui::icons::VOLUME;
use crate::rune_ui::screenshot_pin::history_pinned;
use crate::rune_ui::screenshot_thumbnail::editor::clip::duration_label;

const THUMB_LIMIT: usize = 64;
const CAPTION_GAP: f32 = 7.;
const CAPTION_H: f32 = 18.;
const TARGET: f32 = METRICS.row_h;
const CORNER: f32 = CAPSULE.row_gap;
const COPY_W: f32 = 4. * rune::tok::space::S6;
const SCISSORS_SIZE: f32 = 18.;

static PIN: Icon = Icon {
    name: "hex-pin",
    view: 16.,
    body: r#"<path d="M9 1.5 14.5 7M10 2.5 6 6.5 3.5 6 2 7.5 8.5 14 10 12.5 9.5 10 13.5 6M5.25 10.75 1.5 14.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

static SCISSORS: Icon = Icon {
    name: "hex-history-scissors",
    view: 16.,
    body: r#"<path d="M5.5 4.5a2.1 2.1 0 1 1-4.2 0 2.1 2.1 0 1 1 4.2 0ZM5.5 11.5a2.1 2.1 0 1 1-4.2 0 2.1 2.1 0 1 1 4.2 0ZM5 5.9l9.6 6.2M5 10.1l9.6-6.2" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

pub(super) fn tile(s: &Panel, p: Paint, at: usize, w: f32, h: f32) -> El {
    let shot = &s.rows[at];
    let key = shot.key;
    let pinned = match key {
        CaptureKey::Screenshot(id) => history_pinned(id),
        CaptureKey::Recording(_) => false,
    };
    let time = layout::clock(shot.at_ms, true);
    let mut caption = row()
        .size(w, CAPTION_H)
        .center_y()
        .px(2.)
        .gap(CAPSULE.row_inset)
        .child(
            text(time.clone())
                .font(p.tabular(p.description()))
                .color(p.muted())
                .single_line(),
        );
    if pinned {
        caption = caption.child(icon(&PIN, 13.).color(p.muted()));
    }

    let blocked = s.blocked();
    let active = s.menu == Some(key)
        || (s.menu.is_none() && !blocked && (s.hovered == Some(key) || s.focused == Some(key)));
    let target = shot.identity();
    let secondary = target.clone();
    let mut card = thumbnail(s, shot, p, w, h)
        .key(view::key(key))
        .role("button")
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2., 2., p.k.c.border_focus)
        .disabled(blocked)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut Panel, tx: &mut Tx| s.command(&target, Command::Inspect, tx))
        .on_secondary_press(move |s: &mut Panel, _, tx| s.command(&secondary, Command::More, tx))
        .on_hover_change(move |s: &mut Panel, on, tx| {
            if on && s.menu.is_none() {
                s.hovered = Some(key);
            } else if s.hovered == Some(key) {
                s.hovered = None;
            }
            tx.wake_after(Duration::ZERO);
        })
        .on_focus_within_change(move |s: &mut Panel, on, tx| {
            if on && !s.blocked() && s.rows.get(at).is_some_and(|row| row.key == key) {
                s.focused = Some(key);
                s.hovered = None;
                if s.cursor != at {
                    s.select(at);
                }
            } else if s.focused == Some(key) {
                s.focused = None;
            }
            tx.wake_after(Duration::ZERO);
        })
        .hit();
    let mut edge = el()
        .absolute(0., 0.)
        .size(w, h)
        .radius(p.k.radius.xl)
        .border(p.hair, p.k.c.border_weak);
    if active {
        edge = edge.backdrop_blur(2.4).fill(p.k.alpha(p.k.c.black, 0.35));
    }
    card = card.child(edge);
    let kind = if shot.is_recording() {
        let duration = duration_label(shot.duration_ms);
        card = card.child(badge(p, w, &duration, shot.has_audio));
        let audio = if shot.has_audio {
            format!(" · {}", tr("Audio"))
        } else {
            String::new()
        };
        format!("{} · {duration}{audio}", tr("Recording"))
    } else {
        tr("Screenshot").to_owned()
    };
    card = card.label(format!("{} · {kind} · {time}", tr("Inspect")));
    if active {
        card = card.child(actions(p, shot, pinned, w, h));
    }
    col()
        .size(w, h + CAPTION_GAP + CAPTION_H)
        .gap(CAPTION_GAP)
        .child(card)
        .child(caption.a11y_hidden())
}

fn thumbnail(s: &Panel, shot: &Shot, p: Paint, w: f32, h: f32) -> El {
    let layer = || el().absolute(0., 0.).size(w, h).radius(p.k.radius.xl);
    let mut card = el().size(w, h).radius(p.k.radius.xl).fill(p.k.c.layer_02);
    let mut thumbs = s.thumbs.borrow_mut();
    let image = if let Some(i) = thumbs.iter().position(|(key, _)| *key == shot.key) {
        thumbs.remove(i).unwrap().1
    } else {
        let Some(cache) = &s.images else { return card };
        // One fixed decode per key across column changes and window resizes.
        cache.file_scaled_with_limits(
            &shot.thumbnail,
            256.,
            2.,
            ImageLimits::new()
                .with_max_side(512)
                .with_first_frame_only(true),
        )
    };
    if image.error().is_some() {
        card = card.child(
            layer().center().px(METRICS.label_gap).child(
                text(tr("Couldn't open"))
                    .font(p.description())
                    .color(p.muted()),
            ),
        );
    } else if let Some([iw, ih]) = image.size()
        && (iw as f32 * h - ih as f32 * w).abs() > ih as f32
    {
        // Blur only the spare space behind a portrait or wide frame.
        card = card
            .pixels_fit(image.pixels(), SurfaceFit::Fill)
            .child(
                layer()
                    .backdrop_blur(14.)
                    .fill(p.k.alpha(p.k.c.black, 0.26)),
            )
            .child(layer().pixels_fit(image.pixels(), SurfaceFit::Fit));
    } else {
        // Pixels keeps the decode alive for the mounted cell even if scrolling
        // evicts its Image from the LRU before the worker finishes.
        card = card.pixels_fit(image.pixels(), SurfaceFit::Fit);
    }
    thumbs.push_front((shot.key, image));
    thumbs.truncate(THUMB_LIMIT);
    card
}

fn badge(p: Paint, w: f32, duration: &str, audio: bool) -> El {
    let mut pill = row()
        .h(20.)
        .px(CAPSULE.row_inset)
        .gap(4.)
        .center_y()
        .radius(p.k.radius.md)
        .fill(p.k.alpha(p.k.c.black, 0.6));
    if audio {
        pill = pill.child(icon(&VOLUME, 13.).color(p.k.c.white));
    }
    row()
        .absolute(0., CAPTION_GAP)
        .w(w - CAPTION_GAP)
        .justify_end()
        .child(
            pill.child(
                text(duration.to_owned())
                    .font(p.tabular(p.k.ty.small_medium))
                    .color(p.k.c.white)
                    .single_line(),
            ),
        )
        .a11y_hidden()
}

fn actions(p: Paint, shot: &Shot, pinned: bool, w: f32, h: f32) -> El {
    let right = w - TARGET - CORNER;
    let bottom = h - TARGET - CORNER;
    let middle = (w - TARGET) * 0.5;
    let mut bar = el().absolute(0., 0.).size(w, h);
    if !shot.is_recording() {
        let label = if pinned {
            tr("Unpin")
        } else {
            tr("Pin to screen")
        };
        bar = bar.child(
            control(p, shot, Command::Pin, label, &PIN, CAPSULE.close).absolute(right, CORNER),
        );
    }
    let (edit, last) = if shot.is_recording() {
        (
            (Command::EditRecording, tr("Edit recording"), &SCISSORS),
            (Command::Reveal, tr("Show in Finder"), &icons::FOLDER),
        )
    } else {
        (
            (Command::Annotate, tr("Annotate"), &icons::PENCIL_LINE),
            (Command::More, tr("More"), &icons::OUTLINE_DOTS),
        )
    };
    let copy_y = ((h - 2. * TARGET) * 0.5).max(CORNER);
    let edit_y = copy_y + TARGET;
    let copy = tr("Copy");
    let preferred = if copy.chars().count() > 7 {
        5. * rune::tok::space::S6
    } else {
        COPY_W
    };
    let copy_w = if w >= preferred + 2. * (TARGET + CORNER) {
        preferred
    } else {
        TARGET
    };
    bar.child(
        control(p, shot, Command::Copy, copy, &icons::COPY, copy_w)
            .absolute((w - copy_w) * 0.5, copy_y),
    )
    .child(control(p, shot, edit.0, edit.1, edit.2, CAPSULE.row_h).absolute(middle, edit_y))
    .child(
        control(
            p,
            shot,
            Command::Remove,
            tr("Remove from history"),
            &icons::TRASH,
            CAPSULE.row_h,
        )
        .absolute(CORNER, bottom),
    )
    .child(control(p, shot, last.0, last.1, last.2, CAPSULE.close).absolute(right, bottom))
}

// White controls share a quiet shadow regardless of the desktop appearance.
fn soft_shadow(mut face: El) -> El {
    let k = rune_theme_opencode::kit(false);
    for mut shadow in k.shadow_layers(&k.elevation.raised) {
        shadow.color = shadow.color.alpha(shadow.color.a * 0.5);
        face = face.box_shadow(shadow);
    }
    face
}

fn control(
    p: Paint,
    shot: &Shot,
    command: Command,
    label: &'static str,
    glyph: &'static Icon,
    width: f32,
) -> El {
    let copy = command == Command::Copy;
    let remove = command == Command::Remove;
    let c = p.k.c;
    let light = rune_theme_opencode::kit(false);
    let (fill, hover, ink) = if remove {
        (p.k.alpha(c.black, 0.44), c.black, c.white)
    } else if copy {
        (light.c.white, light.c.bg_base, light.c.text_base)
    } else {
        (p.k.alpha(c.white, 0.94), c.white, c.black)
    };
    let height = if copy { CAPSULE.header_h } else { width };
    let icon_size = if command == Command::EditRecording {
        SCISSORS_SIZE
    } else {
        CAPSULE.icon
    };
    let mut face = row()
        .size(width, height)
        .radius(height * 0.5)
        .fill(fill)
        .group_fill(hover)
        .center()
        .gap(CAPSULE.icon_gap)
        .child(icon(glyph, icon_size).color(ink));
    if remove {
        face = face.border(p.hair, p.k.light(0.24));
    } else {
        if copy && width > TARGET {
            face = face.child(text(label).font(p.strong()).color(ink).single_line());
        }
        face = soft_shadow(face);
    }
    let target = shot.identity();
    let secondary = target.clone();
    row()
        .key(format!("{}-{command:?}", view::key(shot.key)).to_ascii_lowercase())
        .size(width.max(TARGET), TARGET)
        .center()
        .radius(TARGET * 0.5)
        .role("button")
        .label(label)
        .help(label)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2., -2., c.white)
        .hover_group()
        .press_brightness(0.87)
        .on_press(move |s: &mut Panel, tx: &mut Tx| s.command(&target, command, tx))
        .on_secondary_press(move |s: &mut Panel, _, tx| s.command(&secondary, Command::More, tx))
        .child(face)
        .hit()
}
