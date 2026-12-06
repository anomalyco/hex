//! Structural token protection, H1 vs Legacy `DecoderPolicy`, unambiguous English fixes,
//! and two-sided contextual / contraction disambiguation (`no_std`, `0 B` heap).

use super::LanguageModel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyMode {
    Legacy,
    H1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructuralSkipReason {
    UrlOrPath,
    EmailOrHandleOrTag,
    IdentifierOrSymbols,
    Digits,
    AllCaps,
    CamelCase,
    Shorthand,
    ExplicitApostrophe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructuralClass {
    Normal,
    Skip(StructuralSkipReason),
    MidWordProperNounShift { split_at: usize },
}

/// Decoder margin and structural-protection policy knobs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecoderPolicy {
    pub mode: PolicyMode,
    /// Replacement margin in nats when what was typed is already a valid word (`7.0` default).
    pub valid_margin_default: f32,
    /// Optional reduced margin in nats when strong contextual LM gain (`>= min_lm_gain`) and
    /// spatial proximity (`<= max_contextual_spatial_delta`) agree.
    pub valid_margin_contextual: Option<f32>,
    /// Minimum LM gain (`literal_lm - candidate_lm`, in unscaled nats) to unlock `valid_margin_contextual`.
    pub min_lm_gain: f32,
    /// Maximum spatial penalty above literal (`cand_spatial - lit_spatial`, in nats) for contextual unlock.
    pub max_contextual_spatial_delta: f32,
    /// Replacement margin in nats when what was typed is not a known word (`2.0` default).
    pub auto_margin: f32,
    /// Replacement margin when only accents change (`2.0` default).
    pub accent_margin: f32,
    /// LM cost assigned to dictionary-valid words absent from the n-gram table (`15.0`).
    pub unknown_valid_cost: f32,
    /// LM cost assigned to unknown non-words (`22.0`).
    pub unknown_cost: f32,
    /// Noisy-channel language-model weight (`1.5` for English, `1.25` default).
    pub lm_weight: f32,
    pub deletion_cost: f32,
    pub insertion_cost: f32,
    pub transposition_cost: f32,
    pub space_omission_cost: f32,
    pub max_tap_cost: f32,
    pub one_letter_word_cost: f32,
    pub beam_width: usize,
    pub max_edits: u8,
    pub enable_splits: bool,
    /// Preserve missed-space proper-noun Shift splits (`laterMary -> later Mary`).
    pub enable_proper_noun_shift_split: bool,
    /// Protect cleanly aimed (`lit_spatial <= 0.25`) unknown identifiers/names from 1-edit rewrites.
    pub enable_center_tap_unknown_guard: bool,
}

impl Default for DecoderPolicy {
    fn default() -> Self {
        Self::h1()
    }
}

impl DecoderPolicy {
    /// Legacy mobile policy (`valid_margin = 7.0` flat, mid-word capitals vetoed as `camelCase`).
    pub const fn legacy() -> Self {
        Self {
            mode: PolicyMode::Legacy,
            valid_margin_default: 7.0,
            valid_margin_contextual: None,
            min_lm_gain: 3.0,
            max_contextual_spatial_delta: 6.2,
            auto_margin: 2.0,
            accent_margin: 2.0,
            unknown_valid_cost: 15.0,
            unknown_cost: 22.0,
            lm_weight: 1.5,
            deletion_cost: 7.0,
            insertion_cost: 7.0,
            transposition_cost: 5.0,
            space_omission_cost: 6.0,
            max_tap_cost: 9.0,
            one_letter_word_cost: 7.0,
            beam_width: 48,
            max_edits: 1,
            enable_splits: true,
            enable_proper_noun_shift_split: false,
            enable_center_tap_unknown_guard: false,
        }
    }

    /// H1 policy unlocking contextual valid-word repairs, mid-word proper-noun Shift splits,
    /// and clean-tap unknown-word protection (`0.00%` false-correction trap target).
    pub const fn h1() -> Self {
        Self {
            mode: PolicyMode::H1,
            valid_margin_default: 7.0,
            valid_margin_contextual: Some(2.4),
            min_lm_gain: 2.6,
            max_contextual_spatial_delta: 6.2,
            auto_margin: 2.0,
            accent_margin: 2.0,
            unknown_valid_cost: 15.0,
            unknown_cost: 22.0,
            lm_weight: 1.5,
            deletion_cost: 7.0,
            insertion_cost: 7.0,
            transposition_cost: 5.0,
            space_omission_cost: 6.0,
            max_tap_cost: 9.0,
            one_letter_word_cost: 7.0,
            beam_width: 48,
            max_edits: 1,
            enable_splits: true,
            enable_proper_noun_shift_split: true,
            enable_center_tap_unknown_guard: true,
        }
    }

    #[inline]
    pub fn tuned_for_language(mut self, language: &str) -> Self {
        self.lm_weight = if language == "en" { 1.5 } else { 1.25 };
        self
    }
}

const SHORTHAND_EN: &[&str] = &[
    "afaik", "api", "apis", "brb", "bruh", "btw", "ci", "cli", "cpu", "dm", "fr", "fyi", "gg",
    "gonna", "gotta", "gpu", "hex", "hey", "idk", "ikr", "imho", "imo", "ios", "irl", "jk", "json",
    "kinda", "kit", "lgtm", "lmao", "lol", "lowkey", "macos", "meh", "nah", "ngl", "nope", "np",
    "nvm", "ok", "okay", "omg", "omw", "oof", "pls", "plz", "pr", "prs", "ptal", "ram", "rn",
    "rune", "sdk", "seer", "smh", "sorta", "sql", "ssh", "tbh", "thx", "tmrw", "ty", "ui", "url",
    "urls", "ux", "wanna", "wisp", "woah", "yeah", "yep", "yo", "yup", "yw",
];

const CODE_VERB_PREFIXES: &[&str] = &[
    "abort", "auto", "build", "check", "create", "fetch", "get", "handle", "init", "load", "make",
    "max", "min", "parse", "phys", "raw", "read", "record", "refresh", "render", "request", "save",
    "set", "space", "tap", "update", "use", "valid", "write",
];

const PROPER_NOUNS_EN: &[&str] = &[
    "adam",
    "alex",
    "alice",
    "amina",
    "andrew",
    "anna",
    "april",
    "arjun",
    "august",
    "austin",
    "berlin",
    "bob",
    "boston",
    "brian",
    "carlos",
    "chicago",
    "china",
    "chris",
    "claire",
    "dan",
    "daniel",
    "david",
    "december",
    "declan",
    "dublin",
    "dutch",
    "edinburgh",
    "elena",
    "emma",
    "english",
    "eric",
    "europe",
    "february",
    "finnish",
    "france",
    "frank",
    "freja",
    "french",
    "friday",
    "george",
    "german",
    "germany",
    "grace",
    "greek",
    "hannah",
    "henrik",
    "india",
    "indian",
    "italian",
    "italy",
    "jack",
    "james",
    "january",
    "japan",
    "japanese",
    "jason",
    "jeff",
    "john",
    "julia",
    "july",
    "june",
    "kate",
    "kenji",
    "kevin",
    "korean",
    "kwame",
    "laura",
    "liam",
    "linnea",
    "lisbon",
    "london",
    "lucas",
    "lucy",
    "madrid",
    "march",
    "maria",
    "mark",
    "martin",
    "mary",
    "mateo",
    "matt",
    "matthew",
    "maya",
    "mei",
    "mexico",
    "michael",
    "mike",
    "monday",
    "nadia",
    "nathan",
    "nick",
    "noah",
    "norwegian",
    "november",
    "october",
    "olive",
    "oliver",
    "olivia",
    "oslo",
    "paris",
    "patrick",
    "paul",
    "peter",
    "polish",
    "portuguese",
    "priya",
    "rachel",
    "richard",
    "robert",
    "rome",
    "russian",
    "ryan",
    "sam",
    "sara",
    "sarah",
    "saturday",
    "scott",
    "seattle",
    "september",
    "simon",
    "sofia",
    "soraya",
    "soren",
    "spanish",
    "stephen",
    "steve",
    "sunday",
    "swedish",
    "sydney",
    "tariq",
    "texas",
    "thomas",
    "thursday",
    "tokyo",
    "tom",
    "tomasz",
    "toronto",
    "tuesday",
    "turkish",
    "vienna",
    "wednesday",
    "william",
    "yara",
    "zurich",
];

pub(crate) const fn is_strictly_sorted(list: &[&str]) -> bool {
    let mut i = 1usize;
    while i < list.len() {
        let a = list[i - 1].as_bytes();
        let b = list[i].as_bytes();
        let min_len = if a.len() < b.len() { a.len() } else { b.len() };
        let mut j = 0usize;
        let mut decided = false;
        while j < min_len {
            if a[j] < b[j] {
                decided = true;
                break;
            }
            if a[j] > b[j] {
                return false;
            }
            j += 1;
        }
        if !decided && a.len() >= b.len() {
            return false;
        }
        i += 1;
    }
    true
}

const fn is_fix_table_sorted(list: &[(&str, &str)]) -> bool {
    let mut i = 1usize;
    while i < list.len() {
        let a = list[i - 1].0.as_bytes();
        let b = list[i].0.as_bytes();
        let min_len = if a.len() < b.len() { a.len() } else { b.len() };
        let mut j = 0usize;
        let mut decided = false;
        while j < min_len {
            if a[j] < b[j] {
                decided = true;
                break;
            }
            if a[j] > b[j] {
                return false;
            }
            j += 1;
        }
        if !decided && a.len() >= b.len() {
            return false;
        }
        i += 1;
    }
    true
}

const _: () = {
    assert!(is_strictly_sorted(SHORTHAND_EN));
    assert!(is_strictly_sorted(CODE_VERB_PREFIXES));
    assert!(is_strictly_sorted(PROPER_NOUNS_EN));
    assert!(is_fix_table_sorted(UNAMBIGUOUS_EN_FIXES));
};

#[inline]
pub(crate) fn sorted_contains(list: &[&str], needle: &str) -> bool {
    list.binary_search(&needle).is_ok()
}

#[inline]
pub fn is_english_shorthand(lower: &str) -> bool {
    sorted_contains(SHORTHAND_EN, lower)
}

#[inline]
pub fn is_builtin_proper_noun_en(lower: &str) -> bool {
    sorted_contains(PROPER_NOUNS_EN, lower)
}

/// Inspect a raw token before decoding to protect URLs, paths, emails, `@handles`, `#tags`,
/// `snake_case`, `camelCase`, `ALL_CAPS`, and digits/symbols, while identifying candidate
/// proper-noun mid-word Shift splits (`laterMary`).
pub fn inspect_structural_token(
    raw: &str,
    language: &str,
    policy: &DecoderPolicy,
) -> StructuralClass {
    if raw.is_empty() {
        return StructuralClass::Skip(StructuralSkipReason::IdentifierOrSymbols);
    }
    let bytes = raw.as_bytes();
    if raw.contains("://")
        || bytes.contains(&b'/')
        || bytes.contains(&b'\\')
        || raw.starts_with('.')
        || raw.starts_with("www.")
    {
        return StructuralClass::Skip(StructuralSkipReason::UrlOrPath);
    }
    if bytes.contains(&b'@') || bytes.contains(&b'#') {
        return StructuralClass::Skip(StructuralSkipReason::EmailOrHandleOrTag);
    }
    if bytes.contains(&b'_')
        || bytes.contains(&b'+')
        || bytes.contains(&b'=')
        || bytes.contains(&b':')
        || bytes.contains(&b'~')
        || bytes.contains(&b'`')
        || bytes.contains(&b'$')
        || bytes.contains(&b'%')
        || bytes.contains(&b'&')
        || bytes.contains(&b'*')
        || bytes.contains(&b'<')
        || bytes.contains(&b'>')
        || bytes.contains(&b'|')
    {
        return StructuralClass::Skip(StructuralSkipReason::IdentifierOrSymbols);
    }

    let mut has_digit = false;
    let mut alpha_count = 0usize;
    let mut upper_count = 0usize;
    let mut first_is_upper = false;
    let mut internal_upper_count = 0usize;
    let mut single_internal_upper_byte = 0usize;
    let mut has_explicit_apos = false;

    for (byte_idx, ch) in raw.char_indices() {
        if ch.is_ascii_digit() {
            has_digit = true;
        } else if ch == '.' || ch == '-' {
            if byte_idx > 0 && byte_idx + ch.len_utf8() < raw.len() {
                return StructuralClass::Skip(if ch == '.' {
                    StructuralSkipReason::UrlOrPath
                } else {
                    StructuralSkipReason::IdentifierOrSymbols
                });
            }
            return StructuralClass::Skip(StructuralSkipReason::IdentifierOrSymbols);
        } else if ch == '\'' || ch == '\u{2019}' {
            has_explicit_apos = true;
        } else if ch.is_alphabetic() {
            let is_up = ch.is_uppercase();
            if alpha_count == 0 {
                first_is_upper = is_up;
            } else if is_up {
                internal_upper_count += 1;
                single_internal_upper_byte = byte_idx;
            }
            if is_up {
                upper_count += 1;
            }
            alpha_count += 1;
        } else {
            return StructuralClass::Skip(StructuralSkipReason::IdentifierOrSymbols);
        }
    }

    if has_digit {
        return StructuralClass::Skip(StructuralSkipReason::Digits);
    }
    if alpha_count == 0 {
        return StructuralClass::Skip(StructuralSkipReason::IdentifierOrSymbols);
    }
    if alpha_count >= 2 && upper_count == alpha_count {
        return StructuralClass::Skip(StructuralSkipReason::AllCaps);
    }
    if internal_upper_count > 0 {
        if policy.enable_proper_noun_shift_split
            && !first_is_upper
            && internal_upper_count == 1
            && !has_explicit_apos
            && single_internal_upper_byte >= 2
            && raw.len() - single_internal_upper_byte >= 3
            && raw.is_ascii()
        {
            return StructuralClass::MidWordProperNounShift {
                split_at: single_internal_upper_byte,
            };
        }
        return StructuralClass::Skip(StructuralSkipReason::CamelCase);
    }
    if has_explicit_apos {
        return StructuralClass::Skip(StructuralSkipReason::ExplicitApostrophe);
    }

    if language == "en" && raw.len() <= 12 && raw.is_ascii() {
        let mut low_buf = [0u8; 12];
        for (d, &s) in low_buf[..raw.len()].iter_mut().zip(bytes.iter()) {
            *d = s.to_ascii_lowercase();
        }
        if let Ok(low) = core::str::from_utf8(&low_buf[..raw.len()])
            && is_english_shorthand(low)
        {
            return StructuralClass::Skip(StructuralSkipReason::Shorthand);
        }
    }

    StructuralClass::Normal
}

/// Validate whether a single internal uppercase transition (`laterMary`) is a genuine missed-space
/// proper-noun Shift split rather than a `camelCase` identifier (`validMargin`, `createMemo`).
pub fn check_proper_noun_shift_split<M: LanguageModel>(
    model: &M,
    raw: &str,
    split_at: usize,
    right_is_capitalized_only: bool,
) -> Option<(u32, u32)> {
    if split_at < 2 || split_at >= raw.len() || !raw.is_ascii() {
        return None;
    }
    let left_str = &raw[..split_at];
    let right_raw = &raw[split_at..];
    if right_raw.len() < 3 || sorted_contains(CODE_VERB_PREFIXES, left_str) {
        return None;
    }
    let mut right_low_buf = [0u8; 64];
    if right_raw.len() > right_low_buf.len() {
        return None;
    }
    for (d, &s) in right_low_buf[..right_raw.len()]
        .iter_mut()
        .zip(right_raw.as_bytes())
    {
        *d = s.to_ascii_lowercase();
    }
    let right_low = core::str::from_utf8(&right_low_buf[..right_raw.len()]).ok()?;

    let id1 = model.lookup_word(left_str)?;
    let id2 = model.lookup_word(right_low)?;
    let u1 = model.unigram_cost(id1)?;
    if u1 > 9.5 {
        return None;
    }
    let has_bi = model.bigram_cost(id1, id2).is_some();
    let is_proper = right_is_capitalized_only
        || (model.language() == "en" && is_builtin_proper_noun_en(right_low));
    if has_bi || is_proper {
        Some((id1, id2))
    } else {
        None
    }
}

const UNAMBIGUOUS_EN_FIXES: &[(&str, &str)] = &[
    ("abotu", "about"),
    ("actualyl", "actually"),
    ("adn", "and"),
    ("ahve", "have"),
    ("aint", "ain't"),
    ("arent", "aren't"),
    ("baout", "about"),
    ("beacuse", "because"),
    ("becuase", "because"),
    ("cant", "can't"),
    ("cmon", "c'mon"),
    ("comign", "coming"),
    ("coudl", "could"),
    ("couldnt", "couldn't"),
    ("couldve", "could've"),
    ("definately", "definitely"),
    ("didnt", "didn't"),
    ("doesnt", "doesn't"),
    ("doign", "doing"),
    ("dont", "don't"),
    ("evrey", "every"),
    ("fomr", "from"),
    ("goign", "going"),
    ("hadnt", "hadn't"),
    ("hasnt", "hasn't"),
    ("havent", "haven't"),
    ("hed", "he'd"),
    ("heres", "here's"),
    ("hes", "he's"),
    ("howd", "how'd"),
    ("hows", "how's"),
    ("hsould", "should"),
    ("htanks", "thanks"),
    ("hte", "the"),
    ("hting", "thing"),
    ("hvae", "have"),
    ("hwat", "what"),
    ("i", "I"),
    ("im", "I'm"),
    ("iphnoe", "iPhone"),
    ("ipohne", "iPhone"),
    ("isnt", "isn't"),
    ("itd", "it'd"),
    ("itll", "it'll"),
    ("ive", "I've"),
    ("iwth", "with"),
    ("jstu", "just"),
    ("jsut", "just"),
    ("keboard", "keyboard"),
    ("keybaord", "keyboard"),
    ("knwo", "know"),
    ("konw", "know"),
    ("maam", "ma'am"),
    ("maek", "make"),
    ("mesasge", "message"),
    ("messgae", "message"),
    ("mightnt", "mightn't"),
    ("mightve", "might've"),
    ("mkae", "make"),
    ("mustnt", "mustn't"),
    ("mustve", "must've"),
    ("nad", "and"),
    ("neednt", "needn't"),
    ("occured", "occurred"),
    ("oclock", "o'clock"),
    ("oculd", "could"),
    ("owuld", "would"),
    ("oyu", "you"),
    ("peopel", "people"),
    ("plase", "please"),
    ("pleaes", "please"),
    ("poeple", "people"),
    ("probalby", "probably"),
    ("realy", "really"),
    ("realyl", "really"),
    ("recieve", "receive"),
    ("runnign", "running"),
    ("seperate", "separate"),
    ("shant", "shan't"),
    ("shes", "she's"),
    ("shoudl", "should"),
    ("shouldnt", "shouldn't"),
    ("shouldve", "should've"),
    ("taht", "that"),
    ("teh", "the"),
    ("thatd", "that'd"),
    ("thatll", "that'll"),
    ("thats", "that's"),
    ("thered", "there'd"),
    ("therell", "there'll"),
    ("theres", "there's"),
    ("theri", "their"),
    ("theyd", "they'd"),
    ("theyll", "they'll"),
    ("theyre", "they're"),
    ("theyve", "they've"),
    ("thier", "their"),
    ("thign", "thing"),
    ("thnaks", "thanks"),
    ("thta", "that"),
    ("tiem", "time"),
    ("tmie", "time"),
    ("tommorow", "tomorrow"),
    ("tomorow", "tomorrow"),
    ("tongiht", "tonight"),
    ("tonihgt", "tonight"),
    ("untill", "until"),
    ("verry", "very"),
    ("waht", "what"),
    ("wasnt", "wasn't"),
    ("werent", "weren't"),
    ("weve", "we've"),
    ("whatd", "what'd"),
    ("whatll", "what'll"),
    ("whats", "what's"),
    ("whcih", "which"),
    ("whens", "when's"),
    ("wheres", "where's"),
    ("whod", "who'd"),
    ("wholl", "who'll"),
    ("whos", "who's"),
    ("whys", "why's"),
    ("wich", "which"),
    ("wiht", "with"),
    ("wont", "won't"),
    ("workign", "working"),
    ("woudl", "would"),
    ("wouldnt", "wouldn't"),
    ("wouldve", "would've"),
    ("yall", "y'all"),
    ("yoru", "your"),
    ("youd", "you'd"),
    ("youll", "you'll"),
    ("youre", "you're"),
    ("youve", "you've"),
    ("yuo", "you"),
    ("yuor", "your"),
];

#[inline]
pub fn lookup_unambiguous_en_fix(lower: &str) -> Option<&'static str> {
    let idx = UNAMBIGUOUS_EN_FIXES
        .binary_search_by_key(&lower, |&(k, _)| k)
        .ok()?;
    Some(UNAMBIGUOUS_EN_FIXES[idx].1)
}
