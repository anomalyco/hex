//! Read only the recording worker's bounded, sanitized display feed. All
//! coordinates are already relative to the selection, in logical points.
use std::collections::VecDeque;
use std::time::Duration;

use rune::{El, Tx, el, row, text};

use super::{HudSnapshot, Paint, Stroke};
use crate::rune_ui::capture_capsule::ink;
use crate::screenshots::hud_effects::{self, CLICK_PULSE_MS, INK_WIDTH_PT, LiveEffects};

// Match HudFxRenderer.swift in logical points before its output scaling.
const PULSE_NS: u64 = CLICK_PULSE_MS * 1_000_000;
const DOT: f32 = 5.0;
const RING: f32 = 3.0;
const KEY_X: f32 = 8.0;
const KEY_Y: f32 = 12.0;
const KEY_HEIGHT: f32 = 26.0;
// A finished local stroke stays visible until the worker feed confirms its
// identity. Rejected or lost marks clear at expiry rather than lingering.
const MAX_PENDING_STROKES: usize = 32;
const MAX_PENDING_POINTS: usize = 32_768;
const PENDING_MAX_AGE_NS: u64 = 2_000_000_000;

struct PendingStroke {
    stroke: Stroke,
    expires_at: u64,
}

fn pending_expiry(stroke: &Stroke, now: u64) -> u64 {
    match stroke.ttl_ms {
        Some(ttl_ms) => stroke
            .host_ns
            .saturating_add(ttl_ms.saturating_mul(1_000_000)),
        None => now.saturating_add(PENDING_MAX_AGE_NS),
    }
}

fn confirms(feed: &LiveEffects, stroke: &Stroke) -> bool {
    // `submit_stroke` converts `None` to 0 and preserves host_ns unchanged;
    // the worker stores those same fields in `LiveStroke`.
    let (host_ns, ttl_ms) = stroke.identity();
    feed.strokes
        .iter()
        .any(|live| !live.active && live.host_ns == host_ns && live.ttl_ms == ttl_ms)
}

#[derive(Default)]
pub(super) struct Preview {
    feed: Option<LiveEffects>,
    pending: VecDeque<PendingStroke>,
    pending_points: usize,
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

    /// Keep a finished local stroke visible across the worker handoff. The
    /// mark is bounded, deduplicated by `(host_ns, ttl_ms)`, and removed once
    /// the live feed confirms it or its temporary deadline passes.
    pub(super) fn stage(&mut self, stroke: Stroke, now: u64) {
        if stroke.points.len() < 2 {
            return;
        }
        let identity = stroke.identity();
        if let Some(index) = self
            .pending
            .iter()
            .position(|pending| pending.stroke.identity() == identity)
            && let Some(previous) = self.pending.remove(index)
        {
            self.pending_points = self
                .pending_points
                .saturating_sub(previous.stroke.points.len());
        }
        while self.pending.len() >= MAX_PENDING_STROKES
            || (self.pending_points.saturating_add(stroke.points.len()) > MAX_PENDING_POINTS
                && !self.pending.is_empty())
        {
            let Some(previous) = self.pending.pop_front() else {
                break;
            };
            self.pending_points = self
                .pending_points
                .saturating_sub(previous.stroke.points.len());
        }
        if stroke.points.len() > MAX_PENDING_POINTS.saturating_sub(self.pending_points) {
            return;
        }
        self.pending_points = self.pending_points.saturating_add(stroke.points.len());
        self.pending.push_back(PendingStroke {
            expires_at: pending_expiry(&stroke, now),
            stroke,
        });
    }

    /// Removes confirmed, expired, or unavailable-session pending strokes.
    fn reconcile_pending(&mut self, feed: Option<&LiveEffects>, now: u64) -> bool {
        let Some(feed) = feed else {
            let changed = !self.pending.is_empty();
            self.pending.clear();
            self.pending_points = 0;
            return changed;
        };
        let before = self.pending.len();
        let mut points = 0usize;
        self.pending.retain(|pending| {
            let keep = !confirms(feed, &pending.stroke) && now < pending.expires_at;
            if keep {
                points = points.saturating_add(pending.stroke.points.len());
            }
            keep
        });
        self.pending_points = points;
        before != self.pending.len()
    }

    pub(super) fn poll(&mut self, hud: &HudSnapshot, now: u64, reduced: bool, tx: &mut Tx) -> bool {
        let next = hud.timer_start_host_ns.and_then(|start| {
            let mut feed = hud_effects::active_live(now)?;
            filter(&mut feed, hud, start, now);
            Some(feed)
        });
        let pending_changed = self.reconcile_pending(next.as_ref(), now);
        let pending = !self.pending.is_empty();
        let animate = !reduced && next.as_ref().is_some_and(|s| !s.clicks.is_empty());
        let moving = next
            .as_ref()
            .is_some_and(|s| s.strokes.iter().any(|path| path.active));
        // The feed has no wake callback. Poll only during a take; redraw
        // only for a changed feed or an advancing pulse.
        tx.wake_after(Duration::from_millis(if animate || moving || pending {
            16
        } else {
            40
        }));
        let dirty = self.feed != next
            || pending_changed
            || (animate && now != self.now)
            || self.reduced != reduced;
        self.now = now;
        self.reduced = reduced;
        self.feed = next;
        dirty
    }

    pub(super) fn view(&self, p: Paint, mut plane: El, w: f32, active: Option<&Stroke>) -> El {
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
        let local_drag = active.is_some();
        let feed_segments = feed
            .strokes
            .iter()
            .filter(move |path| !local_drag || !path.active)
            .flat_map(|path| {
                path.points.windows(2).map(|pair| {
                    (
                        [pair[0][0] as f32, pair[0][1] as f32],
                        [pair[1][0] as f32, pair[1][1] as f32],
                        INK_WIDTH_PT,
                    )
                })
            });
        let pending_segments = self.pending.iter().flat_map(|pending| {
            pending
                .stroke
                .points
                .windows(2)
                .map(|pair| (pair[0], pair[1], INK_WIDTH_PT))
        });
        let active_segments = active.into_iter().flat_map(|stroke| {
            let points = &stroke.points;
            points
                .iter()
                .copied()
                .enumerate()
                .map(move |(index, point)| (points[index.saturating_sub(1)], point, INK_WIDTH_PT))
        });
        if let Some(layer) = ink::layer(
            feed_segments.chain(pending_segments).chain(active_segments),
            p.k.c.danger.fg,
            0.0,
        ) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screenshots::hud_effects::LiveStroke;
    use rune::{Cx, Env, Runtime, el};

    fn feed(strokes: Vec<LiveStroke>) -> LiveEffects {
        LiveEffects {
            clicks: Vec::new(),
            keys: Vec::new(),
            strokes,
        }
    }

    fn live(host_ns: u64, ttl_ms: u64, points: &[[f32; 2]]) -> LiveStroke {
        LiveStroke {
            host_ns,
            ttl_ms,
            points: points
                .iter()
                .map(|point| [point[0] as f64, point[1] as f64])
                .collect(),
            active: false,
        }
    }

    fn stroke(host_ns: u64, ttl_ms: Option<u64>, points: &[[f32; 2]]) -> Stroke {
        Stroke {
            points: points.to_vec(),
            host_ns,
            ttl_ms,
        }
    }

    fn view(preview: &Preview, _: &mut Cx<Preview>) -> El {
        let p = Paint::new(false, 1.0);
        let plane = el().absolute(0.0, 0.0).size(420.0, 320.0);
        el().size(420.0, 320.0)
            .child(preview.view(p, plane, 420.0, None))
    }

    fn ink(rt: &Runtime<Preview>) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some("hud-ink-layer") && !element.exiting)
            .expect("ink layer")
    }

    fn assert_rect(actual: [f32; 4], expected: [f32; 4]) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 0.01,
                "rect {actual} expected {expected}"
            );
        }
    }

    #[test]
    fn ink_bounds_snap_and_enter_without_interpolation() {
        let mut preview = Preview::default();
        preview.feed = Some(feed(Vec::new()));
        preview.now = 100;
        let mut rt = Runtime::new(preview, view, (420.0, 320.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(
            rt.elements()
                .iter()
                .all(|e| e.key.as_deref() != Some("hud-ink-layer"))
        );

        rt.update(|preview, _| {
            preview.feed = Some(feed(vec![live(10, 0, &[[10.0, 10.0], [30.0, 10.0]])]));
        });
        rt.frame(1.0 / 60.0);
        let first = ink(&rt);
        assert_rect(first.rect, [8.5, 8.5, 23.0, 3.0]);
        assert_eq!(first.opacity, 1.0, "first ink canvas must not fade in");

        rt.update(|preview, _| {
            preview.feed = Some(feed(vec![
                live(10, 0, &[[10.0, 10.0], [30.0, 10.0]]),
                live(20, 0, &[[200.0, 200.0], [220.0, 200.0]]),
            ]));
        });
        rt.frame(1.0 / 60.0);
        let expanded = ink(&rt);
        assert_rect(expanded.rect, [8.5, 8.5, 213.0, 193.0]);
        assert_eq!(expanded.opacity, 1.0);
        rt.frame(1.0 / 60.0);
        assert_rect(ink(&rt).rect, [8.5, 8.5, 213.0, 193.0]);
    }

    #[test]
    fn pending_shift_stroke_uses_worker_ttl_identity_and_host_deadline() {
        let host_ns = 4_999_000;
        let ttl_ms = 900;
        let now = host_ns + 1_000;
        let pending = stroke(host_ns, Some(ttl_ms), &[[10.0, 10.0], [30.0, 10.0]]);
        assert_eq!(pending.identity(), (host_ns, ttl_ms));
        let mut preview = Preview::default();
        preview.feed = Some(feed(Vec::new()));
        preview.stage(pending, now);
        assert_eq!(
            preview.pending.front().map(|p| p.expires_at),
            Some(host_ns + ttl_ms * 1_000_000)
        );

        let mut wrong_ttl = feed(vec![live(host_ns, 0, &[[10.0, 10.0], [30.0, 10.0]])]);
        assert!(!preview.reconcile_pending(Some(&wrong_ttl), now));
        assert_eq!(preview.pending.len(), 1);

        wrong_ttl = feed(vec![live(host_ns, ttl_ms, &[[10.0, 10.0], [30.0, 10.0]])]);
        assert!(preview.reconcile_pending(Some(&wrong_ttl), now));
        assert!(preview.pending.is_empty());
    }

    #[test]
    fn pending_stroke_bridges_feed_gap_once_and_clears() {
        let mut preview = Preview::default();
        preview.feed = Some(feed(Vec::new()));
        preview.now = 1_000_000;
        let now = preview.now;
        let first = stroke(100, None, &[[10.0, 10.0], [30.0, 10.0]]);
        preview.stage(first.clone(), now);
        preview.stage(first, now);
        assert_eq!(preview.pending.len(), 1);
        assert_eq!(preview.pending_points, 2);

        let mut rt = Runtime::new(preview, view, (420.0, 320.0), Env::new(false, 1.0));
        rt.frame(0.0);
        assert_rect(ink(&rt).rect, [8.5, 8.5, 23.0, 3.0]);

        rt.update(|preview, _| {
            preview.now = 1_000_040;
            preview.feed = Some(feed(vec![live(100, 0, &[[10.0, 10.0], [30.0, 10.0]])]));
            let feed = preview.feed.clone();
            let now = preview.now;
            assert!(preview.reconcile_pending(feed.as_ref(), now));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.pending.is_empty());
        assert_eq!(rt.state.pending_points, 0);
        assert_rect(ink(&rt).rect, [8.5, 8.5, 23.0, 3.0]);

        rt.update(|preview, _| {
            preview.now = 1_000_100;
            let now = preview.now;
            preview.stage(stroke(200, None, &[[200.0, 200.0], [220.0, 200.0]]), now);
            preview.now = now.saturating_add(PENDING_MAX_AGE_NS);
            let feed = preview.feed.clone();
            let now = preview.now;
            assert!(preview.reconcile_pending(feed.as_ref(), now));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.pending.is_empty());
        assert_eq!(rt.state.pending_points, 0);

        rt.update(|preview, _| {
            let now = preview.now;
            preview.stage(stroke(300, None, &[[10.0, 10.0], [20.0, 10.0]]), now);
            preview.feed = None;
            assert!(preview.reconcile_pending(None, now));
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.state.pending.is_empty());
        assert_eq!(rt.state.pending_points, 0);
    }
}
