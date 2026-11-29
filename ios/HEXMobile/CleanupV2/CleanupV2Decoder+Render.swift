import Foundation

extension CleanupV2Decoder {
    // MARK: Rendering (render.rs)

    /// Minimum contiguous kept words with zero sentence-ending punctuation before
    /// high-confidence `PERIOD`/`QUESTION` tags are rescued.
    private static let runonRescueMinWords = 15
    /// Minimum softmax probability in basis points (`8_500 = 0.85`) for rescuing a
    /// `PERIOD` or `QUESTION` tag inside a long unpunctuated run-on.
    private static let runonRescueMinProbBps: UInt16 = 8_500
    /// Common undotted abbreviations that must never receive a rescued period.
    private static let rescueAbbrevs: Set<String> = [
        "mr", "mrs", "ms", "dr", "prof", "sr", "jr", "st", "vs", "etc", "approx", "dept", "inc",
        "ltd", "corp", "fig", "vol",
    ]
    /// Closed-class function words that cannot grammatically repeat verbatim
    /// side-by-side within a clause (articles, conjunctions, non-object possessive
    /// determiners, pure subject pronouns, and subject+auxiliary contractions).
    private static let immediateStutterWords: Set<String> = [
        "the", "a", "an", "and", "but", "or", "because", "although", "unless", "whether", "our",
        "your", "their", "its", "i", "we", "she", "they", "i'm", "we're", "you're", "they're",
        "it's", "that's", "there's", "i've", "we've", "you've", "they've", "i'd", "we'd", "you'd",
        "they'd", "i'll", "we'll", "you'll", "they'll",
    ]

    static func guardedActions(
        _ words: [String],
        tags: [CleanupV2Tag],
        config: CleanupV2DecodeConfig
    ) -> [CleanupV2Action] {
        var actions = tags.map { tag -> CleanupV2Action in
            if tag.action == .deleteOpener && !config.deleteOpeners {
                return .keep
            }
            return tag.action
        }
        guardCorrections(words, actions: &actions)
        guardRestarts(words, actions: &actions)
        guardPairedFillers(words, actions: &actions)
        collapseBridgedStutters(words, actions: &actions)
        return actions
    }

    /// Collapses immediate verbatim repetitions of closed-class function words
    /// ("the the", "we we", "and and", "I'm I'm") that cannot occur legitimately
    /// side-by-side, skipping quoted/bracketed/hyphenated/digit tokens and
    /// sentence boundaries (mirrors `render::collapse_immediate_function_stutters`).
    static func collapseImmediateFunctionStutters(
        _ words: [String],
        tags: [CleanupV2Tag],
        actions: inout [CleanupV2Action]
    ) {
        let count = actions.count
        guard count >= 2 else { return }
        for index in 0..<(count - 1) {
            guard actions[index] == .keep,
                  actions[index + 1] == .keep,
                  tags[index].span == .outside,
                  tags[index + 1].span == .outside else {
                continue
            }
            let first = words[index]
            let second = words[index + 1]
            if first.first.map({ openers.contains($0) }) == true
                || second.first.map({ openers.contains($0) }) == true
                || first.last.map({ closers.contains($0) }) == true
                || first.contains("-")
                || second.contains("-")
                || first.contains(where: { $0.isASCII && $0.isNumber })
                || second.contains(where: { $0.isASCII && $0.isNumber }) {
                continue
            }
            // Allow at most a trailing comma on the first copy ("the, the"); never
            // collapse across sentence marks, colons, semicolons, or dashes.
            let firstCore = first.hasSuffix(",") ? String(first.dropLast()) : first
            if firstCore.isEmpty
                || !firstCore.allSatisfy({ $0.isLetter || $0 == "'" || $0 == "\u{2019}" }) {
                continue
            }
            let left = CleanupV2ITN.norm(first)
            let right = CleanupV2ITN.norm(second)
            if !left.isEmpty && left == right && immediateStutterWords.contains(left) {
                actions[index] = .deleteRestart
            }
        }
    }

    static func guardedActionsV22(
        _ words: [String],
        tags: [CleanupV2Tag],
        config: CleanupV2DecodeConfig
    ) -> [CleanupV2Action] {
        var actions = guardedActions(words, tags: tags, config: config)
        collapseImmediateFunctionStutters(words, tags: tags, actions: &actions)
        return actions
    }

    private static func isDottedWord(_ word: String) -> Bool {
        let range = NSRange(location: 0, length: (word as NSString).length)
        return dottedWordRegex.firstMatch(in: word, options: [], range: range) != nil
    }

    /// Whether a kept word inside an unpunctuated run-on is safe to receive a
    /// rescued `.` or `?` suffix: skips URLs, paths, emails, dotted tokens,
    /// abbreviations, and already-punctuated words.
    private static func isRescueEligible(_ word: String) -> Bool {
        if word.isEmpty || endsSentence(word) || word.hasSuffix("\n") {
            return false
        }
        guard let last = word.last, last.isLetter || last.isNumber else {
            return false
        }
        if word.contains(where: { $0 == "@" || $0 == "/" || $0 == "\\" || $0 == ":" })
            || isDottedWord(word) {
            return false
        }
        let lowered = CleanupV2ITN.norm(word)
        return !lowered.isEmpty && !rescueAbbrevs.contains(lowered)
    }

    private struct RescueMeta {
        let punct: CleanupV2Punct
        let probBps: UInt16
        let skipSpan: Bool
    }

    /// Rescues high-confidence `PERIOD` / `QUESTION` predictions from the model's
    /// `punct_after` head strictly inside contiguous runs of `>= 15` kept words
    /// with zero sentence-ending punctuation, capitalizing the next kept word
    /// (respecting `pathLikeRegex`).
    private static func rescueRunonPunctuation(
        _ out: inout [String],
        meta: [RescueMeta]
    ) {
        assert(out.count == meta.count, "rescue meta drift: \(out.count) vs \(meta.count)")
        guard out.count == meta.count else { return }
        let len = out.count
        var cursor = 0
        while cursor < len {
            while cursor < len && (endsSentence(out[cursor]) || out[cursor].hasSuffix("\n")) {
                cursor += 1
            }
            let runStart = cursor
            while cursor < len && !endsSentence(out[cursor]) && !out[cursor].hasSuffix("\n") {
                cursor += 1
            }
            let runEnd = cursor
            if runEnd - runStart < runonRescueMinWords {
                continue
            }
            for index in runStart..<runEnd {
                let entry = meta[index]
                let mark: Character
                switch entry.punct {
                case .period: mark = "."
                case .question: mark = "?"
                default: continue
                }
                if entry.skipSpan || entry.probBps < runonRescueMinProbBps || !isRescueEligible(out[index]) {
                    continue
                }
                out[index].append(mark)
                if index + 1 < len {
                    let next = out[index + 1]
                    if !next.isEmpty && !isPathLike(next) {
                        out[index + 1] = capitalizeFirstLetter(next)
                    }
                }
            }
        }
    }

    private static func recased(_ word: String, tag: CleanupV2Tag) -> String {
        var core = word
        while let last = core.last, trailing.contains(last) {
            core.removeLast()
        }
        var out: String
        switch tag.casing {
        case .keep:
            out = core
        case .lower:
            out = core.lowercased()
        case .upper:
            out = core.uppercased()
        case .title:
            if let first = core.first {
                out = String(first).uppercased() + core.dropFirst().lowercased()
            } else {
                out = ""
            }
        }
        out.append(tag.punct.text)
        return out
    }

    private static func capitalizeFirstLetter(_ word: String) -> String {
        guard let index = word.firstIndex(where: \.isLetter) else { return word }
        let ch = word[index]
        guard !ch.isUppercase else { return word }
        var out = String(word[..<index])
        out.append(String(ch).uppercased())
        out.append(contentsOf: word[word.index(after: index)...])
        return out
    }

    private static func isPathLike(_ word: String) -> Bool {
        let range = NSRange(location: 0, length: (word as NSString).length)
        return pathLikeRegex.firstMatch(in: word, options: [], range: range) != nil
    }

    private static func trimLeadingDangling(_ word: String) -> String {
        var result = word
        while let first = result.first, dangling.contains(first) {
            result.removeFirst()
        }
        return result
    }

    private static func trimTrailingCommaLike(_ word: String) -> String {
        var result = word
        while let last = result.last, last == "," || last == ";" || last == ":" {
            result.removeLast()
        }
        return result
    }

    private static func spanAt(
        words: [String],
        actions: [CleanupV2Action],
        spans: [CleanupV2Span],
        start: Int,
        kind: CleanupV2SpanKind,
        out: inout [String]
    ) -> (piece: String, taken: Int)? {
        let count = words.count
        func live(_ index: Int) -> Bool { index < count && !actions[index].isDelete }
        func runFrom(_ from: Int, inside: CleanupV2Span) -> Int {
            var end = from
            while live(end) && spans[end] == inside {
                end += 1
            }
            return end
        }
        let end = runFrom(start + 1, inside: .inside(kind))
        func formatted(_ kind: CleanupV2SpanKind, to: Int) -> String? {
            CleanupV2ITN.formatWithPunctuation(kind, tokens: Array(words[start..<to]))
        }
        func openEnd(_ index: Int) -> Bool {
            !endsInPunctuation(words[index - 1])
        }

        if (kind == .number || kind == .unit)
            && live(end)
            && (spans[end] == .begin(.unit) || spans[end] == .inside(.unit)) {
            let to = runFrom(end + 1, inside: .inside(.unit))
            if let piece = formatted(.unit, to: to) {
                return (piece, to - start)
            }
        }
        if kind == .number
            && end + 1 < count
            && live(end)
            && spans[end] == .outside
            && CleanupV2ITN.norm(words[end]) == "and"
            && openEnd(end)
            && live(end + 1)
            && (spans[end + 1] == .begin(.number) || spans[end + 1] == .inside(.number)) {
            let to = runFrom(end + 2, inside: .inside(.number))
            if let previous = out.last,
               !endsInPunctuation(previous),
               ["hundred", "thousand"].contains(CleanupV2ITN.norm(words[start])) {
                let prevNorm = CleanupV2ITN.norm(previous)
                if CleanupV2ITN.isOnes(prevNorm) || CleanupV2ITN.isTens(prevNorm) {
                    var tokens = [previous]
                    tokens.append(contentsOf: words[start..<to])
                    if let piece = CleanupV2ITN.formatWithPunctuation(.number, tokens: tokens) {
                        out.removeLast()
                        return (piece, to - start)
                    }
                }
            }
            if let piece = formatted(.number, to: to) {
                return (piece, to - start)
            }
        }
        if kind == .number
            && spans[start] == .inside(.number)
            && live(end)
            && spans[end] == .begin(.number)
            && openEnd(end) {
            let to = runFrom(end + 1, inside: .inside(.number))
            if let piece = formatted(.number, to: to) {
                return (piece, to - start)
            }
        }
        if (kind == .url || kind == .email),
           let previous = out.last,
           !endsSentence(previous),
           ["slash", "forward", "dot", "at"].contains(CleanupV2ITN.norm(words[start])) {
            var tokens = [previous]
            tokens.append(contentsOf: words[start..<end])
            if let piece = CleanupV2ITN.formatWithPunctuation(kind, tokens: tokens) {
                out.removeLast()
                return (piece, end - start)
            }
        }
        if (kind == .number || kind == .unit),
           let previous = out.last,
           !endsInPunctuation(previous),
           CleanupV2ITN.norm(words[start]) == "point" {
            let prevNorm = CleanupV2ITN.norm(previous)
            if CleanupV2ITN.isOnes(prevNorm) || CleanupV2ITN.isTens(prevNorm) {
                var tokens = [previous]
                tokens.append(contentsOf: words[start..<end])
                if let piece = CleanupV2ITN.formatWithPunctuation(kind, tokens: tokens) {
                    out.removeLast()
                    return (piece, end - start)
                }
            }
        }
        let isBegin: Bool
        if case .begin = spans[start] { isBegin = true } else { isBegin = false }
        if isBegin || end - start >= 2 {
            let previous = out.last.map { CleanupV2ITN.norm($0) } ?? ""
            let last = CleanupV2ITN.norm(words[end - 1])
            let following = (live(end) && spans[end] == .outside && openEnd(end))
                ? CleanupV2ITN.norm(words[end])
                : ""
            let first = CleanupV2ITN.norm(words[start])
            let prevOpen = out.last.map { !endsInPunctuation($0) } ?? false
            let allDigitSpan = words[start..<end].allSatisfy { CleanupV2ITN.isDigitWord(CleanupV2ITN.norm($0)) }
            let scaleWords: Set<String> = ["hundred", "thousand", "million", "billion", "point"]
            let prevScales: Set<String> = ["hundred", "thousand", "million"]
            let splitsCompound = (kind == .number || kind == .unit) && (
                (CleanupV2ITN.isDigitWord(first) && (CleanupV2ITN.isTens(previous) || prevScales.contains(previous)))
                || (scaleWords.contains(first) && (CleanupV2ITN.isOnes(previous) || CleanupV2ITN.isTens(previous)))
                || scaleWords.contains(following)
                || (CleanupV2ITN.isTens(last) && CleanupV2ITN.isDigitWord(following))
                || (kind == .number && allDigitSpan && ((prevOpen && CleanupV2ITN.isDigitWord(previous)) || CleanupV2ITN.isDigitWord(following)))
            )
            if !splitsCompound, let piece = formatted(kind, to: end) {
                return (piece, end - start)
            }
        }
        return nil
    }

    /// Renders a cleaned line from `words` and their decoded `tags` (frozen Round 4
    /// parity contract, mirroring `render::render`).
    static func render(
        _ words: [String],
        tags: [CleanupV2Tag],
        config: CleanupV2DecodeConfig = .default
    ) -> String {
        renderInner(words, tags: tags, config: config, v22: false)
    }

    /// The cleaned line with v2.2 post-processing: spoken time meridiem preservation,
    /// conservative long run-on punctuation rescue, and immediate closed-class
    /// function-word stutter collapse (mirrors `render::render_v22`).
    static func renderV22(
        _ words: [String],
        tags: [CleanupV2Tag],
        config: CleanupV2DecodeConfig = .default
    ) -> String {
        renderInner(words, tags: tags, config: config, v22: true)
    }

    private static func renderInner(
        _ words: [String],
        tags: [CleanupV2Tag],
        config: CleanupV2DecodeConfig,
        v22: Bool
    ) -> String {
        let count = words.count
        guard count > 0, tags.count == count else { return words.joined(separator: " ") }
        let actions = v22
            ? guardedActionsV22(words, tags: tags, config: config)
            : guardedActions(words, tags: tags, config: config)
        if actions.allSatisfy(\.isDelete) {
            return words.joined(separator: " ")
        }
        let spans = tags.map(\.span)

        var out: [String] = []
        out.reserveCapacity(count)
        var outMeta: [RescueMeta] = []
        outMeta.reserveCapacity(count)
        var deletedCorrection: [String] = []
        var meridiemRepairs: [(index: Int, meridiem: String)] = []
        var index = 0
        var afterGap = false
        var gapTerminal: Character?
        var gapEnd: Character?
        var sentenceStart = true

        while index < count {
            if actions[index].isDelete {
                if v22 && actions[index] == .deleteCorrection {
                    deletedCorrection.append(words[index])
                }
                afterGap = true
                gapEnd = terminal(words[index])
                if gapEnd != nil {
                    gapTerminal = gapEnd
                }
                index += 1
                continue
            }
            if afterGap,
               !config.applyCasePunct,
               startsUpper(words[index]),
               let mark = gapEnd,
               let last = out.last,
               !endsSentence(last),
               !last.hasSuffix("\n") {
                out[out.count - 1] = trimTrailingCommaLike(last) + String(mark)
                sentenceStart = true
            }
            let pendingMeridiem: String?
            if v22 && !deletedCorrection.isEmpty {
                pendingMeridiem = CleanupV2Post.deletedTimeMeridiem(deletedCorrection)
                deletedCorrection.removeAll(keepingCapacity: true)
            } else {
                pendingMeridiem = nil
            }
            let spanKind = spans[index].kind
            let span: (piece: String, taken: Int)? = if config.useITN, let spanKind {
                spanAt(words: words, actions: actions, spans: spans, start: index, kind: spanKind, out: &out)
            } else {
                nil
            }
            // `spanAt` may have popped `out.last` to join with the previous token.
            if outMeta.count > out.count {
                outMeta.removeLast(outMeta.count - out.count)
            }
            if let span {
                var piece = span.piece
                if sentenceStart && afterGap {
                    piece = trimLeadingDangling(piece)
                }
                if !piece.isEmpty {
                    if let meridiem = pendingMeridiem {
                        meridiemRepairs.append((out.count, meridiem))
                    }
                    sentenceStart = endsSentence(piece)
                    let tailTag = tags[index + span.taken - 1]
                    let nonProse = spanKind == .email || spanKind == .url || spanKind == .code
                    out.append(piece)
                    outMeta.append(RescueMeta(punct: tailTag.punct, probBps: tailTag.punctProbBps, skipSpan: nonProse))
                }
                afterGap = false
                gapTerminal = nil
                index += span.taken
                continue
            }
            var word = words[index]
            if config.applyCasePunct {
                word = recased(word, tag: tags[index])
            } else if afterGap && sentenceStart {
                word = trimLeadingDangling(word)
                if !word.isEmpty && !isPathLike(word) {
                    word = capitalizeFirstLetter(word)
                }
            }
            if !word.isEmpty {
                if let meridiem = pendingMeridiem {
                    meridiemRepairs.append((out.count, meridiem))
                }
                sentenceStart = endsSentence(word) || word.hasSuffix("\n")
                out.append(word)
                outMeta.append(RescueMeta(punct: tags[index].punct, probBps: tags[index].punctProbBps, skipSpan: false))
            }
            afterGap = false
            gapTerminal = nil
            index += 1
        }

        if afterGap,
           let mark = gapTerminal,
           let last = out.last,
           !endsSentence(last) {
            out[out.count - 1] = trimTrailingCommaLike(last) + String(mark)
        }
        if out.isEmpty {
            return words.joined(separator: " ")
        }
        CleanupV2ITN.repairClockTimes(&out)
        if v22 && !meridiemRepairs.isEmpty {
            CleanupV2Post.restoreMeridiems(&out, repairs: meridiemRepairs)
        }
        if v22 && !config.applyCasePunct {
            rescueRunonPunctuation(&out, meta: outMeta)
        }
        var line = ""
        for word in out {
            line.append(word)
            if !(word.hasSuffix("\n") || word.hasSuffix("\n- ")) {
                line.append(" ")
            }
        }
        return line.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
