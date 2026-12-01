import CoreGraphics
import Foundation

/// One letter typed with a tap, for Adaptive touch: where the finger went down (layout
/// points), the letter its key typed, and, when it retyped a letter you had just erased at the
/// same place in the word, that erased tap.
nonisolated struct AdaptiveTouchTap: Equatable {
    var x: Float
    var y: Float
    var letter: Unicode.Scalar
    /// False when the touch slid onto its key or came down above the keys (the strip's lower
    /// half): its point says nothing about where you aim.
    var usable: Bool
    var erasedX: Float = 0
    var erasedY: Float = 0
    var erasedLetter: Unicode.Scalar?

    var point: CGPoint { CGPoint(x: CGFloat(x), y: CGFloat(y)) }
    var erasedPoint: CGPoint { CGPoint(x: CGFloat(erasedX), y: CGFloat(erasedY)) }
}

/// 1-word staging buffer for Adaptive touch: holds the word being typed and up to
/// `pendingLimit` finished words in memory until the following word finishes cleanly.
///
/// Strict hygiene rules:
/// - Autocorrected words (`.corrected`) teach nothing.
/// - Reverted autocorrections (`undone`) teach nothing and are forgotten immediately.
/// - Unmodified `.typed` words must be attested known words in the language's lexicon and
///   only admit taps that landed inside their unshifted hit rectangle within 0.85 pitch.
nonisolated struct AdaptiveTouchSpans {
    enum Outcome: Equatable {
        /// Left as typed.
        case typed
        /// Kept as typed by explicitly picking the literal chip over a pending correction.
        case kept
        /// A suggestion of the same length went in its place.
        case picked
        /// Autocorrect replaced it: never learned from.
        case corrected
    }

    struct Span: Equatable {
        var taps: ContiguousArray<AdaptiveTouchTap>
        /// The letters the word ended as, one per tap (empty when corrected).
        var labels: [Unicode.Scalar]
        var outcome: Outcome
        var geometry: UInt64
        var at: TimeInterval
        /// The word was erased and retyped back to its length, changing at most two letters.
        var retyped: Bool
    }

    static let wordLimit = 32
    static let erasedLimit = 8
    static let pendingLimit = 2
    static let timeout: TimeInterval = 30
    static let changedLetterLimit = 2

    private(set) var word = ContiguousArray<AdaptiveTouchTap>()
    private(set) var pending: [Span] = []
    private var erased = ContiguousArray<(position: Int, tap: AdaptiveTouchTap)>()
    private var wordGeometry: UInt64 = 0
    private var wordKept = false
    private var wordBroken = false
    private var eraseBase: Int?
    private var lastAt: TimeInterval = 0

    init() {
        word.reserveCapacity(Self.wordLimit)
        erased.reserveCapacity(Self.erasedLimit)
    }

    var isEmpty: Bool { word.isEmpty && pending.isEmpty }

    mutating func forget() {
        word.removeAll(keepingCapacity: true)
        erased.removeAll(keepingCapacity: true)
        pending.removeAll(keepingCapacity: true)
        resetWordState()
    }

    private mutating func resetWordState() {
        wordKept = false
        wordBroken = false
        eraseBase = nil
    }

    /// A letter key typed `letter`. No allocation: the word's storage is reserved.
    mutating func typed(_ tap: AdaptiveTouchTap, geometry: UInt64, now: TimeInterval) {
        if !word.isEmpty, geometry != wordGeometry || now - lastAt > Self.timeout {
            word.removeAll(keepingCapacity: true)
            erased.removeAll(keepingCapacity: true)
            resetWordState()
        }
        if word.isEmpty { wordGeometry = geometry }
        lastAt = now
        guard word.count < Self.wordLimit else {
            wordBroken = true
            return
        }
        var tap = tap
        if let i = erased.lastIndex(where: { $0.position == word.count }) {
            let gone = erased[i].tap
            tap.erasedX = gone.x
            tap.erasedY = gone.y
            tap.erasedLetter = gone.letter
            erased.remove(at: i)
        }
        word.append(tap)
    }

    /// Backspace is about to delete the last character of `before`. Withdraws a just-finished
    /// word from `pending` back into `word` when deleting its trailing space so edits roll back
    /// with zero contamination.
    mutating func willDelete(before: String?) {
        guard let last = before?.last else { return forget() }
        if last.isLetter {
            guard !word.isEmpty else { return forget() }
            if eraseBase == nil { eraseBase = word.count }
            var tap = word.removeLast()
            wordKept = false
            if let letter = tap.erasedLetter {
                tap = AdaptiveTouchTap(x: tap.erasedX, y: tap.erasedY, letter: letter, usable: true)
            }
            guard tap.usable else { return }
            if erased.count == Self.erasedLimit { erased.remove(at: 0) }
            erased.append((word.count, tap))
        } else if last == " ", word.isEmpty, let span = pending.last,
                  span.outcome == .typed || span.outcome == .kept,
                  Self.endsWithWord(Substring(before!.dropLast()), span.labels) {
            pending.removeLast()
            word.append(contentsOf: span.taps)
            wordGeometry = span.geometry
            erased.removeAll(keepingCapacity: true)
            resetWordState()
            wordKept = span.outcome == .kept
        } else {
            forget()
        }
    }

    /// Reverting an applied autocorrection drops the staged word rather than learning from a
    /// potentially mistyped or OOV token.
    mutating func undone(original: String) {
        _ = original
        forget()
    }

    mutating func finish(
        token: String?, corrected: String? = nil, picked: String? = nil, overCorrection: Bool = false,
        previousRevised: Bool = false, before: String?, now: TimeInterval
    ) -> [Span] {
        guard !word.isEmpty else { return [] }
        let previous = Self.withoutLastWord(before ?? "")
        var stood: [Span] = []
        for span in pending where !previousRevised && now - span.at <= Self.timeout && Self.endsWithWord(previous, span.labels) {
            stood.append(span)
        }
        pending.removeAll(keepingCapacity: true)
        if let span = span(token: token, corrected: corrected, picked: picked, overCorrection: overCorrection, now: now) {
            pending.append(span)
        }
        word.removeAll(keepingCapacity: true)
        erased.removeAll(keepingCapacity: true)
        resetWordState()
        return stood
    }

    mutating func hostChanged(before: String?, token: String?) {
        if !word.isEmpty {
            if wordBroken || token == nil || !Self.matches(word, token!) { forget() }
        } else if let span = pending.last {
            let text = before ?? ""
            if !Self.endsWithWord(Self.trailingSeparatorsRemoved(Substring(text)), span.labels) { forget() }
        }
    }

    private func span(token: String?, corrected: String?, picked: String?, overCorrection: Bool, now: TimeInterval) -> Span? {
        guard !wordBroken, let token, Self.matches(word, token) else { return nil }
        let typed = word.map(\.letter)
        var outcome: Outcome = wordKept ? .kept : .typed
        var labels = typed
        if corrected != nil {
            outcome = .corrected
            labels = []
        } else if let picked {
            let scalars = Array(picked.lowercased().unicodeScalars)
            if scalars == typed {
                if overCorrection { outcome = .kept }
            } else {
                let changed = zip(scalars, typed).filter { $0 != $1 }.count
                guard scalars.count == typed.count, scalars.allSatisfy({ Character($0).isLetter }),
                      changed <= Self.changedLetterLimit else { return nil }
                outcome = .picked
                labels = scalars
            }
        }
        let changes = word.filter { $0.erasedLetter != nil && $0.erasedLetter != $0.letter }.count
        let retyped = eraseBase != nil && eraseBase == word.count && changes <= Self.changedLetterLimit
        return Span(taps: word, labels: labels, outcome: outcome, geometry: wordGeometry, at: now, retyped: retyped)
    }

    static func matches(_ taps: ContiguousArray<AdaptiveTouchTap>, _ text: String) -> Bool {
        var i = 0
        for scalar in text.lowercased().unicodeScalars {
            guard i < taps.count, taps[i].letter == scalar else { return false }
            i += 1
        }
        return i == taps.count
    }

    static func withoutLastWord(_ text: String) -> Substring {
        var s = Substring(text)
        while let last = s.last, last.isLetter || last == "'" || last == "\u{2019}" { s = s.dropLast() }
        return trailingSeparatorsRemoved(s)
    }

    static func trailingSeparatorsRemoved(_ text: Substring) -> Substring {
        var s = text
        while let last = s.last, !last.isLetter { s = s.dropLast() }
        return s
    }

    static func endsWithWord(_ text: Substring, _ letters: [Unicode.Scalar]) -> Bool {
        guard !letters.isEmpty else { return false }
        let tail = text.suffix(letters.count + 1)
        let scalars = Array(String(tail).lowercased().unicodeScalars)
        guard scalars.count >= letters.count, Array(scalars.suffix(letters.count)) == letters else { return false }
        if scalars.count == letters.count { return text.count == letters.count }
        return !Character(scalars[scalars.count - letters.count - 1]).isLetter
    }
}

@MainActor
extension AdaptiveTouch {
    static func allows(field: KeyboardFieldKind, target: KeyboardTextTarget) -> Bool {
        TypingJournal.allows(field: field, target: target) && target.isSecureTextEntry != true
    }

    func typed(_ character: String, down: CGPoint, slid: Bool) {
        guard mode == .learn || mode == .monitor, let geometry, let letter = character.unicodeScalars.first,
              character.unicodeScalars.count == 1 else { return }
        let usable = !slid && down.y >= geometry.touchTop
        spans.typed(
            AdaptiveTouchTap(x: Float(down.x), y: Float(down.y), letter: letter, usable: usable),
            geometry: geometry.key, now: clock()
        )
    }

    func willDelete(before: String?) {
        spans.willDelete(before: before)
    }

    func undone(original: String) {
        spans.undone(original: original)
    }

    func forget() {
        spans.forget()
    }

    func hostChanged(before: String?) {
        guard !spans.isEmpty else { return }
        spans.hostChanged(before: before, token: AutocorrectEngine.currentToken(in: before))
    }

    func finish(token: String?, corrected: String? = nil, previousRevised: Bool = false, before: String?) {
        admit(spans.finish(token: token, corrected: corrected, previousRevised: previousRevised, before: before, now: clock()))
    }

    func picked(token: String, replacement: String, overCorrection: Bool, before: String?) {
        admit(spans.finish(token: token, picked: replacement, overCorrection: overCorrection, before: before, now: clock()))
    }

    /// Fast O(log N) lexicon check over already memory-mapped `.hextm` / `.valid` pages so
    /// OOV key-mashes never enter the bias store.
    private func isKnownWord(_ scalars: [Unicode.Scalar], language: String) -> Bool {
        guard !scalars.isEmpty else { return false }
        let word = String(String.UnicodeScalarView(scalars))
        if let validator = wordValidator { return validator(word) }
        let baseLang = String(language.prefix { $0 != "-" })
        let model = TypingDecoderModel.bundled(language) ?? TypingDecoderModel.bundled(baseLang)
        let validList = HexWordList.bundled(language, "valid") ?? HexWordList.bundled(baseLang, "valid")
        if model == nil && validList == nil { return true }
        if model?.index(of: word) != nil || validList?.contains(word) == true { return true }
        let caps = HexWordList.bundled(language, "capitals") ?? HexWordList.bundled(baseLang, "capitals")
        return caps?.contains(word) == true
    }

    private func admit(_ stood: [AdaptiveTouchSpans.Span]) {
        guard let geometry else { return }
        for span in stood where span.geometry == geometry.key && span.outcome != .corrected {
            if span.outcome == .typed || span.outcome == .kept {
                guard isKnownWord(span.labels, language: geometry.language) else { continue }
            }
            var weak = 0
            var admittedInSpan = false
            for (i, tap) in span.taps.enumerated() where i < span.labels.count {
                let label = span.labels[i]
                if span.retyped, let erased = tap.erasedLetter, erased != tap.letter {
                    // Only admit border-slip neighbor taps within `maxAdmitPitches` (0.85 pitch);
                    // dead-center cognitive typos (>= 1.0 pitch) contribute zero contamination.
                    let at = tap.erasedPoint
                    if let slot = geometry.slot(for: label, near: at), geometry.slot(at: at) != slot,
                       Self.pitches(at, geometry.frames[slot], geometry) <= Self.maxAdmitPitches {
                        admit(slot: slot, point: at, quality: Self.strongQuality)
                        admittedInSpan = true
                    }
                }
                guard tap.usable, let slot = geometry.slot(for: label, near: tap.point) else { continue }
                switch span.outcome {
                case .typed:
                    guard geometry.slot(at: tap.point) == slot, weak < 12 else { continue }
                    weak += 1
                    admit(slot: slot, point: tap.point, quality: Self.weakQuality)
                    admittedInSpan = true
                case .kept:
                    guard geometry.slot(at: tap.point) == slot else { continue }
                    admit(slot: slot, point: tap.point, quality: Self.strongQuality)
                    admittedInSpan = true
                case .picked:
                    admit(slot: slot, point: tap.point, quality: Self.pickedQuality)
                    admittedInSpan = true
                case .corrected:
                    break
                }
            }
            if admittedInSpan {
                noteCommittedWord()
            }
        }
    }

    private static func pitches(_ point: CGPoint, _ frame: CGRect, _ geometry: AdaptiveTouchGeometry) -> CGFloat {
        let x = (point.x - frame.midX) / geometry.pitch.width
        let y = (point.y - frame.midY) / geometry.pitch.height
        return (x * x + y * y).squareRoot()
    }
}
