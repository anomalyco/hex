//! The listener's foreground context: the monitor's latest snapshot and the
//! background page refresh a capture asks for once it is real. Finishing uses
//! whatever context is already cached without blocking on `osascript`.

use color_eyre::Result;

use crate::continuation::InputActivity;
use crate::desktop::events::{EventLog, VoiceEvent, now_ms};
use crate::dictation::caret_text::CaretTextRead;
use crate::dictation::context::{CaptureRefresh, ContextMonitor, ContextSnapshot};
use crate::dictation::screen_vocabulary::ScreenVocabulary;

pub(super) struct ContextWatch {
    monitor: ContextMonitor,
    snapshot: ContextSnapshot,
    activity: InputActivity,
    /// The one refresh this capture owes, if any.
    capture: CaptureRefresh,
    /// Labs › Words on screen's one read, for this capture.
    screen: ScreenVocabulary,
    /// Labs › Rewrite reads nearby text's one read, for this capture.
    caret: CaretTextRead,
    /// Labs › Each shortcut picks a mode: the mode the shortcut that started
    /// this capture names, set only on the snapshot it finishes with.
    mode: Option<String>,
}

impl ContextWatch {
    pub(super) fn start(activity: InputActivity) -> Self {
        Self::with_monitor(ContextMonitor::start(), activity)
    }

    fn with_monitor(monitor: ContextMonitor, activity: InputActivity) -> Self {
        Self {
            monitor,
            snapshot: ContextSnapshot::default(),
            activity,
            capture: CaptureRefresh::default(),
            screen: ScreenVocabulary::default(),
            caret: CaretTextRead::default(),
            mode: None,
        }
    }

    /// Drains every published context into the loop's own snapshot.
    pub(super) fn drain(&mut self, events: &mut EventLog) -> Result<()> {
        while let Ok(next) = self.monitor.updates.try_recv() {
            self.apply(next, events)?;
        }
        Ok(())
    }

    fn apply(&mut self, next: ContextSnapshot, events: &mut EventLog) -> Result<()> {
        if self.snapshot != next {
            self.activity.invalidate();
        }
        let switched_app = self.snapshot.application != next.application;
        self.snapshot = next;
        crate::dictation::vocabulary::focus(&self.snapshot);
        if switched_app {
            events.emit(&VoiceEvent::Context {
                timestamp_ms: now_ms(),
                application: self.snapshot.application.clone(),
            })?;
        }
        Ok(())
    }

    /// A shortcut's press started a capture. It may still be a provisional
    /// press a chord discards, so nothing reads the page or the screen yet.
    /// `mode` is Labs › Each shortcut picks a mode's pick for this press.
    pub(super) fn begin(&mut self, mode: Option<String>) {
        self.screen.cancel();
        self.caret.cancel();
        self.capture.begin();
        self.mode = mode;
    }

    /// The capture became real: a control start (no hold to judge), a hold
    /// past its threshold, or a released microphone finally opening. Ask for
    /// its page and its screen's vocabulary now, once per capture, and never
    /// for an intend without a pending capture.
    pub(super) fn intend(&mut self) {
        let pending = self.capture.pending();
        self.screen.start(pending);
        self.caret.start(pending);
        let monitor = &self.monitor;
        self.capture.intend(|| monitor.request_refresh());
    }

    /// The capture ended without transcribing: no finish asks for its page,
    /// and a late screen vocabulary read is discarded.
    pub(super) fn cancel(&mut self) {
        self.screen.cancel();
        self.caret.cancel();
        self.capture.cancel();
        self.mode = None;
    }

    /// The foreground context to use for this press's active mode vocabulary
    /// when a Console capture pins its hotwords. Screen terms and caret text
    /// are not part of this start-time context.
    pub(super) fn hotword_context(&self, mode: Option<String>) -> ContextSnapshot {
        let mut context = self.snapshot.clone();
        context.mode = mode;
        context.screen_terms.clear();
        context.caret_text = None;
        context.transcription_model = None;
        context.heard_language = None;
        context.input_revision = None;
        context
    }

    /// The context to hand a finished capture: drains any published update and
    /// returns the cached context immediately (`0 ms` block on key-up) so a
    /// slow browser AppleScript lookup never stalls pasting.
    pub(super) fn finish(&mut self, events: &mut EventLog) -> Result<ContextSnapshot> {
        let mut snapshot = self.finish_snapshot(events)?;
        snapshot.mode = self.mode.take();
        let terms = self.screen.take();
        if !terms.is_empty() {
            snapshot.screen_terms = terms;
        }
        if let Some(caret) = self.caret.take() {
            snapshot.caret_text = Some(caret);
        }
        Ok(snapshot)
    }

    fn finish_snapshot(&mut self, events: &mut EventLog) -> Result<ContextSnapshot> {
        let monitor = &self.monitor;
        let _ = self.capture.finish(|| monitor.request_refresh());
        self.drain(events)?;
        Ok(self.snapshot.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use url::Url;

    fn test_events(tag: &str) -> (EventLog, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "hex-context-watch-{tag}-{}-{}.ndjson",
            std::process::id(),
            now_ms()
        ));
        (EventLog::create(&path).unwrap(), path)
    }

    #[test]
    fn finish_returns_cached_browser_context_immediately_when_refresh_blocks() {
        let (mut events, path) = test_events("slow-refresh");
        let reads = Arc::new(AtomicUsize::new(0));
        let worker_reads = reads.clone();
        let (started_slow_tx, started_slow_rx) = mpsc::sync_channel(1);
        let (unblock_tx, unblock_rx) = mpsc::sync_channel::<()>(1);

        let monitor = ContextMonitor::scripted_for_test(
            "Brave Browser",
            42,
            move || {
                let n = worker_reads.fetch_add(1, Ordering::SeqCst) + 1;
                if n == 1 {
                    Some(Url::parse("https://docs.example.com/cached").unwrap())
                } else {
                    let _ = started_slow_tx.send(());
                    let _ = unblock_rx.recv_timeout(Duration::from_secs(5));
                    Some(Url::parse("https://docs.example.com/refreshed").unwrap())
                }
            },
            Duration::from_secs(60),
        );

        let mut watch = ContextWatch::with_monitor(monitor, InputActivity::default());
        // Wait for the initial cached browser page to publish once.
        let deadline = Instant::now() + Duration::from_secs(2);
        while watch.snapshot.browser_url.is_none() {
            assert!(
                Instant::now() < deadline,
                "initial browser snapshot never arrived"
            );
            watch.drain(&mut events).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            watch.snapshot.browser_url.as_ref().map(Url::as_str),
            Some("https://docs.example.com/cached")
        );

        // Begin a dictation and trigger its refresh, which blocks in osascript.
        watch.begin(None);
        watch.intend();
        started_slow_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("refresh worker entered slow browser lookup");

        // Key-up must return the cached context immediately without waiting on
        // the stalled browser lookup (previously blocked up to 1,000 ms and
        // stripped browser_url).
        let finish_started = Instant::now();
        let snapshot = watch.finish(&mut events).unwrap();
        let finish_elapsed = finish_started.elapsed();
        assert!(
            finish_elapsed < Duration::from_millis(50),
            "finish blocked for {finish_elapsed:?}"
        );
        assert_eq!(snapshot.application.as_deref(), Some("Brave Browser"));
        assert_eq!(
            snapshot.browser_url.as_ref().map(Url::as_str),
            Some("https://docs.example.com/cached")
        );

        // Once the slow lookup finishes later in the background, draining picks
        // up the refreshed page for subsequent dictations.
        let _ = unblock_tx.send(());
        let deadline = Instant::now() + Duration::from_secs(2);
        while watch.snapshot.browser_url.as_ref().map(Url::as_str)
            != Some("https://docs.example.com/refreshed")
        {
            assert!(Instant::now() < deadline, "background refresh never landed");
            watch.drain(&mut events).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        drop(watch);
        drop(events);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn finish_uses_refreshed_browser_context_when_already_delivered() {
        let (mut events, path) = test_events("ready-refresh");
        let reads = Arc::new(AtomicUsize::new(0));
        let worker_reads = reads.clone();
        let (refresh_done_tx, refresh_done_rx) = mpsc::sync_channel(1);

        let monitor = ContextMonitor::scripted_for_test(
            "Safari",
            77,
            move || {
                let n = worker_reads.fetch_add(1, Ordering::SeqCst) + 1;
                let url = Url::parse(&format!("https://example.com/tab-{n}")).unwrap();
                if n == 2 {
                    let _ = refresh_done_tx.send(());
                }
                Some(url)
            },
            Duration::from_secs(60),
        );

        let mut watch = ContextWatch::with_monitor(monitor, InputActivity::default());
        let deadline = Instant::now() + Duration::from_secs(2);
        while watch.snapshot.browser_url.is_none() {
            assert!(Instant::now() < deadline);
            watch.drain(&mut events).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        watch.begin(None);
        watch.intend();
        refresh_done_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !watch.monitor.refreshed_since(1) {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }

        let snapshot = watch.finish(&mut events).unwrap();
        assert_eq!(
            snapshot.browser_url.as_ref().map(Url::as_str),
            Some("https://example.com/tab-2")
        );
        assert_eq!(reads.load(Ordering::SeqCst), 2);

        drop(watch);
        drop(events);
        let _ = std::fs::remove_file(path);
    }
}
