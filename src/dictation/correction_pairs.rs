//! Bounded local confusion-pair store for Labs › Learn from corrections.
//!
//! Each post-paste replacement hunk inside a watched dictation records only
//! the short `(term, misheard)` token pair in `correction-pairs.json` (owner-
//! only `0600`, capped at 512 entries, zero full sentences ever persisted).
//! Once the exact same pair is corrected `>= 2` times and passes stopword and
//! phonetic/length plausibility guards, `misheard` is promoted into `term`'s
//! `sounds_like` list.

use std::io::Read as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::dictation::correction_terms::ConfusionCandidate;
use crate::dictation::short_terms::{
    edit_distance, is_short_english_stopword, phonetic_skeleton, vocabulary_letters,
};
use crate::dictation::vocabulary::{MAX_TERM_CHARS, clean, same};

pub(crate) const MAX_STORED_PAIRS: usize = 512;
pub(crate) const PROMOTION_THRESHOLD: u32 = 2;
const PAIRS_READ_LIMIT: u64 = 1024 * 1024;

/// Common 5+ letter English prose words that must never become unconditional
/// `sounds_like` replacements on their own. Kept sorted.
const LONGER_PROSE_STOPWORDS: &[&str] = &[
    "about",
    "above",
    "across",
    "actually",
    "after",
    "again",
    "against",
    "almost",
    "along",
    "already",
    "always",
    "among",
    "another",
    "around",
    "because",
    "before",
    "behind",
    "being",
    "below",
    "between",
    "both",
    "bring",
    "build",
    "change",
    "check",
    "clear",
    "close",
    "could",
    "course",
    "doing",
    "during",
    "early",
    "either",
    "enough",
    "every",
    "first",
    "found",
    "going",
    "great",
    "group",
    "hello",
    "house",
    "however",
    "human",
    "large",
    "later",
    "learn",
    "leave",
    "light",
    "little",
    "local",
    "might",
    "money",
    "month",
    "morning",
    "never",
    "night",
    "nothing",
    "number",
    "often",
    "order",
    "other",
    "paper",
    "party",
    "people",
    "person",
    "place",
    "plant",
    "please",
    "point",
    "power",
    "quite",
    "ready",
    "really",
    "right",
    "round",
    "second",
    "several",
    "shall",
    "short",
    "should",
    "since",
    "small",
    "something",
    "sound",
    "spell",
    "start",
    "state",
    "still",
    "story",
    "study",
    "table",
    "thank",
    "thanks",
    "their",
    "there",
    "these",
    "thing",
    "things",
    "think",
    "third",
    "those",
    "though",
    "three",
    "through",
    "today",
    "together",
    "tomorrow",
    "under",
    "until",
    "using",
    "water",
    "where",
    "which",
    "while",
    "whole",
    "without",
    "woman",
    "women",
    "world",
    "would",
    "write",
    "wrong",
    "years",
    "yesterday",
    "young",
];

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct StoredConfusionPair {
    pub term: String,
    pub misheard: String,
    pub count: u32,
    pub updated_seq: u64,
}

const CLOSED_FUNCTION_WORDS: &[&str] = &[
    "a", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be", "been", "both", "but",
    "by", "can", "could", "did", "do", "does", "each", "either", "for", "from", "had", "has",
    "have", "he", "her", "here", "him", "his", "how", "i", "if", "in", "into", "is", "it", "its",
    "just", "may", "me", "might", "must", "my", "no", "nor", "not", "now", "of", "off", "on",
    "once", "one", "only", "onto", "or", "our", "out", "over", "she", "should", "so", "some",
    "such", "than", "that", "the", "their", "them", "then", "there", "these", "they", "this",
    "those", "through", "to", "too", "under", "until", "up", "upon", "us", "very", "was", "we",
    "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will", "with",
    "without", "would", "yet", "you", "your",
];

fn is_closed_function_word(word: &str) -> bool {
    let lower = word.trim().to_ascii_lowercase();
    CLOSED_FUNCTION_WORDS.binary_search(&lower.as_str()).is_ok()
}

pub(crate) fn is_confusion_stopword(word: &str) -> bool {
    if is_short_english_stopword(word) {
        return true;
    }
    let lower = word.trim().to_ascii_lowercase();
    if LONGER_PROSE_STOPWORDS
        .binary_search(&lower.as_str())
        .is_ok()
    {
        return true;
    }
    let letters = vocabulary_letters(word);
    LONGER_PROSE_STOPWORDS
        .binary_search(&letters.as_str())
        .is_ok()
}

/// Whether `(term, misheard)` is safe and phonetically/length-plausible to
/// count toward automatic `sounds_like` promotion.
pub(crate) fn is_safe_confusion_pair(term: &str, misheard: &str) -> bool {
    let term = clean(term);
    let misheard = clean(misheard);
    if term.is_empty()
        || misheard.is_empty()
        || same(&term, &misheard)
        || term.chars().count() > MAX_TERM_CHARS
        || misheard.chars().count() > MAX_TERM_CHARS
        || term.contains(['@', '/', '\\', ':'])
        || misheard.contains(['@', '/', '\\', ':'])
    {
        return false;
    }

    let term_words: Vec<&str> = term.split_whitespace().collect();
    let misheard_words: Vec<&str> = misheard.split_whitespace().collect();
    if !(1..=3).contains(&term_words.len()) || !(1..=4).contains(&misheard_words.len()) {
        return false;
    }
    if misheard_words.len() == 1 && is_confusion_stopword(misheard_words[0]) {
        return false;
    }
    if misheard_words
        .iter()
        .all(|word| is_closed_function_word(word))
    {
        return false;
    }

    let term_letters = vocabulary_letters(&term);
    let mis_letters = vocabulary_letters(&misheard);
    let term_len = term_letters.chars().count();
    let mis_len = mis_letters.chars().count();
    if term_len < 2
        || mis_len < 3
        || !misheard.chars().any(char::is_alphabetic)
        || mis_len * 2 < term_len
        || mis_len > term_len * 3 + 2
    {
        return false;
    }

    let term_skel = phonetic_skeleton(&term_letters);
    let mis_skel = phonetic_skeleton(&mis_letters);
    let max_skel = term_skel.chars().count().max(mis_skel.chars().count());
    let max_let = term_len.max(mis_len);
    let skel_ok = !term_skel.is_empty()
        && !mis_skel.is_empty()
        && edit_distance(&term_skel, &mis_skel) <= (max_skel / 2).max(1);
    let letters_ok = edit_distance(&term_letters, &mis_letters) <= (max_let / 3).max(1);
    skel_ok || letters_ok
}

/// Records one corrected paste's `candidates` into `store`, deduplicating per
/// paste so one paste adds at most 1 hit, capping `store` at
/// `MAX_STORED_PAIRS`, and returning pairs that have now reached
/// `PROMOTION_THRESHOLD` (`>= 2`).
pub(crate) fn record_pairs(
    store: &mut Vec<StoredConfusionPair>,
    candidates: &[ConfusionCandidate],
) -> (Vec<ConfusionCandidate>, bool) {
    let mut seen_in_paste: Vec<ConfusionCandidate> = Vec::new();
    let mut promoted = Vec::new();
    let mut next_seq = store
        .iter()
        .map(|entry| entry.updated_seq)
        .max()
        .unwrap_or(0);
    let mut dirty = false;

    for candidate in candidates {
        let term = clean(&candidate.term);
        let misheard = clean(&candidate.misheard);
        if !is_safe_confusion_pair(&term, &misheard) {
            continue;
        }
        if seen_in_paste
            .iter()
            .any(|prior| same(&prior.term, &term) && same(&prior.misheard, &misheard))
        {
            continue;
        }
        seen_in_paste.push(ConfusionCandidate {
            term: term.clone(),
            misheard: misheard.clone(),
        });

        next_seq = next_seq.saturating_add(1);
        let count = if let Some(existing) = store
            .iter_mut()
            .find(|entry| same(&entry.term, &term) && same(&entry.misheard, &misheard))
        {
            existing.term = term.clone();
            existing.misheard = misheard.clone();
            existing.count = existing.count.saturating_add(1);
            existing.updated_seq = next_seq;
            existing.count
        } else {
            store.push(StoredConfusionPair {
                term: term.clone(),
                misheard: misheard.clone(),
                count: 1,
                updated_seq: next_seq,
            });
            1
        };
        dirty = true;

        if count >= PROMOTION_THRESHOLD {
            promoted.push(ConfusionCandidate { term, misheard });
        }
    }

    if store.len() > MAX_STORED_PAIRS {
        store.sort_by(|left, right| {
            right
                .count
                .cmp(&left.count)
                .then(right.updated_seq.cmp(&left.updated_seq))
        });
        store.truncate(MAX_STORED_PAIRS);
        dirty = true;
    }

    (promoted, dirty)
}

pub(crate) fn load_from(path: &Path) -> Vec<StoredConfusionPair> {
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    if file
        .take(PAIRS_READ_LIMIT + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > PAIRS_READ_LIMIT
    {
        return Vec::new();
    }
    let mut pairs: Vec<StoredConfusionPair> = serde_json::from_slice(&bytes).unwrap_or_default();
    pairs.retain(|entry| {
        !entry.term.trim().is_empty()
            && !entry.misheard.trim().is_empty()
            && entry.term.chars().count() <= MAX_TERM_CHARS
            && entry.misheard.chars().count() <= MAX_TERM_CHARS
            && entry.count > 0
    });
    if pairs.len() > MAX_STORED_PAIRS {
        pairs.sort_by(|left, right| {
            right
                .count
                .cmp(&left.count)
                .then(right.updated_seq.cmp(&left.updated_seq))
        });
        pairs.truncate(MAX_STORED_PAIRS);
    }
    pairs
}

pub(crate) fn save_to(path: &Path, pairs: &[StoredConfusionPair]) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        crate::app_paths::create_private_dir(parent)?;
    }
    let capped = &pairs[..pairs.len().min(MAX_STORED_PAIRS)];
    let mut json = serde_json::to_vec_pretty(capped).map_err(std::io::Error::other)?;
    json.push(b'\n');
    crate::durable::write_private(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_stopword_list_is_sorted() {
        for window in LONGER_PROSE_STOPWORDS.windows(2) {
            assert!(window[0] < window[1], "unsorted stopword: {window:?}");
        }
        for window in CLOSED_FUNCTION_WORDS.windows(2) {
            assert!(window[0] < window[1], "unsorted function word: {window:?}");
        }
    }

    #[test]
    fn safety_guards_accept_real_mishearings_and_reject_stopwords_or_unrelated_words() {
        assert!(is_safe_confusion_pair("Raunak", "rowan ak"));
        assert!(is_safe_confusion_pair("Abattoir", "a bat war"));
        assert!(is_safe_confusion_pair("OpenCode", "open coat"));
        assert!(is_safe_confusion_pair("GitHub", "JetHub"));
        assert!(is_safe_confusion_pair("Qdrant", "quadrant"));

        // Stopwords and unrelated replacements must never pass.
        assert!(!is_safe_confusion_pair("Raunak", "the"));
        assert!(!is_safe_confusion_pair("Raunak", "and"));
        assert!(!is_safe_confusion_pair("Raunak", "about"));
        assert!(!is_safe_confusion_pair("Raunak", "in the"));
        assert!(!is_safe_confusion_pair("Raunak", "Bob"));
        assert!(!is_safe_confusion_pair("Raunak", "Alice"));
        assert!(!is_safe_confusion_pair("Raunak", "raunak"));
        assert!(!is_safe_confusion_pair("AI", "hi"));
    }
}
