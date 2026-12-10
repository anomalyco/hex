//! Labs › YOLO mode: a shortcut dictation presses Return after its paste.
//! With apps chosen (`labs.yolo_mode_apps`), only a dictation whose
//! frontmost app was one of them sends. On
//! macOS, Escape after the release and before Return goes skips the Return:
//! the text still pastes, unsent.

use std::time::Duration;
#[cfg(target_os = "macos")]
use std::{
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    time::Instant,
};

/// How long the paste gets to land before Return goes after it: apps that
/// read the clipboard asynchronously (Electron, browsers) could otherwise
/// see Return first and send an empty message.
pub const SETTLE: Duration = Duration::from_millis(100);

/// How long after the hotkey release Return waits, so an Escape has time to
/// stop it. Counted from the release itself, not from submission (the release
/// plus the release tail and any resampling), so a dictation that finishes
/// early sends Return early too instead of waiting out a window that mostly
/// elapsed before it was even submitted. Pastes land 0.15–0.5 s after the
/// release and Return goes at least [`SETTLE`] later. The output worker
/// waits for it without blocking, so the dictation itself finishes as soon as
/// its text lands.
#[cfg(target_os = "macos")]
pub const RETURN_DELAY: Duration = Duration::from_millis(380);

/// Escape presses the listener has seen. A send compares the count with its
/// submission's to tell whether one came after its release.
#[cfg(target_os = "macos")]
static ESCAPES: AtomicU64 = AtomicU64::new(0);

/// Counts one Escape press seen by the shortcut listener.
#[cfg(target_os = "macos")]
pub fn note_escape() {
    ESCAPES.fetch_add(1, Ordering::AcqRel);
}

/// YOLO Returns waiting to fire or expire right now.
#[cfg(target_os = "macos")]
static PENDING_RETURNS: AtomicUsize = AtomicUsize::new(0);

/// Whether a YOLO Return is pending. The shortcut tap keeps Escape from the
/// app in front while one is ([`ReturnWindow`]), so cancelling the Return
/// never closes a modal or aborts a turn in the app that is about to receive
/// the text.
#[cfg(target_os = "macos")]
pub fn return_pending() -> bool {
    PENDING_RETURNS.load(Ordering::Acquire) > 0
}

/// Counts one YOLO Return as pending until it fires, expires, or is
/// cancelled: dropping this is that end, whichever way the Return goes, so
/// Escape passes through to the app again from then on.
#[cfg(target_os = "macos")]
#[derive(Debug)]
pub struct ReturnWindow(&'static AtomicUsize);

#[cfg(target_os = "macos")]
impl ReturnWindow {
    /// Arms the shortcut tap's window for a Return that is now pending.
    pub fn arm() -> Self {
        Self::on(&PENDING_RETURNS)
    }

    pub(crate) fn on(pending: &'static AtomicUsize) -> Self {
        pending.fetch_add(1, Ordering::AcqRel);
        Self(pending)
    }
}

#[cfg(target_os = "macos")]
impl Drop for ReturnWindow {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether a submitted dictation may still press Return: no Escape since it
/// was submitted.
#[derive(Clone, Copy, Debug)]
#[cfg(target_os = "macos")]
pub struct SendGate {
    escapes: &'static AtomicU64,
    seen: u64,
    /// When the shortcut was released: Return goes [`RETURN_DELAY`] after
    /// it, so an early finish sends early.
    released_at: Instant,
    /// When the clip was submitted; for the timing log only.
    submitted_at: Instant,
}

#[cfg(target_os = "macos")]
impl SendGate {
    /// The gate of a dictation released at `released_at` and submitted now.
    pub fn open_at(released_at: Instant) -> Self {
        Self::on(&ESCAPES, released_at.min(Instant::now()), Instant::now())
    }

    pub(crate) fn on(
        escapes: &'static AtomicU64,
        released_at: Instant,
        submitted_at: Instant,
    ) -> Self {
        Self {
            escapes,
            seen: escapes.load(Ordering::Acquire),
            released_at,
            submitted_at,
        }
    }

    pub fn submitted_at(self) -> Instant {
        self.submitted_at
    }

    /// When Return may go after a paste whose ⌘V went at `pasted_at`: at
    /// least `SETTLE` after it and no sooner than [`RETURN_DELAY`] after
    /// the release.
    pub fn send_at(self, pasted_at: Instant) -> Instant {
        (self.released_at + RETURN_DELAY).max(pasted_at + SETTLE)
    }

    /// Whether an Escape came since submission, which keeps Return from
    /// going.
    pub fn escaped(self) -> bool {
        self.escapes.load(Ordering::Acquire) != self.seen
    }
}

/// Read at output commit, only for a shortcut dictation's processed paste.
pub fn sends(application: Option<&str>, bundle_name: Option<&str>) -> bool {
    crate::labs::yolo_mode_apps().is_some_and(|apps| in_app(&apps, application, bundle_name))
}

/// No apps chosen sends anywhere; otherwise the frontmost app must match
/// one as a Mode's application does, and an unknown app never sends.
fn in_app(apps: &[String], application: Option<&str>, bundle_name: Option<&str>) -> bool {
    if apps.is_empty() {
        return true;
    }
    let context = crate::dictation::context::ContextSnapshot {
        application: application.map(str::to_owned),
        bundle_name: bundle_name.map(str::to_owned),
        ..Default::default()
    };
    apps.iter().any(|app| context.application_is(app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn escape_after_submission_closes_the_gate() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let now = Instant::now();
        let past = now - RETURN_DELAY - SETTLE;
        ESCAPES.fetch_add(1, Ordering::AcqRel);
        let gate = SendGate::on(&ESCAPES, past, now);
        assert!(!gate.escaped(), "an Escape before submission doesn't count");
        ESCAPES.fetch_add(1, Ordering::AcqRel);
        assert!(gate.escaped());
        assert!(!SendGate::on(&ESCAPES, past, now).escaped());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn return_counts_from_the_release_and_waits_for_the_settle() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let released = Instant::now();
        // A slow submission (the release tail and resampling happened first)
        // still returns `RETURN_DELAY` after the release.
        let gate = SendGate::on(&ESCAPES, released, released + SETTLE);
        // A quick paste is the release's own delay.
        let early = released + Duration::from_millis(150);
        assert_eq!(gate.send_at(early), released + RETURN_DELAY);
        // A slow paste still gets its settle, counted once from its ⌘V.
        let late = released + RETURN_DELAY + Duration::from_millis(200);
        assert_eq!(gate.send_at(late), late + SETTLE);
        // A submission already past the release's delay sends as soon as the
        // paste settles, never before.
        let past = SendGate::on(
            &ESCAPES,
            released - Duration::from_secs(1),
            released - Duration::from_millis(500),
        );
        assert_eq!(past.send_at(early), early + SETTLE);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_pending_return_keeps_escape_from_the_app_until_it_ends() {
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        assert_eq!(PENDING.load(Ordering::Acquire), 0);
        let window = ReturnWindow::on(&PENDING);
        assert_eq!(PENDING.load(Ordering::Acquire), 1);
        let second = ReturnWindow::on(&PENDING);
        assert_eq!(PENDING.load(Ordering::Acquire), 2);
        drop(window);
        assert_eq!(PENDING.load(Ordering::Acquire), 1);
        drop(second);
        assert_eq!(PENDING.load(Ordering::Acquire), 0, "Escape passes again");
    }

    #[test]
    fn chosen_apps_limit_where_it_sends() {
        assert!(in_app(&[], None, None));
        assert!(in_app(&[], Some("Notes"), None));
        let apps = ["Slack".to_owned(), "Messages.app".to_owned()];
        assert!(in_app(&apps, Some("Slack"), None));
        assert!(in_app(&apps, Some("messages"), None));
        assert!(!in_app(&apps, Some("Notes"), None));
        assert!(!in_app(&apps, None, None), "an unknown app never sends");
    }

    /// The picker saves Finder's name (`Rex Beta.app`), while the running
    /// app calls itself `Rex`: either name sends.
    #[test]
    fn a_picked_app_sends_under_its_finder_name_or_its_own() {
        let picked = ["Rex Beta".to_owned()];
        assert!(in_app(&picked, Some("Rex"), Some("Rex Beta")));
        assert!(!in_app(&picked, Some("Rex"), None));
        let typed = ["Rex".to_owned()];
        assert!(in_app(&typed, Some("Rex"), Some("Rex Beta")));
        assert!(!in_app(&typed, Some("Rex Nightly"), Some("Rex Beta")));
    }
}
