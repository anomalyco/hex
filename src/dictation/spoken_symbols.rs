//! Labs › Spoken symbols: whole spoken words for punctuation and symbols
//! become the characters, joined to their neighbours as written text joins
//! them: "hashtag release" is "#release", "my underscore variable" is
//! "my_variable", and "done comma thanks" is "done, thanks". "question
//! mark" and "exclamation mark" (or "point") end the sentence and replace
//! the sentence mark a model wrote before them (#4222). Spanish words
//! ("arroba", "guion bajo", "punto y coma", …) work too, in Spanish and
//! "auto" dictations only, so Italian or Portuguese "coma" (a coma) stays
//! a word; "arroba" works in every language. Italian words ("virgola",
//! "punto e virgola", "due punti", …; #4059) work in Italian and "auto"
//! dictations only, and Russian words ("запятая", "точка с запятой",
//! "двоеточие", …; #4190) in Russian and "auto" dictations only, and French
//! words ("virgule", "point-virgule", "deux points", "arobase", …; #4408)
//! in French and "auto" dictations only, unless they name the mark ("une
//! virgule", "deux points de vue"). Matching ignores case and accents and
//! needs word boundaries, so "commas" or "hashtags"
//! stay as they are. The commas, periods, and spaces a model puts around a
//! spoken symbol go with it.

use super::spoken_formatting::{
    FRENCH_DETERMINERS, names_something, reads, word_after, word_before, words_at,
};

/// Which neighbour a symbol attaches to.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Join {
    /// The next word: "#release".
    Next,
    /// Both words: "my_variable".
    Both,
    /// The previous word, with one space after: "done, thanks".
    Previous,
}

/// The symbols every dictation reads.
const SYMBOLS: &[(&[&str], char, Join)] = &[
    (&["hashtag"], '#', Join::Next),
    (&["hash", "sign"], '#', Join::Next),
    (&["at", "sign"], '@', Join::Next),
    (&["underscore"], '_', Join::Both),
    (&["hyphen"], '-', Join::Both),
    (&["slash"], '/', Join::Both),
    (&["comma"], ',', Join::Previous),
    (&["semicolon"], ';', Join::Previous),
    (&["colon"], ':', Join::Previous),
    (&["question", "mark"], '?', Join::Previous),
    (&["exclamation", "mark"], '!', Join::Previous),
    (&["exclamation", "point"], '!', Join::Previous),
    (&["arroba"], '@', Join::Next),
];

/// The Spanish words that are ordinary words in other languages ("coma" is
/// a coma in Italian and Portuguese), read only in Spanish and "auto"
/// dictations.
const SPANISH: &[(&[&str], char, Join)] = &[
    (&["guion", "bajo"], '_', Join::Both),
    (&["guion"], '-', Join::Both),
    (&["punto", "y", "coma"], ';', Join::Previous),
    (&["coma"], ',', Join::Previous),
    (&["dos", "puntos"], ':', Join::Previous),
];

/// The Italian words, read only in Italian and "auto" dictations.
const ITALIAN: &[(&[&str], char, Join)] = &[
    (&["trattino", "basso"], '_', Join::Both),
    (&["punto", "e", "virgola"], ';', Join::Previous),
    (&["virgola"], ',', Join::Previous),
    (&["due", "punti"], ':', Join::Previous),
    (&["chiocciola"], '@', Join::Next),
    (&["cancelletto"], '#', Join::Next),
];

/// The Russian words, read only in Russian and "auto" dictations. "ё" is
/// matched as "е", so "подчёркивание" and "подчеркивание" both match.
const RUSSIAN: &[(&[&str], char, Join)] = &[
    (&["нижнее", "подчеркивание"], '_', Join::Both),
    (&["дефис"], '-', Join::Both),
    (&["точка", "с", "запятои"], ';', Join::Previous),
    (&["запятая"], ',', Join::Previous),
    (&["двоеточие"], ':', Join::Previous),
];

/// The French words, read only in French and "auto" dictations, and not
/// after a determiner ("une virgule", "le tiret").
const FRENCH: &[(&[&str], char, Join)] = &[
    (&["point", "d'interrogation"], '?', Join::Previous),
    (&["point", "d'exclamation"], '!', Join::Previous),
    (&["point-virgule"], ';', Join::Previous),
    (&["point", "virgule"], ';', Join::Previous),
    (&["virgule"], ',', Join::Previous),
    (&["deux-points"], ':', Join::Previous),
    (&["deux", "points"], ':', Join::Previous),
    (&["tiret", "du", "bas"], '_', Join::Both),
    (&["tiret", "bas"], '_', Join::Both),
    (&["tiret"], '-', Join::Both),
    (&["arobase"], '@', Join::Next),
];

/// Words before "deux points" that make it a score or a count: "les deux
/// points", "gagné de deux points", "à deux points", "j'ai marqué deux
/// points", "j'ai deux points", "voici deux points".
const FRENCH_COUNTED: &[&str] = &[
    "de", "d", "en", "a", "par", "sur", "et", "ou", "mes", "tes", "ses", "nos", "vos", "marque",
    "gagne", "perdu", "ai", "as", "avons", "avez", "ont", "voici", "voila", "reste", "restent",
    "manque", "manquent",
];

/// Words after "deux points" that make it a count: "deux points à aborder",
/// "deux points en match", "deux points pour gagner", "deux points
/// importants".
const FRENCH_COUNT_FOLLOWERS: &[&str] = &[
    "a",
    "en",
    "pour",
    "importants",
    "essentiels",
    "principaux",
    "communs",
    "cles",
    "forts",
    "faibles",
    "positifs",
    "negatifs",
];

/// Which language-specific word lists a dictation reads.
#[derive(Clone, Copy)]
struct Languages {
    spanish: bool,
    italian: bool,
    russian: bool,
    french: bool,
}

/// `transcript`, dictated in `language`, with its spoken symbols applied.
pub fn apply(transcript: &str, language: &str) -> String {
    let languages = Languages {
        spanish: reads(language, "es"),
        italian: reads(language, "it"),
        russian: reads(language, "ru"),
        french: reads(language, "fr"),
    };
    let chars: Vec<char> = transcript.chars().collect();
    let mut out = String::with_capacity(transcript.len());
    // Where the last symbol written ends, so trimming never removes it.
    let mut floor = 0;
    let mut index = 0;
    while index < chars.len() {
        let word_start = index == 0 || !chars[index - 1].is_alphanumeric();
        if word_start && let Some((symbol, join, end)) = symbol_at(&chars, index, languages) {
            index = emit(&mut out, &mut floor, symbol, join, &chars, end);
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// The symbol whose words start at `start`, and where they end.
fn symbol_at(chars: &[char], start: usize, languages: Languages) -> Option<(char, Join, usize)> {
    let spanish = if languages.spanish { SPANISH } else { &[] };
    let italian = if languages.italian { ITALIAN } else { &[] };
    let russian = if languages.russian { RUSSIAN } else { &[] };
    let found = SYMBOLS
        .iter()
        .chain(spanish)
        .chain(italian)
        .chain(russian)
        .find_map(|(words, symbol, join)| {
            words_at(chars, start, words).map(|end| (*symbol, *join, end))
        });
    if found.is_some() || !languages.french {
        return found;
    }
    // "virgule" inside "le point-virgule" is part of that word.
    if start > 0 && chars[start - 1] == '-' {
        return None;
    }
    let before = word_before(chars, start);
    if FRENCH_DETERMINERS.contains(&before.as_str()) {
        return None;
    }
    FRENCH.iter().find_map(|(words, symbol, join)| {
        let end = words_at(chars, start, words)?;
        // "virgule" after "point" is the rest of a "point virgule" that a
        // determiner kept as words: "il manque un point virgule".
        if words == &["virgule"] && before == "point" {
            return None;
        }
        let counted = words.starts_with(&["deux"])
            && (FRENCH_COUNTED.contains(&before.as_str())
                || names_something(chars, end)
                || FRENCH_COUNT_FOLLOWERS.contains(&word_after(chars, end).as_str()));
        (!counted).then_some((*symbol, *join, end))
    })
}

fn is_space(c: char) -> bool {
    c.is_whitespace() && c != '\n'
}

/// Removes trailing spaces and model commas, never below `floor`.
fn trim_end(out: &mut String, floor: usize) {
    while out.len() > floor
        && let Some(last) = out.chars().next_back()
        && (is_space(last) || last == ',')
    {
        out.pop();
    }
}

fn skip(chars: &[char], mut index: usize) -> usize {
    while chars
        .get(index)
        .is_some_and(|&c| is_space(c) || matches!(c, ',' | '.'))
    {
        index += 1;
    }
    index
}

/// Whether `c` ends a sentence.
fn ends_sentence(c: char) -> bool {
    matches!(c, '.' | '?' | '!')
}

/// Removes trailing spaces, model commas, and the model's own sentence
/// marks ("ready. Question mark." is "ready?"), never below `floor`.
fn trim_sentence_end(out: &mut String, floor: usize) {
    trim_end(out, floor);
    while out.len() > floor
        && let Some(last) = out.chars().next_back()
        && ends_sentence(last)
    {
        out.pop();
    }
    trim_end(out, floor);
}

/// Writes `symbol` and returns where the text continues.
fn emit(
    out: &mut String,
    floor: &mut usize,
    symbol: char,
    join: Join,
    chars: &[char],
    end: usize,
) -> usize {
    if ends_sentence(symbol) {
        trim_sentence_end(out, *floor);
    } else if join != Join::Next {
        trim_end(out, *floor);
    }
    out.push(symbol);
    *floor = out.len();
    let mut next = skip(chars, end);
    // The model's own mark after a spoken one: "Question mark?" is "?".
    if ends_sentence(symbol) {
        while chars
            .get(next)
            .is_some_and(|&c| is_space(c) || matches!(c, ',' | '.' | '?' | '!'))
        {
            next += 1;
        }
    }
    if join == Join::Previous
        && chars.get(next).is_some_and(|&c| {
            !matches!(
                c,
                '\n' | ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '"'
            )
        })
    {
        out.push(' ');
    }
    next
}

#[cfg(test)]
mod tests {
    use super::apply as apply_in;

    fn apply(text: &str) -> String {
        apply_in(text, "auto")
    }

    #[test]
    fn symbols_join_their_neighbours() {
        assert_eq!(apply("hashtag release"), "#release");
        assert_eq!(apply("my underscore variable"), "my_variable");
        assert_eq!(apply("done comma thanks"), "done, thanks");
        assert_eq!(apply("tag it hash sign release"), "tag it #release");
        assert_eq!(apply("mail me at sign home"), "mail me @home");
        assert_eq!(apply("well hyphen known"), "well-known");
        assert_eq!(apply("and slash or"), "and/or");
        assert_eq!(apply("one semicolon two"), "one; two");
        assert_eq!(apply("the list colon apples"), "the list: apples");
        assert_eq!(apply("Done, Comma, thanks."), "Done, thanks.");
        assert_eq!(apply("the list COLON."), "the list:");
        assert_eq!(apply("a comma comma b"), "a,, b");
    }

    #[test]
    fn spoken_sentence_marks_replace_the_models_own() {
        assert_eq!(
            apply("Is the build ready question mark"),
            "Is the build ready?"
        );
        assert_eq!(
            apply("Is the build ready. Question mark."),
            "Is the build ready?"
        );
        assert_eq!(apply("Is it ready? Question mark?"), "Is it ready?");
        assert_eq!(apply("We shipped exclamation mark"), "We shipped!");
        assert_eq!(apply("We shipped. Exclamation point."), "We shipped!");
        assert_eq!(apply("ready question mark yes"), "ready? yes");
        assert_eq!(apply("what question mark question mark"), "what??");
        assert_eq!(apply("Done... question mark"), "Done?");
        assert_eq!(apply("wait, exclamation mark, now"), "wait! now");
    }

    #[test]
    fn spanish_words_become_symbols_with_or_without_accents() {
        assert_eq!(apply("escríbeme a arroba casa"), "escríbeme a @casa");
        assert_eq!(apply("mi guion bajo variable"), "mi_variable");
        assert_eq!(apply("mi Guión Bajo variable"), "mi_variable");
        assert_eq!(apply("bien guión conocido"), "bien-conocido");
        assert_eq!(apply("uno punto y coma dos"), "uno; dos");
        assert_eq!(apply("hola coma gracias"), "hola, gracias");
        assert_eq!(apply("la lista dos puntos manzanas"), "la lista: manzanas");
        assert_eq!(apply("hola comma gracias"), "hola, gracias");
    }

    /// "coma" is a coma in Italian and Portuguese, so only Spanish and "auto"
    /// dictations read the Spanish words; English ones and "arroba" work in
    /// every language.
    #[test]
    fn spanish_words_are_read_only_in_spanish_and_auto_dictations() {
        for language in ["es", "es-MX", "ES", "auto", ""] {
            assert_eq!(apply_in("hola coma gracias", language), "hola, gracias");
        }
        for (said, language) in [
            ("È in coma da ieri", "it"),
            ("Ficou em coma dois dias", "pt-BR"),
            ("il guion del film", "it-IT"),
            ("tre punto y coma", "it"),
            ("ha segnato dos puntos", "it"),
        ] {
            assert_eq!(apply_in(said, language), said, "{language}: {said}");
        }
        assert_eq!(apply_in("scrivi a arroba casa", "it"), "scrivi a @casa");
        assert_eq!(apply_in("my underscore variable", "it"), "my_variable");
        assert_eq!(apply_in("done comma thanks", "de"), "done, thanks");
    }

    #[test]
    fn italian_words_are_read_only_in_italian_and_auto_dictations() {
        for language in ["it", "it-IT", "auto", ""] {
            let apply = |text| apply_in(text, language);
            assert_eq!(apply("ciao virgola come stai"), "ciao, come stai");
            assert_eq!(apply("Ciao, virgola, come stai."), "Ciao, come stai.");
            assert_eq!(apply("uno punto e virgola due"), "uno; due");
            assert_eq!(apply("la lista due punti mele"), "la lista: mele");
            assert_eq!(
                apply("mia variabile trattino basso uno"),
                "mia variabile_uno"
            );
            assert_eq!(apply("scrivi a chiocciola casa"), "scrivi a @casa");
            assert_eq!(apply("cancelletto rilascio"), "#rilascio");
            assert_eq!(apply("ciao comma grazie"), "ciao, grazie");
            assert_eq!(apply("le virgole"), "le virgole");
        }
        for language in ["en", "es", "pt-BR"] {
            assert_eq!(apply_in("hola virgola", language), "hola virgola");
        }
    }

    #[test]
    fn russian_words_are_read_only_in_russian_and_auto_dictations() {
        for language in ["ru", "ru-RU", "auto", ""] {
            let apply = |text| apply_in(text, language);
            assert_eq!(apply("привет запятая как дела"), "привет, как дела");
            assert_eq!(apply("Привет, Запятая, как дела."), "Привет, как дела.");
            assert_eq!(apply("раз точка с запятой два"), "раз; два");
            assert_eq!(apply("список двоеточие яблоки"), "список: яблоки");
            assert_eq!(
                apply("моя нижнее подчёркивание переменная"),
                "моя_переменная"
            );
            assert_eq!(
                apply("моя нижнее подчеркивание переменная"),
                "моя_переменная"
            );
            assert_eq!(apply("кто дефис то"), "кто-то");
            assert_eq!(apply("запятые и двоеточия"), "запятые и двоеточия");
        }
        for language in ["en", "uk", "it"] {
            assert_eq!(apply_in("раз запятая два", language), "раз запятая два");
        }
    }

    #[test]
    fn french_words_are_read_only_in_french_and_auto_dictations() {
        for language in ["fr", "fr-FR", "auto", ""] {
            let apply = |text| apply_in(text, language);
            assert_eq!(apply("bonjour virgule ça va"), "bonjour, ça va");
            assert_eq!(apply("Bonjour, Virgule, ça va."), "Bonjour, ça va.");
            assert_eq!(apply("oui point-virgule non"), "oui; non");
            assert_eq!(apply("oui point virgule non"), "oui; non");
            assert_eq!(apply("la liste deux points pommes"), "la liste: pommes");
            assert_eq!(apply("Tu viens. Point d’interrogation."), "Tu viens?");
            assert_eq!(apply("c'est fini point d'exclamation"), "c'est fini!");
            assert_eq!(
                apply("écris-moi à jean arobase maison"),
                "écris-moi à jean @maison"
            );
            assert_eq!(apply("bien tiret connu"), "bien-connu");
            assert_eq!(apply("nom tiret du bas client"), "nom_client");
            assert_eq!(apply("nom tiret bas client"), "nom_client");
            assert_eq!(apply("bonjour comma merci"), "bonjour, merci");
            for text in [
                "deux points de vue",
                "il a gagné de deux points",
                "nous avons deux points à aborder",
                "j'ai marqué deux points en match",
                "il reste deux points pour gagner",
                "elle a perdu deux points",
                "il manque un point virgule ici",
                "le point virgule est rare",
                "Voici deux points importants",
                "j'ai deux points",
                "les deux points sont clairs",
                "il manque une virgule",
                "le point-virgule est rare",
                "un point d'interrogation",
                "mets un tiret ici",
                "les virgules",
            ] {
                assert_eq!(apply(text), text, "{language}: {text}");
            }
        }
        for language in ["en", "es", "it"] {
            assert_eq!(apply_in("oui virgule non", language), "oui virgule non");
        }
    }

    #[test]
    fn other_words_are_left_alone() {
        for text in [
            "comas",
            "guiones largos",
            "un punto y aparte",
            "commas",
            "slashed prices",
            "hashtags everywhere",
            "a hash browns sign",
            "the colonel",
            "question marks everywhere",
            "an exclamation marker",
            "a question, mark it",
            "Plain text, nothing to do.",
            "",
        ] {
            assert_eq!(apply(text), text);
        }
    }
}
