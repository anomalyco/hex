//! Native macOS window sizing bounds and titlebar drag tests.

// The compact layout fits the recording transport and centered filters here.
pub(super) const MIN_SIZE: (f32, f32) = (608., 424.);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::offscreen;
    use crate::rune_ui::screenshot_history::{SIZE, fixtures::Sample, view};

    #[test]
    fn only_header_space_drags() {
        for (w, h) in [SIZE, MIN_SIZE] {
            let mut s = Sample::Everyday.panel();
            s.size = (w, h);
            let text = rune::text::TextSystem::new(
                rune_theme_opencode::FONTS,
                rune_theme_opencode::FAMILIES,
            );
            let mut rt = offscreen::runtime(s, view::panel, (w, h), rune::Env::new(true, 1.), text);
            for _ in 0..4 {
                rt.settle_all();
                rt.frame(1. / 60.);
            }
            assert!(rt.find("history-close").is_none());
            assert!(rt.find("history-resize-n").is_none());

            rt.update(|s, tx| {
                s.inspecting = true;
                tx.instant();
            });
            rt.frame(1. / 60.);
            let (x, y) = rt.find("history-toolbar").unwrap();
            for (x, y) in [(32., 22.), (w - 32., 22.), (x, y)] {
                rt.pointer_down(x, y);
                assert_eq!(
                    rt.take_titlebar_action(),
                    Some(rune::TitlebarAction::Drag),
                    "{x}, {y}"
                );
                rt.pointer_up(x, y);
            }
            for key in ["history-prev", "history-back", "history-filters"] {
                let (x, y) = rt.find(key).unwrap();
                rt.pointer_down(x, y);
                assert!(rt.take_titlebar_action().is_none(), "{key}");
                rt.pointer_up(0., 0.);
            }
        }
    }
}
