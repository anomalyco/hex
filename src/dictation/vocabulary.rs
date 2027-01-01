//! The shared vocabulary: names Hex should know (people, projects,
//! products), each with spellings a transcript may show instead ("sounds
//! like"). Search uses it to find a term's likely mis-transcriptions,
//! prompts can read it through [`terms`], Parakeet biases its transcripts
//! toward it through [`transcription_bias`], Whisper and Qwen3-ASR read it as
//! their context prompt through [`transcription_prompt`], and a prompt run
//! replaces its "sounds like" spellings afterwards through
//! [`correct_sounds_like`].

use std::cell::{Cell, RefCell};
use std::io::Read as _;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::dictation::context::ContextSnapshot;
use crate::dictation::text_replacements::{ReplacementSet, TextReplacement};

pub(crate) mod csv;

/// Longest term or "sounds like" entry, in characters.
pub(crate) const MAX_TERM_CHARS: usize = 64;
/// Most entries in the list, and most "sounds like" spellings per entry.
pub const MAX_ENTRIES: usize = 500;
pub(crate) const MAX_SOUNDS_LIKE: usize = 16;
/// Most terms one transcription is biased toward, first in list order: the
/// engine's own cap (`k_vocab_max_terms` in transcribe.cpp), which keeps the
/// biasing a bounded cost per decode.
const MAX_BIASED_TERMS: usize = 128;
/// Read limit for settings.json when reading it without loading `AppSettings`.
const SETTINGS_READ_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(from = "SavedEntry")]
pub struct VocabularyEntry {
    pub term: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds_like: Vec<String>,
}

/// An entry as `settings.json` holds it: a plain term, or the term with its
/// "sounds like" spellings.
#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum SavedEntry {
    Term(String),
    Entry {
        term: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sounds_like: Vec<String>,
    },
}

impl From<SavedEntry> for VocabularyEntry {
    fn from(saved: SavedEntry) -> Self {
        match saved {
            SavedEntry::Term(term) => Self {
                term,
                sounds_like: Vec::new(),
            },
            SavedEntry::Entry { term, sounds_like } => Self { term, sounds_like },
        }
    }
}

/// Writes a list for `settings.json`: a term with no "sounds like"
/// spellings as a plain string. Either form loads.
pub(crate) fn serialize_saved<S: serde::Serializer>(
    entries: &[VocabularyEntry],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(entries.iter().map(|entry| {
        if entry.sounds_like.is_empty() {
            SavedEntry::Term(entry.term.clone())
        } else {
            SavedEntry::Entry {
                term: entry.term.clone(),
                sounds_like: entry.sounds_like.clone(),
            }
        }
    }))
}

/// How readily transcription swaps heard words for a vocabulary term that
/// sounds like them.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VocabularyBoost {
    /// Transcripts are left as the model heard them.
    Off,
    Light,
    #[default]
    Normal,
    Strong,
}

impl VocabularyBoost {
    pub const ALL: [Self; 4] = [Self::Off, Self::Light, Self::Normal, Self::Strong];

    /// How much less likely than the heard words, in nats per term piece, a
    /// term may score and still replace them.
    fn nats(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Light => 1.0,
            Self::Normal => 1.5,
            Self::Strong => 4.0,
        }
    }

    fn from_index(index: u8) -> Self {
        Self::ALL
            .get(usize::from(index))
            .copied()
            .unwrap_or_default()
    }
}

static SAVED: OnceLock<RwLock<Vec<VocabularyEntry>>> = OnceLock::new();
static BOOST: AtomicU8 = AtomicU8::new(VocabularyBoost::Normal as u8);
/// The focused app and page as last seen (macOS), whose mode's own terms a
/// dictation hears with ahead of the shared list.
static FOCUS: OnceLock<RwLock<Option<ContextSnapshot>>> = OnceLock::new();

thread_local! {
    static DICTATING: Cell<bool> = const { Cell::new(false) };
    /// Labs › Words on screen's terms for the capture this thread is
    /// transcribing, set by [`for_capture`]; empty for a job that has none.
    static SCREEN_TERMS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Labs › Local OCR's text for the capture this thread is transcribing,
    /// set by [`for_capture_prompt`]; never shared with another job.
    static CAPTURE_PROMPT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Records the focused app and page, so the next dictation's transcription
/// hears with its mode's vocabulary.
pub(crate) fn focus(context: &ContextSnapshot) {
    *FOCUS
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = Some(context.clone());
}

/// Runs `work` as a dictation's transcription on this thread: its runs hear
/// with the focused mode's terms too. Meetings, captures, and other hosts'
/// audio hear with the shared list alone.
pub(crate) fn for_dictation<R>(work: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            DICTATING.with(|flag| flag.set(self.0));
        }
    }
    let _restore = Restore(DICTATING.with(|flag| flag.replace(true)));
    work()
}

/// Whether this thread is transcribing a dictation ([`for_dictation`]), so
/// Labs › Only my languages limits its runs and leaves other audio alone.
pub(crate) fn dictating() -> bool {
    DICTATING.with(Cell::get)
}

/// Runs one dictation's inference with the terms Labs › Words on screen
/// read from its window. The terms belong to that run alone: a nested run
/// restores the outside value, and a job with none clears it, so a meeting or
/// a local API request never hears another capture's screen.
pub(crate) fn for_capture<R>(terms: &[String], work: impl FnOnce() -> R) -> R {
    struct Restore(Vec<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCREEN_TERMS.with(|slot| *slot.borrow_mut() = std::mem::take(&mut self.0));
        }
    }
    let previous =
        SCREEN_TERMS.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), terms.to_vec()));
    let _restore = Restore(previous);
    work()
}

/// Runs one dictation's inference with this capture's local OCR text as
/// prompt context. The text belongs to that run alone and restores on exit,
/// like [`for_capture`].
#[cfg_attr(
    not(any(target_os = "macos", target_os = "linux", target_os = "windows", test)),
    allow(dead_code)
)]
pub(crate) fn for_capture_prompt<R>(prompt: Option<&str>, work: impl FnOnce() -> R) -> R {
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CAPTURE_PROMPT.with(|slot| *slot.borrow_mut() = self.0.take());
        }
    }
    let cleaned = prompt
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty());
    let previous = CAPTURE_PROMPT.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), cleaned));
    let _restore = Restore(previous);
    work()
}

fn capture_prompt() -> Option<String> {
    CAPTURE_PROMPT.with(|slot| slot.borrow().clone())
}

/// Whether the selected dictation model reads a prompt/context slot today:
/// Whisper and Qwen3-ASR (`VocabularyUse::Prompt`). Parakeet biases terms
/// only and other models ignore prompts, so local OCR starts only for these.
pub(crate) fn uses_ocr_prompt() -> bool {
    let (_, selection) = crate::app_settings::transcription_selection();
    uses_ocr_prompt_for(selection.model)
}

pub(crate) fn uses_ocr_prompt_for(
    model: crate::transcription::models::TranscriptionModelId,
) -> bool {
    use crate::transcription::models::VocabularyUse;
    crate::transcription::models::definition(model).vocabulary_use() == VocabularyUse::Prompt
}

/// Saved terms come first; unique screen terms follow. Each model applies its
/// own term and character budget after this model-independent merge.
fn transcription_entries() -> Vec<VocabularyEntry> {
    let shared = saved_transcription_entries();
    if !DICTATING.with(Cell::get) {
        return shared;
    }
    SCREEN_TERMS.with(|terms| prioritize_screen(&shared, &terms.borrow()))
}

/// The saved list, after a dictation's focused mode's own terms: what
/// [`transcription_entries`] hears with before screen terms join it.
#[cfg(target_os = "macos")]
fn saved_transcription_entries() -> Vec<VocabularyEntry> {
    let shared = entries();
    if !DICTATING.with(Cell::get) {
        return shared;
    }
    let focused = FOCUS
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone();
    match &focused {
        Some(context) => {
            let own = crate::dictation::config::dictation_profiles().vocabulary_for(context);
            merged(&own, &shared)
        }
        None => shared,
    }
}

/// The saved list, after the terms of the mode this dictation pinned at its
/// press (Labs › Mode vocabulary).
#[cfg(not(target_os = "macos"))]
fn saved_transcription_entries() -> Vec<VocabularyEntry> {
    let shared = entries();
    if !DICTATING.with(Cell::get) {
        return shared;
    }
    merged(&crate::dictation::mode_vocabulary::terms(), &shared)
}

/// Saved and mode vocabulary owns the first slots. Screen terms use only
/// remaining capacity, never displacing a saved spelling or pronunciation.
pub(crate) fn prioritize_screen(
    base: &[VocabularyEntry],
    screen_terms: &[String],
) -> Vec<VocabularyEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<_> = base
        .iter()
        .filter(|entry| seen.insert(entry.term.to_lowercase()))
        .cloned()
        .collect();
    for raw in screen_terms {
        let term = clean(raw);
        if !term.is_empty() && seen.insert(term.to_lowercase()) {
            out.push(VocabularyEntry {
                term,
                sounds_like: Vec::new(),
            });
        }
    }
    out
}

/// `first`, then the entries of `then` whose term `first` lacks, in any case.
pub(crate) fn merged(first: &[VocabularyEntry], then: &[VocabularyEntry]) -> Vec<VocabularyEntry> {
    if first.is_empty() {
        return then.to_vec();
    }
    let mut list = first.to_vec();
    for entry in then {
        if !contains(&list, &entry.term) {
            list.push(entry.clone());
        }
    }
    list
}

/// The saved terms, as last applied from settings.
pub fn terms() -> Vec<String> {
    entries().into_iter().map(|entry| entry.term).collect()
}

/// The saved entries, as last applied from settings.
pub fn entries() -> Vec<VocabularyEntry> {
    SAVED
        .get_or_init(Default::default)
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Whether the selected dictation model would read vocabulary terms at all:
/// Parakeet biases with a boost other than Off; Whisper and Qwen3-ASR read
/// them as a prompt; Apple Speech and other models ignore them. Read as a capture becomes real, before reading
/// the screen, and again before giving up its live stream.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn uses_terms() -> bool {
    let (_, selection) = crate::app_settings::transcription_selection();
    uses_terms_for(selection.model)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn uses_terms_for(model: crate::transcription::models::TranscriptionModelId) -> bool {
    let definition = crate::transcription::models::definition(model);
    terms_used(
        definition.vocabulary_use(),
        VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed)),
    )
}

/// Whether a live stream of `model` compiles and rescores vocabulary terms
/// passed at stream begin (`gguf_session::with_vocabulary` applies
/// `VocabularySlot::Bias` to streams, never `Prompt` or `Terms`).
pub(crate) fn streams_terms_for(model: crate::transcription::models::TranscriptionModelId) -> bool {
    let definition = crate::transcription::models::definition(model);
    stream_terms_used(
        definition.vocabulary_use(),
        VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed)),
    )
}

fn terms_used(
    vocabulary_use: crate::transcription::models::VocabularyUse,
    boost: VocabularyBoost,
) -> bool {
    use crate::transcription::models::VocabularyUse;
    match vocabulary_use {
        VocabularyUse::Bias => boost != VocabularyBoost::Off,
        VocabularyUse::Prompt => true,
        VocabularyUse::None => false,
    }
}

fn stream_terms_used(
    vocabulary_use: crate::transcription::models::VocabularyUse,
    boost: VocabularyBoost,
) -> bool {
    vocabulary_use == crate::transcription::models::VocabularyUse::Bias
        && boost != VocabularyBoost::Off
}

/// The terms and options a Parakeet run biases its transcript with, read
/// at the start of each run and live stream so settings changes apply to the
/// next one. `None` while the list is empty or the boost is off.
pub(crate) fn transcription_bias()
-> Option<(Vec<String>, transcribe_cpp::ParakeetVocabularyOptions)> {
    let boost = VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed));
    if boost == VocabularyBoost::Off {
        return None;
    }
    let entries = transcription_entries();
    if DICTATING.with(Cell::get) {
        SCREEN_TERMS.with(|screen| bias_for_with_screen(&entries, &screen.borrow(), boost))
    } else {
        bias_for(&entries, boost)
    }
}

/// The bias these entries produce, without the Labs switch and globals
/// [`transcription_bias`] reads first.
pub(crate) fn bias_for(
    entries: &[VocabularyEntry],
    boost: VocabularyBoost,
) -> Option<(Vec<String>, transcribe_cpp::ParakeetVocabularyOptions)> {
    bias_for_with_screen(entries, &[], boost)
}

fn bias_for_with_screen(
    entries: &[VocabularyEntry],
    screen_terms: &[String],
    boost: VocabularyBoost,
) -> Option<(Vec<String>, transcribe_cpp::ParakeetVocabularyOptions)> {
    let entries = &entries[..entries.len().min(MAX_BIASED_TERMS)];
    if entries.is_empty() {
        return None;
    }
    let sounds_like = entries
        .iter()
        .enumerate()
        .flat_map(|(index, entry)| {
            entry
                .sounds_like
                .iter()
                .map(move |spelling| (index, spelling.clone()))
        })
        .collect();
    let contextual_terms = entries
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            let on_screen = screen_terms
                .iter()
                .any(|term| term.eq_ignore_ascii_case(&entry.term));
            let corroborated = if on_screen {
                !crate::dictation::short_terms::is_short_english_stopword(&entry.term)
            } else {
                crate::dictation::short_terms::is_corroborated_short_identifier(&entry.term, false)
            };
            corroborated.then_some(index)
        })
        .collect();
    Some((
        entries.iter().map(|entry| entry.term.clone()).collect(),
        transcribe_cpp::ParakeetVocabularyOptions {
            boost: Some(boost.nats()),
            sounds_like,
            contextual_terms,
        },
    ))
}

/// The whole-word, case-insensitive "sounds like" corrections a prompt-based
/// transcript needs, while the boost is not Off: each listed spelling
/// replaced by its term. `None` when the boost is off or the list holds no
/// usable spelling.
pub(crate) fn sounds_like_corrections() -> Option<SoundsLikeCorrections> {
    let boost = VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed));
    corrections_for_boost(boost, &transcription_entries())
}

/// `sounds_like_corrections` without the globals, with the boost check.
fn corrections_for_boost(
    boost: VocabularyBoost,
    entries: &[VocabularyEntry],
) -> Option<SoundsLikeCorrections> {
    if boost == VocabularyBoost::Off {
        return None;
    }
    corrections_for(entries)
}

/// The spelling corrections one run applies, split by where they can match.
pub(crate) struct SoundsLikeCorrections {
    /// Every listed spelling, for the text and its segments.
    phrases: ReplacementSet,
    /// Only single-word spellings, for the timed words: a multi-word spelling
    /// cannot match inside one word.
    words: ReplacementSet,
}

/// Every usable spelling replaced by its term, for entries that list one.
/// Each entry's term is a protection rule, so a spelling inside its own term
/// cannot win the longest match: "next" never turns "Next.js" into
/// "Next.js.js", and "open code" never turns "Open Code Hub" into
/// "Open Code Hub Hub". A protection rule writes back the text it matched, so
/// other occurrences of the term keep their own casing too. The bias cap is
/// Parakeet's and does not apply: these replace text after a run instead of
/// steering its decode.
fn corrections_for(entries: &[VocabularyEntry]) -> Option<SoundsLikeCorrections> {
    let mut phrases = Vec::new();
    let mut words = Vec::new();
    // Every entry's term is protected, even one that lists no spellings, so
    // a spelling from another entry cannot rewrite it or change its casing.
    let protected = entries
        .iter()
        .map(|entry| entry.term.trim())
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>();
    for entry in entries {
        let term = entry.term.trim();
        // An empty term would compile as a deletion rule.
        if term.is_empty() {
            continue;
        }
        let spellings = entry
            .sounds_like
            .iter()
            .filter(|spelling| spelling_is_usable(spelling) && !same(spelling, term))
            .collect::<Vec<_>>();
        if spellings.is_empty() {
            continue;
        }
        for spelling in spellings {
            let replacement = TextReplacement {
                matched_phrase: spelling.clone(),
                output: term.to_string(),
            };
            if !spelling.contains(char::is_whitespace) {
                words.push(replacement.clone());
            }
            phrases.push(replacement);
        }
    }
    (!phrases.is_empty()).then(|| SoundsLikeCorrections {
        phrases: ReplacementSet::new(&phrases).protecting(&protected),
        words: ReplacementSet::new(&words).protecting(&protected),
    })
}

/// Whether a spelling is long enough for the engine's exact-spelling pass: at
/// least two characters, counting ASCII letters and digits and every non-ASCII
/// code point, after dropping ASCII spaces and punctuation. The engine never
/// lowercases, so `İ` counts once; it ignores a shorter spelling, so this does.
fn spelling_is_usable(spelling: &str) -> bool {
    spelling
        .chars()
        .filter(|character| !character.is_ascii() || character.is_ascii_alphanumeric())
        .count()
        >= 2
}

/// Whether a model that takes no vocabulary (no prompt, term list, or bias)
/// still has its listed "sounds like" spellings corrected after a whole-clip
/// run: Labs › Misheard as for every model. Read per run, so the toggle
/// applies from the next one.
pub(crate) fn corrects_spellings_only() -> bool {
    crate::labs::vocabulary_spellings()
}

/// Replaces each listed "sounds like" spelling in `transcript` with its term.
/// Called after a whole-clip run whose model read the vocabulary as a prompt
/// (Whisper, Qwen3-ASR), or of a model that takes none with its Labs toggle
/// on ([`corrects_spellings_only`]). Parakeet's engine already swaps the
/// exact spelling, so it is not corrected here. The text and its segments get
/// every spelling; the timed words get only single-word spellings and keep
/// their times.
pub(crate) fn correct_sounds_like(transcript: &mut transcribe_cpp::Transcript) {
    let Some(corrections) = sounds_like_corrections() else {
        return;
    };
    correct(transcript, &corrections);
}

/// [`correct_sounds_like`] for an Apple Speech transcript, which takes no
/// vocabulary: corrected only with Labs › Misheard as for every model on.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn correct_spellings_only(
    transcript: &mut crate::transcription::transcript::Transcript,
) {
    if !corrects_spellings_only() {
        return;
    }
    let Some(corrections) = sounds_like_corrections() else {
        return;
    };
    correct_hex(transcript, &corrections);
}

/// Labs › Sound-alike vocabulary: the saved and mode terms (never screen
/// terms, which nobody chose) a whole-clip transcript's names and split
/// compounds are spelled as. `None` while the lab or the boost is off or the
/// list is empty.
fn sound_alike_terms() -> Option<Vec<String>> {
    if !crate::labs::sound_alike_vocabulary()
        || VocabularyBoost::from_index(BOOST.load(Ordering::Relaxed)) == VocabularyBoost::Off
    {
        return None;
    }
    let terms: Vec<String> = saved_transcription_entries()
        .into_iter()
        .map(|entry| entry.term)
        .collect();
    (!terms.is_empty()).then_some(terms)
}

/// Writes the vocabulary's spelling of each name and split compound a
/// whole-clip transcript spelled another way ([`crate::dictation::sound_alike`]),
/// after its model's own biasing and "sounds like" spellings. The text and
/// its segments are corrected in context; each timed word alone, so it only
/// takes a same-spelling name and keeps its times.
pub(crate) fn correct_sound_alikes(transcript: &mut transcribe_cpp::Transcript, language: &str) {
    let Some(terms) = sound_alike_terms() else {
        return;
    };
    let terms: Vec<&str> = terms.iter().map(String::as_str).collect();
    sound_alike_texts(
        &terms,
        language,
        &mut transcript.text,
        transcript
            .segments
            .iter_mut()
            .map(|segment| &mut segment.text),
        transcript.words.iter_mut().map(|word| &mut word.text),
    );
}

/// [`correct_sound_alikes`] for an Apple Speech transcript.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn correct_sound_alikes_in(
    transcript: &mut crate::transcription::transcript::Transcript,
    language: &str,
) {
    let Some(terms) = sound_alike_terms() else {
        return;
    };
    let terms: Vec<&str> = terms.iter().map(String::as_str).collect();
    sound_alike_texts(
        &terms,
        language,
        &mut transcript.text,
        transcript
            .segments
            .iter_mut()
            .map(|segment| &mut segment.text),
        transcript.words.iter_mut().map(|word| &mut word.text),
    );
}

fn sound_alike_texts<'a>(
    terms: &[&str],
    language: &str,
    text: &'a mut String,
    segments: impl Iterator<Item = &'a mut String>,
    words: impl Iterator<Item = &'a mut String>,
) {
    // Prepared on the first nonempty field and shared by the rest, since a
    // long saved list costs far more to prepare than one timed word to check.
    let mut matcher = None;
    for part in std::iter::once(text).chain(segments).chain(words) {
        if part.is_empty() {
            continue;
        }
        let matcher = matcher
            .get_or_insert_with(|| crate::dictation::sound_alike::Matcher::new(terms, language));
        *part = matcher.apply(part);
    }
}

fn correct_hex(
    transcript: &mut crate::transcription::transcript::Transcript,
    corrections: &SoundsLikeCorrections,
) {
    correct_texts(
        &mut transcript.text,
        transcript
            .segments
            .iter_mut()
            .map(|segment| &mut segment.text),
        transcript.words.iter_mut().map(|word| &mut word.text),
        corrections,
    );
}

fn correct(transcript: &mut transcribe_cpp::Transcript, corrections: &SoundsLikeCorrections) {
    correct_texts(
        &mut transcript.text,
        transcript
            .segments
            .iter_mut()
            .map(|segment| &mut segment.text),
        transcript.words.iter_mut().map(|word| &mut word.text),
        corrections,
    );
}

fn correct_texts<'a>(
    text: &mut String,
    segments: impl Iterator<Item = &'a mut String>,
    words: impl Iterator<Item = &'a mut String>,
    corrections: &SoundsLikeCorrections,
) {
    *text = corrections.phrases.replace(text);
    for segment in segments {
        *segment = corrections.phrases.replace(segment);
    }
    for word in words {
        *word = corrections.words.replace(word);
    }
}

/// How much of the context prompt a model of this architecture reads, in
/// characters; `None` for one without a prompt. Whisper and Qwen3-ASR share
/// the same 500-character bound and the same prompt composition: saved
/// terms first, then this capture's local OCR text.
pub(crate) fn prompt_chars(architecture: &str) -> Option<usize> {
    match architecture {
        "whisper" | "qwen3_asr" => Some(500),
        _ => None,
    }
}

/// How many of `entries`, first in list order, a model of this
/// architecture reads: Parakeet's bias cap, or the terms that fit the
/// prompt slot for Whisper and Qwen3-ASR.
pub(crate) fn terms_read(entries: &[VocabularyEntry], architecture: &str) -> usize {
    match architecture {
        "parakeet" => entries.len().min(MAX_BIASED_TERMS),
        _ => prompt_chars(architecture).map_or(0, |max_chars| prompt_terms(entries, max_chars)),
    }
}

/// The context prompt Whisper and Qwen3-ASR read: saved terms in list order,
/// comma-separated, followed by this capture's local OCR text. Both fit the
/// same `max_chars` character budget; overflow keeps the earlier saved terms
/// and drops the OCR tail (or later terms).
pub(crate) fn transcription_prompt(max_chars: usize) -> Option<String> {
    let entries = transcription_entries();
    let terms = prompt_for(&entries, max_chars);
    compose_prompt(terms.as_deref(), capture_prompt().as_deref(), max_chars)
}

fn compose_prompt(terms: Option<&str>, ocr: Option<&str>, max_chars: usize) -> Option<String> {
    let mut prompt = String::new();
    if let Some(terms) = terms {
        prompt.push_str(terms);
    }
    if let Some(ocr) = ocr {
        if !prompt.is_empty() {
            prompt.push(' ');
        }
        prompt.push_str(ocr);
    }
    if prompt.chars().count() > max_chars {
        prompt = prompt.chars().take(max_chars).collect();
    }
    let prompt = prompt.trim_end().to_owned();
    (!prompt.is_empty()).then_some(prompt)
}

fn prompt_for(entries: &[VocabularyEntry], max_chars: usize) -> Option<String> {
    let terms = &entries[..prompt_terms(entries, max_chars)];
    (!terms.is_empty()).then(|| {
        terms
            .iter()
            .map(|entry| entry.term.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// How many of the first terms fit `max_chars` joined by ", ".
fn prompt_terms(entries: &[VocabularyEntry], max_chars: usize) -> usize {
    let mut chars = 0;
    for (index, entry) in entries.iter().enumerate() {
        let separator = if index == 0 { 0 } else { 2 };
        chars += separator + entry.term.chars().count();
        if chars > max_chars {
            return index;
        }
    }
    entries.len()
}

/// Adds each name in recognition hints saved before they merged into the
/// vocabulary (comma, semicolon, or line separated), skipping names already
/// listed in any case. Returns whether the list changed.
pub(crate) fn fold_hints(list: &mut Vec<VocabularyEntry>, hints: &str) -> bool {
    let before = list.len();
    for hint in hints.split([',', ';', '\n']) {
        add_clamped(list, hint, &[]);
    }
    list.len() != before
}

/// Called by `AppSettings` whenever settings load or save.
pub(crate) fn apply(entries: &[VocabularyEntry], boost: VocabularyBoost) {
    *SAVED
        .get_or_init(Default::default)
        .write()
        .unwrap_or_else(|error| error.into_inner()) = entries.to_vec();
    BOOST.store(boost as u8, Ordering::Relaxed);
}

/// The entries saved in `root/settings.json`, read without loading
/// `AppSettings` (which migrates and writes), for read-only commands. Empty
/// when the file is missing or unreadable.
pub fn read_saved(root: &Path) -> Vec<VocabularyEntry> {
    match read_from(&root.join("settings.json")) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!(%error, "could not read the vocabulary; searching without it");
            Vec::new()
        }
    }
}

fn read_from(path: &Path) -> Result<Vec<VocabularyEntry>, String> {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default)]
        vocabulary: Vec<VocabularyEntry>,
    }
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(SETTINGS_READ_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > SETTINGS_READ_LIMIT {
        return Err("settings file exceeds the read limit".into());
    }
    let settings: Settings = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    Ok(settings.vocabulary)
}

/// Splits a comma-separated "sounds like" field into trimmed spellings.
pub fn parse_sounds_like(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(clean)
        .filter(|spelling| !spelling.is_empty())
        .collect()
}

pub(crate) fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn same(left: &str, right: &str) -> bool {
    left.to_lowercase() == right.to_lowercase()
}

/// Adds `term`, or adds new `sounds_like` spellings to an existing entry with
/// the same term in any case. Returns whether the list changed.
pub fn add(
    list: &mut Vec<VocabularyEntry>,
    term: &str,
    sounds_like: &[String],
) -> Result<bool, String> {
    let term = clean(term);
    if term.is_empty() {
        return Err("a vocabulary term can't be empty".into());
    }
    let mut spellings: Vec<String> = Vec::new();
    for spelling in sounds_like.iter().map(|spelling| clean(spelling)) {
        if spelling.is_empty()
            || same(&spelling, &term)
            || spellings.iter().any(|kept| same(kept, &spelling))
        {
            continue;
        }
        spellings.push(spelling);
    }
    if let Some(long) = std::iter::once(&term)
        .chain(&spellings)
        .find(|text| text.chars().count() > MAX_TERM_CHARS)
    {
        return Err(format!(
            "“{long}” is longer than {MAX_TERM_CHARS} characters"
        ));
    }
    let existing = list.iter().position(|entry| same(&entry.term, &term));
    if existing.is_none() && list.len() >= MAX_ENTRIES {
        return Err(format!("the vocabulary holds at most {MAX_ENTRIES} terms"));
    }
    let mut merged = existing
        .map(|index| list[index].sounds_like.clone())
        .unwrap_or_default();
    let before = merged.len();
    for spelling in spellings {
        if !merged.iter().any(|kept| same(kept, &spelling)) {
            merged.push(spelling);
        }
    }
    if merged.len() > MAX_SOUNDS_LIKE {
        return Err(format!(
            "a term takes at most {MAX_SOUNDS_LIKE} “sounds like” spellings"
        ));
    }
    match existing {
        Some(index) => {
            list[index].sounds_like = merged;
            Ok(list[index].sounds_like.len() != before)
        }
        None => {
            list.push(VocabularyEntry {
                term,
                sounds_like: merged,
            });
            Ok(true)
        }
    }
}

/// Like [`add`], but keeps what fits instead of refusing: a long term is cut
/// to its first 64 characters, and a long spelling or one past the 16th is
/// left out. A full list still takes no new term. Returns whether anything
/// was cut or left out.
pub fn add_clamped(list: &mut Vec<VocabularyEntry>, term: &str, sounds_like: &[String]) -> bool {
    let mut term = clean(term);
    let mut clamped = false;
    if term.chars().count() > MAX_TERM_CHARS {
        term = clean(&term.chars().take(MAX_TERM_CHARS).collect::<String>());
        clamped = true;
    }
    if term.is_empty() {
        return clamped;
    }
    if add(list, &term, &[]).is_err() {
        return true;
    }
    for spelling in sounds_like {
        clamped |= add(list, &term, std::slice::from_ref(spelling)).is_err();
    }
    clamped
}

/// Whether the list has an entry for `term`, in any case.
pub fn contains(list: &[VocabularyEntry], term: &str) -> bool {
    let term = clean(term);
    list.iter().any(|entry| same(&entry.term, &term))
}

/// Removes the entry for `term`, in any case. Returns whether it was there.
pub fn remove(list: &mut Vec<VocabularyEntry>, term: &str) -> bool {
    let term = clean(term);
    let before = list.len();
    list.retain(|entry| !same(&entry.term, &term));
    list.len() != before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(term: &str, sounds_like: &[&str]) -> VocabularyEntry {
        VocabularyEntry {
            term: term.into(),
            sounds_like: sounds_like.iter().map(|&text| text.into()).collect(),
        }
    }

    #[test]
    fn plain_terms_load_and_save_as_strings() {
        #[derive(Deserialize, Serialize)]
        struct File {
            #[serde(serialize_with = "serialize_saved")]
            vocabulary: Vec<VocabularyEntry>,
        }
        let file: File = serde_json::from_str(
            "{\"vocabulary\": [\"Rune\", {\"term\": \"OpenCode\", \"sounds_like\": [\"open code\"]}, {\"term\": \"Kaffar\"}]}",
        )
        .unwrap();
        assert_eq!(
            file.vocabulary,
            [
                entry("Rune", &[]),
                entry("OpenCode", &["open code"]),
                entry("Kaffar", &[])
            ]
        );
        assert_eq!(
            serde_json::to_string(&file).unwrap(),
            r#"{"vocabulary":["Rune",{"term":"OpenCode","sounds_like":["open code"]},"Kaffar"]}"#
        );
        // Replies to `hex vocabulary` keep the object form.
        assert_eq!(
            serde_json::to_string(&entry("Rune", &[])).unwrap(),
            r#"{"term":"Rune"}"#
        );
    }

    #[test]
    fn a_modes_terms_come_first_and_each_term_once() {
        let own = [entry("useEffect", &[]), entry("Rune", &["rooney"])];
        let shared = [entry("rune", &[]), entry("OpenCode", &[])];
        assert_eq!(
            merged(&own, &shared),
            [
                entry("useEffect", &[]),
                entry("Rune", &["rooney"]),
                entry("OpenCode", &[])
            ]
        );
        assert_eq!(merged(&[], &shared), shared);
    }

    #[test]
    fn only_dictation_hears_with_the_focused_modes_terms() {
        apply(&[entry("OpenCode", &[])], VocabularyBoost::Normal);
        assert_eq!(transcription_entries(), [entry("OpenCode", &[])]);
        let inside = for_dictation(|| {
            assert!(DICTATING.with(Cell::get));
            transcription_entries()
        });
        assert!(inside.iter().any(|entry| entry.term == "OpenCode"));
        assert!(!DICTATING.with(Cell::get));
    }

    #[test]
    fn a_captures_screen_terms_follow_saved_terms_and_leave_with_it() {
        apply(
            &[entry("StaleTerm", &[]), entry("OpenCode", &["open code"])],
            VocabularyBoost::Normal,
        );
        let terms = vec!["Qdrant".to_string(), "opencode".to_string()];
        let inside = for_dictation(|| for_capture(&terms, transcription_entries));
        assert_eq!(
            inside,
            [
                entry("StaleTerm", &[]),
                entry("OpenCode", &["open code"]),
                entry("Qdrant", &[]),
            ]
        );
        // A later job, such as a local API request or a meeting, hears none.
        assert_eq!(
            for_dictation(transcription_entries),
            [entry("StaleTerm", &[]), entry("OpenCode", &["open code"])]
        );
    }

    #[test]
    fn saved_terms_lead_the_shared_prompt_and_ocr_context_comes_after() {
        let saved = vec![
            entry("Hex", &[]),
            entry("OpenCode", &["open code"]),
            entry("Rune", &[]),
        ];
        let screen: Vec<String> = (0..24).map(|i| format!("ScreenWord{i}")).collect();
        let combined = prioritize_screen(&saved, &screen);
        assert_eq!(&combined[..saved.len()], saved.as_slice());
        let prompt = prompt_for(&combined, 500).unwrap();
        assert!(prompt.starts_with("Hex, OpenCode, Rune"));
        assert!(prompt.contains("ScreenWord0"));
        assert_eq!(
            prompt_chars("qwen3_asr"),
            prompt_chars("whisper"),
            "Qwen3-ASR and Whisper share one prompt budget"
        );
        let combined = compose_prompt(Some("Hex, OpenCode"), Some("screen text"), 500);
        assert_eq!(combined.as_deref(), Some("Hex, OpenCode screen text"));
        let bounded = compose_prompt(Some("Hex"), Some(&"字".repeat(600)), 500).unwrap();
        assert_eq!(bounded.chars().count(), 500);
        assert!(bounded.starts_with("Hex 字"));
    }

    #[test]
    fn corroborated_short_tech_terms_bias_while_english_stopwords_never_do() {
        let entries = vec![
            entry("git", &[]),
            entry("tsx", &[]),
            entry("NaN", &[]),
            entry("the", &[]),
            entry("run", &[]),
            entry("key", &[]),
            entry("zip", &[]),
            entry("Run", &["ron"]),
        ];
        let (_, opts) = bias_for_with_screen(
            &entries,
            &["the".into(), "run".into(), "key".into(), "zip".into()],
            VocabularyBoost::Normal,
        )
        .unwrap();
        assert_eq!(opts.contextual_terms, [0, 1, 2]);
        assert_eq!(opts.sounds_like, [(7, "ron".into())]);
    }

    #[test]
    fn parakeet_terms_need_a_boost() {
        use crate::transcription::models::VocabularyUse;
        assert!(terms_used(VocabularyUse::Bias, VocabularyBoost::Normal));
        assert!(!terms_used(VocabularyUse::Bias, VocabularyBoost::Off));
        assert!(terms_used(VocabularyUse::Prompt, VocabularyBoost::Off));
        assert!(!terms_used(VocabularyUse::None, VocabularyBoost::Normal));
        assert!(stream_terms_used(
            VocabularyUse::Bias,
            VocabularyBoost::Normal
        ));
        assert!(!stream_terms_used(
            VocabularyUse::Bias,
            VocabularyBoost::Off
        ));
        assert!(!stream_terms_used(
            VocabularyUse::Prompt,
            VocabularyBoost::Normal
        ));
        assert!(!stream_terms_used(
            VocabularyUse::None,
            VocabularyBoost::Normal
        ));
    }

    #[test]
    fn adding_dedupes_by_case_and_merges_spellings() {
        let mut list = Vec::new();
        assert!(add(&mut list, "  Cappuccino ", &["capuchin".into(), "".into()]).unwrap());
        assert_eq!(list, [entry("Cappuccino", &["capuchin"])]);
        assert!(!add(&mut list, "cappuccino", &["Capuchin".into()]).unwrap());
        assert!(add(&mut list, "CAPPUCCINO", &["cap a chino".into()]).unwrap());
        assert_eq!(list, [entry("Cappuccino", &["capuchin", "cap a chino"])]);
        // A spelling identical to its term adds nothing.
        assert!(!add(&mut list, "Cappuccino", &["cappuccino".into()]).unwrap());
        assert!(add(&mut list, "   ", &[]).is_err());
        assert!(add(&mut list, &"x".repeat(65), &[]).is_err());
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn clamped_adds_keep_the_term_and_the_spellings_that_fit() {
        let spellings: Vec<String> = (0..20).map(|index| format!("spelling {index}")).collect();
        let mut list = Vec::new();
        let mut with_long = spellings[..2].to_vec();
        with_long.push("y".repeat(65));
        assert!(add_clamped(&mut list, "Cappuccino", &with_long));
        assert_eq!(list, [entry("Cappuccino", &["spelling 0", "spelling 1"])]);
        assert!(add_clamped(&mut list, "cappuccino", &spellings));
        assert_eq!(list[0].sounds_like, spellings[..MAX_SOUNDS_LIKE]);

        assert!(add_clamped(&mut list, &"x".repeat(70), &["ex".into()]));
        assert_eq!(list[1], entry(&"x".repeat(MAX_TERM_CHARS), &["ex"]));
        assert!(!add_clamped(&mut list, "Rune", &["roon".into()]));
        assert!(!add_clamped(&mut list, "  ", &[]));
        assert_eq!(list.len(), 3);
    }

    #[test]
    fn removing_ignores_case() {
        let mut list = vec![entry("OpenCode", &[]), entry("Rune", &[])];
        assert!(remove(&mut list, "opencode"));
        assert!(!remove(&mut list, "opencode"));
        assert_eq!(list, [entry("Rune", &[])]);
    }

    #[test]
    fn transcription_bias_keeps_the_first_terms_and_their_spellings() {
        assert!(bias_for(&[], VocabularyBoost::Normal).is_none());
        let mut list = vec![
            entry("Cappuccino", &["capuchin", "cap a chino"]),
            entry("Rune", &[]),
        ];
        list.extend((0..140).map(|index| entry(&format!("term {index}"), &["x"])));
        let (terms, options) = bias_for(&list, VocabularyBoost::Strong).unwrap();
        assert_eq!(terms.len(), MAX_BIASED_TERMS);
        assert_eq!(terms[..2], ["Cappuccino", "Rune"]);
        assert_eq!(options.boost, Some(4.0));
        assert!(options.contextual_terms.is_empty());
        assert_eq!(
            options.sounds_like[..2],
            [(0, "capuchin".into()), (0, "cap a chino".into())]
        );
        assert_eq!(options.sounds_like[2], (2, "x".into()));
        assert!(
            options
                .sounds_like
                .iter()
                .all(|(index, _)| *index < MAX_BIASED_TERMS)
        );
        let (_, with_screen) =
            bias_for_with_screen(&list[..4], &["rune".into()], VocabularyBoost::Normal).unwrap();
        assert_eq!(with_screen.contextual_terms, [1]);
    }

    #[test]
    fn sounds_like_spellings_become_their_terms_after_transcription() {
        let entries = [
            entry("GitHub", &["JetHub", "гитхаб"]),
            entry("OpenCode", &["open code"]),
        ];
        let corrections = corrections_for_boost(VocabularyBoost::Normal, &entries).unwrap();
        assert_eq!(
            corrections.phrases.replace("push to JetHub"),
            "push to GitHub"
        );
        assert_eq!(corrections.phrases.replace("jethub"), "GitHub");
        assert_eq!(
            corrections.phrases.replace("JETHUB, jEtHuB."),
            "GitHub, GitHub."
        );
        assert_eq!(
            corrections.phrases.replace("запушить в гитхаб"),
            "запушить в GitHub"
        );
        assert_eq!(corrections.phrases.replace("open code"), "OpenCode");
        // Only a whole word: a longer word keeps its spelling, and so does a
        // spelling split across two words that is not listed.
        assert_eq!(corrections.phrases.replace("JetHubber"), "JetHubber");
        assert_eq!(corrections.phrases.replace("Jet Hub"), "Jet Hub");
    }

    #[test]
    fn a_spelling_inside_its_own_term_keeps_the_term() {
        // The term is a longer match than the spelling inside it.
        let next = corrections_for(&[entry("Next.js", &["next"])]).unwrap();
        assert_eq!(next.phrases.replace("Next.js"), "Next.js");
        assert_eq!(next.phrases.replace("next.js"), "next.js");
        assert_eq!(
            next.phrases.replace("deploy Next.js now"),
            "deploy Next.js now"
        );
        assert_eq!(
            next.phrases.replace("wait for next week"),
            "wait for Next.js week"
        );

        let hub = corrections_for(&[entry("Open Code Hub", &["open code"])]).unwrap();
        assert_eq!(hub.phrases.replace("Open Code Hub"), "Open Code Hub");
        assert_eq!(hub.phrases.replace("open code"), "Open Code Hub");
    }

    fn corrected_text(boost: VocabularyBoost, entries: &[VocabularyEntry], text: &str) -> String {
        corrections_for_boost(boost, entries).map_or_else(
            || text.to_owned(),
            |corrections| corrections.phrases.replace(text),
        )
    }

    #[test]
    fn a_term_without_spellings_still_protects_itself() {
        let corrections =
            corrections_for(&[entry("Next.js", &[]), entry("Nest", &["next"])]).unwrap();
        assert_eq!(corrections.phrases.replace("next.js"), "next.js");
        assert_eq!(corrections.phrases.replace("Next.js"), "Next.js");
        assert_eq!(
            corrections.phrases.replace("wait for next"),
            "wait for Nest"
        );
    }

    #[test]
    fn an_entry_without_a_term_is_skipped() {
        assert!(corrections_for(&[entry("  ", &["next"])]).is_none());
        let corrections =
            corrections_for(&[entry("", &["next"]), entry("Rust", &["rost"])]).unwrap();
        assert_eq!(
            corrections.phrases.replace("wait for next"),
            "wait for next"
        );
        assert_eq!(corrections.phrases.replace("push to rost"), "push to Rust");
    }

    #[test]
    fn a_term_keeps_its_casing_outside_its_spellings() {
        let corrections = corrections_for(&[entry("Rust", &["rost"])]).unwrap();
        assert_eq!(
            corrections.phrases.replace("rust on the car"),
            "rust on the car"
        );
        assert_eq!(
            corrections.phrases.replace("RUST on the car"),
            "RUST on the car"
        );
        assert_eq!(corrections.phrases.replace("push to rost"), "push to Rust");
    }

    #[test]
    fn a_timed_word_keeps_its_casing_and_takes_a_spelling() {
        let corrections = corrections_for(&[entry("Rust", &["rost"])]).unwrap();
        let mut transcript = timed_transcript("rust or rost", &["rust", "or", "rost"]);
        correct(&mut transcript, &corrections);
        assert_eq!(timed_words(&transcript), ["rust", "or", "Rust"]);
    }

    #[test]
    fn a_one_letter_spelling_is_ignored() {
        // The engine ignores a spelling under two letters, counted after
        // dropping ASCII spaces and punctuation, so "I" for "AI" leaves
        // "I think" alone.
        assert_eq!(
            corrected_text(VocabularyBoost::Normal, &[entry("AI", &["I"])], "I think"),
            "I think"
        );
        assert_eq!(
            corrected_text(VocabularyBoost::Normal, &[entry("AI", &["a."])], "a. test"),
            "a. test"
        );
        assert!(!spelling_is_usable("Ж"), "a non-ASCII letter counts once");
        assert!(
            !spelling_is_usable("İ"),
            "the engine never lowercases, so İ stays one character"
        );
        assert!(spelling_is_usable("Жж"));
        assert_eq!(
            corrections_for(&[entry("AI", &["a.b"])])
                .unwrap()
                .phrases
                .replace("a.b test"),
            "AI test"
        );
    }

    #[test]
    fn sounds_like_corrections_need_a_boost_and_skip_the_terms_own_spelling() {
        let entries = [
            entry("GitHub", &["jethub", "GitHub", "JETHUB"]),
            entry("Rune", &[]),
        ];
        let corrected = corrections_for_boost(VocabularyBoost::Normal, &entries).unwrap();
        assert_eq!(
            corrected.phrases.replace("GitHub is jethub"),
            "GitHub is GitHub"
        );
        assert!(corrections_for_boost(VocabularyBoost::Off, &entries).is_none());
        assert_eq!(
            corrected_text(VocabularyBoost::Off, &entries, "push to jethub"),
            "push to jethub"
        );
        assert!(corrections_for(&[entry("Rune", &[])]).is_none());
        // An entry whose only spelling restates its term adds nothing, so no
        // identity rule survives on its own.
        assert!(corrections_for(&[entry("Next.js", &["next.js"])]).is_none());
    }

    fn timed_transcript(text: &str, words: &[&str]) -> transcribe_cpp::Transcript {
        transcribe_cpp::Transcript {
            text: text.into(),
            segments: vec![transcribe_cpp::Segment {
                text: text.into(),
                ..Default::default()
            }],
            words: words
                .iter()
                .map(|text| transcribe_cpp::Word {
                    text: (*text).into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn timed_words(transcript: &transcribe_cpp::Transcript) -> Vec<&str> {
        transcript
            .words
            .iter()
            .map(|word| word.text.as_str())
            .collect()
    }

    #[test]
    fn a_transcripts_text_segments_and_words_are_corrected() {
        let replacement = || TextReplacement {
            matched_phrase: "JetHub".into(),
            output: "GitHub".into(),
        };
        let corrections = SoundsLikeCorrections {
            phrases: ReplacementSet::new(&[replacement()]),
            words: ReplacementSet::new(&[replacement()]),
        };
        let mut transcript = timed_transcript("push to JetHub.", &["push", "to", "JetHub."]);
        correct(&mut transcript, &corrections);
        assert_eq!(transcript.text, "push to GitHub.");
        assert_eq!(transcript.segments[0].text, "push to GitHub.");
        assert_eq!(timed_words(&transcript), ["push", "to", "GitHub."]);
    }

    #[test]
    fn an_apple_speech_transcript_is_corrected_like_a_gguf_one() {
        use crate::transcription::transcript::{Transcript, TranscriptSegment};
        let corrections = corrections_for(&[entry("Wealthsimple", &["well simple"])]).unwrap();
        let segment = |text: &str| TranscriptSegment {
            start_ms: 0,
            end_ms: 1_000,
            text: text.into(),
        };
        let mut transcript = Transcript {
            text: "Open well simple today.".into(),
            segments: vec![segment("Open well simple today.")],
            words: vec![segment("well"), segment("simple")],
        };
        correct_hex(&mut transcript, &corrections);
        assert_eq!(transcript.text, "Open Wealthsimple today.");
        assert_eq!(transcript.segments[0].text, "Open Wealthsimple today.");
        // A two-word spelling never matches inside one timed word.
        assert_eq!(transcript.words[0].text, "well");
    }

    #[test]
    fn a_multi_word_spelling_corrects_text_and_segments_but_not_words() {
        let corrections = corrections_for(&[entry("OpenCode", &["open code"])]).unwrap();
        let mut transcript = timed_transcript("use open code now", &["use", "open", "code", "now"]);
        correct(&mut transcript, &corrections);
        assert_eq!(transcript.text, "use OpenCode now");
        assert_eq!(transcript.segments[0].text, "use OpenCode now");
        // A multi-word spelling cannot match inside one timed word.
        assert_eq!(timed_words(&transcript), ["use", "open", "code", "now"]);
    }

    #[test]
    fn the_prompt_keeps_the_first_terms_that_fit() {
        let list = vec![
            entry("Kaffar", &["Caffer"]),
            entry("Rodolfo", &[]),
            entry("Bragelonne", &[]),
        ];
        assert_eq!(
            prompt_for(&list, 100).as_deref(),
            Some("Kaffar, Rodolfo, Bragelonne")
        );
        assert_eq!(prompt_for(&list, 20).as_deref(), Some("Kaffar, Rodolfo"));
        assert_eq!(prompt_for(&list, 3), None);
        assert_eq!(prompt_for(&[], 100), None);
        let many: Vec<_> = (0..160).map(|n| entry(&format!("T{n}"), &[])).collect();
        // Only the character budget limits the prompt, not the bias's term cap.
        let prompt = prompt_for(&many, 10_000).unwrap();
        assert_eq!(prompt.split(", ").count(), 160);
        let prompt = prompt_for(&many, 1_000).unwrap();
        assert!(prompt.split(", ").count() > MAX_BIASED_TERMS);
        assert!(prompt.chars().count() <= 1_000);
    }

    #[test]
    fn terms_read_counts_exactly_what_transcription_takes() {
        let many: Vec<_> = (0..200)
            .map(|n| entry(&format!("Term number {n}"), &[]))
            .collect();
        for count in [0, 1, 20, 40, 64, 65, 200] {
            let list = &many[..count];
            let whisper_prompt = prompt_for(list, prompt_chars("whisper").unwrap());
            let whisper_taken = whisper_prompt.map_or(0, |prompt| prompt.split(", ").count());
            assert_eq!(
                terms_read(list, "whisper"),
                whisper_taken,
                "whisper {count}"
            );
            assert_eq!(
                terms_read(list, "qwen3_asr"),
                whisper_taken,
                "qwen3_asr shares the whisper prompt {count}"
            );
            let biased =
                bias_for(list, VocabularyBoost::Normal).map_or(0, |(terms, _)| terms.len());
            assert_eq!(terms_read(list, "parakeet"), biased);
            assert_eq!(terms_read(list, "sense_voice"), 0);
        }
        assert_eq!(terms_read(&many, "parakeet"), MAX_BIASED_TERMS);
        assert_eq!(terms_read(&many, "qwen3_asr"), terms_read(&many, "whisper"));
        assert!(terms_read(&many, "whisper") < many.len());
    }

    #[test]
    fn hints_fold_into_the_list_without_duplicates() {
        let mut list = vec![entry("OpenCode", &["open code"])];
        assert!(fold_hints(&mut list, "opencode, Effect;Rune\n  ,Effect"));
        assert_eq!(
            list,
            [
                entry("OpenCode", &["open code"]),
                entry("Effect", &[]),
                entry("Rune", &[]),
            ]
        );
        assert!(!fold_hints(&mut list, "Rune, effect"));
        assert!(!fold_hints(&mut list, "  "));
    }

    #[test]
    fn boost_reads_and_writes_as_its_name() {
        for boost in VocabularyBoost::ALL {
            assert_eq!(VocabularyBoost::from_index(boost as u8), boost);
        }
        assert_eq!(
            serde_json::to_value(VocabularyBoost::Strong).unwrap(),
            serde_json::json!("strong")
        );
        assert_eq!(VocabularyBoost::default().nats(), 1.5);
        assert!(VocabularyBoost::Off.nats() < VocabularyBoost::Light.nats());
        assert!(VocabularyBoost::Light.nats() < VocabularyBoost::Normal.nats());
        assert!(VocabularyBoost::Normal.nats() < VocabularyBoost::Strong.nats());
    }

    #[test]
    fn sounds_like_splits_on_commas() {
        assert_eq!(
            parse_sounds_like(" capuchin,, cap  a chino ,"),
            ["capuchin", "cap a chino"]
        );
        assert!(parse_sounds_like(" , ").is_empty());
    }

    #[test]
    fn saved_entries_read_without_loading_settings() {
        let directory = std::env::temp_dir().join(format!("hex-vocabulary-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.json");
        assert_eq!(read_from(&path).unwrap(), []);
        std::fs::write(&path, r#"{"sound_effects": false}"#).unwrap();
        assert_eq!(read_from(&path).unwrap(), []);
        std::fs::write(
            &path,
            r#"{"vocabulary": [{"term": "Rune"}, {"term": "Cappuccino", "sounds_like": ["capuchin"]}]}"#,
        )
        .unwrap();
        assert_eq!(
            read_from(&path).unwrap(),
            [entry("Rune", &[]), entry("Cappuccino", &["capuchin"])]
        );
        std::fs::write(&path, "{").unwrap();
        assert!(read_from(&path).is_err());
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
