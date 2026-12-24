//! The capture collector: audio stays independent of transcription work.

use super::*;

/// The routing context to use once a capture stops: stop-time context is fresher (the browser tab
/// that changed, the terminal's directory), but a transient popup that took the front (Deadbolt's
/// card) must not replace the app the capture began on. Stop-time context is kept only when the
/// same app is still in front, or when the capture began with no app at all.
fn stopped_context(
    started: Option<scrawl_capture::capture::RouteContext>,
    stopped: Option<scrawl_capture::capture::RouteContext>,
) -> Option<scrawl_capture::capture::RouteContext> {
    let (Some(start), Some(stop)) = (&started, &stopped) else {
        return stopped.or(started);
    };
    let same_app = match (&start.front_bundle_id, &stop.front_bundle_id) {
        (Some(a), Some(b)) => a == b,
        (None, None) => start.app_pid.is_some() && start.app_pid == stop.app_pid,
        _ => false,
    };
    // A display capture that began with no app takes whatever stops; a window capture that began
    // without a front app still knows its window's app (`app_pid`), which decides as any app does.
    let no_app = start.front_bundle_id.is_none() && start.app_pid.is_none();
    if no_app || same_app { stopped } else { started }
}

/// One capture's audio thread: starts the engine, collects until the sink
/// closes, then, as sealed, stops the capture at once and queues it for the
/// finisher, or cancels it. If the engine cannot start, it removes the
/// bundle and settles the failure; dropping `chunks` closes the sink.
#[expect(clippy::too_many_arguments, reason = "one thread's whole context")]
pub(super) fn collect(
    engine: &dyn CaptureEngine,
    start: anyhow::Result<Start>,
    bundle: &Path,
    chunks: Receiver<CaptureAudio>,
    sealed: Receiver<Seal>,
    jobs: &SyncSender<FinishJob>,
    outcomes: &SharedOutcomes,
    input: &LiveInput,
    silent: bool,
    clip: bool,
    shift_start: bool,
    words_cancel: transcribe_cpp::CancelToken,
    hud_start: Option<SyncSender<bool>>,
) {
    let bundle = bundle.to_path_buf();
    let phone = start
        .as_ref()
        .is_ok_and(|start| matches!(&start.target, scrawl_capture::capture::Target::Phone { .. }));
    let remote_annotate = !clip && !phone && crate::app_settings::runtime_annotate_enabled();
    let cancel_bridge = bridge_cancel(&words_cancel);
    let capture = start.and_then(|start| {
        let t0 = CaptureInstant::from_nanos(start.t0_boot_ns);
        let started = engine.start(start);
        if let Some(probe) = &hud_start {
            let _ = probe.try_send(started.is_ok());
        }
        let capture = started?;
        if !clip && let Some(sink) = capture.input() {
            let mods = scrawl_capture::capture::held_modifiers();
            let shift = drawing::await_shift_on_attach(mods, shift_start);
            input.attach(&bundle, sink, t0, shift, outcomes);
        }
        Ok((capture, t0))
    });
    let (capture, t0) = match capture {
        Ok(started) => started,
        Err(error) => {
            let error = format!("{error:#}");
            tracing::error!(error, "could not start the capture");
            drop(chunks);
            remove_bundle(&bundle);
            lock(outcomes).settle(bundle, CaptureEnd::Failed(error));
            return;
        }
    };
    let mut timeline = if clip && !silent {
        Timeline::new_for_clip(t0, bundle.join("audio.wav"))
    } else {
        Timeline::new(t0, bundle.join("audio.wav"))
    };
    if !clip && !silent && !remote_annotate {
        timeline.roll_words(words_cancel);
    }
    // A Screenshots recording goes to its card, never the router.
    let routed = !lock(outcomes).is_clip(&bundle);
    let start_context = routed.then(|| capture.route_context()).flatten();
    let mut checked = Instant::now();
    loop {
        let chunk = match chunks.recv_timeout(SCREEN_CHECK) {
            Ok(chunk) => Some(chunk),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match chunk {
            Some(CaptureAudio::Samples {
                samples,
                sample_rate,
                captured_through,
            }) => timeline.push(&samples, sample_rate, captured_through),
            Some(CaptureAudio::Gap { from, through }) => timeline.gap(from, through),
            None => {}
        }
        // A screen source that gave up (the portal's picker cancelled) ends
        // the capture, as an engine that never started does: the listener's
        // next reap clears it, so dictation and the shortcut work again.
        if checked.elapsed() >= SCREEN_CHECK {
            checked = Instant::now();
            if let Some(error) = capture.failure() {
                tracing::error!(error, "the capture's screen source failed");
                input.detach(&bundle);
                drop(chunks);
                // Close and remove the partial audio before the bundle is removed.
                timeline.discard();
                capture.cancel();
                remove_bundle(&bundle);
                lock(outcomes).settle(bundle, CaptureEnd::Failed(error));
                return;
            }
        }
    }
    input.detach(&bundle);
    match sealed.recv() {
        Ok(Seal::Finish {
            through,
            closed,
            hud,
        }) => {
            // The screen stops now, not when the finisher gets to it.
            let mut capture = capture.stop();
            capture.set_transcriber(Arc::new(
                ChosenTranscriber::default()
                    .with_annotate(!clip && !phone, Arc::clone(&cancel_bridge.cancel)),
            ));
            let hud_finish = hud.and_then(hud::HudPendingEnd::finish);
            // Stop-time context (current tab, terminal directory) is fresher, but only for
            // the app the capture began on: a popup that took the front and closed again
            // doesn't become the capture's app. See `stopped_context`.
            let context = stopped_context(start_context, capture.route_context());
            // With no microphone there's no audio.wav of silence to keep or
            // transcribe.
            let audio = if silent {
                timeline.discard();
                None
            } else {
                let (audio, words) = timeline.finish_with_words(through, closed);
                if let Some(words) = words {
                    capture.set_transcriber(words);
                }
                Some(audio)
            };
            let (give_look, look) = mpsc::sync_channel(1);
            // Starts are refused while the queue is full, so it has room
            // unless Hex is stopping.
            let job = FinishJob {
                bundle: bundle.clone(),
                capture,
                audio,
                look,
                hud_finish,
            };
            match jobs.try_send(job) {
                Ok(()) => {
                    if let Some(look) = routed.then(|| context.and_then(routing::look)).flatten() {
                        let _ = give_look.send(look);
                    }
                    return;
                }
                Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => {
                    discard_finished(bundle, job, outcomes);
                    return;
                }
            }
        }
        Ok(Seal::Cancel { hud }) => {
            // Stop the HUD camera/effects/audio before the bundle is removed.
            timeline.discard();
            if let Some(hud) = hud {
                hud.cancel();
            }
            capture.cancel();
        }
        Err(_) => {
            // Close and remove the partial audio before the bundle is removed.
            timeline.discard();
            capture.cancel();
        }
    }
    lock(outcomes).settle(bundle, CaptureEnd::Cancelled);
}

/// A stopped capture that could not be queued for writing: cancel it, settle
/// a visible failure, and close any HUD Processing pill that owned it.
fn discard_finished(bundle: PathBuf, job: FinishJob, outcomes: &SharedOutcomes) {
    tracing::warn!("no room to write the capture; discarding it");
    job.capture.cancel();
    if let Some(hud_finish) = job.hud_finish {
        hud_finish.discard_camera();
    }
    lock(outcomes).settle(
        bundle.clone(),
        CaptureEnd::Failed("no room to write the capture".into()),
    );
    #[cfg(all(target_os = "macos", hex_capture))]
    if let Some(session_id) = crate::capture_host::hud::session_for_bundle(&bundle) {
        crate::screenshots::hud::delivery_finished(
            session_id,
            Err(
                crate::rune_ui::capture_capsule::hud::contract::HudError::new(
                    "finish_failed",
                    "Could not finish the recording",
                ),
            ),
        );
    }
}

/// Owns a capture's cancel bridge watcher. Dropping it stops and joins the
/// watcher thread without setting the remote cancel flag, so a finished
/// capture never leaks a 10 ms polling thread for its transcriber's lifetime.
struct CancelBridge {
    cancel: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for CancelBridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Bridges transcribe.cpp's cooperative cancellation into the shared flag
/// remote transcription reads; the watcher exits once the token cancels or
/// the returned bridge drops (including on `Finish`).
fn bridge_cancel(token: &transcribe_cpp::CancelToken) -> CancelBridge {
    let cancel = Arc::new(AtomicBool::new(token.is_cancelled()));
    let stop = Arc::new(AtomicBool::new(false));
    let weak = Arc::downgrade(&cancel);
    let stop_watch = Arc::clone(&stop);
    let token = token.clone();
    let thread = match thread::Builder::new()
        .name("capture-cancel".into())
        .spawn(move || {
            while !stop_watch.load(Ordering::Acquire) {
                if token.is_cancelled() {
                    if let Some(flag) = weak.upgrade() {
                        flag.store(true, Ordering::Release);
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }) {
        Ok(thread) => Some(thread),
        Err(error) => {
            tracing::warn!(%error, "could not start the capture cancel bridge");
            None
        }
    };
    CancelBridge {
        cancel,
        stop,
        thread,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scrawl_capture::capture::RouteContext;

    struct CancellingSealed(Arc<AtomicBool>);

    impl Sealed for CancellingSealed {
        fn cancel(self: Box<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }

        fn finish(self: Box<Self>, _: Option<RecordedAudio>) -> anyhow::Result<Written> {
            unreachable!("a discarded finish is never written")
        }
    }

    #[test]
    fn a_finish_that_cannot_be_queued_settles_failed_and_cancels_the_capture() {
        let outcomes = SharedOutcomes::default();
        let bundle = PathBuf::from("/tmp/unsendable-finish.scrawl");
        let (look, look_rx) = mpsc::sync_channel(1);
        drop(look);
        let cancelled = Arc::new(AtomicBool::new(false));
        let job = FinishJob {
            bundle: bundle.clone(),
            capture: Box::new(CancellingSealed(Arc::clone(&cancelled))),
            audio: None,
            look: look_rx,
            hud_finish: None,
        };
        discard_finished(bundle.clone(), job, &outcomes);
        assert!(cancelled.load(Ordering::SeqCst));
        let outcomes = lock(&outcomes);
        let last = outcomes.last.as_ref().expect("failed outcome settled");
        assert_eq!(last.bundle, bundle);
        assert_eq!(last.stage, Stage::Failed);
        assert_eq!(last.error.as_deref(), Some("no room to write the capture"));
    }

    fn context(front: Option<&str>, pid: Option<i32>) -> RouteContext {
        RouteContext {
            front_bundle_id: front.map(str::to_owned),
            captured_bundle_id: None,
            app_pid: pid,
        }
    }

    #[test]
    fn a_popup_that_took_the_front_and_closed_doesnt_replace_the_captures_app() {
        let runcode = context(Some("anomaly.opencode-rune"), Some(13));
        let deadbolt = context(Some("com.thoughtbot.deadbolt"), Some(30));
        // OpenCode began the capture; Deadbolt's card was in front when it stopped.
        assert_eq!(
            stopped_context(Some(runcode.clone()), Some(deadbolt.clone()))
                .unwrap()
                .front_bundle_id
                .as_deref(),
            Some("anomaly.opencode-rune")
        );
        // The same app still in front keeps the fresher stop-time tab and pid.
        let moved = context(Some("anomaly.opencode-rune"), Some(77));
        assert_eq!(
            stopped_context(Some(runcode.clone()), Some(moved))
                .unwrap()
                .app_pid,
            Some(77)
        );
        // A capture that began with no app takes whatever stops, and so does a missing side.
        assert_eq!(
            stopped_context(Some(context(None, None)), Some(deadbolt.clone()))
                .unwrap()
                .front_bundle_id
                .as_deref(),
            Some("com.thoughtbot.deadbolt")
        );
        assert_eq!(
            stopped_context(Some(runcode.clone()), None)
                .unwrap()
                .front_bundle_id
                .as_deref(),
            Some("anomaly.opencode-rune")
        );
        assert_eq!(
            stopped_context(None, Some(deadbolt.clone()))
                .unwrap()
                .app_pid,
            Some(30)
        );
        assert!(stopped_context(None, None).is_none());
        // Two window captures of the same window compare by pid.
        assert_eq!(
            stopped_context(Some(context(None, Some(10))), Some(context(None, Some(10))))
                .unwrap()
                .app_pid,
            Some(10)
        );
        assert_eq!(
            stopped_context(Some(context(None, Some(10))), Some(context(None, Some(11))))
                .unwrap()
                .app_pid,
            Some(10)
        );
    }
}
