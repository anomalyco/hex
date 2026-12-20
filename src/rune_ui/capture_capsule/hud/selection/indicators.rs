//! Frame-driven indicators shared by setup and recording. No local clock or
//! random source: the host publishes the latest real levels at 140 ms and
//! clears missing/stale levels.

use rune::{Anim, Curve, El, Icon, el, icon, row};

use super::super::contract::{HudMeterLevel, HudSnapshot};
use super::super::icons;
use super::super::setup::metrics::*;
use crate::app_settings::RECORD_MICROPHONE_NONE;
use crate::desktop::i18n::tr;
use crate::rune_ui::controls::Paint;

pub(in super::super) fn scales(peaks: [f32; 5]) -> [f32; 5] {
    const SHAPE: [f32; 5] = [0.46, 0.84, 1.0, 0.72, 0.51];
    std::array::from_fn(|i| {
        let level = if peaks[i].is_finite() {
            peaks[i].clamp(0.0, 1.0)
        } else {
            0.0
        };
        0.16 + level * SHAPE[i]
    })
}

fn channel(p: Paint, glyph: &'static Icon, label: &str, level: HudMeterLevel, reduced: bool) -> El {
    let mut signal = row().gap(BAR_GAP).h(BAR_H).center_y();
    let curve = if reduced {
        Anim::INSTANT
    } else {
        Curve::linear(0.120).into()
    };
    for (i, scale) in scales(level.peaks).into_iter().enumerate() {
        signal = signal.child(
            el().key(format!("bar-{i}"))
                .size(BAR_W, BAR_H * scale)
                .radius(p.k.radius.xs)
                .fill(p.muted())
                .frame_motion(curve),
        );
    }
    row()
        .role("img")
        .label(label)
        .gap(SIGNAL_GAP)
        .center_y()
        .child(icon(glyph, CHANNEL_ICON).color(p.muted()).a11y_hidden())
        .child(signal.a11y_hidden())
}

pub(in super::super) fn meter_top(w: f32, h: f32, count: usize, tag: Option<f32>) -> Option<f32> {
    if count == 0 || w < 68.0 || h < 48.0 {
        return None;
    }
    if tag.is_some_and(|width| w < width + count as f32 * 40.0 + 48.0) {
        return (h >= 80.0).then_some(METER_TOP);
    }
    Some(TAG_INSET)
}

pub(super) fn meters(
    p: Paint,
    hud: &HudSnapshot,
    [x, y, w, h]: [f32; 4],
    tag: Option<f32>,
    reduced: bool,
) -> Option<El> {
    let d = &hud.devices;
    let mic = hud
        .meters
        .microphone
        .filter(|_| d.microphone_on && d.microphone != RECORD_MICROPHONE_NONE);
    let audio = hud
        .meters
        .system_audio
        .filter(|_| d.system_audio && d.system_audio_available);
    let count = usize::from(mic.is_some()) + usize::from(audio.is_some());
    let top = meter_top(w, h, count, tag)?;
    let pad = if w < 140.0 { 3.0 } else { 9.0 };
    let channel_width = CHANNEL_ICON + SIGNAL_GAP + 5.0 * BAR_W + 4.0 * BAR_GAP;
    let width = 2.0 * pad + count as f32 * channel_width + (count - 1) as f32 * CHANNEL_GAP;
    let mut tag = row()
        .key("hud-levels")
        .absolute(x + w - width - TAG_INSET, y + top)
        .size(width, METER_H)
        .center()
        .gap(CHANNEL_GAP)
        .radius(TAG_RADIUS)
        .fill(p.k.alpha(p.k.c.bg_base, 0.94))
        .border(RULE, p.k.c.border_weak);
    if let Some(level) = mic {
        tag = tag.child(channel(p, &icons::MIC, tr("Microphone level"), level, reduced).key("mic"));
    }
    if let Some(level) = audio {
        tag = tag.child(
            channel(
                p,
                &icons::SYSTEM_AUDIO,
                tr("System audio level"),
                level,
                reduced,
            )
            .key("audio"),
        );
    }
    Some(tag)
}
