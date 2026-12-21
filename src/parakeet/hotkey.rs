//! Hotkey-capture local OCR pin for the dictation worker.

use super::DictationWorker;

impl DictationWorker {
    /// Pins one hotkey capture's local OCR context.
    pub fn begin_hotkey(&self, ocr: crate::dictation::ocr_capture::OcrCapture) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.ocr = Some(ocr);
    }

    /// Drops the hotkey capture's OCR pin when its recording is cancelled.
    pub fn cancel_hotkey(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.ocr = None;
    }
}
