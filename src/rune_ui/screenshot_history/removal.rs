//! Deferred capture removal with a nine-second undo. Pending removals live
//! outside the panel so closing and reopening it keeps the deadline and the
//! Undo notice. One process-wide worker commits due removals after releasing
//! the state lock, rechecks its policy and lets `archive::remove` revalidate
//! the live identity. Quitting cancels pending entries without touching disk.

use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::{Identity, archive};

const DELAY: Duration = Duration::from_secs(9);
const TICK: Duration = Duration::from_secs(1);
const DAY_MS: u64 = 24 * 60 * 60 * 1_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Policy {
    days: u32,
}

impl Policy {
    fn max_age_ms(self) -> u64 {
        u64::from(self.days) * DAY_MS
    }
}

fn current_policy() -> Option<Policy> {
    if !crate::labs::screenshots() {
        return None;
    }
    let settings = crate::app_settings::screenshot_settings();
    if !settings.history_enabled {
        return None;
    }
    Some(Policy {
        days: crate::history::captures::ArchiveRetention::from_days(settings.history_days).days(),
    })
}

fn expired(target: &Identity, policy: Policy, now_ms: u64) -> bool {
    now_ms.saturating_sub(target.at_ms) >= policy.max_age_ms()
}

struct Entry {
    seq: u64,
    target: Identity,
    deadline: Instant,
    days: u32,
    committing: bool,
}

struct Due {
    seq: u64,
    target: Identity,
    days: u32,
}

struct Queue {
    entries: Vec<Entry>,
    next_seq: u64,
    generation: u64,
    delay: Duration,
}

impl Queue {
    fn new(delay: Duration) -> Self {
        Self {
            entries: Vec::new(),
            next_seq: 1,
            generation: 0,
            delay,
        }
    }

    fn touch(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    fn generation(&self) -> u64 {
        self.generation
    }

    /// Drops pending entries that this process may no longer delete: history
    /// is off, retention changed, or the capture aged out. Entries already
    /// being committed stay hidden until the commit finishes.
    fn prune(&mut self, policy: Option<Policy>, now_ms: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| {
            if entry.committing {
                return true;
            }
            let Some(policy) = policy else {
                return false;
            };
            entry.days == policy.days && !expired(&entry.target, policy, now_ms)
        });
        let changed = self.entries.len() != before;
        if changed {
            self.touch();
        }
        changed
    }

    fn schedule(&mut self, target: Identity, policy: Policy, now: Instant) -> bool {
        if let Some(entry) = self.entries.iter().find(|entry| entry.target == target) {
            return !entry.committing;
        }
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        self.entries.push(Entry {
            seq,
            target,
            deadline: now + self.delay,
            days: policy.days,
            committing: false,
        });
        self.touch();
        true
    }

    fn contains(&self, target: &Identity) -> bool {
        self.entries.iter().any(|entry| entry.target == *target)
    }

    fn hidden(&self, target: &Identity) -> bool {
        self.contains(target)
    }

    /// Newest pending removal whose monotonic deadline has not passed.
    fn pending(&self, now: Instant) -> Option<Identity> {
        self.entries
            .iter()
            .filter(|entry| !entry.committing && entry.deadline > now)
            .max_by_key(|entry| entry.seq)
            .map(|entry| entry.target.clone())
    }

    fn undoable(&self, target: &Identity, now: Instant) -> bool {
        self.entries
            .iter()
            .any(|entry| !entry.committing && entry.deadline > now && entry.target == *target)
    }

    fn undo(&mut self, target: &Identity, now: Instant) -> bool {
        let Some(index) = self
            .entries
            .iter()
            .position(|entry| !entry.committing && entry.deadline > now && entry.target == *target)
        else {
            return false;
        };
        self.entries.remove(index);
        self.touch();
        true
    }

    fn cancel_pending_identity(&mut self, target: &Identity) -> bool {
        let before = self.entries.len();
        self.entries
            .retain(|entry| entry.committing || entry.target != *target);
        let changed = self.entries.len() != before;
        if changed {
            self.touch();
        }
        changed
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.entries
            .iter()
            .filter(|entry| !entry.committing)
            .map(|entry| entry.deadline)
            .min()
    }

    fn take_due(&mut self, now: Instant) -> Option<Due> {
        let index = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !entry.committing && entry.deadline <= now)
            .min_by_key(|(_, entry)| (entry.deadline, entry.seq))
            .map(|(index, _)| index)?;
        let due = {
            let entry = &mut self.entries[index];
            entry.committing = true;
            Due {
                seq: entry.seq,
                target: entry.target.clone(),
                days: entry.days,
            }
        };
        self.touch();
        Some(due)
    }

    fn finish(&mut self, seq: u64) {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.seq != seq);
        if self.entries.len() != before {
            self.touch();
        }
    }

    /// Process exit cancels every undoable removal, keeping only an in-flight
    /// commit that already left the lock.
    fn cancel_pending(&mut self) {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.committing);
        if self.entries.len() != before {
            self.touch();
        }
    }
}

struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
    started: OnceLock<bool>,
}

fn shared() -> &'static Shared {
    static SHARED: OnceLock<Shared> = OnceLock::new();
    SHARED.get_or_init(|| Shared {
        queue: Mutex::new(Queue::new(DELAY)),
        wake: Condvar::new(),
        started: OnceLock::new(),
    })
}

fn lock(shared: &'static Shared) -> MutexGuard<'static, Queue> {
    shared
        .queue
        .lock()
        .unwrap_or_else(|error| error.into_inner())
}

fn ensure_scheduler(shared: &'static Shared) -> bool {
    *shared.started.get_or_init(|| {
        std::thread::Builder::new()
            .name("hex-history-removal".into())
            .spawn(move || commit_loop(shared))
            .is_ok()
    })
}

fn commit_loop(shared: &'static Shared) {
    loop {
        if crate::desktop::process_exit::quitting() {
            lock(shared).cancel_pending();
            return;
        }
        let policy = current_policy();
        let now_ms = crate::history::now_ms();
        let mut queue = lock(shared);
        queue.prune(policy, now_ms);
        if let Some(due) = queue.take_due(Instant::now()) {
            drop(queue);
            let proceed = current_policy().is_some_and(|policy| policy.days == due.days)
                && !crate::desktop::process_exit::quitting();
            if proceed && archive::remove(&due.target, due.days).is_err() {
                tracing::warn!("could not commit a deferred capture removal");
            }
            lock(shared).finish(due.seq);
            continue;
        }
        match queue.next_deadline() {
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now()).min(TICK);
                if wait.is_zero() {
                    drop(queue);
                    continue;
                }
                drop(shared.wake.wait_timeout(queue, wait));
            }
            None => {
                drop(shared.wake.wait(queue));
            }
        }
    }
}

/// Schedules `target` for removal after the undo window. Returns false when
/// history is unavailable, the target is already expired, or the schedule
/// worker could not start; callers then report failure instead of promising
/// a removal that will not happen.
pub(super) fn generation() -> u64 {
    let shared = shared();
    lock(shared).generation()
}

pub(super) fn schedule(target: Identity) -> bool {
    if crate::desktop::process_exit::quitting() {
        return false;
    }
    let Some(policy) = current_policy() else {
        return false;
    };
    let now_ms = crate::history::now_ms();
    if expired(&target, policy, now_ms) {
        return false;
    }
    let shared = shared();
    if !ensure_scheduler(shared) {
        return false;
    }
    let mut queue = lock(shared);
    queue.prune(Some(policy), now_ms);
    let scheduled = queue.schedule(target, policy, Instant::now());
    drop(queue);
    if scheduled {
        shared.wake.notify_all();
    }
    scheduled
}

/// Whether `target` is pending removal or in flight, so the worker filters
/// its raw archive snapshot.
pub(super) fn hidden(target: &Identity) -> bool {
    let shared = shared();
    let present = {
        let queue = lock(shared);
        queue.contains(target)
    };
    if !present {
        return false;
    }
    let policy = current_policy();
    let now_ms = crate::history::now_ms();
    let mut queue = lock(shared);
    queue.prune(policy, now_ms);
    queue.hidden(target)
}

/// The newest undoable removal. The live archive is consulted outside the
/// state lock so a cleared, expired, or changed capture never shows a stale
/// Undo notice.
pub(super) fn pending() -> Option<Identity> {
    let shared = shared();
    loop {
        let policy = current_policy();
        let now_ms = crate::history::now_ms();
        let candidate = {
            let mut queue = lock(shared);
            queue.prune(policy, now_ms);
            policy?;
            queue.pending(Instant::now())
        }?;
        if archive::resolve(&candidate).is_some() {
            let queue = lock(shared);
            if queue.pending(Instant::now()).as_ref() == Some(&candidate) {
                return Some(candidate);
            }
            continue;
        }
        let mut queue = lock(shared);
        queue.cancel_pending_identity(&candidate);
        drop(queue);
        shared.wake.notify_all();
    }
}

/// Cheap in-memory check for the panel: exact pending identity whose
/// monotonic deadline has not passed.
pub(super) fn undoable(target: &Identity) -> bool {
    let shared = shared();
    let queue = lock(shared);
    queue.undoable(target, Instant::now())
}

/// Cancels a pending removal so its worker refresh can restore the row.
/// Nonblocking and in-memory only; settings and expiry checks use cached
/// values, while `pending` validates the live archive off the UI lock.
pub(super) fn undo(target: &Identity) -> bool {
    let policy = current_policy();
    let now_ms = crate::history::now_ms();
    let shared = shared();
    let undone = {
        let mut queue = lock(shared);
        queue.prune(policy, now_ms);
        policy.is_some() && queue.undo(target, Instant::now())
    };
    if undone {
        shared.wake.notify_all();
    }
    undone
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rune_ui::screenshot_history::model::CaptureKey;
    use std::path::PathBuf;

    fn target(id: u64, at_ms: u64) -> Identity {
        Identity {
            key: CaptureKey::Screenshot(id),
            at_ms,
            original: PathBuf::from(format!("{id}.png")),
            file: None,
        }
    }

    #[test]
    fn multiple_pending_removals_stay_hidden_until_commit_and_undo_newest_first() {
        let mut queue = Queue::new(DELAY);
        let policy = Policy { days: 7 };
        let start = Instant::now();
        let first = target(1, 1_000);
        let second = target(2, 2_000);
        assert!(queue.schedule(first.clone(), policy, start));
        assert!(queue.schedule(second.clone(), policy, start + Duration::from_secs(4)));
        assert!(queue.hidden(&first));
        assert!(queue.hidden(&second));
        assert_eq!(
            queue.pending(start),
            Some(second.clone()),
            "newest undoable wins"
        );

        assert!(
            queue
                .take_due(start + DELAY - Duration::from_millis(1))
                .is_none()
        );
        let due = queue
            .take_due(start + DELAY)
            .expect("first reaches its deadline");
        assert_eq!(due.target, first);
        assert_eq!(due.days, policy.days);
        assert!(queue.hidden(&first), "in-flight commit stays hidden");
        assert!(!queue.schedule(first.clone(), policy, start + DELAY));
        assert!(
            !queue.undo(&first, start + DELAY),
            "in-flight commit cannot be undone"
        );
        assert_eq!(queue.pending(start + DELAY), Some(second.clone()));
        assert!(queue.undo(&second, start + DELAY));
        assert!(!queue.hidden(&second));
        assert_eq!(queue.pending(start + DELAY), None);
        queue.finish(due.seq);
        assert!(!queue.hidden(&first));
        assert!(queue.schedule(first.clone(), policy, start + DELAY));
    }

    #[test]
    fn policy_expiry_and_exit_invalidate_pending_removals() {
        let mut queue = Queue::new(DELAY);
        let policy = Policy { days: 7 };
        let start = Instant::now();
        let fresh = target(1, 1_000);
        assert!(queue.schedule(fresh.clone(), policy, start));
        assert!(queue.prune(None, 1_000));
        assert!(!queue.hidden(&fresh), "history off cancels pending");
        assert_eq!(queue.pending(start), None);

        assert!(queue.schedule(fresh.clone(), policy, start));
        assert!(queue.prune(Some(Policy { days: 1 }), 1_000));
        assert!(!queue.hidden(&fresh), "retention change cancels pending");

        assert!(queue.schedule(fresh.clone(), policy, start));
        let expired_at = 1_000 + u64::from(policy.days) * DAY_MS;
        assert!(queue.prune(Some(policy), expired_at));
        assert!(!queue.hidden(&fresh), "expired capture cancels pending");

        assert!(queue.schedule(fresh.clone(), policy, start));
        assert!(queue.cancel_pending_identity(&fresh));
        assert!(!queue.hidden(&fresh), "cleared capture cancels pending");

        assert!(queue.schedule(fresh.clone(), policy, start));
        queue.cancel_pending();
        assert!(!queue.hidden(&fresh), "process exit cancels pending");
        assert_eq!(queue.pending(start), None);

        let first = target(2, 1_000);
        assert!(queue.schedule(first.clone(), policy, start));
        assert!(
            queue.schedule(first.clone(), policy, start),
            "duplicate is idempotent"
        );
        let due = queue.take_due(start + DELAY).expect("due");
        queue.cancel_pending();
        assert!(queue.hidden(&first), "an in-flight commit is not dropped");
        queue.finish(due.seq);
        assert!(!queue.hidden(&first));
    }

    #[test]
    fn deadlines_are_monotonic_and_expire_without_waiting_for_the_scheduler() {
        let mut queue = Queue::new(DELAY);
        let policy = Policy { days: 7 };
        let start = Instant::now();
        let first = target(1, 1_000);
        let second = target(2, 2_000);
        assert!(queue.schedule(first.clone(), policy, start));
        assert!(queue.schedule(second.clone(), policy, start + Duration::from_secs(4)));
        assert!(
            queue.schedule(first.clone(), policy, start + Duration::from_secs(8)),
            "duplicate keeps its original deadline"
        );

        let just_before = start + DELAY - Duration::from_millis(1);
        assert!(queue.undoable(&first, just_before));
        assert!(queue.undoable(&second, just_before));
        assert!(!queue.undoable(&first, start + DELAY));
        assert_eq!(queue.pending(just_before), Some(second.clone()));
        assert_eq!(
            queue.pending(start + DELAY),
            Some(second.clone()),
            "first expires at 9s, second at 13s"
        );

        let overdue = start + DELAY + Duration::from_secs(5);
        assert!(!queue.undoable(&first, overdue));
        assert!(!queue.undoable(&second, overdue));
        assert_eq!(queue.pending(overdue), None);
        assert!(!queue.undo(&first, overdue));
        assert!(!queue.undo(&second, overdue));
        assert!(queue.hidden(&first) && queue.hidden(&second));
        let due = queue.take_due(overdue).expect("first overdue");
        assert_eq!(due.target, first);
        assert_eq!(due.days, policy.days);
        queue.finish(due.seq);
        assert!(!queue.hidden(&first));
        assert!(queue.hidden(&second));
        let due = queue.take_due(overdue).expect("second overdue");
        assert_eq!(due.target, second);
        queue.finish(due.seq);
        assert!(!queue.hidden(&second));

        let third = target(3, 3_000);
        let later = start + Duration::from_secs(20);
        assert!(queue.schedule(third.clone(), policy, later));
        let deadline = later + DELAY;
        let just_before = deadline - Duration::from_millis(1);
        assert!(queue.undoable(&third, just_before));
        assert!(!queue.undoable(&third, deadline));
        assert!(queue.undo(&third, just_before));
        assert!(!queue.hidden(&third));
        assert!(!queue.undoable(&third, just_before));

        let fourth = target(4, 4_000);
        assert!(queue.schedule(fourth.clone(), policy, later));
        assert!(!queue.undo(&fourth, deadline));
        assert!(!queue.undoable(&fourth, deadline));
        assert!(
            queue.hidden(&fourth),
            "expired entry stays queued to commit"
        );
        let due = queue.take_due(deadline).expect("fourth due");
        assert_eq!(due.target, fourth);
        queue.finish(due.seq);
        assert!(!queue.hidden(&fourth));
    }

    #[test]
    fn generation_changes_on_schedule_prune_undo_take_due_and_finish() {
        let mut queue = Queue::new(DELAY);
        let policy = Policy { days: 7 };
        let start = Instant::now();
        let first = target(1, 1_000);
        let initial = queue.generation();

        assert!(queue.schedule(first.clone(), policy, start));
        let after_schedule = queue.generation();
        assert!(after_schedule > initial);
        assert!(queue.schedule(first.clone(), policy, start));
        assert_eq!(queue.generation(), after_schedule);
        assert!(!queue.prune(Some(policy), 1_000));
        assert_eq!(queue.generation(), after_schedule);
        assert!(queue.prune(None, 1_000));
        let after_prune = queue.generation();
        assert!(after_prune > after_schedule);

        assert!(queue.schedule(first.clone(), policy, start));
        let after_reschedule = queue.generation();
        assert!(after_reschedule > after_prune);
        assert!(queue.undo(&first, start));
        let after_undo = queue.generation();
        assert!(after_undo > after_reschedule);
        assert!(!queue.undo(&first, start));

        assert!(queue.schedule(first.clone(), policy, start));
        let before_due = queue.generation();
        let due = queue.take_due(start + DELAY).expect("due");
        let after_due = queue.generation();
        assert!(after_due > before_due);
        queue.finish(due.seq.wrapping_add(1));
        assert_eq!(queue.generation(), after_due);
        queue.finish(due.seq);
        assert!(queue.generation() > after_due);
    }
}
