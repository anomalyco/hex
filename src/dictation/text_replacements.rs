use std::sync::OnceLock;

use regex::{Regex, RegexBuilder};

/// One configured phrase and the text that replaces it.
#[derive(Clone, Debug, Default, serde::Deserialize, Eq, PartialEq, serde::Serialize)]
#[serde(default)]
pub struct TextReplacement {
    pub matched_phrase: String,
    pub output: String,
}

#[derive(Clone)]
struct Rule {
    phrase: String,
    /// The phrase as [`fold_case`] writes it, to rule out a text without
    /// compiling the matcher.
    folded: String,
    /// Compiled the first time a text may hold the phrase: a long vocabulary
    /// is rebuilt for every dictation, and most of it is never in the text.
    matcher: OnceLock<Option<Regex>>,
    output: String,
    /// A protection rule wins its match but writes back exactly the text it
    /// matched, so a replacement rule cannot rewrite a term from inside it.
    protected: bool,
}

impl Rule {
    /// A rule for one phrase; `None` when the phrase is blank. A protection
    /// rule keeps the matched text, so its output is never written.
    fn new(phrase: &str, output: &str, protected: bool) -> Option<Self> {
        let phrase = phrase.trim();
        (!phrase.is_empty()).then(|| Self {
            phrase: phrase.to_string(),
            folded: fold_case(phrase),
            matcher: OnceLock::new(),
            output: output.to_string(),
            protected,
        })
    }

    /// The case-insensitive matcher, or `None` when `folded_text`, the text as
    /// [`fold_case`] writes it, cannot hold the phrase.
    fn matcher_for(&self, folded_text: &str) -> Option<&Regex> {
        if !folded_text.contains(&self.folded) {
            return None;
        }
        self.matcher
            .get_or_init(|| {
                RegexBuilder::new(&regex::escape(&self.phrase))
                    .case_insensitive(true)
                    .unicode(true)
                    .build()
                    .ok()
            })
            .as_ref()
    }
}

struct Candidate {
    start: usize,
    end: usize,
    rule: usize,
}

#[derive(Clone, Default)]
pub(crate) struct ReplacementSet {
    rules: Vec<Rule>,
}

impl ReplacementSet {
    pub(crate) fn new(rules: &[TextReplacement]) -> Self {
        let rules = rules
            .iter()
            .filter_map(|rule| Rule::new(&rule.matched_phrase, &rule.output, false))
            .collect();
        Self { rules }
    }

    /// Adds phrases that take part in the longest-match selection but write
    /// back the text they matched unchanged (replace keeps the original
    /// slice), so a replacement rule cannot rewrite a protected term or
    /// change its casing. Protection comes before the replacement rules, so
    /// it also wins a tie.
    pub(crate) fn protecting(mut self, phrases: &[&str]) -> Self {
        let mut protection = phrases
            .iter()
            .filter_map(|phrase| Rule::new(phrase, "", true))
            .collect::<Vec<_>>();
        protection.append(&mut self.rules);
        self.rules = protection;
        self
    }

    pub(crate) fn replace(&self, text: &str) -> String {
        if self.rules.is_empty() {
            return text.into();
        }
        let folded_text = fold_case(text);
        let mut candidates = self
            .rules
            .iter()
            .enumerate()
            .filter_map(|(rule, replacement)| Some((rule, replacement.matcher_for(&folded_text)?)))
            .flat_map(|(rule, matcher)| {
                phrase_matches(matcher, text).map(move |(start, end)| Candidate {
                    start,
                    end,
                    rule,
                })
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|left, right| {
            (right.end - right.start)
                .cmp(&(left.end - left.start))
                .then_with(|| left.start.cmp(&right.start))
                .then_with(|| left.rule.cmp(&right.rule))
        });
        let mut selected = Vec::<Candidate>::new();
        for candidate in candidates {
            if selected
                .iter()
                .any(|existing| candidate.start < existing.end && existing.start < candidate.end)
            {
                continue;
            }
            selected.push(candidate);
        }
        if selected.is_empty() {
            return text.into();
        }
        selected.sort_by_key(|candidate| candidate.start);

        let mut output = String::with_capacity(text.len());
        let mut cursor = 0;
        let mut capitalize_next = false;
        for (index, candidate) in selected.iter().enumerate() {
            if cursor < candidate.start {
                push_segment(
                    &mut output,
                    &text[cursor..candidate.start],
                    &mut capitalize_next,
                );
            }
            let rule = &self.rules[candidate.rule];
            if rule.protected {
                output.push_str(&text[candidate.start..candidate.end]);
                capitalize_next = false;
                cursor = candidate.end;
                continue;
            }
            let replacement = &rule.output;
            if !replacement.is_empty() {
                push_segment(&mut output, replacement, &mut capitalize_next);
                cursor = candidate.end;
                continue;
            }
            let next_limit = selected
                .get(index + 1)
                .map_or(text.len(), |next| next.start);
            let between = &text[candidate.end..next_limit];
            if at_sentence_start(&output) {
                if text[candidate.start..candidate.end]
                    .chars()
                    .find(|character| character.is_alphabetic())
                    .is_some_and(char::is_uppercase)
                {
                    capitalize_next = true;
                }
                let after_punct = between.trim_start_matches(CLAUSE_PUNCTUATION);
                let after_spaces = after_punct.trim_start_matches(HORIZONTAL_WHITESPACE);
                cursor = candidate.end + (between.len() - after_spaces.len());
                if (after_spaces.is_empty() && next_limit == text.len())
                    || after_spaces.starts_with('\n')
                {
                    trim_trailing_horizontal_spaces(&mut output);
                }
            } else {
                let remaining = text[candidate.end..].trim_start_matches(HORIZONTAL_WHITESPACE);
                if between.starts_with(CLAUSE_PUNCTUATION)
                    || remaining.is_empty()
                    || remaining.starts_with('\n')
                {
                    trim_trailing_horizontal_spaces(&mut output);
                    if output.ends_with(',') {
                        output.pop();
                    }
                    if remaining.is_empty() || remaining.starts_with('\n') {
                        let after_spaces = between.trim_start_matches(HORIZONTAL_WHITESPACE);
                        cursor = candidate.end + (between.len() - after_spaces.len());
                    } else {
                        cursor = candidate.end;
                    }
                } else if output.ends_with(HORIZONTAL_WHITESPACE) {
                    let after_spaces = between.trim_start_matches(HORIZONTAL_WHITESPACE);
                    cursor = candidate.end + (between.len() - after_spaces.len());
                } else {
                    cursor = candidate.end;
                }
            }
        }
        if cursor < text.len() {
            push_segment(&mut output, &text[cursor..], &mut capitalize_next);
        }
        output
    }
}

/// Writes every character the case-insensitive matcher treats as equal the same
/// way, so a phrase it finds in a text is always inside the folded text too.
/// Lowercasing alone is not enough: `ς` and `σ`, or `ſ` and `s`, are equal to
/// the matcher but are all lowercase already. Going through uppercase joins
/// them, and lowercasing first joins `ẞ` with `ß`. It may join more than the
/// matcher does, which only costs a compile.
fn fold_case(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .collect()
}

const HORIZONTAL_WHITESPACE: [char; 2] = [' ', '\t'];
const CLAUSE_PUNCTUATION: [char; 6] = ['.', '!', '?', ',', ';', ':'];
const SENTENCE_ENDINGS: [char; 4] = ['.', '!', '?', '\n'];

fn at_sentence_start(output: &str) -> bool {
    let trimmed = output.trim_end_matches(HORIZONTAL_WHITESPACE);
    trimmed.is_empty() || trimmed.ends_with(SENTENCE_ENDINGS)
}

fn trim_trailing_horizontal_spaces(output: &mut String) {
    let trimmed_len = output.trim_end_matches(HORIZONTAL_WHITESPACE).len();
    output.truncate(trimmed_len);
}

fn push_segment(output: &mut String, segment: &str, capitalize_next: &mut bool) {
    if !*capitalize_next || segment.is_empty() {
        output.push_str(segment);
        if segment.chars().any(|character| !character.is_whitespace()) {
            *capitalize_next = false;
        }
        return;
    }
    let Some((index, character)) = segment
        .char_indices()
        .find(|(_, character)| !character.is_whitespace())
    else {
        output.push_str(segment);
        return;
    };
    output.push_str(&segment[..index]);
    if character.is_lowercase() && at_sentence_start(output) {
        output.extend(character.to_uppercase());
    } else {
        output.push(character);
    }
    output.push_str(&segment[index + character.len_utf8()..]);
    *capitalize_next = false;
}

/// Finds whole-phrase matches. A match rejected for touching a word resumes the
/// search one character later, so an overlapping whole-phrase match is still found.
fn phrase_matches<'a>(
    matcher: &'a Regex,
    text: &'a str,
) -> impl Iterator<Item = (usize, usize)> + 'a {
    let mut from = 0;
    std::iter::from_fn(move || {
        while let Some(matched) = matcher.find_at(text, from) {
            if phrase_boundary(text, matched.start(), matched.end()) {
                from = matched.end();
                return Some((matched.start(), matched.end()));
            }
            from = matched.start()
                + text[matched.start()..]
                    .chars()
                    .next()
                    .map_or(1, char::len_utf8);
        }
        None
    })
}

fn phrase_boundary(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(word_character) && !after.is_some_and(word_character)
}

fn word_character(character: char) -> bool {
    space_delimited_script(character) && (character.is_alphanumeric() || character == '_')
}

/// Scripts that do not put spaces between words, or attach particles to the
/// word they modify. Their characters are Unicode word characters, so a phrase
/// surrounded by them would never look like it stands on its own and
/// replacements inside these sentences would never match.
fn space_delimited_script(character: char) -> bool {
    static UNSPACED: OnceLock<Regex> = OnceLock::new();
    let unspaced = UNSPACED.get_or_init(|| {
        Regex::new(
            r"^[\p{Han}\p{Hiragana}\p{Katakana}\p{Hangul}\p{Thai}\p{Lao}\p{Khmer}\p{Myanmar}\p{Tibetan}]$",
        )
        .expect("the unspaced-script pattern is valid")
    });
    let mut buffer = [0; 4];
    !unspaced.is_match(character.encode_utf8(&mut buffer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(matched_phrase: &str, output: &str) -> TextReplacement {
        TextReplacement {
            matched_phrase: matched_phrase.into(),
            output: output.into(),
        }
    }

    #[test]
    fn replaces_globally_on_unicode_phrase_boundaries_without_disturbing_punctuation() {
        let replacements = ReplacementSet::new(&[
            rule("cafe au lait", "café au lait"),
            rule("open code", "OpenCode"),
            rule("über", "Über"),
        ]);

        assert_eq!(
            replacements.replace("OPEN CODE, open code. café au lait; cafe au lait! ÜBER."),
            "OpenCode, OpenCode. café au lait; café au lait! Über."
        );
        assert_eq!(
            replacements.replace("reopen code, open codes, übercool"),
            "reopen code, open codes, übercool"
        );
    }

    #[test]
    fn replaces_phrases_adjacent_to_unspaced_scripts() {
        let replacements = ReplacementSet::new(&[
            rule("issue", "Issue"),
            rule("open code", "OpenCode"),
            rule("严肃", "严肃"),
            rule("이슈", "issue"),
        ]);

        assert_eq!(replacements.replace("这个issue很重要"), "这个Issue很重要");
        assert_eq!(replacements.replace("用open code写"), "用OpenCode写");
        assert_eq!(replacements.replace("ใช้issueบ่อย"), "ใช้Issueบ่อย");
        assert_eq!(replacements.replace("이슈를 만들었다"), "issue를 만들었다");
        assert_eq!(replacements.replace("issue很重要"), "Issue很重要");
        assert_eq!(replacements.replace("这个很重要issue"), "这个很重要Issue");
        assert_eq!(replacements.replace("issue_id"), "issue_id");
        assert_eq!(replacements.replace("issue2"), "issue2");
        assert_eq!(replacements.replace("reissues"), "reissues");
    }

    #[test]
    fn longest_match_wins_and_replacements_do_not_recurse() {
        let replacements = ReplacementSet::new(&[
            rule("open", "closed"),
            rule("open code", "OpenCode"),
            rule("code then open", "combined"),
            rule("closed", "shut"),
        ]);

        assert_eq!(
            replacements.replace("open code then open"),
            "closed combined"
        );
    }

    #[test]
    fn outputs_do_not_trigger_other_rules_during_the_same_pass() {
        let replacements = ReplacementSet::new(&[
            rule("open code", "OpenCode"),
            rule("alpha", "beta release"),
            rule("beta", "gamma"),
        ]);

        let corrected = replacements.replace("OPEN CODE alpha");
        assert_eq!(corrected, "OpenCode beta release");
        assert_eq!(replacements.replace("beta release"), "gamma release");
    }

    #[test]
    fn a_match_rejected_inside_a_word_does_not_hide_an_overlapping_phrase() {
        let replacements = ReplacementSet::new(&[rule("I I", "I"), rule("the the", "the")]);

        assert_eq!(replacements.replace("Hi I I think so."), "Hi I think so.");
        assert_eq!(
            replacements.replace("Breathe the the air."),
            "Breathe the air."
        );
    }

    #[test]
    fn duplicate_phrases_use_settings_order_deterministically() {
        let replacements = ReplacementSet::new(&[rule("hex", "first"), rule("HEX", "second")]);

        assert_eq!(replacements.replace("hex"), "first");
    }

    #[test]
    fn empty_replacements_delete_phrases_and_collapse_surrounding_spacing_and_punctuation() {
        let replacements =
            ReplacementSet::new(&[rule("um", ""), rule("uh", ""), rule("thank you", "")]);

        assert_eq!(replacements.replace("I um think so."), "I think so.");
        assert_eq!(replacements.replace("I, um, think so."), "I, think so.");
        assert_eq!(replacements.replace("I, um, uh, think so."), "I, think so.");
        assert_eq!(
            replacements.replace("Um, the build passed."),
            "The build passed."
        );
        assert_eq!(
            replacements.replace("Um, uh, the build passed."),
            "The build passed."
        );
        assert_eq!(
            replacements.replace("um, the build passed."),
            "the build passed."
        );
        assert_eq!(replacements.replace("I think so um."), "I think so.");
        assert_eq!(replacements.replace("I think so, um."), "I think so.");
        assert_eq!(replacements.replace("I think so, um"), "I think so");
        assert_eq!(replacements.replace("Thank you."), "");
        assert_eq!(replacements.replace("Hello. Thank you."), "Hello.");
        assert_eq!(
            replacements.replace("Hello. Thank you. The build passed."),
            "Hello. The build passed."
        );
    }

    #[test]
    fn protect_rules_keep_the_matched_text_and_still_win_the_longest_match() {
        let replacements = ReplacementSet::new(&[rule("rost", "Rust")]).protecting(&["Rust"]);
        assert_eq!(replacements.replace("rust on the car"), "rust on the car");
        assert_eq!(replacements.replace("RUST on the car"), "RUST on the car");
        assert_eq!(replacements.replace("push to rost"), "push to Rust");

        let replacements = ReplacementSet::new(&[rule("next", "Next.js")]).protecting(&["Next.js"]);
        assert_eq!(replacements.replace("next.js"), "next.js");
        assert_eq!(replacements.replace("Next.js"), "Next.js");
        assert_eq!(
            replacements.replace("wait for next week"),
            "wait for Next.js week"
        );
    }

    #[test]
    fn a_protect_rule_coexists_with_deletion_rules() {
        let replacements = ReplacementSet::new(&[rule("um", "")]).protecting(&["umbrella", "Rust"]);
        assert_eq!(replacements.replace("um umbrella"), "umbrella");
        assert_eq!(replacements.replace("hello um Rust"), "hello Rust");
        // The deletion semantics are unchanged where no protection matches.
        assert_eq!(replacements.replace("I um think so."), "I think so.");
    }

    /// A character the folding told apart from one the matcher treats as equal
    /// would silently skip a replacement, so check every cased character the
    /// regex crate knows.
    #[test]
    fn folding_never_hides_a_phrase_the_matcher_finds() {
        let cased =
            Regex::new(r"[\p{Changes_When_Casefolded}\p{Changes_When_Casemapped}]").unwrap();
        let text = cased
            .find_iter(&('\0'..=char::MAX).collect::<String>())
            .map(|character| character.as_str())
            .collect::<String>();
        assert!(text.contains('ς') && text.contains('\u{212a}'));
        for character in text.chars() {
            let phrase = character.to_string();
            let matcher = RegexBuilder::new(&phrase)
                .case_insensitive(true)
                .build()
                .unwrap();
            for matched in matcher.find_iter(&text) {
                assert_eq!(
                    fold_case(matched.as_str()),
                    fold_case(&phrase),
                    "{phrase} matches {}",
                    matched.as_str()
                );
            }
        }

        let replacements = ReplacementSet::new(&[rule("ΟΔΟΣ", "street"), rule("kiosk", "stand")]);
        assert_eq!(replacements.replace("οδος, οδοσ"), "street, street");
        assert_eq!(replacements.replace("\u{212a}io\u{17f}k"), "stand");
    }

    #[test]
    fn only_phrases_in_the_text_are_compiled() {
        let replacements =
            ReplacementSet::new(&[rule("jet hub", "GitHub"), rule("open code", "OpenCode")]);

        assert_eq!(replacements.replace("push to Jet Hub"), "push to GitHub");
        let compiled = replacements
            .rules
            .iter()
            .map(|rule| rule.matcher.get().is_some())
            .collect::<Vec<_>>();
        assert_eq!(compiled, [true, false]);
    }
}
