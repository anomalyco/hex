//! How the capsule moves on an input from the host or the keys.
use super::*;

impl Flow {
    pub(super) fn step(&mut self, input: Input, now: f64) -> Vec<Action> {
        let mut actions = Vec::new();
        self.undo.expire(now);
        if input == Input::NothingHeard {
            self.silent = true;
            return actions;
        }
        if input == Input::CopyFailed {
            self.uncopied = true;
            return actions;
        }
        if input == Input::Copied {
            self.uncopied = false;
            return actions;
        }
        if let Input::RuleMatch(rule_match) = input {
            self.rule_match = rule_match;
            // A pick already showing learns its scope too, so `Always…`
            // opens on it, unless it already saved a rule.
            if let Phase::Sent(sent) = &mut self.phase
                && sent.always.is_none()
            {
                sent.rule_match = self.rule_match.clone();
            }
            return actions;
        }
        if let Input::Drawing(on) = input {
            self.drawing = on;
            return actions;
        }
        if input == Input::Stage(Stage::Recording) {
            self.silent = false;
            self.uncopied = false;
            self.rule_match = None;
            if !matches!(self.phase, Phase::Recording { .. }) {
                self.drawing = false;
            }
        }
        if matches!(input, Input::Stage(_)) {
            self.undo = Undo::Idle;
        }
        match (self.undo, &input) {
            // The earlier send's Undone, taken back before the pick went.
            (Undo::Superseded { .. }, Input::Undone(_)) => {
                self.undo = Undo::Idle;
                return actions;
            }
            (Undo::InFlight { .. }, Input::Undone(_)) => {
                self.undo = Undo::Idle;
            }
            // The send an Undo takes back, arriving late (posting, went,
            // queued, or failed), changes nothing: the list it reopened stays.
            (
                Undo::InFlight { .. },
                Input::Sending
                | Input::Settled
                | Input::Delivered(_)
                | Input::Failed(Failure::Send(_), _),
            ) => return actions,
            // News of the earlier send under the pick shown says nothing of it.
            (
                Undo::Superseded { .. },
                Input::Delivered(Delivered::Sent { to } | Delivered::Queued { to, .. })
                | Input::Failed(Failure::Send(to), _),
            ) if matches!(&self.phase, Phase::Sent(sent) if *to != sent.to) => {
                return actions;
            }
            _ => {}
        }
        if input == Input::Sending {
            if let Phase::Routed(routed) = &mut self.phase
                && !routed.taken_back
            {
                routed.sending = true;
            }
            return actions;
        }
        if input == Input::Settled {
            self.hold_floor = self.hold_floor.max(now + tuning::get().brief_hold_s);
            // A rule's send went: it sounds Sent, once, and its Undo window
            // starts now, a full undo_s() the router will honour.
            if let Phase::Routed(routed) = &mut self.phase {
                match &routed.route {
                    Route::Rule { .. } if !routed.taken_back => {
                        if !std::mem::replace(&mut routed.delivered, true) {
                            routed.at = now;
                            self.cues.push(Cue::Sent);
                        }
                        routed.sending = false;
                    }
                    _ => {
                        routed.delivered = true;
                        routed.sending = false;
                    }
                }
            }
            return actions;
        }
        match input {
            // A capture finishing without its screen: its capsule says
            // where it went first.
            Input::NeedsPermission(need, asked_by)
                if matches!(
                    self.phase,
                    Phase::Processing
                        | Phase::Saved { .. }
                        | Phase::Routed(_)
                        | Phase::Sent(_)
                        | Phase::Queued { .. }
                ) =>
            {
                self.helper_next = Some((need, asked_by));
                return actions;
            }
            Input::NeedsPermission(need, asked_by) => {
                self.helper_next = None;
                // Pressed again while it's up: it stays as it stands, but
                // the newest ask is what its grant returns to.
                let grant = match &self.phase {
                    Phase::Permission {
                        need: shown, grant, ..
                    } if *shown == need => *grant,
                    _ => Grant::Off,
                };
                self.phase = Phase::Permission {
                    need,
                    grant,
                    at: now,
                    asked_by,
                };
                return actions;
            }
            Input::Permission(need, grant) => {
                if let Phase::Permission {
                    need: shown,
                    grant: was,
                    at,
                    ..
                } = &mut self.phase
                {
                    // Still off once Allow was pressed: it waits on System
                    // Settings.
                    let grant = if grant == Grant::Off && *was == Grant::Asked {
                        Grant::Asked
                    } else {
                        grant
                    };
                    if (*shown, *was) != (need, grant) {
                        *shown = need;
                        *was = grant;
                        *at = now;
                    }
                }
                return actions;
            }
            _ => {}
        }
        if let Input::Clip(clip) = input {
            self.clip = clip;
            return actions;
        }
        if let Input::Phone(phone) = input {
            self.phone = phone;
            if !phone && self.phase == Phase::Selecting(Mode::Iphone) {
                self.phase = Phase::Selecting(Mode::Screen);
            }
            return actions;
        }
        let phase = std::mem::replace(&mut self.phase, Phase::Hidden);
        self.phase = match (phase, input) {
            (_, Input::Stage(stage)) => match stage {
                Stage::Recording => Phase::Recording {
                    chips_until: None,
                    discard_until: None,
                },
                Stage::Stopping | Stage::Transcribing | Stage::Rendering | Stage::Writing => {
                    Phase::Processing
                }
                Stage::Done => Phase::Saved { at: now },
                Stage::Cancelled => {
                    self.clip = false;
                    Phase::Hidden
                }
                Stage::Failed => Phase::Failed {
                    at: now,
                    what: Failure::Save,
                    why: None,
                },
            },
            (_, Input::Failed(what, why)) => Phase::Failed {
                at: now,
                what,
                why: why.as_deref().and_then(plain_reason),
            },
            (
                Phase::Recording {
                    chips_until,
                    discard_until,
                },
                Input::Worked,
            ) => Phase::Recording {
                chips_until: chips_until.map(|until| {
                    until
                        .min(until - tuning::get().chips_open_s + CHIPS_MIN_S)
                        .max(now)
                }),
                discard_until,
            },
            (Phase::Recording { .. } | Phase::Processing, Input::Gone) => {
                self.clip = false;
                Phase::Hidden
            }
            (Phase::Selecting(mode), Input::Record) => {
                actions.push(Action::Record(mode));
                Phase::Selecting(mode)
            }
            // Closed before the router answered (dismissed, or the answer
            // came after the hold): it stays closed, and `hex capture list`
            // and `hex capture send` still offer the capture.
            (Phase::Dismissed, Input::Routed(_) | Input::Delivered(_)) => Phase::Dismissed,
            // A queued send went on a retry: Hex can't take it back.
            (prev, Input::Delivered(delivered)) => match delivered {
                Delivered::Sent { to } => Phase::Sent(Sent {
                    undoable: false,
                    ..Sent::picked(
                        &Dest::new(to, ""),
                        false,
                        now,
                        None,
                        self.rule_match.clone(),
                    )
                }),
                Delivered::Queued { to, why } => {
                    let (session, back) = match prev {
                        Phase::Sent(sent) => (Some(sent.session), sent.back),
                        Phase::Routed(routed) => (
                            rule_to(&routed.route).map(|d| d.session.clone()),
                            Some(routed.route),
                        ),
                        Phase::Queued { session, back, .. } => (session, back),
                        _ => (None, None),
                    };
                    Phase::Queued {
                        to,
                        session,
                        why,
                        at: now,
                        back,
                    }
                }
            },
            (
                Phase::Routed(Routed {
                    route: Route::ResolvingRule { name },
                    taken_back: false,
                    ..
                }),
                Input::Refined(Route::Unreachable { why }),
            ) => Phase::Failed {
                at: now,
                what: Failure::Send(name),
                why: plain_reason(&why),
            },
            (Phase::Routed(routed), Input::Refined(route)) if !routed.taken_back => {
                let arrows = self.arrows_for(&route);
                Phase::Routed(routes::refine(
                    routed,
                    route,
                    now,
                    self.suggest_on_route,
                    arrows,
                ))
            }
            (_, Input::Routed(route)) => {
                // Finished capsules stay compact (`Copied [→ ACME ⌄] ✕` with a
                // suggestion, or `Annotation copied [Paste] ✕` without one)
                // until `⌄` or `Send to…` is clicked. Labs › Arrow keys pick a
                // session opens the top sessions instead.
                let open = self.arrows_for(&route);
                Phase::Routed(Routed {
                    route,
                    at: now,
                    open,
                    taken_back: false,
                    already_with: None,
                    taken_from: None,
                    delivered: false,
                    sending: false,
                    queued: false,
                    always: None,
                    rule_saved: false,
                })
            }
            (Phase::Routed(routed), Input::OpenList)
                if matches!(routed.route, Route::Unreachable { .. }) =>
            {
                Phase::Routed(routed)
            }
            // The capture shortcut over a compact finished capsule or open
            // suggestions opens session search; once search is already open it
            // records anew, which the listener does itself.
            (Phase::Routed(routed), Input::Record)
                if routed.open.as_ref().is_some_and(|open| !open.typing)
                    || routed.compact_searchable() =>
            {
                self.phase = Phase::Routed(routed);
                return self.step(Input::OpenList, now);
            }
            (phase @ Phase::Queued { .. }, Input::Record) => {
                self.phase = phase;
                return self.step(Input::OpenList, now);
            }
            (
                Phase::Queued {
                    to, session, back, ..
                },
                Input::OpenList,
            ) => {
                // Where the queued send waits, so Cancel send can list it
                // again as taken back.
                let queued_to = Dest::new(to.clone(), tr("queued"))
                    .session(session.clone().unwrap_or_else(|| to.clone()));
                let route = back.unwrap_or_else(|| Route::Nothing {
                    recent: vec![queued_to.clone()],
                });
                let mut open = Open {
                    typing: true,
                    ..Open::suggesting()
                };
                open.query.set_single_line(true);
                open.query.focused = true;
                let mut routed = Routed {
                    route,
                    at: now,
                    open: Some(open),
                    taken_back: false,
                    already_with: None,
                    taken_from: Some(queued_to),
                    delivered: false,
                    sending: false,
                    queued: true,
                    always: None,
                    rule_saved: false,
                };
                clamp(&mut routed);
                Phase::Routed(routed)
            }
            (Phase::Routed(mut routed), Input::OpenList) => {
                match &mut routed.open {
                    // The same rows: the highlight starts on the one the
                    // pointer is on.
                    Some(open) if !open.typing => {
                        open.typing = true;
                        open.back = true;
                        open.selected = open.pointed.unwrap_or(0);
                        open.query.set_single_line(true);
                        open.query.focused = true;
                    }
                    Some(open) => {
                        open.query.set_single_line(true);
                        open.query.focused = true;
                    }
                    None => {
                        // A guess opens on itself; a rule on the next best place.
                        let selected = usize::from(matches!(routed.route, Route::Rule { .. }));
                        let mut open = Open {
                            selected,
                            typing: true,
                            ..Open::suggesting()
                        };
                        open.query.set_single_line(true);
                        open.query.focused = true;
                        routed.open = Some(open);
                    }
                }
                clamp(&mut routed);
                Phase::Routed(routed)
            }
            (Phase::Routed(mut routed), input @ (Input::Type(_) | Input::Edit(_))) => {
                // Typed over the suggestions: the search opens with it, and
                // Escape goes back to them.
                if let (Input::Type(_), Some(open)) = (&input, routed.open.as_mut())
                    && !open.typing
                {
                    open.typing = true;
                    open.back = true;
                }
                if let Some(open) = routed.open.as_mut().filter(|open| open.typing) {
                    open.query.set_single_line(true);
                    open.query.focused = true;
                    let changed = match input {
                        Input::Type(typed) => {
                            let before = open.query.text.clone();
                            open.query.insert(&typed);
                            open.query.text != before
                        }
                        Input::Edit(edit) => apply_edit(&mut open.query, edit),
                        _ => false,
                    };
                    if changed {
                        open.selected = 0;
                        open.pointed = None;
                    }
                }
                clamp(&mut routed);
                Phase::Routed(routed)
            }
            (Phase::Routed(mut routed), Input::Move(by)) => {
                // The arrows take over from the pointer, from where it was.
                if let Some(open) = &mut routed.open {
                    open.selected = (open.selected as i64 + i64::from(by)).max(0) as usize;
                    open.pointed = None;
                }
                clamp(&mut routed);
                Phase::Routed(routed)
            }
            (Phase::Routed(routed), Input::Send { always }) => {
                let selected = routed.open.as_ref().map(|open| open.selected);
                send(
                    routed,
                    selected,
                    always,
                    now,
                    self.rule_match.clone(),
                    &mut actions,
                )
            }
            (Phase::Routed(routed), Input::SendRow(row)) => send(
                routed,
                Some(row),
                false,
                now,
                self.rule_match.clone(),
                &mut actions,
            ),
            (Phase::Routed(mut routed), Input::Cycle(by)) => {
                let rows = routed
                    .open
                    .as_ref()
                    .filter(|open| !open.typing)
                    .map_or(0, |open| list(&routed.route, open).rows().count());
                if let Some(open) = routed.open.as_mut().filter(|_| rows > 0) {
                    let rows = rows as i64;
                    open.selected =
                        (open.selected as i64 + i64::from(by)).rem_euclid(rows) as usize;
                    open.pointed = None;
                }
                Phase::Routed(routed)
            }
            (Phase::Routed(mut routed), Input::Shift(down)) => {
                if let Some(open) = &mut routed.open {
                    open.shift = down;
                }
                Phase::Routed(routed)
            }
            // A click away from a search opened over the suggestions goes
            // back to them, as Escape does.
            (Phase::Routed(mut routed), input @ (Input::ClickAway | Input::Escape))
                if routed
                    .open
                    .as_ref()
                    .is_some_and(|open| open.typing && open.back)
                    && (input == Input::Escape || !self.hovered) =>
            {
                if let Some(open) = &mut routed.open {
                    *open = Open {
                        shift: open.shift,
                        arrows: open.arrows,
                        ..Open::suggesting()
                    };
                }
                Phase::Routed(routed)
            }
            // A click away from the `Always…` configurator closes it, as a
            // pick's does, and its send goes on.
            (Phase::Routed(mut routed), Input::ClickAway)
                if !self.hovered && routed.always.is_some() =>
            {
                routed.always = None;
                self.fold_hold(now);
                Phase::Routed(routed)
            }
            // Taken back, folding it starts its hold: it leaves like any
            // finished capsule, and Send to… brings it back.
            (Phase::Routed(mut routed), Input::ClickAway) if !self.hovered => {
                if routed.open.take().is_some() {
                    if routed.taken_back {
                        routed.at = now;
                    }
                    self.fold_hold(now);
                }
                Phase::Routed(routed)
            }
            (Phase::Sent(mut sent), Input::ClickAway) if !self.hovered && sent.always.is_some() => {
                sent.always = None;
                self.fold_hold(now);
                Phase::Sent(sent)
            }
            (phase, Input::ClickAway) => phase,
            // Taken back, ✕ (or Escape in its open list) is the dismissal:
            // the bundle is kept. Too late, it's where it went.
            (
                Phase::Routed(Routed {
                    taken_back: true,
                    already_with,
                    open,
                    ..
                }),
                input @ (Input::Escape | Input::Dismiss),
            ) if input == Input::Dismiss
                || open.as_ref().is_some_and(|open| open.typing && !open.back) =>
            {
                match already_with {
                    None => Phase::Kept { at: now },
                    Some(_) => Phase::Dismissed,
                }
            }
            // Escape closes the `Always…` configurator first, as a pick's.
            (Phase::Routed(mut routed), Input::Escape) if routed.always.is_some() => {
                routed.always = None;
                self.fold_hold(now);
                Phase::Routed(routed)
            }
            // Escape only reaches an open list; it folds it. It never takes
            // a send back: that is the Undo button's.
            (Phase::Routed(mut routed), Input::Escape)
                if routed
                    .open
                    .as_ref()
                    .is_some_and(|open| open.typing || open.arrows) =>
            {
                if routed.open.take().is_some() {
                    self.fold_hold(now);
                }
                Phase::Routed(routed)
            }
            // Escape folds the list an Undo reopened, back to the capsule
            // that says it was taken back.
            (Phase::Routed(mut routed), Input::Escape) if routed.taken_back => {
                if routed.open.take().is_some() {
                    self.fold_hold(now);
                }
                Phase::Routed(routed)
            }
            (Phase::Routed(routed), Input::Undo) => {
                if let Route::ResolvingRule { name } = &routed.route {
                    actions.push(Action::Undo { to: name.clone() });
                    return {
                        self.phase = Phase::TakenBack { at: now };
                        actions
                    };
                }
                if routed.queued {
                    actions.push(Action::Undo { to: String::new() });
                    // The list it was opened from comes back, so the send
                    // can still go somewhere else.
                    let from = routed
                        .taken_from
                        .clone()
                        .or_else(|| sections(&routed.route).0.first().cloned())
                        .or_else(|| sections(&routed.route).1.first().cloned());
                    return {
                        self.phase = match from {
                            Some(from) => taking_back(Some(routed.route), &from, now),
                            None => Phase::TakenBack { at: now },
                        };
                        actions
                    };
                }
                // Undo stops a send before it goes, while the router is
                // posting it, and for undo_s() once it went (an open
                // `Always…` holds its own). Past that it never chases one.
                let undoable =
                    !routed.delivered || routed.always.is_some() || now - routed.at < undo_s();
                match (rule_to(&routed.route).cloned(), !routed.taken_back) {
                    (Some(to), true) if undoable => {
                        actions.push(Action::Undo {
                            to: to.name.clone(),
                        });
                        taking_back(Some(routed.route), &to, now)
                    }
                    _ => Phase::Routed(routed),
                }
            }
            (Phase::Sent(sent), Input::Undo) if sent.undoable => {
                actions.push(Action::Undo {
                    to: sent.to.clone(),
                });
                let from = sent.from();
                taking_back(sent.back, &from, now)
            }
            (Phase::Sent(mut sent), Input::Escape) if sent.always.is_some() => {
                sent.always = None;
                self.fold_hold(now);
                Phase::Sent(sent)
            }
            // Nothing to list: dismissing says where the bundle is.
            (Phase::TakenBack { .. }, Input::Dismiss) => Phase::Kept { at: now },
            // Escape closes the picker, but never ends a recording: it may be
            // meant for the app being recorded.
            (Phase::Selecting(_), Input::Escape) => {
                actions.push(Action::Cancel);
                Phase::Hidden
            }
            // Pasted or dismissed: the take-back it asked for says nothing.
            (phase @ (Phase::Hidden | Phase::Dismissed), Input::Undone(_)) => phase,
            // The list opened as the Undo was asked for. Taken back, it
            // stays as it is; too late, the session it went to has it.
            (Phase::Routed(mut routed), Input::Undone(undone)) if routed.taken_back => {
                if let (Undone::TooLate, None, Some(from)) =
                    (undone, &routed.already_with, routed.taken_from.clone())
                {
                    if let Route::Guess {
                        suggested, recent, ..
                    } = &mut routed.route
                    {
                        for dest in suggested.iter_mut().chain(recent.iter_mut()) {
                            if dest.session == from.session {
                                dest.why = tr("already sent").into();
                            }
                        }
                    }
                    routed.already_with = Some(from.name);
                }
                Phase::Routed(routed)
            }
            (Phase::TakenBack { at }, Input::Undone(_)) => Phase::TakenBack { at },
            // An Undo never ends the capture: the list comes back with the
            // same sessions, the one it went to last, until a pick or a
            // dismissal. Too late to take back, a pick sends a copy.
            (phase, Input::Undone(undone)) => {
                let (route, from) = match phase {
                    Phase::Routed(Routed {
                        route: route @ Route::Rule { .. },
                        ..
                    }) => {
                        let from = rule_to(&route).cloned();
                        (Some(route), from)
                    }
                    Phase::Sent(sent) => {
                        let from = sent.from();
                        (sent.back, Some(from))
                    }
                    other if undone == Undone::TooLate => {
                        self.phase = other;
                        return actions;
                    }
                    _ => (None, None),
                };
                let too_late = undone == Undone::TooLate;
                match (route, &from) {
                    (Some(route), Some(from)) => offered_again(route, from, too_late, now),
                    _ => None,
                }
                .map_or_else(
                    || match (too_late, from) {
                        (true, Some(from)) => Phase::TooLate {
                            to: from.name,
                            at: now,
                        },
                        (false, Some(from)) => Phase::Routed(lone_back(&from, now)),
                        _ => Phase::TakenBack { at: now },
                    },
                    Phase::Routed,
                )
            }
            // Escape is the app's everywhere else: it is never claimed, so
            // one that arrives is ignored.
            (phase, Input::Escape | Input::Undo) => phase,
            (
                Phase::Saved { .. }
                | Phase::Routed(_)
                | Phase::Sent(_)
                | Phase::Queued { .. }
                | Phase::Kept { .. }
                | Phase::TooLate { .. }
                | Phase::Failed { .. },
                Input::Dismiss,
            ) => Phase::Dismissed,
            (_, Input::Dismiss) => Phase::Hidden,
            (phase, _) => phase,
        };
        actions
    }
}
