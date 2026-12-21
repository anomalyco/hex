use super::Entry;
use crate::desktop::i18n::tr;

/// Separate adjacent key symbols so “⌥⇧V”, “Alt+Shift+V” and “Option Shift V”
/// all supply the same three terms, regardless of the platform's keycaps.
fn normalize(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    for ch in text.chars() {
        let symbol = match ch {
            '⌥' => " option ",
            '⇧' => " shift ",
            '⌘' => " command ",
            '⌃' => " control ",
            '↑' => " up ",
            '↓' => " down ",
            '←' => " left ",
            '→' => " right ",
            '↩' | '⏎' => " return ",
            '⎋' => " esc ",
            '⇥' => " tab ",
            '⌫' => " backspace ",
            '⇪' => " caps lock ",
            '+' | '-' => " ",
            _ => {
                expanded.extend(ch.to_lowercase());
                continue;
            }
        };
        expanded.push_str(symbol);
    }
    expanded
        .split_whitespace()
        .map(|word| match word {
            "alt" | "opt" => "option",
            "cmd" => "command",
            "ctrl" => "control",
            "escape" => "esc",
            "enter" => "return",
            "capslock" => "caps lock",
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn searchable<'a>(fields: impl IntoIterator<Item = &'a str>) -> String {
    let mut text = String::new();
    for field in fields {
        text.push(' ');
        text.push_str(field);
        let localized = tr(field);
        if localized != field {
            text.push(' ');
            text.push_str(localized);
        }
    }
    normalize(&text)
}

pub(in crate::rune_ui) fn matches(entry: &Entry, query: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    let terms = normalize(query);
    if terms.is_empty() {
        return entry.keys.iter().any(|key| key == query);
    }
    let keys = searchable(entry.keys.iter().map(String::as_str));
    let text = searchable(
        [entry.group, entry.action, entry.gesture, entry.aliases]
            .into_iter()
            .chain(entry.keys.is_empty().then_some("Not assigned")),
    );
    terms.split_whitespace().all(|term| {
        // A letter in a chord names a key, never part of an action or alias.
        if term.len() == 1 && term.as_bytes()[0].is_ascii_alphabetic() {
            keys.split_whitespace().any(|key| key == term)
        } else {
            keys.contains(term) || text.contains(term)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(keys: &[&str]) -> Entry {
        Entry::new(
            "test-paste",
            "History",
            "Paste last dictation",
            "Hold",
            keys.iter().map(|key| (*key).to_owned()).collect(),
            "recover text",
        )
    }

    #[test]
    fn combines_fields_and_requires_a_real_key_for_single_letters() {
        let paste = entry(&["⌥", "⇧", "V"]);
        for query in [
            "",
            "⌥⇧V",
            "alt+Shift+v",
            "V option-shift",
            "hold history recover paste V",
        ] {
            assert!(matches(&paste, query), "{query}");
        }
        for query in ["P", "⌥⇧S", "Cmd+V", "Not assigned", "recover return"] {
            assert!(!matches(&paste, query), "{query}");
        }
        assert!(matches(&entry(&[]), "not assigned"));
    }

    #[test]
    fn normalizes_symbols_and_key_names_in_both_directions() {
        for (keys, query) in [
            (vec!["Alt", "Shift", "V"], "⌥⇧V"),
            (vec!["⌘", ","], "cmd+,"),
            (vec!["Ctrl", "Enter"], "⌃↩"),
            (vec!["⇧", "Return"], "shift enter"),
            (vec!["Esc"], "escape"),
            (vec!["↑", "↓"], "down up"),
            (vec!["Left", "Right"], "←→"),
            (vec!["Caps Lock"], "caps-lock"),
        ] {
            assert!(matches(&entry(&keys), query), "{query}");
        }
    }

    #[test]
    fn matches_translated_copy_and_english_together() {
        crate::desktop::i18n::apply(Some("de"));
        let found = matches(&entry(&["V"]), "verlauf einfügen halte paste V");
        crate::desktop::i18n::apply(Some("en"));
        assert!(found);
    }
}
