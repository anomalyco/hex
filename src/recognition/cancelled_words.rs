//! A cancel has exactly one possible destination: retained local words. No
//! paste worker, context, script, recorder or route is available here.
use crate::dictation::modes::output::OutputTarget;
use crate::history::History;
use crate::transcription::{engine::TranscriptionEngine, speech_detector};
use std::sync::{
    Arc,
    mpsc::{self, SyncSender},
};

pub(crate) struct Writer {
    history: History,
    queue: SyncSender<(u64, OutputTarget, Vec<f32>)>,
    #[cfg(test)]
    thread: std::thread::JoinHandle<()>,
}
impl Writer {
    pub(crate) fn start(history: History, engine: Arc<TranscriptionEngine>) -> Option<Self> {
        let (queue, rx) = mpsc::sync_channel::<(u64, OutputTarget, Vec<f32>)>(2);
        let owner = history.clone();
        let _thread = std::thread::Builder::new()
            .name("cancelled-words".into())
            .spawn(move || {
                while let Ok((generation, target, samples)) = rx.recv() {
                    if owner.cancel_generation() != Some(generation)
                        || crate::desktop::process_exit::quitting()
                    {
                        continue;
                    }
                    if let Err(error) = recover(&owner, &engine, generation, target, samples) {
                        tracing::warn!(%error,"could not recover cancelled words locally");
                    }
                }
            })
            .ok()?;
        Some(Self {
            history,
            queue,
            #[cfg(test)]
            thread: _thread,
        })
    }
    /// Called only for the physical cancel decision of a shortcut recording.
    pub(crate) fn cancel(
        &self,
        input: &crate::dictation::audio::DictationAudio,
        at: crate::audio::CaptureInstant,
        target: OutputTarget,
    ) -> color_eyre::Result<()> {
        let samples = input.cancel_spoken(at)?;
        if !samples.is_empty()
            && let Some(generation) = self.history.cancel_generation()
        {
            let _ = self.queue.try_send((generation, target, samples));
        }
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn drain(self) {
        drop(self.queue);
        self.thread.join().unwrap();
    }
}

fn recover(
    owner: &History,
    engine: &TranscriptionEngine,
    generation: u64,
    target: OutputTarget,
    samples: Vec<f32>,
) -> color_eyre::Result<()> {
    if samples.is_empty()
        || samples.iter().all(|&s| s == 0.)
        || !speech_detector::installed_speech(&samples)
    {
        return Ok(());
    }
    let audio = samples.clone();
    let recovery = crate::labs::dictation_recovery();
    let foreground = match engine.foreground(
        samples,
        Box::new(|model, clip| {
            model
                .active()
                .ok_or("no local speech model")?
                .transcribe_with_language(clip)
                .map_err(|e| e.to_string())
        }),
    ) {
        Ok(foreground) => foreground,
        Err(error) => {
            // The engine refused before a decode: the audio is still the only
            // recovery copy, so keep it with no words while recovery is on.
            if recovery {
                owner.record_cancelled_words(generation, target, audio, None)?;
            }
            return Err(error);
        }
    };
    let result = foreground.wait();
    match result {
        Ok(transcript) => {
            if recovery {
                owner.record_cancelled_words(generation, target, audio, Some(transcript.text))?;
            } else {
                owner.keep_cancelled_words(generation, transcript.text, audio.len() as u64 / 16)?;
            }
            Ok(())
        }
        Err(error) => {
            if recovery {
                owner.record_cancelled_words(generation, target, audio, None)?;
            }
            Err(color_eyre::eyre::eyre!(error))
        }
    }
}
