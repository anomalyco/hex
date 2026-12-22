import Foundation

/// Settings › Labs › Words fix themselves as you type: reads the word being typed as a whole,
/// from every tap so far, after each letter. Nothing is settled until the word ends: a letter
/// typed later can change what an earlier tap is read as ("yhe" reads "the" at its third tap).
///
/// It keeps a beam of letter strings, one letter a tap. Each string is priced by how near its
/// taps landed to its keys (a Gaussian with a wide tail, so one stray tap never rules a word
/// out) and by how likely a word starting with it is here: the word list's frequencies, the
/// word before, and the neural typing model's odds when it has them. All three come as sums
/// over a range of a sorted list, so a tap costs a few binary searches a string, and the neural
/// model runs once a word (`TypingLMSnapshot`), never once a tap.
///
/// It reads letters only. An apostrophe or an accent the keys didn't type is skipped over
/// ("dont" is on the way to "don't"), and space's own fix puts it in.
nonisolated struct LiveWordDecoder {
    struct Parameters: Equatable, Sendable {
        /// Touch spread as a share of the key pitch. The tail: this share of taps lands
        /// `tailSpread` times as wide.
        var sigmaX = 0.27
        var sigmaY = 0.24
        var tail = 0.1
        var tailSpread = 3.0
        /// What the language odds weigh against the taps.
        var lmWeight = 0.9
        /// The neural model's share of a word's odds, and the word before's share of the rest.
        var neuralShare = 0.6
        var pairShare = 0.65
        /// The share of words the list doesn't have, and what each of their letters costs in nats.
        var unknownShare = 0.03
        var unknownLetter = 3.0
        /// One of your own words (-ln p).
        var ownWordCost = 9.0
        /// Nats a reading must beat the letters the keys typed by, to show in their place.
        var margin = 1.0
        /// The same at the word's end, when the letters typed are a word themselves.
        var knownMargin = 4.0
        var beam = 20
        /// How many keys a tap may have meant, and the longest word read.
        var keys = 7
        var longest = 24
    }

    /// The language side, fixed while the word is typed.
    struct Context {
        let words: LiveWordOdds
        /// The word before's followers, where the model has any.
        let pairs: LiveWordOdds.Pairs?
        /// The neural model's odds for this word, when they were ready.
        let neural: TypingLMWordOdds?
        let own: TypingDecoder.UserWords
    }

    /// Words sharing the letters read so far: `lo..<hi` of a sorted list agree on `depth` codes.
    private struct Span {
        var lo: Int
        var hi: Int
        var depth: Int
    }

    private struct Hypothesis {
        var letters: [UInt8]
        var touch: Double
        var words: [Span]
        var own: [Span]
        var tokens: Span?
        /// Σ P(piece) / P(words starting with the piece), over the neural model's tokens that
        /// spell a shorter start of these letters: times a longer start's own share of the
        /// words, the odds of getting there through one of those pieces.
        var pieces = 0.0
        var cost = 0.0

        var isWordStart: Bool { !words.isEmpty || !own.isEmpty }
    }

    let context: Context
    let parameters: Parameters
    private let keyboard: Keyboard
    /// The letters the keys typed, whatever the beam reads.
    private var typed: Hypothesis
    private var beam: [Hypothesis]

    init(context: Context, keyboard: Keyboard, parameters: Parameters = Parameters()) {
        self.context = context
        self.keyboard = keyboard
        self.parameters = parameters
        let tokens = context.neural.map { Span(lo: 0, hi: $0.table.wordCount, depth: 0) }
        typed = Hypothesis(
            letters: [], touch: 0, words: [Span(lo: 0, hi: context.words.model.wordCount, depth: 0)],
            own: context.own.isEmpty ? [] : [Span(lo: 0, hi: context.own.wordCount, depth: 0)], tokens: tokens
        )
        beam = [typed]
    }

    /// The letter keys the taps are read against: each one's centre and the codes it types.
    struct Keyboard: Equatable {
        struct Key: Equatable {
            var letter: UInt8
            var centre: CGPoint
            /// The key's own letter and its accented forms that have no key.
            var codes: [UInt8]
        }

        let keys: [Key]
        let pitch: CGSize
        private let indices: [UInt8: Int]

        init?(_ decoderKeys: TypingDecoder.Keys, model: TypingDecoderModel) {
            guard decoderKeys.pitch.width > 0, decoderKeys.pitch.height > 0 else { return nil }
            var centres: [UInt8: CGPoint] = [:]
            for (character, centre) in decoderKeys.centres {
                if let code = model.codes[character] { centres[code] = centre }
            }
            guard centres.count > 1 else { return nil }
            var codes: [UInt8: [UInt8]] = [:]
            for code in 1..<UInt8(model.characters.count) where code != model.apostropheCode {
                codes[centres[code] == nil ? model.baseCodes[Int(code)] : code, default: []].append(code)
            }
            keys = centres.keys.sorted().map { Key(letter: $0, centre: centres[$0]!, codes: codes[$0] ?? [$0]) }
            pitch = decoderKeys.pitch
            indices = Dictionary(uniqueKeysWithValues: keys.enumerated().map { ($1.letter, $0) })
        }

        func index(of letter: UInt8) -> Int? { indices[letter] }
    }

    // MARK: - Reading

    /// The word so far, one tap longer. `letter` is the key the tap typed. False when it can't
    /// be read here (a letter no key has, a word past `longest`): the word is left alone then.
    mutating func add(_ tap: CGPoint, letter: UInt8) -> Bool {
        guard typed.letters.count < parameters.longest, let own = keyboard.index(of: letter) else { return false }
        let touch = keyboard.keys.map { touchCost(tap, $0.centre) }
        typed = extended(typed, by: keyboard.keys[own], touch: touch[own])
        typed.cost = cost(typed, ends: false)
        let near = touch.indices.sorted { touch[$0] < touch[$1] }.prefix(parameters.keys)
        var next: [Hypothesis] = []
        next.reserveCapacity(beam.count * near.count + 1)
        for hypothesis in beam {
            for key in near {
                var reading = extended(hypothesis, by: keyboard.keys[key], touch: touch[key])
                reading.cost = cost(reading, ends: false)
                next.append(reading)
            }
        }
        next.sort { $0.cost < $1.cost }
        if next.count > parameters.beam { next.removeLast(next.count - parameters.beam) }
        if !next.contains(where: { $0.letters == typed.letters }) { next.append(typed) }
        beam = next
        return true
    }

    var typedLetters: [UInt8] { typed.letters }

    /// What the word reads as now: the letters typed unless a start of real words beats them.
    var reading: [UInt8] {
        for hypothesis in beam where hypothesis.isWordStart {
            return hypothesis.letters != typed.letters && typed.cost - hypothesis.cost >= parameters.margin
                ? hypothesis.letters : typed.letters
        }
        return typed.letters
    }

    /// What the taps read as now that the word has ended: the likeliest whole word, or the
    /// letters typed when none beats them. `known`: those letters are a word themselves.
    func finished(known: Bool) -> [UInt8] {
        var best: (letters: [UInt8], cost: Double)?
        for hypothesis in beam where endsAsWord(hypothesis) {
            let cost = cost(hypothesis, ends: true)
            if cost < best?.cost ?? .infinity { best = (hypothesis.letters, cost) }
        }
        let margin = known ? parameters.knownMargin : parameters.margin
        guard let best, best.letters != typed.letters, cost(typed, ends: true) - best.cost >= margin else {
            return typed.letters
        }
        return best.letters
    }

    // MARK: - Costs

    private func touchCost(_ tap: CGPoint, _ centre: CGPoint) -> Double {
        let dx = Double((tap.x - centre.x) / keyboard.pitch.width) / parameters.sigmaX
        let dy = Double((tap.y - centre.y) / keyboard.pitch.height) / parameters.sigmaY
        let square = dx * dx + dy * dy
        let wide = parameters.tailSpread * parameters.tailSpread
        return -log((1 - parameters.tail) * exp(-0.5 * square) + parameters.tail / wide * exp(-0.5 * square / wide))
    }

    /// The language cost of the letters as a word's start, or with `ends` as the whole word,
    /// with the taps' own.
    private func cost(_ reading: Hypothesis, ends: Bool) -> Double {
        let odds = ends ? wholeOdds(reading) : startOdds(reading)
        let letters = Double(reading.letters.count + (ends ? 1 : 0))
        let unknown = parameters.unknownShare * exp(-parameters.unknownLetter * letters)
        return reading.touch - parameters.lmWeight * log((1 - parameters.unknownShare) * odds + unknown + 1e-13)
    }

    private func startOdds(_ reading: Hypothesis) -> Double {
        var listed = 0.0, paired = 0.0
        for span in reading.words {
            listed += context.words.share(span.lo, span.hi)
            if let pairs = context.pairs { paired += pairs.share(span.lo, span.hi) }
        }
        var odds = context.pairs == nil ? listed : (1 - parameters.pairShare) * listed + parameters.pairShare * paired
        if let neural = context.neural {
            var share = reading.pieces * listed
            if let tokens = reading.tokens { share += neural.share(tokens.lo, tokens.hi) }
            odds = (1 - parameters.neuralShare) * odds + parameters.neuralShare * share
        }
        return reading.own.isEmpty ? odds : max(odds, exp(-parameters.ownWordCost))
    }

    private func wholeOdds(_ reading: Hypothesis) -> Double {
        var listed = 0.0, paired = 0.0, starts = 0.0
        for span in reading.words {
            starts += context.words.share(span.lo, span.hi)
            guard context.words.model.length(span.lo) == span.depth else { continue }
            listed += context.words.share(span.lo, span.lo + 1)
            if let pairs = context.pairs { paired += pairs.share(span.lo, span.lo + 1) }
        }
        var odds = context.pairs == nil ? listed : (1 - parameters.pairShare) * listed + parameters.pairShare * paired
        if let neural = context.neural {
            var share = reading.pieces * listed
            // A token that spells the letters may only begin longer words: it counts for the
            // word by how much of what starts this way the word is.
            if let tokens = reading.tokens, starts > 0 {
                share += neural.wholeShare(tokens.lo, tokens.hi, depth: tokens.depth) * (listed / starts).squareRoot()
            }
            odds = (1 - parameters.neuralShare) * odds + parameters.neuralShare * share
        }
        let isOwn = reading.own.contains { context.own.length($0.lo) == $0.depth }
        return isOwn ? max(odds, exp(-parameters.ownWordCost)) : odds
    }

    private func endsAsWord(_ reading: Hypothesis) -> Bool {
        reading.words.contains { context.words.model.length($0.lo) == $0.depth }
            || reading.own.contains { context.own.length($0.lo) == $0.depth }
    }

    // MARK: - One letter longer

    private func extended(_ from: Hypothesis, by key: Keyboard.Key, touch: Double) -> Hypothesis {
        var next = from
        next.letters.append(key.letter)
        next.touch += touch
        next.words = narrowed(from.words, by: key, in: context.words.model)
        if !from.own.isEmpty { next.own = narrowed(from.own, by: key, in: context.own) }
        if let neural = context.neural, let tokens = from.tokens {
            if !from.letters.isEmpty {
                let whole = neural.wholeShare(tokens.lo, tokens.hi, depth: tokens.depth)
                let starts = from.words.reduce(0) { $0 + context.words.share($1.lo, $1.hi) }
                if whole > 0, starts > 0 { next.pieces += whole / starts }
            }
            let (lo, hi) = neural.table.narrow(tokens.lo, tokens.hi, depth: tokens.depth, byte: Int(key.letter))
            next.tokens = lo < hi ? Span(lo: lo, hi: hi, depth: tokens.depth + 1) : nil
        }
        return next
    }

    /// `spans` one letter on: through the key's own letter and its accents, and past an
    /// apostrophe that comes first.
    private func narrowed(_ spans: [Span], by key: Keyboard.Key, in list: some TypingDecoderWords) -> [Span] {
        var out: [Span] = []
        func push(_ span: Span) {
            for code in key.codes {
                let (lo, hi) = list.narrow(span.lo, span.hi, depth: span.depth, byte: Int(code))
                if lo < hi { out.append(Span(lo: lo, hi: hi, depth: span.depth + 1)) }
            }
        }
        for span in spans {
            push(span)
            guard span.depth > 0, let apostrophe = context.words.model.apostropheCode else { continue }
            let (lo, hi) = list.narrow(span.lo, span.hi, depth: span.depth, byte: Int(apostrophe))
            if lo < hi { push(Span(lo: lo, hi: hi, depth: span.depth + 1)) }
        }
        return out
    }
}

/// The word list's frequencies added up in its own order, so that the share of all words in any
/// range (every word starting with some letters is one) is one subtraction. Four bytes a word,
/// worked out once. Words never offered (`TypingDecoder.NeverSuggest`) count for nothing: no
/// reading is ever on its way to one.
nonisolated final class LiveWordOdds: Sendable {
    let model: TypingDecoderModel
    let blocked: Set<Int>
    private let sums: [UInt32]
    private static let scale = Double(UInt32.max)

    init(model: TypingDecoderModel, blocked: Set<Int> = []) {
        self.model = model
        self.blocked = blocked
        var total = 0.0
        for i in 0..<model.wordCount where !blocked.contains(i) { total += model.frequency(i) }
        var sums = [UInt32](repeating: 0, count: model.wordCount + 1)
        var sum = 0.0
        for i in 0..<model.wordCount {
            if !blocked.contains(i) { sum += model.frequency(i) }
            sums[i + 1] = total > 0 ? UInt32(min(1, sum / total) * Self.scale) : 0
        }
        self.sums = sums
    }

    func share(_ lo: Int, _ hi: Int) -> Double { Double(sums[hi] - sums[lo]) / Self.scale }

    /// The last list added up, kept for the next time the keyboard opens.
    @MainActor static func shared(model: TypingDecoderModel, blocked: Set<Int>) -> LiveWordOdds {
        if let last, last.model === model, last.blocked == blocked { return last }
        let odds = LiveWordOdds(model: model, blocked: blocked)
        last = odds
        return odds
    }

    @MainActor private static var last: LiveWordOdds?

    /// What follows one word, added up the same way.
    struct Pairs: Sendable {
        private let model: TypingDecoderModel
        private let row: Range<Int>
        private let sums: [Double]

        fileprivate init?(_ previous: Int, odds: LiveWordOdds) {
            model = odds.model
            row = model.pairRow(of: previous)
            guard !row.isEmpty else { return nil }
            var sums = [0.0]
            sums.reserveCapacity(row.count + 1)
            for link in row {
                sums.append(sums.last! + (odds.blocked.contains(model.follower(link)) ? 0 : model.pairFrequency(link)))
            }
            let total = sums.last!
            // The list keeps the commoner followers only: some share is always left to the rest.
            let fit = total > 0.9 ? 0.9 / total : 1
            self.sums = fit == 1 ? sums : sums.map { $0 * fit }
        }

        func share(_ lo: Int, _ hi: Int) -> Double { sums[position(hi)] - sums[position(lo)] }

        /// How many of the row's followers come before `word`.
        private func position(_ word: Int) -> Int {
            var a = row.lowerBound, b = row.upperBound
            while a < b {
                let mid = (a + b) / 2
                if model.follower(mid) < word { a = mid + 1 } else { b = mid }
            }
            return a - row.lowerBound
        }
    }

    func pairs(after previous: String?) -> Pairs? {
        previous.flatMap { model.index(of: $0) }.flatMap { Pairs($0, odds: self) }
    }
}
