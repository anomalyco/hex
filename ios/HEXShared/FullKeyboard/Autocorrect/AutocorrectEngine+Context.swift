import UIKit

/// English words chosen by the words around them rather than as typos: the same letters
/// with and without an apostrophe ("id" or "I'd", "were" or "we're", "well" or "we'll",
/// "its" or "it's"), and words that sound alike ("your", "there", "then").
@MainActor
extension AutocorrectEngine {
    static let contextGroups: [[String]] = [
        ["id", "I'd"], ["ill", "I'll"], ["hell", "he'll"], ["shell", "she'll"],
        ["wed", "we'd"], ["lets", "let's"], ["well", "we'll"], ["were", "we're"],
        ["its", "it's"], ["your", "you're"], ["there", "their", "they're"], ["then", "than"],
    ]

    /// The typing model's word pairs barely spell contractions (its books split "I'd" into
    /// "I" and "'d"), so a contraction is scored as the words it stands for.
    static let contractionWords: [String: [[String]]] = [
        "i'd": [["i", "would"], ["i", "had"]], "i'll": [["i", "will"]], "he'll": [["he", "will"]],
        "she'll": [["she", "will"]], "we'd": [["we", "would"], ["we", "had"]], "let's": [["let", "us"]],
        "we'll": [["we", "will"]], "we're": [["we", "are"]], "it's": [["it", "is"], ["it", "has"]],
        "you're": [["you", "are"]], "they're": [["they", "are"]],
    ]

    private static let contextGroupOf: [String: [String]] = {
        var out: [String: [String]] = [:]
        for group in contextGroups { for word in group { out[word.lowercased()] = group } }
        return out
    }()

    static let contextMargin = (previous: 3.0, retroactive: 3.0)
    static let contextLetterMargin = (previous: 6.0, retroactive: 3.0)
    private static let contextUnknownCost = 15.0
    private static let contextSentenceStart = 3.0
    private static let contextMissingFollower = 5.0
    private static let contextRichFollowers: Set<String> = ["will", "would", "had", "us"]

    /// Inverted nominative subjects that follow auxiliaries in questions ("Were you", "Will we"),
    /// never a contraction whose subject is already bound ("*we're you", "*we'll we").
    private static let invertedSubjects: Set<String> = ["i", "you", "he", "she", "we", "they"]

    /// Determiners and subjects that start past-tense "Were …?" questions ("Were the doors…",
    /// "Were there any…", "Were your…") rather than "We're …".
    private static let wereQuestionFollowers: Set<String> = [
        "you", "they", "we", "there", "these", "those", "the", "your", "their",
        "his", "her", "my", "our", "any", "both", "some", "many", "two", "three",
    ]

    /// Sentence-initial discourse continuations after "Well …" ("Well then", "Well no",
    /// "Well actually") when typed without a comma.
    private static let wellDiscourseFollowers: Set<String> = [
        "yes", "no", "yeah", "nope", "nah", "ok", "okay", "then", "now", "maybe",
        "anyway", "actually", "honestly", "obviously", "clearly", "basically", "technically", "apparently", "though",
    ]

    /// Prepositions, articles, and possessives before a noun or possessive ("in its place",
    /// "the id", "my shell"), where a finite pronoun contraction cannot stand.
    private static let leftContractionBlockers: Set<String> = [
        "in", "on", "at", "of", "with", "by", "from", "into", "within", "without",
        "during", "despite", "the", "a", "an", "my", "your", "his", "her", "our",
        "their", "its", "these", "those",
        // A modal or infinitival marker takes a bare verb, never a second finite
        // subject+verb contraction ("will wed her", "can well imagine", "to wed").
        "can", "could", "will", "would", "shall", "should", "may", "might", "must", "to",
    ]

    /// Whether `token`, at the end of `before`, starts a sentence.
    static func startsSentence(before: String, token: String) -> Bool {
        let rest = before.hasSuffix(token) ? String(before.dropLast(token.count)) : before
        return AutoCapitalization.shouldCapitalize(mode: .sentences, before: rest, hasText: true)
    }

    private static func calibratedPairCost(of word: String, after previous: String?, model: TypingDecoderModel) -> Double {
        model.calibratedPairCost(of: word, after: previous, unknownCost: contextUnknownCost)
    }

    /// Forward (single-word, `next == nil`) context cost with internal contraction bigram `u2 | u1`.
    private func forwardContextCost(_ word: String, previous: String?, startsSentence: Bool, model: TypingDecoderModel) -> Double {
        let lower = word.lowercased()
        let expanded = Self.contractionWords[lower]
        var best = Double.infinity
        for words in expanded ?? [[lower]] {
            var cost = Self.calibratedPairCost(of: words[0], after: previous, model: model)
            for k in words.indices.dropFirst() {
                cost += Self.calibratedPairCost(of: words[k], after: words[k - 1], model: model)
            }
            best = min(best, cost)
        }
        return expanded != nil && startsSentence ? best - Self.contextSentenceStart : best
    }

    /// Token-normalized retroactive (`t-1` once `next` is known) cost with boundary safety gates.
    private func retroactiveContextCost(
        candidate: String,
        literalLower: String,
        isLiteral: Bool,
        sameLetters: Bool,
        previous: String?,
        next: String,
        startsSentence: Bool,
        trustsYou: Bool = false,
        model: TypingDecoderModel
    ) -> Double? {
        let cl = candidate.lowercased()
        guard let expanded = Self.contractionWords[cl] else {
            let cost = Self.calibratedPairCost(of: cl, after: previous, model: model)
                + Self.calibratedPairCost(of: next, after: cl, model: model)
            if !isLiteral, !sameLetters {
                let hasBoundary = model.hasPair(cl, next) || (previous.map { model.hasPair($0, cl) } ?? false)
                guard hasBoundary else { return nil }
            }
            return cost
        }
        if !isLiteral {
            if let previous, Self.leftContractionBlockers.contains(previous) { return nil }
            if literalLower == "wed", cl == "we'd", let previous, model.hasPair(previous, "wed") { return nil }
            if literalLower == "were", cl == "we're", startsSentence, Self.wereQuestionFollowers.contains(next) { return nil }
            if literalLower == "well", cl == "we'll", startsSentence, Self.wellDiscourseFollowers.contains(next) { return nil }
        }
        var best = Double.infinity
        var matchedAny = false
        for words in expanded where words.count == 2 {
            let u1 = words[0], u2 = words[1]
            if !isLiteral {
                if literalLower == "wed", cl == "we'd", u2 == "had", next == "to" { continue }
                if u2 != "is", u2 != "has", Self.invertedSubjects.contains(next) { continue }
                let leftOK = startsSentence || (previous.map { model.hasPair($0, u1) } ?? false)
                let rightOK = model.hasPair(u2, next)
                    || (!Self.contextRichFollowers.contains(u2)
                        && Self.calibratedPairCost(of: next, after: u2, model: model) < Self.calibratedPairCost(of: next, after: literalLower, model: model))
                guard (leftOK && rightOK) || trustsYou else { continue }
                if literalLower == "well" || literalLower == "hell" {
                    let rightGain = Self.calibratedPairCost(of: next, after: literalLower, model: model)
                        - Self.calibratedPairCost(of: next, after: u2, model: model)
                    guard rightGain >= 1.35 else { continue }
                }
            }
            var cost = Self.calibratedPairCost(of: u1, after: previous, model: model)
                + Self.calibratedPairCost(of: next, after: u2, model: model)
            if isLiteral || !sameLetters {
                cost += Self.calibratedPairCost(of: u2, after: u1, model: model)
            }
            if Self.contextRichFollowers.contains(u2), !model.hasPair(u2, next) {
                cost += Self.contextMissingFollower
            }
            if startsSentence {
                cost -= Self.contextSentenceStart
            }
            if cost < best {
                best = cost
                matchedAny = true
            }
        }
        return matchedAny ? best : nil
    }

    /// Your own fixes' lean (Learn how I type) at or above which the words around an apostrophe
    /// word need no attested pair: the words' costs and your lean decide alone.
    private static let trustedApostropheLean = 1.0

    /// The word of `word`'s group (`contextGroups`) that the words around it make clearly
    /// likelier, cased as `word` is, or nil to keep it. English only, with the layout's
    /// model, and never a word you kept or Hex learned not to change. Your own fixes between
    /// a word and its apostrophe spelling ("its" and "it's") lean the choice their way
    /// (`TypingLearning.apostropheLean`); one keep there no longer blocks the word for good.
    func contextChoice(for word: String, previous: String?, next: String?, startsSentence: Bool = false) -> String? {
        guard isEnabled, language.usesEnglishFixes, let model = contextModel ?? decoder?.model,
              model.language == language.rawValue,
              let group = Self.contextGroupOf[word.lowercased()] else { return nil }
        let lower = word.lowercased()
        let leansByHistory = TypingLearning.apostropheKey(lower) != nil
        guard !suppressedInSession.contains(lower), !learning.rejected.contains(lower),
              leansByHistory || !learnedWords.contains(lower),
              !lexiconTerms.contains(where: { $0.lowercased() == lower }), vocabularyTerm(for: word) == nil else { return nil }

        if let next {
            var bestChoice: (word: String, gain: Double)?
            for other in group where other.lowercased() != lower {
                let sameLetters = other.replacingOccurrences(of: "'", with: "").lowercased()
                    == lower.replacingOccurrences(of: "'", with: "")
                let lean = learning.apostropheLean(from: lower, to: other.lowercased())
                guard let own = retroactiveContextCost(
                    candidate: word, literalLower: lower, isLiteral: true, sameLetters: sameLetters,
                    previous: previous, next: next, startsSentence: startsSentence, model: model
                ), let cand = retroactiveContextCost(
                    candidate: other, literalLower: lower, isLiteral: false, sameLetters: sameLetters,
                    previous: previous, next: next, startsSentence: startsSentence,
                    trustsYou: lean >= Self.trustedApostropheLean, model: model
                ) else { continue }
                let gain = own - cand + lean
                let undoingContraction = sameLetters && Self.contractionWords[lower] != nil && Self.contractionWords[other.lowercased()] == nil
                let margin = undoingContraction ? 1.5 : (sameLetters ? Self.contextMargin.retroactive : Self.contextLetterMargin.retroactive)
                if gain >= margin, gain > (bestChoice?.gain ?? -.infinity) {
                    bestChoice = (other, gain)
                }
            }
            guard let bestChoice else { return nil }
            return Self.matchContextCase(of: word, onto: bestChoice.word)
        }

        // Ambiguous words wait for the next word when nothing precedes them ("Were you…",
        // "Well done", "Hell no", "Wed morning"), and require an attested left pair mid-sentence.
        if ["were", "well", "hell", "wed", "shell"].contains(lower), previous == nil { return nil }
        guard lower != "were" else { return nil }
        if lower == "wed", let previous, model.hasPair(previous, "wed") { return nil }
        if let previous, Self.leftContractionBlockers.contains(previous), Self.contractionWords[lower] == nil {
            return nil
        }
        let own = forwardContextCost(word, previous: previous, startsSentence: startsSentence, model: model)
        var best: (word: String, cost: Double)?
        for other in group where other.lowercased() != lower {
            let lean = learning.apostropheLean(from: lower, to: other.lowercased())
            if let expanded = Self.contractionWords[other.lowercased()], let previous, lean < Self.trustedApostropheLean {
                guard expanded.contains(where: { model.hasPair(previous, $0[0]) }) else { continue }
            }
            let cost = forwardContextCost(other, previous: previous, startsSentence: startsSentence, model: model) - lean
            if cost < best?.cost ?? .infinity { best = (other, cost) }
        }
        guard let best else { return nil }
        let sameLetters = best.word.replacingOccurrences(of: "'", with: "").lowercased()
            == lower.replacingOccurrences(of: "'", with: "")
        let margin = sameLetters ? Self.contextMargin.previous : Self.contextLetterMargin.previous
        guard own - best.cost >= margin else { return nil }
        return Self.matchContextCase(of: word, onto: best.word)
    }

    /// `target` cased as `word` reads: a capital first letter carries over (a sentence's
    /// start), except the "I" of "I'd" or "I'll", which comes off ("I'd" to "id").
    private static func matchContextCase(of word: String, onto target: String) -> String {
        let startsWithI = word.hasPrefix("I'") && word.dropFirst(2).allSatisfy(\.isLowercase)
        guard let first = word.first, first.isUppercase, !startsWithI, let t = target.first else { return target }
        return t.uppercased() + target.dropFirst()
    }

    /// The word before the one being finished, revised now that `next` follows it: "well
    /// see" becomes "we'll see", as Apple's keyboard decides at the next word. `before` is
    /// the text up to the end of `word`. Nil to leave it.
    func revision(of word: String, before: String, next: String, field: KeyboardFieldKind, autocorrectionType: UITextAutocorrectionType?) -> String? {
        guard field.takesWords, autocorrectionType != .no, hasWords, word.count >= 2 else { return nil }
        let isAllCaps = word == word.uppercased() && word != word.lowercased() && !word.hasPrefix("I'")
        guard !isAllCaps, let nextWord = next.split(separator: " ").first.map(String.init) else { return nil }
        let previous = Self.previousWord(before, token: word)
        lastRevisionLanguage = language
        if let fixed = bilingualRevision(of: word, before: before, next: nextWord) { return fixed }
        if let (fixed, into) = accentRevision(of: word, before: before, next: nextWord) { lastRevisionLanguage = into; return fixed }
        guard let choice = contextChoice(
            for: word, previous: previous, next: nextWord.lowercased(),
            startsSentence: Self.startsSentence(before: before, token: word)
        ), mayOffer(choice, after: previous) else { return nil }
        return addsCapitals || word.first?.isUppercase == true ? choice : choice.lowercased()
    }
}
