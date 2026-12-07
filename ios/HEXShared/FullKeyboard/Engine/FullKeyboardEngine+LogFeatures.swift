import Foundation

extension FullKeyboardEngine {
    /// Local log features only. Dictionary checks run only while recording is enabled.
    func correctionFeatures(from: String, to: String) -> [TypingLogField] {
        guard typingLog != nil else { return [] }
        let a = Array(from.lowercased()), b = Array(to.lowercased())
        func distance(spatial: Bool) -> Int {
            var previous = Array(0...b.count).map(Double.init)
            for (i, left) in a.enumerated() {
                var row = [Double(i + 1)]
                for (j, right) in b.enumerated() {
                    var substitution = left == right ? 0.0 : 1.0
                    if spatial, left != right,
                       let x = layout.keys.first(where: { $0.character == String(left) }),
                       let y = layout.keys.first(where: { $0.character == String(right) }) {
                        substitution = hypot(x.frame.midX - y.frame.midX, x.frame.midY - y.frame.midY)
                            / max(1, layout.letterWidth)
                    }
                    row.append(min(previous[j + 1] + 1, row[j] + 1, previous[j] + substitution))
                }
                previous = row
            }
            return Int(previous.last!.rounded())
        }
        func known(_ word: String) -> Bool {
            autocorrect.checker.isWordValid(word)
                || autocorrect.partner?.checker.isWordValid(word) == true
        }
        return [
            TypingLogField("editDist", .int(distance(spatial: false))),
            TypingLogField("keyDist", .int(distance(spatial: true))),
            TypingLogField("fromInDict", .bool(known(from))),
            TypingLogField("toInDict", .bool(known(to))),
            TypingLogField("partnerLanguage", .text(autocorrect.partner?.language.rawValue)),
        ]
    }

    /// Neural LM decision telemetry for a forward `autocorrect` edit. Returns `[]` while logging is off.
    func forwardLMFields(before leftContext: String, replacement: String, sureOnly: Bool) -> [TypingLogField] {
        guard typingLog != nil else { return [] }
        guard !sureOnly, autocorrect.typingLMReadsField, let typingLM = autocorrect.typingLM else {
            return [
                TypingLogField("lm_state", .string(TypingLMLookupState.off.rawValue)),
                TypingLogField("lm_changed_pick", .bool(false)),
            ]
        }
        let lookup = typingLM.lookupState(leftContext: leftContext)
        guard lookup == .hit else {
            return [
                TypingLogField("lm_state", .string(lookup.rawValue)),
                TypingLogField("lm_changed_pick", .bool(false)),
            ]
        }
        guard let diagnostic = autocorrect.lastFixNeuralDiagnostic else {
            var fields = [TypingLogField("lm_state", .string(TypingLMLookupState.off.rawValue))]
            if let ms = typingLM.lastPrefetchMS {
                fields.append(TypingLogField("lm_ms", .number(ms, places: 2)))
            }
            fields.append(TypingLogField("lm_changed_pick", .bool(false)))
            return fields
        }
        guard diagnostic.scored else {
            var fields = [TypingLogField("lm_state", .string(TypingLMLookupState.multiToken.rawValue))]
            if let ms = diagnostic.prefetchMS ?? typingLM.lastPrefetchMS {
                fields.append(TypingLogField("lm_ms", .number(ms, places: 2)))
            }
            fields.append(TypingLogField("lm_changed_pick", .bool(false)))
            return fields
        }
        var fields = [TypingLogField("lm_state", .string(TypingLMLookupState.hit.rawValue))]
        if let ms = diagnostic.prefetchMS ?? typingLM.lastPrefetchMS {
            fields.append(TypingLogField("lm_ms", .number(ms, places: 2)))
        }
        if let delta = diagnostic.deltaLogProb {
            fields.append(TypingLogField("lm_delta", .number(delta, places: 2)))
        }
        let chosen = (diagnostic.chosen ?? replacement).lowercased()
        let changed = chosen != diagnostic.bigramPick?.lowercased()
        fields.append(TypingLogField("lm_changed_pick", .bool(changed)))
        if changed {
            fields.append(TypingLogField("bigram_pick", .string(diagnostic.bigramPick ?? "<none>")))
        }
        return fields
    }

    /// Neural LM decision telemetry for a `swipe` insert edit, matching `#3512` conventions.
    /// Returns `[]` while logging is off.
    func swipeLMFields(
        leftContext: String,
        chosen: String,
        bigramPick: String?,
        diagnostic: SwipeNeuralBlend.Diagnostic?
    ) -> [TypingLogField] {
        guard typingLog != nil else { return [] }
        guard autocorrect.typingLMReadsField, let typingLM = autocorrect.typingLM else {
            return [
                TypingLogField("lm_state", .string(TypingLMLookupState.off.rawValue)),
                TypingLogField("lm_changed_pick", .bool(false)),
            ]
        }
        let lookup = typingLM.lookupState(leftContext: leftContext)
        guard lookup == .hit else {
            return [
                TypingLogField("lm_state", .string(lookup.rawValue)),
                TypingLogField("lm_changed_pick", .bool(false)),
            ]
        }
        guard let diagnostic, diagnostic.snapshotPresent else {
            var fields = [TypingLogField("lm_state", .string(TypingLMLookupState.off.rawValue))]
            if let ms = typingLM.lastPrefetchMS {
                fields.append(TypingLogField("lm_ms", .number(ms, places: 2)))
            }
            fields.append(TypingLogField("lm_changed_pick", .bool(false)))
            return fields
        }
        let chosenLower = chosen.lowercased()
        let bigramLower = bigramPick?.lowercased()
        let changed = bigramLower != nil && chosenLower != bigramLower
        let chosenLP = diagnostic.logProbs[chosenLower]
        let bigramLP = bigramLower.flatMap { diagnostic.logProbs[$0] }
        let scored = diagnostic.scored && (chosenLP != nil || changed)
        guard scored else {
            var fields = [TypingLogField("lm_state", .string(TypingLMLookupState.multiToken.rawValue))]
            if let ms = diagnostic.prefetchMS ?? typingLM.lastPrefetchMS {
                fields.append(TypingLogField("lm_ms", .number(ms, places: 2)))
            }
            fields.append(TypingLogField("lm_changed_pick", .bool(false)))
            return fields
        }
        var fields = [TypingLogField("lm_state", .string(TypingLMLookupState.hit.rawValue))]
        if let ms = diagnostic.prefetchMS ?? typingLM.lastPrefetchMS {
            fields.append(TypingLogField("lm_ms", .number(ms, places: 2)))
        }
        if let chosenLP, let bigramLP {
            fields.append(TypingLogField("lm_delta", .number(chosenLP - bigramLP, places: 2)))
        }
        fields.append(TypingLogField("lm_changed_pick", .bool(changed)))
        if changed, let bigramPick {
            fields.append(TypingLogField("bigram_pick", .string(bigramPick)))
        }
        return fields
    }
}
