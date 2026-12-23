//! Which language a meeting was spoken in, guessed from its most common
//! function words, so the notes prompts can name it. Told only "the language
//! spoken in the transcript", Apple's on-device model has answered an English
//! meeting in Spanish (#3248). When no language clearly leads, nothing is
//! named and the prompts keep their general rule.

use std::borrow::Cow;

use super::TranscriptEntry;

/// Short, frequent words that belong to one language only: no word appears
/// in two lists, so every hit counts for exactly one language. Words that are
/// also common in unlisted languages (`i`, `for`, `so`, `was`, `will`, `we`,
/// `to`, `on`, `is`, `just`) are left out, so stray matches from a Danish or
/// Polish meeting don't add up to English.
const LANGUAGES: &[(&str, &[&str])] = &[
    (
        "English",
        &[
            "the", "and", "that", "it", "you", "of", "this", "what", "with", "have", "are", "but",
            "they", "be", "can", "about", "there", "would", "if", "it's", "don't", "i'm", "we're",
            "think", "not", "know", "yeah", "because", "really",
        ],
    ),
    (
        "Spanish",
        &[
            "el", "los", "las", "y", "por", "pero", "muy", "como", "lo", "del", "se", "también",
            "porque", "esto", "eso", "hay", "yo", "nosotros", "tiene", "cuando", "bueno", "sí",
        ],
    ),
    (
        "French",
        &[
            "le", "les", "et", "est", "une", "pas", "je", "vous", "nous", "avec", "pour", "dans",
            "c'est", "mais", "sur", "ce", "des", "du", "au", "oui", "ça", "ils", "elle",
        ],
    ),
    (
        "German",
        &[
            "der", "die", "das", "und", "ist", "nicht", "ich", "wir", "mit", "auf", "für", "ein",
            "eine", "auch", "zu", "den", "dem", "aber", "haben", "noch", "wie", "jetzt", "ja",
        ],
    ),
    (
        "Italian",
        &[
            "che", "è", "di", "non", "sono", "gli", "della", "anche", "questo", "perché", "però",
            "molto", "ma", "ho", "abbiamo", "allora", "quindi", "cosa",
        ],
    ),
    (
        "Portuguese",
        &[
            "não", "uma", "em", "da", "você", "isso", "mas", "muito", "então", "ele", "ela", "eu",
            "nós", "tem", "aqui", "agora", "está", "são",
        ],
    ),
    (
        "Dutch",
        &[
            "het", "een", "niet", "ik", "wij", "van", "op", "met", "voor", "maar", "ook", "zijn",
            "wat", "dat", "nog", "dus", "heel", "hebben",
        ],
    ),
];

/// Fewer hits than this is too little speech to name a language.
const MIN_HITS: usize = 15;
/// The leader's hits must be at least this share of all words: function
/// words are about a third of real speech, while stray matches in a language
/// with no list (Danish, Swedish, Turkish) are a few percent.
const MIN_SHARE_PERCENT: usize = 20;
/// Every listed language is written in Latin letters. A transcript with more
/// than this share of other letters (Cyrillic, kana, Han, Hangul) is in a
/// language with no list, however many English terms it borrows.
const MAX_OTHER_SCRIPT_PERCENT: usize = 10;

/// The language most of `entries` is spoken in, when one clearly leads: the
/// text is in Latin letters, and the leader has at least `MIN_HITS` function
/// words, `MIN_SHARE_PERCENT` of all words, and twice the runner-up's hits.
pub(super) fn spoken_language(entries: &[TranscriptEntry]) -> Option<&'static str> {
    let mut hits = [0usize; LANGUAGES.len()];
    let mut total_words = 0usize;
    let mut letters = 0usize;
    let mut other_script = 0usize;
    for entry in entries {
        for c in entry.text.chars().filter(|c| c.is_alphabetic()) {
            letters += 1;
            if !is_latin(c) {
                other_script += 1;
            }
        }
        for word in entry
            .text
            .split(|c: char| !(c.is_alphabetic() || c == '\'' || c == '’'))
            .filter(|word| word.chars().any(char::is_alphabetic))
        {
            total_words += 1;
            let word = word.to_lowercase().replace('’', "'");
            if let Some(index) = LANGUAGES
                .iter()
                .position(|(_, words)| words.contains(&word.as_str()))
            {
                hits[index] += 1;
            }
        }
    }
    if other_script * 100 > letters * MAX_OTHER_SCRIPT_PERCENT {
        return None;
    }
    let mut ranked = hits.iter().copied().enumerate().collect::<Vec<_>>();
    ranked.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    let (leader, count) = ranked[0];
    let runner_up = ranked[1].1;
    (count >= MIN_HITS && count >= runner_up * 2 && count * 100 >= total_words * MIN_SHARE_PERCENT)
        .then_some(LANGUAGES[leader].0)
}

/// Basic Latin and the Latin-1, Extended-A/B and Extended Additional letters.
fn is_latin(c: char) -> bool {
    c.is_ascii() || matches!(c, '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}')
}

/// `instructions` with the spoken language named, when it is known.
pub(super) fn naming(instructions: &str, language: Option<&str>, what: &str) -> String {
    match language {
        Some(language) => format!(
            "{instructions} This transcript is in {language}, so write {what} in {language}, \
whatever language the calendar details or the names and terms are in."
        ),
        None => instructions.to_string(),
    }
}

/// The ask every notes and chapter prompt ends with, which Labs › Meeting
/// notes in English swaps for English.
const SAME_LANGUAGE: &str = "in the same language as the transcript";

/// `instructions` asking for `what` in English whatever language was spoken
/// (Labs › Meeting notes in English). The transcript itself is untouched.
pub(super) fn in_english(instructions: &str, what: &str) -> String {
    format!(
        "{} Use English for {what} even when the transcript, the calendar details, or the names \
and terms are in another language.",
        instructions.replace(SAME_LANGUAGE, "in English")
    )
}

/// The title and summary prompts for `entries`: English with Labs › Meeting
/// notes in English on, otherwise the spoken language, named when known.
pub(super) fn notes_instructions(
    instructions: &str,
    entries: &[TranscriptEntry],
    what: &str,
) -> String {
    if crate::labs::meeting_notes_in_english() {
        in_english(instructions, what)
    } else {
        naming(instructions, spoken_language(entries), what)
    }
}

/// The chapter prompt: English with Labs › Meeting notes in English on,
/// otherwise unchanged.
pub(super) fn chapter_instructions(instructions: &'static str, what: &str) -> Cow<'static, str> {
    if crate::labs::meeting_notes_in_english() {
        Cow::Owned(in_english(instructions, what))
    } else {
        Cow::Borrowed(instructions)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::meeting::MeetingSource;

    fn spoken(text: &str) -> Option<&'static str> {
        spoken_language(&[TranscriptEntry::new(
            MeetingSource::Microphone,
            0,
            1_000,
            text,
        )])
    }

    #[test]
    fn no_word_counts_for_two_languages() {
        let mut seen = BTreeSet::new();
        for (_, words) in LANGUAGES {
            for word in *words {
                assert!(seen.insert(*word), "{word} is listed twice");
            }
        }
    }

    const ENGLISH: &str = "So I think we should ship the release on Friday. It's ready, but the \
docs are not. What do you think about that? We can move the launch if they need more time, and \
that would be fine with me. I'm sure we're close, and I know the team really wants it out \
because it has been a long wait.";

    #[test]
    fn names_the_language_a_meeting_was_spoken_in() {
        assert_eq!(spoken(ENGLISH), Some("English"));
        assert_eq!(
            spoken(
                "Bueno, yo creo que el lanzamiento está listo, pero los documentos no. Hay que \
revisar las notas porque también falta el diseño. Cuando tengamos eso, lo publicamos y se lo \
contamos al equipo. Sí, pero esto es muy importante para nosotros, y el cliente tiene prisa."
            ),
            Some("Spanish")
        );
        assert_eq!(
            spoken(
                "Also ich denke, wir sollten das Release am Freitag ausliefern. Es ist fertig, \
aber die Dokumentation noch nicht. Was denkst du darüber? Wir können den Start verschieben, wenn \
sie mehr Zeit brauchen, und das wäre für mich auch in Ordnung. Ich bin mir sicher, dass wir nah \
dran sind, und ich weiß, dass das Team es jetzt wirklich haben will."
            ),
            Some("German")
        );
    }

    #[test]
    fn names_nothing_without_enough_speech_or_a_clear_lead() {
        assert_eq!(spoken("Launch plan review."), None);
        assert_eq!(spoken(""), None);
        assert_eq!(
            spoken(
                "the and is that it you we to of this what with have are was \
el los las y por pero muy como lo del se también porque esto"
            ),
            None
        );
    }

    #[test]
    fn names_nothing_for_a_language_without_a_list() {
        // Danish and Norwegian share short words with English and German.
        assert_eq!(
            spoken(
                "Jeg tror, vi skal sende udgivelsen på fredag. Den er klar, men dokumentationen \
er ikke. Hvad synes du om det? Vi kan flytte lanceringen, hvis de har brug for mere tid, og det \
vil være fint for mig. Jeg er sikker på, at vi er tæt på, og at holdet gerne vil have den ud, \
for det har været en lang ventetid. Der er stadig et par ting i planen, som vi skal se på, men \
så er vi færdige med det hele i denne uge."
            ),
            None
        );
        assert_eq!(
            spoken(
                "Jeg tror vi bør sende ut versjonen på fredag. Den er klar, men dokumentasjonen \
er ikke det. Hva tenker du om det? Vi kan flytte lanseringen hvis de trenger mer tid, og det \
ville vært greit for meg. Jeg er sikker på at vi er nær, og at teamet virkelig vil ha den ut, \
for det har vært en lang ventetid. Det er fortsatt noen ting i planen som vi må se på, men så \
er vi ferdige med alt i denne uken."
            ),
            None
        );
    }

    #[test]
    fn names_nothing_for_another_script_with_english_mixed_in() {
        assert_eq!(
            spoken(
                "Я думаю, что мы должны выпустить release в пятницу. The docs are not ready, но \
это не страшно. What do you think about that? Мы можем перенести launch, if they need more \
time, and that would be fine with me. Я уверен, that we're close, and I know the team really \
wants it."
            ),
            None
        );
        assert_eq!(
            spoken(
                "金曜日にリリースを出すべきだと思います。the docs are not ready ですが、what do \
you think about that? launch を移動できます、if they need more time and that would be fine \
with me. I'm sure we're close and I know the team really wants it."
            ),
            None
        );
    }

    #[test]
    fn named_instructions_keep_the_general_rule() {
        assert_eq!(naming("Base.", None, "the title"), "Base.");
        let named = naming("Base.", Some("English"), "the title");
        assert!(named.starts_with("Base. "));
        assert!(named.contains("This transcript is in English, so write the title in English"));
    }

    #[test]
    fn english_notes_replace_the_same_language_ask() {
        let english = in_english(
            "Name it. Write the title in the same language as the transcript.",
            "the title",
        );
        assert_eq!(
            english,
            "Name it. Write the title in English. Use English for the title even when the \
transcript, the calendar details, or the names and terms are in another language."
        );
    }
}
