//! Keep the current badge's measured text while its pointer or anchor moves.
//! One entry bounds retained titles; style and available width invalidate it.
use rune::TextStyle;

use super::super::surface::{ellipsize, measure};

#[derive(Default)]
pub(super) struct BadgeLayout(Option<Measured>);

struct Measured {
    source: String,
    style: TextStyle,
    max: f32,
    text: String,
    width: f32,
}

impl BadgeLayout {
    pub(super) fn get(&mut self, source: &str, style: TextStyle, max: f32) -> (&str, f32) {
        if !self
            .0
            .as_ref()
            .is_some_and(|last| last.source == source && last.style == style && last.max == max)
        {
            let text = ellipsize(source, style, max);
            let width = measure(&text, style).ceil();
            self.0 = Some(Measured {
                source: source.to_owned(),
                style,
                max,
                text,
                width,
            });
        }
        let last = self.0.as_ref().expect("badge was measured above");
        (&last.text, last.width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::capture_capsule::surface;

    #[test]
    fn cached_badge_matches_uncached_across_title_style_and_display_changes() {
        let mut cache = BadgeLayout::default();
        for title in [
            "Browser",
            "A very long window title — 日本語 ".repeat(12).as_str(),
            "",
        ] {
            for style in [surface::medium(), surface::small()] {
                for max in [60.0, 480.0, 60.0] {
                    let expected = ellipsize(title, style, max);
                    let width = measure(&expected, style).ceil();
                    assert_eq!(cache.get(title, style, max), (expected.as_str(), width));
                    surface::take_measurements();
                    assert_eq!(cache.get(title, style, max), (expected.as_str(), width));
                    assert_eq!(surface::take_measurements(), 0);
                }
            }
        }
    }
}
