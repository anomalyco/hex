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

    /// The neural model's next words after `leftContext`, when it may be read there: whole
    /// words the typing model knows, offered and spelled as a strip's next-word slots spell
    /// them, likeliest first. Empty decides as without the model (the caller falls back to
    /// `.hextm` and its own common words).
    ///
    /// Every candidate is checked twice over: the typing model must know the word (`index`),
    /// so a piece or a name the language doesn't have never shows, and the snapshot must have
    /// single-token odds for the word itself (`logProb` with its rarity), which drops a token
    /// that mostly begins longer words ("con", "mart") and any word of several tokens.
    func neuralNextWords(
        after leftContext: String, previous: String?, model: TypingDecoderModel? = nil, limit: Int = 3
    ) -> [String] {
        guard typingLMReadsField, limit > 0, let typingLM,
              let snapshot = typingLM.snapshot(leftContext: leftContext),
              let model = model ?? contextModel ?? decoder?.model,
              model.language == language.rawValue else { return [] }
        var out: [String] = []
        for candidate in snapshot.allTopWords where out.count < limit {
            let word = stripSpelling(of: nextWordCase(candidate.text, model: model))
            guard !word.isEmpty, word.count <= 24, word.allSatisfy({ $0.isLetter || $0 == "'" }),
                  let index = model.index(of: word.lowercased()),
                  snapshot.logProb(of: word, rarity: model.unigramCost(index)) != nil,
                  mayOffer(word, after: previous),
                  !out.contains(where: { $0.caseInsensitiveCompare(word) == .orderedSame }) else { continue }
            out.append(word)
        }
        return out
    }

    /// `word` in the case a next-word slot shows it: a capital that only a sentence's start put
    /// on a word the typing model spells lowercase ("The" for "the") comes out lowercase, as
    /// the model's own words do; names and your own words keep theirs. English's "I" and its
    /// contractions are the one word a sentence's start doesn't explain (and "i" is a word of
    /// its own in Polish, Italian and Norwegian).
    private func nextWordCase(_ word: String, model: TypingDecoderModel) -> String {
        if language.usesEnglishFixes {
            if word == "I" || word == "i" { return "I" }
            if word.hasPrefix("i'") { return "I" + word.dropFirst() }
        }
        guard word.count > 1, word.first?.isUppercase == true else { return word }
        let lower = word.lowercased()
        return model.index(of: lower) != nil ? lower : word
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