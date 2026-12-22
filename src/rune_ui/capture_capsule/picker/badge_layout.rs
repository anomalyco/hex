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
    tabular: bool,
}

impl BadgeLayout {
    /// Aim's pointer is already in display-local points, regardless of
    /// Retina scale or the display's origin in the global desktop.
    pub(super) fn cursor(&mut self, [x, y]: [f32; 2], size: [f32; 2]) -> super::Badge {
        use super::{
            Anchor, BADGE_MARGIN, Badge, place_badge,
            unified::{READOUT_GAP, READOUT_H, READOUT_PX, readout_style},
        };
        let (px, py) = (x.round() as i32, y.round() as i32);
        let label = format!("{px}, {py}");
        let max = (size[0] - 2.0 * (BADGE_MARGIN + READOUT_PX)).max(0.0);
        let (text, width) = self.get_tabular(&label, readout_style(), max);
        let w = width + 2.0 * READOUT_PX;
        let [left, top] = place_badge(
            [x, y, 0.0, 0.0],
            [w, READOUT_H],
            size,
            Anchor::Pointer([x, y]),
            READOUT_GAP,
        );
        Badge {
            rect: [left, top, w, READOUT_H],
            key: "size".into(),
            text: text.to_owned(),
        }
    }

    pub(super) fn get(&mut self, source: &str, style: TextStyle, max: f32) -> (&str, f32) {
        if !self.0.as_ref().is_some_and(|last| {
            !last.tabular && last.source == source && last.style == style && last.max == max
        }) {
            let text = ellipsize(source, style, max);
            let width = measure(&text, style).ceil();
            self.0 = Some(Measured {
                source: source.to_owned(),
                style,
                max,
                text,
                width,
                tabular: false,
            });
        }
        let last = self.0.as_ref().expect("badge was measured above");
        (&last.text, last.width)
    }

    /// Tabular digits share one advance width, so a readout (pointer position or
    /// drag size) keeps its measured width until a digit is added or removed.
    pub(super) fn get_tabular(&mut self, source: &str, style: TextStyle, max: f32) -> (&str, f32) {
        let key: String = source
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        let hit = self.0.as_ref().is_some_and(|last| {
            last.tabular
                && last.source == key
                && last.style == style
                && last.max == max
                && last.width <= max
        });
        if hit {
            let last = self.0.as_mut().expect("badge was measured above");
            if last.text != source {
                last.text.clear();
                last.text.push_str(source);
            }
            return (&last.text, last.width);
        }
        let width = measure(source, style).ceil();
        if width <= max {
            self.0 = Some(Measured {
                source: key,
                style,
                max,
                text: source.to_owned(),
                width,
                tabular: true,
            });
            let last = self.0.as_ref().expect("badge was measured above");
            return (&last.text, last.width);
        }
        self.get(source, style, max)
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

    #[test]
    fn tabular_badge_reuses_width_and_truncates_when_tight() {
        use super::super::unified::readout_style;
        let readout = readout_style();
        let badge = super::super::BADGE_TEXT;
        let comma = |a: i32, b: i32| format!("{a}, {b}");
        let times = |a: i32, b: i32| format!("{a} × {b}");
        for (style, label_of) in [
            (readout, comma as fn(i32, i32) -> String),
            (readout, times),
            (badge, times),
        ] {
            let mut cache = BadgeLayout::default();
            let first = label_of(111, 111);
            let width = measure(&first, style).ceil();
            assert_eq!(
                cache.get_tabular(&first, style, 480.0),
                (first.as_str(), width)
            );
            surface::take_measurements();
            for n in 0..200 {
                let label = label_of(100 + n, 200 + n);
                assert_eq!(
                    cache.get_tabular(&label, style, 480.0),
                    (label.as_str(), width)
                );
            }
            assert_eq!(
                surface::take_measurements(),
                0,
                "tabular digits must share one measured width"
            );
            for (a, b) in [("111 × 111", "888 × 888"), ("123, 456", "987, 654")] {
                assert_eq!(measure(a, style), measure(b, style), "{a} vs {b}");
            }
            let source = label_of(123, 456);
            let expected = ellipsize(&source, style, 8.0);
            let expected_width = measure(&expected, style).ceil();
            surface::take_measurements();
            assert_eq!(
                cache.get_tabular(&source, style, 8.0),
                (expected.as_str(), expected_width)
            );
            assert!(
                surface::take_measurements() > 0,
                "a tight max must ellipsize the real digits"
            );
        }
    }
}
