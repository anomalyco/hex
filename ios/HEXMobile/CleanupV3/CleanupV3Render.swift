import Foundation

/// Schema-3 structural decoder and delta-only renderer (`src/dictation/cleanup/v2/v3.rs` + `v3/render.rs`).
nonisolated enum CleanupV3Decoder {
    private static let closingWrappers: Set<Unicode.Scalar> = [
        "\"", "'", "\u{201d}", "\u{2019}", ")", "]", "}",
    ]
    private static let trailingClauseMarks: Set<Unicode.Scalar> = [
        ",", ".", "?", "!", ";", ":", "\u{2014}", "\u{2013}",
    ]
    private static let rawPunctMarks: Set<Unicode.Scalar> = [
        ",", ".", "?", "!", ";", ":",
    ]
    private static let terminalMarks: Set<Unicode.Scalar> = [
        ".", "?", "!",
    ]

    static func decode(
        atoms: CleanupV3Atoms,
        logits: [CleanupV3Logits],
        config: CleanupV3Config,
        asr: CleanupV3Asr,
        protectedTerms: CleanupV3ProtectedTerms
    ) throws -> (rendered: String, states: [Int], restored: Int) {
        guard atoms.items.count == logits.count else {
            throw CleanupV3Config.ConfigError.invalid("cleanup v3 atom count mismatch")
        }
        let settings = config.decode(for: asr)
        var emissions = logits.map(\.action)
        if !settings.deleteOpeners {
            for index in emissions.indices {
                emissions[index][1] = -.infinity
                emissions[index][2] = -.infinity
            }
        }
        var states = CleanupV3CRF.actionCRF(config.actionCRF, keepBias: settings.keepBias)
            .gated(emissions, floor: settings.minSpanProb)
        let spans = CleanupV3CRF.spanCRF().viterbi(logits.map(\.span))
        var actions = states.map(CleanupV3Action.fromState)
        let paired = states.map { $0 >= 11 }
        let words = atoms.items.map(\.core)
        let restored = CleanupV3Safety.enforce(
            words: words,
            actions: &actions,
            paired: paired,
            terms: protectedTerms
        )
        for index in states.indices where !actions[index].isDelete {
            states[index] = 0
        }
        let rendered = render(
            atoms: atoms,
            logits: logits,
            actions: actions,
            spans: spans,
            pair: config.punctPair,
            decode: settings,
            asr: asr
        )
        return (rendered, states, restored)
    }

    private static func winner(_ logits: [Float], floor: Double) -> Int {
        var peak: Float = -.infinity
        for value in logits where value > peak {
            peak = value
        }
        guard peak.isFinite else { return 0 }
        let best = logits.firstIndex(of: peak) ?? 0
        var total = 0.0
        for value in logits {
            total += exp(Double(value - peak))
        }
        return (1.0 / total) >= floor ? best : 0
    }

    static func casing(_ raw: String, edit: Int) -> String {
        let scalars = Array(raw.unicodeScalars)
        guard let first = scalars.first else { return "" }
        switch edit {
        case 1:
            var out = String(first).uppercased()
            var tail = String.UnicodeScalarView()
            tail.append(contentsOf: scalars.dropFirst())
            out.append(String(tail))
            return out
        case 2:
            var out = String(first).lowercased()
            var tail = String.UnicodeScalarView()
            tail.append(contentsOf: scalars.dropFirst())
            out.append(String(tail))
            return out
        case 3:
            return raw.uppercased()
        default:
            return raw
        }
    }

    static func punctuation(core: String, sep: String, edit: Int, next: String?) -> (String, String) {
        if edit == 0 || (next == nil && (edit == 7 || edit == 8)) {
            return (core, sep)
        }
        let scalars = Array(core.unicodeScalars)
        var end = scalars.count
        while end > 0 && closingWrappers.contains(scalars[end - 1]) {
            end -= 1
        }
        var bareEnd = end
        while bareEnd > 0 && trailingClauseMarks.contains(scalars[bareEnd - 1]) {
            bareEnd -= 1
        }
        let bare = string(scalars[0..<bareEnd])
        let suffix = string(scalars[end..<scalars.count])
        let mark: String = switch edit {
        case 2: ","
        case 3: "."
        case 4: "?"
        case 5: "!"
        case 6: ":"
        default: ""
        }
        let out = "\(bare)\(mark)\(suffix)"

        var gapScalars = String.UnicodeScalarView()
        for ch in sep.unicodeScalars where ch != "\u{2014}" && ch != "\u{2013}" && ch != "-" {
            gapScalars.append(ch)
        }
        var gap = String(gapScalars)
        switch edit {
        case 7:
            gap = "\n"
        case 8:
            gap = "\n- "
        default:
            if gap.isEmpty,
               !sep.isEmpty,
               let right = next {
                let rightFirstCJK = right.unicodeScalars.first.map(CleanupV3Atoms.cjk) ?? false
                let bareLastCJK = bare.unicodeScalars.last.map(CleanupV3Atoms.cjk) ?? false
                if !rightFirstCJK && !bareLastCJK {
                    gap.append(" ")
                }
            }
        }
        return (out, gap)
    }

    static func render(
        atoms: CleanupV3Atoms,
        logits: [CleanupV3Logits],
        actions: [CleanupV3Action],
        spans: [Int],
        pair: CleanupV3PairReadout,
        decode: CleanupV3Decode,
        asr: CleanupV3Asr
    ) -> String {
        let kept = actions.enumerated().compactMap { index, action in
            action.isDelete ? nil : index
        }
        var out = atoms.leading
        let spanKinds: [CleanupV3SpanKind] = [.number, .email, .url, .code, .unit]

        var m = 0
        while m < kept.count {
            let start = kept[m]
            var i = start
            var core = atoms.items[i].core
            var consumed = 1

            if decode.useItn && spans[i] % 2 == 1 {
                var end = i + 1
                while end < actions.count && spans[end] == spans[i] + 1 {
                    end += 1
                }
                let kind = spanKinds[(spans[i] - 1) / 2]
                let spanWords = atoms.items[i..<end].map(\.core)
                if actions[i..<end].allSatisfy({ !$0.isDelete }),
                   let formatted = CleanupV3ITN.formatWithPunctuation(kind, tokens: spanWords) {
                    core = formatted
                    consumed = end - i
                    i = end - 1
                }
            }

            let atom = atoms.items[i]
            let next = (m + consumed < kept.count) ? kept[m + consumed] : nil
            let right = next ?? actions.count
            let seam = right > i + 1

            var features = [Float](repeating: 0, count: 131)
            for k in 0..<64 {
                features[k] = logits[i].left[k]
            }
            if let j = next {
                for k in 0..<64 {
                    features[64 + k] = logits[j].right[k]
                }
            }
            features[128] = seam ? 1 : 0
            let hasCommaOrDash = atom.core.hasSuffix(",")
                || atom.trailingSep.contains("\u{2014}")
                || atom.trailingSep.contains("\u{2013}")
                || atom.trailingSep.contains("--")
            features[129] = hasCommaOrDash ? 1 : 0
            let hadDeletedTerminal = ((i + 1) < right) && atoms.items[(i + 1)..<right].contains { deleted in
                endsWithScalar(in: terminalMarks, strippingClosingWrappersFrom: deleted.core)
            }
            features[130] = hadDeletedTerminal ? 1 : 0

            var scores = [Float](repeating: 0, count: 9)
            for row in 0..<9 {
                var sum = pair.bias[row]
                let weights = pair.weight[row]
                for col in 0..<131 {
                    sum += weights[col] * features[col]
                }
                scores[row] = sum
            }

            let rawPunct = endsWithScalar(in: rawPunctMarks, strippingClosingWrappersFrom: atom.core)
                || atom.trailingSep.contains("\u{2014}")
                || atom.trailingSep.contains("\u{2013}")
                || atom.trailingSep.contains("--")

            for edit in 1..<9 {
                let allowed: Bool
                if asr.punctuated {
                    allowed = (seam || rawPunct) && (1...4).contains(edit)
                } else {
                    allowed = seam || (!rawPunct && (2...4).contains(edit))
                }
                if !allowed || (next == nil && (edit == 7 || edit == 8)) {
                    scores[edit] = -.infinity
                }
            }

            let surfaceLocked = CleanupV3Safety.surfaceLocked(core)
                || atoms.items[start...i].contains { CleanupV3Safety.surfaceLocked($0.core) }
            let punctFloor = (asr.punctuated && !seam)
                ? Double(decode.minNonseamPunctEditProb)
                : decode.minPunctEditProb
            let punctEdit = surfaceLocked ? 0 : winner(scores, floor: punctFloor)

            let caseLocked = CleanupV3Safety.caseLocked(core)
                || atoms.items[start...i].contains { CleanupV3Safety.caseLocked($0.core) }
            let caseEdit = caseLocked ? 0 : winner(logits[start].casing, floor: decode.minCaseEditProb)

            let casedCore = casing(core, edit: caseEdit)
            let trailing = (next == nil && seam)
                ? (atoms.items.last?.trailingSep ?? atom.trailingSep)
                : atom.trailingSep
            let (finalCore, sep) = punctuation(
                core: casedCore,
                sep: trailing,
                edit: punctEdit,
                next: next.map { atoms.items[$0].core }
            )
            out.append(finalCore)
            out.append(sep)
            m += consumed
        }

        return decode.useItn ? CleanupV3Clock.formatText(out) : out
    }

    private static func endsWithScalar(
        in set: Set<Unicode.Scalar>,
        strippingClosingWrappersFrom text: String
    ) -> Bool {
        let scalars = Array(text.unicodeScalars)
        var end = scalars.count
        while end > 0 && closingWrappers.contains(scalars[end - 1]) {
            end -= 1
        }
        guard end > 0 else { return false }
        return set.contains(scalars[end - 1])
    }

    private static func string(_ slice: ArraySlice<Unicode.Scalar>) -> String {
        var view = String.UnicodeScalarView()
        view.append(contentsOf: slice)
        return String(view)
    }
}