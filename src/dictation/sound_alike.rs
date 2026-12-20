//! Labs › Sound-alike vocabulary: writes a Vocabulary term where a
//! transcript spelled it another way that sounds the same, for every model,
//! after the model's own biasing and the listed "Misheard as" spellings.
//!
//! Text alone can't hear the audio, so it changes only what a model shows it
//! guessed at:
//!
//! - **Names** (a term of one capitalized word of three or more letters):
//!   a word the model capitalized mid-sentence that is spelled the same once
//!   accents and interchangeable English spellings are evened out ("Zofie" →
//!   "Žofie", "Stacy" → "Stacey", "Catherine's" → "Katherine's"), or, in
//!   English, sounds the same by [`SoundKey`] and is at most two edits away
//!   ("Jeff" → "Geoff", "Versal" → "Vercel"). Not at a sentence's start, and
//!   not right after another capitalized word (a title such as "A Study in
//!   Scarlet"). iOS's `SoundAlikeSpelling`, ported.
//! - **Compounds** (a term of one token with a capital inside it, such as
//!   "OpenCode" or "TypeGPU", or a lowercase one of six or more letters such
//!   as "kubectl"): two or three words in a row that spell it when joined
//!   ("hive mind" → "HiveMind", "kube ctl" → "kubectl"), or, in English, that
//!   sound like it ("cube cuttle" → "kubectl") with at most two edits.
//!
//! A word another term already spells, a word inside a URL, path, address or
//! identifier, and a word two terms fit equally well are left as heard.
//! Letter sequences and acronyms ("a p i" → "API") belong to Labs › Tech
//! terms, not here.

use unicode_normalization::UnicodeNormalization;

/// Most edits between a heard word and the term it sounds like.
const MAX_EDITS: usize = 2;
/// Shortest compound, in letters, whose joined words may differ from it.
const MIN_SOUND_COMPOUND: usize = 6;
/// Shortest all-lowercase term treated as a compound.
const MIN_LOWERCASE_COMPOUND: usize = 6;
/// Most words joined into one compound.
const MAX_SPAN: usize = 3;

/// `text` with every name and compound in `terms` written as listed where the
/// transcript spelled or split it another way. `language` is the dictation's
/// language code; sound matching is English only, spelling matching is not.
#[cfg(test)]
pub(crate) fn apply(terms: &[&str], text: &str, language: &str) -> String {
    Matcher::new(terms, language).apply(text)
}

/// The names and compounds of one vocabulary, prepared once so a transcript's
/// text, segments and timed words share them instead of rebuilding them per
/// field. Each [`Matcher::apply`] still reads only its own text.
pub(crate) struct Matcher<'a> {
    english: bool,
    listed: std::collections::HashSet<String>,
    names: Vec<Term<'a>>,
    compounds: Vec<Term<'a>>,
}

impl<'a> Matcher<'a> {
    pub(crate) fn new(terms: &[&'a str], language: &str) -> Self {
        let english = language.is_empty()
            || language.eq_ignore_ascii_case("auto")
            || language.to_ascii_lowercase().starts_with("en");
        let listed = terms
            .iter()
            .map(|term| surface(term))
            .filter(|surface| !surface.is_empty())
            .collect();
        let names = terms.iter().filter_map(|term| Term::name(term)).collect();
        let compounds = terms
            .iter()
            .filter_map(|term| Term::compound(term))
            .collect();
        Self {
            english,
            listed,
            names,
            compounds,
        }
    }

    /// `text` with this vocabulary's spellings, as [`apply`] describes.
    pub(crate) fn apply(&self, text: &str) -> String {
        let Self {
            english,
            listed,
            names,
            compounds,
        } = self;
        let english = *english;
        if text.is_empty() || (names.is_empty() && compounds.is_empty()) {
            return text.to_string();
        }
        let words = words(text);
        let mut output = String::with_capacity(text.len());
        let mut copied = 0;
        let mut index = 0;
        while index < words.len() {
            let found = compound_at(&words, index, text, compounds, listed, english)
                .or_else(|| name_at(&words, index, text, names, listed, english).map(|t| (t, 1)));
            let Some((term, span)) = found else {
                index += 1;
                continue;
            };
            let first = &words[index];
            let last = &words[index + span - 1];
            output.push_str(&text[copied..first.start]);
            output.push_str(term);
            output.push_str(last.possessive);
            copied = last.end;
            index += span;
        }
        output.push_str(&text[copied..]);
        output
    }
}

struct Term<'a> {
    text: &'a str,
    letters: String,
    folded: String,
    key: SoundKey,
}

impl<'a> Term<'a> {
    fn name(term: &'a str) -> Option<Self> {
        let text = term.trim();
        if text.chars().count() < 3
            || !text.chars().all(char::is_alphabetic)
            || !text.chars().next().is_some_and(char::is_uppercase)
            || (text.chars().count() > 1 && text.chars().all(|c| !c.is_lowercase()))
        {
            return None;
        }
        Self::new(text, 3)
    }

    fn compound(term: &'a str) -> Option<Self> {
        let text = term.trim();
        if text.is_empty() || !text.chars().all(char::is_alphanumeric) {
            return None;
        }
        let inner_capital =
            text.chars().skip(1).any(char::is_uppercase) && text.chars().any(char::is_lowercase);
        let lowercase = text.chars().all(|c| !c.is_uppercase());
        let term = Self::new(text, 4)?;
        (inner_capital || (lowercase && term.letters.len() >= MIN_LOWERCASE_COMPOUND))
            .then_some(term)
    }

    fn new(text: &'a str, min_letters: usize) -> Option<Self> {
        let letters = letters(text);
        (letters.len() >= min_letters).then(|| Self {
            text,
            folded: folded(&letters),
            key: SoundKey::new(&letters),
            letters,
        })
    }
}

#[derive(Debug)]
struct Word<'t> {
    /// Byte range of the stem and its possessive.
    start: usize,
    end: usize,
    stem: &'t str,
    possessive: &'t str,
    /// Part of a URL, path, address or identifier: never changed.
    locked: bool,
}

/// The two-or-three word span starting at `index` that a compound fits best,
/// with how many words it covers.
fn compound_at<'a>(
    words: &[Word<'_>],
    index: usize,
    text: &str,
    compounds: &'a [Term<'a>],
    listed: &std::collections::HashSet<String>,
    english: bool,
) -> Option<(&'a str, usize)> {
    let mut best: Option<(&'a str, usize, usize)> = None;
    for span in (2..=MAX_SPAN).rev() {
        let Some(group) = words.get(index..index + span) else {
            continue;
        };
        if !joinable(group, text) {
            continue;
        }
        let parts: Vec<String> = group.iter().map(|word| letters(word.stem)).collect();
        if parts
            .iter()
            .any(|part| part.is_empty() || listed.contains(part))
        {
            continue;
        }
        let glued = parts.concat();
        let Some((term, rank)) = best_compound(&glued, compounds, english) else {
            continue;
        };
        if best.is_none_or(|(_, _, current)| rank < current) {
            best = Some((term, span, rank));
        }
    }
    best.map(|(term, span, _)| (term, span))
}

fn best_compound<'a>(
    glued: &str,
    compounds: &'a [Term<'a>],
    english: bool,
) -> Option<(&'a str, usize)> {
    let key = english.then(|| SoundKey::new(glued));
    rank_best(compounds.iter().filter_map(|term| {
        if term.letters == glued {
            return Some((term.text, 0));
        }
        // One letter off a long compound, in any language ("hive mine").
        if term.letters.len() >= MIN_SOUND_COMPOUND
            && edit_distance(glued, &term.letters, 1).is_some()
        {
            return Some((term.text, 1));
        }
        let key = key.as_ref()?;
        if term.letters.len() < MIN_SOUND_COMPOUND || term.key.consonants != key.consonants {
            return None;
        }
        // Four or more consonant sounds in the same order are hard to hit by
        // chance, so the vowels between them may differ more.
        let limit = if term.key.consonants.len() >= 4 {
            MAX_EDITS.max(term.letters.len() / 2 + 1)
        } else {
            MAX_EDITS
        };
        edit_distance(glued, &term.letters, limit).map(|edits| (term.text, 1 + edits))
    }))
}

/// Words in a span joined only by single spaces or a hyphen, none locked,
/// none carrying a possessive but the last.
fn joinable(group: &[Word<'_>], text: &str) -> bool {
    group.iter().all(|word| !word.locked)
        && group[..group.len() - 1]
            .iter()
            .all(|word| word.possessive.is_empty())
        && group
            .windows(2)
            .all(|pair| matches!(&text[pair[0].end..pair[1].start], " " | "-"))
}

/// The name the word at `index` should be spelled as, if any.
fn name_at<'a>(
    words: &[Word<'_>],
    index: usize,
    text: &str,
    names: &'a [Term<'a>],
    listed: &std::collections::HashSet<String>,
    english: bool,
) -> Option<&'a str> {
    let word = &words[index];
    let stem = word.stem;
    if word.locked
        || stem.chars().count() < 3
        || !stem.chars().all(char::is_alphabetic)
        || !stem.chars().next().is_some_and(char::is_uppercase)
        || stem.chars().all(|c| !c.is_lowercase())
    {
        return None;
    }
    if listed.contains(&surface(stem)) {
        return None;
    }
    let heard = letters(stem);
    let opens = starts_sentence(word.start, text);
    let follows_capital = index > 0 && !opens && {
        let previous = &words[index - 1];
        previous.stem.chars().next().is_some_and(char::is_uppercase)
            && !starts_sentence(previous.start, text)
    };
    let sounds_alike = english && !opens && !follows_capital;
    let heard_folded = english.then(|| folded(&heard));
    let heard_key = sounds_alike.then(|| SoundKey::new(&heard));
    rank_best(names.iter().filter_map(|term| {
        let same_spelling = match &heard_folded {
            Some(folded) => term.folded == *folded,
            None => term.letters == heard,
        };
        if same_spelling {
            return Some((term.text, 0));
        }
        let key = heard_key.as_ref()?;
        if term.key != *key {
            return None;
        }
        edit_distance(&heard, &term.letters, MAX_EDITS).map(|edits| (term.text, 1 + edits))
    }))
    .map(|(term, _)| term)
}

/// The lowest-ranked term, or `None` when two different terms tie for it.
fn rank_best<'a>(candidates: impl Iterator<Item = (&'a str, usize)>) -> Option<(&'a str, usize)> {
    let mut best: Option<(&'a str, usize)> = None;
    let mut tied = false;
    for (term, rank) in candidates {
        match best {
            Some((current, current_rank)) if rank >= current_rank => {
                if rank == current_rank && term != current {
                    tied = true;
                }
            }
            _ => {
                best = Some((term, rank));
                tied = false;
            }
        }
    }
    (!tied).then_some(best).flatten()
}

/// A word as written, lowercased, letters and digits only, accents kept: two
/// words with the same surface are the same listed term.
fn surface(word: &str) -> String {
    word.nfc()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Lowercase ASCII letters and digits, accents removed ("Žofie" → "zofie",
/// "Straße" → "strasse"). Letters with no ASCII base are dropped.
pub(crate) fn letters(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.nfkd() {
        match c {
            'ß' => out.push_str("ss"),
            'æ' | 'Æ' => out.push_str("ae"),
            'œ' | 'Œ' => out.push_str("oe"),
            'ø' | 'Ø' => out.push('o'),
            'ł' | 'Ł' => out.push('l'),
            'đ' | 'Đ' => out.push('d'),
            'þ' | 'Þ' => out.push_str("th"),
            'ı' => out.push('i'),
            c if c.is_ascii_alphanumeric() => out.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    out
}

/// Evens out spellings English names write interchangeably: "ph" is "f", "ck"
/// and a hard "c" are "k", "chr" is "kr", a soft "c" is "s", "ae" is "e", a
/// leading "ai" is "a", a final "ey", "ie" or "ee" is "i", any other "y" is
/// "i", a silent "h" goes, and doubled letters are single.
fn folded(letters: &str) -> String {
    let mut s: Vec<u8> = letters.as_bytes().to_vec();
    replace(&mut s, b"ph", b"f");
    replace(&mut s, b"chr", b"kr");
    replace(&mut s, b"ck", b"k");
    if s.starts_with(b"ai") {
        s.remove(1);
    }
    for i in 0..s.len() {
        if s[i] == b'c' {
            let next = s.get(i + 1).copied();
            if next == Some(b'h') {
                continue;
            }
            s[i] = if next.is_some_and(|n| b"eiy".contains(&n)) {
                b's'
            } else {
                b'k'
            };
        }
    }
    replace(&mut s, b"ae", b"e");
    for ending in [b"ey", b"ie", b"ee"] {
        if s.len() > 3 && s.ends_with(ending) {
            s.truncate(s.len() - 2);
            s.push(b'i');
            break;
        }
    }
    for c in &mut s {
        if *c == b'y' {
            *c = b'i';
        }
    }
    let mut kept: Vec<u8> = Vec::with_capacity(s.len());
    for i in 0..s.len() {
        let c = s[i];
        if c == b'h' && i > 0 {
            let previous = s[i - 1];
            let next = s.get(i + 1).copied();
            if is_vowel(previous) && !next.is_some_and(is_vowel) {
                continue;
            }
            if b"gkrdbjw".contains(&previous) {
                continue;
            }
        }
        if kept.last() == Some(&c) {
            continue;
        }
        kept.push(c);
    }
    String::from_utf8(kept).unwrap_or_default()
}

fn replace(s: &mut Vec<u8>, from: &[u8], to: &[u8]) {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    *s = out;
}

fn is_vowel(c: u8) -> bool {
    b"aeiou".contains(&c)
}

/// How a word sounds, roughly: Metaphone's consonants (Lawrence Philips,
/// 1990) with voicing kept, "chr" read as "kr" and "y" read as a vowel after
/// the first letter; plus the first vowel sound, whether the word ends on a
/// vowel sound, and how many vowel groups it has. Compounds compare only the
/// consonants.
#[derive(Debug, PartialEq, Eq)]
struct SoundKey {
    consonants: String,
    first_vowel: &'static str,
    ends_on_vowel: bool,
    syllables: usize,
}

impl SoundKey {
    fn new(letters: &str) -> Self {
        let w: Vec<u8> = letters.bytes().filter(u8::is_ascii_lowercase).collect();
        let vowelish = |i: usize| is_vowel(w[i]) || (w[i] == b'y' && i > 0);
        let mut start = 0;
        while start < w.len() && !vowelish(start) {
            start += 1;
        }
        let mut end = start;
        while end < w.len() && vowelish(end) {
            end += 1;
        }
        let first_vowel = vowel_sound(&w[start..end]);
        let mut tail = w.clone();
        if tail.len() > 2 && tail.last() == Some(&b'h') && is_vowel(tail[tail.len() - 2]) {
            tail.pop();
        }
        let ends_on_vowel = tail.last().is_some_and(|&last| {
            b"aiouy".contains(&last)
                || (last == b'e' && tail.len() > 1 && is_vowel(tail[tail.len() - 2]))
        });
        let mut groups = 0;
        let mut in_group = false;
        for (i, &c) in tail.iter().enumerate() {
            let vowel = is_vowel(c) || (c == b'y' && i > 0);
            if vowel && !in_group {
                groups += 1;
            }
            in_group = vowel;
        }
        if tail.len() > 2
            && tail.last() == Some(&b'e')
            && !is_vowel(tail[tail.len() - 2])
            && groups > 1
        {
            groups -= 1;
        }
        Self {
            consonants: consonants(&w),
            first_vowel,
            ends_on_vowel,
            syllables: groups,
        }
    }
}

fn vowel_sound(group: &[u8]) -> &'static str {
    const SOUNDS: &[(&[u8], &str)] = &[
        (b"a", "a"),
        (b"ai", "a"),
        (b"ay", "a"),
        (b"ae", "a"),
        (b"aa", "a"),
        (b"e", "e"),
        (b"ee", "e"),
        (b"ea", "e"),
        (b"ei", "e"),
        (b"ey", "e"),
        (b"eo", "e"),
        (b"i", "i"),
        (b"y", "i"),
        (b"ia", "i"),
        (b"ya", "i"),
        (b"ie", "i"),
        (b"yi", "i"),
        (b"io", "i"),
        (b"yo", "i"),
        (b"o", "o"),
        (b"oa", "o"),
        (b"oe", "o"),
        (b"au", "o"),
        (b"aw", "o"),
        (b"oi", "oi"),
        (b"oy", "oi"),
        (b"ou", "ou"),
        (b"ow", "ou"),
        (b"u", "u"),
        (b"ue", "u"),
        (b"oo", "u"),
        (b"ui", "u"),
    ];
    let find = |key: &[u8]| SOUNDS.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
    find(group)
        .or_else(|| find(&group[..group.len().min(2)]))
        .or_else(|| find(&group[..group.len().min(1)]))
        .unwrap_or("")
}

fn consonants(letters: &[u8]) -> String {
    let mut w = letters.to_vec();
    for (prefix, replacement) in [
        (&b"kn"[..], &b"n"[..]),
        (b"gn", b"n"),
        (b"pn", b"n"),
        (b"ae", b"e"),
        (b"wr", b"r"),
    ] {
        if w.starts_with(prefix) {
            w.splice(..prefix.len(), replacement.iter().copied());
            break;
        }
    }
    if w.first() == Some(&b'x') {
        w[0] = b's';
    }
    if w.starts_with(b"wh") {
        w.remove(1);
    }
    w.dedup_by(|b, a| a == b && *a != b'c');
    let at = |i: isize| -> Option<u8> { usize::try_from(i).ok().and_then(|i| w.get(i).copied()) };
    let vowel = |c: Option<u8>| c.is_some_and(|c| is_vowel(c) || c == b'y');
    let soft = |c: Option<u8>| c.is_some_and(|c| b"eiy".contains(&c));
    let mut out: Vec<u8> = Vec::new();
    for (i, &c) in w.iter().enumerate() {
        let i = i as isize;
        let next = at(i + 1);
        let previous = at(i - 1);
        if is_vowel(c) || (c == b'y' && i > 0) {
            if i == 0 {
                out.push(c);
            }
            continue;
        }
        match c {
            b'b' => {
                if !(previous == Some(b'm') && i as usize == w.len() - 1) {
                    out.push(b'b');
                }
            }
            b'c' => {
                if next == Some(b'h') {
                    out.push(if previous == Some(b's') || at(i + 2) == Some(b'r') {
                        b'k'
                    } else {
                        b'x'
                    });
                } else if next == Some(b'i') && at(i + 2) == Some(b'a') {
                    out.push(b'x');
                } else if soft(next) {
                    if previous != Some(b's') {
                        out.push(b's');
                    }
                } else {
                    out.push(b'k');
                }
            }
            b'd' => out.push(if next == Some(b'g') && soft(at(i + 2)) {
                b'j'
            } else {
                b'd'
            }),
            b'g' => {
                if next == Some(b'h') && !(i as usize + 2 >= w.len() || vowel(at(i + 2))) {
                    continue;
                }
                if next == Some(b'n') && i as usize + 2 == w.len() {
                    continue;
                }
                if previous == Some(b'd') && soft(next) {
                    continue;
                }
                out.push(if soft(next) { b'j' } else { b'g' });
            }
            b'h' => {
                if previous.is_some_and(|p| b"cspgt".contains(&p)) {
                    continue;
                }
                if i > 0 && !vowel(next) {
                    continue;
                }
                out.push(b'h');
            }
            b'k' => {
                if previous != Some(b'c') {
                    out.push(b'k');
                }
            }
            b'p' => out.push(if next == Some(b'h') { b'f' } else { b'p' }),
            b'q' => out.push(b'k'),
            b's' => out.push(
                if next == Some(b'h')
                    || (next == Some(b'i') && matches!(at(i + 2), Some(b'o' | b'a')))
                {
                    b'x'
                } else {
                    b's'
                },
            ),
            b't' => {
                if next == Some(b'i') && matches!(at(i + 2), Some(b'o' | b'a')) {
                    out.push(b'x');
                } else if next == Some(b'h') {
                    out.push(b'0');
                } else if !(next == Some(b'c') && at(i + 2) == Some(b'h')) {
                    out.push(b't');
                }
            }
            b'w' => {
                if vowel(next) {
                    out.push(b'w');
                }
            }
            b'x' => out.extend_from_slice(b"ks"),
            b'y' => {
                if vowel(next) {
                    out.push(b'y');
                }
            }
            b'z' => out.push(b's'),
            _ => out.push(c),
        }
    }
    out.dedup();
    String::from_utf8(out).unwrap_or_default()
}

/// Edits (insert, delete, substitute, swap two neighbours) from `a` to `b`,
/// or `None` past `limit`.
fn edit_distance(a: &str, b: &str, limit: usize) -> Option<usize> {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len().abs_diff(b.len()) > limit {
        return None;
    }
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let substitute = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(substitute);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    let edits = d[a.len()][b.len()];
    (edits <= limit).then_some(edits)
}

/// The words of `text`: runs of letters, digits and apostrophes starting with
/// a letter, a trailing possessive split off.
fn words(text: &str) -> Vec<Word<'_>> {
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let apostrophe = |c: char| c == '\'' || c == '’';
    for (index, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if c.is_alphanumeric() || apostrophe(c) {
            start.get_or_insert(index);
            continue;
        }
        let Some(begin) = start.take() else {
            continue;
        };
        let mut raw = &text[begin..index];
        while raw.ends_with(apostrophe) {
            raw = &raw[..raw.len() - raw.chars().last().map_or(0, char::len_utf8)];
        }
        if !raw.chars().next().is_some_and(char::is_alphabetic) {
            continue;
        }
        let (stem, possessive) = match ["'s", "’s"].iter().find(|suffix| raw.ends_with(**suffix))
        {
            Some(suffix) => raw.split_at(raw.len() - suffix.len()),
            None => (raw, ""),
        };
        if stem.contains(apostrophe) {
            continue;
        }
        words.push(Word {
            start: begin,
            end: begin + stem.len() + possessive.len(),
            stem,
            possessive,
            locked: locked(text, begin, index),
        });
    }
    words
}

/// Whether the word at `start..end` touches a character that joins it into a
/// URL, path, address or identifier.
fn locked(text: &str, start: usize, end: usize) -> bool {
    const JOINERS: &[char] = &[
        '/', '\\', '@', '_', '.', ':', '#', '=', '~', '*', '&', '+', '<', '>',
    ];
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let joins = |c: Option<char>, next: Option<char>| {
        c.is_some_and(|c| JOINERS.contains(&c)) && next.is_some_and(|n| !n.is_whitespace())
    };
    // A sentence's full stop or a colon before a space joins nothing.
    joins(after, text[end..].chars().nth(1)) || before.is_some_and(|c| JOINERS.contains(&c))
}

/// Whether only spaces, quotes or an opening bracket separate `index` from
/// the text's start or a sentence's end.
fn starts_sentence(index: usize, text: &str) -> bool {
    for c in text[..index].chars().rev() {
        if c == ' ' || c == '\t' || "\"“”'‘(".contains(c) {
            continue;
        }
        return ".!?…:\n".contains(c);
    }
    true
}

#[cfg(test)]
#[path = "sound_alike_tests.rs"]
mod tests;
