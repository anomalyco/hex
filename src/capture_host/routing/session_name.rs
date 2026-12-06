//! Session names for the capsule and the bundle: a title, never a raw `ses…` id.

use super::*;

/// What the capsule calls a session whose title it never learned.
const SESSION: &str = "session";

/// Whether `name` is a raw session id rather than a title.
fn is_session_id(name: &str) -> bool {
    name.trim().starts_with("ses_")
}

/// `name` when it is a real name: never the raw `ses…` id the router falls
/// back to when a session's title wasn't read.
pub(super) fn titled(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && !is_session_id(name)).then(|| name.to_owned())
}

/// Names `session` without any network call (`capture-route` thread): uses
/// `name` when already a title, else `candidates`, else `"session"`.
pub(super) fn session_name_local(
    session: &str,
    name: &str,
    candidates: &[smart::Candidate],
) -> String {
    session_name_by(session, name, candidates, |_| None)
}

/// The name the capsule shows for `session`, including a bounded server title
/// lookup inside the active [`Router::run`] context when needed. Must only be
/// called on background worker threads inside `router.run(...)`.
pub(super) fn session_name(session: &str, name: &str, candidates: &[smart::Candidate]) -> String {
    session_name_by(session, name, candidates, server_title)
}

/// [`session_name`] with the server lookup passed in.
pub(super) fn session_name_by(
    session: &str,
    name: &str,
    candidates: &[smart::Candidate],
    lookup: impl FnOnce(&str) -> Option<String>,
) -> String {
    titled(name)
        .or_else(|| {
            candidates
                .iter()
                .find(|candidate| candidate.id == session)
                .and_then(|candidate| titled(&candidate.title))
        })
        .or_else(|| lookup(session).and_then(|title| titled(&title)))
        .unwrap_or_else(|| SESSION.to_owned())
}

/// A session's title from OpenCode, for a route that had only its id. Runs
/// inside the caller's `router.run(...)` scope so `opencode_service` and SSH
/// `agent_host` settings apply.
fn server_title(session: &str) -> Option<String> {
    if cfg!(test) {
        return None;
    }
    let mut api = routing::within(routing::Hooks::default().api, routing::SESSIONS_BUDGET);
    scrawl_capture::opencode::get_session(&mut api, session)
        .ok()
        .map(|session| session.title)
}

/// Populates any missing candidate title on a background judgement's winning
/// destination while already running on `capture-judge` inside `router.run(...)`,
/// so `capture-route` never blocks on a network lookup.
pub(super) fn hydrate_judgement_titles(
    judgement: &mut smart::Judgement,
    candidates: &[smart::Candidate],
) {
    if let smart::Decision::Send { to, .. } = &mut judgement.decision
        && titled(&to.candidate.title).is_none()
    {
        to.candidate.title = session_name(&to.candidate.id, &to.candidate.title, candidates);
    }
}

/// Names every session an answer lists, and a send's own destination, using
/// only in-memory candidate data so `capture-route` stays non-blocking.
pub(super) fn name_answer(
    answer: &mut RouteAnswer,
    send: Option<&mut Destination>,
    candidates: &[smart::Candidate],
) {
    let fix = |dest: &mut RouteDest| {
        dest.name = session_name_local(&dest.session, &dest.name, candidates);
    };
    match answer {
        RouteAnswer::Looking | RouteAnswer::Unreachable { .. } => {}
        RouteAnswer::Rule {
            to,
            suggested,
            recent,
            ..
        } => {
            fix(to);
            suggested.iter_mut().chain(recent.iter_mut()).for_each(fix);
        }
        RouteAnswer::Guess {
            suggested, recent, ..
        } => suggested.iter_mut().chain(recent.iter_mut()).for_each(fix),
        RouteAnswer::Nothing { recent } | RouteAnswer::NoAnswer { recent } => {
            recent.iter_mut().for_each(fix);
        }
        RouteAnswer::ResolvingRule { .. } => {}
    }
    if let Some(send) = send {
        send.title = session_name_local(&send.session, &send.title, candidates);
    }
}
