//! Shortcut and control transitions for dictation. Capture boundaries belong to the audio owner.
use super::*;
use crate::dictation::cancel::CancelOutcome;
use crate::dictation::context::ContextSnapshot;

/// Brings the HUD and the Caps Lock light up with the press, then starts the
/// capture. `start` waits until the microphone delivers audio through the
/// press, which is its input latency plus up to a buffer (about 30 to 60 ms
/// on common microphones, up to its 100 ms bound), and nothing they show
/// depends on that. A start the microphone refuses takes them back down.
fn start_with_hud(
    indicator: DictationSink<'_>,
    start: impl FnOnce() -> Result<bool>,
) -> Result<bool> {
    indicator.send(DictationIndicatorEvent::Started);
    let accepted = start()?;
    if !accepted {
        indicator.send(DictationIndicatorEvent::Discarded);
    }
    Ok(accepted)
}

fn remote_for_hotkey(
    narration: bool,
    remote: impl FnOnce() -> Option<crate::transcription::remote::RemoteCapture>,
) -> Option<crate::transcription::remote::RemoteCapture> {
    // Screenshot narration is an Annotate path, never a Console path. Decide
    // before opening the audio stream or any attachment worker.
    if narration {
        return None;
    }
    remote()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn handle_hotkey_action(
    action: HotkeyAction,
    raw: bool,
    print: Option<PrintReply>,
    // Labs › Each shortcut picks a mode: the mode the shortcut that started
    // this capture names, if any.
    picked_mode: Option<String>,
    action_at: CaptureInstant,
    dictation: &DictationAudio,
    worker: &DictationWorker,
    context: &mut ContextWatch,
    device: &str,
    events: &mut EventLog,
    indicator: DictationSink<'_>,
    release: &mut Release,
) -> Result<bool> {
    match action {
        HotkeyAction::Start => {
            // One editor snapshot chooses both narration and the backend. Do
            // not let a later editor change route this capture to Console.
            let narration = crate::screenshots::narration::started();
            let hotword_mode = picked_mode.clone();
            let remote = remote_for_hotkey(narration, || {
                let hotword_context = context.hotword_context(hotword_mode);
                crate::transcription::remote::RemoteCapture::start_current_with_context(
                    &hotword_context,
                )
            });
            dictation.set_hotkey_remote(remote.is_some());
            let ocr =
                crate::dictation::ocr_capture::OcrCapture::start_for_capture(remote.is_some());
            let accepted = start_with_hud(indicator, || dictation.start(action_at));
            if !matches!(accepted, Ok(true)) {
                crate::screenshots::narration::ended();
                return accepted;
            }
            // A new user start replaces the previous unfinished user dictation
            // while Labs › Replace and recover dictations is on, rather than
            // letting two segments transcribe and paste. A previous delivery
            // already in flight reports TooLate and is left alone.
            if crate::labs::dictation_recovery() {
                let replaced = worker.cancel_latest();
                if replaced != CancelOutcome::Nothing {
                    tracing::info!(?replaced, "replaced the previous dictation");
                }
            }
            worker.begin_hotkey(remote, ocr);
            // This capture remembers the press it started from. The latch
            // clears once the stream is back, but this capture still owes
            // the tone its cold press deferred.
            release.begin();
            // Labs › Return to app: this paste goes back to the app in front
            // now, even if another one comes forward while the person talks.
            worker.remember_return_to_app();
            // Labs › Clean up what I say: the tagger's model downloads if
            // it is missing, and loads, while the person talks.
            crate::dictation::cleanup::prepare();
            crate::voice_remote::prepare();
            // Labs › YOLO mode: a shortcut started this capture
            // unless a `hex dictation` command says otherwise below.
            worker.set_started_by_shortcut(true);
            // The press started a capture, but it may still be provisional:
            // no page is read until the capture is held past its threshold.
            context.begin(picked_mode);
            // The tone confirms the press at once; a chord or short tap
            // retracts it. A released microphone confirms only once it
            // delivers audio, and its output opens only then: opening a slow
            // (Bluetooth) output while the microphone starts held back the
            // microphone's first audio (#3127).
            if !release.press {
                feedback::play_provisional_start();
            }
            worker.prepare_paste();
            events.dictation(DictationPhase::Started, "")?;
            emit_state(events, true, device)
        }
        HotkeyAction::Finish | HotkeyAction::FinishNow => {
            // The capture's own page, or none rather than the last
            // dictation's.
            let context = context.finish(events)?;
            finish_hotkey_dictation(
                action_at,
                dictation,
                worker,
                &context,
                device,
                events,
                indicator,
                release.capture,
                print,
                raw,
                None,
                // Labs › Stop immediately in Toggle mode: Toggle's stopping
                // press keeps no release tail.
                if action == HotkeyAction::FinishNow {
                    FinishTail::Immediate
                } else {
                    FinishTail::After(POST_RELEASE_TAIL)
                },
            )
            .map(drop)
        }
        HotkeyAction::Discard(_) | HotkeyAction::Cancel | HotkeyAction::CancelShortcut => {
            // The retry target must be read before the pin is dropped.
            let retry = worker.retry_target();
            worker.cancel_hotkey();
            context.cancel();
            feedback::retract_start();
            #[cfg(hex_capture)]
            crate::screenshots::narration::ended();
            if action == HotkeyAction::CancelShortcut {
                feedback::play(Tone::Cancel);
            }
            let target = if print.is_some() {
                if raw {
                    TranscriptionTarget::RawPrint
                } else {
                    TranscriptionTarget::Print
                }
            } else if raw {
                TranscriptionTarget::RawPaste
            } else {
                TranscriptionTarget::Paste
            };
            end_capture(
                if matches!(action, HotkeyAction::Cancel | HotkeyAction::CancelShortcut) {
                    CaptureEnd::Cancelled
                } else {
                    CaptureEnd::Discarded(action.discard_cause())
                },
                dictation,
                worker,
                action_at,
                target,
                retry,
                device,
                events,
                indicator,
            )
        }
        // Labs › Model switch shortcut. It records nothing, and the chord's
        // modifier press may have started a provisional capture, which is
        // withdrawn as Paste Last's is. A capture already under way keeps its
        // model: the shortcut is ignored until it ends.
        HotkeyAction::ModelSwitch => {
            if crate::audio::recording_environment::intentional_recording_active() {
                tracing::info!("the model switch shortcut was ignored while a capture records");
            } else {
                context.cancel();
                feedback::retract_start();
                dictation.cancel()?;
                // The runtime owns model preparation, so the press only asks
                // it for the swap.
                crate::transcription::other_model::request();
            }
            emit_engine_state(events, false, worker, device)
        }
        HotkeyAction::Meeting => {
            // The meeting chord's modifier press may have started a provisional
            // capture, withdrawn as Paste Last's is.
            context.cancel();
            feedback::retract_start();
            dictation.cancel()?;
            crate::meeting::toggle_from_shortcut();
            emit_engine_state(events, false, worker, device)
        }
        HotkeyAction::PasteLast => {
            // The paste chord's modifier press started a provisional capture.
            context.cancel();
            feedback::retract_start();
            dictation.cancel()?;
            if let Err(error) = worker.paste_last() {
                feedback::play(Tone::Error);
                events.dictation(DictationPhase::Failed(error.into()), "")?;
            }
            emit_engine_state(events, false, worker, device)
        }
    }?;
    Ok(true)
}

/// Ends a shortcut dictation at `action_at` and hands it to transcription.
#[allow(clippy::too_many_arguments)]
pub(super) fn finish_hotkey_dictation(
    action_at: CaptureInstant,
    dictation: &DictationAudio,
    worker: &DictationWorker,
    context: &ContextSnapshot,
    device: &str,
    events: &mut EventLog,
    indicator: DictationSink<'_>,
    pressed_cold: bool,
    print: Option<PrintReply>,
    raw: bool,
    stop_phrase: Option<String>,
    tail: FinishTail,
) -> Result<FinishResult> {
    if dictation.become_intentional(action_at)? && pressed_cold {
        feedback::play(Tone::DictationStart);
    }
    worker.begin_finish();
    // A dictation over a screenshot lands its words there, never pasted; a
    // printing capture stops that shot's editor waiting instead.
    #[cfg(hex_capture)]
    let print = print
        .inspect(|_| crate::screenshots::narration::ended())
        .or_else(crate::screenshots::narration::claim);
    // A discarded or silent clip never reaches transcription, so its waiter
    // still hears from it.
    let unanswered = print.clone();
    let outcome = match print {
        None => finish_dictation(
            dictation,
            action_at,
            tail,
            worker,
            if raw {
                TranscriptionTarget::RawPaste
            } else {
                TranscriptionTarget::Paste
            },
            context,
            device,
            events,
            indicator,
            stop_phrase,
        ),
        Some(print) => {
            let retain_diagnostics = !print.is_translation();
            finish_dictation_with(
                dictation,
                action_at,
                tail,
                retain_diagnostics,
                worker.remote_pinned(),
                // Narration lands on its screenshot either way, never pasted.
                |clip, _| worker.transcribe_printed(clip, print, raw, context.clone(), stop_phrase),
                device,
                events,
                indicator,
            )
        }
    };
    let finished = match outcome {
        Ok(finished) => finished,
        Err(error) => {
            worker.end_finish();
            return Err(error);
        }
    };
    if !matches!(finished, FinishResult::Submitted) {
        worker.end_finish();
    }
    if matches!(finished, FinishResult::Discarded) {
        feedback::retract_start();
    }
    // A discarded or silent clip submitted no job: say so instead of leaving
    // the printing command to its cap.
    if matches!(finished, FinishResult::Discarded | FinishResult::Silent)
        && let Some(print) = unanswered
    {
        print.send(crate::control::PrintedTranscript::NoSpeech);
    }
    emit_engine_state(events, false, worker, device)?;
    Ok(finished)
}

/// A control start has no press to judge, so its capture counts as
/// intentional from its first sample: the recording environment starts and
/// the live stream opens now. `tone_owed` plays the start tone for a capture
/// that's already open; one still opening the microphone plays it on
/// `ReadyIntentional`.
pub(super) fn make_control_capture_intentional(
    input: &DictationAudio,
    tone_owed: bool,
) -> Result<()> {
    if input.mark_intentional()? && tone_owed {
        feedback::play(Tone::DictationStart);
    }
    Ok(())
}

/// The reply to a control `stop`: only a submitted clip transcribes.
pub(super) fn finish_reply(finished: Option<FinishResult>, submitted: &str) -> ControlReply {
    match finished {
        Some(FinishResult::Submitted) => ControlReply::done(submitted),
        Some(FinishResult::Discarded) | None => ControlReply::error(
            "discarded",
            "too short, discarded: no audio was recorded yet (the microphone may still have \
             been opening)",
        ),
        Some(FinishResult::Silent) => ControlReply::error(
            "discarded",
            "the recording was silent, discarded; nothing to transcribe",
        ),
        Some(FinishResult::Rejected(error)) => {
            ControlReply::error("failed", format!("couldn't transcribe it: {error}"))
        }
    }
}

/// `hex dictation`: a start locks the shortcut machine as a double tap
/// does, so the next press or `stop` finishes it. A printing start keeps the
/// command's reply here until that recording ends, however it ends.
#[allow(clippy::too_many_arguments)]
pub(super) fn control_dictation(
    action: CaptureAction,
    print: Option<PrintReply>,
    raw: bool,
    microphone: Option<String>,
    other_recording: bool,
    suspended: bool,
    hotkeys: &mut Hotkeys,
    input: &DictationAudio,
    worker: &DictationWorker,
    context: &mut ContextWatch,
    events: &mut EventLog,
    indicator: DictationSink<'_>,
    release: &mut Release,
) -> Result<ControlReply> {
    let recording = hotkeys.any_recording();
    let mut device = input.device_name();
    let start = match action {
        CaptureAction::Start => true,
        CaptureAction::Stop => false,
        CaptureAction::Toggle => !recording,
        CaptureAction::Cancel if recording => {
            hotkeys.cancel_capture();
            hotkeys.suspend_recording();
            handle_hotkey_action(
                HotkeyAction::CancelShortcut,
                false,
                None,
                None,
                input.captured_through(),
                input,
                worker,
                context,
                &device,
                events,
                indicator,
                release,
            )?;
            return Ok(ControlReply::done("Cancelled the recording"));
        }
        CaptureAction::Cancel => {
            if !crate::labs::dictation_recovery() {
                return Ok(ControlReply::unchanged("Dictation isn't recording"));
            }
            return Ok(match worker.cancel_latest() {
                CancelOutcome::Cancelled => ControlReply::done("Cancelled the dictation"),
                CancelOutcome::TooLate => {
                    ControlReply::unchanged("That dictation already finished")
                }
                CancelOutcome::Nothing => ControlReply::unchanged("Dictation isn't recording"),
            });
        }
    };
    Ok(match start {
        true if recording && print.is_some() => ControlReply::error(
            "busy",
            "a dictation is already recording; finish it before starting a print-only one",
        ),
        true if recording => ControlReply::unchanged("Dictation is already recording"),
        true => {
            // A reply still held belongs to a recording that already ended;
            // it must never answer this one.
            hotkeys.fail_print("its recording already ended");
            if let Some(refusal) = capture_refusal(other_recording, suspended) {
                return Ok(refusal);
            }
            let pinned = microphone.is_some();
            if let Some(microphone) = microphone {
                match input.pin_microphone(Some(microphone.clone()))? {
                    None => {
                        return Ok(ControlReply::error(
                            "busy",
                            "the microphone is in use; try again once it is free",
                        ));
                    }
                    // A stream on another device closed for this capture,
                    // so it starts as a press on a released microphone does.
                    Some(cold) => release.press |= cold,
                }
                device = microphone;
            }
            if !hotkeys.dictation.lock() {
                if pinned {
                    input.pin_microphone(None)?;
                }
                return Ok(ControlReply::error(
                    "busy",
                    "the dictation shortcut is held; release it and try again",
                ));
            }
            hotkeys.begin_capture(Shortcut::Dictation, raw);
            let accepted = handle_hotkey_action(
                HotkeyAction::Start,
                raw,
                None,
                None,
                capture_boundary(input, release.press),
                input,
                worker,
                context,
                &device,
                events,
                indicator,
                release,
            )?;
            if accepted {
                // Labs › YOLO mode never sends a command's capture.
                worker.set_started_by_shortcut(false);
                // A warm start already queued its provisional tone. A control
                // start has no hold threshold to wait for, so its capture is
                // real now and reads its page at once.
                context.intend();
                make_control_capture_intentional(input, release.press)?;
                let from = if pinned {
                    format!(" from {device}")
                } else {
                    String::new()
                };
                if let Some(print) = print {
                    // However this recording ends, its text comes back here.
                    hotkeys.keep_print(print);
                    ControlReply::done(format!(
                        "Recording{from}; the transcript comes back here when it ends"
                    ))
                } else {
                    ControlReply::done(format!(
                        "Recording{from}; `hex dictation stop` or the shortcut finishes"
                    ))
                }
            } else {
                if pinned {
                    input.pin_microphone(None)?;
                }
                hotkeys.suspend(Shortcut::Dictation);
                ControlReply::error("busy", "the microphone is busy; try again")
            }
        }
        false if !recording && print.is_some() => ControlReply::error(
            "not-recording",
            "dictation isn't recording; nothing to print",
        ),
        false if !recording => ControlReply::unchanged("Dictation isn't recording"),
        false => {
            // Whether this command prints, read before a print-only
            // recording's start reply joins it: a plain stop answers as a
            // plain stop does.
            let printing = print.is_some();
            let active = hotkeys.take_capture();
            let raw = active.as_ref().is_some_and(|capture| capture.raw);
            let start_print = active.and_then(|capture| capture.print);
            let start_printed = start_print.is_some();
            let translating = start_print.as_ref().is_some_and(PrintReply::is_translation);
            // A print-only recording answers its start command too: both it
            // and a printing stop hear the one transcript.
            let print = match (start_print, print) {
                (Some(start), Some(stop)) => Some(start.join(stop)),
                (Some(start), None) => Some(start),
                (None, print) => print,
            };
            hotkeys.suspend_recording();
            // A control capture asked for its page when it started; this
            // waits for that read if it is still in flight.
            let context = context.finish(events)?;
            let finished = finish_hotkey_dictation(
                capture_boundary(input, release.capture),
                input,
                worker,
                &context,
                &device,
                events,
                indicator,
                release.capture,
                print,
                raw,
                None,
                FinishTail::After(POST_RELEASE_TAIL),
            )?;
            match finished {
                FinishResult::Discarded | FinishResult::Silent if printing && !translating => {
                    ControlReply::error("no-speech", "no speech was recorded; nothing to print")
                }
                finished if translating => finish_reply(
                    Some(finished),
                    "Finished recording; translating the transcript",
                ),
                finished if printing => finish_reply(
                    Some(finished),
                    "Finished recording; printing the transcript",
                ),
                finished if start_printed => finish_reply(
                    Some(finished),
                    "Finished recording; the transcript goes to the command that started it",
                ),
                finished => finish_reply(
                    Some(finished),
                    "Finished recording; Hex pastes the text when it's ready",
                ),
            }
        }
    })
}

/// Pastes the last dictation at the current focus.
pub(super) fn paste_last(
    worker: &DictationWorker,
    device: &str,
    events: &mut EventLog,
) -> Result<ControlReply> {
    let reply = match worker.paste_last() {
        #[cfg(hex_capture)]
        Ok(()) => ControlReply::done("Pasting the latest item"),
        #[cfg(not(hex_capture))]
        Ok(()) => ControlReply::done("Pasting the last dictation"),
        Err(error) => {
            feedback::play(Tone::Error);
            events.dictation(DictationPhase::Failed(error.into()), "")?;
            ControlReply::error("failed", format!("couldn't paste: {error}"))
        }
    };
    emit_engine_state(events, false, worker, device)?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(hex_capture)]
    use crate::app_settings::{ConsoleTranscriptionSettings, RemoteTranscriptionSettings};
    #[cfg(hex_capture)]
    use crate::parakeet::TranscriptionTarget;

    /// The HUD comes up before the start waits on the microphone's audio
    /// through the press, so its first frame never waits on input latency.
    #[test]
    fn the_hud_hears_the_press_before_the_start_waits_on_audio() {
        let caps_lock = crate::caps_lock_dictation::CapsLockDictation::for_test();
        let (hud, events) = crate::dictation::indicator::channel();
        let indicator = DictationSink {
            hud: Some(&hud),
            caps_lock: &caps_lock,
        };
        let accepted = start_with_hud(indicator, || {
            assert!(
                matches!(events.try_recv(), Ok(DictationIndicatorEvent::Started)),
                "the HUD already heard the press"
            );
            Ok(true)
        })
        .unwrap();
        assert!(accepted);
        assert!(
            events.try_recv().is_err(),
            "an accepted start says nothing more"
        );
    }

    /// A start the microphone refuses takes the HUD and the light back down.
    #[test]
    fn a_refused_start_takes_the_hud_back_down() {
        let caps_lock = crate::caps_lock_dictation::CapsLockDictation::for_test();
        let (hud, events) = crate::dictation::indicator::channel();
        let indicator = DictationSink {
            hud: Some(&hud),
            caps_lock: &caps_lock,
        };
        assert!(!start_with_hud(indicator, || Ok(false)).unwrap());
        assert!(matches!(
            events.try_recv(),
            Ok(DictationIndicatorEvent::Started)
        ));
        assert!(matches!(
            events.try_recv(),
            Ok(DictationIndicatorEvent::Discarded)
        ));
        assert_eq!(
            caps_lock.pattern_for_test(),
            crate::caps_lock_dictation::LedPattern::Off
        );
    }

    #[cfg(hex_capture)]
    #[test]
    fn narration_print_and_raw_print_never_start_remote_capture() {
        for raw in [false, true] {
            let target = if raw {
                TranscriptionTarget::RawPrint
            } else {
                TranscriptionTarget::Print
            };
            assert!(matches!(
                target,
                TranscriptionTarget::Print | TranscriptionTarget::RawPrint
            ));
            // The remote factory must remain unevaluated for either Print
            // target, so no session request or attachment collector starts.
            assert!(
                super::remote_for_hotkey(true, || {
                    panic!("narration must not create a RemoteCapture")
                })
                .is_none()
            );
        }
    }

    #[cfg(hex_capture)]
    #[test]
    fn ordinary_print_keeps_the_selected_remote_backend() {
        let settings = RemoteTranscriptionSettings {
            console: ConsoleTranscriptionSettings {
                provider_key: "opencode".into(),
                model_id: "fixture-audio".into(),
                variant: "high".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let remote = super::remote_for_hotkey(false, || {
            crate::transcription::remote::RemoteCapture::start_selected(true, &settings)
        });
        assert!(remote.is_some());
    }
}
