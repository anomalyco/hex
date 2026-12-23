//! The finished capsule's lines, and the routing helpers behind them.
use super::*;

/// The permission helper as the finished capsule draws it: what's needed
/// and why in one line, and the one thing to do about it.
pub(super) fn permission_done(need: CaptureNeed, grant: Grant) -> Done {
    Done {
        no_frame: true,
        ..permission_lines(need, grant)
    }
}

pub(super) fn permission_lines(need: CaptureNeed, grant: Grant) -> Done {
    let name = tr(need.name());
    let why = match need {
        CaptureNeed::ScreenRecording => None,
        CaptureNeed::Microphone => Some(tr("to hear you")),
        CaptureNeed::Accessibility => Some(tr("to follow your clicks")),
    };
    match grant {
        Grant::Off => Done {
            why: why.map(Into::into),
            ask: Some(tr("Allow").into()),
            ask_button: true,
            ..Done::plain(Lead::Warning, tr_fill("Hex needs {}", name))
        },
        Grant::Asked => Done {
            why: Some(tr("turn Hex on in System Settings").into()),
            ask: Some(tr("Allow").into()),
            ask_button: true,
            ..Done::plain(Lead::Warning, tr_fill("Hex needs {}", name))
        },
        Grant::Restart => Done {
            why: Some(tr("restart Hex to start annotating").into()),
            ask: Some(tr("Restart Hex").into()),
            ask_button: true,
            ..Done::plain(Lead::Warning, tr_fill("{} allowed", name))
        },
        Grant::Ready => Done {
            ask: Some(tr("Annotate").into()),
            ask_keys: true,
            ..Done::plain(Lead::Check, tr_fill("{} is on", name))
        },
    }
}

/// How long Labs › Close the capsule sooner keeps a finished capsule up.
const QUICK_CLOSE_S: f64 = 5.0;

/// The finished capsule's hold: [`tuning::Tuning::done_hold_s`], or
/// [`QUICK_CLOSE_S`] with `quick` (Labs › Close the capsule sooner) when no
/// list is open (an open list keeps the full hold either way).
fn done_hold_s(quick: bool, list_open: bool) -> f64 {
    let hold = tuning::get().done_hold_s;
    if quick && !list_open {
        hold.min(QUICK_CLOSE_S)
    } else {
        hold
    }
}

/// When a finished `phase` leaves by itself; `quick` is Labs › Close the
/// capsule sooner.
pub(super) fn hold_until(phase: &Phase, quick: bool) -> Option<f64> {
    match phase {
        // The `Always…` configurator keeps the capsule up while Kit picks
        // its rule's scope, whether or not the pointer is on it.
        Phase::Routed(routed) if routed.always.is_some() => None,
        Phase::Routed(r)
            if !r.delivered
                && !r.taken_back
                && matches!(r.route, Route::Rule { .. } | Route::ResolvingRule { .. }) =>
        {
            None
        }
        Phase::Saved { at } => Some(at + done_hold_s(quick, false)),
        Phase::Queued { at, .. } | Phase::TooLate { at, .. } => {
            Some(at + tuning::get().brief_hold_s)
        }
        // Pause dismiss while the inline `Always…` configurator is open.
        Phase::Sent(sent) if sent.always.is_some() => None,
        // A send leaves once its Undo window ends (a send with none, and
        // a queued one, after the brief hold).
        Phase::Sent(sent) if sent.undoable => Some(sent.at + undo_s()),
        Phase::Sent(sent) => Some(sent.at + tuning::get().brief_hold_s),
        // The suggestions leave like any finished capsule, and so does a
        // take-back once folded (from when it folded); a search, or a
        // take-back's open list, stays.
        Phase::Routed(Routed {
            route: Route::Rule { .. },
            at,
            open: None,
            taken_back: false,
            ..
        }) => Some(at + undo_s()),
        // Too late to take back, folded: it's where it went, so it leaves
        // as the other settled sends do.
        Phase::Routed(Routed {
            at,
            open: None,
            already_with: Some(_),
            ..
        }) => Some(at + tuning::get().brief_hold_s),
        Phase::Routed(Routed {
            at,
            open,
            taken_back,
            ..
        }) if open.as_ref().is_none_or(|open| !open.typing && !taken_back) => {
            Some(at + done_hold_s(quick, open.is_some()))
        }
        Phase::Kept { at } | Phase::TakenBack { at } | Phase::Failed { at, .. } => {
            Some(at + tuning::get().brief_hold_s)
        }
        Phase::Permission {
            grant: Grant::Ready,
            at,
            ..
        } => Some(at + tuning::get().done_hold_s),
        // Waiting on Kit: it stays a good while, and ✕ closes it.
        Phase::Permission { at, .. } => Some(at + PERMISSION_HOLD_S),
        _ => None,
    }
}

/// Applies an editing key from Hex's tap or hook to `edit` through Rune's
/// `TextEdit::key`, returning true when `edit.text` changed.
pub(super) fn apply_edit(edit: &mut TextEdit, key: crate::capture_host::EditKey) -> bool {
    use crate::capture_host::{EditKey, TextStep};
    use rune::{Key, KeyEvent, Mods};

    let mods = |step: TextStep, shift: bool| Mods {
        shift,
        alt: step == TextStep::Word,
        cmd: step == TextStep::Line,
        ..Default::default()
    };
    let ev = match key {
        EditKey::Backspace(step) => KeyEvent {
            key: Key::Backspace,
            mods: mods(step, false),
        },
        EditKey::Delete(step) => KeyEvent {
            key: Key::Delete,
            mods: mods(step, false),
        },
        EditKey::Left { step, shift } => KeyEvent {
            key: Key::Left,
            mods: mods(step, shift),
        },
        EditKey::Right { step, shift } => KeyEvent {
            key: Key::Right,
            mods: mods(step, shift),
        },
        EditKey::Home { shift } => KeyEvent {
            key: Key::Home,
            mods: Mods {
                shift,
                ..Default::default()
            },
        },
        EditKey::End { shift } => KeyEvent {
            key: Key::End,
            mods: Mods {
                shift,
                ..Default::default()
            },
        },
        EditKey::SelectAll => KeyEvent {
            key: Key::Command('a'),
            mods: Mods {
                cmd: true,
                ..Default::default()
            },
        },
    };
    let before = edit.text.clone();
    edit.set_single_line(true);
    edit.focused = true;
    edit.key(&ev, None);
    edit.text != before
}

impl Flow {
    /// The open search field's editor, when the search is up.
    pub(crate) fn search_edit(&self) -> Option<&TextEdit> {
        match &self.phase {
            Phase::Routed(Routed {
                open: Some(open), ..
            }) if open.typing => Some(&open.query),
            _ => None,
        }
    }

    /// Mutable access to the open search field's editor for Rune's `.on_edit`.
    pub(crate) fn search_edit_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.phase {
            Phase::Routed(Routed {
                open: Some(open), ..
            }) if open.typing => Some(&mut open.query),
            _ => None,
        }
    }
}

/// The list for `route`: its suggestions, then the newest sessions, and
/// searching, every session with each word of the query in its title,
/// folder, or id, those with every word in the title first.
pub(super) fn list(route: &Route, open: &Open) -> List {
    list_for(route, open, false)
}

pub(super) fn list_for(route: &Route, open: &Open, queued: bool) -> List {
    let (suggested, recent) = sections(route);
    let site = match route {
        Route::Guess { site, .. } | Route::Rule { site, .. } => site.clone(),
        _ => None,
    };
    let always = site.map(|site| (site, open.shift));
    let every = || suggested.iter().chain(recent);
    // Suggestions first, then recent sessions, each in its own section.
    let (mut rows, rest): (Vec<_>, Vec<_>) = matching(every(), &open.query.text)
        .into_iter()
        .partition(|row| suggested.iter().any(|s| s.name == row.name));
    let suggested_rows = rows.len();
    rows.extend(rest);
    let target = open
        .pointed
        .or((open.typing || open.arrows).then_some(open.selected))
        .filter(|row| *row < rows.len());
    let mut list = List {
        rows,
        title: if open.typing {
            tr("All sessions")
        } else {
            tr("Send to")
        },
        // Searching keeps the suggestions' height, so the footer is all
        // that comes in.
        min_rows: if open.typing {
            every().take(SUGGEST_ROWS).count()
        } else {
            0
        },
        selected: open.selected,
        target,
        footer: if open.typing {
            Footer::Search {
                remember: always.is_some(),
            }
        } else {
            Footer::Suggesting
        },
        always,
        queued,
        suggested: suggested_rows,
        arrows: open.arrows && !open.typing,
    };
    // Shift down, the target row is where the rule would send it.
    if list.always.as_ref().is_some_and(|(_, shift)| *shift)
        && let Some(row) = list.target.and_then(|row| list.rows.get_mut(row))
    {
        row.why = tr("always").into();
    }
    list
}

/// The first [`SUGGEST_ROWS`] of `dests` that match `query`, in order but
/// title matches first. A row names its folder beside its reason when its
/// title alone doesn't say why it matched, or reads like another row's.
fn matching<'a>(dests: impl Iterator<Item = &'a Dest>, query: &str) -> Vec<Dest> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(bool, &Dest)> = dests
        .filter_map(|dest| {
            let title = dest.name.to_lowercase();
            let folder = dest.folder.as_deref().unwrap_or_default().to_lowercase();
            let id = dest.session.to_lowercase();
            let in_title = words.iter().all(|word| title.contains(word));
            let found = in_title
                || words.iter().all(|word| {
                    [&title, &folder, &id]
                        .iter()
                        .any(|text| text.contains(word))
                });
            found.then_some((in_title, dest))
        })
        .collect();
    found.sort_by_key(|(in_title, _)| !in_title);
    found.truncate(SUGGEST_ROWS);
    let alike = |dest: &Dest| {
        found
            .iter()
            .filter(|(_, other)| other.name.to_lowercase() == dest.name.to_lowercase())
            .count()
            > 1
    };
    found
        .iter()
        .map(|&(in_title, dest)| match &dest.folder {
            Some(folder) if !in_title || alike(dest) => Dest {
                why: if dest.why.is_empty() {
                    folder.clone()
                } else {
                    format!("{folder} · {}", dest.why)
                },
                ..dest.clone()
            },
            _ => dest.clone(),
        })
        .collect()
}

pub(super) fn clamp(routed: &mut Routed) {
    let Some(open) = &routed.open else { return };
    let count = list(&routed.route, open).rows().count();
    if let Some(open) = &mut routed.open {
        open.selected = open.selected.min(count.saturating_sub(1));
    }
}

pub(super) fn send(
    routed: Routed,
    row: Option<usize>,
    always: bool,
    now: f64,
    rule_match: Option<RuleMatch>,
    actions: &mut Vec<Action>,
) -> Phase {
    let Some(open) = &routed.open else {
        return Phase::Routed(routed);
    };
    let list = list(&routed.route, open);
    let Some(dest) = row.and_then(|row| list.rows().nth(row)) else {
        return Phase::Routed(routed);
    };
    // The rule's own session already has it: the list just closes.
    if !(always || open.shift)
        && rule_to(&routed.route).is_some_and(|to| to.session == dest.session)
    {
        return Phase::Routed(Routed {
            open: None,
            ..routed
        });
    }
    let site = match (&routed.route, always || open.shift) {
        (Route::Guess { site, .. } | Route::Rule { site, .. }, true) => site.clone(),
        _ => None,
    };
    actions.push(Action::Send {
        to: dest.session.clone(),
        always: site.clone(),
    });
    Phase::Sent(Sent::picked(
        dest,
        site.is_some(),
        now,
        Some(routed.route.clone()),
        rule_match,
    ))
}

/// Immediate one-click send from the `[→ ACME  ⌄]` split chip to the top
/// suggested session.
pub(super) fn quick_send(
    routed: Routed,
    now: f64,
    rule_match: Option<RuleMatch>,
    actions: &mut Vec<Action>,
) -> Phase {
    let Route::Guess { suggested, .. } = &routed.route else {
        return Phase::Routed(routed);
    };
    let Some(dest) = suggested.first().cloned() else {
        return Phase::Routed(routed);
    };
    actions.push(Action::Send {
        to: dest.session.clone(),
        always: None,
    });
    Phase::Sent(Sent::picked(
        &dest,
        false,
        now,
        Some(routed.route),
        rule_match,
    ))
}

/// Where a rule sent it.
pub(super) fn rule_to(route: &Route) -> Option<&Dest> {
    match route {
        Route::Rule { to, .. } => Some(to),
        _ => None,
    }
}

/// The open list again after an Undo of the send to `from`: the same
/// sessions as a guess, `from` once, last of all. Taken back, nothing is
/// sent; too late, `from` keeps it. `None` when there's nothing to list.
pub(super) fn offered_again(route: Route, from: &Dest, too_late: bool, now: f64) -> Option<Routed> {
    let (mut suggested, mut recent, site) = match route {
        Route::Rule {
            suggested,
            recent,
            site,
            ..
        }
        | Route::Guess {
            suggested,
            recent,
            site,
        } => (suggested, recent, site),
        Route::Nothing { recent } | Route::NoAnswer { recent } => (Vec::new(), recent, None),
        Route::Unreachable { .. } | Route::ResolvingRule { .. } => return None,
    };
    // A rule's session leads its suggestions and may be among the recent
    // ones too: it is listed once, at the end of the whole list.
    let mut last = None;
    for rows in [&mut suggested, &mut recent] {
        rows.retain(|dest| {
            let taken = dest.session == from.session;
            if taken && last.is_none() {
                last = Some(dest.clone());
            }
            !taken
        });
    }
    if let Some(dest) = last {
        let rows = if recent.is_empty() {
            &mut suggested
        } else {
            &mut recent
        };
        rows.push(Dest {
            why: if too_late {
                tr("already sent")
            } else {
                tr("taken back")
            }
            .into(),
            ..dest
        });
    }
    if suggested.is_empty() && recent.is_empty() {
        return None;
    }
    Some(Routed {
        route: Route::Guess {
            suggested,
            recent,
            site,
        },
        at: now,
        open: Some(Open::suggesting()),
        taken_back: true,
        already_with: too_late.then(|| from.name.clone()),
        taken_from: Some(from.clone()),
        delivered: false,
        sending: false,
        queued: false,
        always: None,
        rule_saved: false,
    })
}

/// What the capsule shows the moment an Undo of the send to `from` is
/// asked for: the list again, never gone, whatever the router answers.
pub(super) fn taking_back(route: Option<Route>, from: &Dest, now: f64) -> Phase {
    Phase::Routed(
        route
            .and_then(|route| offered_again(route, from, false, now))
            .unwrap_or_else(|| lone_back(from, now)),
    )
}

/// Taken back with no other session to offer: the list still comes back,
/// with `from` alone, so Search can still send it somewhere.
pub(super) fn lone_back(from: &Dest, now: f64) -> Routed {
    Routed {
        route: Route::Nothing {
            recent: vec![Dest {
                why: tr("taken back").into(),
                ..from.clone()
            }],
        },
        at: now,
        open: Some(Open::suggesting()),
        taken_back: true,
        already_with: None,
        taken_from: Some(from.clone()),
        delivered: false,
        sending: false,
        queued: false,
        always: None,
        rule_saved: false,
    }
}

pub(super) fn routed_done(routed: &Routed, rule_match: Option<&RuleMatch>, now: f64) -> Done {
    // Before it goes, a rule's ring counts the router's hold; once the
    // router acknowledges the send, Undo keeps a full undo_s() window of its
    // own (the router took `routed.at` then).
    let going = routed.delivered || routed.sending;
    let window = if routed.delivered {
        undo_s()
    } else {
        send_hold_s()
    };
    let countdown = (!going && now - routed.at < window).then_some(routed.at + window);
    let base = match &routed.route {
        // Sent nowhere, it waits for a pick: a click on Send to… reopens the list.
        _ if routed.taken_back => Done {
            // Too late, it's where it went: nothing to offer.
            ask: routed.already_with.is_none().then(|| tr("Send to…").into()),
            ..Done::plain(
                Lead::Check,
                match &routed.already_with {
                    Some(to) => already_sent_to(to),
                    None => tr("Taken back").into(),
                },
            )
        },
        Route::Rule { to, by, .. } => {
            let open = routed.always.is_some();
            Done {
                strong_text: true,
                // Never the model's name in the capsule: a confident pick
                // reads "Smart", a rule "Rule". Saved from the configurator,
                // it says that instead.
                why: if routed.rule_saved {
                    Some(tr("Rule saved").into())
                } else {
                    (!routed.delivered).then(|| {
                        match by {
                            AutoSendBy::Rule | AutoSendBy::LastPick => tr(by.label()),
                            AutoSendBy::Jev => tr("Smart"),
                        }
                        .into()
                    })
                },
                // Jev or the last pick chose it, not a rule: `Always…` turns
                // the pick into one, as it does after a manual send. With no
                // scope to match (a bare `localhost`, an unbundled build)
                // there is no rule to save, so it never shows.
                always_button: (rule_match.is_some()
                    && !routed.rule_saved
                    && matches!(by, AutoSendBy::Jev | AutoSendBy::LastPick))
                .then_some(open),
                always_popover: routed.always.clone(),
                // Undo stays up while the router is posting (a click still
                // stops the send), and for a full undo_s() once it went.
                undo: open || !routed.delivered || now - routed.at < window,
                // Open, the configurator holds the send: the ring stands
                // still, as a pick's does. Mid-flight there is nothing left
                // to count.
                countdown: (!open && !routed.sending && now - routed.at < window)
                    .then_some(routed.at + window),
                window,
                ..Done::plain(
                    Lead::Check,
                    if routed.delivered {
                        sent_to(&to.name)
                    } else {
                        tr_fill("Sending to {}", &short(&to.name))
                    },
                )
            }
        }
        Route::ResolvingRule { name } => Done {
            strong_text: true,
            why: Some(tr(AutoSendBy::Rule.label()).into()),
            undo: !going,
            countdown,
            window,
            ..Done::plain(Lead::Check, tr_fill("Sending to {}", &short(name)))
        },
        // An explicit send can arrive while suggestions are still open.
        // Its destination isn't part of this suggestions list's selection.
        _ if routed.delivered => Done {
            strong_text: true,
            ..Done::plain(Lead::Check, tr("Sent"))
        },
        _ if routed.sending => Done {
            strong_text: true,
            ..Done::plain(Lead::Check, tr("Sending…"))
        },
        // Saved with a suggestion: compact `Copied  [→ ACME  ⌄]  ✕` split chip
        // when closed; when the list opens, keep `Copied` + Search/list.
        Route::Guess { suggested, .. } if !suggested.is_empty() && routed.open.is_none() => Done {
            split: Some(SplitChip::suggest(short(&suggested[0].name))),
            ..Done::plain(Lead::Check, tr("Copied"))
        },
        Route::Guess { .. } => Done {
            ask: Some(tr("Send to…").into()),
            ..Done::plain(Lead::Check, annotation())
        },
        Route::Nothing { recent } => Done {
            ask: (!recent.is_empty()).then(|| tr("Send to…").into()),
            ..Done::plain(Lead::Check, annotation())
        },
        Route::NoAnswer { .. } => Done {
            why: Some(tr("no suggestions").into()),
            ask: Some(tr("Send to…").into()),
            ..Done::plain(Lead::Check, annotation())
        },
        // Still copied, so Paste and Inspect stay; there's nothing to list.
        // Without an explicit send or a rule's send, OpenCode not running is
        // the normal state for users who don't use OpenCode.
        Route::Unreachable { why } => match plain_reason(why) {
            Some(why) if why == not_running() => Done::plain(Lead::Check, annotation()),
            why => Done {
                why,
                ..Done::plain(Lead::Warning, tr("Couldn't reach OpenCode"))
            },
        },
    };
    match &routed.open {
        // The suggestions hang under a finished capsule that keeps Paste
        // and Inspect, and its note.
        Some(open) if !open.typing => offered(base, list_for(&routed.route, open, routed.queued)),
        // Searching, the capsule keeps its line (`Copied [→ SEER | ⌄] ✕`)
        // and the field opens in the list under it.
        Some(open) => Done {
            why: None,
            undo: false,
            countdown: None,
            split: match &routed.route {
                Route::Guess { suggested, .. } if !suggested.is_empty() => {
                    Some(SplitChip::suggest(short(&suggested[0].name)))
                }
                _ => None,
            },
            text: match &routed.route {
                Route::Guess { suggested, .. } if !suggested.is_empty() => tr("Copied").into(),
                _ => base.text.clone(),
            },
            ask: None,
            open: Some((
                {
                    let mut query = (*open.query).clone();
                    query.set_single_line(true);
                    query.focused = true;
                    query
                },
                list_for(&routed.route, open, routed.queued),
            )),
            ..base
        },
        // Undo, `Always…` and Inspect each take the top line's one action
        // slot: Inspect waits until the send can no longer be taken back.
        None => Done {
            inspect: !base.undo && base.always_button.is_none() && base.split.is_none(),
            ..base
        },
    }
}

/// The suggestions, offered under the line: the search above the list.
pub(super) fn offered(base: Done, list: List) -> Done {
    // Local actions above, destinations below.
    Done {
        ask: Some(tr("Search").into()),
        ask_keys: true,
        open: Some((TextEdit::default(), list)),
        inspect: false,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(quick: bool) -> Flow {
        let mut flow = Flow::new();
        flow.set_quick_close(quick);
        flow.input(Input::Stage(Stage::Done), 0.0);
        flow
    }

    #[test]
    fn close_the_capsule_sooner_shortens_only_the_finished_hold() {
        let hold = tuning::get().done_hold_s;
        // Off, a copied capture stays the full hold.
        let mut off = saved(false);
        assert_eq!(off.next_due(0.0), Some(hold));
        assert!(!off.tick(QUICK_CLOSE_S));
        assert!(off.tick(hold));

        // On, it leaves after a few seconds.
        let mut on = saved(true);
        assert_eq!(on.next_due(0.0), Some(QUICK_CLOSE_S));
        assert!(!on.tick(QUICK_CLOSE_S - 0.1));
        assert!(on.tick(QUICK_CLOSE_S));
        assert_eq!(on.pres(QUICK_CLOSE_S), Pres::Hidden);

        // The pointer on it still holds it.
        let mut hovered = saved(true);
        hovered.hovered = true;
        assert!(!hovered.tick(QUICK_CLOSE_S + 1.0));
    }
}
