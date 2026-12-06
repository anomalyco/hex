import UIKit

@MainActor
extension AutocorrectEngine {
    // MARK: - Token inspection

    /// Extracts the active word right before the caret, returning `nil` inside URLs, handles, paths, or numbers.
    static func currentToken(in beforeInput: String?) -> String? {
        guard let beforeInput, !beforeInput.isEmpty else { return nil }
        // A word inside inline/fenced code is not prose, even after a space.
        guard beforeInput.filter({ $0 == "`" }).count.isMultiple(of: 2) else { return nil }
        let chunk = beforeInput.reversed().prefix { !$0.isWhitespace }
        guard !chunk.contains(where: { "@#./_:\\`".contains($0) || $0.isNumber }),
              !String(chunk.reversed()).hasPrefix("--") else { return nil }
        var end = beforeInput.endIndex
        var start = end
        while start > beforeInput.startIndex {
            let prev = beforeInput.index(before: start)
            let ch = beforeInput[prev]
            if ch.isLetter || (ch == "'" && prev > beforeInput.startIndex && beforeInput[beforeInput.index(before: prev)].isLetter) {
                start = prev
            } else {
                break
            }
        }
        // Exclude matched closing single quotes around a quoted word (e.g. 'hi' -> "hi").
        if start < end,
           start > beforeInput.startIndex,
           beforeInput[beforeInput.index(before: start)] == "'",
           beforeInput[beforeInput.index(before: end)] == "'" {
            end = beforeInput.index(before: end)
        }
        guard start < end else { return nil }
        // Guard against tokens attached to `@`, `/`, `.`, `#`, `_`, `-`, or digits.
        if start > beforeInput.startIndex {
            let boundary = beforeInput[beforeInput.index(before: start)]
            if boundary == "@" || boundary == "/" || boundary == "." || boundary == "#"
                || boundary == "_" || boundary == "-" || boundary == ":" || boundary == "`"
                || boundary == "\\" || boundary == ">" || boundary.isNumber {
                return nil
            }
        }
        let token = String(beforeInput[start..<end])
        guard token.first?.isLetter == true else { return nil }
        return token
    }

    /// The existing corpus's capitalization shares disambiguate names that also have a
    /// lowercase dictionary sense (Tom, John). Ordinary code nouns like Data do not qualify.
    func isProperName(_ word: String) -> Bool {
        guard language == .english, word.count >= 2, word.first?.isUppercase == true,
              word.dropFirst().allSatisfy(\.isLowercase) else { return false }
        let lower = word.lowercased()
        if let share = HexWordList.bundled("en", "names")?.value(of: lower), share >= 90 { return true }
        if checker.isWordValid(lower) { return false }
        return checker.isWordValid(word) || lexiconTerms.contains(word)
    }

    /// A single intentional Shift boundary is a missed space only when both halves have
    /// independent lexical evidence. Mixed-case code and ordinary title-case nouns stay.
    func properNameSplit(_ token: String, before: String) -> String? {
        guard language == .english, token.first?.isLowercase == true,
              let boundary = token.firstIndex(where: \.isUppercase),
              let model = contextModel ?? decoder?.model, model.language == "en" else { return nil }
        let prefix = String(token[..<boundary]), suffix = String(token[boundary...])
        guard prefix.count >= 2, prefix.allSatisfy(\.isLowercase),
              suffix == "I" || isProperName(suffix),
              let index = model.index(of: prefix), model.unigramCost(index) <= Self.commonWordCost,
              model.index(of: token.lowercased()) == nil,
              !lexiconTerms.contains(token), mayOffer(prefix), mayOffer(suffix, after: prefix) else { return nil }
        let left = before.hasSuffix(token) ? before.dropLast(token.count) : Substring(before)
        guard left.last.map({ $0.isWhitespace }) ?? true,
              !left.contains("`"), Self.currentToken(in: before) == token else { return nil }
        return prefix + " " + suffix
    }

    /// Only unknown title-case forms qualify: valid plurals and names ending in s win
    /// before stripping anything. Ambiguous -ians (nationality plurals) stay literal.
    func properNamePossessive(_ token: String) -> String? {
        guard language == .english, token.count >= 4, token.last == "s",
              !token.hasSuffix("ss"), !token.hasSuffix("ians"), token.first?.isUppercase == true,
              token.dropFirst().allSatisfy(\.isLowercase), !checker.isWordValid(token.lowercased()),
              !lexiconTerms.contains(where: { $0.caseInsensitiveCompare(token) == .orderedSame }),
              // UIKit accepts invented capitalized plurals (Marys, Melanies). An attested
              // whole word still wins; this deliberately preserves the real plural Toms.
              (contextModel ?? decoder?.model)?.index(of: token.lowercased()) == nil,
              HexWordList.bundled("en", "names")?.contains(token.lowercased()) != true else { return nil }
        let stem = String(token.dropLast())
        guard isProperName(stem), mayOffer(stem + "'s"),
              // The lowercase spelling's guesses expose attested names (Lukas), unlike
              // UIKit's title-case validity check, which also accepts generated plurals.
              !checker.guesses(for: token.lowercased()).contains(token) else { return nil }
        return stem + "'s"
    }

    /// A shifted neighbour of I is never repaired at its own boundary. The following
    /// lowercase predicate and an off-centre tap must independently confirm the pronoun.
    func shiftedPronounRepair(_ word: String, next: String, taps: [CGPoint]?, keys: TypingDecoder.Keys?) -> String? {
        guard isEnabled, language == .english, layoutLanguage == .english,
              ["J", "O", "U", "K"].contains(word), next.first?.isLowercase == true,
              !suppressedInSession.contains(word.lowercased()), !learning.rejected.contains(word.lowercased()),
              !learnedWords.contains(word), !lexiconTerms.contains(word),
              let model = contextModel ?? decoder?.model, model.language == "en",
              let taps, taps.count == 1, let keys, let i = keys.centres["i"],
              let literal = keys.centres[Character(word.lowercased())],
              keys.pitch.width > 0, keys.pitch.height > 0 else { return nil }
        let predicates: Set<String> = [
            "am", "was", "have", "had", "think", "know", "want", "need", "will", "would",
            "can", "just", "really", "tried", "rest", "didn't", "don't", "can't",
        ]
        guard predicates.contains(next) else { return nil }
        let expanded = ["didn't": "did", "don't": "do", "can't": "can"][next] ?? next
        guard model.hasPair("i", expanded) else { return nil }
        func distance(_ point: CGPoint) -> Double {
            hypot(Double((taps[0].x - point.x) / keys.pitch.width), Double((taps[0].y - point.y) / keys.pitch.height))
        }
        guard distance(literal) >= 0.2, distance(i) <= 0.85,
              distance(i) - distance(literal) <= 0.35 else { return nil }
        return "I"
    }
}
