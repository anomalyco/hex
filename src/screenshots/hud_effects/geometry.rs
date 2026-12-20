//! Selection geometry for HUD recording effects.
//!
//! Effect positions leave this module in selection-local points, clipped to
//! the recorded target. The target itself is a global top-left rectangle in
//! points, matching `HudSelection::frame`; the `hud_fx` contract uses
//! `f64` points.

use serde::{Deserialize, Serialize};

/// The recorded target in global top-left points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct SelectionRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl SelectionRect {
    pub(crate) fn from_frame(frame: [f32; 4]) -> Option<Self> {
        let rect = Self {
            x: frame[0],
            y: frame[1],
            width: frame[2],
            height: frame[3],
        };
        rect.valid().then_some(rect)
    }

    pub(crate) fn valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width > 0.0
            && self.height > 0.0
    }

    fn contains_global(self, x: f64, y: f64) -> bool {
        if !self.valid() || !x.is_finite() || !y.is_finite() {
            return false;
        }
        let x0 = f64::from(self.x);
        let y0 = f64::from(self.y);
        let x1 = x0 + f64::from(self.width);
        let y1 = y0 + f64::from(self.height);
        x >= x0 && x <= x1 && y >= y0 && y <= y1
    }

    /// A click inside the target in selection-local points, or `None` when
    /// it falls outside the target (or is not finite).
    pub(crate) fn click_local(self, x: f64, y: f64) -> Option<[f64; 2]> {
        if !self.contains_global(x, y) {
            return None;
        }
        Some([
            (x - f64::from(self.x)).clamp(0.0, f64::from(self.width)),
            (y - f64::from(self.y)).clamp(0.0, f64::from(self.height)),
        ])
    }

    /// A pointer inside the target in selection-local points, or `None` when
    /// it is outside the target or not finite.
    pub(crate) fn inside_local(self, x: f64, y: f64) -> Option<[f64; 2]> {
        self.click_local(x, y)
    }

    /// A pointer in selection-local points clipped to the target. Non-finite
    /// input is dropped.
    #[cfg(test)]
    pub(crate) fn clipped_local(self, x: f64, y: f64) -> Option<[f64; 2]> {
        if !self.valid() || !x.is_finite() || !y.is_finite() {
            return None;
        }
        Some([
            (x - f64::from(self.x)).clamp(0.0, f64::from(self.width)),
            (y - f64::from(self.y)).clamp(0.0, f64::from(self.height)),
        ])
    }

    /// A selection-local point clipped to the target. Non-finite input is
    /// dropped.
    pub(crate) fn clipped_point(self, point: [f64; 2]) -> Option<[f64; 2]> {
        if !self.valid() || !point[0].is_finite() || !point[1].is_finite() {
            return None;
        }
        Some([
            point[0].clamp(0.0, f64::from(self.width)),
            point[1].clamp(0.0, f64::from(self.height)),
        ])
    }
}
