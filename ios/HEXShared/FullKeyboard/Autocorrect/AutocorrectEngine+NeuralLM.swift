import Foundation

/// Settings › Labs › Smart context autocorrect in autocorrect: which of the neural typing
/// model's answers the decoder may read for a word, and the spellings of a finished word
/// that differ only by an apostrophe, which the model is asked about once the next word
/// follows (`FullKeyboardEngine+NeuralLM`).
@MainActor
extension AutocorrectEngine {
    /// The model's odds for the word `token` ending `before`, when they are ready for exactly
    /// the text before it and the field is one it may read. Nil decides as without the model.
    func neuralSnapshot(before: String?, token: String) -> TypingLMSnapshot? {
        guard typingLMReadsField, let typingLM, let before, before.hasSuffix(token) else { return nil }
        return typingLM.snapshot(leftContext: String(before.dropLast(token.count)))
    }

    /// The commonest stem a possessive is offered for (-ln P in the typing model): about the
    /// 20,000 commonest words.
    static let possessiveStemCost = 13.0

    /// English spellings of `word` with an apostrophe its letters leave out: the contraction
    /// the same letters spell ("were" and "we're", "its" and "it's"), and the possessive of a
    /// plural-looking word ("users" and "user's"). Only candidates: the neural model decides,
    /// with the word after, whether one was meant.
    func apostropheAlternates(for word: String) -> [String] {
        let lower = word.lowercased()
        guard language.usesEnglishFixes, word.count >= 3, !word.contains("'"), word.allSatisfy(\.isLetter) else { return [] }
        var out: [String] = []
        for group in Self.contextGroups where group.contains(where: { $0.lowercased() == lower }) {
            out += group.filter { $0.contains("'") && $0.replacingOccurrences(of: "'", with: "").lowercased() == lower }
        }
        if out.isEmpty, lower.count >= 4, lower.hasSuffix("s"), !lower.hasSuffix("ss"),
           let model = contextModel ?? decoder?.model, model.language == language.rawValue,
           let stem = model.index(of: String(lower.dropLast())), model.unigramCost(stem) <= Self.possessiveStemCost {
            out.append(String(lower.dropLast()) + "'s")
        }
        return out.filter { mayOffer($0) }
    }
}