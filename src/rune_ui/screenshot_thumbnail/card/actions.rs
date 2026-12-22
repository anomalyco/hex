//! Active thumbnail controls. The transparent hit boxes own focus and hover;
//! only their smaller faces paint over the capture.

use rune::{Cursor, El, Icon, Tx, el, icon, row, text};
use rune_theme_opencode::icons;

use super::super::{CardKey, Cards, Entry, files};
use super::{delete_label, drag, edit_label, glyphs, menu};
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::{CAPSULE, METRICS, Paint};

const TARGET: f32 = METRICS.row_h;
const COPY_W: f32 = 92.0;
const PAIR_GAP: f32 = rune::tok::space::S2;
const CORNER: f32 = CAPSULE.row_gap;
pub(super) const CORNER_INSET: f32 = CORNER + (TARGET - CAPSULE.close) * 0.5;
const HELP_DELAY: f64 = 0.4;

enum Face {
    Corner(&'static Icon, f32),
    Edit { recording: bool },
    Trash,
}

/// `reduced` is the system's Reduce Transparency preference, for the picture
/// a drag from a button shows.
pub(super) fn view(
    p: Paint,
    card: &Entry,
    w: f32,
    h: f32,
    confirm_delete: bool,
    reduced: bool,
    save_folder: &str,
) -> El {
    let id = card.id;
    let recording = card.shot.recording.is_some();
    let right = w - CORNER - TARGET;
    let bottom = h - CORNER - TARGET;
    let pair_w = COPY_W + PAIR_GAP + CAPSULE.row_h;
    let copy_x = (w - pair_w) * 0.5;
    let edit_x = copy_x + COPY_W + PAIR_GAP - (TARGET - CAPSULE.row_h) * 0.5;
    let center_y = (h - TARGET) * 0.5;
    let draggable = |target| drag::source(target, p, id, true, reduced);
    let action = |key: &str, label, face, kind| {
        draggable(icon_target(p, label, face))
            .key(format!("card-{id}-{key}"))
            .on_press(move |s: &mut Cards, tx: &mut Tx| s.act(id, kind, tx))
    };
    let top_right = if recording {
        action(
            "play",
            tr("Play"),
            Face::Corner(&glyphs::PLAY, glyphs::PLAY_SIZE),
            CardKey::Play,
        )
    } else {
        action(
            "pin",
            tr("Pin to screen"),
            Face::Corner(&glyphs::PIN, glyphs::PIN_SIZE),
            CardKey::Pin,
        )
    };
    let layer = el()
        .key(format!("actions-{id}"))
        .absolute(0., 0.)
        .size(w, h)
        .child(
            action(
                "dismiss",
                tr("Dismiss"),
                Face::Corner(&glyphs::DISMISS, glyphs::DISMISS_SIZE),
                CardKey::Close,
            )
            .help(card.dismiss_help(save_folder))
            .help_above()
            .absolute(CORNER, CORNER),
        )
        .child(top_right.help_above().absolute(right, CORNER));
    let copied = card
        .note
        .as_ref()
        .is_some_and(|(note, _)| note == files::copied_note(recording));
    let trailing = if recording {
        action(
            "reveal",
            tr("Show in Finder"),
            Face::Corner(&glyphs::FOLDER, glyphs::FOLDER_SIZE),
            CardKey::Reveal,
        )
    } else {
        draggable(icon_target(
            p,
            tr("More"),
            Face::Corner(&icons::OUTLINE_DOTS, CAPSULE.icon),
        ))
        .key(format!("card-more-{id}"))
        .has_popup(rune::HasPopup::Menu)
        .on_press(move |s: &mut Cards, tx: &mut Tx| {
            s.menu = Some(id);
            menu::more(id, tx);
        })
    };
    layer
        .child(
            draggable(copy_target(p, copied))
                .key(format!("card-{id}-copy"))
                .absolute(copy_x, center_y)
                .on_press(move |s: &mut Cards, tx: &mut Tx| s.act(id, CardKey::Copy, tx)),
        )
        .child(
            action(
                "edit",
                edit_label(recording),
                Face::Edit { recording },
                CardKey::Edit,
            )
            .absolute(edit_x, center_y),
        )
        .child(
            action(
                "delete",
                delete_label(confirm_delete),
                Face::Trash,
                CardKey::Trash,
            )
            .absolute(CORNER, bottom),
        )
        .child(trailing.absolute(right, bottom))
}

fn target(p: Paint, label: &'static str, width: f32, face: El) -> El {
    row()
        .size(width, TARGET)
        .center()
        .radius(TARGET * 0.5)
        .role("button")
        .label(label)
        .focusable(true)
        .keyboard_focus_only()
        .focus_ring(2., -2., p.k.c.white)
        .cursor(Cursor::Default)
        .hover_group()
        .press_brightness(0.87)
        .child(face.a11y_hidden())
}

pub(super) fn dark_face(p: Paint, face: El) -> El {
    let dark = rune_theme_opencode::kit(true);
    face.fill(dark.alpha(dark.c.layer_01, 0.82))
        .border(p.hair, dark.light(0.16))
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

fn icon_target(p: Paint, label: &'static str, style: Face) -> El {
    let (glyph, size, side) = match style {
        Face::Corner(glyph, size) => (glyph, size, CAPSULE.close),
        Face::Edit { recording: true } => (&glyphs::SCISSORS, glyphs::SCISSORS_SIZE, CAPSULE.row_h),
        Face::Edit { recording: false } => (&glyphs::PENCIL, glyphs::PENCIL_SIZE, CAPSULE.row_h),
        Face::Trash => (&glyphs::TRASH, glyphs::TRASH_SIZE, CAPSULE.row_h),
    };
    let face = el().size(side, side).radius(side * 0.5).center();
    let face = match style {
        Face::Corner(..) | Face::Trash => {
            let dark = rune_theme_opencode::kit(true);
            dark_face(p, face)
                .group_fill(dark.c.layer_03)
                .child(icon(glyph, size).color(dark.c.text_base))
        }
        Face::Edit { .. } => {
            let k = p.k;
            let face = face
                .fill(k.alpha(k.c.white, 0.94))
                .group_fill(k.c.white)
                .child(icon(glyph, size).color(k.c.black));
            soft_shadow(face)
        }
    };
    target(p, label, TARGET, face)
        .help(label)
        .help_delay(HELP_DELAY)
}

fn copy_target(p: Paint, copied: bool) -> El {
    // The pill stays white over both light and dark captures.
    let k = rune_theme_opencode::kit(false);
    let (label, glyph, ink) = if copied {
        (tr("Copied"), &icons::CHECK, k.c.success.fg)
    } else {
        (tr("Copy"), &icons::COPY, k.c.text_base)
    };
    let face = row()
        .size(COPY_W, CAPSULE.row_h)
        .radius(CAPSULE.row_h * 0.5)
        .center()
        .gap(CAPSULE.icon_gap)
        .fill(k.c.white)
        .group_fill(k.c.bg_base)
        .child(icon(glyph, CAPSULE.icon).color(ink))
        .child(
            text(label)
                .font(p.strong())
                .color(k.c.text_base)
                .single_line(),
        );
    target(p, label, COPY_W, soft_shadow(face))
}
