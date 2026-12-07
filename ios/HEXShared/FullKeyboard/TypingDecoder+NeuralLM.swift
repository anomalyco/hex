import Foundation

/// Settings › Labs › Smart context autocorrect in the decoder: the neural typing model's odds
/// for the word being typed, read from a snapshot worked out at the word's boundary
/// (`TypingLMSnapshot`). With no snapshot (`neural` nil: the switch off, nothing downloaded,
/// the odds not ready yet, the first word of a line) every cost below is the typing model's
/// own, and the decoder decides exactly as it does without the model.
///
/// Only a word the neural model writes as one token, and whose token is that word, has its
/// odds in a snapshot (`neuralOdds`); any other keeps the typing model's cost. So that the
/// two never meet on different scales, each reading's gain is taken against one measure: what
/// you typed, when it is a word with odds of its own, or else the reading the typing model
/// likes best, which keeps its cost while the others move against it. And mixing the two
/// never takes a correction away: one the typing model alone would make stands unless the
/// neural model itself objects (`neuralAllows`, `TypingDecoder.decide`).
extension TypingDecoder {
    /// Non-blocking neural diagnostic captured only when `recordsNeuralDiagnostic` is true
    /// (opt-in typing logs). Never alters scoring or the chosen replacement.
    struct NeuralDiagnostic: Equatable, Sendable {
        /// True when the snapshot had single-token odds for this decision's frame and chosen word
        /// (or altered the chosen word via another single-token candidate).
        var scored: Bool
        /// Boundary prefetch inference duration in ms, when reported by the snapshot.
        var prefetchMS: Double?
        /// `ln P(chosen) - ln P(typed)` in nats when both have single-token odds.
        var deltaLogProb: Double?
        /// Final replacement chosen with neural scoring (`nil` if kept literal).
        var chosen: String?
        /// Replacement `.hextm` alone would have chosen without neural odds or `neuralAllows`.
        var bigramPick: String?
    }

    func makeNeuralDiagnostic(
        neural: TypingLMSnapshot,
        frame: NeuralFrame?,
        replacement: String?,
        bigramPick: String?,
        neuralApplied: Bool
    ) -> NeuralDiagnostic {
        let chosenLogProb = replacement.flatMap { word in
            word.contains(" ") ? nil : neuralOdds(of: word, in: neural)
        }
        let changed = replacement?.lowercased() != bigramPick?.lowercased()
        let scored = frame != nil && (chosenLogProb != nil || (neuralApplied && changed))
        let delta: Double? = if let chosenLogProb, let literalLogProb = frame?.literalLogProb {
            chosenLogProb - literalLogProb
        } else {
            nil
        }
        return NeuralDiagnostic(
            scored: scored,
            prefetchMS: neural.prefetchMS,
            deltaLogProb: delta,
            chosen: replacement,
            bigramPick: bigramPick
        )
    }

    /// One decision's view of the neural model.
    struct NeuralFrame: Sendable {
        let snapshot: TypingLMSnapshot
        /// ln P of what you typed, when it is a word.
        let literalLogProb: Double?
        /// How much the blend moved what you typed (its blended language cost less the typing
        /// model's): taken off every blended reading, so its gain is on the blended scale
        /// though `Decision.literalCost` stays on the typing model's.
        let shift: Double
    }

    /// The neural model's ln P(word), for a word the typing model knows: how rare it finds the
    /// word tells whether the model's one token for it is the word (`TypingLMSnapshot.logProb`).
    func neuralOdds(of word: String, in snapshot: TypingLMSnapshot) -> Double? {
        guard let index = model.index(of: word.lowercased()) else { return nil }
        return snapshot.logProb(of: word, rarity: model.unigramCost(index))
    }

    /// The frame for a word typed as `typed`. None for one of your own words, which the
    /// neural model never argues against, and none for a word whose own odds it doesn't have.
    /// `readings`: the typing model's own readings of the taps (`cost` with the taps', `lm`
    /// the language cost alone), for a word that is no word to be measured against.
    func neuralFrame(
        typed: String, literalLM: Double, isKnownWord: Bool, isYours: Bool,
        readings: [(text: String, cost: Double, lm: Double)]
    ) -> NeuralFrame? {
        guard let neural, !isYours else { return nil }
        guard isKnownWord else {
            // No word, so nothing of its own to measure from: the reading the typing model
            // likes best, of those with odds, keeps its cost and the others move against it.
            var shift = 0.0
            if let anchor = readings.filter({ neuralOdds(of: $0.text, in: neural) != nil }).min(by: { $0.cost < $1.cost }),
               let logProb = neuralOdds(of: anchor.text, in: neural) {
                shift = TypingLMBlend.cost(hextm: anchor.lm, logProb: logProb) - anchor.lm
            }
            return NeuralFrame(snapshot: neural, literalLogProb: nil, shift: shift)
        }
        guard let logProb = neuralOdds(of: typed, in: neural) else { return nil }
        let shift = TypingLMBlend.cost(hextm: literalLM, logProb: logProb) - literalLM
        return NeuralFrame(snapshot: neural, literalLogProb: logProb, shift: shift)
    }

    /// `word`'s language cost: `hextm` (the typing model's) blended with the neural model's
    /// where the frame has the word's exact odds.
    func neuralLM(_ hextm: Double, word: String, frame: NeuralFrame?) -> Double {
        guard let frame, let logProb = neuralOdds(of: word, in: frame.snapshot) else { return hextm }
        return TypingLMBlend.cost(hextm: hextm, logProb: logProb) - frame.shift
    }

    /// Whether `reading` may take a real word's place as far as the neural model goes: it must
    /// prefer the reading by `TypingLMBlend.validMargin` on its own odds, whatever the taps
    /// and the typing model add. Always true where it has nothing exact to say (a longer
    /// reading, two words) and for one of your own words: those keep the decoder's margin alone.
    func neuralAllows(_ reading: String, accentOnly: Bool, frame: NeuralFrame?) -> Bool {
        guard let frame, let literal = frame.literalLogProb, !reading.contains(" "),
              let logProb = neuralOdds(of: reading, in: frame.snapshot) else { return true }
        if let codes = model.encode(reading.lowercased()), userWords.index(of: codes) != nil { return true }
        return logProb - literal >= (accentOnly ? TypingLMBlend.accentMargin : TypingLMBlend.validMargin)
    }
}