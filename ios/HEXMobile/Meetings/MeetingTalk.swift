import Foundation

/// Who talked, how much, and when: what a transcript's own times say.
nonisolated enum MeetingTalk {
    struct Share: Equatable, Identifiable, Sendable {
        var speaker: MeetingSpeaker
        var talkedMS: Int64
        var turns: Int
        /// Of all the talking. The shares of a meeting add up to 100.
        var percent: Int
        var id: String { speaker.id }
    }

    /// A stretch of the recording one voice held, as parts of its length.
    struct Stretch: Equatable, Sendable {
        var speaker: String
        var start: Double
        var end: Double
    }

    static func shares(_ meeting: Meeting) -> [Share] {
        let shares = meeting.manifest.speakers.map { speaker in
            let lines = meeting.lines.filter { $0.speaker == speaker.id }
            return Share(
                speaker: speaker, talkedMS: lines.reduce(0) { $0 + max(0, $1.endMS - $1.startMS) },
                turns: turns(lines: meeting.lines, of: speaker.id), percent: 0
            )
        }
        let total = shares.reduce(0) { $0 + $1.talkedMS }
        guard total > 0 else { return shares }
        // Whole numbers that add up: the largest remainders round up.
        let exact = shares.map { Double($0.talkedMS) * 100 / Double(total) }
        var percents = exact.map { Int($0) }
        let order = exact.indices.sorted { (exact[$0] - exact[$0].rounded(.down), -$0) > (exact[$1] - exact[$1].rounded(.down), -$1) }
        for index in order.prefix(100 - percents.reduce(0, +)) { percents[index] += 1 }
        return zip(shares, percents).map { share, percent in
            var share = share
            share.percent = percent
            return share
        }
    }

    /// Lines in a row by one voice are one turn.
    private static func turns(lines: [MeetingLine], of speaker: String) -> Int {
        lines.indices.count { lines[$0].speaker == speaker && ($0 == 0 || lines[$0 - 1].speaker != speaker) }
    }

    /// Stretches over a recording of `durationMS`. A breath shorter than `joining` of it doesn't
    /// break one.
    static func stretches(_ lines: [MeetingLine], durationMS: Int64, joining: Double = 0.004) -> [Stretch] {
        let length = Double(max(durationMS, lines.last?.endMS ?? 0, 1))
        return lines.reduce(into: []) { out, line in
            guard let speaker = line.speaker else { return }
            let start = min(1, max(0, Double(line.startMS) / length))
            let end = min(1, max(start, Double(line.endMS) / length))
            if let last = out.last, last.speaker == speaker, start - last.end < joining {
                out[out.count - 1].end = max(last.end, end)
            } else {
                out.append(Stretch(speaker: speaker, start: start, end: end))
            }
        }
    }

    /// The line being said at `ms`, or the last one before it.
    static func line(at ms: Int64, in lines: [MeetingLine]) -> Int? {
        lines.lastIndex { $0.startMS <= ms }
    }
}

/// Words found in a transcript.
nonisolated enum MeetingFind {
    struct Match: Equatable, Sendable {
        var line: Int
        /// Which of the line's own matches it is.
        var order: Int
    }

    static func ranges(of query: String, in text: String) -> [Range<String.Index>] {
        let query = query.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return [] }
        var ranges: [Range<String.Index>] = []
        var from = text.startIndex
        while from < text.endIndex, let range = text.range(
            of: query, options: [.caseInsensitive, .diacriticInsensitive], range: from ..< text.endIndex
        ) {
            ranges.append(range)
            from = range.upperBound > from ? range.upperBound : text.index(after: from)
        }
        return ranges
    }

    static func matches(_ query: String, in lines: [MeetingLine]) -> [Match] {
        lines.enumerated().flatMap { index, line in
            ranges(of: query, in: line.text).indices.map { Match(line: index, order: $0) }
        }
    }
}