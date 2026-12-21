//! Labs › YOLO mode's Return, waiting out its Escape window on the output
//! worker's own loop instead of in a sleep. The worker keeps taking jobs
//! while Return waits, so a dictation finishes as soon as its text lands.
//! The next job of any kind (a new dictation starting, a paste, a cancel)
//! cancels a Return that hasn't gone yet, and because the same thread posts
//! Return and every paste, Return can never land after a later paste.

use std::time::Instant;

use color_eyre::eyre::Result;

use crate::dictation::yolo_mode::{ReturnWindow, SendGate};
use crate::history::History;
use crate::paste::PasteMode;

use super::TranscriptionTarget;

/// A sent paste whose Return waits for its time.
pub(super) struct PendingReturn {
    gate: SendGate,
    pasted_at: Instant,
    send_at: Instant,
    /// The app in front when the text landed: Return goes only to it.
    target_pid: Option<i32>,
    /// Keeps Escape from the app in front until this Return fires, expires,
    /// or is cancelled, so cancelling the send never reaches the app.
    _window: ReturnWindow,
    /// The History entry, recorded as a send until Return is known not to go.
    history_id: Option<u64>,
    /// What a correction watch follows when Return doesn't go.
    inserted: String,
    target: TranscriptionTarget,
    mode: PasteMode,
    generation: u64,
}

impl PendingReturn {
    /// The Return after a paste whose ⌘V went at `pasted_at` into the app
    /// `target_pid`, which a newer paste marks with `generation`.
    pub(super) fn new(
        gate: SendGate,
        pasted_at: Instant,
        target_pid: Option<i32>,
        data: (String, TranscriptionTarget, PasteMode, u64),
    ) -> Self {
        Self::with_window(gate, pasted_at, target_pid, data, ReturnWindow::arm())
    }

    pub(super) fn with_window(
        gate: SendGate,
        pasted_at: Instant,
        target_pid: Option<i32>,
        (inserted, target, mode, generation): (String, TranscriptionTarget, PasteMode, u64),
        window: ReturnWindow,
    ) -> Self {
        Self {
            send_at: gate.send_at(pasted_at),
            gate,
            pasted_at,
            target_pid,
            _window: window,
            history_id: None,
            inserted,
            target,
            mode,
            generation,
        }
    }
}

/// How a pending Return ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Resolution {
    Sent,
    /// Escape came after the release.
    Escaped,
    /// Another app came to the front before Return went.
    Moved,
    /// Posting Return failed.
    Failed,
    /// The next job came first.
    Cancelled,
}

/// The output worker's one pending Return, if any.
#[derive(Default)]
pub(super) struct PendingSend(Option<PendingReturn>);

impl PendingSend {
    /// Waits for `pending`'s time. A Return already waiting can't be: the
    /// job that pasted this one cancelled it first.
    pub(super) fn schedule(&mut self, pending: PendingReturn) {
        debug_assert!(self.0.is_none(), "a newer paste cancels the older Return");
        self.0 = Some(pending);
    }

    /// Names the History entry the pending Return's dictation recorded.
    pub(super) fn recorded(&mut self, id: Option<u64>) {
        if let Some(pending) = &mut self.0 {
            pending.history_id = id;
        }
    }

    /// Names the app the paste landed in, for a test that runs where the
    /// front app can't be read: Return goes to `pid` as it would have gone
    /// to the app the text landed in.
    #[cfg(test)]
    pub(super) fn landing_in(&mut self, pid: i32) {
        if let Some(pending) = &mut self.0 {
            pending.target_pid = Some(pid);
        }
    }

    /// When the worker must wake to resolve the pending Return.
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.0.as_ref().map(|pending| pending.send_at)
    }

    /// Presses Return once its time came, unless Escape came after the
    /// release or any app but the one the text landed in is now in front.
    /// The app is read again here, at the moment Return would go, so
    /// switching windows during the settle never sends into the wrong one.
    pub(super) fn resolve(
        &mut self,
        front_pid: Option<i32>,
        paste: &mut impl FnMut(&str, PasteMode) -> Result<String>,
        history: Option<&History>,
    ) -> Option<Resolution> {
        let pending = self.0.take()?;
        let resolution = if pending.gate.escaped() {
            Resolution::Escaped
        } else if pending.target_pid.is_none() || front_pid != pending.target_pid {
            // An app that could not be read when the text landed is never
            // assumed to still be there.
            Resolution::Moved
        } else {
            match paste("", PasteMode::Return) {
                Ok(_) => Resolution::Sent,
                Err(error) => {
                    tracing::warn!(%error, "YOLO mode could not press Return");
                    Resolution::Failed
                }
            }
        };
        Some(finish(pending, resolution, history))
    }

    /// The next job came before Return went: Return never goes.
    pub(super) fn cancel(&mut self, history: Option<&History>) -> Option<Resolution> {
        let pending = self.0.take()?;
        Some(finish(pending, Resolution::Cancelled, history))
    }

    /// The worker is stopping: Return still gets its window, then resolves.
    pub(super) fn drain(
        &mut self,
        front_pid: impl FnOnce() -> Option<i32>,
        paste: &mut impl FnMut(&str, PasteMode) -> Result<String>,
        history: Option<&History>,
    ) -> Option<Resolution> {
        let deadline = self.deadline()?;
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        self.resolve(front_pid(), paste, history)
    }
}

fn finish(pending: PendingReturn, resolution: Resolution, history: Option<&History>) -> Resolution {
    let yolo_wait_ms = pending.pasted_at.elapsed().as_millis();
    let after_submit_ms = pending.gate.submitted_at().elapsed().as_millis();
    match resolution {
        Resolution::Sent => {
            tracing::info!(after_submit_ms, yolo_wait_ms, "YOLO mode pressed Return");
            return resolution;
        }
        Resolution::Escaped => {
            tracing::info!("YOLO mode pasted without Return: Escape after the release");
        }
        Resolution::Moved => {
            tracing::warn!("YOLO mode pasted without Return: another app came to the front");
        }
        Resolution::Failed => {}
        Resolution::Cancelled => {
            tracing::info!("YOLO mode pasted without Return: another dictation came first");
        }
    }
    if let (Some(history), Some(id)) = (history, pending.history_id) {
        history.mark_unsent(id);
    }
    // The text stays where it landed, so a correction watch follows it, as it
    // follows any unsent paste. A cancel or a move means the field in front
    // is no longer this paste's.
    #[cfg(target_os = "macos")]
    if matches!(resolution, Resolution::Escaped | Resolution::Failed) {
        crate::dictation::correction_watch::watch_paste(
            &pending.inserted,
            pending.target,
            pending.mode,
            false,
            pending.generation,
        );
    }
    resolution
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Duration;

    use color_eyre::eyre::eyre;

    use super::*;
    use crate::dictation::yolo_mode::{RETURN_DELAY, SETTLE};

    fn pending(escapes: &'static AtomicU64, released: Instant, pasted: Instant) -> PendingReturn {
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        PendingReturn::with_window(
            SendGate::on(escapes, released, released),
            pasted,
            Some(42),
            (
                "a message".into(),
                TranscriptionTarget::Paste,
                PasteMode::Send,
                0,
            ),
            ReturnWindow::on(&PENDING),
        )
    }

    type Presses = std::rc::Rc<std::cell::RefCell<Vec<bool>>>;

    /// A paste that records whether each call was Return.
    fn presses() -> (Presses, impl FnMut(&str, PasteMode) -> Result<String>) {
        let presses = Presses::default();
        let seen = presses.clone();
        (presses, move |text: &str, mode| {
            seen.borrow_mut().push(matches!(mode, PasteMode::Return));
            Ok(text.to_owned())
        })
    }

    #[test]
    fn return_waits_for_its_window_without_blocking() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let released = Instant::now();
        let mut send = PendingSend::default();
        assert_eq!(send.deadline(), None, "nothing waits");

        let pasted = released + Duration::from_millis(150);
        send.schedule(pending(&ESCAPES, released, pasted));
        assert_eq!(send.deadline(), Some(released + RETURN_DELAY));

        let (presses, mut paste) = presses();
        assert_eq!(
            send.resolve(Some(42), &mut paste, None),
            Some(Resolution::Sent)
        );
        assert_eq!(*presses.borrow(), [true]);
        assert_eq!(send.deadline(), None, "a resolved Return is gone");
        assert_eq!(send.resolve(Some(42), &mut paste, None), None);
    }

    #[test]
    fn a_slow_paste_settles_once_before_return() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let released = Instant::now() - RETURN_DELAY;
        let pasted = Instant::now();
        let mut send = PendingSend::default();
        send.schedule(pending(&ESCAPES, released, pasted));
        assert_eq!(send.deadline(), Some(pasted + SETTLE));
    }

    #[test]
    fn escape_keeps_the_text_unsent() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let now = Instant::now();
        let mut send = PendingSend::default();
        send.schedule(pending(&ESCAPES, now, now));
        ESCAPES.fetch_add(1, Ordering::AcqRel);
        let (presses, mut paste) = presses();
        assert_eq!(
            send.resolve(Some(42), &mut paste, None),
            Some(Resolution::Escaped)
        );
        assert!(presses.borrow().is_empty(), "no Return after an Escape");
    }

    #[test]
    fn return_never_goes_to_another_app() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let now = Instant::now();
        let mut send = PendingSend::default();
        send.schedule(pending(&ESCAPES, now, now));
        let (presses, mut paste) = presses();
        assert_eq!(
            send.resolve(Some(7), &mut paste, None),
            Some(Resolution::Moved)
        );
        assert!(presses.borrow().is_empty());
    }

    /// An app the text's landing could not name is never assumed to still
    /// be in front: Return stays unposted.
    #[test]
    fn an_unreadable_front_app_never_gets_return() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        let now = Instant::now();
        for front in [Some(42), None] {
            let mut send = PendingSend::default();
            send.schedule(PendingReturn::with_window(
                SendGate::on(&ESCAPES, now, now),
                now,
                None,
                (
                    "a message".into(),
                    TranscriptionTarget::Paste,
                    PasteMode::Send,
                    0,
                ),
                ReturnWindow::on(&PENDING),
            ));
            let (presses, mut paste) = presses();
            assert_eq!(
                send.resolve(front, &mut paste, None),
                Some(Resolution::Moved)
            );
            assert!(presses.borrow().is_empty());
        }
    }

    /// A pending Return keeps Escape from the app in front for exactly its
    /// own wait: from the paste that scheduled it to the send, the cancellation,
    /// or the Escape that ends it.
    #[test]
    fn a_pending_return_keeps_escape_until_it_ends() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        let pending = || {
            let now = Instant::now();
            PendingReturn::with_window(
                SendGate::on(&ESCAPES, now, now),
                now,
                Some(42),
                (
                    "a message".into(),
                    TranscriptionTarget::Paste,
                    PasteMode::Send,
                    0,
                ),
                ReturnWindow::on(&PENDING),
            )
        };
        let armed = || PENDING.load(Ordering::Acquire) == 1;
        let (_, mut paste) = presses();
        for end in ["resolve", "cancel"] {
            let mut send = PendingSend::default();
            send.schedule(pending());
            assert!(armed(), "the window opens with the paste ({end})");
            if end == "resolve" {
                assert_eq!(
                    send.resolve(Some(42), &mut paste, None),
                    Some(Resolution::Sent)
                );
            } else {
                assert_eq!(send.cancel(None), Some(Resolution::Cancelled));
            }
            assert!(!armed(), "the window closes when the Return ends ({end})");
        }
    }

    #[test]
    fn the_next_job_cancels_a_waiting_return() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let now = Instant::now();
        let mut send = PendingSend::default();
        assert_eq!(send.cancel(None), None, "nothing to cancel");
        send.schedule(pending(&ESCAPES, now, now));
        assert_eq!(send.cancel(None), Some(Resolution::Cancelled));
        let (presses, mut paste) = presses();
        assert_eq!(send.resolve(Some(42), &mut paste, None), None);
        assert!(presses.borrow().is_empty(), "a cancelled Return never goes");
    }

    #[test]
    fn a_failed_return_reports_unsent() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let now = Instant::now();
        let mut send = PendingSend::default();
        send.schedule(pending(&ESCAPES, now, now));
        let mut paste = |_: &str, _| Err(eyre!("Return failed"));
        assert_eq!(
            send.resolve(Some(42), &mut paste, None),
            Some(Resolution::Failed)
        );
    }

    #[test]
    fn stopping_waits_out_the_window_then_sends() {
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let released = Instant::now() - RETURN_DELAY + Duration::from_millis(30);
        let mut send = PendingSend::default();
        send.schedule(pending(&ESCAPES, released, released));
        let (presses, mut paste) = presses();
        let started = Instant::now();
        assert_eq!(
            send.drain(|| Some(42), &mut paste, None),
            Some(Resolution::Sent)
        );
        assert!(started.elapsed() >= Duration::from_millis(25));
        assert_eq!(*presses.borrow(), [true]);
    }

    #[test]
    fn an_unsent_return_relabels_its_history_entry() {
        use crate::history::{HistoryDraft, HistoryKind, HistoryRetention, HistoryStore};
        static ESCAPES: AtomicU64 = AtomicU64::new(0);
        let directory =
            std::env::temp_dir().join(format!("hex-pending-return-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("history.json");
        let history = History::new(HistoryStore::open(
            path.clone(),
            HistoryRetention::Week,
            crate::history::now_ms(),
        ));
        let draft = || HistoryDraft {
            kind: HistoryKind::Send,
            raw_text: "a message".into(),
            final_text: "a message".into(),
            ocr_prompt: None,
            application: None,
            processing: None,
            audio_ms: 1_000,
            inference_ms: 100,
            total_ms: 200,
            recording: None,
            model: None,
        };
        let sent = history.record(draft()).unwrap();
        let unsent = history.record(draft()).unwrap();
        let now = Instant::now();
        let mut send = PendingSend::default();
        send.schedule(pending(&ESCAPES, now, now));
        send.recorded(unsent);
        send.cancel(Some(&history));
        history.flush();

        let kinds = |entries: Vec<crate::history::HistoryEntry>| {
            let mut kinds = entries
                .into_iter()
                .map(|entry| (entry.id, entry.kind))
                .collect::<Vec<_>>();
            kinds.sort_unstable_by_key(|(id, _)| *id);
            kinds
        };
        let expected = vec![
            (sent.unwrap(), HistoryKind::Send),
            (unsent.unwrap(), HistoryKind::Dictation),
        ];
        assert_eq!(kinds(history.recent(2)), expected);
        let reopened = HistoryStore::open(path, HistoryRetention::Week, crate::history::now_ms());
        assert_eq!(
            kinds(
                reopened
                    .recent(2, crate::history::now_ms())
                    .into_iter()
                    .cloned()
                    .collect()
            ),
            expected,
            "the flushed file holds the relabel"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }
}
