//! Meeting notes and chapters read from a plain-text answer.
//!
//! Apple's permissive guardrails apply only when the on-device model writes
//! a plain string; guided generation keeps the default guardrails, which
//! refuse many ordinary meetings (#4374). When a guided call is refused,
//! the Apple Intelligence adapter asks again for plain labeled lines in the
//! format [`Shape::format`] describes, and [`Shape`]'s parsers read them
//! back. An answer missing a field reads as `None`, so the caller keeps the
//! original refusal rather than saving something half-written.

use std::time::{Duration, Instant};

use super::{GeneratedChapter, GeneratedNotes, GenerationError};

/// Runs `guided` with `timeout`; when it is refused, asks `text` once for a
/// plain answer in `shape`'s format within the time left and reads it with
/// `parse`. A refused or unreadable retry keeps the refusal; any other
/// guided outcome is returned as it is.
pub(crate) fn after_refusal<T>(
    instructions: &str,
    timeout: Duration,
    shape: Shape,
    guided: impl FnOnce(Duration) -> Result<T, GenerationError>,
    text: impl FnOnce(&str, Duration) -> Result<String, GenerationError>,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Result<T, GenerationError> {
    let started = Instant::now();
    match guided(timeout) {
        Err(GenerationError::Refused) => {}
        other => return other,
    }
    let remaining = timeout.saturating_sub(started.elapsed());
    if remaining.is_zero() {
        return Err(GenerationError::Refused);
    }
    let answer = text(&shape.instructions(instructions), remaining)?;
    parse(&answer).ok_or(GenerationError::Refused)
}

/// What a plain-text retry asks the model to write.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Shape {
    Notes,
    Title,
    Chapter,
    ChapterLines,
}

impl Shape {
    /// The answer format appended to the guided call's instructions. Each
    /// line restates the guided field's description, which a plain-text
    /// answer otherwise never sees.
    pub(crate) fn format(self) -> &'static str {
        match self {
            Self::Notes => {
                "Answer with exactly two lines and nothing else:\n\
                 Title: a short, specific meeting title of at most eight words, without dates or the word meeting\n\
                 Summary: at most two short sentences on what the meeting covered and concluded"
            }
            Self::Title => {
                "Answer with exactly one line and nothing else:\n\
                 Title: a short, specific meeting title of at most eight words, without dates or the word meeting"
            }
            Self::Chapter => {
                "Answer with exactly three lines and nothing else:\n\
                 Title: a short name of two to five words for what the new lines are about, lowercase except names, without the word meeting\n\
                 Summary: one short sentence on what the new lines cover\n\
                 Same topic: yes when the new lines are still about the current chapter, no when the conversation moved to a different topic"
            }
            Self::ChapterLines => {
                "Answer with exactly one line and nothing else:\n\
                 Lines: the L numbers of every line about the chapter after, in order, separated by commas"
            }
        }
    }

    /// The instructions for a plain-text retry of a guided call.
    pub(crate) fn instructions(self, instructions: &str) -> String {
        format!("{instructions}\n\n{}", self.format())
    }
}

pub(crate) fn notes(answer: &str) -> Option<GeneratedNotes> {
    Some(GeneratedNotes {
        title: field(answer, "title")?,
        summary: field(answer, "summary")?,
        written_by: None,
    })
}

pub(crate) fn title(answer: &str) -> Option<String> {
    field(answer, "title")
}

pub(crate) fn chapter(answer: &str) -> Option<GeneratedChapter> {
    let same_topic = match field(answer, "same topic")?
        .trim_end_matches('.')
        .to_lowercase()
        .as_str()
    {
        "yes" | "true" => true,
        "no" | "false" => false,
        _ => return None,
    };
    Some(GeneratedChapter {
        title: field(answer, "title")?,
        summary: field(answer, "summary")?,
        same_topic,
    })
}

/// The L numbers on the `Lines:` line, reading `L12`, `12` and ranges like
/// `12-14`. `None` when the line is missing or names something else.
pub(crate) fn chapter_lines(answer: &str) -> Option<Vec<i64>> {
    let value = field(answer, "lines")?;
    let mut lines = Vec::new();
    for item in value.split([',', ' ', ';']).filter(|item| !item.is_empty()) {
        let item = item.trim_end_matches('.');
        if item.eq_ignore_ascii_case("and") {
            continue;
        }
        match item.split_once(['-', '–']) {
            Some((first, last)) => {
                let (first, last) = (number(first)?, number(last)?);
                if last < first || last - first > 1_000 {
                    return None;
                }
                lines.extend(first..=last);
            }
            None => lines.push(number(item)?),
        }
    }
    Some(lines)
}

fn number(text: &str) -> Option<i64> {
    let text = text.trim();
    let digits = text
        .strip_prefix('L')
        .or_else(|| text.strip_prefix('l'))
        .unwrap_or(text);
    digits.parse().ok()
}

/// The text after `label:` on the first line that starts with it, ignoring
/// case and markdown emphasis or bullets, with surrounding quotes removed.
/// `None` when no line has the label or its value is empty.
fn field(answer: &str, label: &str) -> Option<String> {
    answer.lines().find_map(|line| {
        let line = line
            .trim()
            .trim_start_matches(['-', '*', '#', '•', ' '])
            .replace("**", "");
        let (name, value) = line.split_once(':')?;
        if !name.trim().eq_ignore_ascii_case(label) {
            return None;
        }
        let value = value
            .trim()
            .trim_matches(['"', '“', '”', '*', '_', '`'])
            .trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_refusal_is_retried_as_plain_text() {
        let timeout = Duration::from_secs(5);
        let never = |_: &str, _: Duration| -> Result<String, GenerationError> {
            panic!("only a refusal is retried")
        };
        let guided = after_refusal(
            "i",
            timeout,
            Shape::Title,
            |_| Ok("Plan".into()),
            never,
            title,
        );
        assert_eq!(guided, Ok("Plan".into()));
        let failed = after_refusal(
            "i",
            timeout,
            Shape::Title,
            |_| Err::<String, _>(GenerationError::ContextWindow),
            never,
            title,
        );
        assert_eq!(failed, Err(GenerationError::ContextWindow));

        let retried = after_refusal(
            "Name it.",
            timeout,
            Shape::Title,
            |_| Err(GenerationError::Refused),
            |instructions, remaining| {
                assert_eq!(instructions, Shape::Title.instructions("Name it."));
                assert!(remaining <= timeout);
                Ok("Title: Vendor contract".into())
            },
            title,
        );
        assert_eq!(retried, Ok("Vendor contract".into()));

        let unreadable = after_refusal(
            "i",
            timeout,
            Shape::Title,
            |_| Err(GenerationError::Refused),
            |_, _| Ok("I can't help with that.".into()),
            title,
        );
        assert_eq!(unreadable, Err(GenerationError::Refused));
        let timed_out = after_refusal(
            "i",
            timeout,
            Shape::Title,
            |_| Err(GenerationError::Refused),
            |_, _| Err(GenerationError::Failed("timed out".into())),
            title,
        );
        assert_eq!(timed_out, Err(GenerationError::Failed("timed out".into())));
    }

    #[test]
    fn notes_are_read_from_labeled_lines() {
        let notes = notes("Title: Q3 launch plan\nSummary: The team set dates. Ana owns the docs.")
            .unwrap();
        assert_eq!(notes.title, "Q3 launch plan");
        assert_eq!(notes.summary, "The team set dates. Ana owns the docs.");
        let decorated =
            notes_or_panic("**Title:** \"Budget review\"\n- **Summary:** Costs were cut.");
        assert_eq!(decorated.title, "Budget review");
        assert_eq!(decorated.summary, "Costs were cut.");
        assert_eq!(
            title("Sure.\ntitle: Hiring sync").as_deref(),
            Some("Hiring sync")
        );
    }

    fn notes_or_panic(answer: &str) -> GeneratedNotes {
        notes(answer).expect(answer)
    }

    #[test]
    fn an_answer_missing_a_field_is_not_used() {
        assert_eq!(notes("Title: Launch plan"), None);
        assert_eq!(notes("Summary: Dates set."), None);
        assert_eq!(notes("Title:\nSummary: Dates set."), None);
        assert_eq!(title("I can't help with that."), None);
        assert_eq!(chapter("Title: pricing\nSummary: Prices rose."), None);
        assert_eq!(
            chapter("Title: pricing\nSummary: Prices rose.\nSame topic: maybe"),
            None
        );
        assert_eq!(chapter_lines("I can't help with that."), None);
        assert_eq!(chapter_lines("Lines: the second half"), None);
    }

    #[test]
    fn a_chapter_reads_its_topic_decision() {
        let chapter =
            chapter("Title: hiring plan\nSummary: Two roles open in May.\nSame topic: No.")
                .unwrap();
        assert_eq!(chapter.title, "hiring plan");
        assert_eq!(chapter.summary, "Two roles open in May.");
        assert!(!chapter.same_topic);
        assert!(
            super::chapter("Title: a\nSummary: b\nSame topic: yes")
                .unwrap()
                .same_topic
        );
    }

    #[test]
    fn chapter_lines_read_numbers_and_ranges() {
        assert_eq!(chapter_lines("Lines: 12, 13, 14"), Some(vec![12, 13, 14]));
        assert_eq!(chapter_lines("Lines: L3, L4 and L7."), Some(vec![3, 4, 7]));
        assert_eq!(
            chapter_lines("Lines: L10-L12, 15"),
            Some(vec![10, 11, 12, 15])
        );
        assert_eq!(chapter_lines("Lines: 9-2"), None);
    }

    #[test]
    fn every_format_names_the_labels_its_parser_reads() {
        for (shape, labels) in [
            (Shape::Notes, &["Title:", "Summary:"][..]),
            (Shape::Title, &["Title:"][..]),
            (Shape::Chapter, &["Title:", "Summary:", "Same topic:"][..]),
            (Shape::ChapterLines, &["Lines:"][..]),
        ] {
            let instructions = shape.instructions("You title meetings.");
            assert!(instructions.starts_with("You title meetings.\n\n"));
            for label in labels {
                assert!(
                    shape.format().contains(&format!("\n{label} ")),
                    "{shape:?} {label}"
                );
            }
        }
    }
}
