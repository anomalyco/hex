import Foundation

/// Settings › Labs › Smart context autocorrect in Swipe typing: re-ranks a swipe stroke's
/// `SwipeDecoder` candidates using the already-loaded `TypingLMSnapshot` worked out at the word
/// boundary (`KeyboardNeuralLM.shared`).
///
/// Zero waiting on `@MainActor`, zero extra RAM, and zero network requests: when no snapshot is
/// ready (switch off, model unloaded, first word of a field/line, stale/in-flight prefetch, or a
/// protected field), swipe decoding falls back to `.hextm` byte-identically.
nonisolated enum SwipeNeuralBlend {
    /// Neural share of a swiped candidate's language cost (`hextm` vs `-ln P(word | context)`).
    /// Tuned against `HexTypingLM-38M-v1-fp16` on noisy held-out swipe sentences and proper-noun
    /// context pairs while holding `en` / `es` / `fr` / `de` single- vs multi-token balance.
    static let weight = TypingLMBlend.weight
    /// Upper bound on how many nats (unweighted LM delta) a single-token neural reading may gain
    /// over `.hextm`, preserving strong proper-noun and context flips without letting high-prior
    /// single-token words overrun geometrically tighter multi-token targets.
    static let maxBoost = 5.0
    /// Tighter upper bound on single-token neural penalties so a single-token target word is not
    /// pushed below an unscored multi-token rival whose true neural probability is unknown
    /// (observed on `en`/`fr`/`de` noisy swipe sweeps: e.g. `told->todd`, `va->ça`, `machte->lachte`).
    static let maxPenalty = 3.0
    /// Decoder candidate pool width when a neural snapshot is present (`8` when off).
    static let candidateLimit = 16
    /// Live strip preview pool width when a neural snapshot is present (`3` when off).
    static let previewCandidateLimit = 8

    /// Non-blocking neural LM telemetry captured only while opt-in typing logs record
    /// (`engine.typingLog != nil`). Never alters ranking or the committed word.
    struct Diagnostic: Equatable, Sendable {
        var snapshotPresent: Bool
        /// True when at least one candidate with single-token odds participated in ranking.
        var scored: Bool
        var prefetchMS: Double?
        /// Unfiltered `.hextm`-only ordered readings (after rare-name cost), for deriving
        /// `bigram_pick` after `swipeReadings` and `swipeRetries` filtering.
        var bigramReadings: [String]
        /// Single-token `ln P(word | context)` keyed by lowercased candidate text.
        var logProbs: [String: Double]
    }

    /// Whole-word single-token `ln P(word | context)` guarded by the exact rarity check from
    /// `TypingDecoder+NeuralLM`, evaluating lowercase, capitalised (for proper nouns such as
    /// `"Monday"`, `"January"`, `"Thailand"`, `"London"`, `"Mary"`), and any mixed-case model
    /// spelling (`"iPhone"`, `"YouTube"`, `"iPad"`).
    ///
    /// Taking `max` never double-counts `KeyboardNeuralLM`'s own first-letter `logsumexp`
    /// (`logProb("monday") == logProb("Monday")`), rescues internal-capital spellings, and handles
    /// case-sensitive `TypingLMSnapshot` doubles cleanly.
    static func logProb(
        of word: String,
        model: TypingDecoderModel,
        spelling: String? = nil,
        in snapshot: TypingLMSnapshot
    ) -> Double? {
        let lower = word.lowercased()
        guard let index = model.index(of: lower), let first = lower.first else { return nil }
        let rarity = model.unigramCost(index)
        var best = snapshot.logProb(of: lower, rarity: rarity)
        let capitalised = first.uppercased() + lower.dropFirst()
        if capitalised != lower, let capProb = snapshot.logProb(of: capitalised, rarity: rarity) {
            best = best.map { max($0, capProb) } ?? capProb
        }
        if let spelling, spelling != lower, spelling != capitalised,
           let spelledProb = snapshot.logProb(of: spelling, rarity: rarity) {
            best = best.map { max($0, spelledProb) } ?? spelledProb
        }
        if word != lower, word != capitalised, word != spelling,
           let ownProb = snapshot.logProb(of: word, rarity: rarity) {
            best = best.map { max($0, ownProb) } ?? ownProb
        }
        return best
    }

    /// Applies `rareNameCost` first (matching `SwipeTyping`'s baseline order byte-identically)
    /// and, when `snapshot` is non-nil, blends single-token neural odds into each candidate's cost.
    ///
    /// User `ownWords` are never penalised by the neural model, and a custom out-of-model own word
    /// leading on `.hextm` stays rank 1 so neural boosts never bury Contacts or custom vocabulary.
    static func rank(
        _ candidates: [SwipeDecoder.Candidate],
        model: TypingDecoderModel,
        snapshot: TypingLMSnapshot?,
        rareNameCost: Double,
        isRareName: (String) -> Bool,
        spelling: (String) -> String?,
        weight: Double = SwipeNeuralBlend.weight,
        maxBoost: Double = SwipeNeuralBlend.maxBoost,
        maxPenalty: Double = SwipeNeuralBlend.maxPenalty,
        recordDiagnostic: Bool = false
    ) -> (candidates: [SwipeDecoder.Candidate], diagnostic: Diagnostic?) {
        let baseRanked: [SwipeDecoder.Candidate] = candidates
            .map { item in
                var adjusted = item
                if isRareName(item.text) { adjusted.cost += rareNameCost }
                return adjusted
            }
            .enumerated()
            .sorted { $0.element.cost != $1.element.cost ? $0.element.cost < $1.element.cost : $0.offset < $1.offset }
            .map(\.element)

        guard let snapshot, !baseRanked.isEmpty, weight > 0 else {
            let diagnostic = recordDiagnostic
                ? Diagnostic(
                    snapshotPresent: snapshot != nil,
                    scored: false,
                    prefetchMS: snapshot?.prefetchMS,
                    bigramReadings: baseRanked.map(\.text),
                    logProbs: [:]
                )
                : nil
            return (baseRanked, diagnostic)
        }

        let protectTopCustomOwnWord = baseRanked[0].isOwnWord
            && model.index(of: baseRanked[0].text.lowercased()) == nil
        let customFloorCost = baseRanked[0].cost

        var scoredAny = false
        var logProbs: [String: Double] = recordDiagnostic ? Dictionary(minimumCapacity: baseRanked.count) : [:]
        var blended: [SwipeDecoder.Candidate] = []
        blended.reserveCapacity(baseRanked.count)

        for (idx, item) in baseRanked.enumerated() {
            var updated = item
            let lower = item.text.lowercased()
            if let lp = logProb(of: item.text, model: model, spelling: spelling(lower), in: snapshot) {
                scoredAny = true
                if recordDiagnostic { logProbs[lower] = lp }
                let neuralCost = min(TypingLMBlend.cap, max(0, -lp))
                let rawDelta = neuralCost - item.lm
                let clampedDelta = min(maxPenalty, max(-maxBoost, rawDelta))
                let costDelta = item.lmWeight * weight * clampedDelta
                if item.isOwnWord {
                    updated.cost += min(0, costDelta)
                } else {
                    updated.cost += costDelta
                }
            }
            if protectTopCustomOwnWord, idx > 0, updated.cost <= customFloorCost {
                updated.cost = customFloorCost + 1e-6 * Double(idx)
            }
            blended.append(updated)
        }

        let reranked = blended
            .enumerated()
            .sorted { $0.element.cost != $1.element.cost ? $0.element.cost < $1.element.cost : $0.offset < $1.offset }
            .map(\.element)

        let diagnostic = recordDiagnostic
            ? Diagnostic(
                snapshotPresent: true,
                scored: scoredAny,
                prefetchMS: snapshot.prefetchMS,
                bigramReadings: baseRanked.map(\.text),
                logProbs: logProbs
            )
            : nil
        return (reranked, diagnostic)
    }

    /// Builds up to `RetroactiveWordRepair.State.maxCandidates` runner-up geometric candidates
    /// strictly from the swipe decoder's own readings (never hallucinated), excluding the chosen
    /// reading and any reading demoted by `SwipeRetries`.
    static func repairCandidates(
        from scored: [SwipeDecoder.Candidate],
        chosen: String,
        model: TypingDecoderModel,
        rejected: Set<String>
    ) -> [RetroactiveWordRepair.Candidate] {
        let chosenLower = chosen.lowercased()
        let chosenGeo = scored.first { $0.text.lowercased() == chosenLower }?.geo
            ?? scored.first?.geo ?? 0
        var seen: Set<String> = [chosenLower]
        var out: [RetroactiveWordRepair.Candidate] = []
        out.reserveCapacity(RetroactiveWordRepair.State.maxCandidates)
        for item in scored {
            let lower = item.text.lowercased()
            guard !rejected.contains(lower), seen.insert(lower).inserted else { continue }
            let wordIndex = model.index(of: lower).map(Int32.init) ?? -1
            let deltaGeo = max(0, item.geo - chosenGeo)
            // Keep only geometrically plausible runner-ups so `scoreClause` stays focused and fast.
            guard deltaGeo <= 8.0 else { continue }
            out.append(RetroactiveWordRepair.Candidate(
                wordIndex: wordIndex,
                word: item.text,
                deltaTouch: deltaGeo,
                kind: .substitution
            ))
            if out.count >= RetroactiveWordRepair.State.maxCandidates { break }
        }
        return out
    }
}
