//! Labs › Unified capture: an Annotate capture says so. Its pen, an icon
//! among icons on the recording capsule, becomes a pill that names the
//! mode, the pen mark and "Annotate" in the accent on its tint, and filled
//! with the accent while the pen draws. It's still the pen: a click turns
//! drawing on and off.

use super::*;

/// The tint under the accent pen and word while the pen rests.
const TINT: f32 = 0.14;

/// The pill's width in the row: a mode chip's recipe, so it sits on the
/// same insets as the picker's Area, Window and Screen.
pub(super) fn width() -> f32 {
    surface::measure(name(), medium())
        + surface::SEG_PL
        + surface::SEG_PR
        + SEG_ICON
        + SEG_ICON_GAP
        + 2.0 * surface::BUTTON_INSET
}

fn name() -> &'static str {
    tr("Annotate")
}

/// The pill in `base`, lit while the pen draws.
pub(super) fn chip(p: Paint, base: El, shown: &Shown) -> El {
    let lit = shown.active;
    let accent = p.accent();
    let (fill, ink) = if lit {
        (accent, p.k.c.bg_base)
    } else {
        (p.k.alpha(accent, TINT), accent)
    };
    base.child(
        plain_box(boxed(shown))
            .pl(surface::SEG_PL)
            .pr(surface::SEG_PR)
            .gap(SEG_ICON_GAP)
            .fill(fill)
            .press(p.k.c.pressed)
            .child(mark(Id::Pen, SEG_ICON, ink))
            .child(label(name(), medium(), ink)),
    )
    .role("button")
    .label(name())
    .checked(lit)
    .help(tr("Draw"))
    .hit()
    .on_press_tx(press(Id::Pen))
}

#[cfg(test)]
mod tests {
    use super::super::flow::Pen;
    use super::surface::{CHIP_H, layout_at};
    use super::*;

    fn recording(pen: Pen) -> Pres {
        Pres::Recording {
            chips: false,
            phone: false,
            discarding: false,
            pen,
        }
    }

    fn pen(pres: &Pres, badge: bool) -> ([f32; 4], surface::Item) {
        let (shell, items) = layout_at(pres, "0:07", false, badge);
        let pen = items.into_iter().find(|item| item.id == Id::Pen);
        (shell, pen.expect("an Annotate recording has its pen"))
    }

    #[test]
    fn an_annotate_recording_names_its_mode_and_lights_while_drawing() {
        let (plain_shell, plain) = pen(&recording(Pen::Off), false);
        let (shell, resting) = pen(&recording(Pen::Off), true);
        let (drawing_shell, drawing) = pen(&recording(Pen::On), true);
        // Off, it's the icon among icons it always was.
        assert_eq!(plain.rect[2], CHIP_H);
        // On, the pill is as wide as its word, and the capsule grows by
        // exactly that, so nothing else in the row moves against it.
        assert!((resting.rect[2] - width()).abs() < 0.01);
        assert!(width() > CHIP_H + 40.0, "room for the word: {}", width());
        assert!((shell[2] - plain_shell[2] - (width() - CHIP_H)).abs() < 0.01);
        // Drawing lights it without resizing it: only its fill changes.
        assert!(!resting.active && drawing.active);
        assert_eq!(resting.rect, drawing.rect);
        assert_eq!(shell, drawing_shell);
    }

    #[test]
    fn a_screenshots_clip_has_no_pen_to_name() {
        let (_, items) = layout_at(&recording(Pen::Hidden), "0:07", false, true);
        assert!(items.iter().all(|item| item.id != Id::Pen));
    }

    #[test]
    fn the_lab_turning_on_mid_recording_relays_the_capsule_once() {
        let mut surface = Surface::new().settled(recording(Pen::Off));
        let before = surface.shell;
        assert!(surface.set_badge(true, 1.0));
        assert!(surface.shell[2] > before[2]);
        assert!(!surface.set_badge(true, 1.1), "already on");
        // Nothing to relay while no recording shows.
        let mut idle = Surface::new();
        assert!(!idle.set_badge(true, 0.0));
        assert!(idle.badge);
    }
}
