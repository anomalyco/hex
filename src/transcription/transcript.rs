//! A transcript with segment and word timings, as every OS's models give it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    pub text: String,
    pub segments: Vec<TranscriptSegment>,
    /// Word timings, when the model produces them.
    #[serde(default)]
    pub words: Vec<TranscriptSegment>,
}

/// A clip's text and the language the model said it heard.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Heard {
    pub text: String,
    /// The model's detected language (a BCP 47 or ISO code), when it reports
    /// one: Whisper, Qwen3-ASR, Cohere Transcribe 2, and SenseVoice do when
    /// no language was asked for; Parakeet, Granite, and Apple Speech never
    /// do ([`crate::transcription::definitions::ModelDefinition::reports_language`]).
    pub language: Option<String>,
    /// The local OCR text that prompted this transcription, when one did.
    pub ocr_prompt: Option<String>,
}

impl Heard {
    pub fn new(text: String, language: Option<String>) -> Self {
        Self {
            text,
            language: language.filter(|language| !language.trim().is_empty()),
            ocr_prompt: None,
        }
    }
}

impl From<String> for Heard {
    fn from(text: String) -> Self {
        Self {
            text,
            language: None,
            ocr_prompt: None,
        }
    }
}

impl From<&str> for Heard {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

/// The one language every piece of a clip was heard in, or `None` when a
/// piece reported none, two disagree, or there are no pieces.
pub fn agreed_language<'a>(languages: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
    let mut agreed: Option<&str> = None;
    for language in languages {
        let language = language?.trim();
        if language.is_empty() {
            return None;
        }
        match agreed {
            Some(previous) if !previous.eq_ignore_ascii_case(language) => return None,
            Some(_) => {}
            None => agreed = Some(language),
        }
    }
    agreed.map(str::to_owned)
}

/// The timing level a caller asked a model for. It is always native: nothing
/// estimates one from text length, chunk boundaries, or the other level.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TimestampLevel {
    /// No timings at all, as every request was before this option existed.
    #[default]
    None,
    Segment,
    Word,
}

impl TimestampLevel {
    /// The value a response names in `timestampGranularity`; `None` adds no
    /// timing fields.
    pub const fn granularity(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Segment => Some("segment"),
            Self::Word => Some("word"),
        }
    }

    /// Whether a model whose finest native timings are `capability` answers
    /// this request at the level asked for. Word timings are never derived
    /// from segments, and a word-timed model still answers a segment request.
    pub const fn supported_by(self, capability: Self) -> bool {
        matches!(
            (self, capability),
            (Self::None, _)
                | (Self::Segment, Self::Segment | Self::Word)
                | (Self::Word, Self::Word)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_agree_on_a_language_only_when_every_one_reports_the_same() {
        assert_eq!(agreed_language([Some("en")]), Some("en".into()));
        assert_eq!(agreed_language([Some("en"), Some("EN")]), Some("en".into()));
        assert_eq!(agreed_language([Some("en"), Some("es")]), None);
        assert_eq!(agreed_language([Some("en"), None]), None);
        assert_eq!(agreed_language([None, Some("en")]), None);
        assert_eq!(agreed_language([Some("en"), Some(" ")]), None);
        assert_eq!(agreed_language(std::iter::empty()), None);
        assert_eq!(Heard::new("hi".into(), Some(String::new())).language, None);
    }

    #[test]
    fn a_request_is_answered_only_at_its_own_level_or_coarser() {
        for capability in [
            TimestampLevel::None,
            TimestampLevel::Segment,
            TimestampLevel::Word,
        ] {
            assert!(
                TimestampLevel::None.supported_by(capability),
                "no timings asks nothing of the model"
            );
        }
        assert!(TimestampLevel::Segment.supported_by(TimestampLevel::Segment));
        assert!(TimestampLevel::Segment.supported_by(TimestampLevel::Word));
        assert!(!TimestampLevel::Segment.supported_by(TimestampLevel::None));
        assert!(TimestampLevel::Word.supported_by(TimestampLevel::Word));
        assert!(
            !TimestampLevel::Word.supported_by(TimestampLevel::Segment),
            "word timings are never cut from segments"
        );
        assert!(!TimestampLevel::Word.supported_by(TimestampLevel::None));
    }

    #[test]
    fn only_a_timed_request_names_a_granularity() {
        assert_eq!(TimestampLevel::None.granularity(), None);
        assert_eq!(TimestampLevel::Segment.granularity(), Some("segment"));
        assert_eq!(TimestampLevel::Word.granularity(), Some("word"));
    }
}
