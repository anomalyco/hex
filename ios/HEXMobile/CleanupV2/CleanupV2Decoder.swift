import Foundation

/// Action head predictions from Cleanup Tagger v2.
nonisolated enum CleanupV2Action: Int, CaseIterable, Equatable, Sendable {
    case keep = 0
    case deleteFiller = 1
    case deleteOpener = 2
    case deleteRestart = 3
    case deleteCorrection = 4

    var isDelete: Bool { self != .keep }

    var label: String {
        switch self {
        case .keep: "KEEP"
        case .deleteFiller: "DELETE_FILLER"
        case .deleteOpener: "DELETE_OPENER"
        case .deleteRestart: "DELETE_RESTART"
        case .deleteCorrection: "DELETE_CORRECTION"
        }
    }

    init?(label: String) {
        guard let found = Self.allCases.first(where: { $0.label == label }) else { return nil }
        self = found
    }
}

/// Punctuation-after head predictions (`punct_after`) from Cleanup Tagger v2.
nonisolated enum CleanupV2Punct: Int, CaseIterable, Equatable, Sendable {
    case none = 0
    case comma = 1
    case period = 2
    case question = 3
    case exclamation = 4
    case colon = 5
    case newline = 6
    case bullet = 7

    var text: String {
        switch self {
        case .none: ""
        case .comma: ","
        case .period: "."
        case .question: "?"
        case .exclamation: "!"
        case .colon: ":"
        case .newline: "\n"
        case .bullet: "\n- "
        }
    }

    var label: String {
        switch self {
        case .none: "NONE"
        case .comma: "COMMA"
        case .period: "PERIOD"
        case .question: "QUESTION"
        case .exclamation: "EXCLAMATION"
        case .colon: "COLON"
        case .newline: "NEWLINE"
        case .bullet: "BULLET"
        }
    }

    init?(label: String) {
        guard let found = Self.allCases.first(where: { $0.label == label }) else { return nil }
        self = found
    }
}

/// Case head predictions from Cleanup Tagger v2.
nonisolated enum CleanupV2Case: Int, CaseIterable, Equatable, Sendable {
    case keep = 0
    case lower = 1
    case title = 2
    case upper = 3

    var label: String {
        switch self {
        case .keep: "KEEP"
        case .lower: "LOWER"
        case .title: "TITLE"
        case .upper: "UPPER"
        }
    }

    init?(label: String) {
        guard let found = Self.allCases.first(where: { $0.label == label }) else { return nil }
        self = found
    }
}

/// BIO span head predictions from Cleanup Tagger v2.
nonisolated enum CleanupV2Span: Equatable, Sendable {
    case outside
    case begin(CleanupV2SpanKind)
    case inside(CleanupV2SpanKind)

    static let allCases: [CleanupV2Span] = [
        .outside,
        .begin(.number), .inside(.number),
        .begin(.email), .inside(.email),
        .begin(.url), .inside(.url),
        .begin(.code), .inside(.code),
        .begin(.unit), .inside(.unit),
    ]

    var kind: CleanupV2SpanKind? {
        switch self {
        case .outside: nil
        case .begin(let kind), .inside(let kind): kind
        }
    }

    var label: String {
        switch self {
        case .outside: "O"
        case .begin(.number): "B_NUMBER"
        case .inside(.number): "I_NUMBER"
        case .begin(.email): "B_EMAIL"
        case .inside(.email): "I_EMAIL"
        case .begin(.url): "B_URL"
        case .inside(.url): "I_URL"
        case .begin(.code): "B_CODE"
        case .inside(.code): "I_CODE"
        case .begin(.unit): "B_UNIT"
        case .inside(.unit): "I_UNIT"
        }
    }

    init?(label: String) {
        guard let found = Self.allCases.first(where: { $0.label == label }) else { return nil }
        self = found
    }
}

/// All four decoded heads for one spoken word.
nonisolated struct CleanupV2Tag: Equatable, Sendable {
    var action: CleanupV2Action
    var punct: CleanupV2Punct
    /// Softmax probability of `punct` in basis points (`0...10_000`).
    var punctProbBps: UInt16
    var casing: CleanupV2Case
    var span: CleanupV2Span

    static let keep = CleanupV2Tag(
        action: .keep,
        punct: .none,
        punctProbBps: 0,
        casing: .keep,
        span: .outside
    )

    init(
        action: CleanupV2Action = .keep,
        punct: CleanupV2Punct = .none,
        punctProbBps: UInt16 = 0,
        casing: CleanupV2Case = .keep,
        span: CleanupV2Span = .outside
    ) {
        self.action = action
        self.punct = punct
        self.punctProbBps = punctProbBps
        self.casing = casing
        self.span = span
    }

    init?(action: String, punct: String, casing: String, span: String) {
        guard let a = CleanupV2Action(label: action),
              let p = CleanupV2Punct(label: punct),
              let c = CleanupV2Case(label: casing),
              let s = CleanupV2Span(label: span) else {
            return nil
        }
        self.init(action: a, punct: p, punctProbBps: 0, casing: c, span: s)
    }
}

/// Raw logits for one word across all four model heads.
nonisolated struct CleanupV2WordLogits: Equatable, Sendable {
    static let actionCount = 5
    static let punctCount = 8
    static let caseCount = 4
    static let spanCount = 11

    let action: [Float]
    let punct: [Float]
    let casing: [Float]
    let span: [Float]

    init(action: [Float], punct: [Float], casing: [Float], span: [Float]) {
        self.action = action
        self.punct = punct
        self.casing = casing
        self.span = span
    }
}

/// Decoding calibration parameters (mirrors `Decode` in `src/dictation/cleanup/v2/decode.rs`).
nonisolated struct CleanupV2DecodeConfig: Equatable, Sendable {
    var keepBias: Double = 0.20
    var minEditProb: Double = 0.50
    var deleteOpeners: Bool = false
    var useITN: Bool = true
    var applyCasePunct: Bool = false

    static let `default` = CleanupV2DecodeConfig()
}

/// GECToR confidence-bias decoding, safety guards, and transcript rendering for Cleanup Tagger v2.
///
/// Mirrors `src/dictation/cleanup/v2/decode.rs` and `src/dictation/cleanup/v2/render.rs`.
nonisolated enum CleanupV2Decoder {
    /// Expected label schema in `runtime.json`, in exact head/class order.
    static let schemaLabels: [(head: String, labels: [String])] = [
        ("action", CleanupV2Action.allCases.map(\.label)),
        ("punct_after", CleanupV2Punct.allCases.map(\.label)),
        ("case", CleanupV2Case.allCases.map(\.label)),
        ("span", CleanupV2Span.allCases.map(\.label)),
    ]

    // MARK: Logit Decoding

    private static func softmax(_ logits: [Float]) -> [Double] {
        guard !logits.isEmpty else { return [] }
        var peak = -Double.infinity
        for x in logits {
            let v = Double(x)
            if v > peak { peak = v }
        }
        var exps = [Double](repeating: 0, count: logits.count)
        var total = 0.0
        for i in logits.indices {
            let e = exp(Double(logits[i]) - peak)
            exps[i] = e
            total += e
        }
        return exps.map { $0 / total }
    }

    private static func argmax(_ logits: [Float]) -> Int {
        guard !logits.isEmpty else { return 0 }
        var best = 0
        for index in 1..<logits.count where logits[index] > logits[best] {
            best = index
        }
        return best
    }

    /// Decodes one word's action under GECToR's `keepBias` and `minEditProb`.
    static func decodeAction(_ logits: [Float], config: CleanupV2DecodeConfig) -> CleanupV2Action {
        guard logits.count == CleanupV2WordLogits.actionCount else { return .keep }
        let probs = softmax(logits)
        var best = 0
        var bestScore = probs[0] + config.keepBias
        for cls in 1..<probs.count {
            if probs[cls] > bestScore {
                best = cls
                bestScore = probs[cls]
            }
        }
        if best != 0 && probs[best] < config.minEditProb {
            return .keep
        }
        return CleanupV2Action.allCases[best]
    }

    /// One word's winning punctuation class and its softmax confidence in basis points (`0...10_000`).
    static func decodePunctWithProbBps(_ logits: [Float]) -> (CleanupV2Punct, UInt16) {
        guard logits.count == CleanupV2WordLogits.punctCount else { return (.none, 0) }
        let best = argmax(logits)
        let prob = softmax(logits)[best]
        let clamped = min(1.0, max(0.0, prob))
        let bps = UInt16((clamped * 10_000.0).rounded())
        return (CleanupV2Punct.allCases[best], bps)
    }

    /// Decodes every word's four-head logits into tags.
    static func decodeTags(_ logits: [CleanupV2WordLogits], config: CleanupV2DecodeConfig) -> [CleanupV2Tag] {
        logits.map { word in
            let (punct, punctProbBps) = decodePunctWithProbBps(word.punct)
            let caseIndex = word.casing.count == CleanupV2WordLogits.caseCount ? argmax(word.casing) : 0
            let spanIndex = word.span.count == CleanupV2WordLogits.spanCount ? argmax(word.span) : 0
            return CleanupV2Tag(
                action: decodeAction(word.action, config: config),
                punct: punct,
                punctProbBps: punctProbBps,
                casing: CleanupV2Case.allCases[caseIndex],
                span: CleanupV2Span.allCases[spanIndex]
            )
        }
    }

    // MARK: Guards (decode.rs)

    private static let cueWords: Set<String> = [
        "sorry", "actually", "wait", "rather", "correction", "oops", "nope", "no",
    ]
    private static let cuePhrases: [[String]] = [
        ["i", "mean"], ["i", "meant"], ["no", "wait"], ["scratch", "that"],
        ["strike", "that"], ["delete", "that"], ["never", "mind"], ["my", "bad"],
        ["hold", "on"], ["i'm", "sorry"], ["make", "that"], ["make", "it"],
        ["change", "that", "to"], ["let", "me", "correct", "that"],
        ["let", "me", "rephrase", "that"],
    ]
    private static let cuePhraseWords: Set<String> = Set(cuePhrases.flatMap { $0 })
    private static let hesitations: Set<String> = ["um", "uh", "er", "erm", "ah", "hmm", "like"]
    private static let discourse: Set<String> = ["oh", "okay", "ok", "alright", "well", "so", "right", "yeah"]
    private static let splitWindow = 3

    private static let contractedSubjAux: Set<String> = [
        "i'm", "we're", "you're", "he's", "she's", "they're", "it's", "that's", "there's",
        "i'd", "we'd", "you'd", "they'd", "i'll", "we'll", "you'll", "they'll",
        "i've", "we've", "you've", "they've",
    ]
    private static let restartSubjects: Set<String> = [
        "i", "we", "you", "he", "she", "they", "it",
        "i'm", "we're", "you're", "he's", "she's", "they're", "it's", "that's", "there's",
        "i'd", "we'd", "you'd", "they'd", "i'll", "we'll", "you'll", "they'll",
        "i've", "we've", "you've", "they've",
    ]
    private static let restartAuxiliaries: Set<String> = [
        "was", "were", "am", "is", "are", "be", "been", "going", "gonna", "to", "wanna",
        "want", "wanted", "gotta", "got", "have", "had", "has", "will", "would", "should",
        "could", "can", "might", "may", "must", "need", "needed", "try", "trying", "tried",
        "just", "planning", "hoping", "meant", "supposed",
    ]
    private static let restartClauseOpeners: Set<String> = [
        "let's", "lets", "let", "and", "but", "or", "then", "maybe", "no", "not", "never",
        "the", "a", "an", "this", "that", "there", "here", "what", "how", "why", "when",
        "where", "who", "if", "please", "actually",
    ]
    private static let emphaticReduplications: Set<String> = ["very", "really", "way", "ha", "bye", "blah"]
    private static let reduplicativeLinks: Set<String> = ["to", "by", "on", "in", "for", "after", "and", "or"]
    private static let singleRestartExtraFunc: Set<String> = [
        "in", "on", "at", "to", "for", "with", "of", "from", "by", "as", "into", "about",
        "my", "our", "your", "his", "her", "their", "its", "some", "any", "all", "one",
        "do", "does", "did", "don't", "doesn't", "didn't", "can't", "won't", "isn't", "aren't",
    ]
    private static let strictContentLikePrev: Set<String> = [
        "look", "looks", "looked", "sound", "sounds", "sounded", "feel", "feels", "felt",
        "seem", "seems", "seemed", "would", "i'd", "you'd", "we'd", "they'd",
        "don't", "didn't", "doesn't", "something", "anything", "nothing",
        "someone", "anyone", "everyone", "more", "less",
    ]
    private static let subjPronouns: Set<String> = ["i", "we", "you", "they", "he", "she"]
    private static let invertedModals: Set<String> = [
        "can", "could", "should", "would", "will", "do", "does", "did",
        "can't", "couldn't", "shouldn't", "won't", "what", "how", "why", "when", "where",
    ]
    private static let bridgeStutterExempt: Set<String> = [
        "very", "really", "way", "ha", "bye", "blah", "so", "no", "yes", "yeah", "okay", "ok",
        "good", "wait", "stop", "please", "never", "ever", "many", "much", "far", "long",
        "more", "again", "over", "had", "that", "is", "do", "in", "on", "out", "up", "maybe",
        "probably", "perhaps", "honestly", "might", "roughly", "kinda", "sorta", "think",
        "guess", "suppose", "seem", "seems", "pretty", "kind", "sort",
    ]
    private static let negations: Set<String> = [
        "no", "not", "never", "none", "nothing", "nobody", "nowhere", "neither", "nor", "cannot",
    ]
    private static let protectedAdverbs: Set<String> = [
        "maybe", "actually", "really", "probably", "definitely", "perhaps",
    ]

    static let closers: Set<Character> = ["\"", "'", "(", ")", "[", "]", "}", "\u{201d}", "\u{2019}"]
    static let openers: Set<Character> = ["\"", "'", "(", "[", "{", "\u{201c}", "\u{2018}", "`"]
    static let dangling: Set<Character> = [",", ";", ":", "-", "\u{2014}", "\u{2013}"]
    static let trailing: Set<Character> = [",", ".", "?", "!", ";", ":"]
    private static let pauseOrPunct: Set<Character> = [",", ".", "?", "!", ";", ":"]

    static let pathLikeRegex = try! NSRegularExpression(pattern: "[@/:_]|[a-z][A-Z]|\\w\\.\\w")
    static let dottedWordRegex = try! NSRegularExpression(pattern: "\\w\\.\\w")

    private static func lastCueEnd(_ norms: [String]) -> Int? {
        let single = norms.lastIndex(where: { cueWords.contains($0) })
        var phraseMax: Int?
        for phrase in cuePhrases {
            guard norms.count >= phrase.count else { continue }
            var foundEnd: Int?
            for start in stride(from: norms.count - phrase.count, through: 0, by: -1) {
                var ok = true
                for offset in 0..<phrase.count where norms[start + offset] != phrase[offset] {
                    ok = false
                    break
                }
                if ok {
                    foundEnd = start + phrase.count - 1
                    break
                }
            }
            if let foundEnd {
                phraseMax = phraseMax.map { max($0, foundEnd) } ?? foundEnd
            }
        }
        switch (single, phraseMax) {
        case (let a?, let b?): return max(a, b)
        case (let a?, nil): return a
        case (nil, let b?): return b
        case (nil, nil): return nil
        }
    }

    private static func isCueWord(_ word: String) -> Bool {
        cueWords.contains(word) || hesitations.contains(word) || cuePhraseWords.contains(word)
    }

    private static func opensClause(_ word: String) -> Bool {
        restartSubjects.contains(word)
            || restartAuxiliaries.contains(word)
            || hesitations.contains(word)
            || discourse.contains(word)
            || restartClauseOpeners.contains(word)
    }

    private static func startsLower(_ word: String) -> Bool {
        guard let ch = word.first(where: { $0.isLetter || ($0.isASCII && $0.isNumber) }) else {
            return false
        }
        return ch.isLowercase
    }

    static func startsUpper(_ word: String) -> Bool {
        guard let ch = word.first(where: { $0.isLetter || ($0.isASCII && $0.isNumber) }) else {
            return false
        }
        return ch.isUppercase
    }

    static func terminal(_ word: String) -> Character? {
        var trimmed = word
        while let last = trimmed.last, closers.contains(last) {
            trimmed.removeLast()
        }
        guard let last = trimmed.last, last == "." || last == "?" || last == "!" else {
            return nil
        }
        return last
    }

    static func endsSentence(_ word: String) -> Bool {
        terminal(word) != nil
    }

    static func endsInPunctuation(_ word: String) -> Bool {
        guard let last = word.last else { return false }
        return pauseOrPunct.contains(last)
    }

    /// Correction-run guard (mirrors `decode::guard_corrections`).
    static func guardCorrections(_ words: [String], actions: inout [CleanupV2Action]) {
        let count = actions.count
        var cueless = [Bool](repeating: false, count: count)
        var start = 0
        while start < count {
            if actions[start] != .deleteCorrection {
                start += 1
                continue
            }
            var end = start
            var corrections: [Int] = []
            while end < count && (actions[end] == .deleteCorrection || actions[end] == .deleteFiller) {
                if actions[end] == .deleteCorrection {
                    corrections.append(end)
                }
                end += 1
            }
            let norms = corrections.map { CleanupV2ITN.norm(words[$0]) }
            guard let cueEnd = lastCueEnd(norms) else {
                for index in corrections {
                    actions[index] = .keep
                    cueless[index] = true
                }
                start = end
                continue
            }
            if cueEnd + 1 < corrections.count {
                for position in (cueEnd + 1)..<corrections.count {
                    if !hesitations.contains(norms[position]) {
                        actions[corrections[position]] = .keep
                    }
                }
            }
            let takenBack = norms[...cueEnd].contains { word in
                !word.isEmpty && !isCueWord(word) && !discourse.contains(word)
            }
            var lastDeleted = start
            while lastDeleted + 1 < end && actions[lastDeleted + 1].isDelete {
                lastDeleted += 1
            }
            let before = (0..<start).reversed().first(where: { !actions[$0].isDelete })
            let leavesOpen: Bool = if let before {
                endsSentence(words[lastDeleted]) && !endsSentence(words[before])
            } else {
                false
            }
            var split = false
            let lowerBack = max(0, start - splitWindow)
            if lowerBack < start {
                for back in (lowerBack..<start).reversed() {
                    if cueless[back] {
                        split = true
                        break
                    }
                    if endsSentence(words[back]) {
                        break
                    }
                }
            }
            let strandsAffirmative: Bool = norms.contains("no") && {
                guard let before else { return false }
                let bNorm = CleanupV2ITN.norm(words[before])
                return (bNorm == "yes" || bNorm == "yeah")
                    && (before == 0 || endsSentence(words[before - 1]))
            }()
            if !takenBack || leavesOpen || split || strandsAffirmative {
                for index in corrections {
                    actions[index] = .keep
                }
            }
            start = end
        }
    }

    /// Restart-run guard (mirrors `decode::guard_restarts`).
    static func guardRestarts(_ words: [String], actions: inout [CleanupV2Action]) {
        let count = actions.count
        var start = 0
        while start < count {
            if actions[start] != .deleteRestart {
                start += 1
                continue
            }
            var end = start
            var restarts: [Int] = []
            while end < count && (actions[end] == .deleteRestart || actions[end] == .deleteFiller) {
                if actions[end] == .deleteRestart {
                    restarts.append(end)
                }
                end += 1
            }
            let norms = restarts.map { CleanupV2ITN.norm(words[$0]) }
            if !norms.isEmpty && norms.allSatisfy({ emphaticReduplications.contains($0) }) {
                for index in restarts { actions[index] = .keep }
                start = end
                continue
            }
            if !norms.isEmpty && zip(restarts, norms).allSatisfy({ index, word in
                CleanupV2ITN.isDigitWord(word) && !endsInPunctuation(words[index])
            }) {
                for index in restarts { actions[index] = .keep }
                start = end
                continue
            }
            if restarts.count == 1 {
                let index = restarts[0]
                let word = words[index]
                let norm = norms[0]
                let atClauseEdge = index == 0 || endsInPunctuation(words[index - 1])
                let hasPauseOrCutoff = word.hasSuffix("-") || endsInPunctuation(word)
                let next1 = (end < count && actions[end] == .keep) ? CleanupV2ITN.norm(words[end]) : ""
                let next2 = (end + 1 < count && actions[end + 1] == .keep) ? CleanupV2ITN.norm(words[end + 1]) : ""
                let isRepeated = !norm.isEmpty && (norm == next1 || norm == next2)
                let isFunc = opensClause(norm) || singleRestartExtraFunc.contains(norm)
                if !atClauseEdge && !hasPauseOrCutoff && !isRepeated && !isFunc {
                    actions[index] = .keep
                    start = end
                    continue
                }
            }
            if restarts.count == 2
                && restarts[1] == restarts[0] + 1
                && end < count
                && actions[end] == .keep
                && reduplicativeLinks.contains(norms[1])
                && norms[0] == CleanupV2ITN.norm(words[end])
                && !restartAuxiliaries.contains(norms[0])
                && !endsSentence(words[restarts[0]])
                && !endsSentence(words[restarts[1]]) {
                for index in restarts { actions[index] = .keep }
                start = end
                continue
            }
            let prefixOnly = norms.allSatisfy { restartSubjects.contains($0) || restartAuxiliaries.contains($0) }
                && norms.contains { restartAuxiliaries.contains($0) || contractedSubjAux.contains($0) }
            let bareVerb: Bool = if end < count && actions[end] == .keep {
                {
                    let next = CleanupV2ITN.norm(words[end])
                    return !next.isEmpty
                        && next.allSatisfy(\.isLetter)
                        && startsLower(words[end])
                        && !opensClause(next)
                }()
            } else {
                false
            }
            if let last = restarts.last, prefixOnly && bareVerb && !endsSentence(words[last]) {
                for index in restarts { actions[index] = .keep }
            }
            start = end
        }
    }

    /// Round 4 paired-phrase ("I mean", "you know") and content-"like" guard (mirrors `decode::guard_paired_fillers`).
    static func guardPairedFillers(_ words: [String], actions: inout [CleanupV2Action]) {
        let count = actions.count
        if count >= 2 {
            for index in 0..<(count - 1) {
                if endsSentence(words[index]) { continue }
                let first = CleanupV2ITN.norm(words[index])
                let second = CleanupV2ITN.norm(words[index + 1])
                let isPaired = (first == "i" && second == "mean") || (first == "you" && second == "know")
                if !isPaired { continue }

                if first == "i" && second == "mean"
                    && index > 0
                    && endsSentence(words[index - 1])
                    && actions[index] == .deleteFiller
                    && actions[index + 1] == .deleteFiller {
                    actions[index] = .keep
                    actions[index + 1] = .keep
                    continue
                }
                switch (actions[index], actions[index + 1]) {
                case (.keep, .deleteFiller), (.deleteFiller, .keep):
                    actions[index] = .keep
                    actions[index + 1] = .keep
                case (.keep, .deleteRestart):
                    let secondStutter = index + 2 < count && CleanupV2ITN.norm(words[index + 2]) == second
                    if !secondStutter {
                        actions[index] = .keep
                        actions[index + 1] = .keep
                    }
                case (.deleteRestart, .keep):
                    let firstStutter = index > 0
                        && actions[index - 1] == .keep
                        && !endsSentence(words[index - 1])
                        && CleanupV2ITN.norm(words[index - 1]) == first
                    if !firstStutter {
                        actions[index] = .keep
                        actions[index + 1] = .keep
                    }
                default:
                    break
                }
            }
        }
        if count >= 2 {
            for index in 1..<count {
                if actions[index] != .deleteFiller || CleanupV2ITN.norm(words[index]) != "like" {
                    continue
                }
                if words[index].hasSuffix(",") || endsInPunctuation(words[index - 1]) {
                    continue
                }
                let prev = CleanupV2ITN.norm(words[index - 1])
                if strictContentLikePrev.contains(prev) {
                    actions[index] = .keep
                } else if subjPronouns.contains(prev) {
                    let prev2 = (index >= 2 && !endsSentence(words[index - 2]))
                        ? CleanupV2ITN.norm(words[index - 2])
                        : ""
                    if !invertedModals.contains(prev2) {
                        actions[index] = .keep
                    }
                }
            }
        }
    }

    /// Drops the first of two identical kept words bridged by deleted fillers/restarts (mirrors `decode::collapse_bridged_stutters`).
    static func collapseBridgedStutters(_ words: [String], actions: inout [CleanupV2Action]) {
        let count = actions.count
        var start = 0
        while start < count {
            if actions[start] != .deleteFiller && actions[start] != .deleteRestart {
                start += 1
                continue
            }
            var end = start
            while end < count && (actions[end] == .deleteFiller || actions[end] == .deleteRestart) {
                end += 1
            }
            if start > 0
                && end < count
                && actions[start - 1] == .keep
                && actions[end] == .keep
                && !endsSentence(words[start - 1])
                && !words[start - 1].contains("-")
                && !words[start - 1].contains(where: { $0.isASCII && $0.isNumber }) {
                let previous = CleanupV2ITN.norm(words[start - 1])
                let following = CleanupV2ITN.norm(words[end])
                if !previous.isEmpty && previous == following && !bridgeStutterExempt.contains(previous) {
                    actions[start - 1] = .deleteRestart
                }
            }
            start = end
        }
    }

    /// Keeps any deletion run outside a correction when a protected word sits in it
    /// (hyphenated compound, digit, custom vocabulary, mid-sentence capitalized name, or negation),
    /// unless a restart run is repeated verbatim right after it (mirrors `decode::protect`).
    @discardableResult
    static func protect(
        words: [String],
        tags: inout [CleanupV2Tag],
        protectedTerms: Set<String>
    ) -> Int {
        let bares = words.map { CleanupGuard.bare($0) }
        func isProtected(_ index: Int) -> Bool {
            let word = words[index]
            let bare = bares[index]
            if hasInnerHyphen(word) || word.contains(where: { $0.isASCII && $0.isNumber }) {
                return true
            }
            if protectedTerms.contains(bare) {
                return true
            }
            if protectedAdverbs.contains(bare) {
                // Content adverbs are left to the v2 model, matching Rust `Protection::Adverb`.
                return false
            }
            if isCapitalizedMidSentence(words, bares, at: index) {
                return true
            }
            return isNegation(bare)
        }

        var kept = 0
        var start = 0
        while start < tags.count {
            let action = tags[start].action
            if !action.isDelete || action == .deleteCorrection {
                start += 1
                continue
            }
            var end = start
            while end < tags.count && tags[end].action == action {
                end += 1
            }
            let verbatimStutter: Bool = action == .deleteRestart && {
                let len = end - start
                var next = end
                while next < tags.count && tags[next].action == .deleteFiller {
                    next += 1
                }
                let norms = words[start..<end].map { CleanupV2ITN.norm($0) }
                let bareNegation = (norms.count == 1 && (norms[0] == "no" || norms[0] == "not" || norms[0] == "never"))
                    || norms.allSatisfy { emphaticReduplications.contains($0) }
                guard !bareNegation,
                      next + len <= tags.count,
                      !words[start..<end].contains(where: { endsSentence($0) }),
                      tags[next..<(next + len)].allSatisfy({ $0.action == .keep }),
                      norms.allSatisfy({ !$0.isEmpty }) else {
                    return false
                }
                return (0..<len).allSatisfy { offset in
                    CleanupV2ITN.norm(words[next + offset]) == norms[offset]
                }
            }()
            if !verbatimStutter && (start..<end).contains(where: isProtected) {
                for index in start..<end {
                    tags[index].action = .keep
                }
                kept += end - start
            }
            start = end
        }
        return kept
    }

    private static func isNegation(_ bare: String) -> Bool {
        negations.contains(bare) || bare.hasSuffix("n't") || bare.hasSuffix("n\u{2019}t")
    }

    private static func hasInnerHyphen(_ word: String) -> Bool {
        let chars = Array(word)
        guard chars.count >= 3 else { return false }
        for i in 1..<(chars.count - 1) {
            if chars[i] == "-" && chars[i - 1].isLetter && chars[i + 1].isLetter {
                return true
            }
        }
        return false
    }

    private static func isCapitalizedMidSentence(_ words: [String], _ bares: [String], at index: Int) -> Bool {
        guard index > 0,
              let first = words[index].first(where: { $0.isLetter || $0.isNumber || $0 == "_" }),
              first.isUppercase else {
            return false
        }
        if let prevLast = words[index - 1].last,
           [".", "?", "!", "\u{2026}", ":", "\""].contains(prevLast) {
            return false
        }
        let bare = bares[index]
        return bare != "i" && !bare.hasPrefix("i'")
    }
}
