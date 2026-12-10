//! Explicit send, hold, delivery, and undo lifecycle for a routed capture,
//! plus bundle delivery and error classification.
//!
//! Replaces the correlated `Option` fields that previously tracked pending
//! timers, holds, destinations, undo handles, offered rules, and saved rules
//! separately. Every valid combination is one variant of [`SendState`], and
//! [`CaptureRoute::delivery`] and [`CaptureRoute::offer`] are projected from it
//! rather than stored beside it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use scrawl_capture::delivery::{self, Delivery};
use scrawl_capture::model::{Destination, ScrawlBundle};
use scrawl_capture::routing::{self, undo};
use scrawl_capture::{Router, RuleKind};

use super::{Forward, HOLD_MAX, RESUME_LEFT, RouteDelivery, SEND_HOLD, opencode_managed, site_of};

/// A send to an OpenCode server on another Mac, with no agent host to copy
/// the bundle there first.
pub(super) const FILES_UNSEEN: &str = "OpenCode can't see files";

/// OpenCode answered but refused Hex's credentials (HTTP 401 or 403): the
/// password in its registration was missing or didn't match, as when the
/// service runs in WSL and writes its registration inside WSL's home.
pub(super) const AUTH_REFUSED: &str = "OpenCode needs a password Hex doesn't have";

/// What process.log says beside [`AUTH_REFUSED`]; it never names the
/// password itself.
const AUTH_HINT: &str = "OpenCode refused Hex's password. Hex reads it from OpenCode's \
                         service.json under this user's ~/.local/state/opencode (or \
                         OPENCODE_PASSWORD); on Windows, turn on Labs › OpenCode in WSL \
                         when OpenCode runs there. The capture is saved and copied either way";

/// A rule saved with a send, and what its key held before.
pub(super) struct SavedRule {
    pub(super) kind: RuleKind,
    pub(super) key: String,
    pub(super) before: Option<String>,
    /// Scheme-prefixed duplicates the save replaced (`https://host:port` for `host:port`),
    /// put back when the send is taken back.
    pub(super) replaced: Vec<(String, String)>,
    pub(super) was_refused: bool,
}

/// How to take a send back once OpenCode accepted it.
#[derive(Clone, Debug)]
pub(super) struct Sent {
    pub(super) delivery_id: String,
}

/// A send's shared take-back state between `capture-route` (which decides to take it back)
/// and `capture-deliver` (which settles it).
///
/// Undoing a send that is still in flight used to enqueue its `Undo` only once delivery
/// finished, so picking another session first could queue `Deliver(M2)` ahead of
/// `Undo(M1)` and steer the disown into the wrong session. The delivery thread now checks
/// this handle the instant OpenCode accepts the send and takes it back right there, before
/// it pulls the next request.
#[derive(Debug, Default)]
pub(super) struct SendCancel {
    taken_back: AtomicBool,
    undone: AtomicBool,
    sent: Mutex<Option<Sent>>,
}

impl SendCancel {
    /// Takes the send back: from here on it must not land in its session.
    pub(super) fn take_back(&self) {
        self.taken_back.store(true, Ordering::Release);
    }

    /// Whether the person took the send back while it was in flight.
    pub(super) fn taken_back(&self) -> bool {
        self.taken_back.load(Ordering::Acquire)
    }

    /// Whether the delivery thread (or the queued take-back request) already ran the undo.
    /// Returns true when it had already.
    pub(super) fn mark_undone(&self) -> bool {
        self.undone.swap(true, Ordering::AcqRel)
    }

    /// Keeps OpenCode's undo handle as soon as the send is accepted, so a take-back queued
    /// behind this delivery can run without waiting for `capture-route` to see it finish.
    pub(super) fn remember(&self, sent: Sent) {
        *lock_cancel(&self.sent) = Some(sent);
    }

    pub(super) fn take(&self) -> Option<Sent> {
        lock_cancel(&self.sent).take()
    }
}

fn lock_cancel<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// The countdown before a saved rule's send goes out.
pub(super) enum Clock {
    Counting { due: Instant },
    Paused { since: Instant, left: Duration },
}

impl Clock {
    pub(super) fn start(now: Instant) -> Self {
        Self::Counting {
            due: now + SEND_HOLD,
        }
    }

    pub(super) fn pause(&mut self, now: Instant) {
        if let Self::Counting { due } = *self {
            *self = Self::Paused {
                since: now,
                left: due.saturating_duration_since(now),
            };
        }
    }

    /// Ends a hold: the deadline moves on by the time held, keeping what was
    /// left (at least [`RESUME_LEFT`], never more than [`SEND_HOLD`]).
    pub(super) fn resume(&mut self, now: Instant) {
        if let Self::Paused { left, .. } = *self {
            *self = Self::Counting {
                due: now + left.clamp(RESUME_LEFT, SEND_HOLD),
            };
        }
    }

    pub(super) fn is_due(&self, now: Instant) -> bool {
        match *self {
            Self::Counting { due } => now >= due,
            Self::Paused { since, .. } => now.saturating_duration_since(since) >= HOLD_MAX,
        }
    }

    #[cfg(test)]
    pub(super) fn due(&self) -> Option<Instant> {
        match *self {
            Self::Counting { due } => Some(due),
            Self::Paused { .. } => None,
        }
    }

    #[cfg(test)]
    pub(super) fn is_paused(&self) -> bool {
        matches!(self, Self::Paused { .. })
    }

    #[cfg(test)]
    pub(super) fn expire_at(&mut self, now: Instant) {
        if let Self::Counting { due } = self {
            *due = now;
        }
    }

    #[cfg(test)]
    pub(super) fn set_paused(&mut self, since: Instant, left: Duration) {
        *self = Self::Paused { since, left };
    }
}

/// What a capsule pick should do given the current [`SendState`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PickAction {
    /// Already delivered or sending to this same session: don't double-send.
    AlreadyThere,
    /// Delivered, queued, or in-flight to another session: take back first, then send.
    Redirect,
    /// Not yet sent (or taken back / failed / un-undoable too-late): send fresh.
    SendFresh,
}

/// What [`SendState::begin_undo`] asks the worker to execute.
pub(super) enum UndoPlan {
    /// OpenCode accepted the send and gave an undo handle: ask the router to
    /// withdraw or revert it.
    Handle {
        session: String,
        to: String,
        sent: Sent,
    },
    /// Send is currently in flight on `capture-deliver`: take it back the moment OpenCode
    /// accepts it, before the delivery thread pulls any later send.
    InFlight {
        id: u64,
        session: String,
        to: String,
        cancel: Arc<SendCancel>,
    },
    /// Delivered later by background retry with no undo handle: already
    /// transitioned to [`SendState::TooLate`].
    RetriedNoHandle,
    /// Queued on disk: already transitioned to [`SendState::TakenBack`]; caller
    /// removes the pending marker and logs the correction.
    Queued,
    /// Nothing to take back.
    None,
}

/// Outcome of a single delivery attempt, before attaching any saved rule.
pub(super) enum DeliverOutcome {
    Delivered {
        session: String,
        to: String,
        undo: Option<Sent>,
        offer: Option<scrawl_capture::OfferRule>,
    },
    Queued {
        session: String,
        to: String,
        why: String,
    },
    Failed {
        to: String,
        why: String,
    },
}

impl DeliverOutcome {
    pub(super) fn into_state(self, saved: Option<SavedRule>) -> SendState {
        match self {
            Self::Delivered {
                session,
                to,
                undo,
                offer,
            } => SendState::Delivered {
                session,
                to,
                undo,
                offer,
                saved,
            },
            Self::Queued { session, to, why } => SendState::Queued {
                session,
                to,
                why,
                saved,
            },
            Self::Failed { to, why } => SendState::Failed { to, why },
        }
    }

    pub(super) fn succeeded_or_queued(&self) -> bool {
        matches!(self, Self::Delivered { .. } | Self::Queued { .. })
    }

    pub(super) fn delivery(&self) -> RouteDelivery {
        match self {
            Self::Delivered { to, .. } => RouteDelivery::Sent { to: to.clone() },
            Self::Queued { to, why, .. } => RouteDelivery::Queued {
                to: to.clone(),
                why: why.clone(),
            },
            Self::Failed { to, why } => RouteDelivery::Failed {
                to: to.clone(),
                why: why.clone(),
            },
        }
    }
}

/// The complete send, countdown, delivery, and undo lifecycle of one routed
/// capture.
pub(super) enum SendState {
    /// No send scheduled or attempted yet.
    Idle,
    /// A saved folder rule matched locally and its Undo countdown started
    /// while background resolution is still finding the session ID.
    ResolvingRule { clock: Clock },
    /// A saved rule has its destination and is counting down its Undo window.
    Scheduled {
        destination: Destination,
        clock: Clock,
        saved: Option<SavedRule>,
    },
    /// Currently posting to OpenCode on `capture-deliver`.
    Sending {
        id: u64,
        session: String,
        to: String,
        saved: Option<SavedRule>,
        /// Shared with the delivery thread so an Undo can take it back in place.
        cancel: Arc<SendCancel>,
    },
    /// OpenCode accepted the send (directly with an `undo` handle, or later
    /// via background retry with `undo: None`).
    Delivered {
        session: String,
        to: String,
        undo: Option<Sent>,
        offer: Option<scrawl_capture::OfferRule>,
        saved: Option<SavedRule>,
    },
    /// OpenCode didn't take the send; queued on disk for [`super::Worker::retry`].
    Queued {
        session: String,
        to: String,
        why: String,
        saved: Option<SavedRule>,
    },
    /// Cancelled before sending, withdrawn/reverted/disowned, or unqueued.
    TakenBack,
    /// OpenCode already acted on it, or refused/didn't finish Undo (keeping
    /// `retry_undo` so a later redirect can retry).
    TooLate {
        session: String,
        to: String,
        retry_undo: Option<Sent>,
    },
    /// Delivery failed outright (including permanent 400/401/403/404 refusals).
    Failed { to: String, why: String },
}

impl SendState {
    pub(super) fn delivery(&self) -> Option<RouteDelivery> {
        match self {
            Self::Idle | Self::ResolvingRule { .. } | Self::Scheduled { .. } => None,
            Self::Sending { to, .. } => Some(RouteDelivery::Sending { to: to.clone() }),
            Self::Delivered { to, .. } => Some(RouteDelivery::Sent { to: to.clone() }),
            Self::Queued { to, why, .. } => Some(RouteDelivery::Queued {
                to: to.clone(),
                why: why.clone(),
            }),
            Self::TakenBack => Some(RouteDelivery::TakenBack),
            Self::TooLate { to, .. } => Some(RouteDelivery::TooLate { to: to.clone() }),
            Self::Failed { to, why } => Some(RouteDelivery::Failed {
                to: to.clone(),
                why: why.clone(),
            }),
        }
    }

    pub(super) fn offer_site(&self) -> Option<String> {
        match self {
            Self::Delivered {
                offer: Some(offer), ..
            } => Some(site_of(&(offer.kind, offer.key.clone()))),
            _ => None,
        }
    }

    pub(super) fn offered(&self) -> Option<&scrawl_capture::OfferRule> {
        match self {
            Self::Delivered { offer, .. } => offer.as_ref(),
            _ => None,
        }
    }

    pub(super) fn has_delivery(&self) -> bool {
        !matches!(
            self,
            Self::Idle | Self::ResolvingRule { .. } | Self::Scheduled { .. }
        )
    }

    /// Whether a saved rule's countdown is active (waiting to resolve or send).
    pub(super) fn is_pending_rule(&self) -> bool {
        matches!(self, Self::ResolvingRule { .. } | Self::Scheduled { .. })
    }

    /// Whether an asynchronous send is currently in flight.
    pub(super) fn is_in_flight(&self) -> bool {
        matches!(self, Self::Sending { .. })
    }

    pub(super) fn hold(&mut self, on: bool, now: Instant) {
        match self {
            Self::ResolvingRule { clock } | Self::Scheduled { clock, .. } => {
                if on {
                    clock.pause(now);
                } else {
                    clock.resume(now);
                }
            }
            _ => {}
        }
    }

    pub(super) fn resume(&mut self, now: Instant) {
        self.hold(false, now);
    }

    /// Schedules a saved rule's send. When `keep_clock` is true (the rule or
    /// its resolving banner was already shown), preserves any running or
    /// paused countdown; otherwise starts a fresh [`SEND_HOLD`] window.
    pub(super) fn schedule(&mut self, destination: Destination, keep_clock: bool, now: Instant) {
        let mut prev_saved = None;
        let clock = if keep_clock {
            match std::mem::replace(self, Self::Idle) {
                Self::ResolvingRule { clock } => clock,
                Self::Scheduled { clock, saved, .. } => {
                    prev_saved = saved;
                    clock
                }
                _ => Clock::start(now),
            }
        } else {
            if let Self::Scheduled { saved, .. } = self {
                prev_saved = saved.take();
            }
            Clock::start(now)
        };
        *self = Self::Scheduled {
            destination,
            clock,
            saved: prev_saved,
        };
    }

    /// Clears a folder-rule countdown that resolved to no destination.
    pub(super) fn clear_resolving(&mut self) {
        if matches!(self, Self::ResolvingRule { .. }) {
            *self = Self::Idle;
        }
    }

    /// Pops the scheduled destination (and any attached rule) when its
    /// countdown has elapsed and is not held.
    pub(super) fn take_due(&mut self, now: Instant) -> Option<(Destination, Option<SavedRule>)> {
        let due = matches!(self, Self::Scheduled { clock, .. } if clock.is_due(now));
        if !due {
            return None;
        }
        let Self::Scheduled {
            destination, saved, ..
        } = std::mem::replace(self, Self::Idle)
        else {
            unreachable!()
        };
        Some((destination, saved))
    }

    /// Cancels a pending rule send before it goes out.
    pub(super) fn cancel_scheduled(&mut self) -> Option<Option<SavedRule>> {
        match std::mem::replace(self, Self::Idle) {
            Self::ResolvingRule { .. } => {
                *self = Self::TakenBack;
                Some(None)
            }
            Self::Scheduled { saved, .. } => {
                *self = Self::TakenBack;
                Some(saved)
            }
            other => {
                *self = other;
                None
            }
        }
    }

    pub(super) fn cancel_pending_for_pick(&mut self) -> Option<SavedRule> {
        match std::mem::replace(self, Self::Idle) {
            Self::ResolvingRule { .. } => None,
            Self::Scheduled { saved, .. } => saved,
            other => {
                *self = other;
                None
            }
        }
    }

    /// Decides what picking `session` should do in the current state.
    pub(super) fn pick_action(&self, session: &str) -> PickAction {
        match self {
            Self::Sending { session: sent, .. }
            | Self::Delivered { session: sent, .. }
            | Self::TooLate {
                session: sent,
                retry_undo: Some(_),
                ..
            } => {
                if sent == session {
                    PickAction::AlreadyThere
                } else {
                    PickAction::Redirect
                }
            }
            Self::Queued { .. } => PickAction::Redirect,
            Self::Idle
            | Self::ResolvingRule { .. }
            | Self::Scheduled { .. }
            | Self::TakenBack
            | Self::TooLate {
                retry_undo: None, ..
            }
            | Self::Failed { .. } => PickAction::SendFresh,
        }
    }

    pub(super) fn attach_saved_rule(&mut self, rule: SavedRule) {
        if let Self::Scheduled { saved, .. }
        | Self::Sending { saved, .. }
        | Self::Delivered { saved, .. }
        | Self::Queued { saved, .. } = self
        {
            *saved = Some(rule);
        }
    }

    pub(super) fn take_saved_rule(&mut self) -> Option<SavedRule> {
        match self {
            Self::Scheduled { saved, .. }
            | Self::Sending { saved, .. }
            | Self::Delivered { saved, .. }
            | Self::Queued { saved, .. } => saved.take(),
            _ => None,
        }
    }

    /// Transitions a queued send that succeeded on background retry into a
    /// delivered send with no undo handle.
    pub(super) fn mark_retried(&mut self) -> bool {
        if !matches!(self, Self::Queued { .. }) {
            return false;
        }
        let Self::Queued {
            session, to, saved, ..
        } = std::mem::replace(self, Self::Idle)
        else {
            unreachable!()
        };
        *self = Self::Delivered {
            session,
            to,
            undo: None,
            offer: None,
            saved,
        };
        true
    }

    /// Transitions a queued send that background retry gave up on (permanent
    /// 4xx refusal or exhausted retry window) into [`SendState::Failed`].
    pub(super) fn mark_given_up(&mut self, error: &str, agent_host: bool) -> bool {
        if !matches!(self, Self::Queued { .. }) {
            return false;
        }
        let Self::Queued { to, .. } = std::mem::replace(self, Self::Idle) else {
            unreachable!()
        };
        *self = Self::Failed {
            to,
            why: send_why(error, agent_host),
        };
        true
    }

    /// Begins taking back an in-flight, delivered, or queued send.
    pub(super) fn begin_undo(&mut self) -> UndoPlan {
        match std::mem::replace(self, Self::TakenBack) {
            Self::Sending {
                id,
                session,
                to,
                cancel,
                ..
            } => {
                cancel.take_back();
                UndoPlan::InFlight {
                    id,
                    session,
                    to,
                    cancel,
                }
            }
            Self::Delivered {
                session,
                to,
                undo: Some(sent),
                ..
            }
            | Self::TooLate {
                session,
                to,
                retry_undo: Some(sent),
            } => UndoPlan::Handle { session, to, sent },
            Self::Delivered {
                session,
                to,
                undo: None,
                ..
            } => {
                *self = Self::TooLate {
                    session,
                    to,
                    retry_undo: None,
                };
                UndoPlan::RetriedNoHandle
            }
            Self::Queued { .. } => UndoPlan::Queued,
            other => {
                *self = other;
                UndoPlan::None
            }
        }
    }

    #[cfg(test)]
    pub(super) fn clock(&self) -> Option<&Clock> {
        match self {
            Self::ResolvingRule { clock } | Self::Scheduled { clock, .. } => Some(clock),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn clock_mut(&mut self) -> Option<&mut Clock> {
        match self {
            Self::ResolvingRule { clock } | Self::Scheduled { clock, .. } => Some(clock),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(super) fn has_undo_handle(&self) -> bool {
        matches!(
            self,
            Self::Delivered { undo: Some(_), .. }
                | Self::TooLate {
                    retry_undo: Some(_),
                    ..
                }
        )
    }
}

/// Records where the capture went in its bundle, sends it, and remembers
/// the send for an undo. Transient transport/5xx errors queue for retry;
/// permanent 400/401/403/404 refusals fail immediately without retrying.
pub(super) fn deliver(
    router: &Router,
    bundle: &Path,
    dest: &Destination,
    app: Option<String>,
    forward: Forward,
) -> DeliverOutcome {
    if opencode_managed() {
        return DeliverOutcome::Failed {
            to: dest.title.clone(),
            why: crate::policy::Lock::OpenCodeProcessing.refusal().into(),
        };
    }
    router.run(|| {
        let titled = Destination {
            title: super::session_name::session_name(&dest.session, &dest.title, &[]),
            ..dest.clone()
        };
        let dest = &titled;
        let recorded = scrawl_capture::handoff::load_bundle(bundle).and_then(
            |(_, mut loaded): (PathBuf, ScrawlBundle)| {
                routing::record_destination(bundle, &mut loaded, dest.clone())
            },
        );
        if let Err(error) = recorded {
            tracing::warn!(error = %format!("{error:#}"), "could not record a capture's destination");
        }
        let is_hex_bundle =
            scrawl_capture::bundle::manifest_name(bundle) == Some(scrawl_capture::bundle::MANIFEST);
        if is_hex_bundle {
            let _ = std::fs::remove_file(bundle.join(delivery::PENDING));
            if let Some(q) = router.dirs().retries.as_deref() {
                delivery::annotations::forget(q, bundle);
            }
        }
        let (delivery, posted) =
            delivery::deliver_by(bundle, &dest.session, &dest.title, None, forward);
        let undo = posted.map(|posted| {
            let sent = undo::remember(
                &dest.session,
                Some(&dest.title),
                &posted,
                undo::Origin {
                    kind: "capture".into(),
                    bundle: Some(bundle.to_path_buf()),
                    app,
                    ..undo::Origin::default()
                },
            );
            Sent {
                delivery_id: sent.delivery_id,
            }
        });
        let to = dest.title.clone();
        let agent_host = router.config().agent_host().is_some();
        match delivery {
            Delivery::Sent { .. } => DeliverOutcome::Delivered {
                session: dest.session.clone(),
                to,
                undo,
                offer: routing::learn_capture(bundle, &dest.session),
            },
            Delivery::Queued { error, .. } => {
                let remembered = !is_hex_bundle
                    || router
                        .dirs()
                        .retries
                        .as_deref()
                        .is_some_and(|q| {
                            delivery::annotations::remember(q, bundle, &dest.session).is_ok()
                        });
                if !remembered {
                    return DeliverOutcome::Failed {
                        to,
                        why: "Couldn't remember this send for retry".into(),
                    };
                }
                let why = send_why(&error, agent_host);
                tracing::warn!(
                    error = delivery::short(&error),
                    "a capture's send didn't go; retrying"
                );
                DeliverOutcome::Queued {
                    session: dest.session.clone(),
                    to,
                    why,
                }
            }
            Delivery::Refused { error, .. } => {
                let _ = std::fs::remove_file(bundle.join(delivery::PENDING));
                if let Some(q) = router.dirs().retries.as_deref() {
                    delivery::annotations::forget(q, bundle);
                }
                let why = send_why(&error, agent_host);
                if why == FILES_UNSEEN {
                    tracing::warn!(
                        error = delivery::short(&error),
                        "OpenCode can't read a capture from its own disk; if it runs on another \
                         computer, set capture.routing.agent_host to its SSH host"
                    );
                } else if why == AUTH_REFUSED {
                    tracing::warn!("{AUTH_HINT}");
                } else {
                    tracing::warn!(
                        error = delivery::short(&error),
                        "OpenCode permanently refused a capture's send"
                    );
                }
                DeliverOutcome::Failed { to, why }
            }
            Delivery::Saved => DeliverOutcome::Failed {
                to,
                why: "nothing was sent".into(),
            },
        }
    })
}

/// A failed session read (`couldn't list sessions: …`, outer context
/// first) in the few words the capsule shows under "Couldn't reach
/// OpenCode".
pub(super) fn unreachable_why(error: &str) -> String {
    let error = ["couldn't list sessions: ", "couldn't list every session: "]
        .into_iter()
        .find_map(|prefix| error.strip_prefix(prefix))
        .unwrap_or(error);
    if auth_refused(error) {
        AUTH_REFUSED.into()
    } else if error.contains("didn't answer in time") || error.contains("took over") {
        "didn't answer in time".into()
    } else if error.contains("Could not reach server") {
        "it isn't running".into()
    } else {
        error.to_owned()
    }
}

/// Whether a failed request (`{err:#}`) was OpenCode refusing credentials.
fn auth_refused(error: &str) -> bool {
    ["HTTP 401", "HTTP 403", "401 Unauthorized", "403 Forbidden"]
        .iter()
        .any(|status| error.contains(status))
}

/// A failed send (`{err:#}`, outer context first) in the few words the
/// capsule shows under "Copied".
pub(super) fn send_why(error: &str, agent_host: bool) -> String {
    let fit = |line: &str| match line.char_indices().nth(60) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    };
    if error.contains("Unable to read attachment") && !agent_host {
        return FILES_UNSEEN.into();
    }
    if auth_refused(error) {
        return AUTH_REFUSED.into();
    }
    if error.contains("HTTP 404") {
        return "session not found".into();
    }
    if let Some(said) = error.strip_prefix("OpenCode said: ") {
        let said = said.split(": OpenCode API failed").next().unwrap_or(said);
        return fit(said.lines().next().unwrap_or(said));
    }
    if error.starts_with("Could not reach server") {
        "OpenCode isn't running".into()
    } else if error.contains("didn't answer in time") {
        "OpenCode didn't answer".into()
    } else {
        fit(&delivery::short(error))
    }
}

/// A delivery as a sentence for `hex capture send`.
pub(super) fn describe(delivery: &RouteDelivery) -> String {
    match delivery {
        RouteDelivery::Sending { to } => format!("Sending to {to}"),
        RouteDelivery::Sent { to } => format!("Sent to {to}"),
        RouteDelivery::Queued { to, why } => format!("Queued for {to}: {why}"),
        RouteDelivery::TakenBack => "Taken back".into(),
        RouteDelivery::TooLate { to } => format!("Already read in {to}"),
        RouteDelivery::Failed { to, why } => format!("Not sent to {to}: {why}"),
    }
}

pub(super) fn delivery_kind(delivery: &RouteDelivery) -> &'static str {
    match delivery {
        RouteDelivery::Sending { .. } => "sending",
        RouteDelivery::Sent { .. } => "sent",
        RouteDelivery::Queued { .. } => "queued",
        RouteDelivery::TakenBack => "taken-back",
        RouteDelivery::TooLate { .. } => "too-late",
        RouteDelivery::Failed { .. } => "failed",
    }
}
