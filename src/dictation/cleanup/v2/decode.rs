//! Independent-head schema-2 decoder retained for offline Pure comparison.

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
    pub(crate) case: Case,
    pub(crate) span: Span,
}

impl Tag {
    #[cfg(test)]
    pub(crate) const KEEP: Self = Self {
        action: Action::Keep,
        punct: Punct::None,
        case: Case::Keep,
        span: Span::Outside,
    };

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
    /// otherwise the recogniser's own punctuation and capitals stay.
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

/// Each word's tag, straight from the model's answer.
pub(crate) fn tags(logits: &[WordLogits], decode: &Decode) -> Vec<Tag> {
    logits
        .iter()
        .map(|word| Tag {
            action: action(&word.action, decode),
            punct: Punct::ALL[argmax(&word.punct)],
            case: Case::ALL[argmax(&word.case)],
            span: Span::ALL[argmax(&word.span)],
        })
        .collect()
}

#[cfg(test)]
mod tests {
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
        let mut high_period = logits(sure);
        high_period.punct = [0.0; PUNCTS];
        high_period.punct[2] = 6.0;
        let high_tags = super::tags(&[high_period], &decode);
        assert_eq!(high_tags[0].punct, Punct::Period);
    }
}
