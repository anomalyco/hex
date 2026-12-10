import Foundation

/// Bilingual autocorrect's second look at the word before, once the next word says which
/// language it was in, and German's umlauts typed as ae, oe and ue. Kept beside the engine so
/// its own file stays under the cap.
@MainActor
extension AutocorrectEngine {
    /// `word`, kept as typed because only one of the two languages knows it ("voce" and "ate"
    /// are English words), respelled with the other language's accents once `next` leans that
    /// one ("voce esta" -> "você esta", "ate amanha" -> "até amanhã"), as Apple's keyboard fixes
    /// the word before at the next one. Only a guess of that dictionary's that adds accents
    /// alone, and not when the words before `word` lean the other way. With the language it
    /// is in, or nil to leave it.
    func accentRevision(of word: String, before: String, next: String) -> (String, KeyboardLanguage)? {
        let lower = word.lowercased()
        guard let partner = workingPartner, word.count >= 2, next.count >= 2, !word.contains("'"),
              !suppressedInSession.contains(lower), !learning.rejected.contains(lower) else { return nil }
        let lean = languageLean(partner, before: next, commonFrom: 2)
        let rest = before.hasSuffix(word) ? String(before.dropLast(word.count)) : before
        guard lean != 0, languageLean(partner, before: rest) * lean >= 0 else { return nil }
        let (into, other) = lean > 0 ? (partner, self) : (self, partner)
        guard other.knowsAsTyped(word), !into.knowsAsTyped(word) else { return nil }
        // Typed without accents, and a lowercase guess that only adds them (never a name's capital).
        func plain(_ s: String) -> String { s.folding(options: .diacriticInsensitive, locale: nil) }
        guard plain(lower) == lower, let accented = into.checker.guesses(for: lower).first(where: {
            $0 != lower && $0 == $0.lowercased() && plain($0) == lower
        }), into.mayOffer(accented, after: Self.previousWord(before, token: word)) else { return nil }
        return withoutAddedCapitals(Self.matchCase(of: word, onto: accented), typed: word).map { ($0, into.language) }
    }

    /// German ä, ö and ü typed as ae, oe and ue ("koennen" -> "können", "Tuer" -> "Tür"), as
    /// on the Deutsch layouts without umlaut keys, or nil. Only a word no dictionary here knows
    /// as typed, and only a respelling German's dictionary knows, so "neue", "Feuer" and
    /// "aktuell" stay. It decides before Spatial autocorrect and the dictionary's one-edit
    /// guesses, which read these as other words ("kennen", "wurde"); Apple's guesses also
    /// sometimes lack the umlaut form ("fuer" lists no "für").
    func umlautDigraphFix(for token: String) -> String? {
        guard language == .german, token.count >= 3, token.allSatisfy(\.isLetter),
              !token.dropFirst().contains(where: \.isUppercase) else { return nil }
        let lower = token.lowercased()
        let respellings = Self.umlautRespellings(of: lower)
        guard !respellings.isEmpty, !suppressedInSession.contains(lower), !learning.rejected.contains(lower),
              !knowsAsTyped(token), workingPartner?.knowsAsTyped(token) != true else { return nil }
        let previous = Self.previousWord(beforeInput ?? "", token: token)
        for spelled in respellings {
            // A noun German's dictionary knows only capitalised ("Käse"); `cased` and
            // `withoutAddedCapitals` then case it as the dictionary path does.
            let noun = spelled.prefix(1).uppercased() + spelled.dropFirst()
            guard let word = [spelled, noun].first(where: { checker.isWordValid($0) }),
                  mayOffer(word, after: previous) else { continue }
            return withoutAddedCapitals(cased(word, typed: token), typed: token)
        }
        return nil
    }

    /// Every spelling of `lower` with one or more of its ae, oe and ue as ä, ö and ü, fewest
    /// umlauts first ("koennen" -> "können"); none where it has no such pair. At most four
    /// pairs are respelled, the rest kept as typed.
    nonisolated static func umlautRespellings(of lower: String) -> [String] {
        let letters = Array(lower)
        let umlaut: [Character: Character] = ["a": "ä", "o": "ö", "u": "ü"]
        var pairs: [Int] = []
        var i = 0
        while i + 1 < letters.count, pairs.count < 4 {
            if umlaut[letters[i]] != nil, letters[i + 1] == "e" {
                pairs.append(i)
                i += 2
            } else {
                i += 1
            }
        }
        guard !pairs.isEmpty else { return [] }
        let subsets = (1..<(1 << pairs.count)).sorted { $0.nonzeroBitCount < $1.nonzeroBitCount }
        return subsets.map { mask in
            var out: [Character] = []
            var skip = -1
            for (index, letter) in letters.enumerated() where index != skip {
                if let pair = pairs.firstIndex(of: index), mask & (1 << pair) != 0, let mark = umlaut[letter] {
                    out.append(mark)
                    skip = index + 1
                } else {
                    out.append(letter)
                }
            }
            return String(out)
        }
    }

    /// `word` with each ä, ö and ü spelled ae, oe and ue, or nil where it has none.
    nonisolated static func umlautsAsDigraphs(_ word: String) -> String? {
        guard word.contains(where: { "äöü".contains($0) }) else { return nil }
        return word.replacingOccurrences(of: "ä", with: "ae").replacingOccurrences(of: "ö", with: "oe")
            .replacingOccurrences(of: "ü", with: "ue")
    }
}
