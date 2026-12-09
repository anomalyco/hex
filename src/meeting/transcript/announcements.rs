//! Lines a call app speaks at meeting start, transcribed as speech.
//!
//! A Slack huddle plays a short text-to-speech announcement ("AI notes and
//! transcription on") when the recording bot joins. The call's own audio
//! track carries it, so it would otherwise read as the first thing a remote
//! speaker said. The announcement is a fixed, short line; matching it exactly
//! keeps ordinary speech that mentions the same words.

use crate::meeting::MeetingSource;

/// How far into a meeting a call app's opening announcement can land.
const WINDOW_MS: u64 = 90_000;

/// What Slack huddles say when transcription starts, punctuation and case
/// aside. The recognizer hears a prefix or suffix of the full sentence as its
/// chunks split it.
const SLACK_ANNOUNCEMENTS: [&str; 3] = [
    "ai notes and transcription",
    "ai notes and transcription on",
    "and transcription on",
];

/// Whether this entry is a call app's transcription announcement, which is
/// nobody's speech.
pub(super) fn is_call_announcement(source: MeetingSource, start_ms: u64, text: &str) -> bool {
    source == MeetingSource::System && start_ms <= WINDOW_MS && is_slack_announcement(text)
}

fn is_slack_announcement(text: &str) -> bool {
    let normalized = normalize(text);
    SLACK_ANNOUNCEMENTS
        .iter()
        .any(|announcement| normalized == *announcement)
}

/// The text's words, lowercased, joined by single spaces: punctuation and
/// casing do not change what was said.
fn normalize(text: &str) -> String {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slack_announcement_spellings_match_however_they_are_punctuated() {
        for text in [
            "AI notes and transcription",
            "AI notes and transcription.",
            " ai notes and transcription on ",
            "And transcription on.",
            "And transcription on!",
        ] {
            assert!(
                is_call_announcement(MeetingSource::System, 4_000, text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_sentence_that_mentions_the_words_is_not_an_announcement() {
        for text in [
            "We keep AI notes and transcription on for every call, so nobody writes them up.",
            "AI notes and transcription on Slack works well.",
            "That is the AI notes and transcription feature.",
        ] {
            assert!(
                !is_call_announcement(MeetingSource::System, 4_000, text),
                "{text:?}"
            );
        }
    }

    #[test]
    fn the_microphone_and_late_remote_speech_are_never_announcements() {
        assert!(!is_call_announcement(
            MeetingSource::Microphone,
            4_000,
            "And transcription on."
        ));
        assert!(!is_call_announcement(
            MeetingSource::System,
            WINDOW_MS + 1,
            "And transcription on."
        ));
    }
}
