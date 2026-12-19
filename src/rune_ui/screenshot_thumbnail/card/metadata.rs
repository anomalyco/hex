//! Recording facts stay above the hover treatment. The card owns the
//! accessible name and all pointer interaction.

use rune::{El, el, icon, row, text};

use super::super::Recording;
use super::super::editor::clip::{duration_label, size_label};
use crate::desktop::i18n::tr_fill;
use crate::rune_ui::controls::{CAPSULE, Paint};
use crate::rune_ui::icons::VOLUME;

const TOP: f32 = CAPSULE.row_inset;
const RIGHT: f32 = rune::tok::space::S2;
// Leave 4 pt beyond the dismiss face even when the controls are hidden.
const LEFT_LIMIT: f32 = super::actions::DISMISS_RIGHT + CAPSULE.chip_inset;
const HEIGHT: f32 = 20.0;
const GAP: f32 = 7.0;
const DOT: f32 = 3.0;
const SPEAKER: f32 = 13.0;

pub(super) fn badge(p: Paint, recording: &Recording, w: f32) -> El {
    let available = (w - LEFT_LIMIT - RIGHT).max(0.0);
    let k = p.k;
    let ink = k.c.white;
    let number = |value| {
        text(value)
            .font(p.tabular(k.ty.text_xsmall_medium))
            .color(ink)
            .single_line()
    };
    let mut facts = row()
        .max_w(available)
        .h(HEIGHT)
        .center_y()
        .px(rune::tok::space::S2)
        .gap(GAP)
        .radius(k.radius.md)
        .fill(k.alpha(k.c.black, 0.60));
    if recording.has_audio {
        facts = facts.child(icon(&VOLUME, SPEAKER).color(ink));
    }
    facts = facts.child(number(duration_label(recording.duration_ms)));
    if let Some(bytes) = recording.bytes {
        facts = facts
            .child(
                el().size(DOT, DOT)
                    .radius(DOT / 2.0)
                    .fill(k.alpha(ink, 0.66)),
            )
            .child(number(size_label(bytes)));
    }
    row()
        .absolute(LEFT_LIMIT, TOP)
        .size(available, HEIGHT)
        .clip_rounded(0.0)
        .justify_end()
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
