//! Permanent safety shared by v2 ablations and v3. No correction cue lexicon,
//! seam repair, paired-filler guesses or punctuation rescue belongs here.
//! Only vetoes belong here: a word the model would delete stays when its
//! immediate context makes it the clause's own words, never a filler (the
//! quotative "like", "like" the word or the comparison, and "I mean" right
//! after a subordinator).
use super::super::guard::ProtectedTerms;
use super::decode::Action;
use super::itn::norm;

/// Structured tokens must not be repunctuated. Plain integers may change
/// trailing clause punctuation, but remain deletion-protected and case-locked.
pub(super) fn surface_locked(word: &str) -> bool {
    word.chars().any(super::atoms::cjk)
        || word.contains(['。', '、', '，', '！', '？', '：', '；'])
        || word.contains(['@', '/', '\\', '_', '`', '-'])
        || word.starts_with("--")
        || word.chars().any(char::is_numeric) && !norm(word).chars().all(|c| c.is_ascii_digit())
        || word
            .chars()
            .zip(word.chars().skip(1))
            .any(|(a, b)| a.is_lowercase() && b.is_uppercase())
        || word.contains('.')
            && word
                .split('.')
                .filter(|p| p.chars().any(char::is_alphanumeric))
                .count()
                > 1
}

pub(super) fn case_locked(word: &str) -> bool {
    surface_locked(word) || word.chars().any(char::is_numeric)
}

fn is_vocal_backchannel(bare: &str) -> bool {
    matches!(bare, "uh-huh" | "mm-hmm" | "mm-hm" | "uh-uh")
}

fn is_negation(bare: &str) -> bool {
    matches!(
        bare,
        "no" | "not"
            | "never"
            | "none"
            | "nothing"
            | "nobody"
            | "cannot"
            | "neither"
            | "nor"
            | "without"
    ) || bare.ends_with("n't")
}

fn protected(word: &str, terms: &ProtectedTerms) -> bool {
    let bare = norm(word).replace('’', "'");
    if is_vocal_backchannel(&bare) {
        return terms.contains(word);
    }
    terms.contains(word)
        || case_locked(word)
        || word.chars().any(super::atoms::cjk)
        || word.contains('-')
        || is_negation(&bare)
}

fn ends_terminal(word: &str) -> bool {
    word.trim_end_matches(['"', '\'', '”', '’', ')', ']', '}', '\u{00bb}'])
        .ends_with(['.', '?', '!', '。', '？', '！'])
}

fn starts_uppercase_letter(word: &str) -> bool {
    word.trim_start_matches(['"', '\'', '(', '[', '{', '\u{201c}', '\u{2018}', '\u{00ab}'])
        .chars()
        .next()
        .is_some_and(char::is_uppercase)
}

/// I6: only the right-context quotative subset, never "was like super flaky".
fn quotative(words: &[&str], i: usize) -> bool {
    if i == 0 || i + 1 == words.len() || norm(words[i]) != "like" {
        return false;
    }
    let left = norm(words[i - 1]).replace('’', "'");
    let right = norm(words[i + 1]).replace('’', "'");
    matches!(
        left.as_str(),
        "am" | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "been"
            | "i'm"
            | "he's"
            | "she's"
            | "it's"
            | "we're"
            | "they're"
            | "you're"
            | "say"
            | "says"
            | "said"
            | "go"
            | "goes"
            | "went"
    ) && (words[i + 1].starts_with(['"', '“', '‘'])
        || matches!(
            right.as_str(),
            "i" | "we"
                | "you"
                | "he"
                | "she"
                | "they"
                | "it"
                | "let's"
                | "wait"
                | "stop"
                | "hey"
                | "wow"
                | "oh"
                | "what"
                | "why"
                | "how"
        ))
}

/// The start of a filler-tagged "I mean" that is the subject and verb of a
/// subordinate clause ("when I mean best flight", "what I mean is"), never a
/// discourse filler. Any punctuation after the subordinator ("when, I mean,")
/// leaves it a filler.
fn subordinate_i_mean(words: &[&str], actions: &[Action], i: usize) -> bool {
    i > 0
        && i + 1 < words.len()
        && actions[i] == Action::DeleteFiller
        && actions[i + 1] == Action::DeleteFiller
        && norm(words[i]) == "i"
        && norm(words[i + 1]) == "mean"
        && words[i - 1].ends_with(char::is_alphanumeric)
        && matches!(
            norm(words[i - 1]).as_str(),
            "when" | "whenever" | "what" | "whatever" | "if"
        )
}

/// Emphatic auxiliary or transitive verb `"like"` (`"I do like the..."`,
/// `"I kind of do like being..."`, `"you actually like it"`), never filler `"like"`.
fn grammatical_verb_like(words: &[&str], i: usize) -> bool {
    if i == 0 || i + 1 >= words.len() || norm(words[i]) != "like" {
        return false;
    }
    let prev_raw = words[i - 1];
    if !prev_raw.ends_with(|c: char| c.is_alphanumeric() || c == '\'' || c == '’') {
        return false;
    }
    let left = norm(prev_raw).replace('’', "'");
    let right = norm(words[i + 1]).replace('’', "'");
    let is_gerund = right.len() >= 5
        && right.ends_with("ing")
        && !matches!(
            right.as_str(),
            "anything" | "everything" | "nothing" | "something"
        );
    let is_definite_obj_or_gerund = is_gerund
        || matches!(
            right.as_str(),
            "the"
                | "this"
                | "that"
                | "these"
                | "those"
                | "it"
                | "them"
                | "him"
                | "her"
                | "us"
                | "me"
                | "you"
                | "my"
                | "our"
                | "your"
                | "his"
                | "its"
                | "their"
        );
    let is_any_np_or_gerund = is_definite_obj_or_gerund || matches!(right.as_str(), "a" | "an");
    let prev2 = i
        .checked_sub(2)
        .filter(|&p| words[p].ends_with(|c: char| c.is_alphanumeric() || c == '\'' || c == '’'))
        .map(|p| norm(words[p]).replace('’', "'"));

    match left.as_str() {
        "don't" | "doesn't" | "didn't" => is_any_np_or_gerund,
        "do" | "does" | "did" => {
            is_definite_obj_or_gerund
                && prev2.as_deref().is_some_and(|p2| {
                    !matches!(
                        p2,
                        "to" | "let's"
                            | "lets"
                            | "can"
                            | "could"
                            | "will"
                            | "would"
                            | "shall"
                            | "should"
                            | "may"
                            | "might"
                            | "must"
                    )
                })
        }
        "actually" | "really" => {
            is_any_np_or_gerund
                && prev2
                    .as_deref()
                    .is_some_and(|p2| matches!(p2, "i" | "you" | "we" | "they" | "who"))
        }
        _ => false,
    }
}

/// A filler-tagged "like" that is the word itself ("the word like") or a
/// comparison ("behave like that", "like on the screenshot"), never a filler.
/// A comma before or after it ("it looks, like, fine") leaves it a filler,
/// except right after "word", where the comma is the sentence's own.
fn content_like(words: &[&str], actions: &[Action], i: usize) -> bool {
    if i == 0
        || !matches!(actions[i], Action::DeleteFiller | Action::DeleteOpener)
        || norm(words[i]) != "like"
    {
        return false;
    }
    let left = norm(words[i - 1]);
    let follows_on = words[i - 1].ends_with(char::is_alphanumeric);
    if follows_on && left == "word" {
        return true;
    }
    if i + 1 == words.len() || !words[i].ends_with(char::is_alphanumeric) {
        return false;
    }
    let right = norm(words[i + 1]);
    let demonstrative = matches!(right.as_str(), "this" | "that" | "these" | "those");
    // "Add padding. Like the white padding": a comparison to what was just
    // said. A filler opening a sentence is usually written "Like, the".
    if ends_terminal(words[i - 1]) {
        return demonstrative || right == "the";
    }
    if !follows_on {
        return false;
    }
    // "do it like this.": nothing is left for a filler to lead into.
    let closes_clause =
        i + 2 == words.len() || !words[i + 1].ends_with(|c: char| c.is_alphanumeric());
    demonstrative && closes_clause
        || comparison_verb(&left) && !is_intensifier(&right)
        || points_at_reference(&words[i + 1..])
}

#[rustfmt::skip]
fn comparison_verb(bare: &str) -> bool {
    matches!(
        bare,
        "behave" | "behaves" | "behaved" | "behaving"
            | "look" | "looks" | "looked" | "looking"
            | "sound" | "sounds" | "sounded" | "sounding"
            | "feel" | "feels" | "felt" | "feeling"
            | "seem" | "seems" | "seemed"
            | "act" | "acts" | "acted" | "acting"
    )
}

/// What a filler "like" leads into after those verbs ("it looks like super bad").
fn is_intensifier(bare: &str) -> bool {
    matches!(
        bare,
        "super" | "really" | "very" | "so" | "pretty" | "totally" | "literally" | "kinda" | "kind"
    )
}

/// "on the screenshot", "in this example": something to compare with, unlike
/// "on the table", which a filler "like" often leads into.
fn points_at_reference(right: &[&str]) -> bool {
    let [preposition, determiner, noun, ..] = right else {
        return false;
    };
    matches!(norm(preposition).as_str(), "on" | "in")
        && matches!(
            norm(determiner).as_str(),
            "the" | "this" | "that" | "my" | "your" | "our"
        )
        && matches!(
            norm(noun).as_str(),
            "screenshot"
                | "screenshots"
                | "picture"
                | "image"
                | "photo"
                | "mockup"
                | "diagram"
                | "example"
        )
}

fn idiomatic_la_la(words: &[&str], i: usize) -> bool {
    norm(words[i]) == "la"
        && (i + 1 < words.len() && norm(words[i + 1]) == "la"
            || i > 0 && norm(words[i - 1]) == "la")
}

/// Comma-separated `[object, subject]` pronoun boundary (`"Archive all that, that sounds good"`,
/// `"drop it, it works"`), never a subject or complementizer stutter.
fn clause_boundary_repeat(words: &[&str], start: usize, end: usize) -> bool {
    if end - start != 1 || start == 0 || end + 1 >= words.len() {
        return false;
    }
    let word = words[start];
    if !word.ends_with(',') {
        return false;
    }
    let bare = norm(word);
    if !matches!(bare.as_str(), "it" | "that" | "this") || norm(words[end]) != bare {
        return false;
    }
    let prev_raw = words[start - 1];
    if !prev_raw.ends_with(|c: char| c.is_alphanumeric()) {
        return false;
    }
    let prev = norm(prev_raw);
    if matches!(
        prev.as_str(),
        "and"
            | "but"
            | "or"
            | "nor"
            | "so"
            | "yet"
            | "if"
            | "when"
            | "whenever"
            | "while"
            | "because"
            | "since"
            | "although"
            | "though"
            | "unless"
            | "until"
            | "whereas"
            | "whether"
            | "where"
            | "i"
            | "you"
            | "he"
            | "she"
            | "we"
            | "they"
            | "who"
            | "the"
            | "a"
            | "an"
            | "am"
            | "is"
            | "are"
            | "was"
            | "were"
    ) {
        return false;
    }
    if start == 1
        && matches!(
            prev.as_str(),
            "at" | "by" | "for" | "from" | "in" | "of" | "on" | "to" | "with"
        )
    {
        return false;
    }
    let next2 = norm(words[end + 1]).replace('’', "'");
    !matches!(
        next2.as_str(),
        "i" | "you"
            | "he"
            | "she"
            | "we"
            | "they"
            | "the"
            | "a"
            | "an"
            | "my"
            | "our"
            | "your"
            | "his"
            | "her"
            | "their"
    )
}

fn clause_final_actually(words: &[&str], actions: &[Action], start: usize, end: usize) -> bool {
    end - start >= 2
        && (start..end).any(|i| actions[i] == Action::DeleteCorrection)
        && norm(words[end - 1]) == "actually"
        && (end == words.len()
            || ends_terminal(words[end - 1])
            || words[end - 1]
                .trim_end_matches(['"', '\'', '”', '’', ')', ']', '}'])
                .ends_with([';', ':']))
}

fn paired_replacement_allows(
    words: &[&str],
    start: usize,
    end: usize,
    i: usize,
    terms: &ProtectedTerms,
) -> bool {
    if end >= words.len() {
        return false;
    }
    let word = words[i];
    let bare = norm(word).replace('’', "'");
    let right = words[end];
    let right_bare = norm(right).replace('’', "'");
    if is_negation(&bare) {
        let cue_no = bare == "no"
            && !matches!(
                right_bare.as_str(),
                "what" | "why" | "how" | "where" | "who" | "when"
            )
            && (start..end).any(|j| {
                matches!(
                    norm(words[j]).as_str(),
                    "wait" | "sorry" | "mean" | "meant" | "instead" | "rather"
                )
            });
        if !cue_no && !is_negation(&right_bare) {
            return false;
        }
    }
    if word.chars().any(char::is_numeric)
        && !right.chars().any(char::is_numeric)
        && super::itn::number(&[right]).is_none()
    {
        return false;
    }
    if word.chars().any(super::atoms::cjk) && !right.chars().any(super::atoms::cjk) {
        return false;
    }
    if (surface_locked(word) || word.contains('-'))
        && !surface_locked(right)
        && !right.contains('-')
        && !(starts_uppercase_letter(word) && starts_uppercase_letter(right))
    {
        return false;
    }
    if terms.contains(word)
        && !terms.contains(right)
        && !surface_locked(right)
        && !(starts_uppercase_letter(word) && starts_uppercase_letter(right))
    {
        return false;
    }
    true
}

/// Marks tokens in `start..end` covered by a stacked or suffix lexical repeat
/// of `words[end..]` (allowing model-tagged filler bridges, e.g.
/// `"can't we [uh] can't we"` and `"[I,] [I don't,] I don't"`).
fn repeated_mask(words: &[&str], actions: &[Action], start: usize, end: usize) -> Vec<bool> {
    let len = end - start;
    let mut valid_tail = vec![false; len + 1];
    let mut step_end = vec![None; len];
    valid_tail[len] = true;
    for off in (0..len).rev() {
        let idx = start + off;
        if actions[idx] == Action::DeleteFiller && valid_tail[off + 1] {
            valid_tail[off] = true;
            step_end[off] = Some((off + 1, false));
            continue;
        }
        for next_off in (off + 1..=len).rev() {
            if !valid_tail[next_off] {
                continue;
            }
            let n = next_off - off;
            if end + n <= words.len()
                && actions[end..end + n].iter().all(|a| !a.is_delete())
                && words[idx..start + next_off]
                    .iter()
                    .zip(&words[end..end + n])
                    .all(|(a, b)| !norm(a).is_empty() && norm(a) == norm(b))
                && !(n == 1 && matches!(norm(words[idx]).as_str(), "no" | "not" | "never"))
            {
                valid_tail[off] = true;
                step_end[off] = Some((next_off, true));
                break;
            }
        }
    }
    let mut mask = vec![false; len];
    if let Some(mut cur) = (0..len).find(|&off| valid_tail[off]) {
        while let Some((next_off, is_rep)) = step_end.get(cur).copied().flatten() {
            if is_rep {
                mask[cur..next_off].fill(true);
            }
            cur = next_off;
        }
    }
    mask
}

/// Revert a whole proposed gap if any protected atom would be lost.
/// `paired` is true only for a structurally valid reparandum+cue run, never
/// merely because the independent v2 head named DELETE_CORRECTION.
pub(super) fn enforce(
    words: &[&str],
    actions: &mut [Action],
    paired: &[bool],
    terms: &ProtectedTerms,
) -> usize {
    let mut restored = 0;
    let mut start = 0;
    while start < actions.len() {
        if !actions[start].is_delete() {
            start += 1;
            continue;
        }
        // Evaluate leading fillers/openers separately from an adjacent restart
        // or correction so a protected token in one never vetoes the other.
        let end = if matches!(actions[start], Action::DeleteFiller | Action::DeleteOpener) {
            let kind = actions[start];
            (start..actions.len())
                .find(|&i| actions[i] != kind)
                .unwrap_or(actions.len())
        } else {
            (start..actions.len())
                .find(|&i| !actions[i].is_delete())
                .unwrap_or(actions.len())
        };
        let prev_kept = (0..start).rev().find(|&p| !actions[p].is_delete());
        if prev_kept.is_some_and(|p| !ends_terminal(words[p]))
            && let Some(term_idx) = (start..end).find(|&i| ends_terminal(words[i]))
            && !(start..=term_idx).all(|i| actions[i] == Action::DeleteFiller)
        {
            let n = term_idx + 1 - start;
            let exact_repeat = end + n <= words.len()
                && actions[end..end + n].iter().all(|a| !a.is_delete())
                && words[start..=term_idx]
                    .iter()
                    .zip(&words[end..end + n])
                    .all(|(a, b)| !norm(a).is_empty() && norm(a) == norm(b))
                && !(n == 1
                    && (matches!(norm(words[start]).as_str(), "no" | "not" | "never")
                        || !ends_terminal(words[end])));
            if !exact_repeat {
                actions[start..=term_idx].fill(Action::Keep);
                restored += n;
                start = term_idx + 1;
                continue;
            }
        }
        let len = end - start;
        let span_paired = start == 0 || !paired[start - 1] || actions[start - 1].is_delete();
        let repeated = repeated_mask(words, actions, start, end);
        let veto = clause_final_actually(words, actions, start, end)
            || clause_boundary_repeat(words, start, end)
            || (start..end).any(|i| {
                (quotative(words, i) || grammatical_verb_like(words, i)) && actions[i].is_delete()
                    || idiomatic_la_la(words, i)
                    || !repeated[i - start]
                        && protected(words[i], terms)
                        && !(span_paired
                            && paired[i]
                            && paired_replacement_allows(words, start, end, i, terms))
            });
        if veto {
            actions[start..end].fill(Action::Keep);
            restored += len;
        } else {
            // Only the clause's own words return; other fillers in the run still go.
            for i in start..end {
                if content_like(words, actions, i) {
                    actions[i] = Action::Keep;
                    restored += 1;
                }
                if subordinate_i_mean(words, actions, i) {
                    actions[i..i + 2].fill(Action::Keep);
                    restored += 2;
                }
            }
        }
        start = end;
    }
    if actions.iter().all(|a| a.is_delete()) {
        restored += actions.len();
        actions.fill(Action::Keep);
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn without_is_protected_from_every_unpaired_deletion() {
        for action in [
            Action::DeleteFiller,
            Action::DeleteRestart,
            Action::DeleteCorrection,
        ] {
            for word in ["without", "Without,"] {
                let words = ["estimates", word, "it,", "with", "it"];
                let mut actions = [Action::Keep, action, action, Action::Keep, Action::Keep];
                enforce(
                    &words,
                    &mut actions,
                    &[false; 5],
                    &ProtectedTerms::default(),
                );
                assert_eq!(actions, [Action::Keep; 5]);
            }
        }
    }
    #[test]
    fn kernel_is_atomic_and_quotative_check_uses_right_context() {
        for (text, keep) in [
            ("she was like we should wait", true),
            ("it was like super flaky", false),
        ] {
            let words: Vec<_> = text.split_whitespace().collect();
            let mut a = vec![Action::Keep; words.len()];
            a[2] = Action::DeleteFiller;
            enforce(
                &words,
                &mut a,
                &vec![false; words.len()],
                &ProtectedTerms::default(),
            );
            assert_eq!(a[2] == Action::Keep, keep);
        }
        let words = ["remove", "not", "this", "please"];
        let mut a = [Action::DeleteRestart; 4];
        a[3] = Action::Keep;
        enforce(&words, &mut a, &[false; 4], &ProtectedTerms::default());
        assert_eq!(a, [Action::Keep; 4]);
    }
    #[test]
    fn explicit_correction_can_replace_digits_but_filler_cannot() {
        let words = ["15,", "sorry,", "50"];
        let mut a = [
            Action::DeleteCorrection,
            Action::DeleteCorrection,
            Action::Keep,
        ];
        enforce(
            &words,
            &mut a,
            &[true, true, false],
            &ProtectedTerms::default(),
        );
        assert!(a[0].is_delete());
        enforce(&words, &mut a, &[false; 3], &ProtectedTerms::default());
        assert_eq!(a, [Action::Keep; 3]);
        for word in [
            "--no-verify",
            "useState",
            "x@y.test",
            "https://x.test",
            "main.rs",
            "a_b",
        ] {
            assert!(surface_locked(word));
        }
    }
    fn enforced(text: &str, tagged: &[(usize, Action)]) -> Vec<bool> {
        let words: Vec<_> = text.split_whitespace().collect();
        let mut actions = vec![Action::Keep; words.len()];
        for &(i, action) in tagged {
            actions[i] = action;
        }
        enforce(
            &words,
            &mut actions,
            &vec![false; words.len()],
            &ProtectedTerms::default(),
        );
        actions.iter().map(|a| a.is_delete()).collect()
    }

    #[test]
    fn i_mean_after_a_subordinator_is_the_clause_not_a_filler() {
        let f = Action::DeleteFiller;
        let deleted = enforced(
            "When I mean best flight, I mean if we can",
            &[(1, f), (2, f), (5, f), (6, f)],
        );
        assert_eq!(
            deleted,
            [
                false, false, false, false, false, true, true, false, false, false
            ]
        );
        // Only "I mean" returns; a filler bridged into the same run still goes.
        let deleted = enforced("what I mean uh is this", &[(1, f), (2, f), (3, f)]);
        assert_eq!(deleted, [false, false, false, true, false, false]);
        // Fillers stay fillers after punctuation, another "mean", or "that".
        for (text, at) in [
            ("I know what you mean, I mean it's hard", 5),
            ("it doesn't mean much, I mean really", 4),
            ("and that I mean was crazy", 2),
            ("when, I mean, we left", 1),
            ("It was, I mean, fine", 2),
        ] {
            let deleted = enforced(text, &[(at, f), (at + 1, f)]);
            assert!(deleted[at] && deleted[at + 1], "{text}");
        }
    }

    #[test]
    fn like_as_a_word_or_a_comparison_is_not_a_filler() {
        let f = Action::DeleteFiller;
        for (text, at, keep) in [
            ("that button is grayed out like on the screenshot.", 5, true),
            ("Stop suppressing the word like.", 4, true),
            ("I had to retype the word like, which you ate", 6, true),
            ("behave like that C more", 1, true),
            ("Add padding. like the white padding", 2, true),
            ("it looks like it works", 2, true),
            ("please do it like this.", 3, true),
            ("say the word, like, twice", 3, false),
            ("it looks like super bad", 2, false),
            ("it looks like, fine", 2, false),
            ("I put it like on the table", 3, false),
            ("We left. Like, the car broke", 2, false),
            ("he was like this tall guy", 2, false),
        ] {
            assert_eq!(!enforced(text, &[(at, f)])[at], keep, "{text}");
        }
        // Only "like" returns; a filler in the same run still goes.
        let deleted = enforced("the word like uh again", &[(2, f), (3, f)]);
        assert_eq!(deleted, [false, false, false, true, false]);
        // A repeated comparison is still a stutter.
        let r = Action::DeleteRestart;
        let deleted = enforced("behave like that like that", &[(1, r), (2, r)]);
        assert_eq!(deleted, [false, true, true, false, false]);
    }

    #[test]
    fn false_starts_mid_sentence_still_collapse() {
        let r = Action::DeleteRestart;
        for (text, run) in [
            ("so I think, I think we should go", 1..3),
            ("then we went to the, to the store", 3..5),
            ("I was going to, I was going to say", 0..4),
        ] {
            let tagged: Vec<_> = run.clone().map(|i| (i, r)).collect();
            let deleted = enforced(text, &tagged);
            assert!(run.clone().all(|i| deleted[i]), "{text}");
        }
    }

    #[test]
    fn exact_bridged_repeats_exempt_only_the_repeated_prefix() {
        let words = ["can't", "we", "uh", "can't", "we", "ship"];
        let mut actions = [
            Action::DeleteRestart,
            Action::DeleteRestart,
            Action::DeleteFiller,
            Action::Keep,
            Action::Keep,
            Action::Keep,
        ];
        enforce(
            &words,
            &mut actions,
            &[false; 6],
            &ProtectedTerms::default(),
        );
        assert!(actions[0].is_delete());
        let words = ["can't", "we", "15", "can't", "we", "ship"];
        enforce(
            &words,
            &mut actions,
            &[false; 6],
            &ProtectedTerms::default(),
        );
        assert_eq!(actions, [Action::Keep; 6]);
    }

    #[test]
    fn cross_terminal_deletions_preserve_the_completed_pre_terminal_sentence() {
        let c = Action::DeleteCorrection;
        let r = Action::DeleteRestart;
        let f = Action::DeleteFiller;

        // Mid-sentence DeleteCorrection crossing `.` or `?` restores pre-terminal atoms.
        let words = ["Item", "one", "of", "six.", "Uh,", "sorry.", "Next", "item"];
        let mut actions = [
            Action::Keep,
            Action::Keep,
            Action::Keep,
            c,
            f,
            c,
            Action::Keep,
            Action::Keep,
        ];
        let paired = [false, false, false, true, true, true, false, false];
        enforce(&words, &mut actions, &paired, &ProtectedTerms::default());
        assert_eq!(actions[3], Action::Keep);
        assert!(actions[4].is_delete() && actions[5].is_delete());

        // Single-word WH match across `?` ("Wait for [what?] What are you doing?") is vetoed.
        let words = ["Wait", "for", "what?", "What", "are", "you", "doing?"];
        let mut actions = [
            Action::Keep,
            Action::Keep,
            r,
            Action::Keep,
            Action::Keep,
            Action::Keep,
            Action::Keep,
        ];
        enforce(
            &words,
            &mut actions,
            &[false; 7],
            &ProtectedTerms::default(),
        );
        assert_eq!(actions[2], Action::Keep);

        // Multi-word exact repeat across `?` still collapses cleanly.
        let words = ["Let's", "check", "this?", "check", "this", "today"];
        let mut actions = [Action::Keep, r, r, Action::Keep, Action::Keep, Action::Keep];
        enforce(
            &words,
            &mut actions,
            &[false; 6],
            &ProtectedTerms::default(),
        );
        assert!(actions[1].is_delete() && actions[2].is_delete());

        // Sentence-final pure filler ("Ship it, uh.") still deletes so its period migrates.
        let words = ["Ship", "it,", "uh."];
        let mut actions = [Action::Keep, Action::Keep, f];
        enforce(
            &words,
            &mut actions,
            &[false; 3],
            &ProtectedTerms::default(),
        );
        assert!(actions[2].is_delete());
    }

    #[test]
    fn paired_corrections_require_matching_protected_replacements_and_veto_clause_final_actually() {
        let c = Action::DeleteCorrection;

        // Digits cannot be swallowed by an exclamatory cue without a numeric replacement.
        let words = ["Unexpected", "404s", "oh", "no", "check", "the", "logs"];
        let mut actions = [
            Action::Keep,
            c,
            c,
            c,
            Action::Keep,
            Action::Keep,
            Action::Keep,
        ];
        let paired = [false, true, true, true, false, false, false];
        enforce(&words, &mut actions, &paired, &ProtectedTerms::default());
        assert_eq!(actions, [Action::Keep; 7]);

        // List-triage "no" verdicts are protected unless paired with an explicit repair cue.
        let words = [
            "weekly", "digest", "no,", "product", "news.", "No,", "archive", "all",
        ];
        let mut actions = [
            Action::Keep,
            c,
            c,
            Action::Keep,
            c,
            c,
            Action::Keep,
            Action::Keep,
        ];
        let paired = [false, true, true, false, true, true, false, false];
        enforce(&words, &mut actions, &paired, &ProtectedTerms::default());
        assert_eq!(actions, [Action::Keep; 8]);

        // Explicit multi-word "no wait" repair cue still deletes cleanly.
        let words = ["Send", "it", "Tuesday,", "no", "wait,", "Wednesday."];
        let mut actions = [Action::Keep, Action::Keep, c, c, c, Action::Keep];
        let paired = [false, false, true, true, true, false];
        enforce(&words, &mut actions, &paired, &ProtectedTerms::default());
        assert!(actions[2..5].iter().copied().all(Action::is_delete));

        // Spoken number replacement ("15, no wait, fifty") also satisfies numeric protection.
        let words = ["15,", "no", "wait,", "fifty"];
        let mut actions = [c, c, c, Action::Keep];
        enforce(
            &words,
            &mut actions,
            &[true, true, true, false],
            &ProtectedTerms::default(),
        );
        assert!(actions[0..3].iter().copied().all(Action::is_delete));

        // Code/vocabulary tokens stay protected when no matching replacement follows,
        // and clause-final `[X, "actually."]` is always vetoed.
        let terms = ProtectedTerms::new(["kubectl", "ServiceMesh"]);
        let words = ["replace", "ServiceMesh", "actually.", "So", "let's", "plan"];
        let mut actions = [Action::Keep, c, c, Action::Keep, Action::Keep, Action::Keep];
        let paired = [false, true, true, false, false, false];
        enforce(&words, &mut actions, &paired, &terms);
        assert_eq!(actions, [Action::Keep; 6]);

        let words = ["run", "kubectl", "wait,", "why", "did", "it", "fail"];
        let mut actions = [
            Action::Keep,
            c,
            c,
            Action::Keep,
            Action::Keep,
            Action::Keep,
            Action::Keep,
        ];
        let paired = [false, true, true, false, false, false, false];
        enforce(&words, &mut actions, &paired, &terms);
        assert_eq!(actions, [Action::Keep; 7]);

        // Mid-clause `[Tuesday, actually,] Wednesday` still repairs cleanly.
        let words = ["meet", "Tuesday,", "actually,", "Wednesday"];
        let mut actions = [Action::Keep, c, c, Action::Keep];
        let paired = [false, true, true, false];
        enforce(&words, &mut actions, &paired, &ProtectedTerms::default());
        assert!(actions[1].is_delete() && actions[2].is_delete());
    }

    #[test]
    fn context_vetoes_preserve_grammatical_like_la_la_and_clause_boundary_pronouns() {
        let f = Action::DeleteFiller;
        let r = Action::DeleteRestart;

        for (text, idx, should_keep) in [
            ("I do like the layout", 2, true),
            ("I kind of do like being able to test", 4, true),
            ("she does like that option", 2, true),
            ("we didn't like our draft", 2, true),
            ("the clip you actually like it starts fast", 4, true),
            ("I really like working on this", 2, true),
            ("I don't like know yet", 2, false),
            ("let's do like a quick pass", 2, false),
            ("it's actually like the same", 2, false),
            ("it was really like a mess", 3, false),
        ] {
            let deleted = enforced(text, &[(idx, f)]);
            assert_eq!(!deleted[idx], should_keep, "{text}");
        }

        // Idiomatic "la la land" never collapses to "la land".
        assert_eq!(enforced("living in la la land", &[(2, r)]), [false; 5]);

        // Comma-separated `[object, subject]` clause boundaries stay intact, while
        // genuine subject/complementizer stutters still collapse.
        for (text, idx, should_keep) in [
            ("Archive all that, that sounds good", 2, true),
            ("Drop it, it really works well", 1, true),
            ("Click on it, it opens fast", 2, true),
            ("It, it really works well", 0, false),
            ("because it, it works well", 1, false),
            ("In that, that case we wait", 1, false),
            ("I think that, that we should wait", 2, false),
        ] {
            let deleted = enforced(text, &[(idx, r)]);
            assert_eq!(!deleted[idx], should_keep, "{text}");
        }
    }

    #[test]
    fn leading_fillers_unmerge_from_restarts_and_stacked_negation_stutters_and_backchannels_delete()
    {
        let f = Action::DeleteFiller;
        let r = Action::DeleteRestart;
        let terms = ProtectedTerms::new(["should", "ServiceMesh"]);

        // "should" is in screen terms, yet "Like," unmerges and "should" matches its repeat.
        let words = ["Like,", "should", "should", "we", "ship"];
        let mut actions = [f, r, Action::Keep, Action::Keep, Action::Keep];
        enforce(&words, &mut actions, &[false; 5], &terms);
        assert!(actions[0].is_delete() && actions[1].is_delete());

        // Even when the restart token is genuinely protected and unrepeated, the leading filler still deletes.
        let words = ["Like,", "ServiceMesh", "works"];
        let mut actions = [f, r, Action::Keep];
        enforce(&words, &mut actions, &[false; 3], &terms);
        assert_eq!(actions, [f, Action::Keep, Action::Keep]);

        // Stacked stutter with negation (`["I,", "I", "don't,"]` before `"I don't"`) deletes all three.
        let words = ["but", "I,", "I", "don't,", "I", "don't", "entirely", "know"];
        let mut actions = [
            Action::Keep,
            r,
            r,
            r,
            Action::Keep,
            Action::Keep,
            Action::Keep,
            Action::Keep,
        ];
        enforce(
            &words,
            &mut actions,
            &[false; 8],
            &ProtectedTerms::default(),
        );
        assert!(actions[1..4].iter().copied().all(Action::is_delete));

        // Closed-set hyphenated vocal fillers delete, while real hyphenated compounds stay protected.
        let words = ["Uh-huh,", "mm-hmm,", "uh-uh,", "ship", "now"];
        let mut actions = [f, f, f, Action::Keep, Action::Keep];
        enforce(
            &words,
            &mut actions,
            &[false; 5],
            &ProtectedTerms::default(),
        );
        assert_eq!(actions, [f, f, f, Action::Keep, Action::Keep]);

        let words = ["send", "follow-up", "notes"];
        let mut actions = [Action::Keep, f, Action::Keep];
        enforce(
            &words,
            &mut actions,
            &[false; 3],
            &ProtectedTerms::default(),
        );
        assert_eq!(actions, [Action::Keep; 3]);
    }
}
