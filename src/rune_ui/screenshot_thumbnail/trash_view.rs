//! How the Trash zone draws (Labs › Unified capture): a glass tile left of
//! the stack with a halo that grows as the dragged card nears, the danger
//! tint and a lifted bin once it has the card, and the card's picture going
//! into the bin on release. Every number comes from
//! [`super::trash_motion::Look`], stepped on the frame clock, so nothing
//! here animates on its own.

use rune::{Anim, Color, El, Spring, SpringPair, Transition, col, el, icon, text};

use super::flight::mix;
use super::trash_motion::Look;
use super::trash_zone::{ICON, ICON_GAP, PAD};
use super::{CARD_MAX, Cards, FADE, LEAVE, RADIUS, REDUCED};
use crate::desktop::i18n::tr;
use crate::rune_ui::capture_capsule::tuning;
use crate::rune_ui::controls::Paint;
use crate::rune_ui::glass;

/// The zone coming in beside the stack: the HUD family's morph.
const ENTER: Spring = tuning::spring(crate::rune_hud::spring::MORPH);
/// How far below its place it comes in from.
const RISE: f32 = 12.0;
/// The halo round the zone: always this far out once the card is near,
/// further as it closes in, and further still with the card held. All of
/// it fits in the stack's inset, so the display's edge never cuts it.
const HALO: [f32; 3] = [3.0, 7.0, 4.0];
const _: () = assert!(HALO[0] + HALO[1] + HALO[2] < super::INSET);
/// The zone's size with the card near, and with it held: 1.14 in all.
const NEAR_SCALE: f32 = 0.04;
const LOCK_SCALE: f32 = 0.10;
/// The bin's lift and size with the card held.
const ICON_LIFT: f32 = 3.0;
const ICON_SCALE: f32 = 0.16;

/// The zone's size against its rest, for `look`.
pub(super) fn scale(look: Look, reduced: bool) -> f32 {
    if reduced {
        1.0
    } else {
        1.0 + NEAR_SCALE * look.near + LOCK_SCALE * look.lock + look.gulp
    }
}

/// How much of the danger tint the zone wears: a hint as the card nears,
/// all of it once held.
pub(super) fn tint(look: Look) -> f32 {
    (0.25 * look.near + 0.75 * look.lock).clamp(0.0, 1.0)
}

fn blend(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: mix(a.r, b.r, t),
        g: mix(a.g, b.g, t),
        b: mix(a.b, b.b, t),
        a: mix(a.a, b.a, t),
    }
}

/// The zone, its halo, and (while a card drags) the field round it that
/// takes the drag.
pub(super) fn view(p: Paint, s: &Cards, reduced: bool) -> El {
    view_labelled(p, s, reduced, tr("Move to Trash"))
}

/// [`view`] with its label given. The zone is as wide as its label in
/// every language ([`trash_zone::rect`]); where a small display holds it
/// narrower, the label wraps inside rather than run past its edge.
pub(super) fn view_labelled(p: Paint, s: &Cards, reduced: bool, label: &str) -> El {
    let k = p.k;
    let danger = k.c.danger.fg;
    let look = s.trash.look();
    let zone = s.trash.zone();
    let [x, y, w, h] = zone;
    let [lx, ly] = if reduced { [0.0; 2] } else { look.lean };
    let wash = tint(look);
    let ink = blend(p.muted(), danger, (0.5 * look.near + look.lock).min(1.0));

    let grow = HALO[0] + HALO[1] * look.near + HALO[2] * look.lock;
    let halo = el()
        .key("trash-halo")
        .absolute(x + lx - grow, y + ly - grow)
        .size(w + 2.0 * grow, h + 2.0 * grow)
        .radius(RADIUS + grow)
        .fill(k.alpha(danger, 0.05 * look.near + 0.07 * look.lock))
        .border(1.0, k.alpha(danger, 0.18 * look.near + 0.32 * look.lock))
        .motion(Spring::NONE)
        .a11y_hidden();

    let mut tile = col()
        .key("trash-zone")
        .absolute(x + lx, y + ly)
        .size(w, h)
        .center()
        .gap(ICON_GAP)
        .radius(RADIUS);
    if glass::on() {
        tile = glass::shell(tile, glass::Lift::Card);
    } else {
        tile = tile.fill(k.c.bg_base).border(p.hair, k.c.border_weak);
        for shadow in &k.elevation.floating {
            tile = tile.box_shadow(*shadow);
        }
    }
    let lift = if reduced { 0.0 } else { look.icon };
    let tile = tile
        .child(
            el().key("trash-wash")
                .absolute(0.0, 0.0)
                .size(w, h)
                .radius(RADIUS)
                .fill(k.alpha(danger, 0.16 * wash))
                .border(1.5, k.alpha(danger, 0.9 * wash)),
        )
        .child(
            el().key("trash-bin")
                .size(ICON, ICON)
                .child(
                    icon(&rune_theme_opencode::icons::TRASH, ICON)
                        .color(ink)
                        .a11y_hidden(),
                )
                .offset(0.0, -ICON_LIFT * lift)
                .scale(1.0 + ICON_SCALE * lift)
                .scale_motion(Anim::INSTANT)
                .motion(Spring::NONE),
        )
        .child(
            text(label)
                .key("trash-label")
                .max_w(w - 2.0 * PAD)
                .font(k.ty.small_medium)
                .color(ink)
                .align(rune::Align::Center)
                .wrap()
                .a11y_hidden(),
        )
        .scale(scale(look, reduced))
        .scale_motion(Anim::INSTANT)
        .motion(Spring::NONE)
        .role("group")
        .label(label.to_owned());

    let presence = if reduced {
        Transition::opacity().springs(SpringPair::new(REDUCED, REDUCED))
    } else {
        Transition::offset(0.0, if s.layout.top() { -RISE } else { RISE })
            .combined(Transition::scale(0.94))
            .combined(Transition::opacity())
            .springs(SpringPair::new(ENTER, LEAVE))
    };
    let (sw, sh) = s.screen;
    let mut layer = el()
        .key("trash")
        .absolute(0.0, 0.0)
        .size(sw, sh)
        .child(halo)
        .child(tile)
        .transition(presence);
    if s.dragging.is_some() {
        let [fx, fy, fw, fh] = s.field();
        layer = layer.child(
            el().key("trash-field")
                .absolute(fx, fy)
                .size(fw, fh)
                .hit()
                .a11y_hidden(),
        );
    }
    layer
}

/// Swallowed cards' pictures on their way into the bin.
pub(super) fn ghosts(p: Paint, s: &Cards) -> Vec<El> {
    s.trash
        .ghosts()
        .map(|(id, image, [x, y, w, h], alpha)| {
            let radius = (RADIUS * w / CARD_MAX.0).clamp(2.0, RADIUS);
            el().key(format!("trash-ghost-{id}"))
                .absolute(x, y)
                .size(w, h)
                .radius(radius)
                .fill(p.k.c.bg_base)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                .opacity(alpha)
                .opacity_motion(Anim::INSTANT)
                .motion(Spring::NONE)
                .transition(Transition::opacity().springs(SpringPair::new(FADE, FADE)))
                .a11y_hidden()
        })
        .collect()
}
