//! Mirror the native overlay for the effects tap. Only the installed host
//! owns this handle; offscreen fixtures must never change the shared state.
use super::{Host, HudPhase, Tx, drawing};
use crate::screenshots::hud_effects::HudInputState;

type Rect = [f32; 4];

pub(super) struct Input {
    state: HudInputState,
    focused: bool,
    regions: Option<(Option<Rect>, Option<Rect>)>,
}

impl Input {
    pub(super) fn new(state: HudInputState) -> Self {
        Self {
            state,
            focused: false,
            regions: None,
        }
    }

    fn clear(&mut self) {
        self.focused = false;
        self.regions = None;
        self.state.set_hit_regions(Vec::new());
        self.state.set_composition_active(false);
        self.state.set_focused(false);
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        self.clear();
    }
}

pub(super) fn focus(host: &mut Host, focused: bool, _: &mut Tx) {
    if let Some(input) = &mut host.input_state {
        // Key acquisition can precede the first presented frame.
        input.focused = focused && host.shown && !host.failed;
        host.publish_keyboard();
    }
}

impl Host {
    pub(super) fn clear_input(&mut self) {
        if let Some(input) = &mut self.input_state {
            input.clear();
        }
    }

    pub(super) fn publish_keyboard(&self) {
        let Some(input) = &self.input_state else {
            return;
        };
        // The panel can become key before presentation and stay key after
        // release_keys(). Only native blur ends focus while it remains shown.
        let focused = input.focused && self.shown && !self.failed;
        let composing = focused
            && self
                .scene
                .as_ref()
                .is_some_and(|s| s.hud.phase == HudPhase::Setup)
            && self
                .setup
                .fields
                .iter()
                .any(|edit| edit.focused && edit.is_composing());
        input.state.set_focused(focused);
        input.state.set_composition_active(composing);
    }

    pub(super) fn publish_input(&mut self) {
        self.publish_keyboard();
        let Some(input) = &mut self.input_state else {
            return;
        };
        let Some(scene) = self
            .scene
            .as_ref()
            .filter(|_| self.shown && self.presented && !self.failed)
        else {
            return;
        };
        let hud = &scene.hud;
        let display = hud.selection.display.frame;
        // Setup really takes OverlayInput::All for target picking. In
        // recording only the bar is display-local; ink is already global.
        // Processing takes no pointer input at all, so clicks reach the desktop.
        let primary = match hud.phase {
            HudPhase::Setup => Some(display),
            HudPhase::Recording => {
                let [x, y, w, h] = self.live.placement(hud).bounds();
                Some([display[0] + x, display[1] + y, w, h])
            }
            HudPhase::Processing => None,
        };
        let ink = (hud.phase == HudPhase::Recording && drawing::armed(scene))
            .then_some(hud.selection.frame);
        if input.regions != Some((primary, ink)) {
            input.regions = Some((primary, ink));
            let mut regions = Vec::new();
            regions.extend(primary.map(|rect| rect.map(f64::from)));
            regions.extend(ink.map(|rect| rect.map(f64::from)));
            input.state.set_hit_regions(regions);
        }
    }
}
