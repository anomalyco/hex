//! Cancelling one submitted dictation before its output is delivered.
//!
//! A job owns a [JobCancel]: Pending until the output stage either commits to
//! delivery or a cancel wins. The output stage is the only caller of
//! begin_delivery, so a cancel accepted before that point suppresses every
//! insertion, success History record, and completion sound; a cancel after it
//! reports TooLate instead of pretending it stopped a paste that already went.
//!
//! Each listener owns one [LatestJob]. It names the newest submitted,
//! non-service dictation and remembers a cancel pressed during the release
//! tail, before the clip had an id: installing the job applies that request.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

const PENDING: u8 = 0;
const CANCELLED: u8 = 1;
const DELIVERING: u8 = 2;
const DONE: u8 = 3;

/// One job's cancel-versus-delivery decision.
#[derive(Clone, Default)]
pub(crate) struct JobCancel(Arc<AtomicU8>);

impl JobCancel {
    /// Wins only while the job is Pending.
    pub(crate) fn cancel(&self) -> bool {
        self.0
            .compare_exchange(PENDING, CANCELLED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// The output stage's one commit point. False means a cancel (or an
    /// already finished job) owns the result.
    pub(crate) fn begin_delivery(&self) -> bool {
        self.0
            .compare_exchange(PENDING, DELIVERING, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Claims a non-delivery terminal outcome (failure, empty result, or an
    /// internal stop) before it writes History. True means this job owns the
    /// outcome, so a later cancel reports TooLate; false means a cancel, a
    /// delivery, or an earlier finish already owns it.
    pub(crate) fn try_finish(&self) -> bool {
        self.0
            .compare_exchange(PENDING, DONE, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Ends a job that never reached delivery, or the delivery itself.
    pub(crate) fn finish(&self) {
        let _ = self
            .0
            .compare_exchange(PENDING, DONE, Ordering::AcqRel, Ordering::Acquire);
        let _ = self
            .0
            .compare_exchange(DELIVERING, DONE, Ordering::AcqRel, Ordering::Acquire);
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire) == CANCELLED
    }
}

/// What one cancel action did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CancelOutcome {
    /// The job (or the release tail about to become one) will not paste.
    Cancelled,
    /// Delivery had already begun; the paste stands.
    TooLate,
    /// Nothing records or waits.
    Nothing,
}

/// The newest submitted user dictation and any cancel pressed while it was
/// still finishing.
#[derive(Clone, Default)]
pub(crate) struct LatestJob(Arc<Mutex<Latest>>);

#[derive(Default)]
struct Latest {
    job: Option<(u64, JobCancel)>,
    /// One entry per Finish whose clip has not been submitted or discarded
    /// yet, oldest first. A completion consumes only the oldest tail.
    tails: VecDeque<Tail>,
    next_tail: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Tail {
    id: u64,
    requested: bool,
}

impl LatestJob {
    /// A release started its tail; a cancel from here is applied on the
    /// matching install. Each Finish pushes exactly one tail.
    pub(crate) fn begin_finish(&self) -> u64 {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        let id = latest.next_tail;
        latest.next_tail = latest.next_tail.wrapping_add(1);
        latest.tails.push_back(Tail {
            id,
            requested: false,
        });
        tracing::trace!(tail = id, "dictation finish tail");
        id
    }

    /// Drops one Finish whose event never reached the listener. The tail is
    /// identified by id, so a newer tail is never mistaken for it.
    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn rollback_finish(&self, id: u64) {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        latest.tails.retain(|tail| tail.id != id);
    }

    /// The oldest tail ended without a job: discarded, silent, or swallowed.
    pub(crate) fn end_finish(&self) {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        latest.tails.pop_front();
    }

    /// Whether the cancel key should be claimed now: a submitted job waits,
    /// or a release tail may still become one.
    pub(crate) fn wants_key(&self) -> bool {
        let latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        latest.job.is_some() || !latest.tails.is_empty()
    }

    /// Whether the cancel key should be claimed now: a submitted job waits,
    /// or a release tail may still become one, while Labs › Replace and
    /// recover dictations is on.
    pub(crate) fn wants_cancel_key(&self) -> bool {
        crate::labs::dictation_recovery() && self.wants_key()
    }

    /// A new user start replaces the previous unfinished user dictation
    /// while Labs › Replace and recover dictations is on; off, it finishes
    /// in order.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) fn replace(&self) -> CancelOutcome {
        if !crate::labs::dictation_recovery() {
            return CancelOutcome::Nothing;
        }
        let replaced = self.cancel();
        if replaced != CancelOutcome::Nothing {
            tracing::info!(?replaced, "replaced the previous dictation");
        }
        replaced
    }

    /// A cancel with nothing recording targets the newest submitted job only
    /// while Labs › Replace and recover dictations is on.
    pub(crate) fn cancel_submitted(&self) -> CancelOutcome {
        if crate::labs::dictation_recovery() {
            self.cancel()
        } else {
            CancelOutcome::Nothing
        }
    }

    /// Installs the newest job, applying a cancel pressed during its tail.
    pub(crate) fn install(&self, id: u64, cancel: JobCancel) {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if latest.tails.pop_front().is_some_and(|tail| tail.requested) {
            cancel.cancel();
        }
        latest.job = Some((id, cancel));
    }

    /// Installs a job that has no Finish tail (a microphone-loss salvage).
    /// It becomes the latest, but no unrelated tail is consumed.
    pub(crate) fn install_unpaired(&self, id: u64, cancel: JobCancel) {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        latest.job = Some((id, cancel));
    }

    /// Drops tails whose monitor is being replaced; an active submitted job
    /// stays cancellable.
    #[cfg(any(target_os = "linux", target_os = "windows", test))]
    pub(crate) fn clear_tails(&self) {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        latest.tails.clear();
    }

    /// Clears only the job that actually ended; a newer job keeps its slot.
    pub(crate) fn clear(&self, id: u64) {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if latest
            .job
            .as_ref()
            .is_some_and(|(current, _)| *current == id)
        {
            latest.job = None;
        }
    }

    /// One Cancel action: the newest tail still collecting its clip first,
    /// then the active submitted job.
    pub(crate) fn cancel(&self) -> CancelOutcome {
        let mut latest = self.0.lock().unwrap_or_else(|error| error.into_inner());
        // A newer capture still in its release tail is the one the person
        // means; the older submitted job stays in line. Only the newest
        // tail is marked, so an older completion cannot consume it.
        if let Some(tail) = latest.tails.back_mut() {
            tail.requested = true;
            return CancelOutcome::Cancelled;
        }
        if let Some((_, cancel)) = &latest.job {
            if cancel.cancel() || cancel.is_cancelled() {
                return CancelOutcome::Cancelled;
            }
            return CancelOutcome::TooLate;
        }
        CancelOutcome::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_wins_before_delivery_and_loses_after_it() {
        let cancel = JobCancel::default();
        assert!(cancel.cancel());
        assert!(!cancel.begin_delivery());
        assert!(cancel.is_cancelled());

        let delivered = JobCancel::default();
        assert!(delivered.begin_delivery());
        assert!(!delivered.cancel());
        assert!(!delivered.is_cancelled());
    }

    #[test]
    fn a_tail_cancel_applies_to_the_installed_job() {
        let latest = LatestJob::default();
        latest.begin_finish();
        assert!(latest.wants_key());
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);

        let cancel = JobCancel::default();
        latest.install(7, cancel.clone());
        assert!(cancel.is_cancelled());
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
    }

    #[test]
    fn an_older_finish_cannot_consume_a_newer_tail() {
        let latest = LatestJob::default();
        latest.begin_finish(); // A
        latest.begin_finish(); // B
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);

        let a = JobCancel::default();
        latest.install(1, a.clone());
        assert!(!a.is_cancelled(), "A must not inherit B's cancel");

        let b = JobCancel::default();
        latest.install(2, b.clone());
        assert!(b.is_cancelled(), "B keeps the cancel pressed in its tail");

        // A discarded A consumes only its own tail; B's cancel survives.
        let latest = LatestJob::default();
        latest.begin_finish();
        latest.begin_finish();
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
        latest.end_finish();
        let b = JobCancel::default();
        latest.install(4, b.clone());
        assert!(b.is_cancelled());
    }

    #[test]
    fn an_unpaired_install_keeps_the_tail_queue() {
        let latest = LatestJob::default();
        latest.begin_finish();
        let salvaged = JobCancel::default();
        latest.install_unpaired(8, salvaged.clone());
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled); // marks the tail
        assert!(!salvaged.is_cancelled(), "the unpaired job is not the tail");
    }

    #[test]
    fn clearing_tails_keeps_the_submitted_job() {
        let latest = LatestJob::default();
        let job = JobCancel::default();
        latest.install(9, job.clone());
        latest.begin_finish();
        latest.clear_tails();
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
        assert!(job.is_cancelled());
    }

    #[test]
    fn a_discarded_finish_cannot_arm_the_next_job() {
        let latest = LatestJob::default();
        latest.begin_finish();
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
        latest.end_finish();

        let next = JobCancel::default();
        latest.install(3, next.clone());
        assert!(!next.is_cancelled());
    }

    #[test]
    fn only_the_matching_job_clears_and_repeat_cancel_is_idempotent() {
        let latest = LatestJob::default();
        let first = JobCancel::default();
        latest.install(1, first);
        let second = JobCancel::default();
        latest.install(2, second.clone());

        latest.clear(1);
        assert!(latest.wants_key());
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
        latest.clear(2);
        assert_eq!(latest.cancel(), CancelOutcome::Nothing);
    }

    #[test]
    fn a_finished_job_is_not_reported_as_cancelled() {
        let latest = LatestJob::default();
        let cancel = JobCancel::default();
        latest.install(3, cancel.clone());
        assert!(cancel.begin_delivery());
        cancel.finish();
        latest.clear(3);
        assert_eq!(latest.cancel(), CancelOutcome::Nothing);
    }

    #[test]
    fn a_new_start_replaces_the_previous_job_and_keeps_the_new_one() {
        let latest = LatestJob::default();
        let previous = JobCancel::default();
        latest.install(1, previous.clone());
        assert_eq!(latest.cancel(), CancelOutcome::Cancelled);
        assert!(previous.is_cancelled(), "the new start cancels the old job");

        let next = JobCancel::default();
        latest.install(2, next.clone());
        latest.clear(1);
        assert!(
            next.begin_delivery(),
            "the old job's clear must not remove the new job"
        );
        assert_eq!(latest.cancel(), CancelOutcome::TooLate);
    }

    #[test]
    fn the_recovery_lab_gates_replace_and_post_submit_cancel() {
        crate::labs::apply(&crate::app_settings::LabsSettings::default());
        let latest = LatestJob::default();
        let previous = JobCancel::default();
        latest.install(1, previous.clone());
        assert!(!latest.wants_cancel_key());
        assert_eq!(latest.cancel_submitted(), CancelOutcome::Nothing);
        assert_eq!(latest.replace(), CancelOutcome::Nothing);
        assert!(
            !previous.is_cancelled(),
            "off leaves the previous job alone"
        );

        crate::labs::apply(&crate::app_settings::LabsSettings {
            dictation_recovery: true,
            ..Default::default()
        });
        assert!(latest.wants_cancel_key());
        assert_eq!(latest.cancel_submitted(), CancelOutcome::Cancelled);
        assert!(previous.is_cancelled());
        let next = JobCancel::default();
        latest.install(2, next.clone());
        assert_eq!(latest.replace(), CancelOutcome::Cancelled);
        assert!(next.is_cancelled());
        crate::labs::apply(&crate::app_settings::LabsSettings::default());
    }

    #[test]
    fn a_rolled_back_finish_drops_only_its_own_tail() {
        let latest = LatestJob::default();
        let first = latest.begin_finish();
        let second = latest.begin_finish();
        latest.rollback_finish(first);
        assert!(latest.wants_key());
        latest.rollback_finish(second);
        assert!(!latest.wants_key());
    }
}
