//! Only the outside of the picture is round. The fitted capture keeps
//! square corners wherever it meets the blurred margins.

use rune::{El, Spring, SurfaceFit, SurfacePlace, el};

use super::super::{Entry, Lent, RADIUS};
use crate::rune_ui::controls::Paint;

pub(super) const COVER_SCALE: f32 = 1.3;
pub(super) const COVER_BLUR: f32 = 14.0;
pub(super) const COVER_DIM: f32 = 0.26;
const ACTION_BLUR: f32 = 2.4;

/// `reduced` is the system's Reduce Transparency preference. The shell
/// owns the hit region, shadow, flight and controls outside this mask.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    shell: El,
    p: Paint,
    card: &Entry,
    w: f32,
    h: f32,
    lift: f32,
    active: bool,
    reduced: bool,
) -> El {
    let image = card.sharp.as_ref().unwrap_or(&card.shot.image);
    let pixels = image.pixels();
    let layer = |x, y, w, h| el().absolute(x, y).size(w, h).motion(Spring::NONE);
    let mut picture = layer(0.0, 0.0, w, h)
        .clip_rounded(RADIUS * lift)
        .a11y_hidden();
    let fit = SurfaceFit::Fit.placement_scaled(
        SurfacePlace::CENTRED,
        [w, h],
        pixels.size(),
        p.hair.recip(),
    );

    // Never blur a display-sized flight. Bring the margins in as the card
    // approaches its slot, sampling only the existing thumbnail texture.
    let [_, _, tw, th] = card.flight.target();
    let arrival = (2.0 - (w / tw.max(1.0)).max(h / th.max(1.0))).clamp(0.0, 1.0);
    if !reduced && arrival > 0.0 && fit.is_some_and(|([_, _, fw, fh], _)| fw < w || fh < h) {
        let (cw, ch) = (w * COVER_SCALE, h * COVER_SCALE);
        let cover = layer((w - cw) * 0.5, (h - ch) * 0.5, cw, ch)
            .pixels_fit(card.shot.image.pixels(), SurfaceFit::Fill)
            .blur(COVER_BLUR);
        picture = picture.child(
            layer(0.0, 0.0, w, h)
                .opacity(arrival)
                .child(cover)
                .child(layer(0.0, 0.0, w, h).fill(p.k.alpha(p.k.c.black, COVER_DIM))),
        );
    }

    let capture = |x, y| layer(x, y, w, h).pixels_fit(pixels, SurfaceFit::Fit);
    picture = picture.child(capture(0.0, 0.0));
    if active && card.flight.resting() && card.lent == Lent::No {
        // Keep the sharp layer underneath so the blur's transparent edges
        // never expose the cover. Add and remove both effects immediately.
        if !reduced && let Some(([x, y, fw, fh], _)) = fit {
            picture = picture.child(
                layer(x, y, fw, fh)
                    .clip_rounded(0.0)
                    .child(capture(-x, -y).blur(ACTION_BLUR)),
            );
        }
        picture = picture.child(layer(0.0, 0.0, w, h).fill(p.k.alpha(p.k.c.black, 0.35)));
    }
    shell.child(picture)
}
