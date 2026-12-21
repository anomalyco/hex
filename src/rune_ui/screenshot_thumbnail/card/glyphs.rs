//! Stroked glyphs for Quick Access thumbnail cards.

use rune::Icon;

/// Defines a Quick Access icon and its optical draw size. Every stroked glyph
/// scales its SVG `stroke-width` by `view / size` so all glyphs render at the
/// theme's `1.0 pt` outline weight with `round` caps and joins (`PLAY` and
/// `VOLUME` mirror `crate::rune_ui::icons`; `PENCIL`, `TRASH`, `FOLDER`, and
/// `COPY` mirror `rune_theme_opencode::icons`; `DISMISS`, `PIN`, and `SCISSORS`
/// are optically balanced on the 16 pt grid).
macro_rules! glyph {
    (
        $static:ident,
        $size_const:ident,
        $name:literal,
        $view:literal,
        $size:literal,
        $width:literal,
        $d:literal $(,)?
    ) => {
        pub(super) static $static: Icon = Icon {
            name: $name,
            view: $view,
            body: concat!(
                "<path d=\"",
                $d,
                "\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"",
                $width,
                "\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            ),
        };
        pub(super) const $size_const: f32 = $size;
    };
}

glyph!(
    DISMISS,
    DISMISS_SIZE,
    "hex-qa-dismiss",
    16.0,
    16.0,
    "1",
    "M3.5 12.5 12.5 3.5M3.5 3.5 12.5 12.5",
);
glyph!(
    PIN,
    PIN_SIZE,
    "hex-qa-pin",
    16.0,
    16.0,
    "1",
    "M8.81 2.75 13.25 7.19M9.62 3.56 6.38 6.79 4.37 6.38 3.15 7.60 8.40 12.85 9.62 11.63 9.21 9.62 12.44 6.38M5.78 10.22 2.75 13.25",
);
glyph!(
    PLAY,
    PLAY_SIZE,
    "hex-qa-play",
    24.0,
    15.0,
    "1.6",
    "M6 4.5v15a1 1 0 0 0 1.5.86l12.5-7.5a1 1 0 0 0 0-1.72L7.5 3.64A1 1 0 0 0 6 4.5z",
);
glyph!(
    PENCIL,
    PENCIL_SIZE,
    "hex-qa-pencil",
    20.0,
    15.0,
    "1.333",
    "M9.58301 17.9166H17.9163M17.9163 5.83325L14.1663 2.08325L2.08301 14.1666V17.9166H5.83301L17.9163 5.83325Z",
);
glyph!(
    SCISSORS,
    SCISSORS_SIZE,
    "hex-qa-scissors",
    16.0,
    16.0,
    "1",
    "M5.8 4.9a1.9 1.9 0 1 1-3.8 0 1.9 1.9 0 1 1 3.8 0ZM5.8 11.1a1.9 1.9 0 1 1-3.8 0 1.9 1.9 0 1 1 3.8 0ZM5.45 6l8.55 5.75M5.45 10 14 4.25",
);
glyph!(
    TRASH,
    TRASH_SIZE,
    "hex-qa-trash",
    16.0,
    15.0,
    "1.067",
    "M5.5 4.5H2.5L4 14.5H12L13.5 4.5H10.5M5.5 4.5V1.5H10.5V4.5M5.5 4.5H10.5M6.5 11.5L6 7M9.5 11.5L10 7",
);
glyph!(
    FOLDER,
    FOLDER_SIZE,
    "hex-qa-folder",
    16.0,
    14.5,
    "1.103",
    "M1.5 13.5V2.5H5.5L8.5 5.5H14.5V13.5H1.5Z",
);
glyph!(
    COPY,
    COPY_SIZE,
    "hex-qa-copy",
    16.0,
    15.0,
    "1.067",
    "M9.5 3.5V1.5H1.5V10.5H4.5M6.5 14.5V5.5H14.5V14.5H6.5Z",
);
glyph!(
    VOLUME,
    VOLUME_SIZE,
    "hex-qa-volume",
    24.0,
    13.0,
    "1.846",
    "M11 4.702a.705.705 0 0 0-1.203-.498L6.413 7.587A1.4 1.4 0 0 1 5.416 8H3a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2.416a1.4 1.4 0 0 1 .997.413l3.383 3.384A.705.705 0 0 0 11 19.298zM16 9a5 5 0 0 1 0 6M19.364 18.364a9 9 0 0 0 0-12.728",
);
