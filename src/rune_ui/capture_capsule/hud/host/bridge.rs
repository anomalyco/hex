//! The controller replaces one authoritative snapshot, with at most one
//! outstanding wake for the Rune thread.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use rune::OverlayHandle;

use super::super::contract::{HudAction, HudPhase, HudSnapshot, HudWindow};
use super::Host;

/// Every UI event belongs to the snapshot that produced it. Reject stale
/// sessions at the controller. Recheck `Overlay::excluded_window` against
/// `window` immediately before creating the engine's Start command.
pub(crate) struct Event {
    pub(crate) session_id: u64,
    pub(crate) generation: u64,
    pub(crate) window: Option<u32>,
    pub(crate) body: Body,
}

pub(crate) enum Body {
    /// One atomic user gesture; Restore defaults carries multiple actions.
    Actions(Vec<HudAction>),
    /// Escape in idle setup. The controller must still be in idle setup.
    CancelSetup,
    /// Presentation failure only. Never translate into Finish or Discard.
    Unavailable,
    /// Points in selection-local logical points, time on the engine clock.
    Stroke(super::Stroke),
}

#[derive(Clone)]
pub(super) struct Scene {
    pub hud: Arc<HudSnapshot>,
    pub generation: u64,
    pub windows: Arc<[HudWindow]>,
    pub shift: bool,
    /// Labs › Draw with Shift alone, read as each snapshot is published.
    pub hover_ink: bool,
}

impl Scene {
    pub(super) fn new(hud: HudSnapshot, generation: u64, windows: Arc<[HudWindow]>) -> Self {
        Self {
            hud: Arc::new(hud),
            generation,
            windows,
            shift: false,
            hover_ink: crate::labs::recording_shift_ink(),
        }
    }

    fn accepts(&self, session_id: u64, generation: u64) -> bool {
        self.hud.session_id == session_id && self.generation == generation
    }
}

#[derive(Default)]
pub(super) struct Inbox {
    pub scene: Option<Scene>,
    queued: bool,
    escape: Option<(u64, u64)>,
}

impl Inbox {
    pub(super) fn publish(&mut self, mut next: Scene) -> bool {
        if let Some(previous) = &self.scene
            && previous.hud.session_id == next.hud.session_id
        {
            if previous.generation > next.generation {
                return false;
            }
            if previous.generation == next.generation && previous.hud.phase == next.hud.phase {
                next.shift = previous.shift;
            }
        }
        self.scene = Some(next);
        true
    }
}

/// Callback runs on the UI thread. Some(id) must synchronously pin the ID
/// in the *private* exclusion set (including active capture filters) and
/// return true only when acknowledged. None releases this role after hide.
pub(super) struct Registration {
    callback: Box<dyn Fn(Option<u32>) -> bool + Send + Sync>,
    id: AtomicU32,
}

impl Registration {
    pub(super) fn new(callback: impl Fn(Option<u32>) -> bool + Send + Sync + 'static) -> Self {
        Self {
            callback: Box::new(callback),
            id: AtomicU32::new(0),
        }
    }

    pub(super) fn created(&self, number: Option<u32>) -> bool {
        let Some(id) = number.filter(|id| *id != 0) else {
            self.release();
            return false;
        };
        self.id.store(0, Ordering::Release);
        if !(self.callback)(Some(id)) {
            (self.callback)(None);
            return false;
        }
        self.id.store(id, Ordering::Release);
        true
    }

    pub(super) fn current(&self) -> Option<u32> {
        Some(self.id.load(Ordering::Acquire)).filter(|id| *id != 0)
    }

    pub(super) fn release(&self) {
        if self.id.swap(0, Ordering::AcqRel) != 0 {
            (self.callback)(None);
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.release();
    }
}

/// Thread-safe handle retained by the controller. Explicit `hide` only on
/// setup cancellation / completed delivery handoff, never on Start or a
/// discard that returns to setup.
#[derive(Clone)]
pub(crate) struct Overlay {
    pub(super) handle: OverlayHandle<Host>,
    pub(super) inbox: Arc<Mutex<Inbox>>,
    pub(super) registration: Arc<Registration>,
}

impl Overlay {
    fn change(&self, update: impl FnOnce(&mut Inbox) -> bool) -> bool {
        let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        if !update(&mut inbox) {
            return false;
        }
        if !std::mem::replace(&mut inbox.queued, true) {
            drop(inbox);
            let shared = self.inbox.clone();
            self.handle.update_if(move |host, tx| {
                let (scene, escape) = {
                    let mut inbox = shared.lock().unwrap_or_else(|e| e.into_inner());
                    inbox.queued = false;
                    (inbox.scene.clone(), inbox.escape.take())
                };
                let changed = host.apply(scene, tx);
                if let Some((session, generation)) = escape
                    && let Some(scene) = host.scene.as_ref()
                    && scene.accepts(session, generation)
                    && scene.hud.phase == HudPhase::Recording
                    && host.presented
                    && !host.failed
                {
                    let hud = scene.hud.clone();
                    return super::live::escape(host, &hud, tx) || changed;
                }
                changed
            });
        }
        true
    }

    /// Show on first publication.
    pub(crate) fn publish(
        &self,
        hud: HudSnapshot,
        generation: u64,
        windows: Arc<[HudWindow]>,
    ) -> bool {
        self.change(|inbox| inbox.publish(Scene::new(hud, generation, windows)))
    }

    /// For the existing shortcut router when the live bar has released
    /// keyboard focus to the recorded application. Never echo native HUD keys.
    pub(crate) fn live_escape(&self, session_id: u64, generation: u64) -> bool {
        self.change(|inbox| {
            if !inbox.scene.as_ref().is_some_and(|s| {
                s.accepts(session_id, generation) && s.hud.phase == HudPhase::Recording
            }) {
                return false;
            }
            inbox.escape = Some((session_id, generation));
            true
        })
    }

    /// Only the sanitized Shift-ink arm signal; never forward raw key events.
    pub(crate) fn shift(&self, session_id: u64, generation: u64, armed: bool) -> bool {
        self.change(|inbox| {
            let Some(scene) = &mut inbox.scene else {
                return false;
            };
            if !scene.accepts(session_id, generation)
                || scene.hud.phase != HudPhase::Recording
                || scene.shift == armed
            {
                return false;
            }
            scene.shift = armed;
            true
        })
    }

    pub(crate) fn hide(&self, session_id: u64) -> bool {
        self.change(|inbox| {
            inbox
                .scene
                .take_if(|s| s.hud.session_id == session_id)
                .is_some()
        })
    }

    pub(crate) fn excluded_window(&self) -> Option<u32> {
        self.registration
            .current()
            .filter(|id| self.handle.window_number() == Some(*id))
    }
}
