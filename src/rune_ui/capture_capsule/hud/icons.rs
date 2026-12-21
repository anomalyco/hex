//! HUD line icons on the 16 × 16 grid with 1 pt strokes (v15 metrics).
//!
//! Kit/theme glyphs are reused where they already match (`OPTIONS`,
//! chevrons, check); the recording HUD's own glyphs are drawn
//! here once, shared by setup, live, and menus. Draw with
//! `rune::icon(&icons::MIC, 16.0)` and colour through the view's `Paint`.

pub(crate) use rune_theme_opencode::icons::{
    CHECK, CHEVRON_DOWN, CHEVRON_LEFT, SLIDERS as OPTIONS,
};

macro_rules! hud_icon {
    ($static:ident, $name:literal, [$($d:literal),+ $(,)?]) => {
        pub(crate) static $static: rune::Icon = rune::Icon {
            name: $name,
            view: 16.0,
            body: concat!($(
                "<path d=\"", $d,
                "\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            ),+),
        };
    };
}

hud_icon!(
    AREA,
    "hex-hud-area",
    ["M3 6V3H6", "M10 3H13V6", "M13 10V13H10", "M6 13H3V10",]
);
hud_icon!(
    WINDOW,
    "hex-hud-window",
    [
        "M4 3H12C12.828 3 13.5 3.672 13.5 4.5V11.5C13.5 12.328 12.828 13 12 13H4C3.172 13 2.5 12.328 2.5 11.5V4.5C2.5 3.672 3.172 3 4 3Z",
        "M2.5 6H13.5",
    ]
);
hud_icon!(
    FULL_SCREEN,
    "hex-hud-full-screen",
    ["M2.5 3.5H13.5V11.5H2.5Z", "M5.5 13.5H10.5", "M8 11.5V13.5"]
);
hud_icon!(
    MIC,
    "hex-hud-mic",
    [
        "M8 2.5C9.105 2.5 10 3.395 10 4.5V7.5C10 8.605 9.105 9.5 8 9.5C6.895 9.5 6 8.605 6 7.5V4.5C6 3.395 6.895 2.5 8 2.5Z",
        "M4 7.5C4 9.709 5.791 11.5 8 11.5C10.209 11.5 12 9.709 12 7.5",
        "M8 11.5V13.5",
        "M6 13.5H10",
    ]
);
// The prototype's 19-unit display and speaker normalized to the HUD grid.
hud_icon!(
    SYSTEM_AUDIO,
    "hex-hud-system-audio",
    [
        "M13.3331 6V4C13.3331 3.6463 13.1926 3.3072 12.9426 3.0572C12.6925 2.8071 12.3533 2.6666 11.9997 2.6666H2.6664C2.3128 2.6666 1.9736 2.8071 1.7236 3.0572C1.4735 3.3072 1.3331 3.6463 1.3331 4V9.3333C1.3331 9.6869 1.4735 10.026 1.7236 10.2761C1.9736 10.5261 2.3128 10.6666 2.6664 10.6666H6.6664V13.3333",
        "M5.3331 13.3333H7.3331",
        "M13.9997 8.6666C14.8886 10 14.8886 11.3333 13.9997 12.6666",
        "M8.6664 9.3333H9.9997L11.9997 8V13.3333L9.9997 12H8.6664V9.3333Z",
    ]
);
// The close mark has flat ends, unlike the other rounded HUD paths.
pub(crate) static DISCARD: rune::Icon = rune::Icon {
    name: "hex-hud-discard",
    view: 16.0,
    body: r#"<path d="M12.4446 3.55566L3.55566 12.4446M3.55566 3.55566L12.4446 12.4446" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="butt" stroke-linejoin="round"/>"#,
};
hud_icon!(
    CAMERA,
    "hex-hud-camera",
    [
        "M10.6664 6.6667L14.6664 4.6667V11.3334L10.6664 9.3334",
        "M2.6664 3.3334H9.3331C9.6867 3.3334 10.0259 3.4738 10.2759 3.7239C10.5259 3.9739 10.6664 4.3131 10.6664 4.6667V11.3334C10.6664 11.687 10.5259 12.0261 10.2759 12.2762C10.0259 12.5262 9.6867 12.6667 9.3331 12.6667H2.6664C2.3128 12.6667 1.9736 12.5262 1.7236 12.2762C1.4735 12.0261 1.3331 11.687 1.3331 11.3334V4.6667C1.3331 4.3131 1.4735 3.9739 1.7236 3.7239C1.9736 3.4738 2.3128 3.3334 2.6664 3.3334Z",
    ]
);
hud_icon!(
    CAMERA_UNAVAILABLE,
    "hex-hud-camera-unavailable",
    [
        "M6 3.5H10L11 5H12.5Q14 5 14 6.5V11.5",
        "M10 12.5H3.5Q2 12.5 2 11V6.5Q2 5.5 2.75 5.15",
        "M5.8 8.25A2.25 2.25 0 0 0 8.65 11.1",
        "M8.9 6.45Q10.1 6.7 10.35 7.95",
        "M2 2L14 14",
    ]
);
hud_icon!(
    CLICKS,
    "hex-hud-clicks",
    [
        "M5.5 5.5L13.5 8.5L10 10L8.5 13.5Z",
        "M10 10L13.5 13.5",
        "M1.5 5.5H3",
        "M2.5 2.5L3.75 3.75",
        "M5.5 1.5V3",
        "M7.25 3.75L8.5 2.5",
        "M3.75 7.25L2.5 8.5",
    ]
);
hud_icon!(
    KEYBOARD_SHORTCUTS,
    "hex-hud-keyboard-shortcuts",
    [
        "M3 4.5H13C13.552 4.5 14 4.948 14 5.5V10.5C14 11.052 13.552 11.5 13 11.5H3C2.448 11.5 2 11.052 2 10.5V5.5C2 4.948 2.448 4.5 3 4.5Z",
        "M4.5 7H4.6",
        "M7 7H7.1",
        "M9.5 7H9.6",
        "M12 7H12.1",
        "M5.5 9.5H10.5",
    ]
);
hud_icon!(
    DRAW,
    "hex-hud-draw",
    ["M10.5 2.5L13.5 5.5L5.5 13.5H2.5V10.5Z", "M9 4L12 7",]
);

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Icon;
    use std::collections::HashSet;

    #[test]
    fn hud_glyphs_are_sixteen_point_one_point_line_icons() {
        let glyphs: [&Icon; 11] = [
            &AREA,
            &WINDOW,
            &FULL_SCREEN,
            &MIC,
            &SYSTEM_AUDIO,
            &CAMERA,
            &CAMERA_UNAVAILABLE,
            &CLICKS,
            &KEYBOARD_SHORTCUTS,
            &DRAW,
            &DISCARD,
        ];
        let mut names = HashSet::new();
        for glyph in glyphs {
            assert_eq!(glyph.view, 16.0, "{} view", glyph.name);
            assert!(
                glyph.body.contains("stroke-width=\"1\""),
                "{} stroke width",
                glyph.name
            );
            assert!(
                glyph.name.starts_with("hex-hud-"),
                "{} name prefix",
                glyph.name
            );
            assert!(names.insert(glyph.name), "duplicate icon {}", glyph.name);
        }
    }

    #[test]
    fn kit_glyphs_reused_by_the_hud_are_sixteen_point_icons() {
        for glyph in [&OPTIONS, &CHEVRON_DOWN, &CHEVRON_LEFT, &CHECK] {
            assert_eq!(glyph.view, 16.0, "{} view", glyph.name);
            assert!(!glyph.body.is_empty(), "{} body", glyph.name);
        }
    }
}
