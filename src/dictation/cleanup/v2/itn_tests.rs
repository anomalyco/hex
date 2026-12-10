//! The reference's own ITN cases (`tests/test_itn.py`), one for one.

use super::*;

fn words(spoken: &str) -> Vec<&str> {
    spoken.split_whitespace().collect()
}

#[test]
fn numbers_are_written_as_digits() {
    for (spoken, written) in [
        ("eight eight four one", "8841"),
        ("four oh one seven", "4017"),
        ("twenty four hundred", "2400"),
        ("two hundred fifty", "250"),
        ("one thousand two hundred", "1200"),
        ("forty two", "42"),
        ("three point five", "3.5"),
        ("zero point zero five", "0.05"),
        ("twenty four hundred dollars", "$2,400"),
        ("five hundred dollars", "$500"),
        ("forty two dollars and fifty cents", "$42.50"),
        ("twenty euros", "\u{20ac}20"),
        ("eighty pounds", "\u{a3}80"),
        ("twenty percent", "20%"),
        ("three point five percent", "3.5%"),
        ("seven thirty local", "7:30"),
        ("seven thirty pm", "7:30 pm"),
        ("seven oh five am", "7:05 am"),
        ("nine o'clock", "9:00"),
        ("twenty first", "21st"),
        ("ninth", "9th"),
        ("fifty k", "50k"),
        ("twelve oh eight", "1208"),
        ("twenty oh four", "2004"),
        ("twelve oh eight pm", "12:08 pm"),
        ("one million two hundred thousand", "1200000"),
        ("three billion dollars", "$3,000,000,000"),
    ] {
        assert_eq!(number(&words(spoken)).as_deref(), Some(written), "{spoken}");
    }
}

#[test]
fn a_number_it_does_not_recognise_stays_as_heard() {
    for spoken in [
        "hello world",
        "foo dollars",
        "two two hundred",
        "hundred hundred",
    ] {
        assert_eq!(number(&words(spoken)), None, "{spoken}");
    }
    // Past u128 there is no amount to write.
    let huge = "9".repeat(45);
    assert_eq!(number(&[huge.as_str(), "dollars"]), None);
}

#[test]
fn units_are_written_with_their_abbreviation() {
    for (spoken, written) in [
        ("two hundred fifty milliseconds", "250 milliseconds"),
        ("fifty megabytes", "50 MB"),
        ("four gigabytes", "4 GB"),
        ("seventy two degrees fahrenheit", "72 \u{b0}F"),
        ("twenty one degrees celsius", "21 \u{b0}C"),
        ("twelve kilograms", "12 kg"),
        ("five kilometers", "5 km"),
        ("sixty seconds", "60 seconds"),
        ("ten minutes", "10 minutes"),
        ("twenty five milligrams", "25 milligrams"),
        ("three point five gigahertz", "3.5 GHz"),
        ("one second", "1 second"),
    ] {
        assert_eq!(unit(&words(spoken)).as_deref(), Some(written), "{spoken}");
    }
    for spoken in ["many milliseconds", "five bananas", "twenty second"] {
        assert_eq!(unit(&words(spoken)), None, "{spoken}");
    }
}

#[test]
fn emails_are_joined_at_their_spoken_symbols() {
    for (spoken, written) in [
        ("john at foo dot com", "john@foo.com"),
        (
            "priya dot raman at northwind dot io",
            "priya.raman@northwind.io",
        ),
        ("priya.raman at northwind.io", "priya.raman@northwind.io"),
        (
            "alice underscore chen at example dot org",
            "alice_chen@example.org",
        ),
        ("ops at northwind.io", "ops@northwind.io"),
    ] {
        assert_eq!(email(&words(spoken)).as_deref(), Some(written), "{spoken}");
    }
    for spoken in ["meet at noon", "at foo dot com", "be ops at northwind.io"] {
        assert_eq!(email(&words(spoken)), None, "{spoken}");
    }
}

#[test]
fn links_are_joined_at_their_spoken_symbols() {
    for (spoken, written) in [
        ("foo dot com slash docs", "foo.com/docs"),
        (
            "https colon slash slash docs dot example dot com slash v2",
            "https://docs.example.com/v2",
        ),
        ("w w w dot example dot org", "www.example.org"),
        (
            "northwind.io slash api slash streams",
            "northwind.io/api/streams",
        ),
    ] {
        assert_eq!(url(&words(spoken)).as_deref(), Some(written), "{spoken}");
    }
    assert_eq!(url(&words("hello world")), None);
}

#[test]
fn code_is_joined_and_spoken_identifiers_are_camel_cased() {
    for (spoken, written) in [
        ("foo underscore bar", "foo_bar"),
        ("billing dot t s", "billing.ts"),
        ("src slash main dot r s", "src/main.rs"),
        ("dash dash dry dash run", "--dry-run"),
        ("use state", "useState"),
        ("get user by id", "getUserById"),
        ("at slash", "@/"),
        ("at slash components", "@/components"),
        ("tilde slash", "~/"),
        ("dot dot slash", "../"),
        ("foo colon colon bar", "foo::bar"),
    ] {
        assert_eq!(code(&words(spoken)).as_deref(), Some(written), "{spoken}");
    }
    assert_eq!(code(&words("single")), None);
}

#[test]
fn the_punctuation_around_a_span_stays_with_it() {
    assert_eq!(
        format_with_punctuation(Kind::Number, &words("(two hundred fifty dollars),")).as_deref(),
        Some("($250),")
    );
    assert_eq!(
        format_with_punctuation(Kind::Email, &words("\u{201c}ops at northwind.io.\u{201d}"))
            .as_deref(),
        Some("\u{201c}ops@northwind.io.\u{201d}")
    );
    assert_eq!(
        format_with_punctuation(Kind::Number, &words("hello,")),
        None
    );
}

#[test]
fn explicit_minutes_allow_twenty_four_hour_times() {
    assert_eq!(
        number(&["twenty", "thirty", "hours"]).as_deref(),
        Some("20:30")
    );
    for (lead, words, expected) in [
        ("at", vec!["seven", "thirty"], "7:30"),
        ("by", vec!["ten", "thirteen"], "10:13"),
        ("around", vec!["twenty", "three", "thirty"], "23:30"),
        ("until", vec!["23", "59"], "23:59"),
        ("from", vec!["zero", "30"], "0:30"),
        ("at", vec!["18", "05"], "18:05"),
        ("by", vec!["18", "00"], "18:00"),
    ] {
        assert_eq!(
            format_with_context(Kind::Number, &words, Some(lead), None).as_deref(),
            Some(expected),
            "{lead} {words:?}"
        );
        // Without a clock anchor or time preposition, bare pairs stay prose.
        assert_eq!(number(&words), None, "unanchored {words:?}");
    }
    assert_eq!(number(&["twenty", "one"]).as_deref(), Some("21"));
    assert_eq!(number(&["twenty", "thirty", "pm"]), None);
}

#[test]
fn spoken_years_and_context_guarded_numbers_stay_prose() {
    for words in [
        vec!["twenty", "twenty", "six"],
        vec!["nineteen", "forty", "five"],
        vec!["twenty", "twenty"],
        vec!["ten", "thirteen"],
    ] {
        assert!(!number(&words).is_some_and(|text| text.contains(':')));
    }
    // Prepositions like "by" or "before" must not turn 19xx/20xx years into 24h clocks.
    assert_eq!(
        format_with_context(Kind::Number, &["twenty", "thirty"], Some("by"), None),
        None
    );
    assert_eq!(
        number(&["seven", "thirty", "a.m."]).as_deref(),
        Some("7:30 am")
    );
    assert_eq!(
        number(&["seven", "thirty", "p.m."]).as_deref(),
        Some("7:30 pm")
    );
    // Partial cardinals before scale words and standalone ordinals before "one" stay prose.
    for scale in ["hundred", "thousand", "million", "billion"] {
        assert_eq!(
            format_with_context(Kind::Number, &["one"], Some("are"), Some(scale)),
            None,
            "{scale}"
        );
    }
    assert_eq!(
        format_with_context(Kind::Number, &["second"], Some("the"), Some("one")),
        None
    );
    assert_eq!(
        format_with_context(Kind::Number, &["second"], Some("a"), Some("please")),
        None
    );
    assert_eq!(
        format_with_context(Kind::Number, &["one", "hundred", "percent"], None, None).as_deref(),
        Some("100%")
    );
}

#[test]
fn code_tables_stay_sorted_and_reject_plain_english_prose_spans() {
    for table in [
        code::SYMBOL_META_NOUNS,
        code::SLASH_PROSE_MODIFIERS,
        code::PROSE_CAMEL_BLOCKLIST,
        code::EXPLICIT_CAMEL_HEAD_BLOCKLIST,
        code::DOT_PROSE_NOUNS,
        code::LEADING_DOT_ALLOWLIST,
        code::REACT_HOOK_STEMS,
    ] {
        for pair in table.windows(2) {
            assert!(pair[0] < pair[1], "unsorted code table: {:?}", pair);
        }
    }

    for prose in [
        "blank fill blank file",
        "blank fill blank file rule",
        "tuple variant",
        "tuple variant would be great",
        "tokens rose",
        "token count",
        "why did tokens rose rise",
        "why did token count rise",
        "extra slash icon",
        "weird extra slash icon",
        "slash icon",
        "extra slash",
        "slash",
        "slash command",
        "forward slash key",
        "plus button",
        "look at main",
        "camel case",
        "camel case identifier",
        "camel case in typescript",
        "camel case or snake case",
        "use camel case",
        "use tuple variant",
        "on hover",
        "dot product",
        "dot products",
        "vector dot product",
        "matrix dot products",
        "dot notation",
        "dot matrix",
        "dot word",
        "dot summary",
        "the dot release",
    ] {
        assert_eq!(code(&words(prose)), None, "{prose}");
    }

    for (spoken, written) in [
        ("foo slash bar", "foo/bar"),
        ("src slash main dot rs", "src/main.rs"),
        ("api underscore key", "api_key"),
        ("dot env", ".env"),
        ("dot gitignore", ".gitignore"),
        ("dot rs", ".rs"),
        ("camel case foo bar", "fooBar"),
        ("camel case tuple variant", "tupleVariant"),
        ("camelCase blank fill", "blankFill"),
        ("lower camel case token count", "tokenCount"),
        ("set state", "setState"),
        ("on key down", "onKeyDown"),
        ("get userId", "getUserId"),
    ] {
        assert_eq!(code(&words(spoken)).as_deref(), Some(written), "{spoken}");
    }
}
