import Foundation

/// Hex's vocabulary list (`CustomVocabularySettings.terms`) and learned dictation spellings as
/// the keys use them: programmer slang, names and other words the dictionary doesn't know are
/// kept as typed, spelled your way ("github" -> "GitHub"), completed in the strip and read by
/// Swipe typing.
@MainActor
extension AutocorrectEngine {
    /// The words your vocabulary adds to your own: each term, and each word of a phrase.
    static func vocabularyWords(_ terms: [String]) -> [String] {
        var words: [String] = []
        for term in terms {
            words.append(term)
            if term.contains(" ") { words += term.split(separator: " ").map(String.init) }
        }
        return words
    }

    /// The vocabulary or learned-dictation word `token` spells, whatever its capitals; nil when it isn't one.
    func vocabularyTerm(for token: String) -> String? {
        if !vocabulary.isEmpty,
           let term = Self.vocabularyWords(vocabulary).first(where: { $0.caseInsensitiveCompare(token) == .orderedSame }) {
            return term
        }
        return learning.dictationWords.first { mayOffer($0) && $0.caseInsensitiveCompare(token) == .orderedSame }
    }

    /// Whether `word` is in your vocabulary (or learned dictation fixes) spelled exactly so,
    /// capitals and all: it keeps them anywhere in a sentence, as you added it.
    func isVocabularySpelling(_ word: String) -> Bool {
        if !vocabulary.isEmpty, Self.vocabularyWords(vocabulary).contains(word) { return true }
        return learning.dictationWords.contains(word) && mayOffer(word)
    }

    /// What space puts in for `token`, a vocabulary word: your spelling, with a capital you
    /// typed first ("github" -> "GitHub", "Kubectl" stays); nil when that is what you typed.
    static func vocabularySpelling(of token: String, as term: String) -> String? {
        let spelled = matchCase(of: token, onto: term)
        return spelled == token ? nil : spelled
    }

    /// Your vocabulary's first term that starts with `token` (two letters or more) and is
    /// longer, cased as `token` starts.
    func vocabularyCompletion(for token: String) -> String? {
        guard token.count >= 2 else { return nil }
        let lower = token.lowercased()
        if let term = vocabulary.first(where: { $0.count > token.count && $0.lowercased().hasPrefix(lower) }) {
            return Self.matchCase(of: token, onto: term)
        }
        guard let term = learning.dictationWords.first(where: {
            $0.count > token.count && $0.lowercased().hasPrefix(lower) && mayOffer($0)
        }) else { return nil }
        return Self.matchCase(of: token, onto: term)
    }
}
