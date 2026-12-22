//! The keys the capsule takes from Hex's tap, and what the capture shortcut
//! does over a finished capsule that shows Paste.
use super::*;

impl Flow {
    /// Whether the capture shortcut presses Paste now (Labs › Shortcut
    /// pastes a capture): the lab is on, the capsule shows Paste, and no list
    /// is open over it. A suggestion hides Paste, so there the shortcut still
    /// opens the search.
    pub(super) fn shortcut_pastes_now(&self) -> bool {
        self.shortcut_pastes
            && self.paste_bundle().is_some()
            && !matches!(&self.phase, Phase::Routed(Routed { open: Some(_), .. }))
    }

    /// Whether the capture shortcut presses Paste while it shows; read from
    /// Labs › Shortcut pastes a capture on every poll.
    pub(crate) fn set_shortcut_pastes(&mut self, on: bool) {
        self.shortcut_pastes = on;
    }

    /// Whether a finished capture opens its top sessions for the arrow keys;
    /// read from Labs › Arrow keys pick a session on every poll.
    pub(crate) fn set_arrow_suggestions(&mut self, on: bool) {
        self.arrow_suggestions = on;
    }

    /// Whether a finished capsule leaves after a few seconds instead of the
    /// full hold; read from Labs › Close the capsule sooner on every poll.
    pub(crate) fn set_quick_close(&mut self, on: bool) {
        self.quick_close = on;
    }

    /// The suggestions a newly answered `route` opens with under Labs ›
    /// Arrow keys pick a session: a guess or recent sessions with rows to
    /// arrow through. Rules, failures and an empty list open nothing.
    pub(super) fn arrows_for(&self, route: &Route) -> Option<Open> {
        (self.arrow_suggestions
            && matches!(route, Route::Guess { .. } | Route::Nothing { .. })
            && sections(route) != (&[][..], &[][..]))
            .then(Open::arrows)
    }

    /// The keys the capsule takes from Hex's tap: the picker's, an open
    /// list's (Escape only in a list Kit opened, an Undo reopened, or the
    /// picker), the `Always…` configurator's Escape, a compact finished
    /// capsule's shortcut to open session search, or, with Labs › Shortcut
    /// pastes a capture, the shortcut that presses Paste.
    pub(crate) fn keys(&self) -> Option<crate::capture_host::CapsuleKeys> {
        use crate::capture_host::CapsuleKeys;
        if self.shortcut_pastes_now() {
            return Some(CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            });
        }
        match &self.phase {
            Phase::Hidden | Phase::Dismissed | Phase::Kept { .. } => None,
            Phase::Selecting(_) => Some(CapsuleKeys::Picker),
            // Nothing to list; ✕ dismisses, or it
            // leaves by itself.
            Phase::TakenBack { .. } => None,
            // The `Always…` configurator takes Escape and a click away only:
            // the capture shortcut still starts a new capture.
            Phase::Sent(Sent {
                always: Some(_), ..
            })
            | Phase::Routed(Routed {
                always: Some(_), ..
            }) => Some(CapsuleKeys::Popover),
            Phase::Routed(Routed {
                open: Some(open),
                taken_back,
                ..
            }) => Some(if open.typing {
                CapsuleKeys::List
            } else if open.arrows {
                CapsuleKeys::Arrows { search: self.aimed }
            } else if *taken_back {
                // An Undo reopened these: Escape folds them back.
                CapsuleKeys::SuggestFold { search: self.aimed }
            } else {
                CapsuleKeys::Suggest {
                    cycle: false,
                    search: self.aimed,
                }
            }),
            Phase::Routed(routed) if routed.compact_searchable() => Some(CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            }),
            Phase::Queued { .. } => Some(CapsuleKeys::Suggest {
                cycle: false,
                search: false,
            }),
            // Never Escape here: it goes to the app in front, and a send is
            // taken back only by clicking Undo.
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture_host::CapsuleKeys;

    const CLAIMED: Option<CapsuleKeys> = Some(CapsuleKeys::Suggest {
        cycle: false,
        search: false,
    });

    fn written(shortcut_pastes: bool, routing: bool) -> Flow {
        let mut flow = Flow::new();
        flow.set_shortcut_pastes(shortcut_pastes);
        flow.input(
            Input::Written {
                bundle: "shown.scrawl".into(),
                routing,
            },
            0.0,
        );
        flow
    }

    fn shows_paste(flow: &Flow) -> bool {
        matches!(flow.pres(0.2), Pres::Done(done) if done.paste)
    }

    fn suggested() -> Route {
        Route::Guess {
            suggested: vec![Dest::new("SEER", "same page")],
            recent: vec![Dest::new("HOME", "yesterday")],
            site: None,
        }
    }

    #[test]
    fn the_arrow_keys_work_a_finished_captures_top_sessions() {
        let answered = |arrows: bool| {
            let mut flow = written(false, true);
            flow.set_arrow_suggestions(arrows);
            flow.input(Input::Routed(suggested()), 0.1);
            flow
        };
        let selected = |flow: &Flow| match flow.pres(0.2) {
            Pres::Done(done) => done.open.map(|(_, list)| (list.selected, list.arrows)),
            _ => None,
        };
        // Off, the capsule stays compact and takes no arrows.
        let off = answered(false);
        assert_eq!(selected(&off), None);
        assert_eq!(off.keys(), CLAIMED);

        let mut flow = answered(true);
        assert_eq!(flow.keys(), Some(CapsuleKeys::Arrows { search: false }));
        assert_eq!(selected(&flow), Some((0, true)), "the best is highlighted");
        flow.input(Input::Move(1), 0.3);
        assert_eq!(selected(&flow), Some((1, true)));
        flow.input(Input::Move(1), 0.3);
        assert_eq!(selected(&flow), Some((1, true)), "it stops at the last row");
        let actions = flow.input(Input::Send { always: false }, 0.4);
        assert!(
            actions
                .iter()
                .any(|action| matches!(action, Action::Send { to, .. } if to == "HOME")),
            "{actions:?}"
        );

        // Escape folds the list and gives the keys back; a later answer
        // doesn't open it again.
        let mut flow = answered(true);
        flow.input(Input::Escape, 0.3);
        assert_eq!(selected(&flow), None);
        assert_eq!(flow.keys(), CLAIMED);
        flow.input(Input::Refined(suggested()), 0.5);
        assert_eq!(selected(&flow), None);

        // A rule's send opens nothing.
        let mut rule = written(false, true);
        rule.set_arrow_suggestions(true);
        rule.input(
            Input::Routed(Route::Rule {
                to: Dest::new("SEER", "rule"),
                suggested: vec![Dest::new("SEER", "rule")],
                recent: vec![Dest::new("HOME", "yesterday")],
                site: None,
                by: AutoSendBy::Rule,
            }),
            0.1,
        );
        assert_eq!(selected(&rule), None);
    }

    #[test]
    fn the_capture_shortcut_pastes_while_paste_shows() {
        let clipboard_only = |flow: &mut Flow| {
            flow.input(Input::Routed(Route::Nothing { recent: Vec::new() }), 0.1);
        };
        let with_recent = |flow: &mut Flow| {
            flow.input(
                Input::Routed(Route::Nothing {
                    recent: vec![Dest::new("HOME", "yesterday")],
                }),
                0.1,
            );
        };
        let unreachable = |flow: &mut Flow| {
            flow.input(
                Input::Routed(Route::Unreachable {
                    why: "OpenCode isn't running".into(),
                }),
                0.1,
            );
        };
        let no_routing = |_: &mut Flow| {};
        type Step = dyn Fn(&mut Flow);
        let cases: [(&Step, bool); 4] = [
            (&no_routing, false),
            (&clipboard_only, true),
            (&with_recent, true),
            (&unreachable, true),
        ];
        for (answer, routing) in cases {
            let mut flow = written(true, routing);
            answer(&mut flow);
            assert!(shows_paste(&flow));
            assert_eq!(flow.keys(), CLAIMED, "the capsule takes the shortcut");
            assert_eq!(
                flow.input(Input::Record, 0.3),
                [Action::Paste("shown.scrawl".into())]
            );
            assert_eq!(flow.keys(), None, "the next press records");
            assert!(flow.input(Input::Record, 0.4).is_empty());
        }
    }

    #[test]
    fn the_capture_shortcut_still_searches_where_paste_is_hidden_or_the_lab_is_off() {
        // A suggestion hides Paste: the shortcut opens the search.
        let mut flow = written(true, true);
        flow.input(Input::Routed(suggested()), 0.1);
        assert!(flow.input(Input::Record, 0.2).is_empty());
        assert!(matches!(
            &flow.phase,
            Phase::Routed(Routed { open: Some(open), .. }) if open.typing
        ));

        // Off, the clipboard-only capsule lets the shortcut record as before.
        let mut off = written(false, true);
        off.input(Input::Routed(Route::Nothing { recent: Vec::new() }), 0.1);
        assert_eq!(off.keys(), None);
        assert!(off.input(Input::Record, 0.2).is_empty());
        assert!(shows_paste(&off));
    }
}
