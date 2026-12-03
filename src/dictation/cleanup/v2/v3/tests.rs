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
fn config() -> Config {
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
fn all_keep_is_byte_identical_and_punctuated_nonseams_cannot_change() {
    let mut c = config();
    c.punct_pair.bias[3] = 20.;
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
    let (text, states) =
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
    assert_eq!(
        render::render_v22(&words, &tags, &Decode::default()),
        "We should ship"
    );
}
#[test]
fn core_ml_cleanup_loads_are_cpu_locked_on_both_platforms() {
    // Source-level ABI guard covers all loaders without requiring model assets
    // or Core ML hardware. Accelerator correctness needs the real-model fixture.
    for source in [
        include_str!("../../../../cleanup_tagger.swift"),
        include_str!("../../../../../ios/HEXMobile/CleanupV2/CleanupV2Engine.swift"),
        include_str!("../../../../../ios/HEXShared/Formatting/CleanupTagger.swift"),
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
