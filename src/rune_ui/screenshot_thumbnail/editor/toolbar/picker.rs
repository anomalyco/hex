use super::super::style::{FONT_SIZES, OPACITIES, PALETTE, Redaction, Shape, TextStyle, WIDTHS};
use super::{CHEVRON, GAP, Paint, Style, TRIGGER_PX, Tool, preview, surface, tr};
use crate::desktop::i18n::tr_fill;

pub(super) const OPACITY_WIDTH: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
        Tool::Box if style.filled => &[Shape, Color],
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

    pub(super) fn has_label(self) -> bool {
        !matches!(self, Self::Color | Self::Opacity | Self::Background)
    }

    pub(super) fn width(self, style: Style, p: Paint) -> f32 {
        match self {
            Self::Color => 44.0,
            Self::Opacity | Self::Background => OPACITY_WIDTH,
            _ => {
                let preview = match self {
                    Self::Font => 0.0,
                    Self::Width => preview::WIDTH_SAMPLE_W,
                    Self::Text => preview::text_tile_width(style),
                    Self::Shape | Self::Spotlight | Self::Mask => 16.0,
                    Self::Color | Self::Opacity | Self::Background => 0.0,
                };
                let gaps = if preview > 0.0 { 2.0 * GAP } else { GAP };
                let text = surface::measure(&self.label(style), p.meta()).ceil();
                2.0 * TRIGGER_PX + preview + gaps + text + CHEVRON
            }
        }
    }

    pub(super) fn has_slider(self, style: Style) -> bool {
        self == Self::Spotlight || (self == Self::Mask && style.redaction != Redaction::Black)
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

    #[test]
    fn filled_box_hides_stroke_width_while_outlined_box_shows_it() {
        assert_eq!(
            controls(Tool::Box, Style::default()),
            &[Picker::Shape, Picker::Color, Picker::Width]
        );
        assert_eq!(
            controls(
                Tool::Box,
                Style {
                    filled: true,
                    ..Style::default()
                }
            ),
            &[Picker::Shape, Picker::Color]
        );
    }

    #[test]
    fn text_picker_width_hugs_its_active_label_without_excess_padding() {
        let p = Paint::new(false, 1.0);
        for text in TextStyle::ALL {
            let style = Style {
                text,
                ..Style::text()
            };
            let measured = surface::measure(tr(text.name()), p.meta()).ceil();
            let expected =
                2.0 * TRIGGER_PX + preview::text_tile_width(style) + 2.0 * GAP + measured + CHEVRON;
            assert_eq!(Picker::Text.width(style, p), expected, "{text:?}");
            assert!(
                expected < 144.0,
                "{text:?} trigger width {expected} should hug tighter than 144"
            );
        }
    }
}
