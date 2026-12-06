import Foundation

/// Your own words on their way into Hex's learned words without your doing anything
/// (`LearnedWordsStore.recordStood`): a word no dictionary knows that you type as it is and
/// leave to stand, in three keyboard sessions, is one of yours from then on. Space no longer
/// tries to fix it, and a slip of it is read as it ("moonquikl" -> "moonquill") as for a
/// word you kept twice. Letters of any script, with apostrophes inside, in every language
/// whose typing model reads your taps (`readsTaps`).
@MainActor
extension AutocorrectEngine {
    /// Whether `token` has the shape of a word worth learning: three to thirty-two letters of
    /// any script, apostrophes only between letters (the text's are straight here), not all
    /// capitals (an acronym space leaves alone anyway) and no letter three times running
    /// ("soooo", "ayeee" are how it felt, not words).
    static func hasOwnWordShape(_ token: String) -> Bool {
        let characters = Array(token)
        guard (3...32).contains(characters.count), characters.first?.isLetter == true, characters.last?.isLetter == true else { return false }
        var run = 1
        for (i, c) in characters.enumerated() {
            guard c.isLetter || (c == "'" && characters[i - 1].isLetter) else { return false }
            guard i > 0 else { continue }
            run = c.lowercased() == characters[i - 1].lowercased() ? run + 1 : 1
            if run >= 3 { return false }
        }
        return token != token.uppercased() || token == token.lowercased()
    }

    /// Whether this language's typing model reads your taps (Spatial autocorrect). Only then
    /// does a word left standing say much: a slip of a word Hex knows would have been
    /// corrected. Without one the commonest words' slips stand every time ("sknl" for
    /// "sono"), so nothing is learned unasked there; keeping a word over a correction still
    /// teaches it.
    var readsTaps: Bool { decoder?.model.language == language.rawValue }

    /// Whether `token`, typed as it is, may be one of your own words Hex doesn't know yet:
    /// autocorrect is on with words for this language and reads your taps (`readsTaps`), the
    /// word has the shape of one (`hasOwnWordShape`), and nothing knows it: not the
    /// dictionary (in lowercase or as a name), the typing model or its spellings, the
    /// bilingual partner, chat shorthand, your Contacts, text replacements, vocabulary,
    /// dictation fixes or learned words. With an apostrophe inside, nothing may know its
    /// longest part either: an elision or a contraction of a known word ("l'effet",
    /// "d'animation", "y'all") is no new word, while "d'artagnan" is.
    func isOwnWordCandidate(_ token: String) -> Bool {
        guard isEnabled, hasWords, readsTaps, Self.hasOwnWordShape(token) else { return false }
        let lower = token.lowercased()
        guard !knows(token), workingPartner?.knows(token) != true, textReplacement(before: token) == nil,
              !learning.rejected.contains(lower), learning.typos[lower] == nil else { return false }
        if token.contains("'") {
            let parts = token.split(separator: "'" as Character).map(String.init)
            guard let part = parts.max(by: { $0.count < $1.count }), part.count >= 3,
                  !knows(part), workingPartner?.knows(part) != true else { return false }
        }
        return true
    }

    /// `knowsAsTyped`, or the word in lowercase or with its first capital (a name), or the
    /// typing model's.
    private func knows(_ token: String) -> Bool {
        let lower = token.lowercased()
        // The dictionary first: it answers for nearly every word typed, from its cache.
        if checker.isWordValid(token) || checker.isWordValid(lower) { return true }
        if let first = lower.first, checker.isWordValid(first.uppercased() + lower.dropFirst()) { return true }
        if let model = contextModel ?? decoder?.model, model.language == language.rawValue,
           model.index(of: lower) != nil || modelSpelling(of: lower) != nil { return true }
        return knowsAsTyped(token) || vocabularyTerm(for: token) != nil
    }

    /// Whether the dictionary's guesses for `lower` include a word one edit away (a letter
    /// changed, added, dropped or two swapped), whatever accents either leaves out: then it
    /// is more likely a slip of that word than a word of yours, and only keeping it over a
    /// correction teaches it. "Moonquill" and "zephyrterm" have no such neighbour;
    /// "definitly", "recieve" and "nazkonalita" (for "nazionalità") do.
    func looksLikeASlip(_ lower: String) -> Bool {
        func bare(_ text: String) -> String {
            // ł has no decomposition (`samePolishLetterIgnoringDiacritics`).
            text.folding(options: .diacriticInsensitive, locale: nil).replacingOccurrences(of: "ł", with: "l")
        }
        let stripped = lower.replacingOccurrences(of: "'", with: "")
        let typed = bare(stripped)
        for guess in checker.guesses(for: lower).prefix(6) {
            let plain = SmartPunctuation.plain(guess).lowercased().replacingOccurrences(of: "'", with: "")
            guard plain != stripped, plain.allSatisfy(\.isLetter) else { continue }
            let word = bare(plain)
            if word == typed || Self.singleEditKeyboardCost(from: typed, to: word, language: layoutLanguage, letters: layoutLetters) != nil {
                return true
            }
        }
        return false
    }

    /// Whether each tap of `token` is likeliest the letter it typed, by the centres `keys`
    /// (the decoder's: your own, where Hex has learned them). A thumb that lands off its keys
    /// types the same wrong letters every time ("zjrj" for a name, Ziri, that no list has),
    /// so such a word standing in three sessions says nothing; its taps do, for they sit
    /// nearer the letters meant. `taps` are those of the word's last letters, all of them or
    /// the ones since an apostrophe; a letter with none (picked from a key's menu) has
    /// nothing to doubt. False when the keys are unknown or the word was begun before they
    /// saw it.
    static func tapsFit(_ token: String, taps: [CGPoint?], keys: TypingDecoder.Keys?) -> Bool {
        guard let keys, keys.pitch.width > 0, keys.pitch.height > 0 else { return false }
        let letters = Array(token.lowercased())
        guard !taps.isEmpty, taps.count <= letters.count,
              taps.count == letters.count || letters[letters.count - taps.count - 1] == "'" else { return false }
        let spread = TypingDecoder.Parameters()
        let sx = keys.pitch.width * CGFloat(spread.sigmaX), sy = keys.pitch.height * CGFloat(spread.sigmaY)
        func cost(_ tap: CGPoint, _ centre: CGPoint) -> CGFloat {
            let dx = (tap.x - centre.x) / sx, dy = (tap.y - centre.y) / sy
            return dx * dx + dy * dy
        }
        for (letter, tap) in zip(letters.suffix(taps.count), taps) {
            guard let tap else { continue }
            guard let own = keys.centres[letter] else { return false }
            let mine = cost(tap, own)
            if keys.centres.contains(where: { $0.key != letter && cost(tap, $0.value) < mine }) { return false }
        }
        return true
    }

    /// `token` was typed as it is and left to stand: the word after it was finished with it
    /// still in place. Counts it toward your learned words, once a keyboard session, unless
    /// it looks like a slip of a dictionary word. True when it became a learned word now.
    @discardableResult
    func noteStood(_ token: String) -> Bool {
        guard isOwnWordCandidate(token), learnedWords.countsStanding(token) else { return false }
        let lower = token.lowercased()
        guard !looksLikeASlip(lower), mayOffer(lower) else {
            learnedWords.passOver(lower)
            return false
        }
        guard learnedWords.recordStood(lower) else { return false }
        learnedWordsChanged()
        return true
    }
}