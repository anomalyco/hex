use super::super::style::{
    FONT_SIZES, HIGHLIGHTERS, OPACITIES, PALETTE, Redaction, Shape, TextStyle, WIDTHS,
};
use super::{CHEVRON, GAP, Paint, Style, TRIGGER_PX, Tool, preview, surface, tr};
use crate::desktop::i18n::tr_fill;

pub(super) const OPACITY_WIDTH: f32 = 52.0;
const COLOR_WIDTH: f32 = 44.0;
const ICON_TRIGGER_WIDTH: f32 = 44.0;
const TEXT_WIDTH: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Picker {
    Color,
    Width,
    Arrow,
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
        Tool::Pen | Tool::Line => &[Color, Width],
        Tool::Arrow => &[Color, Width, Arrow],
        Tool::Box => &[Color, Width, Shape],
        Tool::Highlight => &[Color, Opacity],
        Tool::Spotlight => &[Spotlight],
        Tool::Redact => &[Mask],
        Tool::Text if style.text.backed() => &[Color, Font, Text, Background],
        Tool::Text => &[Color, Font, Text],
        Tool::Step => &[Color, Font],
    }
}

pub(super) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Shared fixed width for the stroke-width and font-size slots so switching
/// between them (or across tools) never shifts neighboring controls.
pub(super) fn size_slot_width(p: Paint) -> f32 {
    let font = p.tabular(p.meta());
    let width_trigger = 2.0 * TRIGGER_PX
        + preview::WIDTH_SAMPLE_W
        + 2.0 * GAP
        + surface::measure(&tr_fill("{} px", "24"), font).ceil()
        + CHEVRON;
    let font_trigger =
        2.0 * TRIGGER_PX + GAP + surface::measure(&tr_fill("{} px", "144"), font).ceil() + CHEVRON;
    width_trigger.max(font_trigger)
}

impl Picker {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Color => "annotation-color",
            Self::Width => "annotation-width",
            Self::Arrow => "annotation-arrow",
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
            Self::Arrow => tr("Arrow style"),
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
        matches!(self, Self::Width | Self::Font)
    }

    pub(super) fn width(self, _style: Style, p: Paint) -> f32 {
        match self {
            Self::Color => COLOR_WIDTH,
            Self::Arrow | Self::Shape | Self::Spotlight | Self::Mask => ICON_TRIGGER_WIDTH,
            Self::Opacity | Self::Background => OPACITY_WIDTH,
            Self::Text => TEXT_WIDTH,
            Self::Width | Self::Font => size_slot_width(p),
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
            Self::Arrow => format!(
                "{}, {} → {}",
                tr(style.arrow_kind.name()),
                tr(style.arrow_start.name()),
                tr(style.arrow_end.name()),
            ),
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

    /// Label for a choice in the context of `tool`. Highlight colors use
    /// their highlighter names (Limoncello, Marmalade, …) before the generic
    /// palette names.
    pub(super) fn label_for(self, tool: Tool, style: Style) -> String {
        if tool == Tool::Highlight
            && self == Self::Color
            && let Some((name, _)) = HIGHLIGHTERS.iter().find(|(_, color)| *color == style.color)
        {
            return tr(name).to_owned();
        }
        self.label(style)
    }

    /// Each preview is the result of applying just that property.
    pub(super) fn choices(self, s: Style) -> Vec<Style> {
        match self {
            Self::Color => PALETTE.map(|(_, color)| Style { color, ..s }).to_vec(),
            Self::Width => WIDTHS.map(|size| Style { size, ..s }).to_vec(),
            Self::Arrow => super::arrow::choices(s),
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

    /// Choices for `self` in the context of `tool`. The unified Highlight
    /// color picker offers the ten highlighter colors rather than the palette.
    pub(super) fn choices_for(self, tool: Tool, style: Style) -> Vec<Style> {
        if tool == Tool::Highlight && self == Self::Color {
            HIGHLIGHTERS
                .map(|(_, color)| Style { color, ..style })
                .to_vec()
        } else {
            self.choices(style)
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
    fn filled_box_keeps_stroke_width_in_place() {
        assert_eq!(
            controls(Tool::Box, Style::default()),
            &[Picker::Color, Picker::Width, Picker::Shape]
        );
        assert_eq!(
            controls(
                Tool::Box,
                Style {
                    filled: true,
                    ..Style::default()
                }
            ),
            &[Picker::Color, Picker::Width, Picker::Shape]
        );
    }

    #[test]
    fn trigger_slots_are_fixed_width_and_compact() {
        let p = Paint::new(false, 1.0);
        let style = Style::default();
        assert_eq!(Picker::Color.width(style, p), 44.0);
        for picker in [
            Picker::Arrow,
            Picker::Shape,
            Picker::Spotlight,
            Picker::Mask,
        ] {
            assert_eq!(picker.width(style, p), 44.0, "{picker:?}");
            assert!(!picker.has_label(), "{picker:?}");
        }
        assert_eq!(Picker::Text.width(style, p), 52.0);
        assert!(!Picker::Text.has_label());
        assert_eq!(Picker::Opacity.width(style, p), OPACITY_WIDTH);
        assert_eq!(Picker::Background.width(style, p), OPACITY_WIDTH);
        assert_eq!(Picker::Width.width(style, p), Picker::Font.width(style, p));
        assert!(Picker::Width.has_label() && Picker::Font.has_label());
        let font = p.tabular(p.meta());
        let expected = (2.0 * TRIGGER_PX
            + preview::WIDTH_SAMPLE_W
            + 2.0 * GAP
            + surface::measure(&tr_fill("{} px", "24"), font).ceil()
            + CHEVRON)
            .max(
                2.0 * TRIGGER_PX
                    + GAP
                    + surface::measure(&tr_fill("{} px", "144"), font).ceil()
                    + CHEVRON,
            );
        assert_eq!(size_slot_width(p), expected);
    }

    #[test]
    fn highlight_color_choices_use_highlighter_names_and_colors() {
        let style = Style::highlight();
        let choices = Picker::Color.choices_for(Tool::Highlight, style);
        assert_eq!(choices.len(), HIGHLIGHTERS.len());
        for (choice, (name, color)) in choices.into_iter().zip(HIGHLIGHTERS) {
            assert_eq!(choice.color, color);
            assert_eq!(Picker::Color.label_for(Tool::Highlight, choice), tr(name));
        }
        let custom = Style {
            color: [12, 34, 56],
            ..style
        };
        assert_eq!(Picker::Color.label_for(Tool::Highlight, custom), "#0c2238");
    }
}
