//! The preview and the effects worker receive the same selection-local path.
use std::collections::VecDeque;
use std::time::Duration;

use rune::{Cursor, Drag, El, Phase, PointerEvent, Tx, el};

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
    /// The current stroke follows pointer moves with Shift alone held
    /// (Labs › Draw with Shift alone) rather than a press and drag.
    hovering: bool,
    paths: VecDeque<Stroke>,
}

impl Drawing {
    pub(super) fn cancel(&mut self) {
        self.current = None;
        self.hovering = false;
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

/// Shift alone draws timed ink from plain pointer moves, as Annotate does,
/// only with Labs › Draw with Shift alone and the Draw tool off.
fn hover_armed(scene: &Scene) -> bool {
    scene.hover_ink && scene.shift && !scene.hud.effects.draw && !scene.hud.confirming_discard
}

fn drag(host: &mut Host, d: &mut Drag, tx: &mut Tx) {
    let Some(scene) = host.scene.as_ref().filter(|s| armed(s)) else {
        return;
    };
    let ttl_ms = (!scene.hud.effects.draw).then_some(SHIFT_MS);
    if d.phase == Phase::Down {
        // A press keeps the line Shift alone was drawing and starts its own.
        if host.drawing.hovering {
            finish(host, tx);
        }
        host.live.tooltip.hide();
        host.drawing.current = Some(Stroke {
            points: Vec::new(),
            host_ns: host.host_ns(),
            ttl_ms,
        });
    }
    let Some(path) = host.drawing.current.as_mut() else {
        return;
    };
    path.push([d.x.clamp(0.0, d.w), d.y.clamp(0.0, d.h)]);
    tx.instant();
    if d.phase == Phase::Up {
        finish(host, tx);
    }
}

fn hover(host: &mut Host, e: PointerEvent, tx: &mut Tx) {
    // A held button belongs to the drag gesture.
    if e.pressing || !host.scene.as_ref().is_some_and(hover_armed) {
        return;
    }
    if host.drawing.current.is_none() {
        host.live.tooltip.hide();
        host.drawing.current = Some(Stroke {
            points: Vec::new(),
            host_ns: host.host_ns(),
            ttl_ms: Some(SHIFT_MS),
        });
        host.drawing.hovering = true;
    }
    if !host.drawing.hovering {
        return;
    }
    if let Some(path) = host.drawing.current.as_mut() {
        path.push([e.x.clamp(0.0, e.w), e.y.clamp(0.0, e.h)]);
        tx.instant();
    }
}

fn left(host: &mut Host, inside: bool, tx: &mut Tx) {
    if !inside && host.drawing.hovering {
        finish(host, tx);
    }
}

/// Before `next` replaces the scene: releasing Shift ends the line Shift
/// alone was drawing and keeps it, where a drag's line is dropped.
pub(super) fn release(host: &mut Host, next: &Scene, tx: &mut Tx) {
    let same = host.scene.as_ref().is_some_and(|scene| {
        scene.hud.session_id == next.hud.session_id
            && scene.generation == next.generation
            && scene.hud.phase == next.hud.phase
            && scene.hud.selection == next.hud.selection
    });
    if host.drawing.hovering && !next.shift && same && !next.hud.confirming_discard {
        finish(host, tx);
    }
}

/// Hand the current stroke to the effects worker and keep it on screen.
fn finish(host: &mut Host, tx: &mut Tx) {
    host.drawing.hovering = false;
    let Some(mut path) = host.drawing.current.take() else {
        return;
    };
    let now = host.host_ns();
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
        if scene.hover_ink {
            plane = plane.on_pointer_move_local(hover).on_hover_change(left);
        }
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rune::{Env, Runtime, Tx};

    use super::super::tests::snapshot;
    use super::super::{Host, HudPhase, Scene, view};

    #[test]
    fn shift_alone_inks_pointer_moves_only_with_its_lab() {
        for lab in [false, true] {
            let mut hud = snapshot();
            hud.phase = HudPhase::Recording;
            let mut rt = Runtime::new(
                Host::fixture(hud.clone(), 100),
                view,
                (960.0, 700.0),
                Env::new(true, 1.0),
            );
            let mut scene = Scene::new(hud.clone(), 0, Arc::from([]));
            scene.shift = true;
            scene.hover_ink = lab;
            rt.state.apply(Some(scene), &mut Tx::default());
            rt.frame(0.0);
            // The selection starts 100 pt into the display, with no button held.
            for (x, y) in [(200.0, 200.0), (240.0, 230.0)] {
                rt.pointer_move(x, y);
                rt.frame(0.0);
            }
            let drawing = &rt.state.drawing;
            if !lab {
                assert!(drawing.current.is_none());
                continue;
            }
            let points = drawing
                .current
                .as_ref()
                .map(|s| (s.points.clone(), s.ttl_ms));
            assert_eq!(
                points,
                Some((vec![[100.0, 100.0], [140.0, 130.0]], Some(super::SHIFT_MS)))
            );
            assert!(drawing.hovering);

            // Releasing Shift ends the line; later moves start nothing.
            let mut scene = Scene::new(hud, 0, Arc::from([]));
            scene.hover_ink = true;
            rt.state.apply(Some(scene), &mut Tx::default());
            rt.frame(0.0);
            rt.pointer_move(260.0, 240.0);
            rt.frame(0.0);
            assert!(rt.state.drawing.current.is_none());
            assert!(!rt.state.drawing.hovering);
        }
    }
}
