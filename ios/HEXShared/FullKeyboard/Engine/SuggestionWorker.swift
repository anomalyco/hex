import Foundation

/// Immutable work handed to the strip's serial queue. UIKit dictionaries, user defaults
/// and the live word buffer stay on the main actor. Space builds the same snapshot and
/// runs it synchronously; it never waits for, or consumes, an in-flight strip result.
nonisolated struct SuggestionSearch: Sendable {
    var decoder: TypingDecoder?
    var keys: TypingDecoder.Keys?
    var baseline: TypingDecoder.Keys?
    var taps: [CGPoint]
    var token: String
    var previous: String?
    var valid: Bool
    var needsPartnerDecision: Bool
    var vocabularySpellings: Set<String>
    var model: TypingDecoderModel?
    /// The boundary's odds for the word being typed, when they are ready (Labs › Smart
    /// context autocorrect): the worker reranks completions with them, as the keys do.
    var neural: TypingLMSnapshot?
    var offensive: OffensiveWords
    var swearing: Bool
    var ownTerms: [String]

    struct Result: Sendable {
        var decision: TypingDecoder.Decision?
        var partnerDecision: TypingDecoder.Decision?
        var completions: [String]
    }

    func run() -> Result {
        Result(
            decision: decide(valid: valid),
            partnerDecision: needsPartnerDecision && !valid ? decide(valid: true) : nil,
            completions: completions
        )
    }

    /// The typing model's completions of the word being typed, the likeliest first. A prefix
    /// longer than six letters is only read once the neural model has the word's boundary
    /// (`neural`), whose odds rerank them; without it, the strip completes exactly as before.
    private var completions: [String] {
        guard let model, neural != nil || token.count <= 6 else { return [] }
        return model.completions(of: token.lowercased(), after: previous, allowing: allows, neural: neural)
    }

    func allows(_ word: String) -> Bool {
        !offensive.blocks(word, allowSwearing: swearing, after: previous)
            || ownTerms.contains { $0.caseInsensitiveCompare(word) == .orderedSame }
    }

    func decide(valid: Bool) -> TypingDecoder.Decision? {
        guard var decoder, let keys, token.count >= 2, taps.count == token.count,
              !token.contains("'") else { return nil }
        let lower = token.lowercased()
        if token != lower { decoder.parameters.contextualValidMargin = decoder.parameters.validMargin }
        func ownCapitals(_ word: String) -> Bool {
            word.dropFirst().contains(where: \.isUppercase)
                && !token.dropFirst().contains(where: \.isUppercase)
                && !vocabularySpellings.contains(word)
        }
        func decision(at keys: TypingDecoder.Keys) -> TypingDecoder.Decision? {
            var result = decoder.decide(taps: taps, typed: lower, previous: previous, literalIsValid: valid, keys: keys)
            if let replacement = result?.replacement, ownCapitals(replacement) {
                let readings = result?.readings ?? []
                result?.replacement = readings.lazy.map(\.text).first {
                    !ownCapitals($0) && decoder.replaces(
                        with: $0, taps: taps, typed: lower, previous: previous, literalIsValid: valid, keys: keys
                    ) == true
                }
            }
            return result
        }
        var result = decision(at: keys)
        if let baseline, let replacement = result?.replacement,
           !Self.isSingleNeighborSubstitution(from: lower, to: replacement.lowercased(), keys: baseline) {
            func clears(_ word: String) -> Bool? {
                decoder.replaces(with: word, taps: taps, typed: lower, previous: previous, literalIsValid: valid, keys: baseline)
            }
            switch clears(replacement) {
            case true?: break
            case false?:
                let readings = result?.readings ?? []
                result?.replacement = readings.lazy.map(\.text).first {
                    $0 != replacement && !ownCapitals($0) && clears($0) == true
                }
            case nil:
                result?.replacement = decision(at: baseline)?.replacement
            }
        }
        if let chosen = result?.replacement { result?.neuralDiagnostic?.chosen = chosen } else { result?.neuralDiagnostic?.chosen = nil }
        return result
    }

    /// Same-length single neighbour-key substitution on `keys`, allowed past Adaptive touch's
    /// baseline gate once personal centres already clear the full margin.
    private static func isSingleNeighborSubstitution(from typed: String, to candidate: String, keys: TypingDecoder.Keys) -> Bool {
        guard !candidate.contains(" "), keys.pitch.width > 0, keys.pitch.height > 0 else { return false }
        let a = Array(typed), b = Array(candidate)
        guard a.count == b.count else { return false }
        var diff: (Character, Character)?
        for (lhs, rhs) in zip(a, b) where lhs != rhs {
            guard diff == nil else { return false }
            diff = (lhs, rhs)
        }
        guard let (from, to) = diff, let p = keys.centres[from], let q = keys.centres[to] else { return false }
        let dx = abs(p.x - q.x) / keys.pitch.width
        let dy = abs(p.y - q.y) / keys.pitch.height
        return dx <= 1.15 && dy <= 1.15
    }
}

/// Generations are protected by a lock on both sides of the queue. Superseded queued
/// searches are skipped before decoding; a running search can finish but cannot publish.
nonisolated final class SuggestionWorker: @unchecked Sendable {
    enum Execution: Sendable { case background, immediate }
    let queue = DispatchQueue(label: "ly.anoma.hex.suggestions", qos: .userInitiated)
    private let lock = NSLock()
    private var generation: UInt64 = 0
    let execution: Execution

    init(execution: Execution = .background) { self.execution = execution }

    @discardableResult
    func invalidate() -> UInt64 {
        lock.lock()
        defer { lock.unlock() }
        generation += 1
        return generation
    }

    func isCurrent(_ value: UInt64) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return generation == value
    }

    @MainActor
    func submit<T: Sendable>(
        _ work: @escaping @Sendable () -> T,
        completion: @escaping @MainActor @Sendable (T) -> Void
    ) {
        let ticket = invalidate()
        if execution == .immediate {
            completion(work())
            return
        }
        queue.async { [self] in
            guard isCurrent(ticket) else { return }
            let result = work()
            guard isCurrent(ticket) else { return }
            Task { @MainActor [self] in
                guard isCurrent(ticket) else { return }
                completion(result)
            }
        }
    }
}

/// Tracks the suggestion strip's published context and any tail pills (`index >= 1`) carried
/// visually while an async `SuggestionWorker` search is in flight. Keeps slots 1–2 and dividers
/// from blanking/flashing on mid-word keystrokes while rejecting stale tail taps until fresh
/// results publish.
@MainActor
struct SuggestionStripState {
    private var contextPrefix: String?
    private var layoutRevision = -1
    var language: KeyboardLanguage?
    private var staleTail: [KeyboardSuggestion] = []

    mutating func clear(contextPrefix: String?, layoutRevision: Int, language: KeyboardLanguage) {
        staleTail = []
        self.contextPrefix = contextPrefix
        self.layoutRevision = layoutRevision
        self.language = language
    }

    mutating func recordFresh(before: String?, layoutRevision: Int, language: KeyboardLanguage) {
        let prefix: String
        if let before, let token = AutocorrectEngine.currentToken(in: before), before.hasSuffix(token) {
            prefix = String(before.dropLast(token.count))
        } else {
            prefix = before ?? ""
        }
        clear(contextPrefix: prefix, layoutRevision: layoutRevision, language: language)
    }

    mutating func carriedTail(
        before: String?,
        token: String,
        current: [KeyboardSuggestion],
        layoutRevision: Int,
        language: KeyboardLanguage,
        display: ([KeyboardSuggestion]) -> [KeyboardSuggestion]
    ) -> [KeyboardSuggestion] {
        let prefix = before.flatMap { $0.hasSuffix(token) ? String($0.dropLast(token.count)) : nil }
        let previousTail = Array(current.dropFirst().prefix(2).filter {
            switch $0.kind {
            case .primary, .secondary, .nextWord, .emoji: true
            case .keepLiteral, .revert, .swiped: false
            }
        })
        let sameContext = prefix != nil
            && contextPrefix == prefix
            && self.layoutRevision == layoutRevision
            && self.language == language
        for item in display(previousTail) where !staleTail.contains(item) {
            staleTail.append(item)
        }
        contextPrefix = prefix
        self.layoutRevision = layoutRevision
        self.language = language
        return sameContext ? previousTail : []
    }

    func rejects(_ suggestion: KeyboardSuggestion) -> Bool {
        guard !staleTail.isEmpty else { return false }
        switch suggestion.kind {
        case .keepLiteral, .revert, .swiped: return false
        case .primary, .secondary, .nextWord, .emoji: return staleTail.contains(suggestion)
        }
    }
}
