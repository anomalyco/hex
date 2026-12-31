//! Fingers and pens on the ink overlay (Windows). Rune takes their contacts
//! from Windows, which then makes no mouse events of them, so the mouse hook
//! that draws the mouse's strokes never hears them: the overlay reports them
//! here. The mouse stays the hook's, or it would draw every stroke twice.

use rune::{Drag, Phase, PointerKind};
use scrawl_capture::hosted_input::{HostInput, Modifiers};
use scrawl_capture::model::TargetFrame;

use crate::capture_host::Tapped;

/// The contact on the overlay now, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Contact {
    /// Where it last was, in the engine's units.
    at: Option<[f64; 2]>,
}

impl Contact {
    /// What `drag` reports to the capture, in order. The overlay covers
    /// `target`, laid out `size` points large.
    pub(super) fn drag(&mut self, drag: &Drag, target: TargetFrame, size: [f32; 2]) -> Vec<Tapped> {
        if drag.pointer_kind() == PointerKind::Mouse {
            return Vec::new();
        }
        let [x, y] = drag.window_point().map(f64::from);
        let [w, h] = size.map(|side| f64::from(side.max(1.0)));
        let at = [
            target.x + x / w * target.width,
            target.y + y / h * target.height,
        ];
        match drag.phase {
            Phase::Down => {
                self.at = Some(at);
                // A contact lands away from the last stroke, so it never
                // joins one the held key left open.
                vec![Tapped::StrokeEnd, button(true, at), moved(at)]
            }
            Phase::Move if self.at.is_some() => {
                self.at = Some(at);
                vec![moved(at)]
            }
            Phase::Up if self.at.is_some() && !drag.cancelled() => {
                let mut events = vec![moved(at)];
                self.at = Some(at);
                events.extend(self.lift());
                events
            }
            Phase::Up => self.lift(),
            Phase::Move => Vec::new(),
        }
    }

    /// Ends the contact where it last was: it lifted, or drawing stopped
    /// under it and the overlay no longer hears it.
    pub(super) fn lift(&mut self) -> Vec<Tapped> {
        self.at
            .take()
            .map_or_else(Vec::new, |at| vec![button(false, at), Tapped::StrokeEnd])
    }
}

fn moved([x, y]: [f64; 2]) -> Tapped {
    Tapped::Pointer(HostInput::Moved {
        x,
        y,
        modifiers: Modifiers::default(),
    })
}

fn button(down: bool, [x, y]: [f64; 2]) -> Tapped {
    Tapped::Pointer(HostInput::Button {
        down,
        right: false,
        x,
        y,
        modifiers: Modifiers::default(),
    })
}

#[cfg(test)]
mod tests {
    use rune::{Cx, El, Env, Runtime, TouchPhase, Tx, el};

    use super::*;

    #[derive(Default)]
    struct Overlay {
        contact: Contact,
        seen: Vec<String>,
    }

    /// A 400 × 200 pt overlay over a 150% monitor right of the primary one.
    fn view(_: &Overlay, _: &mut Cx<Overlay>) -> El {
        let target = TargetFrame {
            x: 1920.0,
            y: 30.0,
            width: 600.0,
            height: 300.0,
            scale: 1.5,
        };
        el().size(400.0, 200.0)
            .hit()
            .on_drag(move |s: &mut Overlay, d: &mut Drag, _: &mut Tx| {
                let events = s.contact.drag(d, target, [400.0, 200.0]);
                s.seen.extend(events.into_iter().map(|event| match event {
                    Tapped::Pointer(HostInput::Moved { x, y, .. }) => format!("move {x} {y}"),
                    Tapped::Pointer(HostInput::Button { down, x, y, .. }) => {
                        format!("{} {x} {y}", if down { "down" } else { "up" })
                    }
                    Tapped::StrokeEnd => "end".into(),
                    other => format!("{other:?}"),
                }));
            })
    }

    fn overlay() -> Runtime<Overlay> {
        let mut rt = Runtime::new(
            Overlay::default(),
            view,
            (400.0, 200.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt
    }

    #[test]
    fn a_finger_draws_one_stroke_in_the_targets_pixels() {
        let mut rt = overlay();
        rt.touch(1, TouchPhase::Started, 100.0, 50.0, 0.0);
        rt.frame(1.0 / 60.0);
        rt.touch(1, TouchPhase::Moved, 200.0, 100.0, 0.02);
        rt.frame(1.0 / 60.0);
        rt.touch(1, TouchPhase::Ended, 200.0, 100.0, 0.04);
        rt.frame(1.0 / 60.0);
        assert_eq!(
            rt.state.seen,
            [
                "end",
                "down 2070 105",
                "move 2070 105",
                "move 2220 180",
                "move 2220 180",
                "up 2220 180",
                "end",
            ]
        );
        assert_eq!(rt.state.contact, Contact::default());
    }

    #[test]
    fn the_mouse_stays_the_hooks() {
        let mut rt = overlay();
        rt.pointer_down(100.0, 50.0);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(200.0, 100.0);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(200.0, 100.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.seen.is_empty(), "{:?}", rt.state.seen);
    }

    #[test]
    fn a_contact_lifts_once_when_drawing_stops_under_it() {
        let mut rt = overlay();
        rt.touch(1, TouchPhase::Started, 100.0, 50.0, 0.0);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.contact.lift().len(), 2);
        rt.state.seen.clear();
        rt.touch(1, TouchPhase::Moved, 200.0, 100.0, 0.02);
        rt.frame(1.0 / 60.0);
        rt.touch(1, TouchPhase::Ended, 200.0, 100.0, 0.04);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.seen.is_empty(), "{:?}", rt.state.seen);
    }
}
