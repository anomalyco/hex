use super::*;

fn run(text: &str) -> String {
    apply_if(text, "en", true, &[])
}

#[test]
fn the_list_is_sorted_unique_and_every_pair_names_a_listed_term() {
    for window in TERMS.windows(2) {
        assert!(
            window[0].written < window[1].written,
            "unsorted: {}",
            window[1].written
        );
    }
    for (_, _, written) in PAIRS {
        assert!(
            TERMS.iter().any(|term| term.written == *written),
            "{written}"
        );
    }
    // A recased lowercase word must never be a common English word.
    for term in TERMS.iter().filter(|term| term.recase) {
        let lower = term.written.to_ascii_lowercase();
        assert!(
            !crate::dictation::short_terms::is_short_english_stopword(&lower),
            "{lower} is an English word"
        );
    }
}

#[test]
fn spoken_letters_join_into_listed_terms() {
    for (heard, written) in [
        (
            "Call the a p i from the server.",
            "Call the API from the server.",
        ),
        (
            "Call the A P I from the server.",
            "Call the API from the server.",
        ),
        (
            "Call the a p I from the server.",
            "Call the API from the server.",
        ),
        (
            "Call the A. P. I. from the server.",
            "Call the API from the server.",
        ),
        (
            "Call the a.p.i. from the server.",
            "Call the API from the server.",
        ),
        (
            "Call the A.P.I from the server.",
            "Call the API from the server.",
        ),
        ("S S H into the box.", "SSH into the box."),
        ("The u i looks broken.", "The UI looks broken."),
        ("The C I C D pipeline failed.", "The CI/CD pipeline failed."),
        ("Merge both p r s.", "Merge both PRs."),
        ("The A P I's docs are old.", "The API's docs are old."),
        ("Check the (c s s) file.", "Check the (CSS) file."),
        ("Install it with n p m.", "Install it with npm."),
        ("Is it the G P U?", "Is it the GPU?"),
        ("We use A. W. S.", "We use AWS."),
        ("Add more R A M.", "Add more RAM."),
    ] {
        assert_eq!(run(heard), written, "{heard}");
    }
}

#[test]
fn an_article_before_spelled_letters_stays_a_word() {
    assert_eq!(run("Open a p r please."), "Open a PR please.");
    assert_eq!(run("It needs a c s s file."), "It needs a CSS file.");
}

#[test]
fn a_dotted_run_keeps_its_last_dot_only_as_a_full_stop() {
    assert_eq!(
        run("Use the A. P. I. Then stop."),
        "Use the API. Then stop."
    );
    assert_eq!(run("Use the A. P. I."), "Use the API.");
    assert_eq!(
        run("Use the A. P. I., then stop."),
        "Use the API, then stop."
    );
}

#[test]
fn whole_words_take_the_listed_spelling() {
    for (heard, written) in [
        (
            "open a pr for the api change",
            "open a PR for the API change",
        ),
        (
            "merge both prs and review the apis",
            "merge both PRs and review the APIs",
        ),
        (
            "The api's docs are out of date.",
            "The API's docs are out of date.",
        ),
        (
            "The API'S docs are out of date.",
            "The API's docs are out of date.",
        ),
        ("Merge both PRS.", "Merge both PRs."),
        (
            "Install it with NPM on macos and ios.",
            "Install it with npm on macOS and iOS.",
        ),
        ("Push the branch to github.", "Push the branch to GitHub."),
        ("Push the branch to Github.", "Push the branch to GitHub."),
        ("IOS builds are green.", "iOS builds are green."),
        (
            "Convert the json file to yaml.",
            "Convert the JSON file to YAML.",
        ),
        (
            "we need more gpu, cpu and ram",
            "we need more GPU, CPU and ram",
        ),
        ("Set up CI CD on AWS.", "Set up CI/CD on AWS."),
        ("Set up ci/cd today.", "Set up CI/CD today."),
        ("The llm runs inside a tui.", "The LLM runs inside a TUI."),
        ("Mac OS is fine.", "macOS is fine."),
        ("Push to git hub.", "Push to GitHub."),
    ] {
        assert_eq!(run(heard), written, "{heard}");
    }
}

#[test]
fn distractors_stay_as_heard() {
    for text in [
        "I ate a pie at lunch.",
        "I want a pea and a bean.",
        "The sea is red again.",
        "Ram the door, then cd into the folder.",
        "I got a B on the test.",
        "Is it a I or a?",
        "Then I said a word.",
        "Plan A is fine, and so is plan B.",
        "My id is showing and the ides of March came.",
        "Open the os module.",
        "Did I do it?",
        "I'm sure I'd go.",
        "Type script names here.",
        "We went to the U S last year.",
    ] {
        assert_eq!(run(text), text, "{text}");
    }
}

#[test]
fn code_paths_and_addresses_stay_as_written() {
    for text in [
        "Edit api.ts and src/api/routes.rs now.",
        "Hit https://example.com/api today.",
        "Mail api@example.com about it.",
        "Run `npm i json` and `cd /tmp/api` there.",
        "Use the --json flag.",
        "Set API_KEY first.",
    ] {
        assert_eq!(run(text), text, "{text}");
    }
}

#[test]
fn a_saved_spelling_wins_and_saved_capital_terms_join_from_letters() {
    let saved = vec!["Api".to_owned(), "GPUI".to_owned(), "gRPC".to_owned()];
    assert_eq!(
        apply_if("the api and the a p i", "en", true, &saved),
        "the Api and the Api"
    );
    assert_eq!(
        apply_if("we removed g p u i and g r p c", "en", true, &saved),
        "we removed GPUI and gRPC"
    );
}

#[test]
fn off_unchecked_and_empty_dictations_are_untouched() {
    assert_eq!(apply_if("the a p i", "en", false, &[]), "the a p i");
    assert_eq!(apply_if("l'api", "fr", false, &[]), "l'api");
    assert_eq!(apply_if("the a p i", "de", true, &[]), "the a p i");
    assert_eq!(apply_if("the a p i", "auto", true, &[]), "the a p i");
    assert_eq!(apply_if("the api", "en-GB", true, &[]), "the API");
    assert_eq!(apply_if("", "en", true, &[]), "");
}

#[test]
fn line_breaks_and_spacing_are_kept() {
    assert_eq!(
        run("the api\n- the u i\n\n  json"),
        "the API\n- the UI\n\n  JSON"
    );
}

#[test]
fn the_fixture_cases_come_out_as_expected() {
    let cases = include_str!("../../tests/fixtures/tech-words/cases.tsv");
    let mut failures = Vec::new();
    for line in cases.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split('\t');
        let (Some(kind), Some(heard), Some(expected)) =
            (fields.next(), fields.next(), fields.next())
        else {
            panic!("malformed case: {line}");
        };
        let got = run(heard);
        if got != expected {
            failures.push(format!(
                "{kind} {heard:?}: got {got:?}, expected {expected:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn french_dictations_spell_terms_and_keep_french_words() {
    for (heard, written) in [
        (
            "Tu peux appeler l'api depuis github ?",
            "Tu peux appeler l'API depuis GitHub ?",
        ),
        ("On passe par l'a p i", "On passe par l'API"),
        ("Regarde les prs", "Regarde les PRs"),
        (
            "Une erreur d\u{2019}url, qu'ios refuse.",
            "Une erreur d\u{2019}URL, qu'iOS refuse.",
        ),
        (
            "Prends ceux ci, pas celui-ci.",
            "Prends ceux ci, pas celui-ci.",
        ),
        (
            "La c i passe, et la ci cd aussi.",
            "La CI passe, et la CI/CD aussi.",
        ),
        ("Il y a un bug, il l'a vu.", "Il y a un bug, il l'a vu."),
        ("Aujourd'hui l'appli marche.", "Aujourd'hui l'appli marche."),
    ] {
        assert_eq!(apply_if(heard, "fr-FR", true, &[]), written, "{heard}");
    }
}

#[test]
fn italian_dictations_spell_terms_and_keep_italian_words() {
    for (heard, written) in [
        ("Apri la pr su github", "Apri la PR su GitHub"),
        ("Chiama l'a p i dall'ide.", "Chiama l'API dall'IDE."),
        (
            "Ci vediamo, le api fanno il miele d'api.",
            "Ci vediamo, le api fanno il miele d'api.",
        ),
        ("Il server e i client", "Il server e i client"),
    ] {
        assert_eq!(apply_if(heard, "it", true, &[]), written, "{heard}");
    }
}

#[test]
fn english_keeps_apostrophe_words_whole() {
    assert_eq!(run("l'api and d'url"), "l'api and d'url");
}
