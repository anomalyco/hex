//! Off-thread OpenCode delivery, undo, CLI forward, and settings-rule
//! persistence for `capture-route` so [`super::Worker`] never blocks on
//! network I/O or disk reloads.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use scrawl_capture::model::Destination;
use scrawl_capture::{Router, RuleKind};

use super::send::{DeliverOutcome, SavedRule, SendCancel, Sent, deliver, delivery_kind, describe};
use super::{
    Forward, Job, RouteDelivery, UNDO_DEADLINE, bundle_name, recorded_destination, session_name,
};

pub(super) enum IoRequest {
    Deliver {
        id: u64,
        router: Router,
        bundle: PathBuf,
        dest: Destination,
        app: Option<String>,
        by_hand: bool,
        rule_spec: Option<(RuleKind, String, String)>,
        forward: Forward,
        /// Shared with `capture-route` so a take-back lands on this thread before any later
        /// send it pulls.
        cancel: Arc<SendCancel>,
    },
    /// Takes back a send taken back while in flight. Queued the moment the person clicks
    /// Undo, so it always sits ahead of any send picked afterwards.
    UndoInFlight {
        router: Router,
        bundle: PathBuf,
        session: String,
        to: String,
        cancel: Arc<SendCancel>,
    },
    Undo {
        router: Router,
        bundle: PathBuf,
        session: String,
        to: String,
        sent: Sent,
    },
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    CliDeliver {
        router: Router,
        bundle: PathBuf,
        to: Option<String>,
        forward: Forward,
        reply: SyncSender<Result<String, String>>,
    },
}

pub(super) enum IoCompleted {
    Delivered {
        id: u64,
        bundle: PathBuf,
        dest: Destination,
        by_hand: bool,
        rule_spec: Option<(RuleKind, String, String)>,
        outcome: Box<DeliverOutcome>,
        elapsed_ms: u64,
        /// The undo this thread ran in place because the send was taken back while in
        /// flight, so `capture-route` needn't queue a second one.
        cancelled: Option<anyhow::Result<scrawl_capture::UndoReport>>,
    },
    Undone {
        bundle: PathBuf,
        session: String,
        to: String,
        sent: Sent,
        result: anyhow::Result<scrawl_capture::UndoReport>,
    },
    Retried {
        sent: Vec<PathBuf>,
        given_up: Vec<(PathBuf, String)>,
        agent_host: bool,
    },
}

pub(super) struct AsyncIo {
    requests: Option<Sender<IoRequest>>,
    pub(super) completed: Receiver<IoCompleted>,
    pub(super) completed_tx: Sender<IoCompleted>,
    pub(super) retrying: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl AsyncIo {
    pub(super) fn start(wake: SyncSender<Job>) -> std::io::Result<Self> {
        let (req_tx, req_rx) = mpsc::channel::<IoRequest>();
        let (done_tx, done_rx) = mpsc::channel::<IoCompleted>();
        let worker_done = done_tx.clone();
        let worker = thread::Builder::new()
            .name("capture-deliver".into())
            .spawn(move || run_io_worker(req_rx, worker_done, wake))?;
        Ok(Self {
            requests: Some(req_tx),
            completed: done_rx,
            completed_tx: done_tx,
            retrying: Arc::new(AtomicBool::new(false)),
            worker: Some(worker),
        })
    }

    pub(super) fn send(&self, req: IoRequest) {
        if let Some(requests) = &self.requests {
            let _ = requests.send(req);
        }
    }
}

impl Drop for AsyncIo {
    fn drop(&mut self) {
        drop(self.requests.take());
        if let Some(handle) = self.worker.take() {
            crate::capture_host::join_by(
                handle,
                Instant::now() + std::time::Duration::from_millis(250),
                "capture-deliver",
            );
        }
    }
}

/// Takes a send back on `capture-deliver` the instant OpenCode accepts it, when the person
/// already clicked Undo. Running it here, before the worker pulls its next request, is what
/// keeps the single delivery thread strictly ordered: `Deliver(M1)` → `Undo(M1)` →
/// `Deliver(M2)`.
fn take_back_inline(
    cancel: &SendCancel,
    outcome: &DeliverOutcome,
    undo: impl FnOnce(&Sent) -> anyhow::Result<scrawl_capture::UndoReport>,
) -> Option<anyhow::Result<scrawl_capture::UndoReport>> {
    if !cancel.taken_back() {
        return None;
    }
    let DeliverOutcome::Delivered {
        undo: Some(sent), ..
    } = outcome
    else {
        return None;
    };
    // A queued take-back ahead of this delivery may already have run it.
    if cancel.mark_undone() {
        return None;
    }
    Some(undo(sent))
}

fn run_io_worker(
    requests: Receiver<IoRequest>,
    completed: Sender<IoCompleted>,
    wake: SyncSender<Job>,
) {
    for req in requests {
        match req {
            IoRequest::Deliver {
                id,
                router,
                bundle,
                dest,
                app,
                by_hand,
                rule_spec,
                forward,
                cancel,
            } => {
                let started = Instant::now();
                let outcome = deliver(&router, &bundle, &dest, app, forward);
                if let DeliverOutcome::Delivered {
                    undo: Some(sent), ..
                } = &outcome
                {
                    cancel.remember(sent.clone());
                }
                let cancelled = take_back_inline(&cancel, &outcome, |sent| {
                    router.undo(&sent.delivery_id, UNDO_DEADLINE)
                });
                let _ = completed.send(IoCompleted::Delivered {
                    id,
                    bundle,
                    dest,
                    by_hand,
                    rule_spec,
                    outcome: Box::new(outcome),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    cancelled,
                });
                let _ = wake.try_send(Job::Wake);
            }
            IoRequest::UndoInFlight {
                router,
                bundle,
                session,
                to,
                cancel,
            } => {
                // The delivery settled it in place; never undo twice.
                if cancel.mark_undone() {
                    continue;
                }
                let Some(sent) = cancel.take() else {
                    // Nothing reached OpenCode (queued or refused): `TakenBack` already says it.
                    continue;
                };
                let result = router.undo(&sent.delivery_id, UNDO_DEADLINE);
                let _ = completed.send(IoCompleted::Undone {
                    bundle,
                    session,
                    to,
                    sent,
                    result,
                });
                let _ = wake.try_send(Job::Wake);
            }
            IoRequest::Undo {
                router,
                bundle,
                session,
                to,
                sent,
            } => {
                let result = router.undo(&sent.delivery_id, UNDO_DEADLINE);
                let _ = completed.send(IoCompleted::Undone {
                    bundle,
                    session,
                    to,
                    sent,
                    result,
                });
                let _ = wake.try_send(Job::Wake);
            }
            IoRequest::CliDeliver {
                router,
                bundle,
                to,
                forward,
                reply,
            } => {
                let answer = cli_deliver_older(&router, &bundle, to.as_deref(), forward);
                let _ = reply.try_send(answer);
            }
        }
    }
}

pub(super) fn cli_deliver_older(
    router: &Router,
    bundle: &Path,
    to: Option<&str>,
    forward: Forward,
) -> Result<String, String> {
    let dest = match to {
        Some(to) if to.starts_with("ses") => {
            let title = router.run(|| session_name::session_name(to, to, &[]));
            Destination {
                title,
                session: to.to_owned(),
                via: "chosen".into(),
                url: None,
                directory: None,
            }
        }
        Some(_) => return Err("an older capture is sent to a session id (ses…)".into()),
        None => {
            recorded_destination(bundle).ok_or("it was never sent anywhere; say where with --to")?
        }
    };
    let loaded = scrawl_capture::handoff::load_bundle(bundle)
        .map_err(|error| format!("couldn't read the capture: {error:#}"))?;
    let delivery = deliver(router, bundle, &dest, loaded.1.target.app, forward).delivery();
    tracing::info!(
        bundle = %bundle_name(bundle),
        session = dest.session,
        delivery = delivery_kind(&delivery),
        "capture sent from the CLI"
    );
    match delivery {
        RouteDelivery::Failed { why, .. } => Err(why),
        delivery => Ok(describe(&delivery)),
    }
}

fn rules_of(
    config: &scrawl_capture::RouterConfig,
    kind: RuleKind,
) -> &std::collections::BTreeMap<String, String> {
    match kind {
        RuleKind::Site => &config.sites,
        RuleKind::App => &config.apps,
        RuleKind::Terminal => &config.terminals,
    }
}

fn edit_routing(
    edit: impl FnOnce(&scrawl_capture::RouterConfig) -> color_eyre::Result<scrawl_capture::RouterConfig>,
) -> color_eyre::Result<()> {
    let mut settings = crate::app_settings::AppSettings::load()?;
    let base = settings.clone();
    let next = edit(settings.capture.routing.config())?;
    settings.capture.routing = next.into();
    base.update(&settings)?;
    #[cfg(target_os = "macos")]
    if let Some(runtime) = crate::macos_rune::runtime() {
        let _ = runtime.send(crate::macos_rune::Request::ReloadSettings);
    }
    Ok(())
}

pub(super) fn persist_rule((kind, key, target): (RuleKind, String, String)) -> Option<SavedRule> {
    let mut saved = None;
    let result = edit_routing(|config| {
        // A site rule is saved without its scheme; remember the scheme-prefixed duplicate it
        // replaces so Undo can put it back.
        let key = match kind {
            RuleKind::Site => scrawl_capture::routing::site_key(&key),
            RuleKind::App | RuleKind::Terminal => key.trim().to_owned(),
        };
        let replaced = rules_of(config, kind)
            .iter()
            .filter(|(existing, _)| {
                **existing != key
                    && scrawl_capture::routing::policy::same_rule_key(kind, existing, &key)
            })
            .map(|(existing, value)| (existing.clone(), value.clone()))
            .collect();
        let was_refused = config
            .refused_rules
            .iter()
            .any(|k| scrawl_capture::routing::policy::same_rule_key(kind, k, &key));
        saved = Some(SavedRule {
            kind,
            before: rules_of(config, kind).get(&key).cloned(),
            replaced,
            key: key.clone(),
            was_refused,
        });
        config
            .with_rule(kind, key.as_str(), &target)
            .map_err(|error| color_eyre::eyre::eyre!("{error:#}"))
    });
    match result {
        Ok(()) => {
            tracing::info!("saved a capture routing rule");
            saved
        }
        Err(error) => {
            tracing::warn!(%error, "could not save a capture routing rule");
            None
        }
    }
}

pub(super) fn forget_rule(saved: &SavedRule) {
    let result = edit_routing(|config| {
        let mut next = config.without_rule(saved.kind, &saved.key);
        let rules = match saved.kind {
            RuleKind::Site => &mut next.sites,
            RuleKind::App => &mut next.apps,
            RuleKind::Terminal => &mut next.terminals,
        };
        if let Some(before) = &saved.before {
            rules.insert(saved.key.clone(), before.clone());
        }
        for (key, value) in &saved.replaced {
            rules.insert(key.clone(), value.clone());
        }
        if saved.was_refused
            && !next
                .refused_rules
                .iter()
                .any(|k| scrawl_capture::routing::policy::same_rule_key(saved.kind, k, &saved.key))
        {
            next.refused_rules.push(saved.key.clone());
        }
        Ok(next)
    });
    match result {
        Ok(()) => tracing::info!("took back a capture routing rule"),
        Err(error) => tracing::warn!(%error, "could not take back a capture routing rule"),
    }
}

#[cfg(test)]
mod tests {
    use scrawl_capture::UndoReport;

    use super::*;
    use scrawl_capture::Undone;

    fn withdrawn() -> UndoReport {
        UndoReport {
            undone: Undone::Withdrawn,
            session: None,
            message_id: None,
        }
    }

    fn delivered(delivery_id: &str) -> DeliverOutcome {
        DeliverOutcome::Delivered {
            session: "ses_a".into(),
            to: "A".into(),
            undo: Some(Sent {
                delivery_id: delivery_id.into(),
            }),
            offer: None,
        }
    }

    #[test]
    fn a_send_taken_back_in_flight_is_undone_before_the_next_one_is_pulled() {
        let cancel = SendCancel::default();
        cancel.take_back();
        let outcome = delivered("dlv_1");
        let mut order = Vec::new();
        let undone = take_back_inline(&cancel, &outcome, |sent| {
            order.push(format!("undo {}", sent.delivery_id));
            Ok(withdrawn())
        });
        assert!(matches!(undone, Some(Ok(ref report)) if report.undone == Undone::Withdrawn));
        // Only after this does the worker pull the next request.
        order.push("deliver dlv_2".into());
        assert_eq!(order, ["undo dlv_1", "deliver dlv_2"]);

        // The queued take-back that follows never undoes it a second time.
        assert!(
            take_back_inline(&cancel, &outcome, |_| panic!("undone twice")).is_none(),
            "already settled"
        );
        assert!(
            cancel.mark_undone(),
            "the take-back request sees it settled"
        );
    }

    #[test]
    fn a_send_no_one_took_back_is_left_alone() {
        let cancel = SendCancel::default();
        assert!(
            take_back_inline(&cancel, &delivered("dlv_1"), |_| panic!(
                "nothing to take back"
            ))
            .is_none()
        );
        assert!(!cancel.mark_undone(), "nothing was undone");
    }
}
