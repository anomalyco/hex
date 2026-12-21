//! Read only the recording worker's bounded, sanitized display feed. All
//! coordinates are already relative to the selection, in logical points.
use std::time::Duration;

use rune::{El, Tx, el, row, text};

use super::{HudSnapshot, Paint};
use crate::rune_ui::capture_capsule::ink;
use crate::screenshots::hud_effects::{self, CLICK_PULSE_MS, INK_WIDTH_PT, LiveEffects};

// Match HudFxRenderer.swift in logical points before its output scaling.
const PULSE_NS: u64 = CLICK_PULSE_MS * 1_000_000;
const DOT: f32 = 5.0;
const RING: f32 = 3.0;
const KEY_X: f32 = 8.0;
const KEY_Y: f32 = 12.0;
const KEY_HEIGHT: f32 = 26.0;

#[derive(Default)]
pub(super) struct Preview {
    feed: Option<LiveEffects>,
    now: u64,
    reduced: bool,
}

impl Preview {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn available(&self) -> bool {
        self.feed.is_some()
    }

    pub(super) fn poll(&mut self, hud: &HudSnapshot, now: u64, reduced: bool, tx: &mut Tx) -> bool {
        let next = hud.timer_start_host_ns.and_then(|start| {
            let mut feed = hud_effects::active_live(now)?;
            filter(&mut feed, hud, start, now);
            Some(feed)
        });
        let animate = !reduced && next.as_ref().is_some_and(|s| !s.clicks.is_empty());
        let moving = next
            .as_ref()
            .is_some_and(|s| s.strokes.iter().any(|path| path.active));
        // The feed has no wake callback. Poll only during a take; redraw
        // only for a changed feed or an advancing pulse.
        tx.wake_after(Duration::from_millis(if animate || moving {
            16
        } else {
            40
        }));
        let dirty = self.feed != next || (animate && now != self.now) || self.reduced != reduced;
        self.now = now;
        self.reduced = reduced;
        self.feed = next;
        dirty
    }

    pub(super) fn view(&self, p: Paint, mut plane: El, w: f32, local_drag: bool) -> El {
        let Some(feed) = &self.feed else { return plane };
        let danger = p.k.c.danger.fg;
        for click in &feed.clicks {
            let age = self.now.saturating_sub(click.host_ns);
            let progress = if self.reduced {
                0.0
            } else {
                (age as f32 / PULSE_NS as f32).min(1.0)
            };
            let radius = 8.0 + 14.0 * progress + RING * 0.5;
            let x = click.x as f32;
            let y = click.y as f32;
            plane = plane
                .child(
                    el().absolute(x - radius, y - radius)
                        .size(radius * 2.0, radius * 2.0)
                        .radius(radius)
                        .border(RING, danger)
                        .opacity(1.0 - progress)
                        .a11y_hidden(),
                )
                .child(
                    el().absolute(x - DOT, y - DOT)
                        .size(DOT * 2.0, DOT * 2.0)
                        .radius(DOT)
                        .fill(danger)
                        .a11y_hidden(),
                );
        }
        if let Some(key) = feed.keys.last() {
            plane = plane.child(
                row()
                    .key("hud-shortcut")
                    .absolute(KEY_X, KEY_Y)
                    .min_w(34.0)
                    .max_w((w - 2.0 * KEY_X).max(34.0))
                    .px(8.0)
                    .h(KEY_HEIGHT)
                    .center()
                    .radius(7.0)
                    .fill(p.k.alpha(p.k.c.text_base, 0.94))
                    .a11y_hidden()
                    .child(
                        text(key.shortcut.label())
                            .font(p.title())
                            .color(p.k.c.bg_base),
                    ),
            );
        }
        let segments = feed
            .strokes
            .iter()
            .filter(|path| !local_drag || !path.active)
            .flat_map(|path| path.points.windows(2))
            .map(|pair| {
                (
                    pair[0].map(|v| v as f32),
                    pair[1].map(|v| v as f32),
                    INK_WIDTH_PT,
                )
            });
        if let Some(layer) = ink::layer(segments, p.k.c.danger.fg, 0.0) {
            plane = plane.child(layer);
        }
        plane
    }
}

pub(super) fn filter(feed: &mut LiveEffects, hud: &HudSnapshot, start: u64, now: u64) {
    let current = |stamp| (start..=now).contains(&stamp);
    feed.clicks
        .retain(|e| hud.effects.clicks && current(e.host_ns) && e.x.is_finite() && e.y.is_finite());
    feed.keys
        .retain(|e| hud.effects.keys && current(e.host_ns) && e.shortcut.validate().is_ok());
    feed.strokes.retain(|s| current(s.host_ns));
}
