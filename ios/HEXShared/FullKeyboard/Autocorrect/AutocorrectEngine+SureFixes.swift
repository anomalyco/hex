import UIKit

/// Two fixes the taps alone can't decide, each kept to cases with nothing to weigh against it:
/// a misspelling typed as it was meant, which only the dictionary can name, and the word
/// before a "/", where what looks like a slip may as well be a path or a name in code.
@MainActor
extension AutocorrectEngine {
    /// The rarest word (-ln P in the typing model) a spelling fix may put in: about the
    /// 30,000 commonest.
    static let spellingFixCost = 14.0
    /// The shortest word a spelling fix touches.
    static let spellingFixLength = 8
    /// The most a reading's taps may cost (nats above each tap's own key) for "/" to take it:
    /// taps that landed near enough the keys of the fix to have meant them.
    static let slashTapCost = 3.0

    /// A misspelling the fingers typed as it was meant ("independant", "irrelivant"), which
    /// Spatial autocorrect can't reach: the letter meant is nowhere near the one typed, so
    /// nothing on these keys reads as a word. Then, and only then (`ownReplacement` asks
    /// when the decoder has no reading at all), the dictionary's first guess is taken when
    /// it is the same length with one letter changed or two swapped, starts as the word
    /// typed does, and is a common word of the typing model too. Only a word of eight
    /// letters or more that nothing knows, standing by itself (after a space, a new line or
    /// an opening mark), and not one given a capital by hand: shorter words and names have
    /// too many such neighbours ("Fadil" and "fail", "Casilda" and "casilla"), and a letter
    /// added or dropped is the decoder's to weigh.
    func spellingFix(for token: String) -> String? {
        let lower = token.lowercased()
        guard token.count >= Self.spellingFixLength, !token.contains("'"), let model = decoder?.model,
              model.language == language.rawValue, model.index(of: lower) == nil, !knowsAsTyped(token),
              properNoun(for: token) == nil else { return nil }
        let before = beforeInput ?? ""
        guard before.hasSuffix(token), before.dropLast(token.count).last.map({ $0.isWhitespace || "([{\"'".contains($0) }) ?? true else { return nil }
        if token.first?.isUppercase == true, !Self.startsSentence(before: before, token: token) { return nil }
        let guesses = checker.guesses(for: token)
        spellingGuesses = (token, guesses)
        guard let first = guesses.first, let raw = usableGuess(first, typed: token, among: guesses), !raw.contains(" ") else { return nil }
        let candidate = raw.lowercased()
        guard candidate.count == lower.count, candidate.first == lower.first, let index = model.index(of: candidate),
              model.unigramCost(index) <= Self.spellingFixCost,
              Self.singleEditKeyboardCost(from: lower, to: candidate, language: layoutLanguage, letters: layoutLetters) != nil,
              mayOffer(raw, after: Self.previousWord(before, token: token)) else { return nil }
        return cased(raw, typed: token)
    }

    /// What "/" puts in place of the word before it, if anything ("teh/the" becomes
    /// "the/the"). A slash joins alternatives ("and/or") but also paths, repositories and
    /// names in code, whose parts are not words and must stay as typed ("src/main",
    /// "octocat/hello"), so only a sure fix of a word nothing knows, standing by itself:
    /// - in a plain text field (never a URL, email or search field);
    /// - a word `currentToken` reads (none after a dot, a slash, a digit, "@", "#", "_", "-"
    ///   or ":"), that begins its run of text: after a space, a new line or an opening mark;
    /// - no word of the dictionary, the model, yours, or shorthand, and one you never kept;
    /// - the fix is one word, and either differs only in capitals, accents or an apostrophe
    ///   ("dont" -> "don't", "tambien" -> "también"), is your own learned fix or English's
    ///   table of unambiguous ones ("teh" -> "the"), or is a reading whose taps landed near
    ///   enough its letters to have meant them (`slashTapCost`): never a missed space, a
    ///   letter added, dropped or swapped, or a letter squarely on another key.
    func replacementBeforeSlash(
        beforeInput: String?, field: KeyboardFieldKind, autocorrectionType: UITextAutocorrectionType?
    ) -> (original: String, replacement: String)? {
        guard field == .text, autocorrectionType != .no, isEnabled, hasWords, let before = beforeInput,
              let token = Self.currentToken(in: before), token.count >= 2 else { return nil }
        let lead = before.dropLast(token.count).last
        guard lead.map({ $0.isWhitespace || "([{\"'".contains($0) }) ?? true else { return nil }
        let lower = token.lowercased()
        guard !suppressedInSession.contains(lower), !learning.rejected.contains(lower), !learnedWords.contains(lower),
              !Self.shorthandAllowlist.contains(lower), !knowsAsTyped(token), properNoun(for: token) == nil,
              workingPartner?.knowsAsTyped(token) != true else { return nil }
        if let model = contextModel ?? decoder?.model, model.language == language.rawValue, model.index(of: lower) != nil { return nil }
        self.beforeInput = before
        partner?.beforeInput = before
        // A slash's fix is judged by its taps against the typing model's own costs
        // (`isSureBeforeSlash`): the neural model stays out of this one decision.
        let reads = typingLMReadsField
        typingLMReadsField = false
        defer { typingLMReadsField = reads }
        guard let fix = cautiousReplacement(for: token), !fix.contains(" "), isSureBeforeSlash(fix, for: token) else { return nil }
        return (token, fix)
    }

    private func isSureBeforeSlash(_ fix: String, for token: String) -> Bool {
        let lower = token.lowercased()
        let fixed = fix.lowercased()
        func bare(_ text: String) -> String { TypingDecoder.withoutAccents(text.replacingOccurrences(of: "'", with: "")) }
        if bare(fixed) == bare(lower) { return true }
        if learning.typos[lower]?.lowercased() == fixed { return true }
        if language.usesEnglishFixes, Self.unambiguousFixes[lower]?.lowercased() == fixed { return true }
        // This language's own reading of the taps, when they landed that near its letters.
        guard lastFixLanguage == language, let decoder, let decision = decoderDecision(for: token),
              decision.replacement?.lowercased() == fixed,
              let reading = decision.readings.first(where: { $0.text.lowercased() == fixed }) else { return false }
        let previous = Self.previousWord(beforeInput ?? "", token: token)
        let prior = decoder.model.cost(of: fixed, after: previous) ?? decoder.parameters.userWordCost
        return reading.cost - decoder.parameters.lmWeight * prior <= Self.slashTapCost
    }
}