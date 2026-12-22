import Foundation

/// The next word's odds after one left context, worked out before the word is typed so a
/// keystroke only looks them up. Immutable: the decoder reads it on the strip's queue too.
nonisolated struct TypingLMSnapshot: Sendable {
    /// One word the model writes as a single token after the context, with that token's odds.
    struct Word: Equatable, Sendable {
        /// The word as the model spells it, without the space before it ("the", "I").
        let text: String
        /// ln P(text | context).
        let logProb: Double
    }

    /// The left context the odds are for (`TypingLMContext.key`).
    let contextKey: String
    /// Inference duration of the boundary prefetch that produced this snapshot, in ms.
    let prefetchMS: Double?
    /// The likeliest whole words after the context, likeliest first (`KeyboardNeuralLM` fills
    /// them off the keystroke, when its row is worked out). Empty for a snapshot that carries
    /// none: a test's, or one whose words the strip must not read.
    private let ranked: [Word]
    private let lookup: @Sendable (_ word: String, _ rarity: Double?) -> Double?
    /// The odds of every way a word can begin, for Labs › Words fix themselves as you type
    /// (`LiveWordDecoder`); nil unless it asked for them (`TypingLMScoring.readWords`).
    let words: TypingLMWordOdds?

    init(
        contextKey: String,
        prefetchMS: Double? = nil,
        topWords: [Word] = [],
        words: TypingLMWordOdds? = nil,
        lookup: @escaping @Sendable (_ word: String, _ rarity: Double?) -> Double?
    ) {
        self.contextKey = contextKey
        self.prefetchMS = prefetchMS
        self.ranked = topWords
        self.words = words
        self.lookup = lookup
    }

    /// The likeliest whole words after the context, at most `limit`: each is one token the
    /// tokenizer spells as that word (`KeyboardNeuralLM.wholeWords`), never a piece.
    func topWords(limit: Int = 3) -> [Word] {
        Array(ranked.prefix(max(0, limit)))
    }

    /// Every whole word the snapshot keeps, likeliest first: all of what the boundary worked
    /// out, for a caller that filters or reranks the whole set itself.
    var allTopWords: [Word] { ranked }

    /// ln P(word | context), in either case of its first letter, when the model writes the
    /// word as one token: then the lookup is the whole of its odds. Nil for a word of several
    /// tokens, whose first token's odds are only an upper bound, and for one whose token is
    /// far commoner than the word itself (`rarity`: the typing model's -ln P of the word):
    /// such a token mostly begins longer words ("ro", "con", "mart"), and its odds are theirs
    /// (`TypingLMBlend.wholeWordSlack`).
    func logProb(of word: String, rarity: Double? = nil) -> Double? {
        lookup(word, rarity)
    }
}

/// How a left context is named, so the odds worked out at a word boundary are found again by
/// every keystroke of the next word.
nonisolated enum TypingLMContext {
    /// The most text read before the cursor: about what the model's 32 tokens hold.
    static let maxCharacters = 160

    /// The text a word typed after `leftContext` is read against: what is on its line before
    /// it, without the spaces around, at most `maxCharacters` from a word's start. Empty at
    /// the start of a field or a line: there the model is not asked at all. A causal model
    /// reads the first word of a text badly (20 to 28% right against the typing models' 96%
    /// on the same words), so those stay with the typing model.
    static func key(_ leftContext: String) -> String {
        var line = leftContext.suffix(2 * maxCharacters)
        if let lineBreak = line.lastIndex(where: \.isNewline) {
            line = line[line.index(after: lineBreak)...]
        }
        let trimmed = plain(String(line)).trimmingCharacters(in: .whitespaces)
        guard trimmed.count > maxCharacters else { return trimmed }
        let tail = trimmed.suffix(maxCharacters)
        guard let space = tail.firstIndex(of: " ") else { return String(tail) }
        return String(tail[tail.index(after: space)...])
    }

    /// `text` with typographic apostrophes and quotes as the plain ones the model was mostly
    /// trained on, so "isn’t" splits into the same tokens as "isn't".
    static func plain(_ text: String) -> String {
        guard text.unicodeScalars.contains(where: { curly[$0] != nil }) else { return text }
        return String(String.UnicodeScalarView(text.unicodeScalars.map { curly[$0] ?? $0 }))
    }

    private static let curly: [Unicode.Scalar: Unicode.Scalar] = [
        "\u{2019}": "'", "\u{2018}": "'", "\u{02BC}": "'", "\u{201C}": "\"", "\u{201D}": "\"",
    ]
}

/// The seam between the keyboard's typing engine and a neural language model. The engine runs
/// the same with none (the switch off, nothing downloaded, an iPhone it doesn't run on), with
/// the tests' own, or with `KeyboardNeuralLM`.
nonisolated protocol TypingLMScoring: AnyObject, Sendable {
    /// Works out the next word's odds after `leftContext`, off the caller's thread. Asked at
    /// every word boundary; a newer question replaces one not yet answered.
    func prefetchBoundary(leftContext: String)
    /// The odds for exactly `leftContext`, when they are ready. Never waits.
    func snapshot(leftContext: String) -> TypingLMSnapshot?
    /// ln P(candidate, then `right` | `left`) for each candidate, every token counted. Nil
    /// when the model can't say now; a candidate that doesn't fit its window is left out.
    func scoreClause(
        left: String, candidates: [String], right: String,
        completion: @escaping @MainActor @Sendable ([String: Double]?) -> Void
    )
    /// Called off the caller's thread when the answer `prefetchBoundary` worked out for a
    /// boundary is stored, with its context key (`TypingLMContext.key`), so a strip showing
    /// that boundary's next word may offer it without a keystroke. Nil stops the calls.
    func setBoundaryObserver(_ observer: (@Sendable (String) -> Void)?)
    /// Has every boundary worked out from now on carry `TypingLMSnapshot.words`, over a table
    /// built once a request, off the caller's thread. Nil stops it.
    func readWords(_ request: TypingLMWordTable.Request?)
    /// Forgets the odds it holds (the keyboard hid, or the field is one it must not read).
    func clearPrefetch()
    /// Duration in ms of the last completed boundary prefetch (read only while typing logs record).
    var lastPrefetchMS: Double? { get }
    /// Non-blocking snapshot lookup status for `leftContext` (read only while typing logs record).
    func lookupState(leftContext: String) -> TypingLMLookupState
}

/// Non-blocking neural LM state written as `lm_state` on forward `autocorrect` typing log lines.
nonisolated enum TypingLMLookupState: String, Equatable, Sendable {
    case off
    case unloaded
    case word0
    case stale
    case notReady = "not_ready"
    case multiToken = "multi_token"
    case hit
}

extension TypingLMScoring {
    var lastPrefetchMS: Double? { nil }

    func setBoundaryObserver(_ observer: (@Sendable (String) -> Void)?) {}

    func readWords(_ request: TypingLMWordTable.Request?) {}

    func lookupState(leftContext: String) -> TypingLMLookupState {
        let key = TypingLMContext.key(leftContext)
        if key.isEmpty { return .word0 }
        return snapshot(leftContext: leftContext) != nil ? .hit : .notReady
    }
}

/// How the decoder weighs the neural model's odds against the typing model's.
nonisolated enum TypingLMBlend {
    /// The neural model's share of a word's language cost.
    static let weight = 0.65
    /// The most a word the neural model finds unlikely can cost through it.
    static let cap = 18.0
    /// Nats by which the neural model itself must prefer a reading to what you typed before
    /// the reading takes a real word's place, on top of the decoder's own margin.
    static let validMargin = 3.0
    /// The same when the reading only adds or moves accents.
    static let accentMargin = 1.8
    /// How much rarer a word may be (the typing model's -ln P) than its token is among the
    /// tokenizer's pieces (`TypingLMTokenizer.pieceCost`) for the token's odds to count as
    /// the word's. Words that are their token sit within about 1.3 ("this" -0.9, "cry" 1.1,
    /// "Friday" 1.3); tokens that mostly begin longer words start at 2.4 ("tom", "mart" 3.5,
    /// "om" 5.7).
    static let wholeWordSlack = 1.8

    /// A word's language cost: the typing model's (-ln P after the word before) mixed with
    /// the neural model's (-ln P after the whole line).
    static func cost(hextm: Double, logProb: Double) -> Double {
        (1 - weight) * hextm + weight * min(cap, max(0, -logProb))
    }
}