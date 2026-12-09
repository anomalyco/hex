//! Labs › Learn from corrections: after a dictation is pasted, one watch
//! reads that field back while the person fixes it, and
//! [`learned_terms`](crate::dictation::correction_terms::learned_terms)
//! decides which words the fix taught.
//!
//! This module owns when the watch reads, when it stops, and how what it
//! learns reaches Vocabulary. It never logs a field's text or a learned
//! term: its one event says how many terms were learned. Nothing leaves the
//! Mac.

use crate::dictation::vocabulary::{self, VocabularyEntry};

/// How often the watched field is read.
#[cfg(target_os = "macos")]
const POLL: std::time::Duration = std::time::Duration::from_millis(100);
/// How long the app may take to show a paste Hex already posted: ⌘V is
/// handled after Hex's paste returns, so the first read is retried this long.
#[cfg(target_os = "macos")]
const LANDING: std::time::Duration = std::time::Duration::from_secs(1);
/// How long one watch follows its field. A correction usually lands within
/// seconds; five minutes keeps a forgotten field from being watched longer.
#[cfg(target_os = "macos")]
const WATCH: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// Why a tick ended the watch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stop {
    /// Labs › Learn from corrections turned off: learn nothing.
    Off,
    /// A newer paste started, so only text read before it is compared.
    Superseded,
    /// The five minutes passed; the last text read is compared.
    Timeout,
    /// The focused window or field changed.
    Focus,
    /// The field is gone or blank.
    Empty,
}

impl Stop {
    /// Whether the field's final text still teaches its correction. Only the
    /// lab turning off discards it.
    fn learns(self) -> bool {
        !matches!(self, Self::Off)
    }
}

/// Why a tick ends the watch before its field is read, checked in this
/// order: the lab (off learns nothing, so it wins every later reason), a
/// newer paste, then the deadline.
fn ending(current: bool, gate: bool, expired: bool) -> Option<Stop> {
    if !gate {
        return Some(Stop::Off);
    }
    if !current {
        return Some(Stop::Superseded);
    }
    expired.then_some(Stop::Timeout)
}

/// What one read of the watched field means. A paste generation that moved
/// during the read discards it: the field may already hold that paste's text,
/// so a superseded watch learns only from readings taken before the newer
/// paste. `None` or a blank field ends the watch.
fn reading(current: bool, text: Option<String>) -> Result<String, Stop> {
    if !current {
        return Err(Stop::Superseded);
    }
    match text {
        Some(text) if !text.trim().is_empty() => Ok(text),
        _ => Err(Stop::Empty),
    }
}

/// Whether a finished output leaves a field to watch: it pasted into one
/// (`pasted`), never copied instead, and never sent it away.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn watches(pasted: bool, copied: bool, sent: bool) -> bool {
    pasted && !copied && !sent
}

/// `entries` with `terms` added as plain terms and `promoted` confusion pairs
/// attached to their target term's `sounds_like` list through
/// [`vocabulary::add`]. Returns the updated list, newly added terms, and how
/// many entries or spellings changed.
fn with_corrections(
    entries: &[VocabularyEntry],
    terms: &[String],
    promoted: &[crate::dictation::correction_terms::ConfusionCandidate],
) -> (Vec<VocabularyEntry>, Vec<String>, usize) {
    let mut list = entries.to_vec();
    let mut added = Vec::new();
    let mut changes = 0;
    for term in terms {
        if matches!(vocabulary::add(&mut list, term, &[]), Ok(true)) {
            added.push(term.clone());
            changes += 1;
        }
    }
    for pair in promoted {
        if matches!(
            vocabulary::add(&mut list, &pair.term, std::slice::from_ref(&pair.misheard)),
            Ok(true)
        ) {
            changes += 1;
        }
    }
    (list, added, changes)
}

#[cfg(test)]
fn with_terms(
    entries: &[VocabularyEntry],
    terms: &[String],
) -> (Vec<VocabularyEntry>, Vec<String>) {
    let (list, added, _) = with_corrections(entries, terms, &[]);
    (list, added)
}

/// Evaluates one finished watch's edit while `lab_enabled` and `stop.learns()`
/// hold, updating the owner-only bounded confusion-pair store at `pairs_path`
/// and returning `(updated_vocabulary, changes_made)`.
#[cfg(test)]
fn learn_from_edit(
    lab_enabled: bool,
    stop: Stop,
    baseline: &str,
    inserted: &str,
    latest: &str,
    known: &[VocabularyEntry],
    pairs_path: Option<&std::path::Path>,
) -> (Vec<VocabularyEntry>, usize) {
    if !lab_enabled || !stop.learns() {
        return (known.to_vec(), 0);
    }
    let terms =
        crate::dictation::correction_terms::learned_terms(baseline, inserted, latest, known);
    let candidates = crate::dictation::correction_terms::learned_confusion_pairs(
        baseline, inserted, latest, known,
    );
    if terms.is_empty() && candidates.is_empty() {
        return (known.to_vec(), 0);
    }
    let promoted = match (pairs_path, candidates.is_empty()) {
        (Some(path), false) => {
            let mut store = crate::dictation::correction_pairs::load_from(path);
            let (promoted, dirty) =
                crate::dictation::correction_pairs::record_pairs(&mut store, &candidates);
            if dirty && let Err(error) = crate::dictation::correction_pairs::save_to(path, &store) {
                tracing::warn!(%error, "could not save learned correction pairs");
            }
            promoted
        }
        _ => Vec::new(),
    };
    let (updated, _, changes) = with_corrections(known, &terms, &promoted);
    (updated, changes)
}

/// Starts a watch when a finished output really pasted `inserted` into a
/// field: not a copy, not a YOLO send, and only while Labs › Learn from
/// corrections is on. Runs on the ordered output worker, so the field is the
/// one the paste just reached; the watch thread only reads it. `generation`
/// is [`crate::paste::paste_generation`] read right after the paste: a YOLO
/// paste whose Return never went starts its watch later, and a newer paste in
/// between must look newer to it.
#[cfg(target_os = "macos")]
pub(crate) fn watch_paste(
    inserted: &str,
    target: crate::parakeet::TranscriptionTarget,
    mode: crate::paste::PasteMode,
    sent: bool,
    generation: u64,
) {
    let pasted = matches!(
        target,
        crate::parakeet::TranscriptionTarget::Paste
            | crate::parakeet::TranscriptionTarget::RawPaste
    );
    if !watches(
        pasted,
        matches!(mode, crate::paste::PasteMode::CopyOnly),
        sent,
    ) || !crate::app_settings::learn_from_corrections()
    {
        return;
    }
    // A newer paste already landed: the field in front is not this one's.
    if crate::paste::paste_generation() != generation {
        return;
    }
    let Some(focus) = crate::dictation::context::frontmost_pid()
        .and_then(crate::accessibility::PasteFocus::capture)
    else {
        return;
    };
    watch(focus, inserted.to_owned(), generation);
}

/// Starts the one watch that follows the field a dictation pasted `inserted`
/// into. Its focus is captured before this thread exists, and a later paste
/// supersedes it through the paste generation.
#[cfg(target_os = "macos")]
fn watch(focus: crate::accessibility::PasteFocus, inserted: String, generation: u64) {
    let inserted = inserted.trim().to_owned();
    if inserted.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("correction-watch".into())
        .spawn(move || follow(focus, inserted, generation));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the correction watch");
    }
}

/// Reads the field back every [`POLL`] until it ends the watch, then
/// compares the last text read with the baseline it started from.
#[cfg(target_os = "macos")]
fn follow(focus: crate::accessibility::PasteFocus, inserted: String, generation: u64) {
    let Some(baseline) = landed(&focus, &inserted, generation) else {
        return;
    };
    let started = std::time::Instant::now();
    let mut latest = baseline.clone();
    loop {
        std::thread::sleep(POLL);
        match tick(&focus, generation, started) {
            Ok(text) => latest = text,
            Err(stop) => {
                let learned = finish(stop, &baseline, &inserted, &latest);
                tracing::info!(terms = learned, "correction watch ended");
                return;
            }
        }
    }
}

/// The field's text once the app has taken the paste: the app handles ⌘V
/// after Hex's paste returns, so the first read is retried every [`POLL`]
/// for up to [`LANDING`] until the field holds what was inserted. `None`
/// when the lab turns off, a newer paste starts, the focus moves, the read
/// outlives its generation, or the paste never lands: a paste no watch can
/// see teaches nothing.
#[cfg(target_os = "macos")]
fn landed(
    focus: &crate::accessibility::PasteFocus,
    inserted: &str,
    generation: u64,
) -> Option<String> {
    let deadline = std::time::Instant::now() + LANDING;
    loop {
        if !crate::app_settings::learn_from_corrections()
            || crate::paste::paste_generation() != generation
        {
            return None;
        }
        if !focus.unchanged() {
            return None;
        }
        let text = focus.field_text();
        if crate::paste::paste_generation() != generation {
            return None;
        }
        if let Some(text) = text
            && text.contains(inserted)
        {
            return Some(text);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(POLL);
    }
}

/// One tick's reading of the watched field: the text to remember, or the
/// reason the watch ended. The cheap checks run first, so a tick that stops
/// for them never reads the field.
#[cfg(target_os = "macos")]
fn tick(
    focus: &crate::accessibility::PasteFocus,
    generation: u64,
    started: std::time::Instant,
) -> Result<String, Stop> {
    if let Some(stop) = ending(
        crate::paste::paste_generation() == generation,
        crate::app_settings::learn_from_corrections(),
        started.elapsed() >= WATCH,
    ) {
        return Err(stop);
    }
    if !focus.unchanged() {
        return Err(Stop::Focus);
    }
    let text = focus.field_text();
    reading(crate::paste::paste_generation() == generation, text)
}

/// Learns from the field's final text while Labs › Learn from corrections is
/// still on, updating the bounded confusion-pair store and saving any new
/// terms or `>= 2`-hit `sounds_like` promotions. Returns how many vocabulary
/// updates were saved.
#[cfg(target_os = "macos")]
fn finish(stop: Stop, baseline: &str, inserted: &str, latest: &str) -> usize {
    if !stop.learns() || !crate::app_settings::learn_from_corrections() {
        return 0;
    }
    let known = vocabulary::entries();
    let terms =
        crate::dictation::correction_terms::learned_terms(baseline, inserted, latest, &known);
    let candidates = crate::dictation::correction_terms::learned_confusion_pairs(
        baseline, inserted, latest, &known,
    );
    if terms.is_empty() && candidates.is_empty() {
        return 0;
    }
    let pairs_path = crate::app_paths::correction_pairs_file().ok();
    let promoted = match pairs_path.as_deref() {
        Some(path) if !candidates.is_empty() => {
            let mut store = crate::dictation::correction_pairs::load_from(path);
            let (promoted, dirty) =
                crate::dictation::correction_pairs::record_pairs(&mut store, &candidates);
            if dirty && let Err(error) = crate::dictation::correction_pairs::save_to(path, &store) {
                tracing::warn!(%error, "could not save learned correction pairs");
            }
            promoted
        }
        _ => Vec::new(),
    };
    if terms.is_empty() && promoted.is_empty() {
        return 0;
    }
    save(&terms, &promoted)
}

/// Saves `terms` and `>= 2`-hit `promoted` `sounds_like` spellings in one
/// `AppSettings` update, which also applies the updated list to this process.
#[cfg(target_os = "macos")]
fn save(
    terms: &[String],
    promoted: &[crate::dictation::correction_terms::ConfusionCandidate],
) -> usize {
    let mut settings = match crate::app_settings::AppSettings::load() {
        Ok(settings) => settings,
        Err(error) => {
            tracing::warn!(%error, "could not read settings to learn vocabulary");
            return 0;
        }
    };
    let base = settings.clone();
    let (entries, _, changes) = with_corrections(&settings.vocabulary, terms, promoted);
    if changes == 0 {
        return 0;
    }
    settings.vocabulary = entries;
    if let Err(error) = base.update(&settings) {
        tracing::warn!(%error, "could not save the learned vocabulary");
        return 0;
    }
    if let Some(runtime) = crate::macos_rune::runtime() {
        let _ = runtime.send(crate::macos_rune::Request::ReloadSettings);
    }
    changes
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
    fn a_tick_stops_in_the_order_the_watch_reads() {
        // A lab turned off learns nothing even on a superseded, expired tick.
        assert_eq!(ending(false, false, true), Some(Stop::Off));
        // A newer paste wins over the deadline.
        assert_eq!(ending(false, true, true), Some(Stop::Superseded));
        assert_eq!(ending(true, true, true), Some(Stop::Timeout));
        assert_eq!(ending(true, true, false), None);
    }

    #[test]
    fn a_reading_a_newer_paste_overtook_is_discarded() {
        // The generation is checked again after the field read: a paste that
        // landed during the read means the text may be its own, not ours.
        assert_eq!(
            reading(false, Some("hi Raunak".to_owned())),
            Err(Stop::Superseded)
        );
        assert_eq!(
            reading(true, Some("hi Raunak".to_owned())),
            Ok("hi Raunak".to_owned())
        );
        assert_eq!(reading(true, None), Err(Stop::Empty));
        assert_eq!(reading(true, Some(" \n\t".to_owned())), Err(Stop::Empty));
    }

    #[test]
    fn only_the_lab_turning_off_discards_a_correction() {
        assert!(!Stop::Off.learns());
        for stop in [Stop::Superseded, Stop::Timeout, Stop::Focus, Stop::Empty] {
            assert!(stop.learns());
        }
    }

    #[test]
    fn only_a_paste_the_person_can_still_fix_is_watched() {
        assert!(watches(true, false, false));
        assert!(
            !watches(false, false, false),
            "Service and Print never paste"
        );
        assert!(!watches(true, true, false), "a copy leaves no field");
        assert!(!watches(true, false, true), "a send took the field away");
    }

    #[test]
    fn learned_terms_join_the_list_the_way_hex_vocabulary_add_does() {
        let list = [entry("OpenCode", &["open code"])];
        let (list, added) = with_terms(
            &list,
            &[
                "Raunak".to_owned(),
                "opencode".to_owned(),
                "raunak".to_owned(),
                "Raunak".to_owned(),
            ],
        );
        assert_eq!(added, ["Raunak"]);
        assert_eq!(
            list,
            [entry("OpenCode", &["open code"]), entry("Raunak", &[])]
        );
        // `add` matches terms, as `hex vocabulary add` does: a spelling of
        // another term is a term of its own. `learned_terms` already drops
        // one, so a watch never offers it.
        let (extended, added) = with_terms(&list, &["open code".to_owned()]);
        assert_eq!(added, ["open code"]);
        assert_eq!(extended.len(), list.len() + 1);
    }

    #[test]
    fn a_full_list_keeps_its_terms_and_takes_no_more() {
        let full: Vec<_> = (0..vocabulary::MAX_ENTRIES)
            .map(|index| entry(&format!("Term {index}"), &[]))
            .collect();
        let (list, added) = with_terms(&full, &["Late term".to_owned()]);
        assert!(added.is_empty());
        assert_eq!(list, full);
    }

    #[test]
    fn two_hit_flywheel_promotes_to_sounds_like_only_on_second_edit_and_respects_lab_gate() {
        let dir =
            std::env::temp_dir().join(format!("hex-correction-flywheel-{}-1", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pairs_path = dir.join("correction-pairs.json");

        // Lab off: nothing is diffed, stored, or learned.
        let (vocab, changes) = learn_from_edit(
            false,
            Stop::Focus,
            "please ask rowan ak tomorrow",
            "ask rowan ak",
            "please ask Raunak tomorrow",
            &[],
            Some(&pairs_path),
        );
        assert_eq!(changes, 0);
        assert!(vocab.is_empty());
        assert!(!pairs_path.exists());

        // 1st edit with lab on: adds plain term "Raunak", records count=1, does NOT promote sounds_like.
        let (vocab, changes) = learn_from_edit(
            true,
            Stop::Focus,
            "please ask rowan ak tomorrow",
            "ask rowan ak",
            "please ask Raunak tomorrow",
            &[],
            Some(&pairs_path),
        );
        assert_eq!(changes, 1);
        assert_eq!(vocab, [entry("Raunak", &[])]);

        let raw_json = std::fs::read_to_string(&pairs_path).unwrap();
        assert!(
            !raw_json.contains("please") && !raw_json.contains("tomorrow"),
            "surrounding sentence text must never be persisted: {raw_json}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&pairs_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        // 2nd identical edit: promotes "rowan ak" into "Raunak"'s sounds_like!
        let (vocab, changes) = learn_from_edit(
            true,
            Stop::Timeout,
            "we told rowan ak already",
            "told rowan ak",
            "we told Raunak already",
            &vocab,
            Some(&pairs_path),
        );
        assert_eq!(changes, 1);
        assert_eq!(vocab, [entry("Raunak", &["rowan ak"])]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stopwords_and_unrelated_edits_never_promote_and_storage_stays_bounded() {
        use crate::dictation::correction_pairs::{
            MAX_STORED_PAIRS, load_from, record_pairs, save_to,
        };
        use crate::dictation::correction_terms::ConfusionCandidate;

        let dir =
            std::env::temp_dir().join(format!("hex-correction-flywheel-{}-2", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pairs_path = dir.join("correction-pairs.json");

        let mut vocab = vec![entry("Raunak", &[])];
        for _ in 0..4 {
            // Stopword ("the") and unrelated name ("Bob") must never promote.
            let (next, _) = learn_from_edit(
                true,
                Stop::Focus,
                "talk to the team and Bob today",
                "talk to the team and Bob today",
                "talk to Raunak team and Raunak today",
                &vocab,
                Some(&pairs_path),
            );
            vocab = next;
        }
        assert_eq!(vocab, [entry("Raunak", &[])]);

        let mut store = Vec::new();
        let bulk: Vec<ConfusionCandidate> = (0..600)
            .map(|idx| ConfusionCandidate {
                term: format!("Qdrant{idx}"),
                misheard: format!("quadrant{idx}"),
            })
            .collect();
        let (promoted, dirty) = record_pairs(&mut store, &bulk);
        assert!(dirty);
        assert!(promoted.is_empty());
        assert_eq!(store.len(), MAX_STORED_PAIRS);
        save_to(&pairs_path, &store).unwrap();
        assert_eq!(load_from(&pairs_path).len(), MAX_STORED_PAIRS);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
