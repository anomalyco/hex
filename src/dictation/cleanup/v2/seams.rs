//! v2.3+ seam guards: what a deletion leaves behind at its edges.
//!
//! The tagger decides each word on its own, so two cuts can each be right
//! while the seam between them is wrong. These passes only ever keep more or
//! take an abandoned clause stub with the cut, and they run in the desktop
//! v2.2+ path alone, after the reference's own guards, so the frozen Round 4
//! renderer still writes what the Python reference writes:
//! - a cut right after a bare negation at a sentence start drops the
//!   abandoned negation with it ("Not red, actually blue." -> "Blue."),
//!   never leaving it in front of the repair ("not blue"), and stays whole
//!   inside a clause where the negation may belong to its verb;
//! - a stranded auxiliary left against a subject contraction ("Do we're",
//!   "Is it's", "Can I'm") goes with what was deleted between them;
//! - an abandoned infinitive stub ("it needs to, [uh wait], it works" ->
//!   "It works"), a repeated subject+auxiliary stub across a deletion gap
//!   ("we are, [uh], we are ready" -> "We are ready"), or an orphan
//!   preposition stub before a fresh nominative clause ("I was looking for,
//!   [sorry], I'll check Slack" -> "I'll check Slack") goes cleanly without
//!   ever touching deletion-free fluent speech.

use super::decode::{Action, CONTRACTED_SUBJ_AUX, Tag, is_cue_token_run};
use super::itn::norm;
use super::render::ends_sentence;

/// Bare negations a correction may leave in front of its repair.
const NEGATIONS: &[&str] = &["not", "never", "no"];

/// Auxiliaries and modals that can never stand directly before a subject
/// contraction in English.
const STRANDED_AUXILIARIES: &[&str] = &[
    "do", "does", "did", "am", "is", "are", "was", "were", "can", "could", "may", "might", "must",
    "shall", "will", "would", "should", "have", "has", "had",
];

const SUBJ_PRON: &[&str] = &["i", "we", "you", "he", "she", "they", "it"];
const NOMINATIVE_ONLY_PRON: &[&str] = &["i", "we", "he", "she", "they"];

const INF_HEAD_VERBS: &[&str] = &[
    "need", "needs", "needed", "want", "wants", "wanted", "try", "tries", "tried", "trying",
    "have", "has", "had", "going", "ought", "plan", "plans", "planned", "planning", "used",
    "supposed", "about", "meant", "hoping", "expect", "expects", "expected",
];

const PREP_TO_HEADS: &[&str] = &[
    "compared",
    "according",
    "due",
    "next",
    "close",
    "prior",
    "relative",
    "similar",
    "thanks",
    "up",
    "back",
    "down",
    "out",
    "forward",
    "listen",
    "listening",
    "talk",
    "talking",
    "talked",
];

const BE_OR_GET: &[&str] = &[
    "am", "is", "are", "was", "were", "be", "been", "being", "get", "gets", "got", "getting",
    "i'm", "we're", "you're", "he's", "she's", "they're", "it's",
];

const INF_AUX_PREFIX: &[&str] = &[
    "am", "is", "are", "was", "were", "have", "has", "had", "been",
];

const GAP_RESTART_AUX: &[&str] = &[
    "am", "is", "are", "was", "were", "do", "does", "did", "have", "has", "had", "can", "could",
    "will", "would", "shall", "should", "may", "might", "must", "need", "needs", "want", "wants",
];

const FINITE_REPAIR_A: &[&str] = &[
    "needed", "wanted", "works", "worked", "work", "looks", "looked", "makes", "made", "make",
    "takes", "took", "take", "runs", "ran", "run", "ships", "shipped", "ship", "passes", "passed",
    "pass", "fails", "failed",
];
const FINITE_REPAIR_B: &[&str] = &[
    "keeps", "kept", "keep", "comes", "came", "come", "goes", "went", "go", "gets", "got", "get",
    "gives", "gave", "helps", "helped", "means", "meant", "seems", "seemed", "sounds", "sounded",
    "feels", "felt",
];
const FINITE_REPAIR_C: &[&str] = &[
    "starts", "started", "stops", "stopped", "stays", "stayed", "uses", "used", "use", "handles",
    "handled", "fixes", "fixed", "fix", "breaks", "broke", "loads", "loaded", "saves", "saved",
    "sends", "sent",
];
const FINITE_REPAIR_D: &[&str] = &[
    "reads", "writes", "wrote", "calls", "called", "checks", "checked", "check", "shows", "showed",
    "tells", "told", "says", "said", "knows", "knew", "know", "thinks", "thought", "think",
    "found", "find", "left", "built", "tried", "finished", "moved", "switched", "decided",
    "realized", "noticed", "agree", "agreed", "prefer", "already", "just", "still", "only", "also",
    "really", "actually",
];

fn is_finite_verb_or_aux(word: &str) -> bool {
    GAP_RESTART_AUX.contains(&word)
        || word.ends_with("n't")
        || FINITE_REPAIR_A.contains(&word)
        || FINITE_REPAIR_B.contains(&word)
        || FINITE_REPAIR_C.contains(&word)
        || FINITE_REPAIR_D.contains(&word)
}

const WH_WORDS: &[&str] = &[
    "what",
    "whatever",
    "which",
    "whichever",
    "who",
    "whoever",
    "whom",
    "whose",
    "how",
    "however",
    "where",
    "wherever",
    "when",
    "whenever",
    "why",
];

const CLAUSE_SUBORDINATORS: &[&str] = &[
    "if", "when", "whenever", "while", "because", "since", "although", "though", "unless", "until",
    "once", "whether", "whereas", "as", "after", "before",
];

const COORD_CONJUNCTIONS: &[&str] = &["and", "but", "or", "so", "yet", "then"];

const ORPHAN_PREPS: &[&str] = &["to", "of", "for", "with", "into", "onto", "from"];

/// A word as the recognizer wrote it, with no quote, bracket, or mark.
fn plain_word(word: &str) -> bool {
    !word.is_empty()
        && word
            .chars()
            .all(|ch| ch.is_alphabetic() || ch == '\'' || ch == '\u{2019}')
}

/// Plain alphabetic/apostrophe word with at most a trailing comma.
fn plain_or_comma_word(word: &str) -> bool {
    let core = word.strip_suffix(',').unwrap_or(word);
    plain_word(core)
}

fn is_negation_word(word: &str) -> bool {
    NEGATIONS.contains(&word)
        || matches!(
            word,
            "none" | "nothing" | "nobody" | "neither" | "nor" | "cannot"
        )
        || word.ends_with("n't")
}

fn is_subordinator_or_wh(word: &str) -> bool {
    WH_WORDS.contains(&word) || CLAUSE_SUBORDINATORS.contains(&word)
}

fn subj_root(word: &str) -> &str {
    let normalized = word.split('\'').next().unwrap_or(word);
    normalized.split('\u{2019}').next().unwrap_or(normalized)
}

fn is_subj_or_contracted(word: &str) -> bool {
    SUBJ_PRON.contains(&word) || CONTRACTED_SUBJ_AUX.contains(&word)
}

fn is_epistemic_tag(r1: &str, r2: &str) -> bool {
    (r1 == "i"
        && matches!(
            r2,
            "think" | "guess" | "suppose" | "hope" | "bet" | "know" | "mean" | "wonder"
        ))
        || (r1 == "you" && matches!(r2, "know" | "see"))
        || (r1 == "we'll" && r2 == "see")
}

/// Checks whether the sentence/clause back to the last `.?!;:` or coordinating
/// conjunction contains any subordinator, WH-word, negation, or short-answer
/// polarity word ("yes", "yeah") before `limit`.
fn clause_has_blocker_before(words: &[&str], actions: &[Action], limit: usize) -> bool {
    for idx in (0..limit).rev() {
        if actions[idx].is_delete() {
            if ends_sentence(words[idx]) {
                break;
            }
            continue;
        }
        if ends_sentence(words[idx]) || words[idx].ends_with([';', ':']) {
            break;
        }
        let w = norm(words[idx]).replace('\u{2019}', "'");
        if COORD_CONJUNCTIONS.contains(&w.as_str()) {
            break;
        }
        if is_negation_word(&w)
            || is_subordinator_or_wh(&w)
            || matches!(w.as_str(), "yes" | "yeah" | "yep" | "nope")
        {
            return true;
        }
    }
    false
}

/// Kept indices since the last punctuation mark (`.?!;:,`) or coordinating
/// conjunction before `limit`, and whether that boundary is clause-initial.
fn clause_stub_before(words: &[&str], actions: &[Action], limit: usize) -> (Vec<usize>, bool) {
    let mut stub = Vec::new();
    let mut clause_initial = true;
    for idx in (0..limit).rev() {
        if actions[idx].is_delete() {
            if ends_sentence(words[idx]) {
                clause_initial = false;
                break;
            }
            continue;
        }
        if ends_sentence(words[idx]) || words[idx].ends_with([',', ';', ':']) {
            break;
        }
        let w = norm(words[idx]);
        if COORD_CONJUNCTIONS.contains(&w.as_str()) {
            break;
        }
        stub.push(idx);
    }
    stub.reverse();
    (stub, clause_initial)
}

/// Next two kept indices starting at `from`.
fn next_two_kept(actions: &[Action], from: usize) -> (Option<usize>, Option<usize>) {
    let mut iter = (from..actions.len()).filter(|&idx| !actions[idx].is_delete());
    (iter.next(), iter.next())
}

/// Whether `r1` (and optional `r2`) opens a fresh finite repair clause.
fn opens_repair_clause(words: &[&str], r1: usize, r2: Option<usize>) -> bool {
    if !plain_word(words[r1]) {
        return false;
    }
    let w1 = norm(words[r1]).replace('\u{2019}', "'");
    if WH_WORDS.contains(&w1.as_str()) {
        return false;
    }
    if CONTRACTED_SUBJ_AUX.contains(&w1.as_str()) || w1 == "let's" {
        return true;
    }
    if SUBJ_PRON.contains(&w1.as_str())
        && let Some(r2) = r2
        && !ends_sentence(words[r1])
    {
        let w2 = norm(words[r2]).replace('\u{2019}', "'");
        return is_finite_verb_or_aux(&w2);
    }
    false
}

/// Collects candidate deletion gaps `(gap_start, gap_end, has_cue_or_restart, reverted_cues)`.
/// A gap is either an existing `[Delete+]` span or a cue-only `DeleteCorrection`
/// span that `guard_corrections` tentatively reverted because the tagger kept
/// the preceding stub.
fn collect_seam_gaps(
    words: &[&str],
    tags: Option<&[Tag]>,
    actions: &[Action],
) -> Vec<(usize, usize, bool, bool)> {
    let count = actions.len();
    let is_gap_token = |idx: usize| {
        actions[idx].is_delete()
            || tags.is_some_and(|t| {
                actions[idx] == Action::Keep
                    && t[idx].action == Action::DeleteCorrection
                    && !ends_sentence(words[idx])
            })
    };
    let mut gaps = Vec::new();
    let mut start = 0;
    while start < count {
        if !is_gap_token(start) {
            start += 1;
            continue;
        }
        let mut end = start;
        let mut kept_in_gap: Vec<&str> = Vec::new();
        let mut any_deleted = false;
        let mut has_cue_or_restart = false;
        while end < count && is_gap_token(end) {
            if actions[end].is_delete() {
                any_deleted = true;
                if matches!(
                    actions[end],
                    Action::DeleteRestart | Action::DeleteCorrection
                ) {
                    has_cue_or_restart = true;
                }
            } else {
                kept_in_gap.push(words[end]);
                has_cue_or_restart = true;
            }
            end += 1;
        }
        if (start..end).any(|idx| ends_sentence(words[idx])) {
            start = end;
            continue;
        }
        if kept_in_gap.is_empty() {
            if any_deleted {
                let gap_words: Vec<&str> = (start..end).map(|idx| words[idx]).collect();
                if is_cue_token_run(&gap_words) {
                    has_cue_or_restart = true;
                }
                gaps.push((start, end, has_cue_or_restart, false));
            }
        } else if is_cue_token_run(&kept_in_gap) {
            gaps.push((start, end, true, true));
        }
        start = end;
    }
    gaps
}

/// A correction that takes back what a bare negation introduced at a
/// sentence start ("Not Tuesday, actually Wednesday.") takes the negation
/// with it; inside a clause the negation may modify its own verb ("I did not
/// say Tuesday, actually Wednesday."), so the whole run stays.
pub(crate) fn guard_negation_pivots(words: &[&str], actions: &mut [Action]) {
    let count = actions.len();
    let mut start = 0;
    while start < count {
        if actions[start] != Action::DeleteCorrection {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < count
            && matches!(
                actions[end],
                Action::DeleteCorrection | Action::DeleteFiller
            )
        {
            end += 1;
        }
        let before = (0..start).rev().find(|&index| !actions[index].is_delete());
        if let Some(before) = before
            && !ends_sentence(words[before])
            && NEGATIONS.contains(&norm(words[before]).as_str())
        {
            let opens_sentence = (0..before)
                .rev()
                .find(|&index| !actions[index].is_delete())
                .is_none_or(|previous| ends_sentence(words[previous]));
            if opens_sentence {
                actions[before] = Action::DeleteCorrection;
            } else {
                for action in &mut actions[start..end] {
                    if *action == Action::DeleteCorrection {
                        *action = Action::Keep;
                    }
                }
            }
        }
        start = end;
    }
}

/// An auxiliary or modal left against a subject contraction ("Do we're",
/// "Is it's", "Can I'm") goes with the deleted words between them.
pub(crate) fn guard_stranded_auxiliaries(words: &[&str], actions: &mut [Action]) {
    let count = actions.len();
    for index in 0..count {
        if actions[index] != Action::Keep
            || !plain_word(words[index])
            || !STRANDED_AUXILIARIES.contains(&norm(words[index]).as_str())
        {
            continue;
        }
        let Some(next) = (index + 1..count).find(|&next| actions[next] == Action::Keep) else {
            continue;
        };
        let opens_line = index == 0 || actions[..index].iter().all(|action| action.is_delete());
        if !opens_line && next == index + 1
            || !plain_word(words[next])
            || !CONTRACTED_SUBJ_AUX.contains(&norm(words[next]).as_str())
            || words[index + 1..next]
                .iter()
                .any(|word| ends_sentence(word))
        {
            continue;
        }
        actions[index] = Action::DeleteRestart;
    }
}

/// Demotes an abandoned infinitive restart stub ("it needs to, [uh wait], it
/// works" -> "It works") across an explicit deletion gap while preserving
/// conditional VP-ellipsis ("if we need to, um, we can ship"), prepositional
/// `to` ("compared to, uh, it works"), and WH-clauses ("what it needs to do is").
pub(crate) fn guard_dangling_infinitive_restart(
    words: &[&str],
    tags: Option<&[Tag]>,
    actions: &mut [Action],
) {
    for (gap_start, gap_end, _, reverted_cues) in collect_seam_gaps(words, tags, actions) {
        let Some(w0) = (0..gap_start).rev().find(|&idx| !actions[idx].is_delete()) else {
            continue;
        };
        if !plain_or_comma_word(words[w0]) || norm(words[w0]) != "to" {
            continue;
        }
        let Some(wm1) = (0..w0).rev().find(|&idx| !actions[idx].is_delete()) else {
            continue;
        };
        if ends_sentence(words[wm1]) || words[wm1].ends_with([',', ';', ':']) {
            continue;
        }
        let verb = norm(words[wm1]).replace('\u{2019}', "'");
        if PREP_TO_HEADS.contains(&verb.as_str()) || !INF_HEAD_VERBS.contains(&verb.as_str()) {
            continue;
        }
        if clause_has_blocker_before(words, actions, w0) {
            continue;
        }
        let (r1, r2) = next_two_kept(actions, gap_end);
        let Some(r1) = r1 else {
            continue;
        };
        if !opens_repair_clause(words, r1, r2) {
            continue;
        }
        let r1_norm = norm(words[r1]).replace('\u{2019}', "'");
        let r2_norm = r2
            .map(|idx| norm(words[idx]).replace('\u{2019}', "'"))
            .unwrap_or_default();
        if words[w0].ends_with(',') && is_epistemic_tag(&r1_norm, &r2_norm) {
            continue;
        }
        let (stub, clause_initial) = clause_stub_before(words, actions, wm1);
        if verb == "used"
            && stub.last().is_some_and(|&prev| {
                BE_OR_GET.contains(&norm(words[prev]).replace('\u{2019}', "'").as_str())
            })
        {
            continue;
        }
        // Determine which stub tokens belong to the abandoned `[subj (, aux)]` prefix.
        let drop_from = match stub.as_slice() {
            [] if clause_initial => Some(wm1),
            [s] => {
                let sn = norm(words[*s]).replace('\u{2019}', "'");
                if is_subj_or_contracted(&sn)
                    && (clause_initial || subj_root(&sn) == subj_root(&r1_norm))
                {
                    Some(*s)
                } else {
                    None
                }
            }
            [s, aux] => {
                let sn = norm(words[*s]).replace('\u{2019}', "'");
                let an = norm(words[*aux]).replace('\u{2019}', "'");
                if SUBJ_PRON.contains(&sn.as_str())
                    && INF_AUX_PREFIX.contains(&an.as_str())
                    && (clause_initial || subj_root(&sn) == subj_root(&r1_norm))
                {
                    Some(*s)
                } else {
                    None
                }
            }
            [.., s] => {
                let sn = norm(words[*s]).replace('\u{2019}', "'");
                (is_subj_or_contracted(&sn) && subj_root(&sn) == subj_root(&r1_norm)).then_some(*s)
            }
            _ => None,
        };
        let Some(drop_from) = drop_from else {
            continue;
        };
        let mark = if reverted_cues {
            Action::DeleteCorrection
        } else {
            Action::DeleteRestart
        };
        for action in &mut actions[drop_from..=w0] {
            if !action.is_delete() {
                *action = mark;
            }
        }
        if reverted_cues {
            for action in &mut actions[gap_start..gap_end] {
                if *action == Action::Keep {
                    *action = Action::DeleteCorrection;
                }
            }
        }
    }
}

/// Demotes an uncontracted `SUBJ + AUX` restart stub across a non-empty deletion
/// gap when the speaker restarts with the same subject ("we are, [uh], we are
/// ready", "it does, [wait], it works"), leaving gap-free prose ("whatever it
/// does it does") untouched.
pub(crate) fn guard_subject_aux_gap_restart(
    words: &[&str],
    tags: Option<&[Tag]>,
    actions: &mut [Action],
) {
    for (gap_start, gap_end, has_cue_or_restart, reverted_cues) in
        collect_seam_gaps(words, tags, actions)
    {
        let Some(a1) = (0..gap_start).rev().find(|&idx| !actions[idx].is_delete()) else {
            continue;
        };
        let Some(p1) = (0..a1).rev().find(|&idx| !actions[idx].is_delete()) else {
            continue;
        };
        if !plain_word(words[p1])
            || ends_sentence(words[a1])
            || words[a1].ends_with([';', ':'])
            || !plain_or_comma_word(words[a1])
        {
            continue;
        }
        let p1_norm = norm(words[p1]).replace('\u{2019}', "'");
        let a1_norm = norm(words[a1]).replace('\u{2019}', "'");
        if !SUBJ_PRON.contains(&p1_norm.as_str())
            || !GAP_RESTART_AUX.contains(&a1_norm.as_str())
            || clause_has_blocker_before(words, actions, a1)
        {
            continue;
        }
        let (stub, clause_initial) = clause_stub_before(words, actions, p1);
        if !stub.is_empty() || !clause_initial {
            continue;
        }
        let (r1, r2) = next_two_kept(actions, gap_end);
        let Some(r1) = r1 else {
            continue;
        };
        // Also handle split `Keep(p1) + [Delete(aux)] + Keep("to") + Keep(p2) + Keep(verb)`.
        let (p2_idx, a2_idx, extra_to) =
            if plain_or_comma_word(words[r1]) && norm(words[r1]) == "to" {
                let (after_to_1, after_to_2) = next_two_kept(actions, r1 + 1);
                let Some(p2) = after_to_1 else {
                    continue;
                };
                (p2, after_to_2, Some(r1))
            } else {
                (r1, r2, None)
            };
        if !opens_repair_clause(words, p2_idx, a2_idx) {
            continue;
        }
        let p2_norm = norm(words[p2_idx]).replace('\u{2019}', "'");
        if subj_root(&p1_norm) != subj_root(&p2_norm) {
            continue;
        }
        let a2_norm = a2_idx
            .map(|idx| norm(words[idx]).replace('\u{2019}', "'"))
            .unwrap_or_default();
        if words[a1].ends_with(',') && a1_norm != a2_norm && !has_cue_or_restart {
            continue;
        }
        let mark = if reverted_cues {
            Action::DeleteCorrection
        } else {
            Action::DeleteRestart
        };
        actions[p1] = mark;
        actions[a1] = mark;
        if let Some(to_idx) = extra_to {
            actions[to_idx] = mark;
        }
        if reverted_cues {
            for action in &mut actions[gap_start..gap_end] {
                if *action == Action::Keep {
                    *action = Action::DeleteCorrection;
                }
            }
        }
    }
}

/// Demotes an incomplete `<= 3`-word `SUBJ + VERB` stub + unpunctuated
/// preposition ("I was looking for, [sorry], I'll check Slack" -> "I'll check
/// Slack") when the repair opens with a nominative clause starter that cannot
/// serve as the preposition's object, never touching particle verbs ("log in",
/// "follow up") or NP object repairs ("send it to John, I mean Jane").
pub(crate) fn guard_seam_orphan_preposition(
    words: &[&str],
    tags: Option<&[Tag]>,
    actions: &mut [Action],
) {
    for (gap_start, gap_end, has_cue_or_restart, reverted_cues) in
        collect_seam_gaps(words, tags, actions)
    {
        let Some(prep) = (0..gap_start).rev().find(|&idx| !actions[idx].is_delete()) else {
            continue;
        };
        let prep_norm = norm(words[prep]);
        if !plain_or_comma_word(words[prep]) || !ORPHAN_PREPS.contains(&prep_norm.as_str()) {
            continue;
        }
        if clause_has_blocker_before(words, actions, prep) {
            continue;
        }
        let (stub, clause_initial) = clause_stub_before(words, actions, prep);
        if !clause_initial || stub.is_empty() || stub.len() > 3 {
            continue;
        }
        let first_norm = norm(words[stub[0]]).replace('\u{2019}', "'");
        if !is_subj_or_contracted(&first_norm) {
            continue;
        }
        // Require a verb/auxiliary after bare subject pronoun so `SUBJ + prep` never matches.
        if SUBJ_PRON.contains(&first_norm.as_str()) && stub.len() < 2 {
            continue;
        }
        if prep_norm == "to"
            && let Some(&last_stub) = stub.last()
        {
            let head = norm(words[last_stub]).replace('\u{2019}', "'");
            if INF_HEAD_VERBS.contains(&head.as_str()) || PREP_TO_HEADS.contains(&head.as_str()) {
                continue;
            }
        }
        let (r1, r2) = next_two_kept(actions, gap_end);
        let Some(r1) = r1 else {
            continue;
        };
        if !plain_word(words[r1]) {
            continue;
        }
        let r1_norm = norm(words[r1]).replace('\u{2019}', "'");
        let r2_norm = r2
            .map(|idx| norm(words[idx]).replace('\u{2019}', "'"))
            .unwrap_or_default();
        if words[prep].ends_with(',') && is_epistemic_tag(&r1_norm, &r2_norm) {
            continue;
        }
        let nominative_clause_start = CONTRACTED_SUBJ_AUX.contains(&r1_norm.as_str())
            || r1_norm == "let's"
            || (NOMINATIVE_ONLY_PRON.contains(&r1_norm.as_str())
                && opens_repair_clause(words, r1, r2))
            || (r1_norm == "it" && has_cue_or_restart && opens_repair_clause(words, r1, r2));
        if !nominative_clause_start {
            continue;
        }
        let mark = if has_cue_or_restart || reverted_cues {
            Action::DeleteCorrection
        } else {
            Action::DeleteRestart
        };
        for &idx in &stub {
            actions[idx] = mark;
        }
        actions[prep] = mark;
        if reverted_cues {
            for action in &mut actions[gap_start..gap_end] {
                if *action == Action::Keep {
                    *action = Action::DeleteCorrection;
                }
            }
        }
    }
}

/// Demotes a bare clause-opening subject pronoun left stranded when its own
/// verb/auxiliary predicate was deleted as a restart or correction right before
/// a fresh finite repair clause ("I [need you to] you need to" -> "You need to",
/// never "I you need to"), without touching coordinated subjects ("Tom and I"),
/// filler-only pauses, or epistemic tags ("I think", "you know").
pub(crate) fn guard_stranded_subject_pronoun(words: &[&str], actions: &mut [Action]) {
    const CLAUSE_LEAD_OPENERS: &[&str] = &[
        "okay", "ok", "alright", "well", "oh", "so", "anyway", "and", "but",
    ];
    const PREDICATE_EXTRA: &[&str] = &[
        "going",
        "gonna",
        "wanna",
        "gotta",
        "trying",
        "hoping",
        "thinking",
        "wondering",
        "planning",
        "meant",
        "supposed",
        "about",
    ];
    let count = actions.len();
    let mut start = 0;
    while start < count {
        if !actions[start].is_delete() {
            start += 1;
            continue;
        }
        let (mut end, mut has_restart, mut has_correction, mut deleted_pred, mut boundary) =
            (start, false, false, false, false);
        while end < count && actions[end].is_delete() {
            boundary |= ends_sentence(words[end]) || words[end].ends_with([';', ':']);
            if matches!(
                actions[end],
                Action::DeleteRestart | Action::DeleteCorrection
            ) {
                has_restart |= actions[end] == Action::DeleteRestart;
                has_correction |= actions[end] == Action::DeleteCorrection;
                let w = norm(words[end]).replace('\u{2019}', "'");
                deleted_pred |= is_finite_verb_or_aux(&w) || PREDICATE_EXTRA.contains(&w.as_str());
            }
            end += 1;
        }
        if boundary || !(has_restart || has_correction) || !deleted_pred {
            start = end;
            continue;
        }
        let Some(p1) = (0..start).rev().find(|&idx| !actions[idx].is_delete()) else {
            start = end;
            continue;
        };
        let p1_norm = norm(words[p1]).replace('\u{2019}', "'");
        if actions[p1] != Action::Keep
            || !plain_word(words[p1])
            || !SUBJ_PRON.contains(&p1_norm.as_str())
        {
            start = end;
            continue;
        }
        // Require `p1` to sit at the start of its sentence/clause (allowing at most
        // 2 sentence-initial discourse/conjunction openers like "So" or "Okay, so",
        // never a noun conjunct like "Tom and I").
        let mut at_clause_open = true;
        let mut opener_count = 0usize;
        for idx in (0..p1).rev() {
            if actions[idx].is_delete() {
                if ends_sentence(words[idx]) || words[idx].ends_with([';', ':']) {
                    break;
                }
                continue;
            }
            if ends_sentence(words[idx]) || words[idx].ends_with([';', ':']) {
                break;
            }
            opener_count += 1;
            let w = norm(words[idx]).replace('\u{2019}', "'");
            if opener_count > 2 || !CLAUSE_LEAD_OPENERS.contains(&w.as_str()) {
                at_clause_open = false;
                break;
            }
        }
        if !at_clause_open {
            start = end;
            continue;
        }
        let (r1, r2) = next_two_kept(actions, end);
        let Some(r1) = r1 else {
            start = end;
            continue;
        };
        if !opens_repair_clause(words, r1, r2) {
            start = end;
            continue;
        }
        let r1_norm = norm(words[r1]).replace('\u{2019}', "'");
        let r2_norm = r2
            .map(|idx| norm(words[idx]).replace('\u{2019}', "'"))
            .unwrap_or_default();
        if is_epistemic_tag(&r1_norm, &r2_norm) {
            start = end;
            continue;
        }
        actions[p1] = if has_correction {
            Action::DeleteCorrection
        } else {
            Action::DeleteRestart
        };
        start = end;
    }
}

/// Runs all seam guards in order on the v2.2+ desktop path.
pub(super) fn guard_all(words: &[&str], tags: &[Tag], actions: &mut [Action]) {
    guard_negation_pivots(words, actions);
    guard_stranded_auxiliaries(words, actions);
    guard_dangling_infinitive_restart(words, Some(tags), actions);
    guard_subject_aux_gap_restart(words, Some(tags), actions);
    guard_seam_orphan_preposition(words, Some(tags), actions);
    guard_stranded_subject_pronoun(words, actions);
}

#[cfg(test)]
mod tests {
    use super::super::decode::{Decode, Tag};
    use super::super::render::render_v22;
    use super::*;

    fn render(words: &str, actions: &[Action]) -> String {
        let words: Vec<&str> = words.split_whitespace().collect();
        assert_eq!(words.len(), actions.len(), "{words:?}");
        let tags: Vec<Tag> = actions
            .iter()
            .map(|&action| Tag {
                action,
                ..Tag::KEEP
            })
            .collect();
        render_v22(&words, &tags, &Decode::default())
    }

    #[test]
    fn a_correction_never_strands_a_negation_in_front_of_its_repair() {
        use Action::{DeleteCorrection as C, DeleteFiller as F, Keep as K};
        assert_eq!(render("Not red, actually blue", &[K, C, C, K]), "Blue");
        assert_eq!(
            render("Not Tuesday, actually Wednesday.", &[K, C, C, K]),
            "Wednesday."
        );
        assert_eq!(
            render("Um, not red, actually blue.", &[F, K, C, C, K]),
            "Blue."
        );
        let said = "That is not red, actually blue.";
        let actions = [K, K, K, C, C, K];
        assert_eq!(render(said, &actions), said);
        let said = "It's not red, actually blue.";
        let actions = [K, K, C, C, K];
        assert_eq!(render(said, &actions), said);
        assert_eq!(
            render("I did not say red, actually blue.", &[K, K, K, K, C, C, K]),
            "I did not say blue."
        );
        let said = "I am not actually sure.";
        assert_eq!(render(said, &[K, K, K, K, K]), said);
        assert_eq!(render(said, &[K, K, K, C, K]), said);
        assert_eq!(
            render("No. Tuesday, actually Wednesday.", &[K, C, C, K]),
            "No. Wednesday."
        );
        assert_eq!(
            render(
                "I said no. Tuesday, actually Wednesday.",
                &[K, K, K, C, C, K]
            ),
            "I said no. Wednesday."
        );
        assert_eq!(
            render(
                "That is not red, um, actually blue.",
                &[K, K, K, C, F, C, K]
            ),
            "That is not red, actually blue."
        );
        assert_eq!(
            render("I said red, sorry, blue.", &[K, K, C, C, K]),
            "I said blue."
        );
    }

    #[test]
    fn only_an_incomplete_restart_auxiliary_before_a_subject_contraction_goes() {
        use Action::{DeleteFiller as F, DeleteRestart as R, Keep as K};
        assert_eq!(
            render("Do we're going to ship it", &[K, K, K, K, K, K]),
            "We're going to ship it"
        );
        assert_eq!(render("Is it's green", &[K, K, K]), "It's green");
        assert_eq!(render("Can I'm ready", &[K, K, K]), "I'm ready");

        assert_eq!(
            render("Do we, we're going to ship it", &[K, R, K, K, K, K, K]),
            "We're going to ship it"
        );
        assert_eq!(
            render("Um, could I, I'm ready", &[F, K, R, K, K]),
            "I'm ready"
        );
        assert_eq!(render("Am I, I'm ready", &[K, R, K, K]), "I'm ready");
        assert_eq!(render("Had we, we've gone", &[K, R, K, K]), "We've gone");
        let said = "Do they, uh, they're going";
        let actions = [K, R, F, K, K];
        assert_eq!(render(said, &actions), "They're going");
        for untouched in [
            "Do we ship it today",
            "Is it green",
            "Can they start now",
            "Have we finished",
            "Did she call you",
            "Is that it",
            "Do, we should ship",
            "Here it is We're done",
            "So was they're waiting",
        ] {
            let words: Vec<&str> = untouched.split_whitespace().collect();
            let actions = vec![K; words.len()];
            assert_eq!(render(untouched, &actions), untouched, "{untouched}");
        }
    }

    #[test]
    fn dangling_infinitive_and_mid_clause_restart_scars_clean_up_without_over_deleting() {
        use Action::{DeleteCorrection as C, DeleteFiller as F, DeleteRestart as R, Keep as K};
        assert_eq!(
            render("it needs to, uh wait, it works", &[K, K, K, F, C, K, K]),
            "It works"
        );
        assert_eq!(
            render("we want to, sorry, we can ship", &[K, K, K, C, K, K, K]),
            "We can ship"
        );
        assert_eq!(
            render(
                "I was going to, um, we should wait",
                &[K, K, K, K, F, K, K, K]
            ),
            "We should wait"
        );
        assert_eq!(
            render(
                "I think we need to, uh, we should wait",
                &[K, K, K, K, K, F, K, K, K]
            ),
            "I think we should wait"
        );
        assert_eq!(
            render("we are, uh, we are ready", &[K, K, F, K, K, K]),
            "We are ready"
        );
        assert_eq!(
            render("it does, wait, it works", &[K, K, C, K, K]),
            "It works"
        );
        assert_eq!(render("it needs to it works", &[K, K, R, K, K]), "It works");
        assert_eq!(
            render(
                "I was looking for, sorry, I'll check Slack",
                &[K, K, K, K, C, K, K, K]
            ),
            "I'll check Slack"
        );
        assert_eq!(
            render(
                "We went to, uh wait, let's stay here",
                &[K, K, K, F, C, K, K, K]
            ),
            "Let's stay here"
        );

        // False-friends and fluent constructions stay completely whole.
        assert_eq!(
            render("what it needs to do is clear", &[K; 7]),
            "what it needs to do is clear"
        );
        assert_eq!(
            render("compared to, uh, it works fine", &[K, K, F, K, K, K]),
            "compared to, it works fine"
        );
        assert_eq!(
            render("If we need to, um, we can ship", &[K, K, K, K, F, K, K, K]),
            "If we need to, we can ship"
        );
        assert_eq!(
            render(
                "I don't want to, um, we can wait",
                &[K, K, K, K, F, K, K, K]
            ),
            "I don't want to, we can wait"
        );
        assert_eq!(
            render(
                "I'll send it to John, I mean Jane, tomorrow",
                &[K, K, K, K, C, C, C, K, K]
            ),
            "I'll send it to Jane, tomorrow"
        );
        assert_eq!(
            render("Log in, um, we are ready", &[K, K, F, K, K, K]),
            "Log in, we are ready"
        );
    }
}
