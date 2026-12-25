//! Labs › Remove filler words, part two (#4199): stuttered and
//! pause-repeated function words leave a French or English dictation, with
//! no model involved.
//!
//! - A stutter is a listed word said two or more times in a row with only
//!   spaces between: "de de la maison" and "sur la la la table" keep one.
//! - A pause repeat is a listed word, an ellipsis, a space, and the same word
//!   again, often capitalised by the model: "il faut une... Une réponse"
//!   keeps the first word with its case.
//!
//! Real repeats differ from one language to the next ("nous nous" and "en en
//! parlant" in French, "had had" and "that that" in English), so each
//! language has its own list of articles, prepositions, conjunctions, and
//! subject pronouns, and only listed words are touched. Every other language
//! and "auto" keep their text as heard.
//!
//! Safety rules: the repeated word after spaces must be lowercase, since a
//! capital marks a name ("de De Gaulle", "La La Land"); the first word may
//! be capitalised only where a sentence starts ("Je je"); words compare
//! whole ("peut peut-être" stays); any punctuation other than an ellipsis
//! followed by a space keeps both words ("De, de toute façon", "1...1").
//!
//! French restarts also repeat a group of two to four small words (#4432):
//! "avant de nous les nous les envoyer" and "tout ce qui est tout ce qui
//! est" keep one group. Every word of the group must be on a longer list
//! that adds object pronouns, "que", "qui", "est" and the like, both groups
//! must be separated by spaces only, and the second group must be all
//! lowercase. Ordinary phrases with a repeated group, such as "un chat un
//! chat" or "est fait est fait", hold an unlisted word and stay.

const FRENCH: &[&str] = &[
    "le", "la", "les", "un", "une", "des", "du", "de", "au", "aux", "à", "dans", "sur", "sous",
    "pour", "par", "avec", "sans", "chez", "vers", "et", "mais", "donc", "car", "je", "tu", "il",
    "elle", "on", "ils", "elles",
];

const ENGLISH: &[&str] = &[
    "the", "a", "an", "and", "but", "or", "of", "to", "with", "we", "they", "he", "she", "you",
];

/// The words a French group repeat may consist of: `FRENCH` plus object
/// pronouns, relatives, and short verb forms that open a phrase.
const FRENCH_GROUP_EXTRA: &[&str] = &[
    "nous", "vous", "que", "qui", "ce", "ça", "se", "me", "te", "si", "est", "sont", "c'est",
    "qu'on", "qu'il", "qu'elle", "qu'ils", "j'ai", "est-ce", "tout", "y", "en", "a", "d'un",
    "d'une", "l'on", "ne",
];

const GROUP_MIN: usize = 2;
const GROUP_MAX: usize = 4;

fn in_french_group(word: &str) -> bool {
    let word = word.replace('’', "'");
    FRENCH.contains(&word.as_str()) || FRENCH_GROUP_EXTRA.contains(&word.as_str())
}

/// The function words a dictation in `language` may lose repeats of: only
/// explicitly French or English dictations have a list.
/// Whether the list is French, which also gets group repeats.
fn list_for(language: &str) -> Option<(&'static [&'static str], bool)> {
    let primary = language.trim().split(['-', '_']).next().unwrap_or_default();
    if primary.eq_ignore_ascii_case("fr") {
        Some((FRENCH, true))
    } else if primary.eq_ignore_ascii_case("en") {
        Some((ENGLISH, false))
    } else {
        None
    }
}

/// `transcript` without its stutters and pause repeats when the Labs switch
/// is `enabled` and the dictation is French or English; `None` leaves the
/// caller's text untouched.
pub(crate) fn strip_if(transcript: &str, language: &str, enabled: bool) -> Option<String> {
    if !enabled {
        return None;
    }
    let (list, french) = list_for(language)?;
    let text = apply(transcript, list);
    Some(if french { apply_groups(&text) } else { text })
}

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Lower,
    Capitalised,
    Other,
}

fn case_of(word: &str) -> Case {
    let mut chars = word.chars();
    let Some(first) = chars.next() else {
        return Case::Other;
    };
    if chars.any(|c| c.is_uppercase()) {
        Case::Other
    } else if first.is_uppercase() {
        Case::Capitalised
    } else {
        Case::Lower
    }
}

fn joins_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '\'' | '’')
}

/// `transcript` cut into alternating runs: word characters, and everything
/// between them.
fn tokens(transcript: &str) -> Vec<(bool, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut word = None;
    for (index, c) in transcript.char_indices() {
        let joins = joins_word(c);
        if word.is_some_and(|w| w != joins) {
            out.push((word.unwrap_or_default(), &transcript[start..index]));
            start = index;
        }
        word = Some(joins);
    }
    if let Some(word) = word {
        out.push((word, &transcript[start..]));
    }
    out
}

fn is_space(c: char) -> bool {
    c.is_whitespace() && c != '\n'
}

/// Whether `gap` is only spaces (a stutter) or an ellipsis followed by a
/// space (a pause); `None` for anything else.
fn gap_kind(gap: &str) -> Option<bool> {
    if !gap.is_empty() && gap.chars().all(is_space) {
        return Some(false);
    }
    let rest = gap.trim_start_matches(is_space);
    let rest = rest
        .strip_prefix("...")
        .or_else(|| rest.strip_prefix('…'))?;
    (!rest.is_empty() && rest.chars().all(is_space)).then_some(true)
}

fn sentence_start(out: &str) -> bool {
    out.trim_end_matches(is_space)
        .chars()
        .next_back()
        .is_none_or(|last| matches!(last, '.' | '!' | '?' | '\n'))
}

/// `transcript` with each run of a listed word repeated after spaces, or
/// after an ellipsis and a space, down to its first word.
fn apply(transcript: &str, list: &[&str]) -> String {
    let tokens = tokens(transcript);
    let mut out = String::with_capacity(transcript.len());
    let mut index = 0;
    while index < tokens.len() {
        let (is_word, text) = tokens[index];
        let case = case_of(text);
        let lower = text.to_lowercase();
        let counts = is_word
            && (case == Case::Lower || (case == Case::Capitalised && sentence_start(&out)))
            && list.contains(&lower.as_str());
        out.push_str(text);
        index += 1;
        if !counts {
            continue;
        }
        while let (Some(&(false, gap)), Some(&(true, next))) =
            (tokens.get(index), tokens.get(index + 1))
        {
            let Some(pause) = gap_kind(gap) else {
                break;
            };
            let next_case = case_of(next);
            let case_fits = next_case == Case::Lower || (pause && next_case == Case::Capitalised);
            if !case_fits || next.to_lowercase() != lower {
                break;
            }
            index += 2;
        }
    }
    out
}

/// The lowercase words of the `size`-word group starting at token `at`,
/// when every word is listed and every gap inside is only spaces.
fn group_at(tokens: &[(bool, &str)], at: usize, size: usize) -> Option<Vec<String>> {
    let mut words = Vec::with_capacity(size);
    for offset in 0..size {
        let index = at + offset * 2;
        let &(true, word) = tokens.get(index)? else {
            return None;
        };
        if offset > 0 && gap_kind(tokens[index - 1].1) != Some(false) {
            return None;
        }
        let lower = word.to_lowercase();
        if !in_french_group(&lower) {
            return None;
        }
        words.push(lower);
    }
    Some(words)
}

/// Whether the group at token `at` is said again, all lowercase, right
/// after `group` with only spaces between.
fn repeats_group(tokens: &[(bool, &str)], at: usize, group: &[String]) -> bool {
    let Some(&(false, gap)) = tokens.get(at.wrapping_sub(1)) else {
        return false;
    };
    gap_kind(gap) == Some(false)
        && group_at(tokens, at, group.len()).is_some_and(|again| again == group)
        && (0..group.len()).all(|offset| case_of(tokens[at + offset * 2].1) == Case::Lower)
}

/// Whether `group` is itself a shorter group said again ("nous nous", "de la
/// de la"): its shortest saying is the one to collapse, and a single word
/// is left to the stutter rule.
fn periodic(group: &[String]) -> bool {
    (1..group.len()).any(|period| {
        group.len().is_multiple_of(period)
            && group
                .iter()
                .enumerate()
                .all(|(index, word)| word == &group[index % period])
    })
}

/// `transcript` with each French group of two to four listed words said
/// twice or more in a row after spaces down to its first saying.
fn apply_groups(transcript: &str) -> String {
    let tokens = tokens(transcript);
    let mut out = String::with_capacity(transcript.len());
    let mut index = 0;
    while index < tokens.len() {
        let (is_word, text) = tokens[index];
        let case = case_of(text);
        let starts =
            is_word && (case == Case::Lower || (case == Case::Capitalised && sentence_start(&out)));
        let found = starts
            .then(|| {
                (GROUP_MIN..=GROUP_MAX).rev().find_map(|size| {
                    let group = group_at(&tokens, index, size)?;
                    let inner_lower = (1..size)
                        .all(|offset| case_of(tokens[index + offset * 2].1) == Case::Lower);
                    let next = index + size * 2;
                    (inner_lower && !periodic(&group) && repeats_group(&tokens, next, &group))
                        .then_some((size, group))
                })
            })
            .flatten();
        let Some((size, group)) = found else {
            out.push_str(text);
            index += 1;
            continue;
        };
        let span = size * 2 - 1;
        for &(_, part) in &tokens[index..index + span] {
            out.push_str(part);
        }
        index += span;
        while repeats_group(&tokens, index + 1, &group) {
            index += size * 2;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::strip_if;

    fn fr(text: &str) -> String {
        strip_if(text, "fr", true).unwrap()
    }

    fn en(text: &str) -> String {
        strip_if(text, "en-US", true).unwrap()
    }

    #[test]
    fn stutters_and_pause_repeats_keep_one_word() {
        for (heard, written) in [
            ("le prix de de la maison", "le prix de la maison"),
            ("sur la la la table", "sur la table"),
            ("il faut une... Une réponse", "il faut une réponse"),
            ("il faut une… une réponse", "il faut une réponse"),
            ("Je je pense que oui.", "Je pense que oui."),
            (
                "C'est fini. Le le reste attend.",
                "C'est fini. Le reste attend.",
            ),
            ("de de... De la", "de la"),
        ] {
            assert_eq!(fr(heard), written, "{heard}");
        }
        for (heard, written) in [
            ("the the build", "the build"),
            ("check the... The design", "check the design"),
            ("The the plan works.", "The plan works."),
        ] {
            assert_eq!(en(heard), written, "{heard}");
        }
    }

    #[test]
    fn real_words_names_and_punctuation_stay() {
        for said in [
            "nous nous voyons, en en parlant, faire faire",
            "le général de De Gaulle",
            "La La Land",
            "peut peut-être",
            "De, de toute façon",
            "pas... Pas grave",
            "de\nde",
            "1...1",
            "la...la",
        ] {
            assert_eq!(fr(said), said, "{said}");
        }
        for said in [
            "he had had enough",
            "that that is fine",
            "an A a few times",
            "so on... On the other hand",
            "the The Hague office",
        ] {
            assert_eq!(en(said), said, "{said}");
        }
    }

    #[test]
    fn french_group_repeats_keep_one_group() {
        for (heard, written) in [
            (
                "Il faut prévenir les voisins avant de nous les nous les envoyer.",
                "Il faut prévenir les voisins avant de nous les envoyer.",
            ),
            (
                "On range tout ce qui est tout ce qui est sur la table.",
                "On range tout ce qui est sur la table.",
            ),
            ("il y a il y a il y a un souci", "il y a un souci"),
            (
                "nous les nous les nous les nous les envoyer",
                "nous les envoyer",
            ),
            ("de la de la de la de la maison", "de la maison"),
            ("Je le je le vois", "Je le vois"),
            ("qu’on va qu’on", "qu’on va qu’on"),
            ("c'est que c'est que tu", "c'est que tu"),
        ] {
            assert_eq!(fr(heard), written, "{heard}");
        }
    }

    #[test]
    fn french_groups_with_real_words_names_or_punctuation_stay() {
        for said in [
            "appeler un chat un chat",
            "ce qui est fait est fait",
            "nous nous voyons",
            "vous les, vous les avez",
            "de la De La Soul",
            "nous les... nous les",
            "nous les\nnous les",
            "nous nous nous nous",
        ] {
            assert_eq!(fr(said), said, "{said}");
        }
        assert_eq!(en("of the of the plan"), "of the of the plan");
        assert_eq!(en("on and on and on"), "on and on and on");
    }

    #[test]
    fn other_languages_and_a_disabled_switch_keep_the_text() {
        for language in ["de", "auto", "", "it"] {
            assert_eq!(
                strip_if("die die Katze", language, true),
                None,
                "{language:?}"
            );
        }
        assert_eq!(strip_if("de de la", "fr", false), None);
    }
}
