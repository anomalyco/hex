use super::*;
use serde_json::json;

fn fixture() -> String {
    json!({
        "schema_version":3,"max_seq_len":512,"expected_folded_matmuls":45,"prefix_tokens":false,
        "action_crf":{"start":vec![0.;15],"end":vec![0.;15],"trans":vec![vec![0.;15];15]},
        "punct_pair":{"weight":vec![vec![0.;131];9],"bias":vec![0.;9]},
        "decode":{"delete_openers":true,"min_punct_edit_prob":0.5},
        "schema":{"heads":{
            "action":crf::ACTION_NAMES,"punct_edit":config::PUNCT_NAMES,"case_edit":config::CASE_NAMES,
            "span":super::super::decode::SCHEMA[3].1
        }}
    }).to_string()
}
pub(in crate::dictation::cleanup::v2) fn config() -> Config {
    Config::parse(&fixture()).unwrap()
}
fn keep(count: usize) -> Vec<Logits> {
    (0..count)
        .map(|_| {
            let mut l = Logits::default();
            l.action[0] = 20.;
            l.case[0] = 20.;
            l.span[0] = 20.;
            l
        })
        .collect()
}
#[test]
fn schema_rejects_wrong_versions_dimensions_labels_and_thresholds() {
    let c = config();
    assert_eq!(c.expected_folded_matmuls, 45);
    assert_eq!(config::OUTPUTS.len(), 5);
    for (from, to) in [
        ("\"schema_version\":3", "\"schema_version\":4"),
        ("B_OPENER", "DELETE_OPENER"),
        ("\"max_seq_len\":512", "\"max_seq_len\":2"),
    ] {
        assert!(Config::parse(&fixture().replace(from, to)).is_err());
    }
    let mut j: serde_json::Value = serde_json::from_str(&fixture()).unwrap();
    j["punct_pair"]["weight"] = json!([[1.]]);
    assert!(Config::parse(&j.to_string()).is_err());
    assert!(Logits::from_heads(&[vec![0.; 15]], 1).is_err());
    let heads: Vec<_> = config::WIDTHS.iter().map(|w| vec![0.; 2 * w]).collect();
    assert_eq!(Logits::from_heads(&heads, 2).unwrap().len(), 2);
    let mut bad = heads;
    bad[0][0] = f32::NAN;
    assert!(Logits::from_heads(&bad, 2).is_err());
}
#[test]
fn all_keep_is_byte_identical_and_unpunctuated_nonseams_cannot_change() {
    let mut c = config();
    c.punct_pair.bias[0] = 20.;
    for text in [
        "  So—um—the “useState”\t",
        "中文 and English。",
        "--no-verify  https://x.test/a--b",
        "“hi,” she said.",
    ] {
        let atoms = Atoms::new(text);
        let logits = keep(atoms.items.len());
        for asr in [Asr::Qwen3, Asr::Apple] {
            assert_eq!(
                decode(&atoms, &logits, &c, asr, &ProtectedTerms::default())
                    .unwrap()
                    .0,
                text
            );
        }
    }
}
#[test]
fn surviving_pairs_strip_only_the_deletion_seam_and_keep_code() {
    let atoms = Atoms::new("We can, uh, ship");
    let mut logits = keep(4);
    logits[2].action[0] = 0.;
    logits[2].action[3] = 20.;
    let mut c = config();
    c.punct_pair.bias[1] = 20.;
    let (text, states, _) =
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default()).unwrap();
    assert_eq!(text, "We can ship");
    assert_eq!(states, [0, 0, 3, 0]);
    let atoms = Atoms::new("useState uh, works");
    let mut logits = keep(3);
    logits[1].action[0] = 0.;
    logits[1].action[3] = 20.;
    logits[0].case[0] = 0.;
    logits[0].case[3] = 20.;
    c.punct_pair.bias[1] = 0.;
    c.punct_pair.bias[3] = 20.;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "useState works"
    );
}
#[test]
fn a_protected_atom_restores_the_entire_structural_span() {
    let atoms = Atoms::new("I useState now");
    let mut logits = keep(3);
    logits[0].action = [0.; 15];
    logits[0].action[8] = 20.;
    logits[1].action = [0.; 15];
    logits[1].action[10] = 20.;
    let result = decode(
        &atoms,
        &logits,
        &config(),
        Asr::Qwen3,
        &ProtectedTerms::default(),
    )
    .unwrap();
    assert_eq!(result.0, "I useState now");
    assert_eq!(result.1, [0, 0, 0]);
    assert_eq!(result.2, 2);
}
#[test]
fn pure_v2_bypasses_stutter_and_punctuation_rescue() {
    use super::super::{
        decode::{Decode, Tag},
        render,
    };
    let words = ["we", "we", "should", "ship"];
    let tags = vec![Tag::KEEP; words.len()];
    assert_eq!(
        render::render_pure("we we should ship", &tags, &Decode::default()),
        "we we should ship"
    );
}
#[test]
fn core_ml_cleanup_loads_are_cpu_locked_on_both_platforms() {
    // Source-level ABI guard covers all loaders without requiring model assets
    // or Core ML hardware. Accelerator correctness needs the real-model fixture.
    for source in [
        include_str!("../../../../cleanup_tagger.swift"),
        include_str!("../../../../../ios/HEXMobile/CleanupV3/CleanupV3Engine.swift"),
    ] {
        let loads = source.matches("configuration.computeUnits =").count();
        assert_eq!(loads, 1);
        assert!(source.contains("configuration.computeUnits = .cpuOnly"));
        assert!(!source.contains("configuration.computeUnits = computeUnits"));
    }
}

#[test]
fn tail_terminal_migration_and_surface_masks_are_delta_only() {
    let atoms = Atoms::new("Ship it, uh.  ");
    let mut logits = keep(3);
    logits[2].action = [0.; 15];
    logits[2].action[3] = 20.;
    let mut c = config();
    c.punct_pair.bias[3] = 20.;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "Ship it.  "
    );

    // A colon is not an allowed Qwen seam edit, even with dominant logits.
    c.punct_pair.bias[3] = 0.;
    c.punct_pair.bias[6] = 40.;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "Ship it,  "
    );

    // Parakeet can punctuate an unpunctuated gap, not overwrite a raw comma.
    let atoms = Atoms::new("We can, ship");
    c.punct_pair.bias[6] = 0.;
    c.punct_pair.bias[3] = 20.;
    let text = decode(
        &atoms,
        &keep(3),
        &c,
        Asr::Parakeet,
        &ProtectedTerms::default(),
    )
    .unwrap()
    .0;
    assert_eq!(text, "We. can, ship.");
}

#[test]
fn itn_tail_uses_the_next_survivor_and_never_formats_half_a_run() {
    let atoms = Atoms::new("two hundred uh.");
    let mut logits = keep(3);
    logits[0].span[0] = 0.;
    logits[0].span[1] = 20.;
    logits[1].span[0] = 0.;
    logits[1].span[2] = 20.;
    logits[2].action = [0.; 15];
    logits[2].action[3] = 20.;
    let mut c = config();
    c.punct_pair.bias[3] = 20.;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "200."
    );

    logits[1].action = [0.; 15];
    logits[1].action[3] = 20.;
    c.punct_pair.bias[3] = 0.;
    c.punct_pair.bias[0] = 20.;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "two"
    );
}

#[test]
fn punctuated_asr_repairs_raw_clause_marks_with_its_own_threshold() {
    for asr in [Asr::Qwen3, Asr::Apple] {
        for (raw, edit, case_at, case_edit, expected) in [
            ("It runs. For an hour", 1, 2, 2, "It runs for an hour"),
            ("An hour, maybe later", 3, 2, 1, "An hour. Maybe later"),
            ("It runs. for an hour", 2, 0, 0, "It runs, for an hour"),
        ] {
            let atoms = Atoms::new(raw);
            let mut logits = keep(atoms.items.len());
            logits[case_at].case = [0.; 4];
            logits[case_at].case[case_edit] = 20.;
            let mut c = config();
            c.punct_pair.bias[edit] = 20.;
            assert_eq!(
                decode(&atoms, &logits, &c, asr, &ProtectedTerms::default())
                    .unwrap()
                    .0,
                expected
            );
            // Lower confidence must retain the recognizer's punctuation.
            c.punct_pair.bias[edit] = 2.;
            assert_eq!(
                decode(
                    &atoms,
                    &keep(atoms.items.len()),
                    &c,
                    asr,
                    &ProtectedTerms::default()
                )
                .unwrap()
                .0,
                raw
            );
        }
        let atoms = Atoms::new("plain words stay");
        let mut c = config();
        c.punct_pair.bias[3] = 20.;
        assert_eq!(
            decode(&atoms, &keep(3), &c, asr, &ProtectedTerms::default())
                .unwrap()
                .0,
            "plain words stay"
        );
    }
    let mut json: serde_json::Value = serde_json::from_str(&fixture()).unwrap();
    assert_eq!(config().decode.min_nonseam_punct_edit_prob, 0.85);
    json["decode"]["min_nonseam_punct_edit_prob"] = json!(1.1);
    assert!(Config::parse(&json.to_string()).is_err());
}

#[test]
fn integer_seam_punctuation_is_editable_but_structured_tokens_are_locked() {
    for (word, expected) in [
        ("1800,", "1800?"),
        ("2026.", "2026?"),
        ("3.14,", "3.14,"),
        ("v3.6,", "v3.6,"),
        ("useState,", "useState,"),
        ("main.rs,", "main.rs,"),
        ("a_b,", "a_b,"),
        ("a-b,", "a-b,"),
        ("x@y.test,", "x@y.test,"),
    ] {
        let raw = format!("{word} uh");
        let atoms = Atoms::new(&raw);
        let mut logits = keep(2);
        logits[1].action = [0.; 15];
        logits[1].action[3] = 20.;
        let mut c = config();
        c.punct_pair.bias[4] = 20.;
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            expected
        );
    }
}

#[test]
fn v3_formats_anchored_clocks_without_changing_other_whitespace() {
    let raw = "  at 1800\tand from 9 to 17, 30 local  ";
    let atoms = Atoms::new(raw);
    let mut c = config();
    c.punct_pair.bias[0] = 20.;
    assert_eq!(
        decode(
            &atoms,
            &keep(atoms.items.len()),
            &c,
            Asr::Qwen3,
            &ProtectedTerms::default()
        )
        .unwrap()
        .0,
        "  at 18:00\tand from 9:00 to 17:30 local  "
    );
}

#[test]
fn live_cleanup_dispatches_v3_with_asr_metadata_and_fails_open_atomically() {
    use super::super::{budget, clean_with_lines, live, post};
    use std::sync::Arc;
    let mut config = config();
    config.punct_pair.bias[3] = 20.;
    let config = Arc::new(config);
    for (asr, expected) in [
        (Asr::Qwen3, "  plain\twords\n\nnext "),
        (Asr::Apple, "  plain\twords\n\nnext "),
        (Asr::Parakeet, "  plain.\twords.\n\nnext. "),
    ] {
        let (text, observation) = clean_with_lines(
            "  plain\twords\n\nnext ",
            &ProtectedTerms::default(),
            &post::CompoundVocabulary::default(),
            budget::Budget::Loading,
            |lines, _| {
                assert_eq!(lines, ["  plain\twords", "next "]);
                Ok(lines
                    .iter()
                    .map(|text| live::Scored::V3 {
                        logits: keep(Atoms::new(text).items.len()),
                        config: config.clone(),
                        asr,
                    })
                    .collect())
            },
        );
        assert_eq!(text, expected);
        assert!(observation.unwrap().fallback.is_none());
    }
    let raw = "first\nsecond";
    let (text, observation) = clean_with_lines(
        raw,
        &ProtectedTerms::default(),
        &post::CompoundVocabulary::default(),
        budget::Budget::Loading,
        |_, _| {
            Ok(vec![
                live::Scored::V3 {
                    logits: keep(1),
                    config: config.clone(),
                    asr: Asr::Parakeet,
                },
                live::Scored::V3 {
                    logits: vec![],
                    config: config.clone(),
                    asr: Asr::Parakeet,
                },
            ])
        },
    );
    assert_eq!(text, raw);
    assert!(observation.unwrap().fallback.is_some());
}

#[test]
fn itn_outputs_lock_casing_and_punctuation() {
    for (raw, span, expected) in [
        ("use state", 7, "useState"),
        ("priya at example dot com", 3, "priya@example.com"),
        ("foo underscore bar", 7, "foo_bar"),
    ] {
        let atoms = Atoms::new(raw);
        for case in [1, 3] {
            let mut logits = keep(atoms.items.len());
            for (i, row) in logits.iter_mut().enumerate() {
                row.span = [0.; 11];
                row.span[if i == 0 { span } else { span + 1 }] = 20.;
            }
            logits[0].case = [0.; 4];
            logits[0].case[case] = 20.;
            assert_eq!(
                decode(
                    &atoms,
                    &logits,
                    &config(),
                    Asr::Qwen3,
                    &ProtectedTerms::default()
                )
                .unwrap()
                .0,
                expected
            );
        }
    }
}

#[test]
fn eos_cannot_add_layout_and_cjk_punctuation_is_locked() {
    for edit in [7, 8] {
        let atoms = Atoms::new("hello uh");
        let mut logits = keep(2);
        logits[1].action = [0.; 15];
        logits[1].action[3] = 20.;
        let mut c = config();
        c.punct_pair.bias[edit] = 30.;
        assert_eq!(
            decode(
                &atoms,
                &logits,
                &c,
                Asr::Parakeet,
                &ProtectedTerms::default()
            )
            .unwrap()
            .0,
            "hello"
        );
    }
    let atoms = Atoms::new("中文。");
    let mut c = config();
    c.punct_pair.bias[3] = 30.;
    assert_eq!(
        decode(
            &atoms,
            &keep(atoms.items.len()),
            &c,
            Asr::Parakeet,
            &ProtectedTerms::default()
        )
        .unwrap()
        .0,
        "中文。"
    );
}

#[test]
fn default_install_requires_the_pin_and_a_valid_schema_three_config() {
    use super::super::super::{archive::tests::Scratch, model};
    let scratch = Scratch::new("v3-receipt");
    let folder = &scratch.0;
    std::fs::write(folder.join("tokenizer.json"), "{}").unwrap();
    #[cfg(target_os = "macos")]
    let pin = {
        std::fs::create_dir(folder.join("CleanupTaggerV3.mlpackage")).unwrap();
        model::TAGGER_V3_MACOS.sha256
    };
    #[cfg(not(target_os = "macos"))]
    let pin = {
        std::fs::write(folder.join("cleanup_tagger_v3.int8.onnx"), []).unwrap();
        model::TAGGER_V3_ONNX.sha256
    };
    std::fs::write(folder.join("runtime.json"), fixture()).unwrap();
    assert!(!super::super::is_installed(folder));
    std::fs::write(folder.join(".pin"), "previous-version").unwrap();
    assert!(!super::super::is_installed(folder));
    std::fs::write(folder.join(".pin"), pin).unwrap();
    assert!(super::super::is_installed(folder));
    for bad in ["{", r#"{"schema_version":3}"#, r#"{"schema_version":2}"#] {
        std::fs::write(folder.join("runtime.json"), bad).unwrap();
        assert!(!super::super::is_installed(folder));
    }
}

#[test]
fn prefix_deletion_promotes_sentence_start_without_breaking_lowercase_or_locked_surfaces() {
    let mut c = config();
    c.punct_pair.bias[0] = 20.;

    for (raw, deleted_prefix, expected) in [
        ("Like look at the diff.", 1, "Look at the diff."),
        (
            "I mean, you should check that.",
            2,
            "You should check that.",
        ),
        ("Like if I want to run it.", 1, "If I want to run it."),
        ("Let's wait, let's go ahead.", 2, "Let's go ahead."),
        ("like look at the diff.", 1, "look at the diff."),
        ("Like useState is better.", 1, "useState is better."),
        ("Like iPhone builds pass.", 1, "iPhone builds pass."),
        ("Like macOS runners pass.", 1, "macOS runners pass."),
        ("Like src/main.rs failed.", 1, "src/main.rs failed."),
        (
            "Like https://example.com loaded.",
            1,
            "https://example.com loaded.",
        ),
        ("Like foo_bar works.", 1, "foo_bar works."),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        if deleted_prefix == 1 {
            logits[0].action = [0.; 15];
            logits[0].action[3] = 20.;
        } else {
            logits[0].action = [0.; 15];
            logits[0].action[8] = 20.;
            for row in &mut logits[1..deleted_prefix - 1] {
                row.action = [0.; 15];
                row.action[9] = 20.;
            }
            logits[deleted_prefix - 1].action = [0.; 15];
            logits[deleted_prefix - 1].action[10] = 20.;
        }
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            expected,
            "{raw}"
        );
    }
}

#[test]
fn prose_false_code_spans_stay_as_heard_while_real_code_and_gated_spans_work() {
    let mut c = config();
    c.punct_pair.bias[0] = 20.;

    for (raw, span_range) in [
        ("blank fill blank file rule", 0..4),
        ("tuple variant would be great", 0..2),
        ("why did tokens rose rise?", 2..4),
        ("why did token count rise?", 2..4),
        ("weird extra slash icon", 1..4),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        for i in span_range.clone() {
            logits[i].span = [0.; 11];
            logits[i].span[if i == span_range.start { 7 } else { 8 }] = 20.;
        }
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            raw,
            "{raw}"
        );
    }

    for (raw, span_range, expected) in [
        ("open foo slash bar now", 1..4, "open foo/bar now"),
        ("edit src slash main dot rs", 1..6, "edit src/main.rs"),
        ("call camel case tuple variant", 1..5, "call tupleVariant"),
        ("call use state here", 1..3, "call useState here"),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        for i in span_range.clone() {
            logits[i].span = [0.; 11];
            logits[i].span[if i == span_range.start { 7 } else { 8 }] = 20.;
        }
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            expected,
            "{raw}"
        );
    }

    // Even a valid ITN grammar span ("use state") stays literal when its BIO
    // posterior falls below min_span_prob.
    let atoms = Atoms::new("call use state");
    let mut logits = keep(3);
    logits[1].span = [-20.; 11];
    logits[1].span[0] = 1.0;
    logits[1].span[7] = 0.8;
    logits[2].span = [-20.; 11];
    logits[2].span[0] = 0.8;
    logits[2].span[8] = 1.1;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "call use state"
    );
}

#[test]
fn prefix_deletion_handles_capitalized_stutters_quotes_and_lowercase_cli_commands() {
    let mut c = config();
    c.punct_pair.bias[0] = 20.;

    for (raw, deleted_prefix, expected) in [
        (
            "Um, sort of walk through the steps.",
            1,
            "Sort of walk through the steps.",
        ),
        (
            "Can you can you audit the module?",
            2,
            "Can you audit the module?",
        ),
        (
            "What, what should we build next?",
            1,
            "What should we build next?",
        ),
        ("uh, Can you can you check this?", 3, "Can you check this?"),
        (
            "“Um,” sort of walk through it.",
            1,
            "Sort of walk through it.",
        ),
        ("Um, git status.", 1, "git status."),
        ("Um, cargo check", 1, "cargo check"),
        ("Like npm install", 1, "npm install"),
        ("Um, git --version", 1, "git --version"),
        ("Um, git history matters.", 1, "Git history matters."),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        if deleted_prefix == 1 {
            logits[0].action = [0.; 15];
            logits[0].action[3] = 20.;
        } else {
            logits[0].action = [0.; 15];
            logits[0].action[8] = 20.;
            for row in &mut logits[1..deleted_prefix - 1] {
                row.action = [0.; 15];
                row.action[9] = 20.;
            }
            logits[deleted_prefix - 1].action = [0.; 15];
            logits[deleted_prefix - 1].action[10] = 20.;
        }
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            expected,
            "{raw}"
        );
    }

    // Deleting a capitalized opener at the start of Sentence 2 also promotes the surviving verb.
    let atoms = Atoms::new("Close the handle. Sorry, make that a helper.");
    let mut logits = keep(atoms.items.len());
    logits[3].action = [0.; 15];
    logits[3].action[3] = 20.;
    assert_eq!(
        decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
            .unwrap()
            .0,
        "Close the handle. Make that a helper."
    );
}

#[test]
fn cap_first_is_suppressed_after_commas_and_mid_clause_but_allowed_after_terminals() {
    let mut c = config();
    c.punct_pair.bias[0] = 20.;

    for (raw, cap_idx, expected) in [
        ("Okay, should we deploy?", 1, "Okay, should we deploy?"),
        ("Sorry, be concise here.", 1, "Sorry, be concise here."),
        (
            "Wait, maybe check the logs.",
            1,
            "Wait, maybe check the logs.",
        ),
        (
            "on our page we see metrics",
            3,
            "on our page we see metrics",
        ),
        (
            "on our page Alice sees metrics",
            3,
            "on our page Alice sees metrics",
        ),
        (
            "First sentence. next sentence.",
            2,
            "First sentence. Next sentence.",
        ),
        ("Ready? let's ship.", 1, "Ready? Let's ship."),
        ("Note: check the output.", 1, "Note: Check the output."),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        logits[cap_idx].case = [0.; 4];
        logits[cap_idx].case[1] = 20.;
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            expected,
            "{raw}"
        );
    }

    // Even when Parakeet inserts a comma right before a CAP_FIRST prediction, CAP_FIRST is suppressed.
    let atoms = Atoms::new("once a day make sure");
    let mut logits = keep(atoms.items.len());
    logits[3].case = [0.; 4];
    logits[3].case[1] = 20.;
    let mut comma_cfg = config();
    comma_cfg.punct_pair.bias[0] = 20.;
    logits[2].left[0] = 1.;
    comma_cfg.punct_pair.weight[2][0] = 40.;
    assert_eq!(
        decode(
            &atoms,
            &logits,
            &comma_cfg,
            Asr::Parakeet,
            &ProtectedTerms::default()
        )
        .unwrap()
        .0,
        "once a day, make sure"
    );
}

#[test]
fn v3_render_guards_itn_time_partial_numbers_ordinals_and_dot_products() {
    let mut c = config();
    c.punct_pair.bias[0] = 20.;

    for (raw, span_kind, span_range, expected) in [
        (
            "Schema migration, ten thirteen.",
            1,
            2..4,
            "Schema migration, ten thirteen.",
        ),
        ("Meet at ten thirteen.", 1, 2..4, "Meet at 10:13."),
        (
            "If you are one hundred percent sure",
            1,
            3..4,
            "If you are one hundred percent sure",
        ),
        (
            "If you are one hundred percent sure",
            1,
            3..6,
            "If you are 100% sure",
        ),
        (
            "Whereas the second one works",
            1,
            2..3,
            "Whereas the second one works",
        ),
        (
            "Multiply by vector dot product.",
            7,
            2..5,
            "Multiply by vector dot product.",
        ),
        (
            "Why dot products measure similarity",
            7,
            1..3,
            "Why dot products measure similarity",
        ),
        ("Load dot env first", 7, 1..3, "Load .env first"),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        for i in span_range.clone() {
            logits[i].span = [0.; 11];
            logits[i].span[if i == span_range.start {
                span_kind
            } else {
                span_kind + 1
            }] = 20.;
        }
        assert_eq!(
            decode(&atoms, &logits, &c, Asr::Qwen3, &ProtectedTerms::default())
                .unwrap()
                .0,
            expected,
            "{raw} ({span_range:?})"
        );
    }
}

#[test]
fn nonseam_period_and_question_are_blocked_on_dangling_articles_and_prepositions() {
    for (raw, split_at, edit, expected) in [
        (
            "shouldn't we use the don't we have",
            3,
            4,
            "shouldn't we use the don't we have",
        ),
        (
            "what are the i cannot tell",
            2,
            4,
            "what are the i cannot tell",
        ),
        ("pick a do not skip", 1, 3, "pick a do not skip"),
        ("Option A next step", 1, 3, "Option A. next step"),
        (
            "are we ready for did you check",
            3,
            4,
            "are we ready for did you check",
        ),
        (
            "what is this used for can we remove it",
            4,
            4,
            "what is this used for? can we remove it",
        ),
    ] {
        let atoms = Atoms::new(raw);
        let mut logits = keep(atoms.items.len());
        logits[split_at].left[0] = 1.;
        let mut c = config();
        c.punct_pair.bias[0] = 20.;
        c.punct_pair.weight[edit][0] = 40.;
        assert_eq!(
            decode(
                &atoms,
                &logits,
                &c,
                Asr::Parakeet,
                &ProtectedTerms::default()
            )
            .unwrap()
            .0,
            expected,
            "{raw}"
        );
    }
}
