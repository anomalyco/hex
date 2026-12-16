//! Bounded, canonical hotword context for Console dictation requests.
//!
//! Only saved vocabulary `term` strings and the current capture's own
//! Words-on-screen terms are considered. Never include "sounds like"
//! spellings, replacements, history, caret text, or transformations here.
//! The same helpers run on every host: the settings-derived list is pinned
//! when a capture starts, and an already-running Words-on-screen read for
//! that capture may add its terms at submission.

use crate::app_settings::{AppSettings, DictationProcessingSettings};
use crate::dictation::context::ContextSnapshot;
use crate::dictation::vocabulary::{self, VocabularyEntry};

/// Most canonical terms one Console request carries.
pub(crate) const MAX_HOTWORD_TERMS: usize = 128;
/// Most UTF-8 bytes of joined hotword-list text (newline-separated terms).
pub(crate) const MAX_HOTWORD_LIST_BYTES: usize = 4 * 1024;

/// One capture's pinned canonical hotword list, in priority order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Hotwords {
    terms: Vec<String>,
}

impl Hotwords {
    /// Builds the bounded list from a mode's vocabulary first, the shared
    /// vocabulary second, and any already-available screen terms last.
    ///
    /// Entries are trimmed, whitespace-collapsed, and deduplicated
    /// case-insensitively while keeping the first canonical spelling. Only
    /// each entry's `term` is read; `sounds_like` spellings are ignored.
    pub(crate) fn from_sources(
        mode: &[VocabularyEntry],
        shared: &[VocabularyEntry],
        screen: &[String],
    ) -> Self {
        let mut hotwords = Self::default();
        for entry in mode {
            if !hotwords.push(&entry.term) {
                return hotwords;
            }
        }
        for entry in shared {
            if !hotwords.push(&entry.term) {
                return hotwords;
            }
        }
        hotwords.extend_screen(screen);
        hotwords
    }

    /// Appends canonical screen terms that are already available for this
    /// capture, keeping the existing list and bounds. Never reads the screen
    /// or saves anything.
    pub(crate) fn extend_screen(&mut self, screen: &[String]) {
        for term in screen {
            if !self.push(term) {
                break;
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// The newline-separated canonical list sent inside `<hotwords>`.
    pub(crate) fn list_text(&self) -> String {
        self.terms.join("\n")
    }

    /// Returns false once the term or byte cap is reached, so later
    /// lower-priority terms never displace earlier ones.
    fn push(&mut self, raw: &str) -> bool {
        let term = vocabulary::clean(raw);
        if term.is_empty() {
            return true;
        }
        let key = term.to_lowercase();
        if self.terms.iter().any(|kept| kept.to_lowercase() == key) {
            return true;
        }
        if self.terms.len() >= MAX_HOTWORD_TERMS {
            return false;
        }
        let bytes = self.list_byte_len();
        let separator = usize::from(!self.terms.is_empty());
        if bytes + separator + term.len() > MAX_HOTWORD_LIST_BYTES {
            return false;
        }
        self.terms.push(term);
        true
    }

    fn list_byte_len(&self) -> usize {
        self.terms.iter().map(String::len).sum::<usize>() + self.terms.len().saturating_sub(1)
    }
}

/// The active mode and shared vocabulary from the listener's settings
/// snapshot at capture start. Cloning this pins later settings edits away
/// from a capture that already started.
#[derive(Clone, Debug, Default)]
pub(crate) struct HotwordSources {
    processing: DictationProcessingSettings,
    shared: Vec<VocabularyEntry>,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl HotwordSources {
    pub(crate) fn from_settings(settings: &AppSettings) -> Self {
        Self {
            processing: settings.dictation_processing.clone(),
            shared: settings.vocabulary.clone(),
        }
    }

    /// Pins the canonical list for `context` (the mode picked by a shortcut,
    /// website, or application at this capture's start). The shared list
    /// follows the active mode's list; screen terms are added later only
    /// when this capture already has them.
    pub(crate) fn pin(&self, context: &ContextSnapshot) -> Hotwords {
        let mode = crate::dictation::processor::Profiles::from_settings(&self.processing)
            .vocabulary_for(context);
        Hotwords::from_sources(&mode, &self.shared, &[])
    }
}

/// macOS reads the already-applied mode profiles and shared vocabulary at the
/// shortcut press, matching the settings snapshot the rest of the capture
/// uses. This pins the list before later settings or mode changes apply.
#[cfg(target_os = "macos")]
pub(crate) fn pin_from_runtime(context: &ContextSnapshot) -> Hotwords {
    let mode = crate::dictation::config::dictation_profiles().vocabulary_for(context);
    let shared = crate::dictation::vocabulary::entries();
    Hotwords::from_sources(&mode, &shared, &[])
}

/// The exact text part for a non-empty canonical hotword list. The wording
/// is guidance for the transcription model's output spelling, not local ASR
/// decoding bias.
pub(crate) fn context_text(list: &str) -> String {
    format!(
        "<TRANSCRIPTION_CONTEXT>\nThe following hotwords are canonical spellings of terms that may occur\nin the audio. When a corresponding term is actually spoken, transcribe it\nwith the exact spelling below. Never insert a hotword that was not spoken.\n\n<hotwords>\n{list}\n</hotwords>\n</TRANSCRIPTION_CONTEXT>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(term: &str, sounds_like: &[&str]) -> VocabularyEntry {
        VocabularyEntry {
            term: term.into(),
            sounds_like: sounds_like.iter().map(|text| (*text).into()).collect(),
        }
    }

    #[test]
    fn canonical_terms_are_ordered_deduped_and_ignore_sounds_like() {
        let mode = vec![
            entry("  Mode Term  ", &["mode sound", "CANARY-SOUNDS-LIKE"]),
            entry("   ", &["empty sound"]),
            entry("SharedTerm", &["shared mode spelling"]),
        ];
        let shared = vec![
            entry("sharedterm", &["lower duplicate"]),
            entry("Shared Second", &["second sound"]),
            entry("", &["blank sound"]),
        ];
        let screen = vec![
            "Mode Term".into(),
            "Screen Name".into(),
            "shared second".into(),
        ];
        let before_mode = mode.clone();
        let before_shared = shared.clone();

        let hotwords = Hotwords::from_sources(&mode, &shared, &screen);
        assert_eq!(
            hotwords.terms,
            ["Mode Term", "SharedTerm", "Shared Second", "Screen Name"]
        );
        assert_eq!(
            hotwords.list_text(),
            "Mode Term\nSharedTerm\nShared Second\nScreen Name"
        );
        let list = hotwords.list_text();
        for forbidden in [
            "mode sound",
            "CANARY-SOUNDS-LIKE",
            "empty sound",
            "shared mode spelling",
            "lower duplicate",
            "second sound",
            "blank sound",
            "sounds_like",
        ] {
            assert!(
                !list.contains(forbidden),
                "{forbidden:?} leaked into {list:?}"
            );
        }
        // Saved vocabulary is never mutated while computing a capture's list.
        assert_eq!(mode, before_mode);
        assert_eq!(shared, before_shared);
    }

    #[test]
    fn screen_terms_extend_without_displacing_pinned_terms() {
        let mut hotwords =
            Hotwords::from_sources(&[entry("Pinned", &[])], &[entry("Shared", &[])], &[]);
        hotwords.extend_screen(&[
            "shared".into(),
            "  Screen  ".into(),
            "Pinned".into(),
            "Other Screen".into(),
        ]);
        assert_eq!(
            hotwords.terms,
            ["Pinned", "Shared", "Screen", "Other Screen"]
        );
    }

    #[test]
    fn caps_stop_at_128_terms_and_four_kib_without_splitting_utf8() {
        let many: Vec<_> = (0..140)
            .map(|index| entry(&format!("term {index}"), &[]))
            .collect();
        let capped = Hotwords::from_sources(&many, &[], &[]);
        assert_eq!(capped.terms.len(), MAX_HOTWORD_TERMS);
        assert_eq!(capped.terms[0], "term 0");
        assert_eq!(capped.terms[MAX_HOTWORD_TERMS - 1], "term 127");

        // Each term is 64 characters and 186 UTF-8 bytes: 21 terms plus 20
        // newlines fit in 4096 bytes (3926), while the 22nd would need 4113.
        let terms: Vec<_> = (0..40)
            .map(|index| entry(&format!("{index:03}{}", "界".repeat(61)), &[]))
            .collect();
        assert_eq!(terms[0].term.len(), 186);
        let capped = Hotwords::from_sources(&terms, &[], &[]);
        let list = capped.list_text();
        assert_eq!(capped.terms.len(), 21);
        assert_eq!(list.len(), 21 * 186 + 20);
        assert!(list.len() <= MAX_HOTWORD_LIST_BYTES);
        assert!(std::str::from_utf8(list.as_bytes()).is_ok());
        // Every kept term is whole: no trailing partial UTF-8 sequence.
        for term in &capped.terms {
            assert_eq!(term.len(), 186);
            assert_eq!(term.chars().count(), 64);
        }
        // The next whole term would exceed 4096 bytes and is never split in.
        assert!(list.len() + 1 + terms[0].term.len() > MAX_HOTWORD_LIST_BYTES);
    }

    #[test]
    fn active_mode_vocabulary_precedes_shared_vocabulary() {
        use crate::app_settings::{AppSettings, DictationMode, DictationProcessingSettings};
        let mut settings = AppSettings {
            vocabulary: vec![
                entry("Shared One", &["shared sound"]),
                entry("Shared Two", &[]),
            ],
            dictation_processing: DictationProcessingSettings {
                modes: vec![DictationMode {
                    name: "Chat".into(),
                    vocabulary: vec![entry("Mode One", &["mode sound"]), entry("shared one", &[])],
                    ..DictationMode::default()
                }],
                ..DictationProcessingSettings::default()
            },
            ..AppSettings::default()
        };
        let sources = HotwordSources::from_settings(&settings);
        let context = ContextSnapshot {
            mode: Some("Chat".into()),
            ..ContextSnapshot::default()
        };
        let hotwords = sources.pin(&context);
        assert_eq!(hotwords.terms, ["Mode One", "shared one", "Shared Two"]);
        let shared_hotwords = sources.pin(&ContextSnapshot::default());
        assert_eq!(shared_hotwords.terms, ["Shared One", "Shared Two"]);
        // Changing settings after pinning does not rewrite the pinned list.
        let pinned = sources.pin(&context);
        settings.vocabulary = vec![entry("Changed Later", &[])];
        assert_eq!(pinned.terms, ["Mode One", "shared one", "Shared Two"]);
    }

    #[test]
    fn context_text_matches_the_exact_preview_shape() {
        let text =
            context_text("anomalyco/hex\nlabs.console_dictation\nOpenCode\nDeepSeek V4.1 Flash");
        assert_eq!(
            text,
            "<TRANSCRIPTION_CONTEXT>\nThe following hotwords are canonical spellings of terms that may occur\nin the audio. When a corresponding term is actually spoken, transcribe it\nwith the exact spelling below. Never insert a hotword that was not spoken.\n\n<hotwords>\nanomalyco/hex\nlabs.console_dictation\nOpenCode\nDeepSeek V4.1 Flash\n</hotwords>\n</TRANSCRIPTION_CONTEXT>"
        );
    }
}
