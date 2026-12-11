import Foundation

/// A word-level dictation change with how often you made it. Holds at most three words a
/// side and a word of context on each, never the dictation itself.
nonisolated struct TypingJournalDictationFix: Codable, Equatable, Sendable {
    var kind: DictationEditPair.Kind
    /// As the speech model heard it.
    var heard: String
    /// As Hex inserted it, after cleanup, formatting, spelling, and learned fixes.
    var inserted: String
    /// As you left it.
    var meant: String
    var count: Int
    /// Times you showed this fix is wrong: you kept the heard words in a dictation you
    /// corrected, changed the fix back, or fixed the other way round.
    var contradictions: Int
    var before: String?
    var after: String?
    var lastAt: TimeInterval
    /// The language it was dictated in (`LanguageLearning.dictationCode`); nil for a journal
    /// written before fixes carried one, and for a fix made in more than one language.
    var language: String? = nil

    var isSubstitution: Bool { kind == .substituted || kind == .redictated }

    /// Folds one dictation into the records: contradictions first-hand from what you kept
    /// or took back, then a count for each pair.
    static func merging(
        _ result: DictationEditResult,
        into records: [TypingJournalDictationFix],
        at now: TimeInterval,
        language: String? = nil
    ) -> [TypingJournalDictationFix] {
        var records = records
        for pair in result.pairs {
            let heardKey = DictationText.phraseKey(pair.heard)
            let insertedKey = DictationText.phraseKey(pair.inserted)
            if pair.kind == .substituted || pair.kind == .redictated {
                // Putting back what was heard, or a case change that isn't a capital, teaches nothing.
                guard pair.meant != pair.heard,
                      heardKey != DictationText.phraseKey(pair.meant) || pair.meant.contains(where: \.isUppercase)
                else { continue }
            }
            if let index = records.firstIndex(where: {
                $0.kind == pair.kind && $0.meant == pair.meant
                    && DictationText.phraseKey($0.heard) == heardKey
                    && DictationText.phraseKey($0.inserted) == insertedKey
            }) {
                records[index].count += 1
                records[index].lastAt = now
                records[index].before = pair.before
                records[index].after = pair.after
                // Fixed in two languages: it belongs to every one of them.
                if records[index].language != language { records[index].language = nil }
            } else {
                records.append(TypingJournalDictationFix(
                    kind: pair.kind, heard: pair.heard, inserted: pair.inserted, meant: pair.meant,
                    count: 1, contradictions: 0, before: pair.before, after: pair.after, lastAt: now,
                    language: language
                ))
            }
        }

        for index in records.indices where records[index].isSubstitution {
            if contradicts(result, records[index]) {
                records[index].contradictions += 1
            }
        }

        if records.count > TypingJournalSnapshot.dictationFixLimit {
            let drop = records.indices
                .sorted { (records[$0].count, records[$0].lastAt) < (records[$1].count, records[$1].lastAt) }
                .prefix(records.count - TypingJournalSnapshot.dictationFixLimit)
            for index in drop.sorted(by: >) { records.remove(at: index) }
        }
        return records
    }

    private static func contradicts(_ result: DictationEditResult, _ fix: TypingJournalDictationFix) -> Bool {
        let heardKey = DictationText.phraseKey(fix.heard)
        let meantKey = DictationText.phraseKey(fix.meant)
        let heardRun = heardKey.split(separator: " ").map(String.init)
        if heardKey != meantKey, result.keptHeard.contains(where: { $0.containsRun(heardRun) }) {
            return true
        }
        for pair in result.pairs where pair.kind == .substituted || pair.kind == .redictated {
            let pairHeard = DictationText.phraseKey(pair.heard)
            let pairInserted = DictationText.phraseKey(pair.inserted)
            let pairMeant = DictationText.phraseKey(pair.meant)
            // Hex applied this fix and you changed it to something else (not just extended
            // it, as with a possessive).
            let pairLetters = DictationText.letters(pair.meant)
            let fixLetters = DictationText.letters(fix.meant)
            let extended = pairLetters.count > fixLetters.count && pairLetters.hasPrefix(fixLetters)
            let changedFix = pairHeard == heardKey && pairInserted == meantKey && pair.meant != fix.meant && !extended
            // You fixed it the other way round.
            let reversed = pairMeant == heardKey && pairMeant != meantKey
                && (pairInserted == meantKey || pairHeard == meantKey)
            if changedFix || reversed { return true }
        }
        return false
    }
}

nonisolated struct TypingJournalDictationOutcome: Codable, Equatable, Sendable {
    var outcome: DictationOutcome
    var words: Int
    var changedWords: Int
    var at: TimeInterval
}

/// A word-level typing fix as Typing insights lists it under Words you fix most.
nonisolated struct TypingJournalFix: Identifiable, Equatable, Sendable {
    var typed: String
    var final: String
    var count: Int

    var id: String { "\(typed)\u{0}\(final)" }
    var label: String { "\(typed) → \(final)" }
}

extension TypingJournalSnapshot {
    /// Word fixes counted under Words you fix most in Typing insights, most frequent first.
    var typingFixes: [TypingJournalFix] {
        struct Pair: Hashable {
            let typed: String
            let final: String
        }
        var counts: [Pair: Int] = [:]
        for correction in corrections where correction.isTypingFix {
            counts[Pair(typed: correction.typed, final: correction.final), default: 0] += 1
        }
        return counts
            .map { TypingJournalFix(typed: $0.key.typed, final: $0.key.final, count: $0.value) }
            .sorted { $0.count == $1.count ? $0.label < $1.label : $0.count > $1.count }
    }

    /// Fixes Hex applies to dictation, before the ones you switched off.
    var learnedDictationFixes: [DictationLearnedFix] {
        DictationLearningRule.learned(from: dictationFixes)
    }

    /// Every language's learned fixes, one per id: with Learn each language separately on, a
    /// fix made only in one language is listed too, and one made in two is listed once. A
    /// journal with no tagged fixes is the shared list.
    func learnedDictationFixesByLanguage() -> [DictationLearnedFix] {
        let languages = Set(dictationFixes.compactMap(\.language))
        guard !languages.isEmpty else { return learnedDictationFixes }
        var fixes: [DictationLearnedFix] = []
        var seen: Set<String> = []
        for language in languages.sorted() {
            for fix in DictationLearningRule.learned(
                from: dictationFixes.filter { $0.language == nil || $0.language == language }
            ) where seen.insert(fix.id).inserted {
                fixes.append(fix)
            }
        }
        return fixes
    }

    /// `language` keeps a dictation's fixes to those made in it and the ones never tagged
    /// (`Learn each language separately`); nil keeps every language's.
    func dictationCorrections(disabled: Set<String>, language: String? = nil) -> [DictationCorrection] {
        let fixes = if let language {
            DictationLearningRule.learned(from: dictationFixes.filter { $0.language == nil || $0.language == language })
        } else {
            learnedDictationFixes
        }
        return fixes.filter { !disabled.contains($0.id) }.map(\.correction)
    }

    func count(of outcome: DictationOutcome) -> Int {
        dictationOutcomes.reduce(0) { $0 + ($1.outcome == outcome ? 1 : 0) }
    }
}

/// What the keys learn from your corrections: typos you fix the same way, and
/// autocorrections you keep turning down.
nonisolated struct TypingLearning: Equatable, Sendable {
    static let minimumCount = 2

    /// Lowercased typo → the word you fixed it to, at least twice and only that way.
    var typos: [String: String] = [:]
    /// Lowercased words you explicitly kept as typed (undoing autocorrect with
    /// backspace, or tapping what you typed); autocorrect never rewrites them again.
    var rejected: Set<String> = []
    /// Single-word spellings proven across dictations, carried over to typing.
    var dictationWords: [String] = []
    /// How far your own fixes lean a word the same letters spell with and without an
    /// apostrophe (`apostropheWords`) toward the apostrophe, in nats: ln((times you ended
    /// with the apostrophe + 1) / (times you ended without + 1)), keyed by its plain letters
    /// ("its"). Read through `apostropheLean(from:to:)`.
    var apostropheLeans: [String: Double] = [:]

    /// The plain letters of `AutocorrectEngine.contextGroups`' apostrophe pairs ("its" for
    /// its and it's). Their fixes and undos lean the choice (`apostropheLeans`) instead of
    /// blocking the word: you mean "its" in some sentences and "it's" in others.
    static let apostropheWords: Set<String> = ["id", "ill", "hell", "shell", "wed", "lets", "well", "were", "its"]
    static let maximumApostropheLean = 4.0

    /// `word` lowercased without its apostrophes when it is one of `apostropheWords`.
    static func apostropheKey(_ word: String) -> String? {
        let key = word.lowercased().filter { $0 != "'" && $0 != "’" }
        return apostropheWords.contains(key) ? key : nil
    }

    /// Your lean from `from`, the plain spelling of one of `apostropheWords` ("its"), toward
    /// `to`, its apostrophe spelling ("it's"): positive when you usually end with the
    /// apostrophe, negative when you usually keep it plain, 0 without history. Only that way
    /// round: an "it's" autocorrect made from your "its" was already leaned once, so the next
    /// word alone may take it back ("it's tail" to "its tail").
    func apostropheLean(from: String, to: String) -> Double {
        guard let key = Self.apostropheKey(to), Self.apostropheKey(from) == key,
              !from.contains("'"), !from.contains("’"), to.contains("'") || to.contains("’") else { return 0 }
        return apostropheLeans[key] ?? 0
    }

    static func singleWords(from fixes: [DictationCorrection]) -> [String] {
        var seen = Set<String>()
        var out: [String] = []
        for fix in fixes {
            let word = fix.meant.trimmingCharacters(in: .whitespacesAndNewlines)
            guard word.count >= 2, !word.contains(" "),
                  seen.insert(word.lowercased()).inserted else { continue }
            out.append(word)
        }
        return out
    }

    static func derive(from corrections: [TypingJournalCorrection]) -> TypingLearning {
        // A fix, an undo or a keep between "its" and "it's" counts toward the one you ended with.
        var endings: [String: (apostrophe: Int, plain: Int)] = [:]
        for correction in corrections where correction.kind != .autocorrected && correction.teaches {
            let typed = correction.typed.lowercased().replacingOccurrences(of: "’", with: "'")
            let final = correction.final.lowercased().replacingOccurrences(of: "’", with: "'")
            guard typed != final, let key = apostropheKey(final), apostropheKey(typed) == key else { continue }
            if final.contains("'") { endings[key, default: (0, 0)].apostrophe += 1 } else { endings[key, default: (0, 0)].plain += 1 }
        }
        let leans = endings.mapValues { counts in
            min(maximumApostropheLean, max(-maximumApostropheLean, log(Double(counts.apostrophe + 1) / Double(counts.plain + 1))))
        }

        var rejections: [String: Int] = [:]
        for correction in corrections where correction.kind == .undone || correction.kind == .keptTyped {
            let final = correction.final.lowercased()
            if let key = apostropheKey(final), apostropheKey(correction.typed) == key { continue }
            rejections[final, default: 0] += 1
        }
        let rejected = Set(rejections.filter { $0.key.count >= 3 || $0.value >= minimumCount }.keys)

        // typo → lowercased word → (spelling, count)
        var fixes: [String: [String: (spelling: String, count: Int)]] = [:]
        for correction in corrections where (correction.kind == .retyped || correction.kind == .picked) && correction.teaches {
            let typo = correction.typed.lowercased()
            let word = correction.final.lowercased()
            guard typo.count >= 2, isWord(typo), isWord(word), typo != word,
                  !word.hasPrefix(typo) // a completion, not a fix
            else { continue }
            var entry = fixes[typo, default: [:]][word] ?? (spelling: correction.final, count: 0)
            entry.count += 1
            // Prefer the spelling without a sentence-start capital.
            if correction.final == word { entry.spelling = word }
            fixes[typo, default: [:]][word] = entry
        }

        var typos: [String: String] = [:]
        for (typo, words) in fixes where words.count == 1 && !rejected.contains(typo) {
            guard let only = words.first, only.value.count >= minimumCount,
                  fixes[only.key]?[typo] == nil // you never fixed it the other way round
            else { continue }
            typos[typo] = only.value.spelling
        }
        return TypingLearning(typos: typos, rejected: rejected, apostropheLeans: leans)
    }

    /// Whether a word you erased (`typed`) is plausibly a slip of the one you typed in its place
    /// (`final`), so the pair may teach a fix. Plausible: the same word with other capitals or
    /// an apostrophe ("Im" → "I'm"); or, both two letters or more, starting alike (the same
    /// letter, a neighbouring key, or its first letter missed or one typed before it) and at
    /// most one slip for every four letters of `final` (at least one), where a neighbouring
    /// key, a missing accent, two letters swapped and a doubled or undoubled letter count half
    /// ("Ciry" → "City", "Diaxuss" → "Discuss"). A change of mind ("Sunda" → "Saturday",
    /// "is" → "this") or an unfinished word finished ("reqe" → "request") is no slip.
    /// Neighbours are on `language`'s own layout (`KeyboardLanguage.rawValue`; English when
    /// unknown).
    static func isSlip(typed: String, final: String, language: String? = nil) -> Bool {
        func plain(_ word: String) -> [Character] { Array(word.lowercased().filter { $0 != "'" && $0 != "’" }) }
        let a = plain(typed), b = plain(final)
        if a == b { return true }
        guard a.count >= 2, b.count >= 2, a.allSatisfy(\.isLetter), b.allSatisfy(\.isLetter) else { return false }
        let keys = keyCoordinates[KeyboardLanguage(rawValue: language ?? "") ?? .english] ?? [:]
        func near(_ x: Character, _ y: Character) -> Bool {
            if x == y || base(x) == base(y) { return true }
            guard let p = keys[x], let q = keys[y] else { return false }
            return hypot(p.0 - q.0, p.1 - q.1) <= 1.6
        }
        guard near(a[0], b[0]) || a[0] == b[1] || a[1] == b[0] else { return false }
        return slipCost(a, b, near: near) <= max(1, Double(b.count) / 4)
    }

    /// The weighted edit distance `isSlip` bounds: 0.5 for a neighbouring key or an accent, two
    /// letters swapped, or a doubled letter added or dropped; 1 for any other change.
    private static func slipCost(_ a: [Character], _ b: [Character], near: (Character, Character) -> Bool) -> Double {
        func step(_ s: [Character], _ i: Int) -> Double { i > 0 && s[i] == s[i - 1] ? 0.5 : 1 }
        var d = Array(repeating: Array(repeating: 0.0, count: b.count + 1), count: a.count + 1)
        for i in 1...a.count { d[i][0] = d[i - 1][0] + step(a, i - 1) }
        for j in 1...b.count { d[0][j] = d[0][j - 1] + step(b, j - 1) }
        for i in 1...a.count {
            for j in 1...b.count {
                let substitution = a[i - 1] == b[j - 1] ? 0 : near(a[i - 1], b[j - 1]) ? 0.5 : 1
                var cost = min(d[i - 1][j - 1] + substitution, d[i - 1][j] + step(a, i - 1), d[i][j - 1] + step(b, j - 1))
                if i > 1, j > 1, a[i - 1] == b[j - 2], a[i - 2] == b[j - 1] { cost = min(cost, d[i - 2][j - 2] + 0.5) }
                d[i][j] = cost
            }
        }
        return d[a.count][b.count]
    }

    private static func base(_ c: Character) -> Unicode.Scalar? {
        String(c).decomposedStringWithCanonicalMapping.unicodeScalars.first
    }

    /// Each language's letters on its own layout, for `isSlip`'s neighbouring keys.
    private static let keyCoordinates: [KeyboardLanguage: [Character: (Double, Double)]] = Dictionary(
        uniqueKeysWithValues: KeyboardLanguage.allCases.map { ($0, $0.keyCoordinates()) }
    )

    private static func isWord(_ text: String) -> Bool {
        !text.isEmpty && text.allSatisfy { $0.isLetter || $0 == "'" || $0 == "’" }
    }
}

extension TypingJournalCorrection {
    /// Whether this correction may be counted, listed and learned from: a word you erased and
    /// retyped only when it was a slip of the new one (`TypingLearning.isSlip`), so a change of
    /// mind ("Sunda" → "Saturday") teaches nothing, in a journal written before this check too.
    var teaches: Bool {
        kind != .retyped || TypingLearning.isSlip(typed: typed, final: final, language: language)
    }

    /// Whether this correction counts as a word fix (excluding undone or kept-as-typed
    /// rejections and non-slip retypes) under Words you fix most.
    var isTypingFix: Bool {
        kind != .undone && kind != .keptTyped && teaches
    }
}
