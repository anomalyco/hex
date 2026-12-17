//! Microphone-loss submissions that have no Finish tail to pair with.

use super::*;

impl DictationWorker {
    pub(super) fn take_hotkey_remote(&self) -> Option<crate::transcription::remote::RemoteCapture> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remote
            .take()
    }

    /// Like [`Self::transcribe`], for a microphone-loss salvage with no
    /// Finish tail to pair: it becomes the latest job without consuming one.
    pub(crate) fn transcribe_unpaired(
        &self,
        clip: DictationClip,
        target: TranscriptionTarget,
        context: ContextSnapshot,
    ) -> Result<DictationJobId, &'static str> {
        self.submit(
            clip,
            target,
            context,
            None,
            None,
            None,
            self.take_hotkey_remote(),
            true,
        )
    }

    /// [`Self::transcribe_printed`] for a microphone-loss salvage.
    pub(crate) fn transcribe_printed_unpaired(
        &self,
        clip: DictationClip,
        print: crate::control::PrintReply,
        raw: bool,
        context: ContextSnapshot,
    ) -> Result<DictationJobId, &'static str> {
        let target = if raw {
            TranscriptionTarget::RawPrint
        } else {
            TranscriptionTarget::Print
        };
        self.submit(
            clip,
            target,
            context,
            Some(print),
            None,
            None,
            self.take_hotkey_remote(),
            true,
        )
    }
}
