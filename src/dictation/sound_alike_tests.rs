use super::*;

fn spell(terms: &[&str], text: &str) -> String {
    apply(terms, text, "en")
}

/// iOS's `SoundAlikeSpellingTests`, case for case: what Apple Speech and
/// Parakeet wrote for these names.
#[test]
fn writes_the_listed_spelling_of_a_name_heard_another_way() {
    let names = [
        "Stacey",
        "Jon",
        "Katherine",
        "Sara",
        "Kris",
        "Aimee",
        "Bryan",
        "Rachael",
        "Meghan",
        "Phillip",
    ];
    let cases = [
        (
            "Can you send the invoice to Stacy tomorrow?",
            "Can you send the invoice to Stacey tomorrow?",
        ),
        (
            "Stacy and John are coming over tonight.",
            "Stacey and Jon are coming over tonight.",
        ),
        (
            "We're going to Catherine's party.",
            "We're going to Katherine's party.",
        ),
        ("I borrowed Sarah’s car.", "I borrowed Sara’s car."),
        (
            "Chris sent over the designs.",
            "Kris sent over the designs.",
        ),
        ("Thanks, Amy, that helped.", "Thanks, Aimee, that helped."),
        (
            "Brian booked it with Rachel and Megan.",
            "Bryan booked it with Rachael and Meghan.",
        ),
        ("Philip is late.", "Phillip is late."),
    ];
    for (heard, written) in cases {
        assert_eq!(spell(&names, heard), written);
    }
}

#[test]
fn sounds_alike_only_inside_a_sentence() {
    assert_eq!(
        spell(&["Geoff"], "Let's invite Jeff to the dinner."),
        "Let's invite Geoff to the dinner."
    );
    assert_eq!(
        spell(&["Vercel"], "We deploy the site on Versal."),
        "We deploy the site on Vercel."
    );
    assert_eq!(
        spell(&["Geoff"], "Jeff fixed the printer."),
        "Jeff fixed the printer."
    );
    assert_eq!(
        spell(&["Geoff"], "Done. Jeff fixed it."),
        "Done. Jeff fixed it."
    );
    assert_eq!(
        spell(&["Studio"], "We read A Study in Scarlet."),
        "We read A Study in Scarlet."
    );
}

#[test]
fn leaves_other_words_alone() {
    assert_eq!(spell(&["Marc"], "I mark the spot."), "I mark the spot.");
    assert_eq!(
        spell(&["Jon"], "Join us. Jen and Jan came."),
        "Join us. Jen and Jan came."
    );
    assert_eq!(
        spell(&["Aimee"], "Aim higher. Am I late?"),
        "Aim higher. Am I late?"
    );
    assert_eq!(spell(&["Rune"], "Run the tests."), "Run the tests.");
    assert_eq!(
        spell(&["Sara", "Sarah"], "Sarah and Sara met."),
        "Sarah and Sara met."
    );
    assert_eq!(
        spell(&["kubectl", "Al"], "Ask Cubectl and Al."),
        "Ask Cubectl and Al."
    );
    assert_eq!(spell(&["Stacey"], "STACY said hi."), "STACY said hi.");
    assert_eq!(
        apply(&["Stacey"], "Ich habe Stacy angerufen.", "de"),
        "Ich habe Stacy angerufen."
    );
}

#[test]
fn two_terms_that_fit_equally_leave_the_word_as_heard() {
    assert_eq!(spell(&["Stacey", "Stacie"], "Ask Stacy."), "Ask Stacy.");
}

/// Names from other languages, written without their accents by the model,
/// in any dictation language.
#[test]
fn a_name_written_without_its_accents_takes_them() {
    let names = [
        "Žofie",
        "José",
        "Müller",
        "Björn",
        "Łukasz",
        "Søren",
        "François",
    ];
    assert_eq!(
        spell(&names, "I asked Zofie and Jose about it."),
        "I asked Žofie and José about it."
    );
    assert_eq!(
        spell(&names, "Send it to Muller, Bjorn and Lukasz."),
        "Send it to Müller, Björn and Łukasz."
    );
    assert_eq!(
        apply(&names, "Schick es an Soren und Francois.", "de"),
        "Schick es an Søren und François."
    );
    // Sounding alike stays English-only.
    assert_eq!(apply(&["Geoff"], "Lade Jeff ein.", "de"), "Lade Jeff ein.");
    // A lowercase word is never a name.
    assert_eq!(spell(&names, "no way jose"), "no way jose");
}

#[test]
fn split_compounds_are_joined() {
    let terms = [
        "HiveMind",
        "OpenCode",
        "TypeGPU",
        "SvelteKit",
        "kubectl",
        "GitHub",
    ];
    assert_eq!(
        spell(&terms, "Ask hive mind to run it."),
        "Ask HiveMind to run it."
    );
    assert_eq!(
        spell(&terms, "Open Code is running."),
        "OpenCode is running."
    );
    assert_eq!(
        spell(&terms, "I wrote it in type GPU and svelte kit."),
        "I wrote it in TypeGPU and SvelteKit."
    );
    assert_eq!(
        spell(&terms, "Run kube ctl get pods."),
        "Run kubectl get pods."
    );
    assert_eq!(
        spell(&terms, "Push to git-hub's main branch."),
        "Push to GitHub's main branch."
    );
}

#[test]
fn split_compounds_that_sound_alike_are_joined() {
    assert_eq!(
        spell(&["kubectl"], "Run cube cuttle apply."),
        "Run kubectl apply."
    );
    assert_eq!(
        spell(&["SvelteKit"], "We moved to svelt kit."),
        "We moved to SvelteKit."
    );
    // What Parakeet wrote for "The HiveMind job finished" (tests/fixtures/vocabulary).
    assert_eq!(
        spell(&["HiveMind"], "The hive mine job finished."),
        "The HiveMind job finished."
    );
    // Only in English.
    assert_eq!(
        apply(&["kubectl"], "Lance cube cuttle.", "fr"),
        "Lance cube cuttle."
    );
}

#[test]
fn ordinary_speech_with_vocabulary_words_is_left_alone() {
    let terms = [
        "Hex",
        "OpenCode",
        "Rune",
        "Scrawl",
        "Effect",
        "Anomaly",
        "Dax",
        "Aiden",
        "Kit",
        "Parakeet",
        "Moonshine",
        "GPUI",
        "Sparkle",
        "Argon",
        "Astra",
        "HiveMind",
        "kubectl",
    ];
    for said in [
        "The avatar on the checks looked odd.",
        "Tom Hanks read the text aloud.",
        "That had no effect on the open source code.",
        "The rune on the stone was carved by hand.",
        "We saw a parakeet in the tree.",
        "The moon shine was bright, and the sparkle faded.",
        "My kit is in the car.",
        "Open the code review, then close it.",
        "A hive of bees, mind you.",
        "The cube is cute.",
        "Kids cut the tall grass.",
    ] {
        assert_eq!(spell(&terms, said), said);
    }
}

#[test]
fn urls_paths_and_identifiers_are_never_changed() {
    let terms = ["Stacey", "OpenCode", "kubectl"];
    for said in [
        "See https://example.com/open/code for details.",
        "Email stacy@example.com today.",
        "Edit src/open code.rs now.",
        "Call open_code then Stacy.method.",
    ] {
        assert_eq!(spell(&terms, said), said);
    }
}

#[test]
fn a_word_another_term_spells_is_never_rewritten() {
    assert_eq!(
        spell(&["Open", "OpenCode"], "Ask Open code."),
        "Ask Open code."
    );
    assert_eq!(
        spell(&["Geoff", "Jeff"], "Let's invite Jeff."),
        "Let's invite Jeff."
    );
}

#[test]
fn letters_fold_accents_and_ligatures() {
    assert_eq!(letters("Žofie"), "zofie");
    assert_eq!(letters("Straße"), "strasse");
    assert_eq!(letters("Ærøskøbing"), "aeroskobing");
    assert_eq!(letters("Łódź"), "lodz");
    assert_eq!(letters("TypeGPU-2"), "typegpu2");
}

/// Re-spells a `hex benchmark-transcription` JSONL's clip transcripts with
/// the manifest's vocabulary, as a model without its own biasing would get
/// them: `HEX_SOUND_ALIKE_EVAL=<manifest>:<in.jsonl>:<out.jsonl>`. Score both
/// files with `scripts/vocabulary-eval.py score`.
#[test]
#[ignore = "needs a benchmark JSONL; see tests/fixtures/vocabulary/README.md"]
fn respell_a_benchmark_run() {
    let spec = std::env::var("HEX_SOUND_ALIKE_EVAL").expect("HEX_SOUND_ALIKE_EVAL");
    let mut parts = spec.splitn(3, ':');
    let (manifest, input, output) = (
        parts.next().unwrap(),
        parts.next().unwrap(),
        parts.next().unwrap(),
    );
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap();
    let terms: Vec<&str> = manifest["vocabulary"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let mut out = String::new();
    for line in std::fs::read_to_string(input).unwrap().lines() {
        let mut row: serde_json::Value = serde_json::from_str(line).unwrap();
        if row["type"] == "clip"
            && let Some(text) = row["transcript"].as_str()
        {
            row["transcript"] = apply(&terms, text, "en").into();
        }
        out.push_str(&row.to_string());
        out.push('\n');
    }
    std::fs::write(output, out).unwrap();
}

/// One prepared vocabulary serves a transcript's text, segments and timed
/// words, each read in its own context.
#[test]
fn a_prepared_vocabulary_reads_each_text_on_its_own() {
    let matcher = Matcher::new(&["Geoff", "OpenCode"], "en");
    assert_eq!(
        matcher.apply("Let's invite Jeff to open code."),
        "Let's invite Geoff to OpenCode."
    );
    assert_eq!(matcher.apply("Jeff"), "Jeff");
    assert_eq!(matcher.apply(""), "");
    assert_eq!(
        matcher.apply("Let's invite Jeff."),
        apply(&["Geoff", "OpenCode"], "Let's invite Jeff.", "en")
    );
}
