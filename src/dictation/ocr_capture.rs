//! Local OCR context for one dictation capture.
//!
//! The quiet focused-window capture starts at the shortcut press so its OCR
//! runs while the person speaks. The result belongs to this capture; failures
//! simply leave the dictation without a prompt. When the transcription runs,
//! the text is recorded on its History entry, not in the diagnostic logs. The
//! inference task waits for this capture's OCR read before transcribing.

use std::sync::mpsc;
use std::time::Instant;

use crate::dictation::attachment::{ContextPart, capture_window_image};
use crate::dictation::ocr;

/// One capture's in-flight local OCR read.
#[derive(Default)]
pub(crate) struct OcrCapture {
    read: Option<mpsc::Receiver<String>>,
}

impl OcrCapture {
    /// Starts one background OCR read when the Labs switch is on and the
    /// selected model reads prompts (Whisper/Qwen3-ASR).
    pub(crate) fn start_for_capture() -> Self {
        if !crate::labs::local_ocr() || !crate::dictation::vocabulary::uses_ocr_prompt() {
            return Self::default();
        }
        ocr::prepare();
        let (sender, receiver) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("hex-screen-ocr".into())
            .spawn(move || {
                let started = Instant::now();
                let text = match capture_window_image() {
                    ContextPart::Captured(image) => match ocr::recognize_jpeg(&image.bytes) {
                        Ok(text) => {
                            let text = text.trim().to_owned();
                            (!text.is_empty()).then_some(text)
                        }
                        Err(error) => {
                            tracing::warn!(%error, "local OCR did not read the window screenshot");
                            None
                        }
                    },
                    part => {
                        tracing::info!(
                            screenshot_status = ?part.status(),
                            "local OCR skipped: no focused-window screenshot"
                        );
                        None
                    }
                };
                tracing::info!(
                    elapsed_ms = started.elapsed().as_millis() as u64,
                    chars = text.as_ref().map_or(0, |text| text.chars().count()),
                    "local OCR context finished"
                );
                if let Some(text) = text {
                    let _ = sender.send(text);
                }
            });
        if spawned.is_err() {
            return Self::default();
        }
        Self {
            read: Some(receiver),
        }
    }

    /// Takes this capture's OCR text, waiting for the background read to
    /// finish. Called on the inference worker, never the hotkey path.
    pub(crate) fn take(&mut self) -> Option<String> {
        let read = self.read.take()?;
        match read.recv() {
            Ok(text) if !text.trim().is_empty() => Some(text),
            Ok(_) | Err(_) => None,
        }
    }
}

/// Runs a transcription with this capture's OCR prompt, waiting for the
/// capture's OCR read to finish first. Absence leaves the prompt unchanged.
/// The OCR text is passed to `work` so the caller can record it in History.
pub(crate) fn with_ocr_prompt<R>(
    ocr: Option<&mut OcrCapture>,
    work: impl FnOnce(Option<&str>) -> R,
) -> R {
    let prompt = ocr.and_then(|ocr| ocr.take());
    crate::dictation::vocabulary::for_capture_prompt(prompt.as_deref(), || work(prompt.as_deref()))
}
