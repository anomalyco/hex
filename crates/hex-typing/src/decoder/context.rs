//! English forward and causal two-sided contextual/contraction disambiguation (`no_std`, `0 B` heap).

use super::policy::{DecoderPolicy, PolicyMode, is_strictly_sorted, sorted_contains};
use super::{HxnmInterpolator, LanguageModel};
use crate::hxnm::PreWordQuery;

const _: () = {
    assert!(is_strictly_sorted(LEFT_CONTRACTION_BLOCKERS));
    assert!(is_strictly_sorted(CLAUSE_STARTERS_BEFORE_CONTRACTION));
    assert!(is_strictly_sorted(INVERTED_SUBJECTS));
    assert!(is_strictly_sorted(WERE_QUESTION_FOLLOWERS));
    assert!(is_strictly_sorted(WELL_DISCOURSE_FOLLOWERS));
    assert!(is_strictly_sorted(LETS_CUES));
    assert!(is_strictly_sorted(NOUN_DETERMINERS_AFTER_PREPOSITION));
    assert!(is_strictly_sorted(NON_OBJECT_PREPOSITIONS));
};

#[inline]
fn ascii_lower_stack<'a>(s: &str, buf: &'a mut [u8; 16]) -> Option<&'a str> {
    if s.len() > buf.len() {
        return None;
    }
    for (d, &b) in buf[..s.len()].iter_mut().zip(s.as_bytes()) {
        *d = b.to_ascii_lowercase();
    }
    core::str::from_utf8(&buf[..s.len()]).ok()
}

/// Auxiliary/tail token used to recover outgoing continuations for contractions in `.hextm` v3.
#[inline]
pub fn contraction_continuation_tail_en(lower: &str) -> Option<&'static str> {
    match lower {
        "it's" | "that's" | "there's" | "here's" | "where's" | "what's" | "who's" | "how's"
        | "he's" | "she's" => Some("is"),
        "you're" | "we're" | "they're" => Some("are"),
        "i'm" => Some("am"),
        "i'll" | "you'll" | "he'll" | "she'll" | "we'll" | "they'll" | "it'll" | "that'll" => {
            Some("will")
        }
        "i'd" | "you'd" | "he'd" | "she'd" | "we'd" | "they'd" => Some("would"),
        "i've" | "you've" | "we've" | "they've" | "would've" | "could've" | "should've" => {
            Some("have")
        }
        "don't" | "can't" | "won't" | "didn't" | "doesn't" | "isn't" | "aren't" | "wasn't"
        | "weren't" | "wouldn't" | "couldn't" | "shouldn't" => Some("not"),
        "let's" => Some("us"),
        _ => None,
    }
}

const LEFT_CONTRACTION_BLOCKERS: &[&str] = &[
    "a", "absolute", "an", "at", "by", "couple", "despite", "during", "from", "her", "his", "i",
    "in", "into", "its", "my", "newly", "of", "on", "our", "pure", "the", "their", "these", "they",
    "those", "to", "will", "with", "within", "without", "your",
];

const CLAUSE_STARTERS_BEFORE_CONTRACTION: &[&str] = &[
    "actually",
    "all",
    "although",
    "because",
    "bet",
    "doubt",
    "figured",
    "glad",
    "guess",
    "hear",
    "heard",
    "honestly",
    "hope",
    "hoped",
    "hopefully",
    "host",
    "ideally",
    "if",
    "knew",
    "like",
    "maybe",
    "month",
    "once",
    "out",
    "promise",
    "quarter",
    "since",
    "soon",
    "sure",
    "tell",
    "though",
    "thought",
    "today",
    "tomorrow",
    "tonight",
    "unless",
    "up",
    "week",
    "when",
    "whenever",
    "whether",
    "while",
    "wish",
    "worry",
];

const INVERTED_SUBJECTS: &[&str] = &["he", "i", "she", "they", "we", "you"];
const WERE_QUESTION_FOLLOWERS: &[&str] = &[
    "any", "both", "her", "his", "many", "my", "our", "some", "the", "their", "there", "these",
    "those", "three", "two", "we", "you", "your",
];
const WELL_DISCOURSE_FOLLOWERS: &[&str] = &[
    "actually",
    "anyway",
    "apparently",
    "basically",
    "clearly",
    "honestly",
    "maybe",
    "nah",
    "no",
    "nope",
    "now",
    "obviously",
    "ok",
    "okay",
    "technically",
    "then",
    "though",
    "yeah",
    "yes",
];
const LETS_CUES: &[&str] = &[
    "actually", "agrees", "hey", "now", "ok", "okay", "on", "please", "so", "then", "today",
    "tonight", "wait", "well",
];
const NOUN_DETERMINERS_AFTER_PREPOSITION: &[&str] = &[
    "a", "an", "each", "every", "her", "his", "its", "last", "my", "next", "our", "some", "that",
    "the", "their", "these", "this", "those", "your",
];
const NON_OBJECT_PREPOSITIONS: &[&str] = &[
    "above", "after", "at", "before", "beside", "by", "during", "for", "from", "if", "in", "near",
    "on", "quickly", "until", "when", "where", "while", "with",
];

fn contraction_expansions(lower: &str) -> &'static [(&'static str, &'static str)] {
    match lower {
        "i'd" => &[("i", "would"), ("i", "had")],
        "i'll" => &[("i", "will")],
        "he'll" => &[("he", "will")],
        "she'll" => &[("she", "will")],
        "we'd" => &[("we", "would"), ("we", "had")],
        "let's" => &[("let", "us")],
        "we'll" => &[("we", "will")],
        "we're" => &[("we", "are")],
        "it's" => &[("it", "is"), ("it", "has")],
        "you're" => &[("you", "are")],
        "they're" => &[("they", "are")],
        _ => &[],
    }
}

fn context_group(lower: &str, mode: PolicyMode) -> &'static [&'static str] {
    match lower {
        "id" | "i'd" => &["id", "I'd"],
        "ill" | "i'll" => &["ill", "I'll"],
        "hell" | "he'll" => &["hell", "he'll"],
        "shell" | "she'll" => &["shell", "she'll"],
        "wed" | "we'd" => &["wed", "we'd"],
        "lets" | "let's" => &["lets", "let's"],
        "well" | "we'll" => &["well", "we'll"],
        "were" | "we're" if mode == PolicyMode::H1 => &["were", "we're"],
        "its" | "it's" => &["its", "it's"],
        "your" | "you're" | "youre" => &["your", "you're"],
        "there" | "their" | "they're" | "theyre" => &["there", "their", "they're"],
        "then" | "than" => &["then", "than"],
        "to" | "too" if mode == PolicyMode::H1 => &["to", "too", "two"],
        "lose" | "loose" if mode == PolicyMode::H1 => &["lose", "loose"],
        "form" if mode == PolicyMode::H1 => &["form", "from"],
        "for" if mode == PolicyMode::H1 => &["for", "from"],
        "in" | "on" if mode == PolicyMode::H1 => &["in", "on"],
        "of" | "if" if mode == PolicyMode::H1 => &["of", "if"],
        _ => &[],
    }
}

#[inline]
fn cal_pair<M: LanguageModel>(
    model: &M,
    hxnm: Option<(&HxnmInterpolator<'_>, &PreWordQuery)>,
    prev2: Option<&str>,
    prev1: Option<&str>,
    word: &str,
) -> f32 {
    let Some(wid) = model.lookup_word(word) else {
        return 15.0;
    };
    let p2_id = prev2.and_then(|s| model.lookup_word(s));
    let p1_id = prev1.and_then(|s| model.lookup_word(s));
    if let Some((interp, q)) = hxnm
        && p1_id.is_some()
        && let Some(c) = interp.lm_cost(model, p2_id, p1_id, Some(q), wid)
    {
        return c;
    }
    if let Some(p1) = p1_id
        && let Some(p2) = p2_id
        && let Some(tri) = model.trigram_cost(p2, p1, wid)
    {
        return tri;
    }
    if let Some(p1) = p1_id
        && let Some(bi) = model.bigram_cost(p1, wid)
    {
        return bi;
    }
    let uni = model.unigram_cost(wid).unwrap_or(15.0);
    let capped = if word.len() >= 4 { uni.min(15.0) } else { uni };
    if model.sentence_start_id().is_some() {
        model
            .classical_cost(p2_id, p1_id, wid)
            .unwrap_or(capped)
            .min(0.92 + capped)
    } else {
        0.92 + capped
    }
}

#[inline]
fn has_pair<M: LanguageModel>(model: &M, a: &str, b: &str) -> bool {
    let (Some(ia), Some(ib)) = (model.lookup_word(a), model.lookup_word(b)) else {
        return false;
    };
    model.bigram_cost(ia, ib).is_some()
}

/// Evaluate English forward (`next == None`) or two-sided (`next == Some(_)`) contextual choice.
#[allow(clippy::too_many_arguments)]
pub fn resolve_context_choice<M: LanguageModel>(
    model: &M,
    hxnm: Option<(&HxnmInterpolator<'_>, &PreWordQuery)>,
    policy: &DecoderPolicy,
    word_lower: &str,
    prev2: Option<&str>,
    prev1: Option<&str>,
    next: Option<&str>,
    starts_sentence: bool,
) -> Option<&'static str> {
    if model.language() != "en" {
        return None;
    }
    let group = context_group(word_lower, policy.mode);
    if group.is_empty() {
        return None;
    }
    let baseline = match word_lower {
        "theyre" => "they're",
        "youre" => "you're",
        other => other,
    };

    let Some(next_w) = next else {
        if matches!(
            baseline,
            "were"
                | "well"
                | "hell"
                | "wed"
                | "shell"
                | "to"
                | "too"
                | "lose"
                | "loose"
                | "form"
                | "for"
                | "in"
                | "on"
                | "of"
                | "if"
                | "there"
                | "their"
                | "then"
                | "than"
        ) {
            return (word_lower == "theyre").then_some("they're");
        }
        if baseline == "lets" && starts_sentence && policy.mode == PolicyMode::H1 {
            return Some("let's");
        }
        if let Some(p) = prev1
            && sorted_contains(LEFT_CONTRACTION_BLOCKERS, p)
            && contraction_expansions(baseline).is_empty()
        {
            return (word_lower == "youre").then_some("you're");
        }
        let score_fwd = |cand: &str| -> Option<f32> {
            let mut cl_buf = [0u8; 16];
            let cl = ascii_lower_stack(cand, &mut cl_buf)?;
            let exps = contraction_expansions(cl);
            if exps.is_empty() {
                return Some(cal_pair(model, hxnm, prev2, prev1, cl));
            }
            let mut best = f32::INFINITY;
            for &(u1, u2) in exps {
                if let Some(p) = prev1
                    && !has_pair(model, p, u1)
                {
                    continue;
                }
                let c = cal_pair(model, None, prev2, prev1, u1)
                    + cal_pair(model, None, prev1, Some(u1), u2);
                if c < best {
                    best = c;
                }
            }
            if !best.is_finite() {
                return None;
            }
            Some(if starts_sentence { best - 3.0 } else { best })
        };

        let Some(own) = score_fwd(baseline) else {
            return (word_lower == "youre").then_some("you're");
        };
        let mut best_cand: Option<(&'static str, f32)> = None;
        for &cand in group {
            if cand.eq_ignore_ascii_case(baseline) {
                continue;
            }
            if let Some(c) = score_fwd(cand)
                && best_cand.is_none_or(|b| c < b.1)
            {
                best_cand = Some((cand, c));
            }
        }
        if let Some((winner, win_cost)) = best_cand
            && own - win_cost >= 3.0
        {
            return Some(winner);
        }
        return (word_lower == "youre").then_some("you're");
    };

    let score_two_sided = |cand: &str, is_own: bool| -> Option<f32> {
        let mut low_arr = [0u8; 16];
        let cl = ascii_lower_stack(cand, &mut low_arr)?;
        let exps = contraction_expansions(cl);

        if exps.is_empty() {
            let mut edit_penalty = 0.0f32;
            let mut pattern_bonus = 0.0f32;

            if !is_own {
                // Structural / grammatical pattern bonuses evaluated BEFORE bigram-existence gate!
                if policy.mode == PolicyMode::H1 {
                    if baseline == "to"
                        && cl == "too"
                        && matches!(prev1, Some("way" | "felt" | "slightly" | "much" | "far"))
                        && !has_pair(model, "to", next_w)
                    {
                        pattern_bonus += 6.5;
                    }
                    if matches!(baseline, "to" | "too")
                        && cl == "two"
                        && next_w.len() >= 4
                        && (next_w.ends_with('s') || next_w == "parallel")
                        && !has_pair(model, baseline, next_w)
                        && matches!(prev1, Some("me" | "booked" | "across" | "only"))
                    {
                        pattern_bonus += 5.5;
                    }
                    if baseline == "lose"
                        && cl == "loose"
                        && matches!(prev1, Some("a" | "that" | "this"))
                        && !has_pair(model, "lose", next_w)
                    {
                        pattern_bonus += 4.5;
                    }
                    if cl == "their"
                        && matches!(baseline, "there" | "they're")
                        && !has_pair(model, "there", next_w)
                        && !sorted_contains(INVERTED_SUBJECTS, next_w)
                        && prev1.is_some_and(|p| {
                            matches!(
                                p,
                                "painted"
                                    | "hit"
                                    | "left"
                                    | "where"
                                    | "forgot"
                                    | "lost"
                                    | "dropped"
                            )
                        })
                    {
                        pattern_bonus += 5.5;
                    }
                    if baseline == "their"
                        && cl == "there"
                        && sorted_contains(NON_OBJECT_PREPOSITIONS, next_w)
                        && prev1.is_some_and(|p| has_pair(model, p, "there"))
                    {
                        pattern_bonus += 4.5;
                    }
                }

                let left_hit = prev1.is_some_and(|p| has_pair(model, p, cl));
                let right_hit = has_pair(model, cl, next_w);
                if pattern_bonus == 0.0 && !left_hit && !right_hit {
                    return None;
                }

                // Protect literal traps that already have attested bigrams on BOTH sides.
                if let Some(p) = prev1
                    && has_pair(model, p, baseline)
                    && has_pair(model, baseline, next_w)
                    && !(baseline == "in" && cl == "on" && p == "down" && next_w == "the")
                {
                    return None;
                }

                // Enforce noisy-channel spatial edit penalties on letter-changing repairs!
                if matches!(
                    (baseline, cl),
                    ("in", "on") | ("on", "in") | ("of", "if") | ("if", "of")
                ) {
                    prev1?; // Never flip sentence-initial `if` / `on` / `in`.
                    if baseline == "on" && cl == "in" {
                        // Only flip `on -> in` on strong lexicalized collocations (`raised in`).
                        let strong_in = prev1.is_some_and(|p| {
                            has_pair(model, p, "in")
                                && cal_pair(model, None, prev2, Some(p), "in") <= 2.5
                                && (!has_pair(model, p, "on")
                                    || cal_pair(model, None, prev2, Some(p), "on")
                                        - cal_pair(model, None, prev2, Some(p), "in")
                                        >= 1.5)
                        });
                        if !strong_in {
                            return None;
                        }
                    }
                    edit_penalty += 1.8;
                } else if baseline == "form" && cl == "from" {
                    if prev1.is_some_and(|p| has_pair(model, p, "form"))
                        || sorted_contains(NON_OBJECT_PREPOSITIONS, next_w)
                    {
                        return None;
                    }
                    if !left_hit && !sorted_contains(NOUN_DETERMINERS_AFTER_PREPOSITION, next_w) {
                        return None;
                    }
                    edit_penalty += 1.6;
                } else if baseline == "for" && cl == "from" {
                    if prev1.is_some_and(|p| {
                        has_pair(model, p, "for")
                            && cal_pair(model, None, prev2, Some(p), "for") <= 3.1
                    }) || (has_pair(model, "for", next_w) && !left_hit)
                    {
                        return None;
                    }
                    edit_penalty += 2.0;
                }
            }

            let total = cal_pair(model, hxnm, prev2, prev1, cl)
                + cal_pair(model, None, prev1, Some(cl), next_w)
                + edit_penalty
                - pattern_bonus;
            return Some(total);
        }

        // Contraction candidate `cl` (`u1 + u2`).
        if !is_own {
            if baseline == "hell" && prev1 == Some("all") {
                return None;
            }
            if let Some(p) = prev1
                && sorted_contains(LEFT_CONTRACTION_BLOCKERS, p)
                && !(cl == "let's" && p == "on" && prev2 == Some("come"))
            {
                return None;
            }
            if baseline == "wed" && cl == "we'd" && prev1.is_some_and(|p| has_pair(model, p, "wed"))
            {
                return None;
            }
            if baseline == "were" && cl == "we're" {
                if starts_sentence && sorted_contains(WERE_QUESTION_FOLLOWERS, next_w) {
                    return None;
                }
                if prev1.is_some_and(|p| has_pair(model, p, "were")) {
                    return None;
                }
            }
            if baseline == "well" && cl == "we'll" {
                if starts_sentence && sorted_contains(WELL_DISCOURSE_FOLLOWERS, next_w) {
                    return None;
                }
                if prev1.is_some_and(|p| has_pair(model, p, "well"))
                    || has_pair(model, "well", next_w)
                {
                    return None;
                }
            }
            if baseline == "hell" && cl == "he'll" && has_pair(model, "hell", next_w) {
                return None;
            }
            if baseline == "your"
                && cl == "you're"
                && prev1.is_some_and(|p| has_pair(model, p, "your"))
                && has_pair(model, "your", next_w)
            {
                return None;
            }
            if baseline == "its" && cl == "it's" {
                if prev1.is_some_and(|p| {
                    has_pair(model, p, "its")
                        && !sorted_contains(CLAUSE_STARTERS_BEFORE_CONTRACTION, p)
                }) {
                    return None;
                }
                if has_pair(model, "its", next_w)
                    && prev1 != Some("honestly")
                    && prev1 != Some("hear")
                {
                    return None;
                }
            }
            if baseline == "lets" && cl == "let's" {
                if has_pair(model, "lets", next_w) {
                    return None;
                }
                let cue = starts_sentence
                    || prev1.is_some_and(|p| sorted_contains(LETS_CUES, p))
                    || has_pair(model, "us", next_w)
                    || has_pair(model, "let", next_w);
                if cue
                    && !next_w.ends_with('s')
                    && !matches!(next_w, "the" | "tenants" | "muddy" | "older")
                {
                    return Some(10.0);
                }
                return None;
            }
        }

        let direct = if model.sentence_start_id().is_some()
            && (prev1.is_some_and(|p| has_pair(model, p, cl)) || has_pair(model, cl, next_w))
        {
            Some(
                cal_pair(model, hxnm, prev2, prev1, cl)
                    + cal_pair(model, None, prev1, Some(cl), next_w),
            )
        } else {
            None
        };

        let mut best = direct.unwrap_or(f32::INFINITY);
        let clause_cue = starts_sentence
            || prev1.is_some_and(|p| sorted_contains(CLAUSE_STARTERS_BEFORE_CONTRACTION, p));
        let progressive_next = next_w.len() >= 5 && next_w.ends_with("ing");

        for &(u1, u2) in exps {
            if !is_own {
                if baseline == "wed" && cl == "we'd" && u2 == "had" && next_w == "to" {
                    continue;
                }
                if u2 != "is" && u2 != "has" && sorted_contains(INVERTED_SUBJECTS, next_w) {
                    continue;
                }
                let left_ok = clause_cue || prev1.is_some_and(|p| has_pair(model, p, u1));
                let right_hit = has_pair(model, u2, next_w);
                let right_ok = right_hit
                    || (policy.mode == PolicyMode::H1
                        && ((u2 == "are" || u2 == "is") && progressive_next
                            || clause_cue
                                && matches!(u2, "is" | "are" | "will" | "would")
                                && (!has_pair(model, baseline, next_w)
                                    || prev1 == Some("honestly"))
                                && !next_w.ends_with('s')));
                if !left_ok || !right_ok {
                    continue;
                }
            }
            let same_letters = cl.len() == baseline.len() + 1;
            let mut cost = cal_pair(model, None, prev2, prev1, u1)
                + cal_pair(model, None, Some(u1), Some(u2), next_w);
            if is_own || !same_letters {
                cost += cal_pair(model, None, prev1, Some(u1), u2);
            }
            if !is_own && policy.mode == PolicyMode::H1 && clause_cue {
                cost -= 2.4;
            }
            if starts_sentence {
                cost -= 3.0;
            }
            if cost < best {
                best = cost;
            }
        }
        best.is_finite().then_some(best)
    };

    let own_cost = score_two_sided(baseline, true)?;
    let mut best_other: Option<(&'static str, f32)> = None;
    for &other in group {
        if other.eq_ignore_ascii_case(baseline) {
            continue;
        }
        if let Some(c) = score_two_sided(other, false)
            && best_other.is_none_or(|b| c < b.1)
        {
            best_other = Some((other, c));
        }
    }
    if let Some((winner, win_cost)) = best_other {
        let same_letters = (winner.len() == baseline.len() + 1 && winner.contains('\''))
            || (baseline.len() == winner.len() + 1 && baseline.contains('\''));
        let margin = if policy.mode == PolicyMode::H1 {
            if same_letters { 1.8 } else { 2.4 }
        } else {
            3.0
        };
        if own_cost - win_cost >= margin {
            return Some(winner);
        }
    }
    if word_lower == "theyre" {
        return Some("they're");
    }
    if word_lower == "youre" {
        return Some("you're");
    }
    None
}
