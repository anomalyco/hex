use rune::{Color, El, Icon, el, row, text};
use rune_theme_opencode::icons::CHECK;

use super::super::marks::Ink;
use super::super::style::{PALETTE, Redaction, Shape};
use super::super::text as annotation;
use super::{ITEM_HEIGHT, Paint, Picker, Style, Tool};
use crate::rune_ui::capture_capsule::surface;

pub(super) const WIDTH_SAMPLE_W: f32 = 24.0;
pub(super) const TEXT_TILE_W: f32 = 26.0;
pub(super) const TEXT_TILE_BACKED_W: f32 = 28.0;
pub(super) const TEXT_TILE_H: f32 = 20.0;
const FONT_PREVIEW_W: f32 = 58.0;

pub(super) fn text_tile_width(style: Style) -> f32 {
    if style.text.backed() {
        TEXT_TILE_BACKED_W
    } else {
        TEXT_TILE_W
    }
}

pub(super) fn font_preview_size(px: u16) -> f32 {
    let t = ((f32::from(px) - 10.0) / (144.0 - 10.0)).clamp(0.0, 1.0);
    9.5 + t.powf(0.65) * 26.5
}

pub(super) fn font_row_height(px: u16) -> f32 {
    (font_preview_size(px) * 1.2 + 8.0).ceil().max(ITEM_HEIGHT)
}

fn pigment([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

pub(super) fn swatch(p: Paint, rgb: [u8; 3], checked: bool, width: f32) -> El {
    let outer = width.min(22.0);
    let inner = outer - 6.0;
    let mut dot = row()
        .size(inner, inner)
        .center()
        .radius(inner * 0.5)
        .fill(pigment(rgb))
        .border(p.hair, p.k.c.border_strong);
    if checked {
        let contrast = if rgb == PALETTE[0].1 {
            p.k.c.white
        } else {
            p.k.c.black
        };
        dot = dot.child(rune::icon(&CHECK, 12.0).color(contrast));
    }
    let mut ring = row().size(outer, outer).center().radius(outer * 0.5);
    if checked {
        ring = ring.border(2.0, p.text());
    }
    ring.child(dot)
}

pub(super) fn shape_icon(shape: Shape, filled: bool) -> &'static Icon {
    static RECT: Icon = Icon {
        name: "annotation-rectangle",
        view: 24.0,
        body: r#"<path d="M3 5h18v14H3Z" fill="none" stroke="currentColor" stroke-width="2"/>"#,
    };
    static RECT_FILL: Icon = Icon {
        name: "annotation-rectangle-filled",
        view: 24.0,
        body: r#"<rect x="2" y="4" width="20" height="16" fill="currentColor"/>"#,
    };
    static ROUND: Icon = Icon {
        name: "annotation-rounded",
        view: 24.0,
        body: r#"<rect x="3" y="5" width="18" height="14" rx="5" fill="none" stroke="currentColor" stroke-width="2"/>"#,
    };
    static ROUND_FILL: Icon = Icon {
        name: "annotation-rounded-filled",
        view: 24.0,
        body: r#"<rect x="2" y="4" width="20" height="16" rx="6" fill="currentColor"/>"#,
    };
    static OVAL: Icon = Icon {
        name: "annotation-ellipse",
        view: 24.0,
        body: r#"<ellipse cx="12" cy="12" rx="9" ry="7" fill="none" stroke="currentColor" stroke-width="2"/>"#,
    };
    static OVAL_FILL: Icon = Icon {
        name: "annotation-ellipse-filled",
        view: 24.0,
        body: r#"<ellipse cx="12" cy="12" rx="10" ry="8" fill="currentColor"/>"#,
    };
    match (shape, filled) {
        (Shape::Rectangle, false) => &RECT,
        (Shape::Rectangle, true) => &RECT_FILL,
        (Shape::Rounded, false) => &ROUND,
        (Shape::Rounded, true) => &ROUND_FILL,
        (Shape::Ellipse, false) => &OVAL,
        (Shape::Ellipse, true) => &OVAL_FILL,
    }
}

fn mask(mode: Redaction) -> &'static Icon {
    static MOSAIC: Icon = Icon {
        name: "annotation-pixelate",
        view: 20.0,
        body: r#"<rect x="1" y="1" width="18" height="18" rx="3" fill="currentColor" opacity=".24"/><path d="M1 1h6v6H1zM13 1h6v6h-6zM7 7h6v6H7zM1 13h6v6H1zM13 13h6v6h-6z" fill="currentColor"/>"#,
    };
    static SECURE: Icon = Icon {
        name: "annotation-secure",
        view: 24.0,
        body: r#"<path d="M9 20C-1 18 6 9 11 3l4 6M13 15h8v6h-8ZM15 15v-2a2 2 0 0 1 4 0v2" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/>"#,
    };
    static SMOOTH: Icon = Icon {
        name: "annotation-smooth",
        view: 24.0,
        body: r#"<path d="M12 3C8 9 5 12 5 15a7 7 0 0 0 14 0c0-3-3-6-7-12Z" fill="none" stroke="currentColor" stroke-width="2"/>"#,
    };
    match mode {
        Redaction::Pixelate => &MOSAIC,
        Redaction::Secure => &SECURE,
        Redaction::Smooth => &SMOOTH,
        Redaction::Black => &crate::rune_ui::icons::REDACT_TOOL,
    }
}

fn opacity(p: Paint, style: Style, background: bool) -> El {
    let alpha = if background {
        style.background_opacity
    } else {
        style.opacity
    };
    let base = if background {
        p.k.c.black.mix(p.k.c.white, 0.25)
    } else if style.color == PALETTE[9].1 {
        p.k.c.layer_03
    } else {
        p.k.c.white
    };
    let fill = base.mix(pigment(style.color), f32::from(alpha) / 100.0);
    let luminance = fill.r * 0.2126 + fill.g * 0.7152 + fill.b * 0.0722;
    let fg = if luminance > 0.18 {
        p.k.c.black
    } else {
        p.k.c.white
    };
    row()
        .size(24.0, 18.0)
        .radius(p.k.radius.sm)
        .center()
        .fill(fill)
        .child(text("Aa").font(p.meta()).color(fg))
}

pub(super) fn sample(p: Paint, picker: Picker, style: Style) -> El {
    match picker {
        Picker::Color => swatch(p, style.color, false, 20.0),
        Picker::Width => {
            let w = (f32::from(style.size) * 0.75).max(1.0);
            el().size(WIDTH_SAMPLE_W, w).radius(w / 2.0).fill(p.text())
        }
        Picker::Shape => rune::icon(shape_icon(style.shape, style.filled), 16.0).color(p.text()),
        Picker::Spotlight => rune::icon(shape_icon(style.shape, false), 16.0).color(p.text()),
        Picker::Mask => rune::icon(mask(style.redaction), 16.0).color(p.text()),
        Picker::Opacity | Picker::Background => opacity(p, style, picker == Picker::Background),
        Picker::Font => {
            let size = font_preview_size(style.size);
            let font = annotation::font(Style::text(), size / 24.0);
            row()
                .size(FONT_PREVIEW_W, font_row_height(style.size) - 4.0)
                .center_y()
                .child(text("Aa").font(font).color(p.text()).single_line())
        }
        Picker::Text => {
            let tile_w = text_tile_width(style);
            let style = Style { size: 11, ..style };
            let face = annotation::font(style, 1.0);
            let width = surface::measure("Aa", face);
            let mut ink = Ink::new(
                Tool::Text,
                [
                    (tile_w - width) * 0.5,
                    (TEXT_TILE_H - face.line_height) * 0.5,
                ],
                style,
            );
            ink.text = "Aa".to_owned();
            let mut tile = el().size(tile_w, TEXT_TILE_H);
            if !style.text.backed() {
                let rgb = pigment(style.color);
                let dark = rgb.r * 0.2126 + rgb.g * 0.7152 + rgb.b * 0.0722 < 0.18;
                tile =
                    tile.radius(p.k.radius.sm)
                        .fill(if dark { p.k.c.white } else { p.k.c.black });
            }
            tile.child(annotation::label(&ink, 1.0, 1.0))
        }
    }
}
