//! Recording facts sit centred at the card's bottom edge, aligned with the
//! corner buttons, and fade out while the card is active. The card owns the
//! accessible name and all pointer interaction.

use rune::{El, el, icon, row, text};

use super::super::Recording;
use super::super::editor::clip::{duration_label, size_label};
use super::actions::dark_face;
use super::glyphs::{VOLUME, VOLUME_SIZE};
use crate::desktop::i18n::tr_fill;
use crate::rune_ui::controls::{CAPSULE, Paint};

const BOTTOM: f32 = super::actions::CORNER_INSET;
const HEIGHT: f32 = 18.0;
const PAD_X: f32 = CAPSULE.row_inset;
const GAP: f32 = rune::tok::space::S1;
const DOT: f32 = CAPSULE.row_gap;
const MAX_W: f32 = 120.0;

pub(super) fn badge(p: Paint, recording: &Recording, w: f32, h: f32, id: u64) -> El {
    let dark = rune_theme_opencode::kit(true);
    let ink = dark.c.text_base;
    let number = |value| {
        text(value)
            .font(p.tabular(dark.ty.small_medium))
            .color(ink)
            .single_line()
    };
    let available = MAX_W.min((w - 2.0 * BOTTOM).max(0.0));
    let mut facts = dark_face(
        p,
        row()
            .key(format!("card-{id}-badge-pill"))
            .max_w(available)
            .h(HEIGHT)
            .center_y()
            .px(PAD_X)
            .gap(GAP)
            .radius(dark.radius.md),
    )
    .clip_rounded(dark.radius.md);
    if recording.has_audio {
        facts = facts.child(icon(&VOLUME, VOLUME_SIZE).color(ink));
    }
    facts = facts.child(number(duration_label(recording.duration_ms)));
    if let Some(bytes) = recording.bytes {
        facts = facts
            .child(
                el().size(DOT, DOT)
                    .radius(DOT / 2.0)
                    .fill(dark.alpha(ink, 0.66)),
            )
            .child(number(size_label(bytes)));
    }
    row()
        .key(format!("card-{id}-badge"))
        .absolute(0.0, (h - BOTTOM - HEIGHT).max(0.0))
        .size(w, HEIGHT)
        .justify_center()
        .child(facts)
        .a11y_hidden()
}

pub(super) fn label(recording: &Recording) -> String {
    let duration = duration_label(recording.duration_ms);
    let mut name = if recording.has_audio {
        tr_fill("Recording, {}, audio track present", &duration)
    } else {
        tr_fill("Recording, {}, no audio track", &duration)
    };
    if let Some(bytes) = recording.bytes {
        name.push_str(", ");
        name.push_str(&size_label(bytes));
    }
    name
}
