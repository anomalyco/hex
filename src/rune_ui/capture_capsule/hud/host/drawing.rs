//! The preview and the effects worker receive the same selection-local path.
use std::collections::VecDeque;
use std::time::Duration;

use rune::{Cursor, Drag, El, Phase, Tx, el};

use super::{Body, Host, Paint, Scene};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::ink;

const WIDTH: f32 = 3.0;
const SHIFT_MS: u64 = 900;
const MAX_POINTS: usize = 2048;
const MAX_STROKES: usize = 128;

#[derive(Clone)]
pub(crate) struct Stroke {
    pub(crate) points: Vec<[f32; 2]>,
    pub(crate) host_ns: u64,
    /// None persists to the end of the take.
    pub(crate) ttl_ms: Option<u64>,
}

impl Stroke {
    #[cfg(target_os = "macos")]
    pub(crate) fn identity(&self) -> (u64, u64) {
        (self.host_ns, self.ttl_ms.unwrap_or(0))
    }

    fn deadline(&self) -> Option<u64> {
        Some(self.host_ns.saturating_add(self.ttl_ms? * 1_000_000))
    }

    fn push(&mut self, point: [f32; 2]) {
        if self.points.last() == Some(&point) {
            return;
        }
        if self.points.len() == MAX_POINTS {
            // Bound even a long uninterrupted gesture, retaining both ends.
            self.points = self.points.iter().step_by(2).copied().collect();
        }
        self.points.push(point);
    }
}

#[derive(Default)]
pub(super) struct Drawing {
    current: Option<Stroke>,
    paths: VecDeque<Stroke>,
}

impl Drawing {
    pub(super) fn cancel(&mut self) {
        self.current = None;
    }

    pub(super) fn expire(&mut self, now: u64, tx: &mut Tx) -> bool {
        let old = self.paths.len();
        self.paths
            .retain(|s| s.deadline().is_none_or(|at| at > now));
        if let Some(next) = self.paths.iter().filter_map(Stroke::deadline).min() {
            tx.wake_after(Duration::from_nanos(next - now));
        }
        old != self.paths.len()
    }
}

pub(super) fn armed(scene: &Scene) -> bool {
    (scene.hud.effects.draw || scene.shift) && !scene.hud.confirming_discard
}

fn drag(host: &mut Host, d: &mut Drag, tx: &mut Tx) {
    let Some(scene) = host.scene.as_ref().filter(|s| armed(s)) else {
        return;
    };
    let now = host.host_ns();
    if d.phase == Phase::Down {
        host.live.tooltip.hide();
        host.drawing.current = Some(Stroke {
            points: Vec::new(),
            host_ns: now,
            ttl_ms: (!scene.hud.effects.draw).then_some(SHIFT_MS),
        });
    }
    let Some(path) = host.drawing.current.as_mut() else {
        return;
    };
    path.push([d.x.clamp(0.0, d.w), d.y.clamp(0.0, d.h)]);
    tx.instant();
    if d.phase == Phase::Up
        && let Some(mut path) = host.drawing.current.take()
    {
        if path.ttl_ms.is_some() {
            path.host_ns = now;
        }
        #[cfg(target_os = "macos")]
        if host.effects.available() {
            if host.emit(Body::Stroke(path.clone())) {
                host.effects.stage(path, now);
            }
            return;
        }
        if host.emit(Body::Stroke(path.clone())) {
            if host.drawing.paths.len() == MAX_STROKES {
                host.drawing.paths.pop_front();
            }
            host.drawing.paths.push_back(path);
            host.drawing.expire(now, tx);
        }
    }
}

pub(super) fn view(p: Paint, host: &Host, scene: &Scene) -> El {
    let [x, y, w, h] = scene.hud.selection.frame;
    let [dx, dy, ..] = scene.hud.selection.display.frame;
    let mut plane = el().absolute(x - dx, y - dy).size(w, h).clip_rounded(0.0);
    if armed(scene) {
        plane = plane
            .key("hud-ink")
            .hit()
            .cursor(Cursor::Crosshair)
            .label(tr("Draw"))
            .on_drag(drag);
    }
    #[cfg(target_os = "macos")]
    if host.effects.available() {
        // One canvas owns feed, pending handoff, and the in-progress gesture.
        return host
            .effects
            .view(p, plane, w, host.drawing.current.as_ref());
    }
    local_ink(
        p,
        plane,
        host.drawing.paths.iter().chain(&host.drawing.current),
    )
}

fn local_ink<'a>(p: Paint, mut plane: El, paths: impl Iterator<Item = &'a Stroke>) -> El {
    let segments = paths.flat_map(|s| {
        s.points
            .iter()
            .copied()
            .enumerate()
            .map(|(i, b)| (s.points[i.saturating_sub(1)], b, WIDTH))
    });
    if let Some(layer) = ink::layer(segments, p.k.c.danger.fg, 0.0) {
        plane = plane.child(layer);
    }
    plane
}
