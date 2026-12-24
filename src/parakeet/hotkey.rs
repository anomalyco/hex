//! Hotkey-capture backend and local OCR pins for the dictation worker.

use super::DictationWorker;

impl DictationWorker {
    /// Pins one hotkey capture's remote backend and, only for a local capture
    /// (`remote` is None), its local OCR context. A remote capture pins no local OCR.
    pub fn begin_hotkey(
        &self,
        remote: Option<crate::transcription::remote::RemoteCapture>,
        ocr: crate::dictation::ocr_capture::OcrCapture,
    ) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.remote = remote;
        state.ocr = (!state.remote.is_some()).then_some(ocr);
    }

    /// Drops the hotkey capture's pins when its recording is cancelled.
    pub fn cancel_hotkey(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.remote = None;
        state.ocr = None;
    }
}
