use super::super::style::{FONT_SIZES, OPACITIES, PALETTE, Redaction, Shape, TextStyle, WIDTHS};
use super::{Style, Tool, tr};
use crate::desktop::i18n::tr_fill;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picker {
    Color,
    Width,
    Shape,
    Spotlight,
    Mask,
    Opacity,
    Background,
    Font,
    Text,
}

pub(super) fn controls(tool: Tool, style: Style) -> &'static [Picker] {
    use Picker::*;
    match tool {
        Tool::Select | Tool::Crop => &[],
        Tool::Pen | Tool::Line | Tool::Arrow => &[Color, Width],
        Tool::Box => &[Shape, Color, Width],
        Tool::Highlight => &[Opacity],
        Tool::Spotlight => &[Spotlight],
        Tool::Redact => &[Mask],
        Tool::Text if style.text.backed() => &[Color, Font, Text, Background],
        Tool::Text => &[Color, Font, Text],
    }
}

pub(super) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl Picker {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Color => "annotation-color",
            Self::Width => "annotation-width",
            Self::Shape => "annotation-shape",
            Self::Spotlight => "annotation-spotlight",
            Self::Mask => "annotation-mask",
            Self::Opacity => "annotation-opacity",
            Self::Background => "annotation-background",
            Self::Font => "annotation-font",
            Self::Text => "annotation-text-style",
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Color => tr("Color"),
            Self::Width => tr("Stroke width"),
            Self::Shape => tr("Shape"),
            Self::Spotlight => tr("Spotlight shape"),
            Self::Mask => tr("Redaction style"),
            Self::Opacity => tr("Opacity"),
            Self::Background => tr("Background opacity"),
            Self::Font => tr("Font size"),
            Self::Text => tr("Text style"),
        }
    }

    pub(super) fn width(self, available: f32) -> f32 {
        if available < 448.0 {
            return match self {
                Self::Color => 52.0,
                Self::Width => 112.0,
                Self::Opacity | Self::Background => 56.0,
                Self::Font => 72.0,
                Self::Shape | Self::Text => (available - 204.0).clamp(96.0, 184.0),
                Self::Spotlight | Self::Mask => (available - 192.0).clamp(112.0, 160.0),
            };
        }
        match self {
            Self::Color => 64.0,
            Self::Width => 128.0,
            Self::Opacity | Self::Background => 80.0,
            Self::Font => 96.0,
            Self::Shape | Self::Spotlight | Self::Mask | Self::Text => 184.0,
        }
    }

    pub(super) fn label(self, style: Style) -> String {
        match self {
            Self::Color => PALETTE
                .iter()
                .find(|(_, color)| *color == style.color)
                .map_or_else(|| hex(style.color), |(name, _)| tr(name).to_owned()),
            Self::Width | Self::Font => tr_fill("{} px", &style.size.to_string()),
            Self::Shape | Self::Spotlight => tr(style.shape.name()).to_owned(),
            Self::Mask => tr(style.redaction.name()).to_owned(),
            Self::Text => tr(style.text.name()).to_owned(),
            Self::Opacity | Self::Background => {
                let alpha = if self == Self::Opacity {
                    style.opacity
                } else {
                    style.background_opacity
                };
                OPACITIES
                    .iter()
                    .find(|(_, v)| *v == alpha)
                    .map_or_else(|| format!("{alpha}%"), |(name, _)| tr(name).to_owned())
            }
        }
    }

    /// Each preview is the result of applying just that property.
    pub(super) fn choices(self, s: Style) -> Vec<Style> {
        match self {
            Self::Color => PALETTE.map(|(_, color)| Style { color, ..s }).to_vec(),
            Self::Width => WIDTHS.map(|size| Style { size, ..s }).to_vec(),
            Self::Font => FONT_SIZES.map(|size| Style { size, ..s }).to_vec(),
            Self::Shape | Self::Spotlight => Shape::ALL.map(|shape| Style { shape, ..s }).to_vec(),
            Self::Mask => Redaction::ALL
                .map(|redaction| Style { redaction, ..s })
                .to_vec(),
            Self::Text => TextStyle::ALL.map(|text| Style { text, ..s }).to_vec(),
            Self::Opacity => OPACITIES
                .map(|(_, opacity)| Style { opacity, ..s })
                .to_vec(),
            Self::Background => OPACITIES
                .map(|(_, background_opacity)| Style {
                    background_opacity,
                    ..s
                })
                .to_vec(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_changes_leave_highlight_opacity_and_text_ink_alone() {
        for text in TextStyle::ALL {
            let style = Style {
                text,
                ..Style::text()
            };
            assert_eq!(
                controls(Tool::Text, style).contains(&Picker::Background),
                text.backed()
            );
            for (choice, (_, alpha)) in Picker::Background.choices(style).into_iter().zip(OPACITIES)
            {
                assert_eq!(
                    choice,
                    Style {
                        background_opacity: alpha,
                        ..style
                    }
                );
            }
        }
    }

    #[test]
    fn every_effect_preserves_the_current_strength() {
        let style = Style {
            strength: 73,
            ..Style::default()
        };
        for (choice, redaction) in Picker::Mask.choices(style).into_iter().zip(Redaction::ALL) {
            assert_eq!(choice, Style { redaction, ..style });
        }
    }

    #[test]
    fn custom_rgb_round_trips_through_the_field() {
        let color = [0, 12, 255];
        assert_eq!(super::super::parse_hex(&hex(color)), Some(color));
    }
}
