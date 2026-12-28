//! Annotation colors are RGB values stored in the screenshot document.

pub(crate) const PALETTE: [(&str, [u8; 3]); 10] = [
    ("Black", [0x17, 0x17, 0x17]),
    ("Red", [0xed, 0x38, 0x38]),
    ("Orange", [0xff, 0x81, 0x2d]),
    ("Yellow", [0xff, 0xdc, 0x00]),
    ("Green", [0x26, 0xb6, 0x53]),
    ("Teal", [0x00, 0xb9, 0xaa]),
    ("Blue", [0x24, 0x77, 0xed]),
    ("Purple", [0x95, 0x51, 0xed]),
    ("Pink", [0xff, 0x54, 0xa7]),
    ("White", [0xff, 0xff, 0xff]),
];

pub(crate) const HIGHLIGHTERS: [(&str, [u8; 3]); 10] = [
    ("Limoncello", [0xff, 0xdc, 0x00]),
    ("Marmalade", [0xff, 0x91, 0x2f]),
    ("Guava", [0xff, 0x71, 0x61]),
    ("Bubblegum", [0xff, 0x72, 0xb9]),
    ("Wisteria", [0xc4, 0x91, 0xff]),
    ("Glacier", [0x58, 0xba, 0xff]),
    ("Lagoon", [0x4c, 0xde, 0xef]),
    ("Wasabi", [0x50, 0xe8, 0x87]),
    ("Marshmallow", [0xff, 0xff, 0xff]),
    ("Licorice", [0x17, 0x17, 0x17]),
];

pub(crate) const WIDTHS: [u16; 9] = [1, 2, 3, 4, 6, 8, 12, 16, 24];
pub(crate) const FONT_SIZES: [u16; 16] = [
    10, 12, 13, 14, 16, 18, 20, 24, 30, 32, 36, 48, 60, 72, 96, 144,
];
pub(crate) const OPACITIES: [(&str, u8); 5] = [
    ("Faint", 20),
    ("Light", 40),
    ("Medium", 60),
    ("Strong", 80),
    ("Full", 100),
];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Rectangle,
    Rounded,
    Ellipse,
}

impl Shape {
    pub(crate) const ALL: [Self; 3] = [Self::Rectangle, Self::Rounded, Self::Ellipse];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::Rounded => "Rounded",
            Self::Ellipse => "Ellipse",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ArrowKind {
    #[default]
    Straight,
    Curved,
    Elbow,
}

impl ArrowKind {
    pub(crate) const ALL: [Self; 3] = [Self::Straight, Self::Curved, Self::Elbow];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Straight => "Straight",
            Self::Curved => "Curved",
            Self::Elbow => "Elbow",
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ArrowCap {
    #[default]
    None,
    Chevron,
    Triangle,
    Dot,
}

impl ArrowCap {
    pub(crate) const ALL: [Self; 4] = [Self::None, Self::Chevron, Self::Triangle, Self::Dot];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Chevron => "Chevron",
            Self::Triangle => "Triangle",
            Self::Dot => "Dot",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TextStyle {
    Standard,
    Rounded,
    Outlined,
    Mono,
    Label,
    MonoLabel,
    Pill,
}

impl TextStyle {
    pub(crate) const ALL: [Self; 7] = [
        Self::Standard,
        Self::Rounded,
        Self::Outlined,
        Self::Mono,
        Self::Label,
        Self::MonoLabel,
        Self::Pill,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Rounded => "Rounded",
            Self::Outlined => "Outlined",
            Self::Mono => "Mono",
            Self::Label => "Label",
            Self::MonoLabel => "Mono label",
            Self::Pill => "Pill",
        }
    }

    pub(crate) fn backed(self) -> bool {
        matches!(self, Self::Label | Self::MonoLabel | Self::Pill)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Redaction {
    Pixelate,
    Secure,
    Smooth,
    Black,
}

impl Redaction {
    pub(crate) const ALL: [Self; 4] = [Self::Pixelate, Self::Secure, Self::Smooth, Self::Black];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pixelate => "Pixelate",
            Self::Secure => "Blur (secure)",
            Self::Smooth => "Blur (smooth)",
            Self::Black => "Black Out",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Style {
    pub(crate) color: [u8; 3],
    pub(crate) size: u16,
    pub(crate) shape: Shape,
    pub(crate) text: TextStyle,
    pub(crate) opacity: u8,
    pub(crate) background_opacity: u8,
    pub(crate) redaction: Redaction,
    pub(crate) strength: u8,
    pub(crate) filled: bool,
    pub(crate) arrow_kind: ArrowKind,
    pub(crate) arrow_start: ArrowCap,
    pub(crate) arrow_end: ArrowCap,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            color: PALETTE[1].1,
            size: 4,
            shape: Shape::Rectangle,
            text: TextStyle::Standard,
            opacity: 40,
            background_opacity: 100,
            redaction: Redaction::Black,
            strength: 40,
            filled: false,
            arrow_kind: ArrowKind::Straight,
            arrow_start: ArrowCap::None,
            arrow_end: ArrowCap::Chevron,
        }
    }
}

impl Style {
    pub(super) fn legacy(tool: super::marks::Tool) -> Self {
        use super::marks::Tool;
        Self {
            color: [255, 59, 48],
            size: match tool {
                Tool::Text => 22,
                // Zero preserves the original pen width and arrow geometry.
                Tool::Pen | Tool::Arrow => 0,
                _ => 4,
            },
            ..Self::default()
        }
    }

    pub(crate) fn highlight() -> Self {
        Self {
            color: HIGHLIGHTERS[0].1,
            ..Self::default()
        }
    }

    pub(crate) fn text() -> Self {
        Self {
            size: 24,
            ..Self::default()
        }
    }
}

pub(crate) fn parse_hex(input: &str) -> Option<[u8; 3]> {
    let hex = input.strip_prefix('#').unwrap_or(input);
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([red, green, blue])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_defaults_match_the_initial_picker_values() {
        let ink = Style::default();
        assert_eq!(Some(ink.color), parse_hex("#ed3838"));
        assert_eq!(ink.size, 4);
        assert_eq!(ink.shape, Shape::Rectangle);
        assert_eq!(ink.redaction, Redaction::Black);
        assert_eq!(ink.strength, 40);
        assert!(!ink.filled);
        assert_eq!(ink.arrow_kind, ArrowKind::Straight);
        assert_eq!(ink.arrow_start, ArrowCap::None);
        assert_eq!(ink.arrow_end, ArrowCap::Chevron);
        assert!(!Style::legacy(super::super::marks::Tool::Box).filled);
        assert_eq!(Some(Style::highlight().color), parse_hex("#ffdc00"));
        assert_eq!(Style::highlight().opacity, 40);
        assert_eq!(Style::text().text, TextStyle::Standard);
        assert_eq!(Style::text().size, 24);
        assert_eq!(Style::text().background_opacity, 100);
    }

    #[test]
    fn only_backed_styles_offer_background_opacity() {
        let backed: Vec<_> = TextStyle::ALL
            .into_iter()
            .filter(|style| style.backed())
            .map(TextStyle::name)
            .collect();
        assert_eq!(backed, ["Label", "Mono label", "Pill"]);
    }

    #[test]
    fn custom_color_accepts_six_hex_digits_with_an_optional_hash() {
        assert_eq!(parse_hex("00aBfF"), Some([0, 171, 255]));
        assert_eq!(parse_hex("#00AbFf"), Some([0, 171, 255]));
        for invalid in [
            "", "#abc", "##123456", "12345678", "+12345", " 12345", "é1234",
        ] {
            assert_eq!(parse_hex(invalid), None, "{invalid:?}");
        }
    }
}
