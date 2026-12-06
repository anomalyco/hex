import Foundation

/// The keys' side of learning your own words without asking (`AutocorrectEngine.noteStood`):
/// a word typed as it is waits here until the next word is finished right after it, which
/// shows it stood: not erased, not corrected, not moved away from. Only where Learn how I
/// type may learn (`learning`: its switch on, a text field that takes autocorrect, never a
/// password, code, address or secure field), never the last word of a message, which
/// nothing follows, and never a word whose taps sit nearer other letters
/// (`AutocorrectEngine.tapsFit`).
@MainActor
extension FullKeyboardEngine {
    /// A word finished as typed, and the end of the text before the cursor right after it.
    struct StagedOwnWord: Equatable {
        var word: String
        var tail: String

        static let tailLength = 48
    }

    /// A word ended at the cursor: `before` is the text up to its end, and `token` the word
    /// when it stays as typed (nil when a correction, a pick or a swipe took its place, or
    /// nothing was typed), with its letters' `taps`. The word staged before it has stood if
    /// it is still right before this one; then this one is staged, if it may be yours and
    /// its taps fit its letters.
    func ownWordEnded(_ token: String?, taps: [CGPoint?] = [], before: String?) {
        let staged = stagedOwnWord
        stagedOwnWord = nil
        guard learning != nil, target.isSecureTextEntry != true, let before else { return }
        if let staged, Self.follows(staged, in: before, ending: token) {
            autocorrect.noteStood(staged.word)
        }
        // Its taps are read with the centres the decoder reads them with: Adaptive touch's, or
        // the keys' moved by Learn how I type's tap offsets.
        if let token, before.hasSuffix(token), autocorrect.isOwnWordCandidate(token),
           AutocorrectEngine.tapsFit(token, taps: taps, keys: autocorrect.decoderKeys) {
            stagedOwnWord = StagedOwnWord(word: token, tail: String(before.suffix(StagedOwnWord.tailLength)))
        }
    }

    /// Whether `staged` is still the word right before the one ending `before` (`token`, or
    /// none): the text before that word, less the space and marks between them, ends as it did
    /// when `staged` was finished. A space or a new line must be among them: a dot, a slash,
    /// a hyphen or a digit right against the word makes it part of an address, a path or a
    /// name in code, not a word that stood.
    static func follows(_ staged: StagedOwnWord, in before: String, ending token: String?) -> Bool {
        var rest = Substring(before)
        if let token, rest.hasSuffix(token) { rest = rest.dropLast(token.count) }
        var separators = 0
        var spaced = false
        while let last = rest.last, !last.isLetter, last != "'" {
            rest = rest.dropLast()
            separators += 1
            spaced = spaced || last.isWhitespace
        }
        return spaced && separators <= 3 && rest.hasSuffix(staged.tail)
    }
}