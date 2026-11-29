import Foundation

extension CleanupV2Decoder {
    // MARK: Rendering (render.rs)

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

    /// Renders a cleaned line from `words` and their decoded `tags`.
    /// Set `carryMeridiem: true` for Cleanup v2.1 spoken time self-correction meridiem preservation.
    static func render(
        _ words: [String],
        tags: [CleanupV2Tag],
        config: CleanupV2DecodeConfig = .default,
        carryMeridiem: Bool = true
    ) -> String {
        let count = words.count
        guard count > 0, tags.count == count else { return words.joined(separator: " ") }
        let actions = guardedActions(words, tags: tags, config: config)
        if actions.allSatisfy(\.isDelete) {
            return words.joined(separator: " ")
        }
        let spans = tags.map(\.span)

        var out: [String] = []
        out.reserveCapacity(count)
        var deletedCorrection: [String] = []
        var meridiemRepairs: [(index: Int, meridiem: String)] = []
        var index = 0
        var afterGap = false
        var gapTerminal: Character?
        var gapEnd: Character?
        var sentenceStart = true

        while index < count {
            if actions[index].isDelete {
                if carryMeridiem && actions[index] == .deleteCorrection {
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
            if carryMeridiem && !deletedCorrection.isEmpty {
                pendingMeridiem = CleanupV2Post.deletedTimeMeridiem(deletedCorrection)
                deletedCorrection.removeAll(keepingCapacity: true)
            } else {
                pendingMeridiem = nil
            }
            if config.useITN,
               let kind = spans[index].kind,
               let span = spanAt(words: words, actions: actions, spans: spans, start: index, kind: kind, out: &out) {
                var piece = span.piece
                if sentenceStart && afterGap {
                    piece = trimLeadingDangling(piece)
                }
                if !piece.isEmpty {
                    if let meridiem = pendingMeridiem {
                        meridiemRepairs.append((out.count, meridiem))
                    }
                    sentenceStart = endsSentence(piece)
                    out.append(piece)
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
        if carryMeridiem && !meridiemRepairs.isEmpty {
            CleanupV2Post.restoreMeridiems(&out, repairs: meridiemRepairs)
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
