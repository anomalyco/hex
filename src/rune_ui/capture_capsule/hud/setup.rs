//! Setup mount state. Keep one per HUD, calling `sync` on the initial and
//! subsequent controller snapshots. Never store an in-progress drag in the
//! controller: cancellation must leave the original selection intact.

use rune::{Key, TextEdit, Tx};

use super::contract::{HudAction, HudCommandKind, HudPhase, HudSnapshot, HudWindow};
use super::menus::{Menu, MenuHost};
use super::selection::Drag;
use super::tooltip::Tooltip;
use crate::app_settings::RecordKind;

pub(crate) mod metrics;

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;

pub(super) use super::menus::MenuKind as SetupMenu;

/// `Tooltip::bind` anchors to `key` in Rune. The source keys are
/// hud-area/window/screen; tiles hud-mic/audio/clicks/keys/options;
/// arrow hud-choose-mic. `rect` is panel-local [x,y,width,height].
/// Record already names its action. The arrow and tile are siblings.
#[derive(Clone, Debug)]
pub(crate) struct Anchor {
    pub(crate) key: &'static str,
    pub(crate) rect: [f32; 4],
    pub(crate) label: String,
}

pub(crate) trait SetupHost: MenuHost + Sized {
    fn snapshot(&self) -> &HudSnapshot;
    fn setup(&self) -> &SetupState;
    fn setup_mut(&mut self) -> &mut SetupState;
    /// Eligible capture windows in front-to-back order, excluding Hex.
    fn windows(&self) -> &[HudWindow];
    fn dispatch(&mut self, action: HudAction, tx: &mut Tx);
    fn active_menu(&self) -> Option<&Menu>;
}

#[derive(Default)]
pub(crate) struct SetupState {
    session: Option<u64>,
    pub(super) crop: bool,
    pub(super) drag: Option<Drag>,
    // Keep the release frame on screen across intervening meter publications.
    // The controller replaces the original frame asynchronously.
    pub(super) released: Option<([f32; 4], f64)>,
    pub(super) fields: [TextEdit; 2],
    /// Call `tooltip.poll(tx.clock())` on wake and redraw when it returns true.
    pub(crate) tooltip: Tooltip,
    /// Add panel top to this value for `Menu::view`.
    pub(crate) menu_anchor_y: f32,
    // Frozen origin and prefix width keep the field under the pointer when
    // editing converts a window to an area or crosses the flip threshold.
    pub(super) editing: Option<(usize, [f32; 3])>,
}

impl SetupState {
    pub(crate) fn sync(&mut self, hud: &HudSnapshot) {
        let session = (hud.phase == HudPhase::Setup).then_some(hud.session_id);
        if self.session != session {
            *self = Self {
                session,
                ..Self::default()
            };
        }
        if hud.target != RecordKind::Area {
            self.crop = false;
            self.drag = None;
            self.released = None;
        }
        if self
            .released
            .is_some_and(|(area, _)| area == hud.selection.frame)
            || !editable(hud)
        {
            self.released = None;
        }
        if hud.phase == HudPhase::Setup {
            for index in 0..2 {
                if self.editing.is_none_or(|(i, _)| i != index) {
                    self.restore_field(index, hud.selection.frame);
                }
            }
        }
    }

    pub(super) fn restore_field(&mut self, index: usize, frame: [f32; 4]) {
        let value = format!("{:.0}", frame[index + 2]);
        if self.fields[index].text != value {
            self.fields[index] = TextEdit::new(value);
        }
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some() || self.released.is_some()
    }

    pub(super) fn target(&mut self, previous: RecordKind, next: RecordKind) -> Option<HudAction> {
        self.drag = None;
        self.crop = next == RecordKind::Area && previous == next && !self.crop;
        (previous != next).then_some(HudAction::Target(next))
    }

    pub(super) fn can_start(&self, hud: &HudSnapshot) -> bool {
        editable(hud) && !self.crop && !self.dragging() && hud.selection.valid_for(hud.target)
    }

    pub(super) fn cancel(&mut self) -> bool {
        let dragging = self.drag.take().is_some();
        let released = self.released.take().is_some();
        std::mem::take(&mut self.crop) || dragging || released
    }

    // A rejected area change may leave the controller's snapshot unchanged.
    pub(super) fn expire_release(&mut self, now: f64) -> bool {
        self.released
            .take_if(|(_, deadline)| now >= *deadline)
            .is_some()
    }
}

pub(super) fn editable(hud: &HudSnapshot) -> bool {
    hud.phase == HudPhase::Setup
        && hud.pending_cmd.is_none_or(|cmd| {
            matches!(
                cmd.kind,
                HudCommandKind::Preview | HudCommandKind::StopPreview
            )
        })
}

/// Call after the menu's key handler. Return false directly to Rune for
/// unhandled text keys; don't run global shortcuts on a focused editor.
pub(crate) fn key<S: SetupHost>(host: &mut S, key: &Key, tx: &mut Tx) -> bool {
    if host.active_menu().is_some() || !editable(host.snapshot()) {
        return false;
    }
    if tx.text_focused() || host.setup().editing.is_some() {
        if matches!(key, Key::Enter | Key::Escape) {
            tx.blur();
            return true;
        }
        return false;
    }
    match key {
        Key::Escape => {
            tx.instant();
            host.setup_mut().cancel()
        }
        Key::Text(text)
            if text == " "
                && host.snapshot().selection.is_empty_area()
                && !host.setup().dragging() =>
        {
            host.dispatch(HudAction::Target(RecordKind::Screen), tx);
            true
        }
        Key::Enter if tx.focused().is_none() && host.setup().can_start(host.snapshot()) => {
            host.dispatch(HudAction::Start, tx);
            true
        }
        _ => false,
    }
}
