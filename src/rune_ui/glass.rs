//! Smoked obsidian Liquid Glass: the one shell every floating surface wears
//! while Labs › Liquid Glass HUD is on (the meeting capsules, the capture
//! capsule and its session list, the Paste Last picker, the screenshot card,
//! and the voice remote echo). The dictation HUD draws the same recipe in
//! `rune_hud.wgsl`; the numbers here are that shader's, so a capsule beside
//! the HUD reads as the same piece of glass.
//!
//! One shell is one element: a smoked body that is one calm colour, half a
//! point of light inside the edge with nearly all of it on top, a dark
//! hairline outside that seals the edge on a white page, and a tight contact
//! shadow over a short ambient one. No sheen and no wide shadow: the edge is
//! the whole effect. Glass is dark in either appearance, so its ink is the
//! dark kit's.

use std::sync::OnceLock;

use rune::color::srgb_decode;
use rune::{Color, El, Shadow};
use rune_kit::Kit;

use super::controls::Paint;

/// Whether the floating surfaces wear the glass shell.
#[cfg(not(test))]
pub(crate) fn on() -> bool {
    crate::labs::liquid_glass_hud()
}

/// A test draws glass only inside [`tests::worn`]: the lab itself loads from
/// the machine's saved settings, which must not decide what a golden draws.
#[cfg(test)]
pub(crate) fn on() -> bool {
    tests::WORN.get()
}

/// The paint a floating surface draws with: the glass kit while the lab is
/// on, since glass is dark over a light desktop too.
pub(crate) fn paint(dark: bool, scale: f32) -> Paint {
    if on() {
        Paint {
            k: kit(),
            hair: 1.0 / scale,
            landing: None,
        }
    } else {
        Paint::new(dark, scale)
    }
}

/// The dark kit with its neutral fills as light on glass: a row under the
/// pointer, a selected row, a chip and a divider let the smoked body show
/// through instead of laying an opaque grey over it.
fn kit() -> &'static Kit {
    static KITS: [OnceLock<Kit>; 2] = [const { OnceLock::new() }; 2];
    KITS[usize::from(rune::theme::blends_srgb())].get_or_init(|| {
        let g = &GLASS;
        let mut kit = rune_theme_opencode::kit(true).clone();
        kit.c.layer_01 = white(0.05);
        kit.c.layer_02 = white(0.11);
        kit.c.layer_03 = white(g.selected);
        kit.c.hover = white(g.hover);
        kit.c.pressed = white(g.selected);
        kit.c.border_weak = white(g.divider);
        kit.c.border_base = white(0.12);
        kit.c.bg_deep = black(0.28);
        kit
    })
}

/// How far a shell stands off the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lift {
    /// Pills and capsules a row or two tall.
    Pill,
    /// Panels, lists and cards, which add a far shadow.
    Card,
}

/// The shell's numbers, shared with `rune_hud.wgsl`'s razor hairline edge.
pub(crate) struct Glass {
    /// The smoked body, sRGB.
    pub(crate) tint: [f32; 3],
    /// Its opacity on a Rune shell. Rune blends in linear light, where a few
    /// percent of a white page shows the page's text through a shell's own
    /// labels, so a shell is opaque; the HUD's shader, with only dots to
    /// read, lets a little through (`Tuning::glass_tint`).
    pub(crate) tint_alpha: f32,
    /// The hairline of light inside the edge: its width, pt, and white's
    /// opacity at the top edge and at the bottom.
    pub(crate) rim: (f32, f32, f32),
    /// The dark hairline outside the edge: its width, pt, and opacity.
    pub(crate) seal: (f32, f32),
    /// A row under the pointer, and the selected row: white's opacity.
    pub(crate) hover: f32,
    pub(crate) selected: f32,
    /// A divider inside a shell: white's opacity.
    pub(crate) divider: f32,
}

pub(crate) const GLASS: Glass = Glass {
    tint: [0.098, 0.098, 0.110],
    tint_alpha: 1.0,
    rim: (0.5, 0.40, 0.045),
    seal: (0.5, 0.46),
    hover: 0.09,
    selected: 0.15,
    divider: 0.08,
};

/// A colour from its sRGB values, as the shader's are written.
fn srgb(r: f32, g: f32, b: f32, a: f32) -> Color {
    Color {
        r: srgb_decode(r),
        g: srgb_decode(g),
        b: srgb_decode(b),
        a,
    }
}

/// The light on glass: white a touch to the cool side, as the shader's rim.
fn white(a: f32) -> Color {
    srgb(0.95, 0.97, 1.0, a)
}

fn black(a: f32) -> Color {
    Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a,
    }
}

impl Glass {
    /// The smoked body: one calm colour from edge to edge.
    pub(crate) fn body(&self) -> Color {
        let [r, g, b] = self.tint;
        srgb(r, g, b, self.tint_alpha)
    }
}

/// The shell's shadows: the dark hairline that seals its edge on a white
/// page, a tight contact shadow, and a short ambient one, a little longer
/// under a card. Nothing wide enough to read as fog.
pub(crate) fn shadows(lift: Lift) -> Vec<Shadow> {
    let g = &GLASS;
    let ambient = match lift {
        Lift::Pill => Shadow {
            y: 2.4,
            blur: 7.0,
            color: black(0.12),
            ..Shadow::default()
        },
        Lift::Card => Shadow {
            y: 6.0,
            blur: 18.0,
            color: black(0.20),
            ..Shadow::default()
        },
    };
    vec![
        Shadow {
            spread: g.seal.0,
            color: black(g.seal.1),
            ..Shadow::default()
        },
        Shadow {
            y: 0.9,
            blur: 2.6,
            color: black(0.30),
            ..Shadow::default()
        },
        ambient,
    ]
}

/// The hairline of light just inside a shell's edge, nearly all of it on top.
pub(crate) fn rim(shell: El) -> El {
    let (width, top, bottom) = GLASS.rim;
    shell.border_gradient(width, white(top), white(bottom))
}

/// Dresses `shell`, which has its size and corner radius, as glass: this
/// replaces a surface's fill, border and elevation.
pub(crate) fn shell(shell: El, lift: Lift) -> El {
    let mut shell = rim(shell.fill(GLASS.body()));
    for shadow in shadows(lift) {
        shell = shell.box_shadow(shadow);
    }
    shell
}

/// A surface's shell as shipped (`plain`), or as glass while the lab is on.
pub(crate) fn dress(shell: El, lift: Lift, plain: impl FnOnce(El) -> El) -> El {
    if on() {
        self::shell(shell, lift)
    } else {
        plain(shell)
    }
}

/// The lift a shell `height` pt tall takes: a pill up to two rows.
pub(crate) fn lift_for(height: f32) -> Lift {
    if height <= 64.0 {
        Lift::Pill
    } else {
        Lift::Card
    }
}

/// Runs `f` with the lab on, for a surface's own tests.
#[cfg(test)]
pub(crate) fn worn<R>(f: impl FnOnce() -> R) -> R {
    tests::worn(f)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use rune::el;

    use super::*;

    thread_local! {
        pub(super) static WORN: Cell<bool> = const { Cell::new(false) };
    }

    /// Runs `f` with the lab on, as far as the floating surfaces can tell.
    pub(super) fn worn<R>(f: impl FnOnce() -> R) -> R {
        WORN.set(true);
        let result = f();
        WORN.set(false);
        result
    }

    #[test]
    fn a_surface_draws_as_shipped_until_the_lab_is_on() {
        let dressed_plain = |lift| {
            let mut plain = false;
            dress(el(), lift, |shell| {
                plain = true;
                shell
            });
            plain
        };
        assert!(dressed_plain(Lift::Pill) && dressed_plain(Lift::Card));
        assert!(!paint(false, 2.0).k.dark, "a light desktop keeps its kit");
        worn(|| {
            assert!(!dressed_plain(Lift::Pill) && !dressed_plain(Lift::Card));
            let p = paint(false, 2.0);
            assert!(p.k.dark, "glass is dark over a light desktop too");
            assert_eq!(p.hair, 0.5);
        });
        assert!(dressed_plain(Lift::Pill), "and as shipped again after it");
    }

    #[test]
    fn a_shell_is_sealed_and_a_card_stands_further_off_than_a_pill() {
        let (pill, card) = (shadows(Lift::Pill), shadows(Lift::Card));
        // The seal is a hairline with no blur; the contact shadow is shared.
        assert_eq!((pill[0].spread, pill[0].blur), (GLASS.seal.0, 0.0));
        assert_eq!((pill[1].y, pill[1].blur), (card[1].y, card[1].blur));
        assert!(card[2].blur > pill[2].blur && card[2].y > pill[2].y);
        assert_eq!(lift_for(32.0), Lift::Pill);
        assert_eq!(lift_for(240.0), Lift::Card);
        assert_eq!(GLASS.tint_alpha, 1.0, "a Rune shell hides the page's text");
    }
}
