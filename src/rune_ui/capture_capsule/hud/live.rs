//! Session-local recording control state. Rune time drives interactions;
//! only the engine clock drives the displayed duration.
use super::contract::{
    HudAction, HudCommandKind, HudDisplay, HudInputChannel, HudPhase, HudSnapshot,
};
use super::placement::{self, Preference};
use super::tooltip::Tooltip;
use crate::app_settings::RecordKind;
use crate::desktop::i18n::tr;
use rune::{Easing, Key, Tx};
use std::time::Duration;

pub(super) const CELL: f32 = 44.0;
pub(super) const TIMER: f32 = 100.0;
pub(super) const GRIP: f32 = 26.0;
pub(super) const ACTIONS: f32 = CELL * 5.0;
pub(super) const WIDTH: f32 = TIMER + ACTIONS + GRIP;
pub(super) const EDGE: f32 = 4.0;
const STEP: f32 = 10.0;
const CONFIRM_SECONDS: f64 = 4.0;
const SWAP_SECONDS: f64 = 0.15;
const SWAP_OFFSET: f32 = 3.0;
const SWAP_CURVE: Easing = Easing::cubic(0.2, 0.75, 0.28, 1.0);

/// Implement on the Rune overlay state. `send` routes to the controller,
/// which owns acknowledgements and `confirming_discard`.
pub(crate) trait LiveHost: 'static {
    fn live_state(&mut self) -> &mut LiveState;
    fn send(&mut self, action: HudAction, tx: &mut Tx);
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    pub(crate) origin: [f32; 2],
    pub(crate) scale: f32,
}

impl Placement {
    fn clamp(display: HudDisplay, origin: [f32; 2]) -> Self {
        let [_, _, w, h] = display.frame;
        let scale = ((w - EDGE * 2.0) / WIDTH).clamp(0.0, 1.0);
        let right = w - WIDTH * scale;
        let bottom = h - CELL * scale;
        let [x, y] = origin;
        Self {
            origin: [
                x.clamp(EDGE, (right - EDGE).max(EDGE)),
                y.clamp(EDGE, (bottom - EDGE).max(EDGE)),
            ],
            scale,
        }
    }

    fn for_snapshot(s: &HudSnapshot, position: Option<[f32; 2]>) -> Self {
        let display = s.selection.display;
        if let Some(pos) = position {
            return Self::clamp(display, pos);
        }
        let scale = ((display.frame[2] - EDGE * 2.0) / WIDTH).clamp(0.0, 1.0);
        let size = [WIDTH * scale, CELL * scale];
        let target = (s.target != RecordKind::Screen)
            .then(|| placement::local_target(display, s.selection.frame))
            .flatten();
        let camera = super::host::camera_rect(s);
        let [x, y, ..] = placement::anchor(display, size, target, None, camera, Preference::Bar);
        Self::clamp(display, [x, y])
    }

    pub(crate) fn bounds(self) -> [f32; 4] {
        let [x, y] = self.origin;
        [x, y, WIDTH * self.scale, CELL * self.scale]
    }
}

pub(super) fn camera_pending(s: &HudSnapshot) -> bool {
    s.pending_cmd
        .is_some_and(|cmd| cmd.kind == HudCommandKind::SetInput(HudInputChannel::Camera))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Control {
    Finish,
    Mic,
    Audio,
    Camera,
    Draw,
    Ask,
    Discard,
    Keep,
    Grip,
}

impl Control {
    pub(super) const TOOLS: [Self; 5] =
        [Self::Mic, Self::Audio, Self::Camera, Self::Draw, Self::Ask];

    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Finish => "hud-finish",
            Self::Mic => "hud-live-mic",
            Self::Audio => "hud-live-audio",
            Self::Camera => "hud-live-camera",
            Self::Draw => "hud-draw",
            Self::Ask => "hud-ask-discard",
            Self::Discard => "hud-discard",
            Self::Keep => "hud-keep",
            Self::Grip => "hud-grip",
        }
    }

    pub(super) fn active(self, s: &HudSnapshot) -> Option<bool> {
        match self {
            Self::Mic => Some(s.devices.microphone_on),
            Self::Audio => Some(s.devices.system_audio),
            Self::Camera if s.devices.camera_available => Some(s.devices.camera_on),
            Self::Draw => Some(s.effects.draw),
            _ => None,
        }
    }

    pub(super) fn title(self, s: &HudSnapshot) -> &'static str {
        match self {
            Self::Finish => tr("Finish recording"),
            Self::Mic if s.devices.microphone_on => tr("Mute microphone"),
            Self::Mic => tr("Unmute microphone"),
            Self::Audio if s.devices.system_audio => tr("Mute system audio"),
            Self::Audio => tr("Unmute system audio"),
            Self::Camera if !s.devices.camera_available => tr("Camera unavailable"),
            Self::Camera if s.devices.camera_on => tr("Turn camera off"),
            Self::Camera => tr("Turn camera on"),
            Self::Draw if s.effects.draw => tr("Stop drawing"),
            Self::Draw => tr("Draw"),
            Self::Ask => tr("Discard recording…"),
            Self::Discard => tr("Discard"),
            Self::Keep => tr("Keep recording"),
            Self::Grip => tr("Drag to move"),
        }
    }

    pub(super) fn action(self, s: &HudSnapshot) -> Option<HudAction> {
        if s.phase != HudPhase::Recording {
            return None;
        }
        // Camera permission can outlast the take. Only recording decisions
        // may interrupt it; a pending Finish or Discard still locks all actions.
        let tools = !s.confirming_discard && s.pending_cmd.is_none();
        let can_decide = s.pending_cmd.is_none() || camera_pending(s);
        Some(match self {
            Self::Finish if can_decide => HudAction::Finish,
            Self::Mic if tools => HudAction::Tile(HudInputChannel::Microphone),
            Self::Audio if tools => HudAction::Tile(HudInputChannel::SystemAudio),
            Self::Camera if tools && s.devices.camera_available => {
                HudAction::Tile(HudInputChannel::Camera)
            }
            Self::Draw if tools => HudAction::Draw(!s.effects.draw),
            Self::Ask if !s.confirming_discard && can_decide => HudAction::AskDiscard,
            Self::Discard if s.confirming_discard && can_decide => HudAction::ConfirmDiscard,
            Self::Keep if s.confirming_discard && can_decide => HudAction::Keep,
            _ => return None,
        })
    }
}

#[derive(Default)]
pub(crate) struct LiveState {
    session: Option<(u64, u32)>,
    position: Option<[f32; 2]>,
    pub(super) grab: Option<[f32; 2]>,
    pub(super) tooltip: Tooltip,
    pub(super) hovered: bool,
    focused: Option<Control>,
    keyboard: bool,
    confirming: bool,
    deadline: Option<f64>,
    swap_start: Option<f64>,
    pub(super) motion: Option<(f32, f32)>,
    seconds: Option<u64>,
    /// Seconds into the Processing pill animation; `None` outside Processing.
    processing: Option<f64>,
    processing_since: Option<f64>,
    reduced: bool,
}

impl LiveState {
    pub(crate) fn placement(&self, s: &HudSnapshot) -> Placement {
        let display = s.selection.display;
        let position = if self.session == Some((s.session_id, display.id)) {
            self.position
        } else {
            None
        };
        Placement::for_snapshot(s, position)
    }

    pub(super) fn timer(&self) -> String {
        let seconds = self.seconds.unwrap_or_default();
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }

    pub(super) fn processing_seconds(&self) -> f32 {
        self.processing.unwrap_or(0.0) as f32
    }

    pub(super) fn reduced(&self) -> bool {
        self.reduced
    }

    pub(super) fn focus(&mut self, control: Control, on: bool, visible: bool) {
        if on || self.focused == Some(control) {
            self.focused = on.then_some(control);
            self.keyboard = on && visible;
        }
        self.tooltip.focus(
            control.key(),
            on && visible && !self.confirming && self.grab.is_none(),
        );
    }

    pub(super) fn move_to(&mut self, display: HudDisplay, position: [f32; 2]) -> HudAction {
        let origin = Placement::clamp(display, position).origin;
        self.position = Some(origin);
        self.tooltip.hide();
        HudAction::MoveBar {
            display_id: display.id,
            origin,
        }
    }

    pub(super) fn arrow(
        &mut self,
        display: HudDisplay,
        current: [f32; 2],
        key: &Key,
    ) -> Option<HudAction> {
        let [x, y] = self.position.unwrap_or(current);
        let position = match key {
            Key::Left => [x - STEP, y],
            Key::Right => [x + STEP, y],
            Key::Up => [x, y - STEP],
            Key::Down => [x, y + STEP],
            _ => return None,
        };
        Some(self.move_to(display, position))
    }

    fn sync(&mut self, s: &HudSnapshot, now: f64, host_ns: u64, reduced: bool) -> bool {
        let session = Some((s.session_id, s.selection.display.id));
        let fresh = self.session != session;
        if fresh {
            *self = Self {
                session,
                ..Self::default()
            };
        }
        self.reduced = reduced;
        let old_processing = self.processing;
        if s.phase == HudPhase::Processing {
            if self.processing.is_none() {
                self.grab = None;
                self.tooltip.hide();
                self.focused = None;
                self.keyboard = false;
                self.hovered = false;
            }
            let since = *self.processing_since.get_or_insert(now);
            self.processing = Some((now - since).max(0.0));
        } else {
            self.processing_since = None;
            self.processing = None;
        }
        let changed = s.confirming_discard != self.confirming;
        if changed {
            self.confirming = s.confirming_discard;
            self.deadline = self.confirming.then_some(now + CONFIRM_SECONDS);
            self.swap_start = Some(now);
            self.tooltip.hide();
            if self.focused.is_some_and(|control| match control {
                Control::Grip | Control::Finish => false,
                Control::Keep | Control::Discard => !self.confirming,
                _ => self.confirming,
            }) {
                self.focused = None;
                self.keyboard = false;
            }
        }
        let seconds = s.elapsed_seconds(host_ns);
        let old_motion = self.motion;
        self.motion = None;
        if let Some(start) = self.swap_start {
            if reduced || now >= start + SWAP_SECONDS {
                self.swap_start = None;
            } else {
                let opacity = SWAP_CURVE.eval(((now - start) / SWAP_SECONDS).max(0.0) as f32);
                let dy = if self.confirming {
                    SWAP_OFFSET
                } else {
                    -SWAP_OFFSET
                };
                self.motion = Some((opacity, dy * (1.0 - opacity)));
            }
        }
        let tooltip = self.tooltip.poll(now);
        let dirty = fresh
            || changed
            || seconds != self.seconds
            || old_motion != self.motion
            || tooltip
            || old_processing != self.processing;
        self.seconds = seconds;
        dirty
    }

    fn expired(&mut self, now: f64) -> bool {
        if self.hovered || self.focused.is_some() || self.grab.is_some() {
            return false;
        }
        self.deadline.take_if(|due| now >= *due).is_some()
    }
}

/// Call on every live poll, including the first after Start. OR the result
/// with controller dirtiness (device/status/phase changes).
pub(crate) fn poll<H: LiveHost>(
    host: &mut H,
    s: &HudSnapshot,
    host_ns: u64,
    reduced: bool,
    tx: &mut Tx,
) -> bool {
    let local = host.live_state();
    if s.phase == HudPhase::Setup {
        let mounted = local.session.is_some();
        *local = LiveState::default();
        return mounted;
    }
    let now = tx.clock();
    let dirty = local.sync(s, now, host_ns, reduced);
    if s.phase == HudPhase::Processing {
        // Spinner steps at 8 steps/s under Reduce Motion; the shimmer and
        // smooth rotation run at frame rate otherwise.
        tx.wake_after(if reduced {
            Duration::from_millis(125)
        } else {
            Duration::from_millis(16)
        });
        return dirty;
    }
    tx.wake_after(if local.swap_start.is_some() {
        Duration::ZERO
    } else {
        Duration::from_millis(200)
    });
    if let Some(due) = local.deadline.filter(|due| *due > now) {
        tx.wake_at(due);
    }
    if Control::Keep.action(s).is_some() && local.expired(now) {
        host.send(HudAction::Keep, tx);
        return true;
    }
    dirty
}

pub(super) fn activate<H: LiveHost>(host: &mut H, action: HudAction, tx: &mut Tx) {
    let state = host.live_state();
    state.tooltip.hide();
    if state.keyboard && tx.focus_visible() {
        match action {
            HudAction::AskDiscard => tx.focus_when_shown(Control::Keep.key(), true),
            HudAction::Keep => tx.focus_when_shown(Control::Ask.key(), true),
            _ => {}
        }
    }
    host.send(action, tx);
}

/// Overlay-level Escape handler, after menus and text fields.
pub(crate) fn escape<H: LiveHost>(host: &mut H, s: &HudSnapshot, tx: &mut Tx) -> bool {
    let control = if s.confirming_discard {
        Control::Keep
    } else if s.effects.draw {
        Control::Draw
    } else {
        Control::Ask
    };
    if let Some(action) = control.action(s) {
        activate(host, action, tx);
    }
    s.phase == HudPhase::Recording
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
