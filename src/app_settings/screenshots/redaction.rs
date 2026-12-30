//! How the screenshot editor hides what a redaction covers, saved as
//! `screenshots.redaction_style` and `screenshots.redaction_strength`.

use super::*;

/// How a redaction hides what it covers.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenshotRedaction {
    Pixelate,
    Secure,
    Smooth,
    #[default]
    Black,
}

impl ScreenshotRedaction {
    /// Every choice, in the order the editor shows them.
    pub const ALL: [Self; 4] = [Self::Pixelate, Self::Secure, Self::Smooth, Self::Black];

    /// The English label the editor shows.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pixelate => "Pixelate",
            Self::Secure => "Blur (secure)",
            Self::Smooth => "Blur (smooth)",
            Self::Black => "Black Out",
        }
    }
}

/// The strength a new redaction starts with, 1 to 100.
pub const DEFAULT_REDACTION_STRENGTH: u8 = 40;
