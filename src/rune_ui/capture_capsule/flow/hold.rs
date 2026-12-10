//! The Undo countdown's clock: held by the pointer, by an open `Always…`, or
//! by a search over a rule's undelivered send.
use super::*;

impl Flow {
    /// The Undo window's clock: held, it stands where the pointer stopped it.
    pub(super) fn clock(&self, now: f64) -> f64 {
        self.pause.map_or(now, |pause| pause.since.min(now))
    }

    /// A send the capsule holds wherever the pointer is: the `Always…`
    /// configurator open on a finished capsule, or a search opened over an
    /// undelivered rule's send, so the router never sends behind the list.
    fn holds_send(&self) -> bool {
        match &self.phase {
            Phase::Sent(sent) => sent.always.is_some(),
            Phase::Routed(routed) => {
                routed.always.is_some()
                    || (routed.open.is_some()
                        && !routed.delivered
                        && !routed.sending
                        && matches!(
                            routed.route,
                            Route::Rule { .. } | Route::ResolvingRule { .. }
                        ))
            }
            _ => false,
        }
    }

    /// Where the window a held send ends. The configurator and the search
    /// hide the ring, so this names the end the countdown goes on from
    /// instead: a pick's Undo, or the router's send.
    fn held_end(&self) -> Option<f64> {
        match &self.phase {
            Phase::Sent(sent) if sent.always.is_some() && sent.undoable => Some(sent.at + undo_s()),
            Phase::Routed(routed)
                if !routed.delivered
                    && !routed.sending
                    && (routed.always.is_some()
                        || (routed.open.is_some()
                            && matches!(
                                routed.route,
                                Route::Rule { .. } | Route::ResolvingRule { .. }
                            ))) =>
            {
                Some(routed.at + send_hold_s())
            }
            _ => None,
        }
    }

    /// Where Undo's window ends, as the capsule draws it now.
    fn countdown(&self, now: f64) -> Option<f64> {
        match self.pres_of(now) {
            // A held send counts on even where the ring is hidden (an open
            // `Always…`, a search over an undelivered rule).
            Pres::Done(done) => done.countdown.or_else(|| self.held_end()),
            _ => None,
        }
    }

    /// Holds the Undo countdown while the pointer is on the capsule and
    /// has moved there (one that starts under a resting pointer runs until
    /// it moves), and lets it go on with what it had left
    /// (at least [`RESUME_LEFT_S`]) once the pointer leaves. The router
    /// holds a rule's send alongside ([`Action::Hold`]); a pick went
    /// already, so only its Undo waits. An open `Always…`, or a search over
    /// an undelivered rule, holds what it covers wherever the pointer is.
    pub(super) fn hold_countdown(&mut self, now: f64) -> Vec<Action> {
        let end = self.countdown(now);
        let holding = self.holds_send() || (self.hovered && self.touched);
        match (holding, end, self.pause) {
            (true, Some(end), Some(pause)) if pause.end == end => Vec::new(),
            (true, Some(end), old) => {
                // Only a rule's undelivered send is the router's to hold; a
                // delivered one's Undo window stands still on its own.
                let router = matches!(
                    &self.phase,
                    Phase::Routed(Routed {
                        route: Route::Rule { .. } | Route::ResolvingRule { .. },
                        delivered: false,
                        sending: false,
                        ..
                    })
                );
                self.pause = Some(Pause {
                    since: now,
                    end,
                    router,
                });
                match (old.is_some_and(|old| old.router), router) {
                    (_, true) => vec![Action::Hold(true)],
                    (true, false) => vec![Action::Hold(false)],
                    (false, false) => Vec::new(),
                }
            }
            (_, _, Some(pause)) => {
                self.pause = None;
                if end == Some(pause.end) {
                    let window = match &self.phase {
                        // Once a rule's send went, its window is the Undo
                        // window that follows; before, it's the router's hold.
                        Phase::Routed(routed) if routed.delivered => undo_s(),
                        Phase::Routed(_) => send_hold_s(),
                        _ => undo_s(),
                    };
                    let left = (pause.end - pause.since).clamp(RESUME_LEFT_S, window);
                    let by = now + left - pause.end;
                    match &mut self.phase {
                        Phase::Routed(routed) => routed.at += by,
                        Phase::Sent(sent) => sent.at += by,
                        _ => {}
                    }
                }
                if pause.router {
                    vec![Action::Hold(false)]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }
}
