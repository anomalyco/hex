import Foundation

extension TypingDecoder {
    /// Geometric centres, not Gaussian means: a learned offset must not turn a precise
    /// literal into evidence for another word. Missing or stale tap sequences do not count.
    static func areCentered(_ taps: [CGPoint], on word: String, keys: Keys) -> Bool {
        guard !taps.isEmpty, taps.count == word.count else { return false }
        return zip(taps, word.lowercased()).allSatisfy { tap, letter in
            guard let center = keys.centres[letter] else { return false }
            return hypot(tap.x - center.x, tap.y - center.y) <= 0.01
        }
    }

    /// Keep the seven-nat wall except for a single spatially ambiguous substitution with
    /// strong explicit left context. Edits, short words, unknown pairs and exact taps keep it.
    func contextualMargin(
        _ margin: Double, typed: String, reading: String, previous: String?, literalLM: Double,
        costs: [[Double]], taps: [CGPoint], keys: Keys
    ) -> Double {
        guard model.language == "en", typed.count >= 3, reading.count == typed.count,
              let previous, model.hasPair(previous, reading),
              let candidateLM = model.cost(of: reading, after: previous), literalLM - candidateLM >= 3,
              let literal = model.encode(typed), let candidate = model.encode(reading),
              !Self.areCentered(taps, on: typed, keys: keys) else { return margin }
        let differences = literal.indices.filter { literal[$0] != candidate[$0] }
        guard differences.count == 1, let changed = differences.first,
              costs[changed][Int(candidate[changed])] - costs[changed][Int(literal[changed])] <= 1.5 else { return margin }
        return min(margin, parameters.contextualValidMargin)
    }
}
