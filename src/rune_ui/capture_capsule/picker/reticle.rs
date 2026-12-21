//! Per-purpose unified capture reticle (Screenshot, OCR, Recording) and the
//! compact 18 pt pointer disc for Window and Full screen modes.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use rune::{El, TextStyle, el, text};

use super::unified::Purpose;
use crate::rune_ui::controls::Paint;

/// Reticle bounding box: matches the 20 × 20 pt Screenshot crosshair span so
/// all three Area modes center on the exact pointer pixel with zero shift.
pub(super) const RETICLE: f32 = 20.0;
/// Compact 18 pt pointer disc diameter for Window and Full screen modes.
pub(super) const POINTER_DISC: f32 = 18.0;

/// 20 pt total crosshair span for Screenshot (`Purpose::Shot`).
const SHOT_ARM: f32 = 10.0;
/// 18 pt total crosshair span for OCR (`Purpose::Text`) and Recording (`Purpose::Record`).
const ARM: f32 = 9.0;
const ARM_W: f32 = 1.0;
const CENTER_DISC: f32 = 7.0;
const CENTER_OPACITY: f32 = 0.3;
const HALO_OPACITY: f32 = 0.5;
const OCR_HALO_OPACITY: f32 = 0.75;
const RECORD_DOT: f32 = 4.5;
const RECORD_DOT_OFFSET: f32 = 7.0;
const OCR_TAG_OFFSET: f32 = 4.5;
const OCR_TAG_W: f32 = 22.0;
const OCR_TAG_H: f32 = 11.0;
const OCR_TAG_RADIUS: f32 = 2.5;
const OCR_TAG_FILL_ALPHA: f32 = 0.88;
const OCR_TAG_BORDER_ALPHA: f32 = 0.22;
const OCR_TAG_FONT: TextStyle = TextStyle::new(7.5, 650.0).lh(OCR_TAG_H).tracking(0.22);

/// Whether a bottom-right reticle cue would run off the display's right or
/// bottom edge and should flip to the opposite side of the crosshair.
pub(super) fn flip_for_edge(
    purpose: Purpose,
    pointer: Option<[f32; 2]>,
    [sw, sh]: [f32; 2],
) -> [bool; 2] {
    let Some([px, py]) = pointer else {
        return [false, false];
    };
    match purpose {
        Purpose::Shot => [false, false],
        Purpose::Record => {
            let reach = RECORD_DOT_OFFSET + RECORD_DOT * 0.5 + 1.0;
            [px + reach > sw, py + reach > sh]
        }
        Purpose::Text => [
            px + OCR_TAG_OFFSET + OCR_TAG_W > sw - super::BADGE_MARGIN,
            py + OCR_TAG_OFFSET + OCR_TAG_H > sh - super::BADGE_MARGIN,
        ],
    }
}

/// Unified capture Area-mode reticle: continuous dark crossing bars (20 pt
/// span for Screenshot, 18 pt span for OCR and Recording) over an isolated
/// translucent white halo (0.5 opacity for Screenshot and Recording, 0.75 for
/// OCR, so the crossing never double-brightens) and a white-haloed dark
/// behind-arms 7 pt center disc, plus bottom-right micro-cues for Recording
/// and OCR (flipped inward at display edges via `flip = [flip_x, flip_y]`).
pub(super) fn reticle(p: Paint, purpose: Purpose, [flip_x, flip_y]: [bool; 2]) -> El {
    let k = p.k;
    // On a 1× display the cross moves half a point onto the pointer's own pixel.
    let nudge = (p.hair - 0.5).max(0.0);
    let cx = RETICLE * 0.5 + nudge;
    let cy = RETICLE * 0.5 + nudge;
    let arm = if purpose == Purpose::Shot {
        SHOT_ARM
    } else {
        ARM
    };
    let halo_opacity = if purpose == Purpose::Text {
        OCR_HALO_OPACITY
    } else {
        HALO_OPACITY
    };
    let dot_x = if flip_x {
        cx - RECORD_DOT_OFFSET - RECORD_DOT * 0.5
    } else {
        cx + RECORD_DOT_OFFSET - RECORD_DOT * 0.5
    };
    let dot_y = if flip_y {
        cy - RECORD_DOT_OFFSET - RECORD_DOT * 0.5
    } else {
        cy + RECORD_DOT_OFFSET - RECORD_DOT * 0.5
    };

    // Layer 2: isolated halo container holding opaque white twins so the
    // crossing bars and record dot halo composite at one uniform opacity.
    let mut halo = el()
        .key("reticle-halo")
        .trace_name("reticle-halo")
        .absolute(0.0, 0.0)
        .size(RETICLE, RETICLE)
        .opacity(halo_opacity)
        .child(
            el().absolute(cx - arm - p.hair, cy - ARM_W * 0.5 - p.hair)
                .size(2.0 * arm + 2.0 * p.hair, ARM_W + 2.0 * p.hair)
                .fill(k.c.white),
        )
        .child(
            el().absolute(cx - ARM_W * 0.5 - p.hair, cy - arm - p.hair)
                .size(ARM_W + 2.0 * p.hair, 2.0 * arm + 2.0 * p.hair)
                .fill(k.c.white),
        );
    if purpose == Purpose::Record {
        halo = halo.child(
            el().absolute(dot_x - p.hair, dot_y - p.hair)
                .size(RECORD_DOT + 2.0 * p.hair, RECORD_DOT + 2.0 * p.hair)
                .radius(RECORD_DOT * 0.5 + p.hair)
                .fill(k.c.white),
        );
    }

    let mut box_el = el()
        .key("reticle")
        .trace_name("reticle")
        .absolute(0.0, 0.0)
        .size(RETICLE, RETICLE)
        .a11y_hidden()
        // Layer 1: white-haloed dark behind-arms center disc.
        .child(
            el().key("reticle-center-halo")
                .trace_name("reticle-center-halo")
                .absolute(
                    cx - CENTER_DISC * 0.5 - p.hair,
                    cy - CENTER_DISC * 0.5 - p.hair,
                )
                .size(CENTER_DISC + 2.0 * p.hair, CENTER_DISC + 2.0 * p.hair)
                .radius(CENTER_DISC * 0.5 + p.hair)
                .fill(k.alpha(k.c.white, halo_opacity)),
        )
        .child(
            el().key("reticle-center")
                .trace_name("reticle-center")
                .absolute(cx - CENTER_DISC * 0.5, cy - CENTER_DISC * 0.5)
                .size(CENTER_DISC, CENTER_DISC)
                .radius(CENTER_DISC * 0.5)
                .fill(k.alpha(k.c.black, CENTER_OPACITY)),
        )
        // Layer 2: isolated translucent white halo container.
        .child(halo)
        // Layer 3: continuous crossing black arms.
        .child(
            el().absolute(cx - arm, cy - ARM_W * 0.5)
                .size(2.0 * arm, ARM_W)
                .fill(k.c.black),
        )
        .child(
            el().absolute(cx - ARM_W * 0.5, cy - arm)
                .size(ARM_W, 2.0 * arm)
                .fill(k.c.black),
        );

    // Layer 4: per-purpose micro-cues (bottom-right by default, flipped at edges).
    match purpose {
        Purpose::Shot => {}
        Purpose::Record => {
            box_el = box_el.child(
                el().key("reticle-record-dot")
                    .trace_name("reticle-record-dot")
                    .absolute(dot_x, dot_y)
                    .size(RECORD_DOT, RECORD_DOT)
                    .radius(RECORD_DOT * 0.5)
                    .fill(rune_theme_opencode::ember(k.dark, 10)),
            );
        }
        Purpose::Text => {
            let tag_x = if flip_x {
                cx - OCR_TAG_OFFSET - OCR_TAG_W
            } else {
                cx + OCR_TAG_OFFSET
            };
            let tag_y = if flip_y {
                cy - OCR_TAG_OFFSET - OCR_TAG_H
            } else {
                cy + OCR_TAG_OFFSET
            };
            box_el = box_el.child(
                el().key("reticle-ocr-tag")
                    .trace_name("reticle-ocr-tag")
                    .absolute(tag_x, tag_y)
                    .size(OCR_TAG_W, OCR_TAG_H)
                    .radius(OCR_TAG_RADIUS)
                    .fill(k.alpha(k.c.black, OCR_TAG_FILL_ALPHA))
                    .border(p.hair, k.alpha(k.c.white, OCR_TAG_BORDER_ALPHA))
                    .center()
                    .child(text("OCR").font(OCR_TAG_FONT).color(k.c.white)),
            );
        }
    }

    box_el
}

/// Compact 18 pt pointer disc for Window and Full screen modes: a small camera
/// silhouette for Screenshot or a crisp record dot for Record.
pub(super) fn window_pointer(p: Paint, purpose: Purpose) -> El {
    let k = p.k;
    let mut disc = el()
        .key("camera")
        .trace_name("camera")
        .absolute(0.0, 0.0)
        .size(POINTER_DISC, POINTER_DISC)
        .radius(POINTER_DISC * 0.5)
        .fill(k.c.bg_base)
        .border(p.hair, k.c.border_base)
        .a11y_hidden();
    for shadow in &k.elevation.raised {
        disc = disc.box_shadow(*shadow);
    }
    match purpose {
        Purpose::Shot => {
            let ink = p.text();
            disc.child(
                el().absolute(7.0, 4.75)
                    .size(4.0, 1.25)
                    .corners([0.75, 0.75, 0.0, 0.0])
                    .fill(ink),
            )
            .child(
                el().trace_name("camera-body")
                    .absolute(4.0, 6.0)
                    .size(10.0, 7.0)
                    .radius(1.75)
                    .fill(ink)
                    .child(
                        el().absolute(2.75, 1.25)
                            .size(4.5, 4.5)
                            .radius(2.25)
                            .fill(k.c.bg_base)
                            .child(
                                el().absolute(1.25, 1.25)
                                    .size(2.0, 2.0)
                                    .radius(1.0)
                                    .fill(ink),
                            ),
                    ),
            )
        }
        Purpose::Record => disc.child(
            el().trace_name("record-dot")
                .absolute(5.5, 5.5)
                .size(7.0, 7.0)
                .radius(3.5)
                .fill(p.danger()),
        ),
        Purpose::Text => {
            // Three ruled lines, the shortest last, as text reads in a list.
            let ink = p.text();
            let mut lines = disc;
            for (i, w) in [8.0f32, 10.0, 6.0].into_iter().enumerate() {
                lines = lines.child(
                    el().absolute(9.0 - w * 0.5, 5.5 + i as f32 * 2.75)
                        .size(w, 1.5)
                        .radius(0.75)
                        .fill(ink),
                );
            }
            lines
        }
    }
}

#[cfg(test)]
mod tests {
    use rune::text::TextSystem;
    use rune::{Cx, El, Env, Runtime, el};

    use super::*;

    fn render_reticle(purpose: Purpose, flip: [bool; 2]) -> Runtime<(Purpose, [bool; 2])> {
        fn view(state: &(Purpose, [bool; 2]), cx: &mut Cx<(Purpose, [bool; 2])>) -> El {
            let p = Paint::new(cx.system_dark(), cx.env().scale);
            el().size(96.0, 96.0)
                .child(reticle(p, state.0, state.1).absolute(32.0, 32.0))
        }
        let mut rt = crate::rune_ui::offscreen::runtime(
            (purpose, flip),
            view,
            (96.0, 96.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
            TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.settle_all();
        rt.frame(0.0);
        rt
    }

    #[test]
    fn reticle_presents_only_the_active_purpose_cue() {
        for (purpose, expect_dot, expect_ocr) in [
            (Purpose::Shot, false, false),
            (Purpose::Record, true, false),
            (Purpose::Text, false, true),
        ] {
            let rt = render_reticle(purpose, [false, false]);
            assert!(rt.presented("reticle").is_some());
            assert!(rt.presented("reticle-center").is_some());
            assert_eq!(rt.presented("reticle-record-dot").is_some(), expect_dot);
            assert_eq!(rt.presented("reticle-ocr-tag").is_some(), expect_ocr);
        }
    }

    #[test]
    fn reticle_cues_flip_inward_at_display_edges() {
        let display = [960.0, 600.0];
        assert_eq!(
            flip_for_edge(Purpose::Text, Some([480.0, 300.0]), display),
            [false, false]
        );
        assert_eq!(
            flip_for_edge(Purpose::Text, Some([955.0, 595.0]), display),
            [true, true]
        );
        assert_eq!(
            flip_for_edge(Purpose::Record, Some([958.0, 598.0]), display),
            [true, true]
        );

        let normal = render_reticle(Purpose::Text, [false, false])
            .presented("reticle-ocr-tag")
            .expect("normal OCR tag")
            .0;
        let flipped = render_reticle(Purpose::Text, [true, true])
            .presented("reticle-ocr-tag")
            .expect("flipped OCR tag")
            .0;
        assert!(flipped[0] + flipped[2] < normal[0]);
        assert!(flipped[1] + flipped[3] < normal[1]);
    }
}
