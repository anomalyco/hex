//! The model's four answers for each word, decoded into what happens to
//! it: kept or deleted (and why), the punctuation after it, its case, and
//! the span it belongs to.
//!
//! Deletion is gated the way the model was calibrated (GECToR's confidence
//! bias): KEEP's probability gets `keep_bias` added before the argmax, and a
//! deletion must also be at least `min_edit_prob` sure. Then two guards only
//! ever keep more:
//! - a correction must carry both what was taken back and a cue ("Tuesday,
//!   no wait,"), never a cue alone or a number's first word
//!   ([`guard_corrections`], the reference's `_guard_correction_runs`);
//! - outside a correction, a run is kept whole when Hex's [`CleanupGuard`]
//!   protects any word of it: a hyphenated compound, a word with a digit, a
//!   vocabulary term, a name, or a negation ([`protect`]).
//!
//! A port of the tagger's Python reference (`decode.py`, `itn.py`), checked
//! against the real model's recorded logits by `parity_tests`.

mod guards;
mod v22;

pub(crate) use guards::{
    CONTRACTED_SUBJ_AUX, collapse_bridged_stutters, guard_corrections, guard_corrections_v22,
    guard_paired_fillers, guard_restarts, guard_restarts_v22, is_cue_token_run, protect,
};

/// What happens to a word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Action {
    Keep,
    DeleteFiller,
    DeleteOpener,
    DeleteRestart,
    DeleteCorrection,
}

impl Action {
    const ALL: [Self; 5] = [
        Self::Keep,
        Self::DeleteFiller,
        Self::DeleteOpener,
        Self::DeleteRestart,
        Self::DeleteCorrection,
    ];

    pub(crate) fn is_delete(self) -> bool {
        self != Self::Keep
    }
}

/// The punctuation the model would write after a word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Punct {
    None,
    Comma,
    Period,
    Question,
    Exclamation,
    Colon,
    Newline,
    Bullet,
}

impl Punct {
    const ALL: [Self; 8] = [
        Self::None,
        Self::Comma,
        Self::Period,
        Self::Question,
        Self::Exclamation,
        Self::Colon,
        Self::Newline,
        Self::Bullet,
    ];

    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Comma => ",",
            Self::Period => ".",
            Self::Question => "?",
            Self::Exclamation => "!",
            Self::Colon => ":",
            Self::Newline => "\n",
            Self::Bullet => "\n- ",
        }
    }
}

/// The case the model would give a word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Case {
    Keep,
    Lower,
    Title,
    Upper,
}

impl Case {
    const ALL: [Self; 4] = [Self::Keep, Self::Lower, Self::Title, Self::Upper];
}

/// The span a word belongs to, in BIO form: `Begin` starts one, `Inside`
/// continues it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Span {
    Outside,
    Begin(super::itn::Kind),
    Inside(super::itn::Kind),
}

impl Span {
    const ALL: [Self; 11] = {
        use super::itn::Kind::{Code, Email, Number, Unit, Url};
        [
            Self::Outside,
            Self::Begin(Number),
            Self::Inside(Number),
            Self::Begin(Email),
            Self::Inside(Email),
            Self::Begin(Url),
            Self::Inside(Url),
            Self::Begin(Code),
            Self::Inside(Code),
            Self::Begin(Unit),
            Self::Inside(Unit),
        ]
    };

    pub(crate) fn kind(self) -> Option<super::itn::Kind> {
        match self {
            Self::Outside => None,
            Self::Begin(kind) | Self::Inside(kind) => Some(kind),
        }
    }
}

/// How many classes each head has, in the order the model writes them.
pub(crate) const ACTIONS: usize = Action::ALL.len();
pub(crate) const PUNCTS: usize = Punct::ALL.len();
pub(crate) const CASES: usize = Case::ALL.len();
pub(crate) const SPANS: usize = Span::ALL.len();

/// The schema's label names, head by head, as `runtime.json` lists them.
pub(crate) const SCHEMA: [(&str, &[&str]); 4] = [
    (
        "action",
        &[
            "KEEP",
            "DELETE_FILLER",
            "DELETE_OPENER",
            "DELETE_RESTART",
            "DELETE_CORRECTION",
        ],
    ),
    (
        "punct_after",
        &[
            "NONE",
            "COMMA",
            "PERIOD",
            "QUESTION",
            "EXCLAMATION",
            "COLON",
            "NEWLINE",
            "BULLET",
        ],
    ),
    ("case", &["KEEP", "LOWER", "TITLE", "UPPER"]),
    (
        "span",
        &[
            "O", "B_NUMBER", "I_NUMBER", "B_EMAIL", "I_EMAIL", "B_URL", "I_URL", "B_CODE",
            "I_CODE", "B_UNIT", "I_UNIT",
        ],
    ),
];

/// Everything decided about one word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Tag {
    pub(crate) action: Action,
    pub(crate) punct: Punct,
    /// Softmax probability of `punct` in basis points (0..=10_000).
    pub(crate) punct_prob_bps: u16,
    /// Winning sentence-ending mark among `.?!` when logits were decoded.
    pub(crate) terminal_punct: Punct,
    /// Combined softmax probability of `.?!` (`Period + Question + Exclamation`) in basis points.
    pub(crate) terminal_prob_bps: u16,
    /// Softmax probability of `Comma` in basis points.
    pub(crate) comma_prob_bps: u16,
    pub(crate) case: Case,
    pub(crate) span: Span,
}

impl Tag {
    pub(crate) const KEEP: Self = Self {
        action: Action::Keep,
        punct: Punct::None,
        punct_prob_bps: 0,
        terminal_punct: Punct::Period,
        terminal_prob_bps: 0,
        comma_prob_bps: 0,
        case: Case::Keep,
        span: Span::Outside,
    };

    /// Effective sentence-ending mark and combined `.?!` confidence in basis
    /// points, supporting both live logits and synthetic unit-test tags.
    pub(crate) fn effective_terminal(self) -> (Punct, u16) {
        if matches!(
            self.punct,
            Punct::Period | Punct::Question | Punct::Exclamation
        ) {
            (self.punct, self.terminal_prob_bps.max(self.punct_prob_bps))
        } else if self.terminal_prob_bps > 0 {
            (self.terminal_punct, self.terminal_prob_bps)
        } else {
            (Punct::None, 0)
        }
    }

    /// Effective `Comma` confidence in basis points.
    pub(crate) fn effective_comma_bps(self) -> u16 {
        if self.punct == Punct::Comma {
            self.comma_prob_bps.max(self.punct_prob_bps)
        } else {
            self.comma_prob_bps
        }
    }

    /// Total clause-boundary confidence (`,` + `.?!`) in basis points.
    pub(crate) fn boundary_prob_bps(self) -> u16 {
        self.effective_terminal()
            .1
            .saturating_add(self.effective_comma_bps())
            .min(10_000)
    }

    /// A tag from the schema's label names, as the reference's fixtures
    /// write them.
    #[cfg(test)]
    pub(crate) fn from_labels(action: &str, punct: &str, case: &str, span: &str) -> Option<Self> {
        let at = |head: usize, label: &str| SCHEMA[head].1.iter().position(|name| *name == label);
        Some(Self {
            action: Action::ALL[at(0, action)?],
            punct: Punct::ALL[at(1, punct)?],
            punct_prob_bps: 0,
            terminal_punct: Punct::Period,
            terminal_prob_bps: 0,
            comma_prob_bps: 0,
            case: Case::ALL[at(2, case)?],
            span: Span::ALL[at(3, span)?],
        })
    }

    /// The schema's names for its action and span.
    #[cfg(test)]
    pub(crate) fn labels(self) -> (&'static str, &'static str) {
        let action = Action::ALL
            .iter()
            .position(|&it| it == self.action)
            .unwrap_or(0);
        let span = Span::ALL
            .iter()
            .position(|&it| it == self.span)
            .unwrap_or(0);
        (SCHEMA[0].1[action], SCHEMA[3].1[span])
    }
}

/// The model's logits for one word, read at its first sub-token.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WordLogits {
    pub(crate) action: [f32; ACTIONS],
    pub(crate) punct: [f32; PUNCTS],
    pub(crate) case: [f32; CASES],
    pub(crate) span: [f32; SPANS],
}

/// How the answer is read, from the model folder's `runtime.json`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Decode {
    pub(crate) keep_bias: f64,
    pub(crate) min_edit_prob: f64,
    /// Whether "Okay, so" openers go; kept by default, as the model was
    /// measured.
    pub(crate) delete_openers: bool,
    /// Whether tagged spans are written as digits and symbols.
    pub(crate) use_itn: bool,
    /// Whether the punctuation and case heads rewrite each kept word;
    /// off, the recogniser's own punctuation and capitals stay while
    /// high-confidence run-on and terminal marks are selectively rescued.
    pub(crate) apply_case_punct: bool,
}

impl Default for Decode {
    /// The calibration the model shipped with: it removed the most while
    /// over-deleting at most 0.5% of clean sentences and keeping every
    /// hedge.
    fn default() -> Self {
        Self {
            keep_bias: 0.20,
            min_edit_prob: 0.50,
            delete_openers: false,
            use_itn: true,
            apply_case_punct: false,
        }
    }
}

fn softmax(logits: &[f32]) -> Vec<f64> {
    let peak = logits
        .iter()
        .copied()
        .map(f64::from)
        .fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = logits
        .iter()
        .map(|&x| (f64::from(x) - peak).exp())
        .collect();
    let total: f64 = exps.iter().sum();
    exps.into_iter().map(|e| e / total).collect()
}

/// The first of the largest, as NumPy's `argmax` picks it.
fn argmax(logits: &[f32]) -> usize {
    let mut best = 0;
    for (index, &value) in logits.iter().enumerate() {
        if value > logits[best] {
            best = index;
        }
    }
    best
}

fn to_bps(prob: f64) -> u16 {
    (prob.clamp(0.0, 1.0) * 10_000.0).round() as u16
}

/// One word's action under the KEEP bias and the minimum edit probability.
fn action(logits: &[f32; ACTIONS], decode: &Decode) -> Action {
    let probs = softmax(logits);
    let mut best = 0;
    let mut best_score = probs[0] + decode.keep_bias;
    for (class, &p) in probs.iter().enumerate().skip(1) {
        if p > best_score {
            best = class;
            best_score = p;
        }
    }
    if best != 0 && probs[best] < decode.min_edit_prob {
        return Action::Keep;
    }
    Action::ALL[best]
}

/// Decodes winning punctuation class plus calibrated terminal (`.?!`) and
/// comma probabilities in basis points.
fn decode_punct(logits: &[f32; PUNCTS]) -> (Punct, u16, Punct, u16, u16) {
    let best = argmax(logits);
    let probs = softmax(logits);
    let best_term_offset = argmax(&logits[2..=4]);
    let terminal_punct = Punct::ALL[2 + best_term_offset];
    let terminal_prob_bps = to_bps(probs[2] + probs[3] + probs[4]);
    let comma_prob_bps = to_bps(probs[1]);
    (
        Punct::ALL[best],
        to_bps(probs[best]),
        terminal_punct,
        terminal_prob_bps,
        comma_prob_bps,
    )
}

/// Each word's tag, straight from the model's answer.
pub(crate) fn tags(logits: &[WordLogits], decode: &Decode) -> Vec<Tag> {
    logits
        .iter()
        .map(|word| {
            let (punct, punct_prob_bps, terminal_punct, terminal_prob_bps, comma_prob_bps) =
                decode_punct(&word.punct);
            Tag {
                action: action(&word.action, decode),
                punct,
                punct_prob_bps,
                terminal_punct,
                terminal_prob_bps,
                comma_prob_bps,
                case: Case::ALL[argmax(&word.case)],
                span: Span::ALL[argmax(&word.span)],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::super::guard::{CleanupGuard, Policy, ProtectedTerms};
    use super::super::super::words::Words;
    use super::*;

    fn logits(action: [f32; ACTIONS]) -> WordLogits {
        WordLogits {
            action,
            punct: [0.0; PUNCTS],
            case: [0.0; CASES],
            span: [0.0; SPANS],
        }
    }

    #[test]
    fn a_deletion_must_beat_keep_by_the_bias_and_clear_the_floor() {
        let decode = Decode::default();
        // p(filler) = 0.6, p(keep) = 0.4: 0.4 + 0.2 < 0.6, so it goes.
        let sure = [0.4_f32.ln(), 0.6_f32.ln(), f32::MIN, f32::MIN, f32::MIN];
        assert_eq!(action(&sure, &decode), Action::DeleteFiller);
        // p(filler) = 0.55, p(keep) = 0.45: 0.65 beats 0.55, so it stays.
        let close = [0.45_f32.ln(), 0.55_f32.ln(), f32::MIN, f32::MIN, f32::MIN];
        assert_eq!(action(&close, &decode), Action::Keep);
        // Without the bias a deletion wins, but no deletion is half sure.
        let split = [0.0_f32, 0.4_f32.ln(), 0.4_f32.ln(), 0.0_f32, 0.0_f32];
        let unbiased = Decode {
            keep_bias: -1.0,
            ..decode
        };
        assert_eq!(action(&split, &unbiased), Action::Keep);
        let tags = tags(&[logits(sure)], &decode);
        assert_eq!(tags[0].span, Span::Outside);
        assert_eq!(tags[0].case, Case::Keep);
        assert_eq!(tags[0].punct_prob_bps, 1250);
        assert_eq!(tags[0].terminal_prob_bps, 3750);

        let mut high_period = logits(sure);
        high_period.punct = [0.0; PUNCTS];
        high_period.punct[2] = 6.0;
        let high_tags = super::tags(&[high_period], &decode);
        assert_eq!(high_tags[0].punct, Punct::Period);
        assert!(high_tags[0].punct_prob_bps >= 9_500);
        assert!(high_tags[0].terminal_prob_bps >= 9_500);
    }

    #[test]
    fn a_correction_needs_a_cue_and_something_taken_back() {
        use Action::{DeleteCorrection as C, DeleteFiller as F, Keep as K};
        let cases: [(&[&str], &[Action], &[Action]); 8] = [
            (
                &["um", "sorry", "could", "you"],
                &[F, C, K, K],
                &[F, K, K, K],
            ),
            (
                &["honestly", "I", "mean", "it"],
                &[K, C, C, K],
                &[K, K, K, K],
            ),
            (
                &["came", "to", "four", "hundred", "twelve"],
                &[K, K, C, K, K],
                &[K, K, K, K, K],
            ),
            (
                &["Meet", "Tuesday,", "um,", "actually", "Wednesday."],
                &[K, C, F, C, K],
                &[K, C, F, C, K],
            ),
            (
                &[
                    "is",
                    "Tuesday.",
                    "Oh",
                    "no",
                    "wait,",
                    "Wednesday.",
                    "Alright,",
                ],
                &[K, C, C, C, C, C, C],
                &[K, C, C, C, C, K, K],
            ),
            (
                &["Okay,", "sorry,", "let's", "start."],
                &[C, C, K, K],
                &[K, K, K, K],
            ),
            (
                &["pizza", "with", "mushrooms.", "Scratch", "that.", "Order"],
                &[K, K, C, C, C, K],
                &[K, K, K, K, K, K],
            ),
            (
                &["fifty", "megabytes", "of", "cache,", "I", "mean", "sixty"],
                &[C, C, K, C, C, C, K],
                &[K, K, K, K, K, K, K],
            ),
        ];
        for (words, actions, expected) in cases {
            let mut actions = actions.to_vec();
            guard_corrections(words, &mut actions);
            assert_eq!(actions, expected, "{words:?}");
        }
    }

    #[test]
    fn a_protected_word_keeps_its_whole_run_outside_a_correction() {
        let said =
            Words::new("Tell Priya, tell Sam we did not, we shipped it, actually, with kubectl");
        let terms = ProtectedTerms::new(["kubectl"]);
        let guard = CleanupGuard {
            policy: Policy::DESKTOP,
            protected: &terms,
        };
        let restart = |range: std::ops::Range<usize>, tags: &mut [Tag]| {
            for tag in &mut tags[range] {
                tag.action = Action::DeleteRestart;
            }
        };
        let mut tags = vec![Tag::KEEP; said.len()];
        restart(0..2, &mut tags);
        restart(4..7, &mut tags);
        tags[10].action = Action::DeleteFiller;
        tags[12].action = Action::DeleteFiller;
        assert_eq!(protect(&said, &mut tags, &guard), 6);

        let stutter = Words::new("Can't we can't we ship this today?");
        let mut stutter_tags = vec![Tag::KEEP; stutter.len()];
        restart(0..2, &mut stutter_tags);
        assert_eq!(protect(&stutter, &mut stutter_tags, &guard), 0);
        assert!(stutter_tags[0].action.is_delete() && stutter_tags[1].action.is_delete());

        let emphatic_no = Words::new("No, no, wait until Friday.");
        let mut no_tags = vec![Tag::KEEP; emphatic_no.len()];
        restart(0..1, &mut no_tags);
        assert_eq!(protect(&emphatic_no, &mut no_tags, &guard), 1);
        assert_eq!(no_tags[0].action, Action::Keep);
        let gone: Vec<usize> = (0..tags.len())
            .filter(|&index| tags[index].action.is_delete())
            .collect();
        assert_eq!(gone, [10]);

        let mut tags = vec![Tag::KEEP; said.len()];
        tags[1].action = Action::DeleteCorrection;
        assert_eq!(protect(&said, &mut tags, &guard), 0);
        assert_eq!(tags[1].action, Action::DeleteCorrection);
    }
}
