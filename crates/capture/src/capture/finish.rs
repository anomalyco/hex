//! Finishing a sealed recording with its host audio and transcriber.

use super::*;

impl SealedCapture {
    /// Uses a host's completed in-capture work when this capture is built.
    pub fn set_transcriber(&mut self, transcriber: Arc<dyn crate::transcribe::Transcriber>) {
        self.transcriber = Some(transcriber);
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn target(&self) -> &TargetInfo {
        &self.target
    }

    pub fn started_at_boot_ns(&self) -> u64 {
        self.t0_boot_ns
    }

    pub fn route_context(&self) -> &RouteContext {
        &self.route_hint
    }

    pub fn cancel(self) {
        if let SealedSource::Screen { recording, .. } = self.source {
            recording.discard();
        }
        if let Err(error) = std::fs::remove_dir_all(&self.dir) {
            self.host
                .log(&format!("could not remove {}: {error}", self.dir.display()));
        }
        self.host.emit(Event::Progress {
            bundle: self.dir,
            stage: Stage::Cancelled,
        });
    }

    pub fn finish(self, external_audio: Option<crate::audio::RecordedAudio>) -> Result<Finished> {
        let bundle_dir = self.dir.clone();
        let route_hint = self.route_hint;
        let flags = self.flags;
        let events = self.events;
        let strokes = self.strokes;
        let result = match self.source {
            SealedSource::Phone(stopped) => {
                let finalized = stopped.and_then(|mut recording| {
                    for flag in flags {
                        if flag >= recording.offset_ms {
                            recording.flags.push(flag - recording.offset_ms);
                        }
                    }
                    let narration = if self.host_narration {
                        self.host.emit(Event::Progress {
                            bundle: bundle_dir.clone(),
                            stage: Stage::Transcribing,
                        });
                        Some(crate::phone::HostNarration {
                            audio: external_audio
                                .map(|audio| audio.since(recording.offset_ms))
                                .transpose()?,
                            transcriber: self.transcriber.as_deref(),
                        })
                    } else {
                        None
                    };
                    crate::phone::finalize_live_capture_for_config(
                        &bundle_dir,
                        recording,
                        events,
                        strokes,
                        self.note,
                        Some(&self.engine_cfg),
                        narration,
                    )
                });
                if let Err(error) = &finalized {
                    self.host.log(&format!("iPhone capture failed: {error:#}"));
                }
                finalized.map(|(dir, bundle, summary)| {
                    let words = crate::transcribe::word_count(&bundle.transcript);
                    let duration_ms = bundle.duration_ms;
                    let missing_transcript = bundle
                        .transcript
                        .missing
                        .as_ref()
                        .map(|m| m.reason.clone())
                        .or_else(|| {
                            (bundle.transcript.text.trim().is_empty() && bundle.audio.is_none())
                                .then(|| "no_audio".to_owned())
                        });
                    Finished {
                        dir,
                        bundle,
                        summary,
                        words,
                        duration_ms,
                        route_hint,
                        gaps: 0,
                        missing_transcript,
                        transcript_pending: false,
                        deferred_transcript: None,
                    }
                })
            }
            SealedSource::Screen {
                recording,
                activity,
            } => {
                let recorded_audio = external_audio;
                let gaps = recorded_audio.as_ref().map_or(0, |a| a.gaps.len());
                let had_audio_samples = recorded_audio
                    .as_ref()
                    .is_some_and(|a| a.sample_count() > 0 || !a.wav_bytes.is_empty());
                let duration_ms = recording.duration_ms;
                self.host.emit(Event::Progress {
                    bundle: bundle_dir.clone(),
                    stage: Stage::Transcribing,
                });
                let finalized = if self.clip {
                    crate::pipeline::finalize_clip_bundle(
                        &bundle_dir,
                        self.target,
                        recording,
                        recorded_audio,
                        self.note,
                        self.transcriber.clone(),
                    )
                } else {
                    crate::pipeline::finalize_capture_bundle_for_config(
                        &bundle_dir,
                        self.target,
                        recording,
                        strokes,
                        events,
                        flags,
                        recorded_audio,
                        self.note,
                        activity,
                        self.transcriber.as_deref(),
                        Some(&self.engine_cfg),
                    )
                    .map(|(dir, bundle, summary)| {
                        crate::pipeline::ClipFinalize {
                            dir,
                            bundle,
                            summary,
                            deferred_transcript: None,
                        }
                    })
                };
                finalized.map(|finalized| {
                    let crate::pipeline::ClipFinalize {
                        dir,
                        bundle,
                        summary,
                        deferred_transcript,
                    } = finalized;
                    let transcript_pending = deferred_transcript.is_some();
                    let words = crate::transcribe::word_count(&bundle.transcript);
                    let missing_transcript = if transcript_pending {
                        None
                    } else {
                        bundle
                            .transcript
                            .missing
                            .as_ref()
                            .map(|m| m.reason.clone())
                            .or_else(|| {
                                (bundle.transcript.text.trim().is_empty()
                                    && bundle.audio.is_none()
                                    && !had_audio_samples)
                                    .then(|| "no_audio".to_owned())
                            })
                    };
                    Finished {
                        dir,
                        bundle,
                        summary,
                        words,
                        duration_ms,
                        route_hint,
                        gaps,
                        missing_transcript,
                        transcript_pending,
                        deferred_transcript,
                    }
                })
            }
        };

        self.host.emit(Event::Progress {
            bundle: bundle_dir,
            stage: if result.is_ok() {
                Stage::Done
            } else {
                Stage::Failed
            },
        });
        result
    }
}
