//! Labs › Spoken formatting: whole spoken phrases ("new line", "line
//! break", "new paragraph", "open quote", "close quote", and "quote" …
//! "unquote" around words, #1167) become line breaks
//! and quotation marks, in English and Spanish ("nuevo párrafo", "nueva
//! línea", "abre comillas", …), and in Italian and "auto" dictations also
//! Italian ("a capo", "nuovo paragrafo", "apri virgolette", …; #4059), and
//! in Russian and "auto" dictations also Russian ("новая строка", "новый
//! абзац", "открыть кавычки", …; #4190), and in French and "auto"
//! dictations also French ("à la ligne", "nouveau paragraphe", "point à la
//! ligne", "ouvrez les guillemets", …; #4408), which give « and ».
//! Matching ignores case and accents and needs word boundaries, so
//! "newline" or "new liner" stay as they are. The commas, periods, and
//! spaces a model puts around a command go with it.

#[derive(Clone, Copy)]
enum Command {
    Break(&'static str),
    /// A full stop, unless a sentence mark is already there, then a line
    /// break: French "point à la ligne".
    StopBreak,
    OpenQuote(&'static str),
    CloseQuote(&'static str),
}

const OPEN_QUOTE: Command = Command::OpenQuote("\"");
const CLOSE_QUOTE: Command = Command::CloseQuote("\"");
/// French quotation marks, written plain like Hex on iOS writes them.
const OPEN_GUILLEMET: Command = Command::OpenQuote("«");
const CLOSE_GUILLEMET: Command = Command::CloseQuote("»");

const COMMANDS: &[(&[&str], Command)] = &[
    (&["new", "paragraph"], Command::Break("\n\n")),
    (&["new", "line"], Command::Break("\n")),
    (&["line", "break"], Command::Break("\n")),
    (&["open", "quote"], OPEN_QUOTE),
    (&["close", "quote"], CLOSE_QUOTE),
    (&["nuevo", "parrafo"], Command::Break("\n\n")),
    (&["nueva", "linea"], Command::Break("\n")),
    (&["salto", "de", "linea"], Command::Break("\n")),
    (&["abrir", "comillas"], OPEN_QUOTE),
    (&["abre", "comillas"], OPEN_QUOTE),
    (&["cerrar", "comillas"], CLOSE_QUOTE),
    (&["cierra", "comillas"], CLOSE_QUOTE),
];

/// The Italian phrases, read only in Italian and "auto" dictations. "a capo"
/// is also "at the head of", so "a capo del team" stays as it is.
const ITALIAN: &[(&[&str], Command)] = &[
    (&["nuovo", "paragrafo"], Command::Break("\n\n")),
    (&["nuova", "riga"], Command::Break("\n")),
    (&["nuova", "linea"], Command::Break("\n")),
    (&["vai", "a", "capo"], Command::Break("\n")),
    (&["a", "capo"], Command::Break("\n")),
    (&["apri", "virgolette"], OPEN_QUOTE),
    (&["aperte", "virgolette"], OPEN_QUOTE),
    (&["chiudi", "virgolette"], CLOSE_QUOTE),
    (&["chiuse", "virgolette"], CLOSE_QUOTE),
];

/// The Russian phrases, read only in Russian and "auto" dictations. "ё" is
/// matched as "е", so "перенос строки" and "Новая строка" both match.
const RUSSIAN: &[(&[&str], Command)] = &[
    (&["новыи", "абзац"], Command::Break("\n\n")),
    (&["новая", "строка"], Command::Break("\n")),
    (&["перенос", "строки"], Command::Break("\n")),
    (&["открыть", "кавычки"], OPEN_QUOTE),
    (&["открои", "кавычки"], OPEN_QUOTE),
    (&["открываю", "кавычки"], OPEN_QUOTE),
    (&["закрыть", "кавычки"], CLOSE_QUOTE),
    (&["закрои", "кавычки"], CLOSE_QUOTE),
    (&["закрываю", "кавычки"], CLOSE_QUOTE),
];

/// The French phrases, read only in French and "auto" dictations. A noun
/// phrase after a determiner ("une nouvelle ligne", "le nouveau paragraphe") or
/// "pêche" ("la pêche à la ligne"), or before a number or "de" ("à la ligne
/// 12", "nouvelle ligne de métro"), names a line and stays as it is.
const FRENCH: &[(&[&str], Command)] = &[
    (&["point", "a", "la", "ligne"], Command::StopBreak),
    (&["nouveau", "paragraphe"], Command::Break("\n\n")),
    (&["retour", "a", "la", "ligne"], Command::Break("\n")),
    (&["saut", "de", "ligne"], Command::Break("\n")),
    (&["nouvelle", "ligne"], Command::Break("\n")),
    (&["a", "la", "ligne"], Command::Break("\n")),
    (&["ouvrir", "les", "guillemets"], OPEN_GUILLEMET),
    (&["ouvrez", "les", "guillemets"], OPEN_GUILLEMET),
    (&["ouvre", "les", "guillemets"], OPEN_GUILLEMET),
    (&["ouvrir", "guillemets"], OPEN_GUILLEMET),
    (&["ouvrez", "guillemets"], OPEN_GUILLEMET),
    (&["fermer", "les", "guillemets"], CLOSE_GUILLEMET),
    (&["fermez", "les", "guillemets"], CLOSE_GUILLEMET),
    (&["ferme", "les", "guillemets"], CLOSE_GUILLEMET),
    (&["fermer", "guillemets"], CLOSE_GUILLEMET),
    (&["fermez", "guillemets"], CLOSE_GUILLEMET),
];

/// French words that make the phrase after them a noun: "une nouvelle
/// ligne", "le point-virgule".
pub(super) const FRENCH_DETERMINERS: &[&str] = &[
    "le", "la", "les", "l", "un", "une", "des", "du", "au", "aux", "ce", "cet", "cette", "ces",
    "mon", "ma", "mes", "ton", "ta", "tes", "son", "sa", "ses", "notre", "votre", "nos", "vos",
    "leur", "leurs", "chaque", "quel", "quelle",
];

/// Words before "à la ligne" that make it part of something else: fishing
/// ("la pêche à la ligne"), or a phrase a determiner made a noun ("un retour
/// à la ligne").
const FRENCH_NOT_A_BREAK: &[&str] = &[
    "peche", "pecher", "pecheur", "pecheurs", "pecheuse", "retour", "point",
];

/// Words after a French phrase that make it name something: "nouvelle
/// ligne de métro", "deux points d'écart".
pub(super) const FRENCH_OF: &[&str] = &["de", "d", "du", "des"];

/// Words after "a capo" that make it "at the head of" rather than a break.
const HEAD_OF: &[&str] = &[
    "di", "del", "della", "dello", "dell", "dei", "degli", "delle", "d",
];

/// Whether a dictation in `language` reads the phrases of `code`: that
/// language ("it", "it-IT"), or "auto" and no language, which say nothing
/// about it.
pub(super) fn reads(language: &str, code: &str) -> bool {
    let language = language.trim();
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    language.is_empty() || language == "auto" || primary.eq_ignore_ascii_case(code)
}

/// `c` lowercased with Spanish, Italian, and French accents dropped, "’"
/// read as "'", and Russian "ё" and "й" read as "е" and "и", as the phrase
/// lists are written: "Párrafo" reads as "parrafo" and "Новый" as "новыи".
pub(super) fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    let lower = match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    };
    match lower {
        'á' | 'à' | 'â' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        '’' => '\'',
        'ё' => 'е',
        'й' => 'и',
        other => other,
    }
}

/// `transcript`, dictated in `language`, with its spoken formatting phrases
/// applied.
pub fn apply(transcript: &str, language: &str) -> String {
    let languages = Languages {
        italian: reads(language, "it"),
        russian: reads(language, "ru"),
        french: reads(language, "fr"),
    };
    apply_commands(transcript, true, languages)
}

/// Which language-specific phrase lists a dictation reads, beyond the
/// English and Spanish ones every dictation reads.
#[derive(Clone, Copy, Default)]
struct Languages {
    italian: bool,
    russian: bool,
    french: bool,
}

/// Only an explicit, nonempty quote/end-quote pair; other commands stay literal.
pub fn apply_paired_quotes(transcript: &str) -> String {
    apply_commands(transcript, false, Languages::default())
}

fn apply_commands(transcript: &str, all_commands: bool, languages: Languages) -> String {
    let chars: Vec<char> = transcript.chars().collect();
    let mut out = String::with_capacity(transcript.len());
    let mut index = 0;
    // Where the "unquote" closing an open "quote" starts.
    let mut pending_unquote: Option<(usize, usize)> = None;
    while index < chars.len() {
        let word_start = index == 0
            || !(chars[index - 1].is_alphanumeric()
                || matches!(chars[index - 1], '-' | '\'' | '’'));
        if let Some((start, end)) = pending_unquote
            && start == index
        {
            pending_unquote = None;
            // ASR may put the same sentence mark on the content and its
            // closing command. Keep the content's mark inside the quote.
            let end = if chars.get(end).is_some_and(|c| {
                matches!(c, '.' | '?' | '!') && out.trim_end().ends_with(['.', '?', '!'])
            }) {
                end + 1
            } else {
                end
            };
            index = emit(&mut out, CLOSE_QUOTE, &chars, end);
            continue;
        }
        if all_commands
            && word_start
            && let Some((command, end)) = command_at(&chars, index, languages)
        {
            index = emit(&mut out, command, &chars, end);
            continue;
        }
        if word_start
            && pending_unquote.is_none()
            && let Some(end) = word_at(&chars, index, "quote")
            && let Some(close) = unquote_after(&chars, end)
        {
            pending_unquote = Some(close);
            index = emit(&mut out, OPEN_QUOTE, &chars, end);
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

/// The command whose words start at `start`, and where they end.
fn command_at(chars: &[char], start: usize, languages: Languages) -> Option<(Command, usize)> {
    let italian = if languages.italian { ITALIAN } else { &[] };
    let russian = if languages.russian { RUSSIAN } else { &[] };
    let found = COMMANDS
        .iter()
        .chain(italian)
        .chain(russian)
        .find_map(|(words, command)| {
            let end = words_at(chars, start, words)?;
            let head_of = words.ends_with(&["a", "capo"]) && head_of_follows(chars, end);
            (!head_of).then_some((*command, end))
        });
    if found.is_some() || !languages.french {
        return found;
    }
    let before = word_before(chars, start);
    let after_determiner = FRENCH_DETERMINERS.contains(&before.as_str());
    FRENCH.iter().find_map(|(words, command)| {
        let end = words_at(chars, start, words)?;
        // Only the phrases that start with a noun or adjective can be one.
        let noun = !matches!(words.first(), Some(&"a")) && !words.ends_with(&["guillemets"]);
        if noun && after_determiner {
            return None;
        }
        let part_of =
            words.ends_with(&["a", "la", "ligne"]) && FRENCH_NOT_A_BREAK.contains(&before.as_str());
        (!part_of && !names_a_line(chars, end)).then_some((*command, end))
    })
}

/// Where `words`, starting at `start` and apart by whitespace, end as a
/// whole phrase.
pub(super) fn words_at(chars: &[char], start: usize, words: &[&str]) -> Option<usize> {
    let mut position = start;
    for (number, word) in words.iter().enumerate() {
        if number > 0 {
            let spaces = chars[position..]
                .iter()
                .take_while(|c| c.is_whitespace())
                .count();
            if spaces == 0 {
                return None;
            }
            position += spaces;
        }
        for expected in word.chars() {
            match chars.get(position) {
                Some(&c) if fold(c) == expected => position += 1,
                _ => return None,
            }
        }
    }
    chars
        .get(position)
        .is_none_or(|next| !next.is_alphanumeric())
        .then_some(position)
}

/// The folded word just before `start` on the same line: "peche" in "la
/// pêche à la ligne", "l" in "l'arobase". Punctuation in between gives "".
pub(super) fn word_before(chars: &[char], start: usize) -> String {
    let mut end = start;
    while end > 0 && (is_space(chars[end - 1]) || matches!(chars[end - 1], '\'' | '’')) {
        end -= 1;
    }
    let mut begin = end;
    while begin > 0 && chars[begin - 1].is_alphanumeric() {
        begin -= 1;
    }
    chars[begin..end].iter().map(|&c| fold(c)).collect()
}

/// The folded word just after `from` on the same line.
pub(super) fn word_after(chars: &[char], from: usize) -> String {
    let start = skip(chars, from, &[]);
    chars[start..]
        .iter()
        .take_while(|c| c.is_alphanumeric())
        .map(|&c| fold(c))
        .collect()
}

/// Words after a French line phrase that make it name a line: "à la ligne
/// trois", "à la ligne suivante", "le paragraphe précédent".
const FRENCH_LINE_NAMES: &[&str] = &[
    "un",
    "une",
    "deux",
    "trois",
    "quatre",
    "cinq",
    "six",
    "sept",
    "huit",
    "neuf",
    "dix",
    "onze",
    "douze",
    "treize",
    "quatorze",
    "quinze",
    "seize",
    "vingt",
    "trente",
    "quarante",
    "cinquante",
    "soixante",
    "cent",
    "mille",
    "premier",
    "premiere",
    "dernier",
    "derniere",
    "suivant",
    "suivante",
    "precedent",
    "precedente",
];

/// Whether the French phrase ending at `from` names a line: a number, an
/// ordinal ("deuxième"), "suivante", "précédente", or "de" follows it.
fn names_a_line(chars: &[char], from: usize) -> bool {
    let word = word_after(chars, from);
    names_something(chars, from)
        || FRENCH_LINE_NAMES.contains(&word.as_str())
        || word.ends_with("ieme")
}

/// Whether a number or "de", "du", "d'", … follows `from` on the same line,
/// so the French phrase before it names something: "à la ligne 12".
pub(super) fn names_something(chars: &[char], from: usize) -> bool {
    let word = word_after(chars, from);
    word.starts_with(|c: char| c.is_ascii_digit()) || FRENCH_OF.contains(&word.as_str())
}

/// Whether "di", "del", "dell'", … follows `from` on the same line.
fn head_of_follows(chars: &[char], from: usize) -> bool {
    HEAD_OF.contains(&word_after(chars, from).as_str())
}

/// Where the whole word `word` starting at `start` ends, if it is there.
fn word_at(chars: &[char], start: usize, word: &str) -> Option<usize> {
    let mut position = start;
    for expected in word.chars() {
        match chars.get(position) {
            Some(&c) if fold(c) == expected => position += 1,
            _ => return None,
        }
    }
    chars
        .get(position)
        .is_none_or(|next| !next.is_alphanumeric())
        .then_some(position)
}

/// Where the first whole-word "unquote" after `from` starts, when some words
/// come between: "quote unquote experts" is a figure of speech, not a quote.
fn unquote_after(chars: &[char], from: usize) -> Option<(usize, usize)> {
    let mut words = 0;
    let mut index = from;
    while index < chars.len() {
        if matches!(chars[index], '\n' | '\r') {
            return None;
        }
        // A mark inside a word ("notes.txt", "3.9") is not a sentence end.
        if matches!(chars[index], '.' | '?' | '!')
            && !(index > from
                && chars[index - 1].is_alphanumeric()
                && chars.get(index + 1).is_some_and(|c| c.is_alphanumeric()))
        {
            let close = skip(chars, index + 1, &[]);
            return (words > 0)
                .then(|| close_at(chars, close).map(|end| (close, end)))
                .flatten();
        }
        if !chars[index].is_alphanumeric() {
            index += 1;
            continue;
        }
        // "the end quote" names a quote; it is not a spoken closing command.
        if word_at(chars, index, "end").is_some()
            && chars[from..index]
                .iter()
                .collect::<String>()
                .split_whitespace()
                .next_back()
                .is_some_and(|word| word.eq_ignore_ascii_case("the"))
        {
            return None;
        }
        let close = close_at(chars, index);
        if let Some(end) = close {
            return (1..=12).contains(&words).then_some((index, end));
        }
        // Nested quote commands make the pairing ambiguous.
        if word_at(chars, index, "quote").is_some() || words == 12 {
            return None;
        }
        words += 1;
        while index < chars.len()
            && (chars[index].is_alphanumeric() || matches!(chars[index], '\'' | '’' | '-'))
        {
            index += 1;
        }
    }
    None
}

fn close_at(chars: &[char], index: usize) -> Option<usize> {
    word_at(chars, index, "unquote").or_else(|| {
        let end = word_at(chars, index, "end")?;
        let quote = skip(chars, end, &[]);
        (quote > end)
            .then(|| word_at(chars, quote, "quote"))
            .flatten()
    })
}

fn is_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\n' | '\r')
}

fn trim_end(out: &mut String, also: &[char]) {
    while let Some(last) = out.chars().next_back() {
        if is_space(last) || also.contains(&last) {
            out.pop();
        } else {
            break;
        }
    }
}

fn skip(chars: &[char], mut index: usize, also: &[char]) -> usize {
    while chars
        .get(index)
        .is_some_and(|&c| is_space(c) || also.contains(&c))
    {
        index += 1;
    }
    index
}

/// Writes `command` and returns where the text continues.
fn emit(out: &mut String, command: Command, chars: &[char], end: usize) -> usize {
    match command {
        Command::Break(breaks) => {
            trim_end(out, &[',', ';']);
            out.push_str(breaks);
            skip(chars, end, &[',', '.', ';', ':'])
        }
        Command::StopBreak => {
            trim_end(out, &[',', ';', ':']);
            if out
                .chars()
                .next_back()
                .is_some_and(|last| !matches!(last, '\n' | '.' | '?' | '!' | '…'))
            {
                out.push('.');
            }
            out.push('\n');
            skip(chars, end, &[',', '.', ';', ':'])
        }
        Command::OpenQuote(mark) => {
            trim_end(out, &[]);
            if out
                .chars()
                .next_back()
                .is_some_and(|last| !matches!(last, '\n' | '(' | '[' | '"' | '«'))
            {
                out.push(' ');
            }
            out.push_str(mark);
            skip(chars, end, &[',', '.', ':'])
        }
        Command::CloseQuote(mark) => {
            trim_end(out, &[',']);
            out.push_str(mark);
            let next = skip(chars, end, &[]);
            if chars.get(next).is_some_and(|c| c.is_alphanumeric()) {
                out.push(' ');
            }
            next
        }
    }
}

#[cfg(test)]
mod tests {
    use super::apply_paired_quotes;

    fn apply(text: &str) -> String {
        super::apply(text, "en")
    }

    #[test]
    fn breaks_replace_their_phrases_and_the_punctuation_around_them() {
        assert_eq!(apply("Hello. New line. Next"), "Hello.\nNext");
        assert_eq!(apply("One. New paragraph. Two."), "One.\n\nTwo.");
        assert_eq!(apply("one, line break, two"), "one\ntwo");
        assert_eq!(apply("a NEW LINE new line b"), "a\n\nb");
    }

    #[test]
    fn quotes_become_quotation_marks() {
        assert_eq!(
            apply("He said open quote hi close quote."),
            "He said \"hi\"."
        );
        assert_eq!(
            apply("He said, Open quote, hello, close quote, and left."),
            "He said, \"hello\", and left."
        );
        assert_eq!(apply("open quote yes close quote then"), "\"yes\" then");
    }

    #[test]
    fn quote_unquote_becomes_quotation_marks() {
        assert_eq!(apply("He said quote hello unquote."), "He said \"hello\".");
        assert_eq!(
            apply("Quote, something, unquote, and more"),
            "\"something\", and more"
        );
        assert_eq!(
            apply("open quote a close quote and quote b unquote"),
            "\"a\" and \"b\""
        );
        for text in [
            "Can I get a quote for this",
            "quote unquote experts",
            "an unquote alone",
            "quotes and quoted text unquoted",
        ] {
            assert_eq!(apply(text), text);
        }
    }

    #[test]
    fn spanish_phrases_work_with_or_without_accents_and_in_any_case() {
        assert_eq!(apply("Hola. Nuevo párrafo. Adiós."), "Hola.\n\nAdiós.");
        assert_eq!(apply("Hola. nuevo parrafo. Adiós."), "Hola.\n\nAdiós.");
        assert_eq!(apply("uno, nueva línea, dos"), "uno\ndos");
        assert_eq!(apply("uno NUEVA LINEA dos"), "uno\ndos");
        assert_eq!(apply("uno salto de línea dos"), "uno\ndos");
        assert_eq!(
            apply("dijo abre comillas hola cierra comillas"),
            "dijo \"hola\""
        );
        assert_eq!(
            apply("Dijo Abrir Comillas sí Cerrar Comillas y se fue"),
            "Dijo \"sí\" y se fue"
        );
        assert_eq!(apply("Hola. New paragraph. Adiós."), "Hola.\n\nAdiós.");
    }

    #[test]
    fn italian_phrases_work_in_italian_and_auto_dictations() {
        for language in ["it", "it-IT", "auto", ""] {
            let apply = |text| super::apply(text, language);
            assert_eq!(apply("Ciao. A capo. Come stai?"), "Ciao.\nCome stai?");
            assert_eq!(apply("ciao, vai a capo, come stai"), "ciao\ncome stai");
            assert_eq!(apply("Uno. Nuovo paragrafo. Due."), "Uno.\n\nDue.");
            assert_eq!(apply("uno nuova riga due"), "uno\ndue");
            assert_eq!(
                apply("ha detto apri virgolette sì chiudi virgolette e poi"),
                "ha detto \"sì\" e poi"
            );
            assert_eq!(apply("È a capo del team"), "È a capo del team");
            assert_eq!(apply("a capo dell'ufficio"), "a capo dell'ufficio");
            assert_eq!(apply("Ciao. New line. Grazie"), "Ciao.\nGrazie");
        }
        for language in ["en", "es", "pt-BR"] {
            assert_eq!(super::apply("uno a capo due", language), "uno a capo due");
        }
    }

    #[test]
    fn russian_phrases_work_in_russian_and_auto_dictations() {
        for language in ["ru", "ru-RU", "auto", ""] {
            let apply = |text| super::apply(text, language);
            assert_eq!(
                apply("Привет. Новая строка. Как дела?"),
                "Привет.\nКак дела?"
            );
            assert_eq!(apply("раз, перенос строки, два"), "раз\nдва");
            assert_eq!(apply("Раз. Новый абзац. Два."), "Раз.\n\nДва.");
            assert_eq!(apply("раз НОВЫЙ АБЗАЦ два"), "раз\n\nдва");
            assert_eq!(
                apply("он сказал открыть кавычки да закрыть кавычки и ушёл"),
                "он сказал \"да\" и ушёл"
            );
            assert_eq!(apply("Открой кавычки ёлка, закрой кавычки"), "\"ёлка\"");
            assert_eq!(apply("новая строчка кода"), "новая строчка кода");
            assert_eq!(apply("новые строки"), "новые строки");
        }
        for language in ["en", "uk", "it"] {
            assert_eq!(
                super::apply("раз новая строка два", language),
                "раз новая строка два"
            );
        }
    }

    #[test]
    fn french_phrases_work_in_french_and_auto_dictations() {
        for language in ["fr", "fr-FR", "auto", ""] {
            let apply = |text| super::apply(text, language);
            assert_eq!(
                apply("Bonjour à tous, à la ligne, la réunion est à 15 h."),
                "Bonjour à tous\nla réunion est à 15 h."
            );
            assert_eq!(apply("oui À LA LIGNE non"), "oui\nnon");
            assert_eq!(apply("oui, nouvelle ligne, non"), "oui\nnon");
            assert_eq!(apply("oui retour à la ligne non"), "oui\nnon");
            assert_eq!(apply("oui saut de ligne non"), "oui\nnon");
            assert_eq!(apply("Un. Nouveau paragraphe. Deux."), "Un.\n\nDeux.");
            assert_eq!(apply("Bonjour point à la ligne Merci"), "Bonjour.\nMerci");
            assert_eq!(apply("Bonjour. Point à la ligne. Merci"), "Bonjour.\nMerci");
            assert_eq!(apply("Bonjour, point à la ligne, merci"), "Bonjour.\nmerci");
            assert_eq!(
                apply("il a dit ouvrez les guillemets oui fermez les guillemets et puis"),
                "il a dit «oui» et puis"
            );
            assert_eq!(
                apply("Ouvrir guillemets bonjour, fermer les guillemets."),
                "«bonjour»."
            );
            assert_eq!(apply("Bonjour. New line. Merci"), "Bonjour.\nMerci");
            for text in [
                "la pêche à la ligne",
                "regarde à la ligne 12",
                "une nouvelle ligne de métro",
                "le nouveau paragraphe est plus clair",
                "on est à la ligne de départ",
                "jusqu'à la ligne",
                "un retour à la ligne",
                "un point à la ligne",
                "Entre à la ligne trois",
                "regarde à la ligne douze",
                "va à la ligne deuxième",
                "regarde à la première ligne",
                "Écrivez à la ligne suivante",
                "revenez à la ligne précédente",
                "lisez à la ligne dernière",
            ] {
                assert_eq!(apply(text), text, "{language}: {text}");
            }
        }
        for language in ["en", "es", "it"] {
            assert_eq!(
                super::apply("oui à la ligne non", language),
                "oui à la ligne non"
            );
        }
    }

    #[test]
    fn other_words_are_left_alone() {
        for text in [
            "comillas",
            "una línea lineal",
            "dos parrafos nuevos",
            "nuevo parrafos",
            "The newline character",
            "a new liner",
            "renew line items",
            "line breaker",
            "open quotes",
            "Plain text, nothing to do.",
            "",
        ] {
            assert_eq!(apply(text), text);
        }
    }
    #[test]
    fn paired_quotes_are_bounded_and_leave_other_commands_literal() {
        for (raw, want) in [
            ("quote weekly sync unquote", "\"weekly sync\""),
            (
                "They said quote, check the parser. Unquote.",
                "They said \"check the parser.\"",
            ),
            ("quote: Parser ready end quote.", "\"Parser ready\"."),
            ("quote, Parser ready, unquote,", "\"Parser ready\","),
            ("quote Parser ready. end quote.", "\"Parser ready.\""),
            ("quote are you ready? End quote.", "\"are you ready?\""),
            ("quote stop! Unquote.", "\"stop!\""),
            ("Quote weekly sync end quote.", "\"weekly sync\"."),
            ("quote new line period unquote", "\"new line period\""),
            (
                "Rename quote notes.txt unquote before sending.",
                "Rename \"notes.txt\" before sending.",
            ),
            ("quote version 3.9 unquote", "\"version 3.9\""),
            ("quote example.com end quote.", "\"example.com\"."),
            (
                "new line quote hello unquote period",
                "new line \"hello\" period",
            ),
        ] {
            assert_eq!(apply_paired_quotes(raw), want);
        }
        for raw in [
            "Give me a quote before the end quote please",
            "self-quote hello unquote",
            "single-quote foo unquote",
            "Send me a quote. Don't unquote that string.",
            "quote hello\nworld unquote",
            "quote hello.\rEnd quote.",
            "quote hello end\rquote",
            "quote hello. A new sentence unquote",
            "quote .NET unquote",
            "quote",
            "quote unquote",
            "quote end quote",
            "new line period",
            "quote one two three four five six seven eight nine ten eleven twelve thirteen unquote",
        ] {
            assert_eq!(apply_paired_quotes(raw), raw);
        }
        assert_eq!(
            apply_paired_quotes(
                "quote one two three four five six seven eight nine ten eleven twelve unquote"
            ),
            "\"one two three four five six seven eight nine ten eleven twelve\""
        );
    }
}
