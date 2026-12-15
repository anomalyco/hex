//! The display frame a unified picker froze when it opened, drawn behind the
//! picker so an Area or Full screen shot or Text read shows exactly what it
//! will take.

use rune::{El, Pixels, SurfaceFit, el};

use super::super::flow::Mode;
use super::PickerState;
use super::unified::Purpose;

/// A frozen display's pixels, the display they belong to, and the display's
/// frame so a stale or moved display never draws behind the picker.
pub(crate) struct FrozenDisplay {
    /// The display it froze, by `CGDirectDisplayID`.
    pub(crate) display_id: u32,
    frame: [f32; 4],
    pixels: Pixels,
}

impl FrozenDisplay {
    #[cfg(target_os = "macos")]
    pub(crate) fn new(display_id: u32, frame: [f64; 4], pixels: Pixels) -> Self {
        Self {
            display_id,
            frame: frame.map(|value| value as f32),
            pixels,
        }
    }

    /// Whether this frame was frozen on the picker's current display geometry.
    pub(super) fn matches(&self, display: [f32; 4]) -> bool {
        self.frame == display
    }

    /// The frozen pixels across `size`, in the picker's points.
    pub(super) fn el(&self, [w, h]: [f32; 2]) -> El {
        el().key("frozen")
            .trace_name("frozen")
            .absolute(0.0, 0.0)
            .size(w, h)
            .pixels_fit(&self.pixels, SurfaceFit::Fill)
            .instant_changes()
    }
}

impl PickerState {
    /// Asks the controller to freeze the current display for a unified still
    /// session. Records and disabled freezes do not ask; an armed still keeps
    /// caching its frame while the preview is hidden, so disarming shows it at
    /// once.
    pub(super) fn request_freeze(&mut self) {
        if self.want.is_none() {
            return;
        }
        let Some(bar) = self.unified.as_ref() else {
            return;
        };
        if !matches!(bar.shown_purpose(), Purpose::Shot | Purpose::Text) {
            return;
        }
        let Some(request) = bar.freeze_display else {
            return;
        };
        let Some(aim) = self.aim.as_ref() else {
            return;
        };
        let Some(display_id) = aim.display_id else {
            return;
        };
        let frame = aim.display.map(f64::from);
        self.freeze_token = request(self.session_id, display_id, frame);
    }

    /// Accepts a frozen display for session `id` and capture `token` only if
    /// it is the current request for the picker's live display and geometry.
    pub(super) fn accept_frozen(&mut self, id: u64, token: u64, frozen: FrozenDisplay) -> bool {
        if self.session_id != id || self.want.is_none() || token == 0 || token != self.freeze_token
        {
            return false;
        }
        let Some(aim) = self.aim.as_ref() else {
            return false;
        };
        if aim.display_id != Some(frozen.display_id) || !frozen.matches(aim.display) {
            return false;
        }
        self.frozen = Some(frozen);
        true
    }
}

/// Whether `frozen` belongs behind the picker now: a still shot or Text read of
/// an area or the whole screen, on the display it froze. A window pick stays
/// live, as a recording does, so the wallpaper and window shadows move as they
/// are. A Shot with its timer armed shoots the live screen, hiding the cached
/// frame; Text keeps its frozen frame even while the Shot toggle remembers its
/// armed state. Text is only offered in developer builds, where it shows the
/// frozen frame exactly as a still shot does.
pub(super) fn shown(
    mode: Mode,
    purpose: Purpose,
    timer_armed: bool,
    live: Option<u32>,
    frozen: u32,
) -> bool {
    matches!(purpose, Purpose::Shot | Purpose::Text)
        && !(purpose == Purpose::Shot && timer_armed)
        && matches!(mode, Mode::Area | Mode::Screen)
        && live == Some(frozen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frozen_display_only_matches_its_own_geometry() {
        let frozen = FrozenDisplay {
            display_id: 2,
            frame: [0.0, 0.0, 1440.0, 900.0],
            pixels: rune::Pixels::from_rgba(1, 1, vec![0, 0, 0, 255]),
        };
        assert!(frozen.matches([0.0, 0.0, 1440.0, 900.0]));
        assert!(!frozen.matches([0.0, 0.0, 1440.0, 901.0]));
        assert!(!frozen.matches([10.0, 0.0, 1440.0, 900.0]));
    }

    #[test]
    fn only_a_still_area_or_full_screen_on_the_frozen_display_shows_it() {
        assert!(shown(Mode::Area, Purpose::Shot, false, Some(2), 2));
        assert!(shown(Mode::Screen, Purpose::Shot, false, Some(2), 2));
        assert!(shown(Mode::Area, Purpose::Text, false, Some(2), 2));
        assert!(shown(Mode::Screen, Purpose::Text, false, Some(2), 2));
        assert!(shown(Mode::Area, Purpose::Text, true, Some(2), 2));
        assert!(shown(Mode::Screen, Purpose::Text, true, Some(2), 2));
        assert!(!shown(Mode::Area, Purpose::Shot, true, Some(2), 2));
        assert!(!shown(Mode::Screen, Purpose::Shot, true, Some(2), 2));
        assert!(!shown(Mode::Window, Purpose::Shot, false, Some(2), 2));
        assert!(!shown(Mode::Window, Purpose::Text, false, Some(2), 2));
        assert!(!shown(Mode::Area, Purpose::Record, false, Some(2), 2));
        assert!(!shown(Mode::Area, Purpose::Shot, false, Some(1), 2));
        assert!(!shown(Mode::Area, Purpose::Text, false, Some(1), 2));
        assert!(!shown(Mode::Area, Purpose::Shot, false, None, 2));
        assert!(!shown(Mode::Area, Purpose::Text, false, None, 2));
    }
}
