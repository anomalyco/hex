//! Labs › Clean up Italian: deterministic tidying of Italian dictations,
//! with no model involved. The English cleanup tagger never learned Italian
//! (on Spanish it took a negation out), so this only does what a word rule
//! can do safely:
//!
//! - hesitation sounds leave ("ehm", "eehm", "uhm", "hmm", "mmm", "mmh"),
//!   with their commas, spaces, and capitals closed up as Labs › Remove
//!   filler words does in English. Discourse markers that are often real
//!   words ("cioè", "tipo", "diciamo", "allora", "anzi") stay, and so do
//!   "eh", "ah", "mah", "beh", and "boh", which carry meaning or sound like
//!   "e" and "è";
//! - common accent and apostrophe slips are written correctly: "perchè"
//!   becomes "perché" (and the other "-ché" words, "né", "sé"), "pò" becomes
//!   "po'", "qual'è" becomes "qual è", and "un'altro" becomes "un altro".
//!
//! It only removes hesitations and respells words already heard, so it can
//! never drop a "non".

/// Whether a dictation in `language` is tidied: Italian only ("it",
/// "it-IT", "it_CH"). "auto" says nothing about the language.
pub(crate) fn applies_to(language: &str) -> bool {
    let primary = language.trim().split(['-', '_']).next().unwrap_or_default();
    primary.eq_ignore_ascii_case("it")
}

/// `transcript` tidied when the Labs switch is `enabled`, the dictation is
/// Italian, and Labs › Dictation style is not Verbatim; `None` leaves the
/// caller's text untouched.
pub(crate) fn apply_if(
    transcript: &str,
    language: &str,
    enabled: bool,
    verbatim: bool,
) -> Option<String> {
    (enabled && !verbatim && applies_to(language)).then(|| apply(transcript))
}

/// `transcript` without its hesitation sounds and with its slips respelled.
pub(crate) fn apply(transcript: &str) -> String {
    let without = super::filler_words::apply_matching(transcript, is_hesitation);
    respell(&without)
}

/// Whether `word` is a hesitation sound, lowercase or with only its first
/// letter capitalised: e+h+m+ ("ehm"), u+h+m+ ("uhm"), h+m+ ("hmm"),
/// m+h+ ("mh"), or m{2,}h* ("mmm", "mmh").
fn is_hesitation(word: &[char]) -> bool {
    let Some((&first, rest)) = word.split_first() else {
        return false;
    };
    if rest.iter().any(|c| !c.is_ascii_lowercase()) || !first.is_ascii_alphabetic() {
        return false;
    }
    let lower: String = std::iter::once(first.to_ascii_lowercase())
        .chain(rest.iter().copied())
        .collect();
    let runs = runs(&lower);
    let shape: String = runs.iter().map(|(c, _)| *c).collect();
    match shape.as_str() {
        "ehm" | "uhm" | "hm" | "mh" => true,
        "m" => runs[0].1 >= 2,
        _ => false,
    }
}

/// `word` as runs of one letter and how many times it repeats.
fn runs(word: &str) -> Vec<(char, usize)> {
    let mut runs: Vec<(char, usize)> = Vec::new();
    for c in word.chars() {
        match runs.last_mut() {
            Some((last, count)) if *last == c => *count += 1,
            _ => runs.push((c, 1)),
        }
    }
    runs
}

/// Misspellings a speech model writes and what they should be, lowercase.
/// Each is wrong wherever it appears as a whole word.
const RESPELLINGS: &[(&str, &str)] = &[
    ("perchè", "perché"),
    ("poichè", "poiché"),
    ("affinchè", "affinché"),
    ("benchè", "benché"),
    ("finchè", "finché"),
    ("purchè", "purché"),
    ("giacchè", "giacché"),
    ("cosicchè", "cosicché"),
    ("nè", "né"),
    ("sè", "sé"),
    ("pò", "po'"),
    ("qual'è", "qual è"),
    ("qual’è", "qual è"),
    ("qual'era", "qual era"),
    ("qual’era", "qual era"),
    ("un'altro", "un altro"),
    ("un’altro", "un altro"),
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

/// `text` with every whole-word misspelling respelled, keeping a capital
/// first letter.
fn respell(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut index = 0;
    while index < chars.len() {
        let word_start = index == 0 || !is_word(chars[index - 1]);
        if word_start && let Some((length, written)) = respelling_at(&chars[index..]) {
            let mut written = written.chars();
            if chars[index].is_uppercase()
                && let Some(first) = written.next()
            {
                out.extend(first.to_uppercase());
            }
            out.extend(written);
            index += length;
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// The misspelling `chars` starts with, as its length and its respelling.
fn respelling_at(chars: &[char]) -> Option<(usize, &'static str)> {
    RESPELLINGS.iter().find_map(|(heard, written)| {
        let length = heard.chars().count();
        let candidate = chars.get(..length)?;
        let matches =
            candidate
                .iter()
                .zip(heard.chars())
                .enumerate()
                .all(|(number, (&c, expected))| {
                    c == expected || (number == 0 && c.to_lowercase().eq(std::iter::once(expected)))
                });
        let ends = chars.get(length).is_none_or(|&next| !is_word(next));
        (matches && ends).then_some((length, *written))
    })
}

#[cfg(test)]
mod tests {
    use super::{applies_to, apply, apply_if};

    #[test]
    fn only_italian_dictations_are_tidied() {
        for language in ["it", "IT", "it-IT", "it_CH", " it "] {
            assert!(applies_to(language), "{language:?}");
        }
        for language in ["en", "es", "auto", "", "ita", "pt-BR"] {
            assert!(!applies_to(language), "{language:?}");
        }
        let said = "Ehm, perchè no?";
        assert_eq!(
            apply_if(said, "it", true, false).as_deref(),
            Some("Perché no?")
        );
        assert_eq!(apply_if(said, "it", false, false), None, "the lab is off");
        assert_eq!(apply_if(said, "it", true, true), None, "verbatim");
        assert_eq!(apply_if(said, "es", true, false), None);
        assert_eq!(apply_if(said, "auto", true, false), None);
    }

    #[test]
    fn hesitations_leave_with_their_commas_and_capitals() {
        for (heard, written) in [
            ("Ehm, allora andiamo.", "Allora andiamo."),
            ("Ci vediamo, ehm, giovedì.", "Ci vediamo, giovedì."),
            ("Volevo dire uhm che va bene.", "Volevo dire che va bene."),
            ("Mmm, non lo so.", "Non lo so."),
            ("Hmm... forse domani", "Forse domani"),
            ("È pronto, eehm, quasi.", "È pronto, quasi."),
            ("Va bene, mmh.", "Va bene."),
            ("Prima riga.\nEhm seconda", "Prima riga.\nSeconda"),
        ] {
            assert_eq!(apply(heard), written, "{heard}");
        }
    }

    /// Negations, discourse markers that are often real words, and the
    /// interjections that carry meaning or sound like "e" and "è" stay.
    #[test]
    fn meaning_stays_as_heard() {
        for said in [
            "Non posso venire, anzi non voglio.",
            "Te l'ho detto: no, non mica adesso.",
            "Cioè, è un tipo strano, diciamo.",
            "Eh, è così. Ah, ecco. Mah, boh. Beh, vedremo.",
            "Il Po è lungo e un po' torbido.",
            "Mi chiamo Emma, abito a Hmmburg.",
            "Ehmann e Uhmberto",
            "HMM è una sigla",
            "",
        ] {
            assert_eq!(apply(said), said, "{said}");
        }
    }

    #[test]
    fn accent_and_apostrophe_slips_are_respelled() {
        for (heard, written) in [
            ("perchè no", "perché no"),
            ("Perchè no", "Perché no"),
            ("poichè, benchè e finchè", "poiché, benché e finché"),
            ("nè l'uno nè l'altro", "né l'uno né l'altro"),
            ("pensa a sè", "pensa a sé"),
            ("un pò di tempo", "un po' di tempo"),
            ("Qual'è il problema?", "Qual è il problema?"),
            ("qual’era la domanda", "qual era la domanda"),
            ("un'altro giorno", "un altro giorno"),
        ] {
            assert_eq!(apply(heard), written, "{heard}");
        }
    }

    #[test]
    fn correct_and_longer_words_are_left_alone() {
        for said in [
            "perché poiché né sé po' qual è un altro un'altra",
            "perchèx",
            "Sèvres",
            "nèo",
        ] {
            assert_eq!(apply(said), said, "{said}");
        }
    }
}
