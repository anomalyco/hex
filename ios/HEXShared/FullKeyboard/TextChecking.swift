import UIKit

/// Narrow seam over `UITextChecker` so unit tests can run deterministically or against UIKit's dictionary.
@MainActor
protocol TextChecking: AnyObject {
    func isWordValid(_ word: String) -> Bool
    func guesses(for word: String) -> [String]
    func completions(for prefix: String) -> [String]
    /// Switches the dictionary (a `UITextChecker` language code such as `nb`).
    func useLanguage(_ code: String)
}

extension TextChecking {
    func useLanguage(_ code: String) {}
}

@MainActor
final class SystemTextChecker: TextChecking {
    private static let maxCachedWords = 2_048
    private var checker: UITextChecker?
    private var language: String
    private var validityCache: [String: Bool] = [:]

    init(language: String = "en_US") {
        self.language = language
    }

    /// Hex's own words for the language Spatial autocorrect reads (`AutocorrectEngine.useOwnWords`):
    /// full `.valid` + `.capitals` bundles (French, Polish) replace `UITextChecker`, whereas a
    /// compact additive `.valid` sidecar (`capitals == nil`, such as English's `en.valid`) augments
    /// `UITextChecker` while preserving its proper-noun capitalisation.
    var ownWords: HexOwnWords? {
        didSet {
            validityCache.removeAll(keepingCapacity: true)
        }
    }

    func useLanguage(_ code: String) {
        if language != code {
            language = code
            validityCache.removeAll(keepingCapacity: true)
        }
    }

    /// Warms `UITextChecker` after the keyboard's first frame commits so cold open stays < 12 ms.
    func warmUp() {
        guard checker == nil else { return }
        let instance = UITextChecker()
        _ = instance.rangeOfMisspelledWord(
            in: "hello",
            range: NSRange(location: 0, length: 5),
            startingAt: 0,
            wrap: false,
            language: language
        )
        checker = instance
    }

    private var activeChecker: UITextChecker {
        if let checker { return checker }
        let instance = UITextChecker()
        checker = instance
        return instance
    }

    func isWordValid(_ word: String) -> Bool {
        guard word.utf8.count <= 64 else { return computeWordValidity(word) }
        if let cached = validityCache[word] { return cached }
        let result = computeWordValidity(word)
        if validityCache.count >= Self.maxCachedWords {
            validityCache.removeAll(keepingCapacity: true)
        }
        validityCache[word] = result
        return result
    }

    private func computeWordValidity(_ word: String) -> Bool {
        guard let ownWords else { return systemKnows(word) }
        if ownWords.knows(word) {
            // A word the books capitalise only part of the time ("tom", 94%: also a word), or any
            // lowercase word when no `.capitals` list is bundled (English's additive `en.valid`),
            // is a name where this language's own dictionary knows it only capitalised.
            let checkSystemCapitals = ownWords.capitals == nil
                ? (word.count >= 2 && !word.contains(where: \.isUppercase))
                : ownWords.mayBeName(word)
            guard checkSystemCapitals, speaksOwnLanguage, systemIsSound,
                  let first = word.first else { return true }
            return !(systemKnows(first.uppercased() + word.dropFirst()) && !systemKnows(word))
        }
        if ownWords.capitals == nil, speaksOwnLanguage, systemIsSound {
            return systemKnows(word)
        }
        return false
    }

    /// Whether `UITextChecker`'s dictionary for its language tells words from other letters, once
    /// per language (the iOS 27.2 simulator's `nb_NO` and `pl_PL` take "qzxjvkq").
    private var systemIsSound: Bool {
        if let known = soundness[language] { return known }
        let sound = !systemKnows("qzxjvkq")
        soundness[language] = sound
        return sound
    }

    private var soundness: [String: Bool] = [:]

    private func systemKnows(_ word: String) -> Bool {
        let ns = word as NSString
        let range = NSRange(location: 0, length: ns.length)
        guard range.length > 0 else { return true }
        let misspelled = activeChecker.rangeOfMisspelledWord(
            in: word,
            range: range,
            startingAt: 0,
            wrap: false,
            language: language
        )
        return misspelled.location == NSNotFound
    }

    private var speaksOwnLanguage: Bool {
        ownWords.map { language.hasPrefix($0.language) } ?? true
    }

    func guesses(for word: String) -> [String] {
        guard speaksOwnLanguage else { return [] }
        let ns = word as NSString
        let range = NSRange(location: 0, length: ns.length)
        guard range.length > 0 else { return [] }
        return activeChecker.guesses(forWordRange: range, in: word, language: language) ?? []
    }

    func completions(for prefix: String) -> [String] {
        guard speaksOwnLanguage else { return [] }
        let ns = prefix as NSString
        let range = NSRange(location: 0, length: ns.length)
        guard range.length > 0 else { return [] }
        return activeChecker.completions(forPartialWordRange: range, in: prefix, language: language) ?? []
    }
}
