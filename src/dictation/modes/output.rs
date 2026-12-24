//! Platform-neutral finished-dictation output policy shared by macOS
//! (`parakeet`), Linux (`linux::dictation::output`), and Windows
//! (`windows::dictation::output`).
//!
//! Owns the single source of truth for:
//! - target classification (`OutputTarget`) and its exhaustive `HistoryKind` mapping,
//! - stop-phrase stripping and empty-transcript classification,
//! - Labs › Clipboard phrase and Labs › Signature gating and ordering,
//! - Labs › Copy dictation only vs Labs › YOLO mode precedence (`InsertPlan`),
//! - Paste Last recovery on failure and update after insertion,
//! - dictation History recording.
//!
//! Each OS supplies only its thin insertion adapter (`OutputAdapter`).

use std::time::Instant;

use crate::dictation::paste_last::LastDictation;
use crate::history::{History, HistoryDraft, HistoryKind, HistoryProcessing, Recording};

/// Error reported when the speech model returned empty or whitespace-only text
/// without a stop phrase explaining it.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) const EMPTY_TRANSCRIPT_ERROR: &str = "transcription was empty";

/// Error reported when text replacements or other processing reduced a
/// non-empty transcript to empty text (without a voice prompt deliberately
/// asking for nothing).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) const EMPTY_PROCESSED_ERROR: &str = "text replacements produced empty output";

/// Error reported when Paste Last runs before any dictation has completed.
pub(crate) const NO_LAST_DICTATION_ERROR: &str = "there is no completed dictation to paste";

/// Where a finished dictation's text goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputTarget {
    /// Normal dictation: process, optionally sign, insert (or copy-only),
    /// update Paste Last, record History (`Dictation` or `Send`).
    Paste,
    /// A recording microphone interrupted a shortcut dictation: processed like
    /// a paste, copied to the clipboard instead of pasted, still available to
    /// Paste Last Dictation and kept in History. Never YOLO-sends.
    CopyOnlyPaste,
    /// The same interrupted recording from Dictate without processing: copied
    /// as heard, skipping the Output pane's steps.
    RawCopyOnlyPaste,
    /// Dictate without processing: pasted as heard, skipping the Output pane's
    /// steps.
    RawPaste,
    /// Programmatic `/dictations` API capture: no processing, no signature, no
    /// insertion, no Paste Last, no History.
    Service,
    /// `hex dictation stop --print`: processed as a paste, then handed to the
    /// waiting command instead of pasted. Paste Last skips it.
    Print,
    /// A printing stop of a raw dictation: the transcript as heard.
    RawPrint,
    /// Internal Translate capture: the transcript as heard, handed to the
    /// Translate panel. Never processed, pasted, copied, remembered for Paste
    /// Last, clipped, or recorded in History.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Translate,
}

impl OutputTarget {
    /// Maps a listener's flavour and print flag to the canonical target.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn from_flavour(flavour: crate::dictation::DictationFlavour, printed: bool) -> Self {
        match (flavour.raw(), printed) {
            (true, true) => Self::RawPrint,
            (false, true) => Self::Print,
            (true, false) => Self::RawPaste,
            (false, false) => Self::Paste,
        }
    }

    /// Whether Output-pane mode processing (corrections, rewrite, transforms)
    /// runs on this target.
    pub const fn processes(self) -> bool {
        matches!(self, Self::Paste | Self::CopyOnlyPaste | Self::Print)
    }

    /// Whether Labs › Clipboard phrase replaces its phrase in this target:
    /// every target the Output pane processes.
    pub const fn quotes_clipboard(self) -> bool {
        self.processes()
    }

    /// Whether Labs › Signature appends to this target.
    pub const fn signs(self) -> bool {
        matches!(self, Self::Paste | Self::CopyOnlyPaste)
    }

    /// Whether this target inserts or copies text for the user (and updates
    /// Paste Last).
    pub const fn inserts(self) -> bool {
        matches!(
            self,
            Self::Paste | Self::CopyOnlyPaste | Self::RawPaste | Self::RawCopyOnlyPaste
        )
    }

    /// Whether microphone loss forced this capture to copy-only.
    pub const fn is_rescued_copy_only(self) -> bool {
        matches!(self, Self::CopyOnlyPaste | Self::RawCopyOnlyPaste)
    }

    /// Whether this target answers a printing command or the Translate panel.
    pub const fn is_print(self) -> bool {
        matches!(self, Self::Print | Self::RawPrint | Self::Translate)
    }

    /// Whether this target may press Return under Labs › YOLO mode.
    pub const fn may_yolo_send(self) -> bool {
        matches!(self, Self::Paste)
    }

    /// Whether a capture for this target may keep or retain its audio for
    /// History recordings or diagnostic clips.
    pub const fn may_retain_audio(self) -> bool {
        !matches!(self, Self::Translate)
    }

    /// The History entry kind for this target, or `None` for API captures and
    /// Translate.
    pub const fn history_kind(self, sent: bool) -> Option<HistoryKind> {
        match self {
            Self::Paste if sent => Some(HistoryKind::Send),
            Self::Paste | Self::CopyOnlyPaste => Some(HistoryKind::Dictation),
            Self::RawPaste | Self::RawCopyOnlyPaste => Some(HistoryKind::Raw),
            Self::Print | Self::RawPrint => Some(HistoryKind::Printed),
            Self::Service | Self::Translate => None,
        }
    }
}

/// Result of stripping any trailing stop phrase and classifying an empty
/// model transcript before processing runs.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum PreparedTranscript {
    /// The capture contained only the spoken stop phrase: discard quietly with
    /// no error, no paste, and no History.
    StopPhraseOnly,
    /// The model returned empty or whitespace-only text.
    Empty,
    /// Transcript ready for optional processing (trimmed unless `Service`).
    Ready(String),
}

/// Strips any trailing stop phrase that ended the capture and classifies empty
/// or whitespace-only model output consistently across every OS.
pub(crate) fn prepare_transcript(
    raw_text: String,
    stop_phrase: Option<&str>,
    target: OutputTarget,
) -> PreparedTranscript {
    let stripped = crate::dictation::stop_phrase::strip_finished(raw_text, stop_phrase);
    if matches!(target, OutputTarget::Service) {
        return PreparedTranscript::Ready(stripped);
    }
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        if stop_phrase.is_some() {
            return PreparedTranscript::StopPhraseOnly;
        }
        return PreparedTranscript::Empty;
    }
    if matches!(target, OutputTarget::Paste | OutputTarget::RawPaste)
        && crate::labs::voice_remote()
        && crate::voice_remote::try_dispatch(trimmed)
    {
        return PreparedTranscript::StopPhraseOnly;
    }
    PreparedTranscript::Ready(trimmed.to_string())
}

/// Replaces each spoken clipboard phrase with the clipboard's text in quotes
/// when `target` allows it and `phrase` is set (Labs › Clipboard phrase is
/// on). The clipboard is read through `adapter` only when the phrase is
/// there.
pub(crate) fn quote_clipboard_for_target(
    target: OutputTarget,
    text: &mut String,
    phrase: Option<&str>,
    adapter: &mut impl OutputAdapter,
) {
    let Some(phrase) = phrase.filter(|_| target.quotes_clipboard()) else {
        return;
    };
    if let Some(quoted) =
        crate::dictation::clipboard_phrase::replace(text, phrase, || adapter.clipboard_text())
    {
        *text = quoted;
    }
}

/// Appends the saved signature line when `target` allows signing and the lab
/// is active. Returns whether a signature was appended.
pub(crate) fn sign_for_target(
    target: OutputTarget,
    text: &mut String,
    signature_text: &str,
    signature_enabled: bool,
    same_line: bool,
) -> bool {
    if !target.signs() {
        return false;
    }
    let Some(signed) = crate::dictation::signature::append_with(
        text,
        signature_text,
        signature_enabled,
        same_line,
    ) else {
        return false;
    };
    *text = signed;
    true
}

/// How the OS adapter should insert a non-empty finished dictation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum InsertPlan {
    /// Leave the text on the clipboard without pasting: rescued captures, or
    /// Labs › Copy dictation only when YOLO mode does not send.
    CopyOnly,
    /// Paste (or live-type) the text, optionally pressing Return afterwards
    /// when `send` is true. `standalone` prevents joining the previous or next
    /// dictation (Labs › Signature).
    Paste { send: bool, standalone: bool },
}

impl InsertPlan {
    /// Applies the single cross-platform precedence for copy-only vs YOLO vs
    /// ordinary paste:
    /// - Non-inserting targets produce `None`.
    /// - Rescued captures always produce `CopyOnly` and never YOLO-send.
    /// - Otherwise, YOLO mode (`may_yolo_send && yolo_sends`) overrides
    ///   Labs › Copy dictation only, pasting and sending Return.
    /// - Otherwise, Labs › Copy dictation only produces `CopyOnly`.
    /// - Otherwise, paste (standalone when signed).
    pub(crate) fn decide(
        target: OutputTarget,
        yolo_sends: bool,
        copy_only_lab: bool,
        signed: bool,
    ) -> Option<Self> {
        if !target.inserts() {
            return None;
        }
        if target.is_rescued_copy_only() {
            return Some(Self::CopyOnly);
        }
        let send = target.may_yolo_send() && yolo_sends;
        if !send && copy_only_lab {
            return Some(Self::CopyOnly);
        }
        Some(Self::Paste {
            send,
            standalone: signed,
        })
    }
}

/// Outcome of one OS insertion attempt.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct InsertResult {
    /// Whether YOLO mode pressed Return, or on macOS will once its Escape
    /// window ends (false when Windows fell back to copying for the shell).
    /// A macOS Return that never goes relabels the History entry.
    pub(crate) sent: bool,
    /// Whether the text was left on the clipboard without pasting.
    pub(crate) copied: bool,
}

/// Platform-specific hooks executed by [`deliver`].
pub(crate) trait OutputAdapter {
    /// Cancels any pending live preedit when delivery finishes without
    /// inserting (e.g. Linux live typing on empty/print/voice-prompt-nothing).
    fn cancel_pending(&mut self) {}

    /// The clipboard's text before this dictation is inserted, for Labs ›
    /// Clipboard phrase; `None` when it holds none or can't be read.
    fn clipboard_text(&mut self) -> Option<String>;

    /// Executes [`InsertPlan::CopyOnly`] or [`InsertPlan::Paste`].
    fn insert(&mut self, text: &str, plan: InsertPlan) -> Result<InsertResult, String>;

    /// Updates Paste Last after insertion succeeds or fails. `recorded_in_history`
    /// is true only when History persisted an entry for this dictation.
    fn remember_last(&mut self, last: LastDictation, recorded_in_history: bool);
}

/// Everything the shared delivery policy needs once transcription and optional
/// processing have completed.
pub(crate) struct DeliveryInput {
    pub(crate) target: OutputTarget,
    pub(crate) raw_text: String,
    pub(crate) text: String,
    /// The local OCR text that prompted this transcription, when one did.
    pub(crate) ocr_prompt: Option<String>,
    pub(crate) nothing: bool,
    pub(crate) application: Option<String>,
    pub(crate) bundle_name: Option<String>,
    pub(crate) processing: Option<HistoryProcessing>,
    pub(crate) audio_ms: u64,
    pub(crate) inference_ms: u64,
    pub(crate) total_started: Instant,
    pub(crate) recording: Option<Recording>,
    /// The remote model ID that transcribed it; None for local dictations.
    pub(crate) remote_model: Option<String>,
    /// Whether this capture was started by a shortcut and is therefore
    /// eligible for Labs › YOLO mode.
    pub(crate) allow_yolo: bool,
}

/// Outcome of running the shared delivery policy.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum DeliveryOutcome {
    /// A voice prompt deliberately asked for nothing: discard quietly without
    /// pasting, Paste Last, or History.
    VoicePromptNothing,
    /// Processed text was empty or whitespace-only (not a voice-prompt
    /// nothing): nothing was pasted, remembered for Paste Last, or recorded in
    /// History.
    EmptyOutput,
    /// Text was delivered according to `target`.
    Delivered {
        text: String,
        #[allow(dead_code)]
        sent: bool,
        #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
        copied: bool,
        #[allow(dead_code)]
        signed: bool,
        /// The History entry this dictation recorded, if any.
        #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
        recorded: Option<u64>,
    },
}

/// Runs the canonical finished-dictation delivery policy using live Labs
/// settings: voice-prompt-nothing check, empty-output check, clipboard
/// phrase, signature,
/// `InsertPlan`, insertion (with Paste Last recovery on error), History
/// recording, and Paste Last update.
pub(crate) fn deliver(
    input: DeliveryInput,
    history: Option<&History>,
    adapter: &mut impl OutputAdapter,
) -> Result<DeliveryOutcome, String> {
    let clipboard_phrase = crate::labs::clipboard_phrase().then(crate::labs::clipboard_phrase_text);
    deliver_with_flags(
        input,
        history,
        adapter,
        clipboard_phrase.as_deref(),
        &crate::labs::signature_text(),
        crate::labs::signature(),
        crate::labs::signature_same_line(),
        crate::labs::copy_only(),
        crate::dictation::yolo_mode::sends,
    )
}

/// Same as [`deliver`], with explicit feature flags for deterministic tests.
#[allow(clippy::too_many_arguments)]
pub(crate) fn deliver_with_flags(
    mut input: DeliveryInput,
    history: Option<&History>,
    adapter: &mut impl OutputAdapter,
    clipboard_phrase: Option<&str>,
    signature_text: &str,
    signature_enabled: bool,
    signature_same_line: bool,
    copy_only_lab: bool,
    yolo_sends: impl FnOnce(Option<&str>, Option<&str>) -> bool,
) -> Result<DeliveryOutcome, String> {
    if input.nothing {
        adapter.cancel_pending();
        return Ok(DeliveryOutcome::VoicePromptNothing);
    }
    if !matches!(input.target, OutputTarget::Service) && input.text.trim().is_empty() {
        adapter.cancel_pending();
        return Ok(DeliveryOutcome::EmptyOutput);
    }

    quote_clipboard_for_target(input.target, &mut input.text, clipboard_phrase, adapter);
    let signed = sign_for_target(
        input.target,
        &mut input.text,
        signature_text,
        signature_enabled,
        signature_same_line,
    );

    let sends = input.allow_yolo
        && input.target.may_yolo_send()
        && yolo_sends(input.application.as_deref(), input.bundle_name.as_deref());
    let plan = InsertPlan::decide(input.target, sends, copy_only_lab, signed);

    let inserted = match plan {
        None => {
            adapter.cancel_pending();
            InsertResult::default()
        }
        Some(plan) => match adapter.insert(&input.text, plan) {
            Ok(result) => result,
            Err(error) => {
                // A failed paste (or Labs › Return to app not getting its app
                // back) still keeps the finished text: History records it, so
                // it outlives the next dictation, and Paste Last reinserts it.
                let recorded = history
                    .and_then(|history| record_history(history, input.target, false, &mut input));
                adapter.remember_last(
                    LastDictation::new(input.text, signed).kept_as(recorded),
                    recorded.is_some(),
                );
                return Err(error);
            }
        },
    };

    let recorded = history
        .and_then(|history| record_history(history, input.target, inserted.sent, &mut input));

    if input.target.inserts() {
        adapter.remember_last(
            LastDictation::new(input.text.clone(), signed).kept_as(recorded),
            recorded.is_some(),
        );
    }

    Ok(DeliveryOutcome::Delivered {
        text: input.text,
        sent: inserted.sent,
        copied: inserted.copied,
        signed,
        recorded,
    })
}

/// Records one finished dictation in History, delivered or kept after a
/// failed paste. History failures are logged and never fail the delivery.
pub(crate) fn record_history(
    history: &History,
    target: OutputTarget,
    sent: bool,
    input: &mut DeliveryInput,
) -> Option<u64> {
    let kind = target.history_kind(sent)?;
    let draft = HistoryDraft {
        kind,
        raw_text: input.raw_text.clone(),
        final_text: input.text.clone(),
        ocr_prompt: input.ocr_prompt.take(),
        application: input.application.clone(),
        processing: input.processing.clone(),
        audio_ms: input.audio_ms,
        inference_ms: input.inference_ms,
        total_ms: input.total_started.elapsed().as_millis() as u64,
        recording: input.recording.take(),
        model: input
            .remote_model
            .clone()
            .or_else(crate::history::dictation_model),
    };
    match history.record(draft) {
        Ok(id) => id,
        Err(error) => {
            tracing::warn!(%error, "could not record dictation history");
            None
        }
    }
}

/// Resolves the dictation Paste Last should reinsert, or the canonical error
/// message when none exists.
pub(crate) fn resolve_paste_last(
    last: Option<&LastDictation>,
    recovered: Option<LastDictation>,
) -> Result<LastDictation, &'static str> {
    last.cloned().or(recovered).ok_or(NO_LAST_DICTATION_ERROR)
}

/// The kept dictation as History's entry reads now, so a Replace or Use
/// this version on it is what Paste Last reinserts (Windows and Linux; the
/// macOS picker reads History itself).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn current_last(
    last: Option<&LastDictation>,
    history: Option<&History>,
) -> Option<LastDictation> {
    let last = last?;
    let current = last
        .entry()
        .zip(history)
        .and_then(|(id, history)| history.changed_paste_text(id, last.text()));
    Some(last.following(current.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictation::DictationFlavour;

    #[derive(Default)]
    struct MockAdapter {
        cancelled: bool,
        calls: Vec<(String, InsertPlan)>,
        remembered: Vec<(LastDictation, bool)>,
        fail_with: Option<&'static str>,
        result: InsertResult,
        clipboard: Option<&'static str>,
        clipboard_reads: usize,
    }

    impl OutputAdapter for MockAdapter {
        fn cancel_pending(&mut self) {
            self.cancelled = true;
        }

        fn clipboard_text(&mut self) -> Option<String> {
            self.clipboard_reads += 1;
            self.clipboard.map(str::to_owned)
        }

        fn insert(&mut self, text: &str, plan: InsertPlan) -> Result<InsertResult, String> {
            self.calls.push((text.to_owned(), plan));
            if let Some(error) = self.fail_with {
                return Err(error.to_owned());
            }
            let sent = match plan {
                InsertPlan::Paste { send, .. } => self.result.sent || send,
                InsertPlan::CopyOnly => false,
            };
            let copied = matches!(plan, InsertPlan::CopyOnly) || self.result.copied;
            Ok(InsertResult { sent, copied })
        }

        fn remember_last(&mut self, last: LastDictation, recorded_in_history: bool) {
            self.remembered.push((last, recorded_in_history));
        }
    }

    fn input(target: OutputTarget, text: &str) -> DeliveryInput {
        DeliveryInput {
            target,
            raw_text: text.to_owned(),
            text: text.to_owned(),
            ocr_prompt: None,
            nothing: false,
            application: Some("Slack".into()),
            bundle_name: None,
            processing: None,
            audio_ms: 1_000,
            inference_ms: 50,
            total_started: Instant::now(),
            recording: None,
            remote_model: None,
            allow_yolo: true,
        }
    }

    fn temp_history(tag: &str) -> (History, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("hex-output-policy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let history = History::new(crate::history::HistoryStore::open(
            dir.join("history.json"),
            crate::history::HistoryRetention::Week,
            crate::history::now_ms(),
        ));
        (history, dir)
    }

    #[test]
    fn target_from_flavour_maps_all_four_combinations() {
        assert_eq!(
            OutputTarget::from_flavour(DictationFlavour::Normal, false),
            OutputTarget::Paste
        );
        assert_eq!(
            OutputTarget::from_flavour(DictationFlavour::Normal, true),
            OutputTarget::Print
        );
        assert_eq!(
            OutputTarget::from_flavour(DictationFlavour::Raw, false),
            OutputTarget::RawPaste
        );
        assert_eq!(
            OutputTarget::from_flavour(DictationFlavour::Raw, true),
            OutputTarget::RawPrint
        );
        assert_eq!(
            OutputTarget::from_flavour(DictationFlavour::TerminalPaste, false),
            OutputTarget::Paste
        );
    }

    #[test]
    fn history_kind_is_exhaustive_across_every_target() {
        assert_eq!(
            OutputTarget::Paste.history_kind(false),
            Some(HistoryKind::Dictation)
        );
        assert_eq!(
            OutputTarget::Paste.history_kind(true),
            Some(HistoryKind::Send)
        );
        assert_eq!(
            OutputTarget::CopyOnlyPaste.history_kind(false),
            Some(HistoryKind::Dictation)
        );
        assert_eq!(
            OutputTarget::CopyOnlyPaste.history_kind(true),
            Some(HistoryKind::Dictation)
        );
        assert_eq!(
            OutputTarget::RawPaste.history_kind(false),
            Some(HistoryKind::Raw)
        );
        assert_eq!(
            OutputTarget::RawCopyOnlyPaste.history_kind(false),
            Some(HistoryKind::Raw)
        );
        assert_eq!(
            OutputTarget::Print.history_kind(false),
            Some(HistoryKind::Printed)
        );
        assert_eq!(
            OutputTarget::RawPrint.history_kind(false),
            Some(HistoryKind::Printed)
        );
        assert_eq!(OutputTarget::Translate.history_kind(false), None);
        assert_eq!(OutputTarget::Service.history_kind(false), None);
    }

    #[test]
    fn prepare_transcript_classifies_stop_phrase_and_whitespace_consistently() {
        assert_eq!(
            prepare_transcript(
                "stop dictation.".into(),
                Some("stop dictation"),
                OutputTarget::Paste
            ),
            PreparedTranscript::StopPhraseOnly
        );
        assert_eq!(
            prepare_transcript("   \n\t ".into(), None, OutputTarget::Paste),
            PreparedTranscript::Empty
        );
        assert_eq!(
            prepare_transcript("  hello world  ".into(), None, OutputTarget::Paste),
            PreparedTranscript::Ready("hello world".into())
        );
        assert_eq!(
            prepare_transcript(
                "hello world, stop dictation.".into(),
                Some("stop dictation"),
                OutputTarget::Paste
            ),
            PreparedTranscript::Ready("hello world".into())
        );
        // Service preserves raw whitespace without trimming.
        assert_eq!(
            prepare_transcript("  hi  ".into(), None, OutputTarget::Service),
            PreparedTranscript::Ready("  hi  ".into())
        );
    }

    #[test]
    fn yolo_mode_overrides_copy_only_while_rescued_captures_always_copy() {
        assert_eq!(
            InsertPlan::decide(OutputTarget::Paste, true, true, false),
            Some(InsertPlan::Paste {
                send: true,
                standalone: false
            }),
            "YOLO mode pastes and sends even while Copy dictation only is on"
        );
        assert_eq!(
            InsertPlan::decide(OutputTarget::Paste, false, true, false),
            Some(InsertPlan::CopyOnly)
        );
        assert_eq!(
            InsertPlan::decide(OutputTarget::CopyOnlyPaste, true, false, false),
            Some(InsertPlan::CopyOnly),
            "rescued captures always copy and never YOLO-send"
        );
        assert_eq!(
            InsertPlan::decide(OutputTarget::RawCopyOnlyPaste, true, false, false),
            Some(InsertPlan::CopyOnly)
        );
        assert_eq!(
            InsertPlan::decide(OutputTarget::RawPaste, true, true, false),
            Some(InsertPlan::CopyOnly),
            "raw dictations never YOLO-send, so Copy dictation only copies them"
        );
        assert_eq!(
            InsertPlan::decide(OutputTarget::Print, true, true, false),
            None
        );
    }

    #[test]
    fn empty_processed_output_cancels_pending_without_signing_or_inserting() {
        let mut adapter = MockAdapter::default();
        let outcome = deliver_with_flags(
            input(OutputTarget::Paste, "   \t "),
            None,
            &mut adapter,
            None,
            "Sent from Hex",
            true,
            false,
            false,
            |_, _| true,
        )
        .unwrap();

        assert_eq!(outcome, DeliveryOutcome::EmptyOutput);
        assert!(adapter.cancelled);
        assert!(adapter.calls.is_empty());
        assert!(adapter.remembered.is_empty());
    }

    #[test]
    fn voice_prompt_nothing_cancels_pending_and_skips_output_and_history() {
        let (history, dir) = temp_history("nothing");
        let mut req = input(OutputTarget::Paste, "");
        req.nothing = true;
        let mut adapter = MockAdapter::default();

        let outcome = deliver_with_flags(
            req,
            Some(&history),
            &mut adapter,
            None,
            "Sent from Hex",
            true,
            false,
            false,
            |_, _| true,
        )
        .unwrap();

        assert_eq!(outcome, DeliveryOutcome::VoicePromptNothing);
        assert!(adapter.cancelled);
        assert!(adapter.calls.is_empty());
        assert!(adapter.remembered.is_empty());
        assert!(history.recent(5).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signature_signs_normal_paste_once_and_skips_raw_and_print() {
        for (target, expected_text, expected_signed, expected_plan) in [
            (
                OutputTarget::Paste,
                "ship it\nSent from Hex",
                true,
                Some(InsertPlan::Paste {
                    send: false,
                    standalone: true,
                }),
            ),
            (
                OutputTarget::CopyOnlyPaste,
                "ship it\nSent from Hex",
                true,
                Some(InsertPlan::CopyOnly),
            ),
            (
                OutputTarget::RawPaste,
                "ship it",
                false,
                Some(InsertPlan::Paste {
                    send: false,
                    standalone: false,
                }),
            ),
            (OutputTarget::Print, "ship it", false, None),
            (OutputTarget::Translate, "ship it", false, None),
        ] {
            let mut adapter = MockAdapter::default();
            let outcome = deliver_with_flags(
                input(target, "ship it"),
                None,
                &mut adapter,
                None,
                "Sent from Hex",
                true,
                false,
                false,
                |_, _| false,
            )
            .unwrap();
            assert_eq!(
                outcome,
                DeliveryOutcome::Delivered {
                    text: expected_text.to_owned(),
                    sent: false,
                    copied: matches!(expected_plan, Some(InsertPlan::CopyOnly)),
                    signed: expected_signed,
                    recorded: None,
                }
            );
            match expected_plan {
                Some(plan) => {
                    assert_eq!(adapter.calls, vec![(expected_text.to_owned(), plan)]);
                    assert_eq!(
                        adapter.remembered,
                        vec![(
                            LastDictation::new(expected_text.to_owned(), expected_signed),
                            false
                        )]
                    );
                }
                None => {
                    assert!(adapter.calls.is_empty());
                    assert!(adapter.remembered.is_empty());
                }
            }
        }
    }

    #[test]
    fn a_same_line_signature_ends_the_pasted_message() {
        let mut adapter = MockAdapter::default();
        let outcome = deliver_with_flags(
            input(OutputTarget::Paste, "see you soon"),
            None,
            &mut adapter,
            None,
            "x",
            true,
            true,
            false,
            |_, _| false,
        )
        .unwrap();

        assert_eq!(
            outcome,
            DeliveryOutcome::Delivered {
                text: "see you soon x".to_owned(),
                sent: false,
                copied: false,
                signed: true,
                recorded: None,
            }
        );
        assert_eq!(
            adapter.calls,
            vec![(
                "see you soon x".to_owned(),
                InsertPlan::Paste {
                    send: false,
                    standalone: true,
                }
            )]
        );
    }

    #[test]
    fn clipboard_phrase_quotes_the_clipboard_before_signing_and_skips_raw() {
        for (target, expected_text, reads) in [
            (
                OutputTarget::Paste,
                "fix \"panic at main.rs:4\" now\nSent from Hex",
                1,
            ),
            (
                OutputTarget::CopyOnlyPaste,
                "fix \"panic at main.rs:4\" now\nSent from Hex",
                1,
            ),
            (OutputTarget::Print, "fix \"panic at main.rs:4\" now", 1),
            (OutputTarget::RawPaste, "fix my clipboard now", 0),
            (OutputTarget::RawPrint, "fix my clipboard now", 0),
            (OutputTarget::Translate, "fix my clipboard now", 0),
        ] {
            let mut adapter = MockAdapter {
                clipboard: Some("panic at main.rs:4\n"),
                ..Default::default()
            };
            let outcome = deliver_with_flags(
                input(target, "fix my clipboard now"),
                None,
                &mut adapter,
                Some(crate::dictation::clipboard_phrase::DEFAULT_PHRASE),
                "Sent from Hex",
                true,
                false,
                false,
                |_, _| false,
            )
            .unwrap();
            let DeliveryOutcome::Delivered { text, .. } = outcome else {
                panic!("{target:?} delivered nothing");
            };
            assert_eq!(text, expected_text, "{target:?}");
            assert_eq!(adapter.clipboard_reads, reads, "{target:?}");
            if target.inserts() {
                assert_eq!(adapter.calls[0].0, expected_text, "{target:?}");
            }
        }
    }

    #[test]
    fn clipboard_phrase_off_or_absent_never_reads_the_clipboard() {
        for (phrase, text) in [
            (None, "fix my clipboard now"),
            (
                Some(crate::dictation::clipboard_phrase::DEFAULT_PHRASE),
                "fix it now",
            ),
        ] {
            let mut adapter = MockAdapter {
                clipboard: Some("copied"),
                ..Default::default()
            };
            let outcome = deliver_with_flags(
                input(OutputTarget::Paste, text),
                None,
                &mut adapter,
                phrase,
                "",
                false,
                false,
                false,
                |_, _| false,
            )
            .unwrap();
            let DeliveryOutcome::Delivered { text: pasted, .. } = outcome else {
                panic!("nothing delivered");
            };
            assert_eq!(pasted, text);
            assert_eq!(adapter.clipboard_reads, 0);
        }
    }

    #[test]
    fn an_empty_clipboard_leaves_the_phrase_as_spoken() {
        let mut adapter = MockAdapter::default();
        let outcome = deliver_with_flags(
            input(OutputTarget::Paste, "fix my clipboard now"),
            None,
            &mut adapter,
            Some(crate::dictation::clipboard_phrase::DEFAULT_PHRASE),
            "",
            false,
            false,
            false,
            |_, _| false,
        )
        .unwrap();
        let DeliveryOutcome::Delivered { text, .. } = outcome else {
            panic!("nothing delivered");
        };
        assert_eq!(text, "fix my clipboard now");
        assert_eq!(adapter.clipboard_reads, 1);
    }

    #[test]
    fn failed_insert_records_history_and_keeps_text_for_paste_last() {
        let (history, dir) = temp_history("failed-insert");
        let mut adapter = MockAdapter {
            fail_with: Some("couldn't switch back"),
            ..Default::default()
        };

        let error = deliver_with_flags(
            input(OutputTarget::Paste, "keep this"),
            Some(&history),
            &mut adapter,
            None,
            "Sent from Hex",
            true,
            false,
            false,
            |_, _| false,
        )
        .unwrap_err();

        assert_eq!(error, "couldn't switch back");
        let (last, recorded) = adapter.remembered.pop().unwrap();
        assert!(recorded, "a failed paste is still kept in History");
        assert_eq!(last.text(), "keep this\nSent from Hex");
        assert!(last.standalone());
        let entries = history.recent(5);
        assert_eq!(entries.len(), 1);
        assert_eq!(Some(entries[0].id), last.entry());
        assert_eq!(entries[0].final_text, "keep this\nSent from Hex");
        assert_eq!(entries[0].kind, HistoryKind::Dictation);

        // A later dictation that pastes doesn't take the kept one's place.
        let mut ok = MockAdapter::default();
        deliver_with_flags(
            input(OutputTarget::Paste, "next one"),
            Some(&history),
            &mut ok,
            None,
            "",
            false,
            false,
            false,
            |_, _| false,
        )
        .unwrap();
        assert_eq!(history.recent(5).len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_insert_without_history_still_keeps_text_for_paste_last() {
        let mut adapter = MockAdapter {
            fail_with: Some("clipboard changed"),
            ..Default::default()
        };
        deliver_with_flags(
            input(OutputTarget::Paste, "keep this"),
            None,
            &mut adapter,
            None,
            "",
            false,
            false,
            false,
            |_, _| false,
        )
        .unwrap_err();
        assert_eq!(
            adapter.remembered,
            vec![(LastDictation::new("keep this".into(), false), false)]
        );
    }

    #[test]
    fn paste_last_follows_a_replace_on_the_kept_entry() {
        let (history, dir) = temp_history("paste-last-replace");
        let mut adapter = MockAdapter::default();
        deliver_with_flags(
            input(OutputTarget::Paste, "we ship friday"),
            Some(&history),
            &mut adapter,
            None,
            "",
            false,
            false,
            false,
            |_, _| false,
        )
        .unwrap();
        let (last, recorded) = adapter.remembered.pop().unwrap();
        assert!(recorded);
        let id = last.entry().unwrap();
        assert_eq!(
            current_last(Some(&last), Some(&history)).unwrap().text(),
            "we ship friday"
        );

        history
            .replace_text(
                id,
                crate::history::Transcript {
                    text: "we ship Thursday".into(),
                    model: None,
                    language: None,
                },
            )
            .unwrap();
        assert_eq!(
            current_last(Some(&last), Some(&history)).unwrap().text(),
            "we ship Thursday"
        );
        assert_eq!(current_last(Some(&last), None), Some(last.clone()));

        // Use this version back to the original pastes what was kept.
        assert!(history.restore_version(id, 0).unwrap());
        assert_eq!(
            current_last(Some(&last), Some(&history)),
            Some(last.clone())
        );

        history.delete(id).unwrap();
        assert_eq!(current_last(Some(&last), Some(&history)), Some(last));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paste_last_keeps_a_long_dictation_history_shortened() {
        let (history, dir) = temp_history("paste-last-long");
        let mut adapter = MockAdapter::default();
        let long = "word ".repeat(4_000);
        deliver_with_flags(
            input(OutputTarget::Paste, &long),
            Some(&history),
            &mut adapter,
            None,
            "Sent from Hex",
            true,
            false,
            false,
            |_, _| false,
        )
        .unwrap();
        let (last, recorded) = adapter.remembered.pop().unwrap();
        assert!(recorded && last.standalone() && last.text().len() > 16 * 1024);
        // History keeps only its first 16 KiB, but nothing was replaced.
        assert_eq!(current_last(Some(&last), Some(&history)), Some(last));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn printed_and_sent_dictations_record_expected_history_kinds() {
        let (history, dir) = temp_history("history-kinds");

        let mut adapter = MockAdapter::default();
        deliver_with_flags(
            input(OutputTarget::Paste, "sent"),
            Some(&history),
            &mut adapter,
            None,
            "",
            false,
            false,
            true, // CopyOnly enabled, but YOLO overrides it
            |_, _| true,
        )
        .unwrap();
        assert_eq!(
            adapter.calls[0].1,
            InsertPlan::Paste {
                send: true,
                standalone: false
            }
        );
        assert!(adapter.remembered[0].1);

        let mut print_adapter = MockAdapter::default();
        deliver_with_flags(
            input(OutputTarget::Print, "printed"),
            Some(&history),
            &mut print_adapter,
            None,
            "",
            false,
            false,
            false,
            |_, _| true,
        )
        .unwrap();
        assert!(print_adapter.calls.is_empty());
        assert!(print_adapter.remembered.is_empty());

        let mut translation = MockAdapter::default();
        let outcome = deliver_with_flags(
            input(OutputTarget::Translate, "raw"),
            Some(&history),
            &mut translation,
            None,
            "Sent from Hex",
            true,
            true,
            true,
            |_, _| true,
        )
        .unwrap();
        assert!(matches!(
            outcome,
            DeliveryOutcome::Delivered { ref text, sent: false, copied: false, signed: false, recorded: None }
                if text == "raw"
        ));
        assert!(translation.calls.is_empty() && translation.remembered.is_empty());

        let entries = history.search("");
        assert_eq!(entries.len(), 2);
        let kinds: Vec<_> = entries.iter().map(|entry| entry.kind).collect();
        assert!(kinds.contains(&HistoryKind::Send));
        assert!(kinds.contains(&HistoryKind::Printed));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_paste_last_prefers_memory_then_recovered_else_canonical_error() {
        let mem = LastDictation::new("in memory".into(), false);
        let rec = LastDictation::new("recovered".into(), true);
        assert_eq!(resolve_paste_last(Some(&mem), Some(rec.clone())), Ok(mem));
        assert_eq!(resolve_paste_last(None, Some(rec.clone())), Ok(rec));
        assert_eq!(resolve_paste_last(None, None), Err(NO_LAST_DICTATION_ERROR));
    }
}
