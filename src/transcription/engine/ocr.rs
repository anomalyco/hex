//! Local OCR prompt context for whole-clip dictation finishes.

use super::*;

impl TranscriptionEngine {
    /// Like `finish`, carrying one capture's local OCR text into the prompt.
    pub fn finish_with_ocr(
        &self,
        stream: Option<LiveStream>,
        pause_chunks: Option<PauseChunks>,
        clip: Vec<f32>,
        mut ocr: crate::dictation::ocr_capture::OcrCapture,
    ) -> Result<PendingTranscript> {
        self.finish_with_chunks(
            stream,
            pause_chunks,
            clip,
            Box::new(move |model, clip| {
                crate::dictation::ocr_capture::with_ocr_prompt(Some(&mut ocr), |ocr_prompt| {
                    let clip = super::padded_whole_clip(
                        clip,
                        crate::labs::skip_pauses(),
                        Some(model.model_id()),
                    );
                    model
                        .transcribe_with_language(&clip)
                        .map_err(|error| format!("{error:#}"))
                        .map(|mut heard| {
                            heard.ocr_prompt = ocr_prompt.map(str::to_owned);
                            heard
                        })
                })
            }),
        )
    }
}
