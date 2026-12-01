//! Selective confidence-gated punctuation rescue for Cleanup v2 (`render_v22`).
//!
//! While `Decode::apply_case_punct` stays `false` globally so the recogniser's
//! existing punctuation, capitalization, URLs, code tokens, and short chat
//! replies are never clobbered, Parakeet frequently emits long multi-clause
//! run-ons and `5+`-word prose clauses with zero `.?!` marks. This pass
//! selectively rescues high-confidence `punct_after` predictions under strict
//! syntactic and context guards.

use std::sync::LazyLock;

use regex::Regex;

use super::decode::{CONTRACTED_SUBJ_AUX, Punct, Tag};
use super::itn::norm;
use super::render::{PATH_LIKE, capitalize_first_letter, ends_sentence};
use crate::app_settings::DictationStyle;

static DOTTED_WORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\w\.\w").expect("a fixed pattern compiles"));
static CAMEL_IDENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[a-z][A-Z]").expect("a fixed pattern compiles"));
static CLI_FLAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^-(?:[a-zA-Z]{1,4}|-[a-zA-Z0-9][a-zA-Z0-9-]*)$").expect("a fixed pattern compiles")
});

const RUNON_RESCUE_MIN_WORDS: usize = 8;
const COMMA_RESCUE_MIN_WORDS: usize = 10;
const RUNON_RESCUE_MIN_PROB_BPS: u16 = 6_800;
const COMMA_RESCUE_MIN_PROB_BPS: u16 = 7_500;
const FINAL_RESCUE_MIN_PROB_BPS: u16 = 5_500;
const FINAL_EXCLAMATION_MIN_BPS: u16 = 7_000;

const RESCUE_ABBREVS_A: &[&str] = &[
    "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "approx", "dept", "inc", "ltd",
];
const RESCUE_ABBREVS_B: &[&str] = &[
    "corp", "fig", "figs", "vol", "vols", "eg", "ie", "cf", "al", "ext", "nos", "sec", "ch", "pt",
    "ed", "rev", "est",
];
const PROSE_BRANDS_A: &[&str] = &[
    "macos", "ios", "ipados", "watchos", "tvos", "visionos", "iphone", "ipad", "macbook", "imac",
    "airpods", "github", "gitlab",
];
const PROSE_BRANDS_B: &[&str] = &[
    "youtube",
    "linkedin",
    "whatsapp",
    "wechat",
    "tiktok",
    "openai",
    "opencode",
    "javascript",
    "typescript",
    "postgresql",
    "graphql",
    "pytorch",
    "coreml",
];
const CLI_STARTERS_A: &[&str] = &[
    "git", "cargo", "npm", "pnpm", "bun", "bunx", "yarn", "npx", "kubectl", "docker", "podman",
    "brew", "apt", "sudo", "ssh", "scp", "rsync", "curl", "wget", "gh",
];
const CLI_STARTERS_B: &[&str] = &[
    "cd",
    "ls",
    "mkdir",
    "rm",
    "cp",
    "mv",
    "cat",
    "rg",
    "grep",
    "chmod",
    "chown",
    "export",
    "python",
    "python3",
    "pip",
    "uv",
    "pytest",
    "rustc",
    "rustup",
    "nix",
    "cmake",
    "tmux",
    "systemctl",
    "journalctl",
];
const DETERMINERS: &[&str] = &[
    "the", "a", "an", "my", "our", "your", "his", "its", "their", "every", "each", "either",
    "neither", "some", "any", "this", "that", "these", "those",
];
const PRENOMINAL_MODIFIERS_A: &[&str] = &[
    "new", "old", "same", "other", "another", "next", "last", "first", "second", "third", "main",
    "whole", "entire", "current",
];
const PRENOMINAL_MODIFIERS_B: &[&str] = &[
    "latest", "final", "big", "small", "full", "single", "only", "own", "right", "wrong", "good",
    "bad", "best", "worst",
];
const END_BLOCKED_FINAL_WORDS: &[&str] = &[
    "the", "a", "an", "my", "our", "your", "his", "its", "their", "every", "and", "or", "but",
    "nor", "yet", "because", "although", "though", "unless", "whether", "while", "whereas", "if",
    "when", "whenever", "where", "wherever", "i", "we", "he", "she", "they", "let's",
];
const PREPOSITIONS_A: &[&str] = &[
    "in", "on", "at", "to", "for", "with", "of", "from", "by", "into", "onto", "upon", "within",
    "without", "through", "during", "between", "among",
];
const PREPOSITIONS_B: &[&str] = &[
    "against", "toward", "towards", "under", "over", "above", "below", "across", "behind",
    "beyond", "around", "about", "after", "before", "since", "until", "via", "per",
];
const AUXILIARIES: &[&str] = &[
    "am", "is", "are", "was", "were", "be", "been", "being", "have", "has", "had", "do", "does",
    "did", "will", "would", "shall", "should", "can", "could", "may", "might", "must", "cannot",
];
const COMPLEMENT_VERBS: &[&str] = &[
    "think", "thought", "believe", "hope", "guess", "suppose", "assume", "said", "says", "say",
    "told", "asked", "wrote", "her", "no", "so", "than", "that", "which", "who", "whom", "whose",
    "as",
];
const DEPENDENT_NEXT_WORDS: &[&str] = &[
    "because", "although", "though", "unless", "until", "whether", "while", "whereas", "than",
    "which", "whom", "whose", "as", "and", "or", "but", "yet", "nor", "for",
];
const INVERTED_AUX: &[&str] = &[
    "do",
    "does",
    "did",
    "is",
    "are",
    "was",
    "were",
    "can",
    "could",
    "will",
    "would",
    "should",
    "have",
    "has",
    "had",
    "don't",
    "doesn't",
    "didn't",
    "can't",
    "couldn't",
    "won't",
    "shouldn't",
    "isn't",
    "aren't",
];
const INTRO_SUBORDINATORS: &[&str] = &[
    "if", "when", "whenever", "while", "although", "though", "because", "since", "unless", "once",
    "whereas", "whether", "after", "before", "until", "as",
];
const DISCOURSE_PIVOTS: &[&str] = &[
    "so",
    "then",
    "but",
    "yet",
    "however",
    "otherwise",
    "instead",
    "meanwhile",
];
const CLAUSE_RESET_SUBJECTS: &[&str] = &[
    "i",
    "we",
    "he",
    "she",
    "they",
    "it",
    "let's",
    "nobody",
    "everyone",
    "everything",
];
const FINITE_VERBS_A: &[&str] = &[
    "check", "checked", "checks", "review", "reviewed", "ship", "shipped", "merge", "merged",
    "update", "updated", "fix", "fixed", "run", "ran", "pass", "passed", "fail", "failed", "work",
    "worked", "works", "look", "looked", "looks", "sound", "sounds", "seem", "seems",
];
const FINITE_VERBS_B: &[&str] = &[
    "need", "needs", "needed", "want", "wants", "wanted", "try", "tried", "think", "thought",
    "know", "knew", "see", "saw", "get", "got", "make", "made", "take", "took", "go", "went",
    "come", "came", "send", "sent", "call", "called", "ask", "asked", "tell", "told", "say",
    "said",
];
const FINITE_VERBS_C: &[&str] = &[
    "keep", "kept", "leave", "left", "put", "set", "add", "added", "move", "moved", "push",
    "pushed", "pull", "pulled", "open", "opened", "close", "closed", "start", "started", "stop",
    "stopped", "finish", "finished", "wait", "waited", "test", "tested", "build", "built",
];
const FINITE_VERBS_D: &[&str] = &[
    "deploy",
    "deployed",
    "change",
    "changed",
    "switch",
    "switched",
    "read",
    "write",
    "wrote",
    "find",
    "found",
    "give",
    "gave",
    "help",
    "helped",
    "use",
    "used",
    "uses",
    "hold",
    "held",
    "roll",
    "rolled",
    "crash",
    "crashed",
    "recover",
    "recovered",
    "stay",
    "stayed",
    "paste",
    "pastes",
    "pasted",
    "confirm",
    "confirmed",
];

/// Metadata recorded per rendered token for post-ITN punctuation rescue.
#[derive(Clone, Copy, Debug)]
pub(super) struct WordPunctMeta {
    pub(super) tag: Tag,
    pub(super) non_prose_span: bool,
}

fn clean_norm(word: &str) -> String {
    norm(word).replace('\u{2019}', "'")
}

fn is_abbrev(word: &str) -> bool {
    RESCUE_ABBREVS_A.contains(&word) || RESCUE_ABBREVS_B.contains(&word)
}

fn is_prose_brand(word: &str) -> bool {
    PROSE_BRANDS_A.contains(&word) || PROSE_BRANDS_B.contains(&word)
}

fn is_cli_starter(word: &str) -> bool {
    CLI_STARTERS_A.contains(&word) || CLI_STARTERS_B.contains(&word)
}

fn is_prenominal_modifier(word: &str) -> bool {
    PRENOMINAL_MODIFIERS_A.contains(&word) || PRENOMINAL_MODIFIERS_B.contains(&word)
}

fn is_mid_blocked_tail(word: &str) -> bool {
    DETERMINERS.contains(&word)
        || END_BLOCKED_FINAL_WORDS.contains(&word)
        || PREPOSITIONS_A.contains(&word)
        || PREPOSITIONS_B.contains(&word)
        || AUXILIARIES.contains(&word)
        || COMPLEMENT_VERBS.contains(&word)
}

fn is_finite_verb_word(word: &str) -> bool {
    AUXILIARIES.contains(&word)
        || FINITE_VERBS_A.contains(&word)
        || FINITE_VERBS_B.contains(&word)
        || FINITE_VERBS_C.contains(&word)
        || FINITE_VERBS_D.contains(&word)
}

fn is_code_or_cli_line(out: &[String]) -> bool {
    if out.is_empty() {
        return true;
    }
    if out.iter().any(|word| {
        word.contains('`')
            || CLI_FLAG.is_match(word)
            || matches!(
                word.as_str(),
                "=>" | "->" | "::" | "==" | "!=" | "<=" | ">=" | "&&" | "||" | "{" | "}"
            )
    }) {
        return true;
    }
    let first = clean_norm(&out[0]);
    is_cli_starter(&first)
        && (out.len() <= 8
            || out
                .iter()
                .skip(1)
                .any(|w| w.contains(['/', '-', '_', '.', ':']) || CAMEL_IDENT.is_match(w)))
}

fn is_list_item_line(out: &[String]) -> bool {
    let Some(first) = out.first().map(String::as_str) else {
        return false;
    };
    if matches!(first, "-" | "*" | "+" | "•") {
        return true;
    }
    first
        .strip_suffix('.')
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|ch| ch.is_ascii_digit()))
}

fn is_word_rescue_eligible(word: &str, is_utterance_end: bool) -> bool {
    if word.is_empty() || ends_sentence(word) || word.ends_with('\n') {
        return false;
    }
    if !word.chars().next_back().is_some_and(char::is_alphanumeric) {
        return false;
    }
    if word.contains(['@', '/', '\\', ':', '_', '`', '#', '=']) || DOTTED_WORD.is_match(word) {
        return false;
    }
    let lowered = clean_norm(word);
    if lowered.is_empty() || is_abbrev(&lowered) || (!is_utterance_end && lowered == "no") {
        return false;
    }
    !CAMEL_IDENT.is_match(word) || is_prose_brand(&lowered)
}

fn clause_has_finite_verb(clause: &[String]) -> bool {
    clause.iter().any(|word| {
        let w = clean_norm(word);
        is_finite_verb_word(&w)
            || CONTRACTED_SUBJ_AUX.contains(&w.as_str())
            || w.ends_with("n't")
            || (w.len() >= 5 && w.chars().all(char::is_alphabetic) && w.ends_with("ed"))
    })
}

fn clause_opens_with_subordinator(clause: &[String]) -> bool {
    clause
        .first()
        .is_some_and(|first| INTRO_SUBORDINATORS.contains(&clean_norm(first).as_str()))
}

fn is_clause_reset_starter(out: &[String], next_idx: usize) -> bool {
    let Some(w1) = out.get(next_idx).map(|w| clean_norm(w)) else {
        return false;
    };
    if CONTRACTED_SUBJ_AUX.contains(&w1.as_str()) || w1 == "let's" {
        return true;
    }
    let w2 = out
        .get(next_idx + 1)
        .map(|w| clean_norm(w))
        .unwrap_or_default();
    (CLAUSE_RESET_SUBJECTS.contains(&w1.as_str()) && is_finite_verb_word(&w2))
        || is_inverted_question_start(&w1, &w2)
}

fn is_inverted_question_start(w1: &str, w2: &str) -> bool {
    INVERTED_AUX.contains(&w1)
        && matches!(
            w2,
            "i" | "we"
                | "you"
                | "he"
                | "she"
                | "they"
                | "it"
                | "there"
                | "anyone"
                | "anybody"
                | "someone"
                | "somebody"
                | "everyone"
                | "everybody"
                | "nobody"
        )
}

fn is_uncoordinated_independent_clause(out: &[String], next_idx: usize) -> bool {
    let Some(w1) = out.get(next_idx).map(|w| clean_norm(w)) else {
        return false;
    };
    if CONTRACTED_SUBJ_AUX.contains(&w1.as_str()) || w1 == "let's" {
        return true;
    }
    let w2 = out
        .get(next_idx + 1)
        .map(|w| clean_norm(w))
        .unwrap_or_default();
    (CLAUSE_RESET_SUBJECTS.contains(&w1.as_str())
        && (is_finite_verb_word(&w2) || w2.ends_with("n't") || w2.ends_with("ed")))
        || is_inverted_question_start(&w1, &w2)
}

fn is_dependent_tail_start(out: &[String], next_idx: usize) -> bool {
    let w1 = clean_norm(&out[next_idx]);
    if DEPENDENT_NEXT_WORDS.contains(&w1.as_str()) {
        return true;
    }
    let w2 = out
        .get(next_idx + 1)
        .map(|w| clean_norm(w))
        .unwrap_or_default();
    if w1 == "that"
        && !matches!(
            w2.as_str(),
            "is" | "was"
                | "will"
                | "would"
                | "should"
                | "can"
                | "could"
                | "makes"
                | "sounds"
                | "looks"
                | "seems"
                | "works"
        )
    {
        return true;
    }
    matches!(
        w1.as_str(),
        "who" | "where" | "when" | "whenever" | "wherever"
    ) && !INVERTED_AUX.contains(&w2.as_str())
}

fn is_mid_terminal_eligible(
    out: &[String],
    meta: &[WordPunctMeta],
    clause_start: usize,
    index: usize,
) -> bool {
    if meta[index].non_prose_span || !is_word_rescue_eligible(&out[index], false) {
        return false;
    }
    let w = clean_norm(&out[index]);
    if is_mid_blocked_tail(&w) || CONTRACTED_SUBJ_AUX.contains(&w.as_str()) || w.ends_with("n't") {
        return false;
    }
    if index > clause_start
        && DETERMINERS.contains(&clean_norm(&out[index - 1]).as_str())
        && is_prenominal_modifier(&w)
        && !is_clause_reset_starter(out, index + 1)
    {
        return false;
    }
    if is_dependent_tail_start(out, index + 1) {
        return false;
    }
    let clause = &out[clause_start..=index];
    !(clause.len() <= 12 && clause_opens_with_subordinator(clause))
}

fn is_mid_comma_eligible(
    out: &[String],
    meta: &[WordPunctMeta],
    clause_start: usize,
    index: usize,
    run_end: usize,
) -> bool {
    if meta[index].non_prose_span || !is_word_rescue_eligible(&out[index], false) {
        return false;
    }
    let w = clean_norm(&out[index]);
    if is_mid_blocked_tail(&w) || CONTRACTED_SUBJ_AUX.contains(&w.as_str()) {
        return false;
    }
    let tag = meta[index].tag;
    let comma_bps = tag.effective_comma_bps();
    let next1 = clean_norm(&out[index + 1]);
    if comma_bps >= COMMA_RESCUE_MIN_PROB_BPS
        && (DISCOURSE_PIVOTS.contains(&next1.as_str())
            || (matches!(next1.as_str(), "and" | "or")
                && index + 2 < run_end
                && is_clause_reset_starter(out, index + 2)))
    {
        return true;
    }
    let clause = &out[clause_start..=index];
    (3..=12).contains(&clause.len())
        && clause_opens_with_subordinator(clause)
        && clause_has_finite_verb(clause)
        && (comma_bps >= COMMA_RESCUE_MIN_PROB_BPS || tag.boundary_prob_bps() >= 8_000)
        && (DETERMINERS.contains(&next1.as_str())
            || CLAUSE_RESET_SUBJECTS.contains(&next1.as_str())
            || CONTRACTED_SUBJ_AUX.contains(&next1.as_str())
            || next1 == "please"
            || next1 == "there")
}

fn clause_is_interrogative(clause: &[String]) -> bool {
    let lead_idx =
        usize::from(clause.first().is_some_and(|w| {
            matches!(clean_norm(w).as_str(), "and" | "but" | "so" | "then" | "or")
        }));
    if let Some(first) = clause.get(lead_idx).map(|w| clean_norm(w))
        && (INVERTED_AUX.contains(&first.as_str())
            || matches!(
                first.as_str(),
                "what" | "when" | "where" | "who" | "whom" | "whose" | "why" | "how" | "which"
            ))
    {
        return true;
    }
    if let Some(last) = clause.last().map(|w| clean_norm(w)) {
        if matches!(last.as_str(), "right" | "okay" | "ok" | "huh") {
            return true;
        }
        if clause.len() >= 2 {
            let prev = clean_norm(&clause[clause.len() - 2]);
            if INVERTED_AUX.contains(&prev.as_str())
                && matches!(
                    last.as_str(),
                    "i" | "we" | "you" | "he" | "she" | "they" | "it" | "there"
                )
            {
                return true;
            }
        }
    }
    false
}

fn terminal_mark(punct: Punct) -> Option<char> {
    match punct {
        Punct::Period => Some('.'),
        Punct::Question => Some('?'),
        Punct::Exclamation => Some('!'),
        _ => None,
    }
}

/// Selectively rescues high-confidence mid-sentence (`.?!,`) and utterance-final
/// (`.?!`) punctuation on unpunctuated runs while preserving existing ASR
/// punctuation, URLs/paths/code/CLI commands, and short casual replies.
pub(super) fn rescue_punctuation(
    out: &mut [String],
    meta: &[WordPunctMeta],
    style: Option<DictationStyle>,
) {
    debug_assert_eq!(out.len(), meta.len());
    let len = out.len();
    if len == 0 || is_code_or_cli_line(out) {
        return;
    }
    let is_list_item = is_list_item_line(out);
    let start_after_marker = usize::from(is_list_item);
    let mut rescued_or_had_sentence = out[start_after_marker..]
        .iter()
        .any(|word| ends_sentence(word) || word.ends_with('\n'));

    let mut cursor = 0;
    while cursor < len {
        while cursor < len && (ends_sentence(&out[cursor]) || out[cursor].ends_with('\n')) {
            cursor += 1;
        }
        let run_start = cursor;
        while cursor < len && !ends_sentence(&out[cursor]) && !out[cursor].ends_with('\n') {
            cursor += 1;
        }
        let run_end = cursor;
        if run_start >= run_end {
            continue;
        }
        let run_len = run_end - run_start;
        let is_final_run = run_end == len;
        let mut clause_start = run_start;
        let mut rescued_question_in_run = false;

        if run_len >= RUNON_RESCUE_MIN_WORDS {
            for index in run_start..run_end.saturating_sub(1) {
                let left_len = index + 1 - clause_start;
                let right_len = run_end - (index + 1);
                if left_len < 2 || right_len < 2 {
                    continue;
                }
                let tag = meta[index].tag;
                if is_mid_terminal_eligible(out, meta, clause_start, index) {
                    let (_, term_bps) = tag.effective_terminal();
                    let bound_bps = tag.boundary_prob_bps();
                    let chosen = if let Some(mark) = terminal_mark(tag.punct)
                        && (term_bps >= RUNON_RESCUE_MIN_PROB_BPS
                            || (term_bps >= 4_800
                                && bound_bps >= 8_000
                                && left_len >= 4
                                && clause_has_finite_verb(&out[clause_start..=index])
                                && is_clause_reset_starter(out, index + 1)))
                    {
                        Some(mark)
                    } else if tag.punct == Punct::Comma
                        && bound_bps >= 9_200
                        && left_len >= 4
                        && clause_has_finite_verb(&out[clause_start..=index])
                        && is_uncoordinated_independent_clause(out, index + 1)
                    {
                        Some('.')
                    } else {
                        None
                    };
                    if let Some(mark) = chosen {
                        out[index].push(mark);
                        if let Some(next) = out.get_mut(index + 1)
                            && !next.is_empty()
                            && !PATH_LIKE.is_match(next)
                        {
                            *next = capitalize_first_letter(next);
                        }
                        if mark == '?' {
                            rescued_question_in_run = true;
                        }
                        clause_start = index + 1;
                        rescued_or_had_sentence = true;
                        continue;
                    }
                }
                if run_len >= COMMA_RESCUE_MIN_WORDS
                    && is_mid_comma_eligible(out, meta, clause_start, index, run_end)
                {
                    out[index].push(',');
                }
            }
        }

        if is_final_run {
            let last_idx = run_end - 1;
            let clause_len = run_end - clause_start;
            if !rescued_or_had_sentence && len <= 4 {
                continue;
            }
            let complete_clause = (rescued_or_had_sentence && clause_len >= 4)
                || (!rescued_or_had_sentence
                    && len >= 5
                    && (clause_has_finite_verb(&out[clause_start..run_end]) || len >= 8));
            if !complete_clause
                || meta[last_idx].non_prose_span
                || !is_word_rescue_eligible(&out[last_idx], true)
            {
                continue;
            }
            let last_norm = clean_norm(&out[last_idx]);
            if END_BLOCKED_FINAL_WORDS.contains(&last_norm.as_str())
                || CONTRACTED_SUBJ_AUX.contains(&last_norm.as_str())
            {
                continue;
            }
            let tag = meta[last_idx].tag;
            let (term_punct, term_bps) = tag.effective_terminal();
            let allow_final_question =
                !rescued_question_in_run || clause_is_interrogative(&out[clause_start..run_end]);
            let mark = if allow_final_question
                && tag.punct == Punct::Question
                && term_bps >= FINAL_RESCUE_MIN_PROB_BPS
            {
                Some('?')
            } else if tag.punct == Punct::Exclamation
                && tag.punct_prob_bps >= FINAL_EXCLAMATION_MIN_BPS
            {
                Some('!')
            } else if allow_final_question
                && term_punct == Punct::Question
                && term_bps >= RUNON_RESCUE_MIN_PROB_BPS
            {
                Some('?')
            } else if term_bps >= FINAL_RESCUE_MIN_PROB_BPS {
                Some('.')
            } else {
                None
            };
            let Some(mark) = mark else {
                continue;
            };
            let suppress_period = mark == '.'
                && !rescued_or_had_sentence
                && ((style == Some(DictationStyle::Casual) && len <= 6)
                    || (is_list_item && len < 8));
            if !suppress_period {
                out[last_idx].push(mark);
            }
        }
    }
}
