//! The `capture-finish` thread's handoff for Screenshots recordings and
//! legacy capsule settlement.
//!
//! Recordings stay in `Stage::Writing` until their delivery presents a card
//! or editor (or finishes without one), then settle once with the real
//! outcome. v15 HUD takes use the same completion to close their Processing
//! pill as soon as the UI appears.

#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, SyncSender};
#[cfg(target_os = "macos")]
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::outcomes::{CaptureEnd, SharedOutcomes, lock};
#[cfg(target_os = "macos")]
use super::paste_source;
#[cfg(not(target_os = "macos"))]
use super::portable_delivery;
use super::{CaptureRoute, FinishJob, Written, copy_bundle, restrict_bundle, routing};
use super::{hud, session_for_bundle, staging};

/// Delivery completion callback: run once with the delivery result when a
/// recording's card or editor is presented, or with an error on failure.
#[cfg(target_os = "macos")]
pub(crate) type ClipPresented = Box<dyn FnOnce(Result<(), String>) + Send>;

/// One written Screenshots recording handed to the delivery worker.
#[cfg(target_os = "macos")]
pub(crate) struct ClipHandoff {
    pub(crate) bundle: PathBuf,
    /// The v15 HUD session that started this take, when there is one.
    pub(crate) hud_session: Option<u64>,
    /// Transcription still running after the bundle was published.
    pub(crate) deferred_transcript: Option<scrawl_capture::pipeline::DeferredTranscript>,
    /// Called exactly once when delivery presents its card or editor, or
    /// finishes without one. An RAII guard on the delivery side ensures the
    /// callback fires on every exit path, with an error when delivery failed.
    pub(crate) on_presented: Option<ClipPresented>,
}

/// Tells the v15 recording HUD that post-stop delivery for `hud_session`
/// finished, hiding its Processing pill. A failure also surfaces through
/// the HUD delivery error path; stale session ids are ignored by the
/// controller.
#[cfg(all(target_os = "macos", hex_capture))]
fn notify_hud_delivery(
    hud_session: Option<u64>,
    result: Result<(), String>,
    code: &'static str,
    message: &'static str,
) {
    let Some(session_id) = hud_session else {
        return;
    };
    let result = result.map_err(|_error| {
        crate::rune_ui::capture_capsule::hud::contract::HudError::new(code, message)
    });
    crate::screenshots::hud::delivery_finished(session_id, result);
}

#[cfg(not(all(target_os = "macos", hex_capture)))]
fn notify_hud_delivery(
    _hud_session: Option<u64>,
    _result: Result<(), String>,
    _code: &'static str,
    _message: &'static str,
) {
}

/// The `capture-finish` thread: writes stopped captures in order, one at a
/// time, copies each to the clipboard, settles each outcome, and hands
/// written ones to the `capture-route` thread.
pub(super) fn finish_captures(
    jobs: Receiver<FinishJob>,
    outcomes: SharedOutcomes,
    route_jobs: &Mutex<Option<SyncSender<routing::Job>>>,
) {
    for FinishJob {
        bundle,
        capture,
        audio,
        look,
        hud_finish,
    } in jobs
    {
        let finished = capture.finish(audio);
        let look = look.recv().ok();
        restrict_bundle(&bundle);
        let clip = lock(&outcomes).is_clip(&bundle);
        let hud_session = session_for_bundle(&bundle);
        match finished {
            Ok(mut written) if clip => {
                if let Some(hud_finish) = hud_finish
                    && let Err(failure) = hud::finish_recording_effects(&bundle, hud_finish)
                {
                    tracing::error!(
                        code = failure.code,
                        detail = failure.message,
                        "could not finish recording effects"
                    );
                    crate::rune_ui::live_text::show_notice(
                        crate::desktop::i18n::tr("Could not finish the recording").to_owned(),
                        Duration::from_millis(950),
                    );
                    crate::feedback::play(crate::feedback::Tone::Error);
                    notify_hud_delivery(
                        hud_session,
                        Err(failure.message.to_owned()),
                        "finish_failed",
                        "Could not finish the recording",
                    );
                    staging::after_delivery(&bundle);
                    lock(&outcomes).settle(bundle, CaptureEnd::Failed(failure.message.into()));
                    continue;
                }
                tracing::info!(bundle = %bundle.display(), words = written.words, "recording finished");
                let deferred_transcript = written.deferred_transcript.take();
                #[cfg(target_os = "macos")]
                {
                    if let Some(written_hook) = CLIP_WRITTEN.get() {
                        let completion = clip_completion(
                            Arc::clone(&outcomes),
                            bundle.clone(),
                            hud_session,
                            written,
                        );
                        written_hook(ClipHandoff {
                            bundle,
                            hud_session,
                            deferred_transcript,
                            on_presented: Some(completion),
                        });
                    } else {
                        if let Some(deferred) = deferred_transcript {
                            let transcript = deferred.wait();
                            adopt_transcript(&mut written, &transcript);
                        }
                        let completion =
                            clip_completion(Arc::clone(&outcomes), bundle, hud_session, written);
                        completion(Ok(()));
                    }
                }
                #[cfg(not(target_os = "macos"))]
                {
                    if let Some(deferred) = deferred_transcript {
                        let transcript = deferred.wait();
                        adopt_transcript(&mut written, &transcript);
                    }
                    lock(&outcomes).settle(
                        bundle.clone(),
                        CaptureEnd::Written {
                            audio: written,
                            copy_error: None,
                            route: None,
                        },
                    );
                    portable_delivery::written(bundle);
                }
            }
            Ok(written) => {
                tracing::info!(
                    bundle = %bundle.display(),
                    words = written.words,
                    gaps = written.gaps,
                    missing_transcript = written.missing_transcript.as_deref(),
                    "capture finished"
                );
                let copy_error = copy_bundle(&bundle).err().map(|error| format!("{error:#}"));
                // Routing exists only while Annotate is on; if it was
                // turned off while this capture finished, leave it unrouted
                // rather than starting or waking a router.
                let jobs = route_jobs
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                let annotate_on = jobs.is_some();
                let routed = look.is_some() && annotate_on;
                let route = routed.then(CaptureRoute::looking);
                #[cfg(target_os = "macos")]
                if annotate_on
                    && let Err(error) = paste_source::mark_ready(&bundle, crate::history::now_ms())
                {
                    tracing::warn!(%error, "capture written without Paste Last provenance");
                }
                lock(&outcomes).settle(
                    bundle.clone(),
                    CaptureEnd::Written {
                        audio: written,
                        copy_error,
                        route,
                    },
                );
                if let (Some(look), Some(jobs)) = (look, jobs) {
                    let job = routing::Job::Written {
                        bundle: bundle.clone(),
                        look,
                    };
                    if !routing::send(&jobs, job) {
                        lock(&outcomes).routed(&bundle, routing::unrouted());
                    }
                }
            }
            Err(error) => {
                if let Some(hud_finish) = hud_finish {
                    hud_finish.discard_camera();
                }
                let error = format!("{error:#}");
                tracing::error!(error, "capture failed");
                notify_hud_delivery(
                    hud_session,
                    Err(error.clone()),
                    "finish_failed",
                    "Could not finish the recording",
                );
                staging::after_delivery(&bundle);
                lock(&outcomes).settle(bundle, CaptureEnd::Failed(error));
            }
        }
    }
}

/// Folds a clip's deferred transcript into its written outcome once it lands.
fn adopt_transcript(written: &mut Written, transcript: &scrawl_capture::model::TranscriptData) {
    written.words = scrawl_capture::transcribe::word_count(transcript);
    written.transcript_pending = false;
    written.missing_transcript = transcript
        .missing
        .as_ref()
        .map(|missing| missing.reason.clone());
}

/// Completes one clip handoff: closes its HUD Processing pill and settles
/// the capture outcome with the delivered result or error.
#[cfg(target_os = "macos")]
fn clip_completion(
    outcomes: SharedOutcomes,
    bundle: PathBuf,
    hud_session: Option<u64>,
    written: Written,
) -> ClipPresented {
    Box::new(move |result: Result<(), String>| {
        notify_hud_delivery(
            hud_session,
            result.clone(),
            "delivery_failed",
            "Could not save the recording",
        );
        let end = match result {
            Ok(()) => CaptureEnd::Written {
                audio: written,
                copy_error: None,
                route: None,
            },
            Err(error) => CaptureEnd::Failed(error),
        };
        lock(&outcomes).settle(bundle, end);
    })
}

/// Who learns of each written Screenshots recording, on the
/// `capture-finish` thread: it must only hand the bundle on.
#[cfg(target_os = "macos")]
static CLIP_WRITTEN: OnceLock<fn(ClipHandoff)> = OnceLock::new();

/// Sends each written Screenshots recording to `written`; the first caller
/// wins.
#[cfg(target_os = "macos")]
pub fn on_clip_written(written: fn(ClipHandoff)) {
    let _ = CLIP_WRITTEN.set(written);
}

#[cfg(test)]
mod tests {
    use super::*;
    use scrawl_capture::model::{MissingTranscript, TranscriptData, WordTiming};

    fn pending_written() -> Written {
        Written {
            words: 0,
            gaps: 1,
            audio_stopped_at_ms: Some(250),
            missing_transcript: None,
            transcript_pending: true,
            deferred_transcript: None,
        }
    }

    #[test]
    fn a_deferred_transcript_replaces_pending_words_and_clears_the_pending_marker() {
        let mut written = pending_written();
        let transcript = TranscriptData {
            words: vec![
                WordTiming {
                    t0: 0,
                    t1: 10,
                    text: "quiet".into(),
                },
                WordTiming {
                    t0: 10,
                    t1: 20,
                    text: "words".into(),
                },
            ],
            ..TranscriptData::default()
        };
        adopt_transcript(&mut written, &transcript);
        assert_eq!(written.words, 2);
        assert!(!written.transcript_pending);
        assert_eq!(written.missing_transcript, None);
        assert_eq!(written.gaps, 1);
        assert_eq!(written.audio_stopped_at_ms, Some(250));
    }

    #[test]
    fn a_deferred_transcript_reports_its_missing_model_reason() {
        let mut written = pending_written();
        let transcript = TranscriptData {
            missing: Some(MissingTranscript {
                reason: "speech model unavailable".into(),
                retry: true,
            }),
            ..TranscriptData::default()
        };
        adopt_transcript(&mut written, &transcript);
        assert_eq!(written.words, 0);
        assert!(!written.transcript_pending);
        assert_eq!(
            written.missing_transcript.as_deref(),
            Some("speech model unavailable")
        );
    }

    #[cfg(not(windows))]
    struct FailingCapture;

    #[cfg(not(windows))]
    impl super::super::Sealed for FailingCapture {
        fn cancel(self: Box<Self>) {}

        fn finish(
            self: Box<Self>,
            _audio: Option<scrawl_capture::audio::RecordedAudio>,
        ) -> anyhow::Result<Written> {
            Err(anyhow::anyhow!("finish failed"))
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn a_failed_finish_refreshes_its_staging_recovery_window() {
        use std::sync::mpsc;
        use std::time::SystemTime;

        use super::super::outcomes::{Feed, Outcomes};

        static TEST_FEED: Feed = Feed::new();
        let root = std::env::temp_dir().join(format!(
            "hex-delivery-staging-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        let staging = root.join(".clip-staging");
        let bundle = staging.join("failed-bundle");
        std::fs::create_dir_all(&bundle).unwrap();
        let old = SystemTime::now() - crate::capture_host::staging::RECOVERY_WINDOW * 2;
        std::fs::File::open(&bundle)
            .unwrap()
            .set_modified(old)
            .unwrap();

        let outcomes = std::sync::Arc::new(Mutex::new(Outcomes::on(&TEST_FEED)));
        let (look_tx, look) = mpsc::channel();
        drop(look_tx);
        let (jobs_tx, jobs) = mpsc::sync_channel(1);
        jobs_tx
            .send(super::super::FinishJob {
                bundle: bundle.clone(),
                capture: Box::new(FailingCapture),
                audio: None,
                look,
                hud_finish: None,
            })
            .unwrap();
        drop(jobs_tx);
        let route_jobs = Mutex::new(None);

        finish_captures(jobs, std::sync::Arc::clone(&outcomes), &route_jobs);

        let modified = std::fs::metadata(&bundle).unwrap().modified().unwrap();
        assert!(
            modified > old + crate::capture_host::staging::RECOVERY_WINDOW,
            "a failed finish must restart the staging bundle's recovery window"
        );
        let settled = lock(&outcomes).last.clone().expect("settled outcome");
        assert_eq!(settled.error.as_deref(), Some("finish failed"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
