//! Labs › Spoken formatting: whole spoken phrases ("new line", "line
//! break", "new paragraph", "open quote", "close quote", and "quote" …
//! "unquote" around words, #1167) become line breaks
//! and quotation marks, in English and Spanish ("nuevo párrafo", "nueva
//! línea", "abre comillas", …), and in Italian and "auto" dictations also
//! Italian ("a capo", "nuovo paragrafo", "apri virgolette", …; #4059), and
//! in Russian and "auto" dictations also Russian ("новая строка", "новый
//! абзац", "открыть кавычки", …; #4190).
//! Matching ignores case and accents and needs word boundaries, so
//! "newline" or "new liner" stay as they are. The commas, periods, and
//! spaces a model puts around a command go with it.

#[derive(Clone, Copy)]
enum Command {
    Break(&'static str),
    OpenQuote,
    CloseQuote,
}

const COMMANDS: &[(&[&str], Command)] = &[
    (&["new", "paragraph"], Command::Break("\n\n")),
    (&["new", "line"], Command::Break("\n")),
    (&["line", "break"], Command::Break("\n")),
    (&["open", "quote"], Command::OpenQuote),
    (&["close", "quote"], Command::CloseQuote),
    (&["nuevo", "parrafo"], Command::Break("\n\n")),
    (&["nueva", "linea"], Command::Break("\n")),
    (&["salto", "de", "linea"], Command::Break("\n")),
    (&["abrir", "comillas"], Command::OpenQuote),
    (&["abre", "comillas"], Command::OpenQuote),
    (&["cerrar", "comillas"], Command::CloseQuote),
    (&["cierra", "comillas"], Command::CloseQuote),
];

/// The Italian phrases, read only in Italian and "auto" dictations. "a capo"
/// is also "at the head of", so "a capo del team" stays as it is.
const ITALIAN: &[(&[&str], Command)] = &[
    (&["nuovo", "paragrafo"], Command::Break("\n\n")),
    (&["nuova", "riga"], Command::Break("\n")),
    (&["nuova", "linea"], Command::Break("\n")),
    (&["vai", "a", "capo"], Command::Break("\n")),
    (&["a", "capo"], Command::Break("\n")),
    (&["apri", "virgolette"], Command::OpenQuote),
    (&["aperte", "virgolette"], Command::OpenQuote),
    (&["chiudi", "virgolette"], Command::CloseQuote),
    (&["chiuse", "virgolette"], Command::CloseQuote),
];

/// The Russian phrases, read only in Russian and "auto" dictations. "ё" is
/// matched as "е", so "перенос строки" and "Новая строка" both match.
const RUSSIAN: &[(&[&str], Command)] = &[
    (&["новыи", "абзац"], Command::Break("\n\n")),
    (&["новая", "строка"], Command::Break("\n")),
    (&["перенос", "строки"], Command::Break("\n")),
    (&["открыть", "кавычки"], Command::OpenQuote),
    (&["открои", "кавычки"], Command::OpenQuote),
    (&["открываю", "кавычки"], Command::OpenQuote),
    (&["закрыть", "кавычки"], Command::CloseQuote),
    (&["закрои", "кавычки"], Command::CloseQuote),
    (&["закрываю", "кавычки"], Command::CloseQuote),
];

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

/// `c` lowercased with Spanish and Italian accents dropped, and Russian "ё"
/// and "й" read as "е" and "и", as the phrase lists are written: "Párrafo"
/// reads as "parrafo" and "Новый" as "новыи".
pub(super) fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    let lower = match (lower.next(), lower.next()) {
        (Some(single), None) => single,
        _ => c,
    };
    match lower {
        'á' | 'à' => 'a',
        'é' | 'è' => 'e',
        'í' | 'ì' => 'i',
        'ó' | 'ò' => 'o',
        'ú' | 'ù' | 'ü' => 'u',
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
    };
    apply_commands(transcript, true, languages)
}

/// Which language-specific phrase lists a dictation reads, beyond the
/// English and Spanish ones every dictation reads.
#[derive(Clone, Copy, Default)]
struct Languages {
    italian: bool,
    russian: bool,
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
            index = emit(&mut out, Command::CloseQuote, &chars, end);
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
            index = emit(&mut out, Command::OpenQuote, &chars, end);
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
    COMMANDS
        .iter()
        .chain(italian)
        .chain(russian)
        .find_map(|(words, command)| {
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
            let word_end = chars
                .get(position)
                .is_none_or(|next| !next.is_alphanumeric());
            let head_of = words.ends_with(&["a", "capo"]) && head_of_follows(chars, position);
            (word_end && !head_of).then_some((*command, position))
        })
}

/// Whether "di", "del", "dell'", … follows `from` on the same line.
fn head_of_follows(chars: &[char], from: usize) -> bool {
    let start = skip(chars, from, &[]);
    let word: String = chars[start..]
        .iter()
        .take_while(|c| c.is_alphanumeric())
        .map(|&c| fold(c))
        .collect();
    HEAD_OF.contains(&word.as_str())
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
        Command::OpenQuote => {
            trim_end(out, &[]);
            if out
                .chars()
                .next_back()
                .is_some_and(|last| !matches!(last, '\n' | '(' | '[' | '"'))
            {
                out.push(' ');
            }
            out.push('"');
            skip(chars, end, &[',', '.', ':'])
        }
        Command::CloseQuote => {
            trim_end(out, &[',']);
            out.push('"');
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
