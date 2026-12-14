//! The display frame a unified picker froze when it opened, drawn behind the
//! picker so an Area or Full screen shot or Text read shows exactly what it
//! will take.

use rune::{El, Pixels, SurfaceFit, el};

use super::super::flow::Mode;
use super::unified::Purpose;

/// A frozen display's pixels and the display they belong to.
pub(crate) struct FrozenDisplay {
    /// The display it froze, by `CGDirectDisplayID`.
    pub(crate) display_id: u32,
    pixels: Pixels,
}

impl FrozenDisplay {
    #[cfg(target_os = "macos")]
    pub(crate) fn new(display_id: u32, pixels: Pixels) -> Self {
        Self { display_id, pixels }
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

/// Whether `frozen` belongs behind the picker now: a still shot or Text read of
/// an area or the whole screen, on the display it froze. A window pick stays
/// live, as a recording does, so the wallpaper and window shadows move as they
/// are. Text is only offered in developer builds, where it shows the frozen
/// frame exactly as a still shot does.
pub(super) fn shown(mode: Mode, purpose: Purpose, live: Option<u32>, frozen: u32) -> bool {
    matches!(purpose, Purpose::Shot | Purpose::Text)
        && matches!(mode, Mode::Area | Mode::Screen)
        && live == Some(frozen)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_still_area_or_full_screen_on_the_frozen_display_shows_it() {
        assert!(shown(Mode::Area, Purpose::Shot, Some(2), 2));
        assert!(shown(Mode::Screen, Purpose::Shot, Some(2), 2));
        assert!(shown(Mode::Area, Purpose::Text, Some(2), 2));
        assert!(shown(Mode::Screen, Purpose::Text, Some(2), 2));
        assert!(!shown(Mode::Window, Purpose::Shot, Some(2), 2));
        assert!(!shown(Mode::Window, Purpose::Text, Some(2), 2));
        assert!(!shown(Mode::Area, Purpose::Record, Some(2), 2));
        assert!(!shown(Mode::Area, Purpose::Shot, Some(1), 2));
        assert!(!shown(Mode::Area, Purpose::Text, Some(1), 2));
        assert!(!shown(Mode::Area, Purpose::Shot, None, 2));
        assert!(!shown(Mode::Area, Purpose::Text, None, 2));
    }
}
