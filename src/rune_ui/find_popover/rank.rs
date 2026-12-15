//! How search orders what it finds. Words in the interface language come
//! first; a title's English source and the English keywords still find a
//! row in every language, after the hits people can read.
use super::*;

/// Accent and case folding for the interface language. Turkish folds its
/// dotted and dotless i apart; every other language folds as English does.
fn search_fold() -> rune_kit::search::Fold {
    let tag = if tr("Language") == "Dil" { "tr" } else { "en" };
    rune_kit::search::Fold::for_language(tag)
}

/// Where a query matched an entry, best first. The order of the variants
/// is the order of the results.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Hit {
    /// The whole title.
    Title,
    /// The start of the title.
    TitleStart,
    /// Somewhere in the title.
    InTitle,
    /// Every word of the query, somewhere in the title.
    TitleWords,
    /// The English title, in another interface language.
    English,
    /// Every word in the titles or the keywords.
    Keywords,
    /// Every word somewhere: also the description, section and pane.
    Anywhere,
}

/// How `entry` matches `query`, or `None` when it doesn't.
pub(super) fn hit(entry: &Entry, query: &str) -> Option<Hit> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let fold = search_fold();
    let english = rune_kit::search::Fold::for_language("en");
    if is_one_letter(q) {
        return one_letter(entry, q, fold, english);
    }
    let words: Vec<&str> = q.split_whitespace().collect();
    let first = fold.find(entry.title, q).into_iter().next();
    if let Some(range) = first {
        return Some(if range.start == 0 && range.end == entry.title.len() {
            Hit::Title
        } else if range.start == 0 {
            Hit::TitleStart
        } else {
            Hit::InTitle
        });
    }
    let in_title = |w: &str| fold.contains(entry.title, w);
    if words.len() > 1 && words.iter().all(|w| in_title(w)) {
        return Some(Hit::TitleWords);
    }
    if !entry.english.is_empty()
        && entry.english != entry.title
        && english.contains(entry.english, q)
    {
        return Some(Hit::English);
    }
    let named = |w: &str| {
        in_title(w) || english.contains(entry.english, w) || english.contains(entry.keywords, w)
    };
    if words.iter().all(|w| named(w)) {
        return Some(Hit::Keywords);
    }
    let path = entry.path();
    let anywhere = |w: &str| {
        named(w)
            || fold.contains(&entry.about, w)
            || fold.contains(&path, w)
            || entry.off.is_some_and(|off| fold.contains(off, w))
    };
    words.iter().all(|w| anywhere(w)).then_some(Hit::Anywhere)
}

/// One letter of an alphabet: it appears in almost every description, so
/// it finds only the title words it starts. One Chinese, Japanese or Korean
/// character is a word of its own and matches as any query does.
fn is_one_letter(q: &str) -> bool {
    let mut chars = q.chars();
    matches!((chars.next(), chars.next()), (Some(c), None) if !is_cjk(c))
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
}

/// The first match of `letter` in `text` that starts a word. An
/// apostrophe joins a word ("Mac's"); other punctuation splits it.
fn starts_a_word(
    fold: rune_kit::search::Fold,
    text: &str,
    letter: &str,
) -> Option<std::ops::Range<usize>> {
    fold.find(text, letter).into_iter().find(|range| {
        text[..range.start]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric() && !matches!(before, '\'' | '’'))
    })
}

fn one_letter(
    entry: &Entry,
    letter: &str,
    fold: rune_kit::search::Fold,
    english: rune_kit::search::Fold,
) -> Option<Hit> {
    match starts_a_word(fold, entry.title, letter) {
        Some(range) if range.start == 0 && range.end == entry.title.len() => Some(Hit::Title),
        Some(range) if range.start == 0 => Some(Hit::TitleStart),
        Some(_) => Some(Hit::InTitle),
        None => (entry.english != entry.title
            && starts_a_word(english, entry.english, letter).is_some())
        .then_some(Hit::English),
    }
}

/// The entries `query` finds, best first. Ties keep the catalog's order, so
/// settings come before labs.
pub(super) fn rank<'a>(entries: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let mut hits: Vec<(Hit, &Entry)> = entries
        .iter()
        .filter_map(|entry| hit(entry, query).map(|hit| (hit, entry)))
        .collect();
    hits.sort_by_key(|(hit, _)| *hit);
    hits.into_iter().map(|(_, entry)| entry).collect()
}

/// The parts of `title` the query names, for drawing them in the accent.
pub(super) fn highlights(title: &str, query: &str) -> Vec<std::ops::Range<usize>> {
    let fold = search_fold();
    let q = query.trim();
    if is_one_letter(q) {
        return starts_a_word(fold, title, q).into_iter().collect();
    }
    let whole = fold.find(title, q);
    if !whole.is_empty() {
        return whole.into_iter().take(1).collect();
    }
    q.split_whitespace()
        .filter_map(|w| fold.find(title, w).into_iter().next())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RestoreLanguage;

    impl Drop for RestoreLanguage {
        fn drop(&mut self) {
            crate::desktop::i18n::apply(Some("en"));
        }
    }

    fn entry(title: &'static str, about: &'static str, section: &'static str) -> Entry {
        Entry {
            link: Link::Setting(Pane::General, "entry"),
            title,
            english: "",
            keywords: "",
            about: std::borrow::Cow::Borrowed(about),
            section: Some(section),
            off: None,
        }
    }

    fn titles(entries: Vec<Entry>, query: &str) -> Vec<&'static str> {
        rank(&entries, query).into_iter().map(|e| e.title).collect()
    }

    #[test]
    fn folds_accents_and_preserves_four_tier_ranking() {
        let entries = vec![
            entry("About match", "Contains Słownik here", "General"),
            entry("Mój słownik", "In title", "General"),
            entry("Słownik wyrazów", "Prefix match", "General"),
            entry("Słownik", "Exact match", "General"),
            entry("Slownik", "Plain ASCII", "General"),
        ];
        assert_eq!(
            titles(entries.clone(), "slownik"),
            vec![
                "Słownik",
                "Slownik",
                "Słownik wyrazów",
                "Mój słownik",
                "About match",
            ]
        );
        // Asymmetric accents: an accented query skips plain ASCII text.
        assert_eq!(
            titles(entries, "słownik"),
            vec!["Słownik", "Słownik wyrazów", "Mój słownik", "About match"]
        );
    }

    #[test]
    fn folds_german_sharp_s() {
        let entries = vec![
            entry("Größe", "Schriftgröße", "Darstellung"),
            entry("Sprache", "System", "Allgemein"),
        ];
        assert_eq!(titles(entries.clone(), "grosse"), vec!["Größe"]);
        assert_eq!(titles(entries, "ss"), vec!["Größe"]);
    }

    #[test]
    fn respects_turkish_dotted_and_dotless_i() {
        let _restore = RestoreLanguage;
        crate::desktop::i18n::apply(Some("tr"));
        let entries = vec![
            entry("Işık", "Parlaklık", "Genel"),
            entry("İstanbul", "Saat dilimi", "Genel"),
            entry("Hız", "Hız ayarı", "Genel"),
        ];
        // In Turkish, uppercase I folds to dotless ı, never matching İstanbul.
        // One letter finds the words it starts.
        assert_eq!(titles(entries.clone(), "I"), vec!["Işık"]);
        assert_eq!(titles(entries.clone(), "ız"), vec!["Hız"]);
        // Dotted İ and lowercase i fold together, matching İstanbul and skipping Işık/Hız.
        assert_eq!(titles(entries.clone(), "İ"), vec!["İstanbul"]);
        assert_eq!(titles(entries, "i"), vec!["İstanbul"]);
    }

    #[test]
    fn one_letter_finds_the_words_it_starts() {
        let entries = vec![
            entry("Language", "Spoken language", "General"),
            entry("Sounds", "Plays a tone", "Application"),
            entry("Interface language", "", "Application"),
        ];
        assert_eq!(
            titles(entries.clone(), "l"),
            vec!["Language", "Interface language"]
        );
        assert_eq!(titles(entries, "o"), Vec::<&str>::new());
        assert_eq!(highlights("Interface language", "l"), vec![10..11]);
        assert!(titles(vec![entry("Use the Mac's microphone", "", "Audio")], "s").is_empty());
        let chinese = vec![entry("语言", "", "通用"), entry("界面语言", "", "应用")];
        assert_eq!(titles(chinese, "言"), vec!["语言", "界面语言"]);
    }

    #[test]
    fn every_word_counts_wherever_it_is() {
        let entries = vec![entry("Clear all history", "", "History")];
        assert_eq!(
            titles(entries.clone(), "clear history"),
            vec!["Clear all history"]
        );
        assert!(titles(entries, "clear meetings").is_empty());
    }

    #[test]
    fn readable_hits_come_before_english_and_keyword_hits() {
        let mut mic = entry("Mikrofon", "", "Audio");
        mic.english = "Microphone";
        let mut words = entry("Wörter auf dem Bildschirm", "", "Diktat");
        words.english = "Words on screen";
        words.keywords = "microphone context names";
        let mixer = entry("Mikrofonmixer", "", "Audio");
        let entries = vec![words, mic, mixer];
        assert_eq!(
            titles(entries.clone(), "mikro"),
            vec!["Mikrofon", "Mikrofonmixer"]
        );
        assert_eq!(
            titles(entries, "micro"),
            vec!["Mikrofon", "Wörter auf dem Bildschirm"]
        );
    }
}
