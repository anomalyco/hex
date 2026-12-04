//! Schema-2 recorded head and tokenizer parity for offline comparisons.

use serde::Deserialize;

use super::decode::{self, Decode, Tag, WordLogits};

#[derive(Deserialize)]
pub(super) struct ModelCases {
    keep_bias: f64,
    min_edit_prob: f64,
    pub(super) cases: Vec<ModelCase>,
}

#[derive(Deserialize)]
pub(super) struct ModelCase {
    pub(super) words: Vec<String>,
    pub(super) input_ids: Vec<i32>,
    /// Each word's four heads: action, punctuation, case, span.
    pub(super) logits: Vec<[Vec<f32>; 4]>,
    pub(super) actions: Vec<String>,
    pub(super) spans: Vec<String>,
}

pub(super) fn model_cases() -> (ModelCases, Decode) {
    let cases: ModelCases =
        serde_json::from_str(include_str!("fixtures/model-parity.json")).unwrap();
    let decode = Decode {
        keep_bias: cases.keep_bias,
        min_edit_prob: cases.min_edit_prob,
        ..Decode::default()
    };
    (cases, decode)
}

impl ModelCase {
    pub(super) fn word_logits(&self) -> Vec<WordLogits> {
        self.logits
            .iter()
            .map(|[action, punct, case, span]| WordLogits {
                action: action.as_slice().try_into().unwrap(),
                punct: punct.as_slice().try_into().unwrap(),
                case: case.as_slice().try_into().unwrap(),
                span: span.as_slice().try_into().unwrap(),
            })
            .collect()
    }

    /// The actions and spans the reference decoded, as labels.
    pub(super) fn labels(tags: &[Tag]) -> (Vec<String>, Vec<String>) {
        tags.iter()
            .map(|tag| {
                let (action, span) = tag.labels();
                (action.to_owned(), span.to_owned())
            })
            .unzip()
    }
}

#[test]
fn recorded_logits_decode_as_the_reference_does() {
    let (cases, decode) = model_cases();
    assert_eq!(cases.cases.len(), 40);
    for case in &cases.cases {
        let tags = decode::tags(&case.word_logits(), &decode);
        let (actions, spans) = ModelCase::labels(&tags);
        assert_eq!(actions, case.actions, "{:?}", case.words);
        assert_eq!(spans, case.spans, "{:?}", case.words);
    }
}

/// The model folder's tokenizer against the ids Hugging Face gives the
/// same words, and the ids the model was run on for its fixtures.
#[test]
#[ignore = "needs a v2 model folder (HEX_CLEANUP_MODEL_DIR)"]
fn the_tokenizer_matches_hugging_face() {
    #[derive(Deserialize)]
    struct Cases {
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        words: Vec<String>,
        input_ids: Vec<i32>,
        first: Vec<usize>,
    }
    let folder = super::runtime::folder().unwrap();
    let json = std::fs::read_to_string(folder.join(super::runtime::TOKENIZER)).unwrap();
    let started = std::time::Instant::now();
    let tokenizer = super::bpe::Bpe::from_json(&json).unwrap();
    println!("tokenizer loaded in {:?}", started.elapsed());
    let tokenized: Cases =
        serde_json::from_str(include_str!("fixtures/tokenizer-parity.json")).unwrap();
    let (modelled, _) = model_cases();
    let cases = tokenized
        .cases
        .iter()
        .map(|case| (&case.words, &case.input_ids, Some(&case.first)));
    let modelled = modelled
        .cases
        .iter()
        .map(|case| (&case.words, &case.input_ids, None));
    let mut checked = 0;
    for (words, ids, first) in cases.chain(modelled) {
        let windows = tokenizer.overlapping(words, 512, &[], 0);
        assert_eq!(windows.len(), 1, "{words:?}");
        assert_eq!(&windows[0].input_ids, ids, "{words:?}");
        if let Some(first) = first {
            assert_eq!(&windows[0].first, first, "{words:?}");
        }
        checked += 1;
    }
    assert_eq!(checked, 60);
}
