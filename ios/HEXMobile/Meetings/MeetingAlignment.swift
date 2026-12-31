import Foundation

/// A word as it was heard. `text` has no spaces around it, except in scripts that write none,
/// where a word joins the last one (`spaced`).
nonisolated struct MeetingWord: Codable, Equatable, Sendable {
    var text: String
    var startMS: Int64
    var endMS: Int64
    var spaced = true

    enum CodingKeys: String, CodingKey {
        case text = "t"
        case startMS = "s"
        case endMS = "e"
        case spaced = "w"
    }
}

/// A stretch the speaker labels say one voice was talking. `voice` is the model's own name for
/// it, in no useful order.
nonisolated struct MeetingVoiceTurn: Equatable, Sendable {
    var voice: String
    var startMS: Int64
    var endMS: Int64
}

/// Joins what was said with who was talking.
nonisolated enum MeetingAlignment {
    /// A silence this long starts a new line even when the same person goes on.
    static let lineGapMS: Int64 = 2_500
    /// A line this long ends at its next full stop, so a monologue keeps useful times.
    static let longLineMS: Int64 = 45_000
    /// A word no voice covers goes to the nearest one within this.
    static let nearestMS: Int64 = 1_500

    struct Result: Equatable, Sendable {
        var lines: [MeetingLine]
        var speakers: [MeetingSpeaker]
    }

    /// Each word goes to the voice it overlaps most, stray words join the sentence they are in,
    /// and what one voice says in a row becomes a line. Voices are numbered as they first speak.
    /// Without `turns` the lines have no speaker.
    static func align(_ words: [MeetingWord], turns: [MeetingVoiceTurn]) -> Result {
        let words = words.filter { !$0.text.isEmpty }
        guard !words.isEmpty else { return Result(lines: [], speakers: []) }
        guard !turns.isEmpty else { return Result(lines: lines(words, voices: nil), speakers: []) }

        let sorted = turns.sorted { ($0.startMS, $0.endMS) < ($1.startMS, $1.endMS) }
        var voices = assign(words, to: sorted)
        smooth(&voices, words: words)

        var numbers: [String: Int] = [:]
        for voice in voices where numbers[voice] == nil {
            numbers[voice] = numbers.count + 1
        }
        let ids = voices.map { "s\(numbers[$0]!)" }
        return Result(
            lines: lines(words, voices: ids),
            speakers: numbers.values.sorted().map(MeetingSpeaker.voice)
        )
    }

    private static func assign(_ words: [MeetingWord], to turns: [MeetingVoiceTurn]) -> [String] {
        let longest = turns.map { $0.endMS - $0.startMS }.max() ?? 0
        var first = 0
        var last: String?
        return words.map { word in
            // Turns that ended too long ago to matter stay behind.
            while first < turns.count - 1, turns[first].startMS + longest + nearestMS < word.startMS { first += 1 }
            var overlap: [String: Int64] = [:]
            var nearest: (distance: Int64, voice: String)?
            for turn in turns[first...] {
                if turn.startMS > word.endMS + nearestMS { break }
                let shared = min(turn.endMS, word.endMS) - max(turn.startMS, word.startMS)
                if shared > 0 {
                    overlap[turn.voice, default: 0] += shared
                } else if nearest == nil || -shared < nearest!.distance {
                    nearest = (-shared, turn.voice)
                }
            }
            // On a tie the voice already talking keeps the word.
            let best = overlap.max { a, b in
                a.value != b.value ? a.value < b.value : (b.key == last || (a.key != last && a.key > b.key))
            }?.key
            let near = nearest.flatMap { $0.distance <= nearestMS ? $0.voice : nil }
            let voice = best ?? near ?? last ?? turns[0].voice
            last = voice
            return voice
        }
    }

    /// Labels are a few tenths of a second off at a change of speaker, which leaves one or two
    /// words of a sentence with the wrong person. A run that short joins the rest of its
    /// sentence, unless it is a sentence of its own ("Yes.").
    private static func smooth(_ voices: inout [String], words: [MeetingWord]) {
        var start = 0
        while start < words.count {
            var end = start
            while end < words.count - 1, !endsSentence(words[end].text), words[end + 1].startMS - words[end].endMS < 700 {
                end += 1
            }
            var counts: [String: Int] = [:]
            for index in start ... end { counts[voices[index], default: 0] += 1 }
            if counts.count > 1, let main = counts.max(by: { ($0.value, $1.key) < ($1.value, $0.key) })?.key {
                var run = start
                while run <= end {
                    var stop = run
                    while stop < end, voices[stop + 1] == voices[run] { stop += 1 }
                    let long = words[stop].endMS - words[run].startMS > 900
                    if voices[run] != main, stop - run < 2, !long {
                        for index in run ... stop { voices[index] = main }
                    }
                    run = stop + 1
                }
            }
            start = end + 1
        }
    }

    private static func lines(_ words: [MeetingWord], voices: [String]?) -> [MeetingLine] {
        var out: [MeetingLine] = []
        for (index, word) in words.enumerated() {
            let speaker = voices?[index]
            if var line = out.last, line.speaker == speaker,
               word.startMS - line.endMS < lineGapMS,
               !(line.endMS - line.startMS > longLineMS && endsSentence(line.text)) {
                line.text += (word.spaced ? " " : "") + word.text
                line.endMS = max(line.endMS, word.endMS)
                out[out.count - 1] = line
            } else {
                out.append(MeetingLine(startMS: word.startMS, endMS: max(word.startMS, word.endMS), text: word.text, speaker: speaker))
            }
        }
        return out
    }

    static func endsSentence(_ text: String) -> Bool {
        guard let last = text.last(where: { !"\"'”’)]".contains($0) }) else { return false }
        return ".?!…。？！".contains(last)
    }
}

/// Word times for a transcript that came without them, or with one time for a whole phrase.
nonisolated enum MeetingWordTiming {
    /// Seconds to non-negative milliseconds without trapping on NaN, infinity or overflow.
    static func clampedMilliseconds(_ seconds: Double) -> Int64? {
        guard seconds.isFinite else { return nil }
        // 2^62 is exact in Double and strictly below Int64.max.
        let cap: Int64 = 1 << 62
        let ms = (seconds * 1000).rounded()
        guard ms.isFinite else { return seconds < 0 ? 0 : cap }
        return Int64(min(Double(cap), max(0, ms)))
    }

    /// `text`'s words spread over `range` by their length. Scripts without spaces go a
    /// character at a time.
    static func spread(_ text: String, over range: ClosedRange<Int64>) -> [MeetingWord] {
        let pieces = pieces(text)
        let weight = pieces.reduce(0) { $0 + $1.text.count + 1 }
        guard weight > 0 else { return [] }
        let span = Double(range.upperBound - range.lowerBound)
        var used = 0
        return pieces.map { piece in
            let start = range.lowerBound + Int64(span * Double(used) / Double(weight))
            used += piece.text.count + 1
            let end = range.lowerBound + Int64(span * Double(used) / Double(weight))
            return MeetingWord(text: piece.text, startMS: start, endMS: end, spaced: piece.spaced)
        }
    }

    static func pieces(_ text: String) -> [(text: String, spaced: Bool)] {
        text.split(whereSeparator: \.isWhitespace).flatMap { word -> [(text: String, spaced: Bool)] in
            guard word.contains(where: isUnspaced) else { return [(String(word), true)] }
            var out: [(text: String, spaced: Bool)] = []
            for character in word {
                // Marks and Latin letters stay with what they follow.
                if let last = out.last, !isUnspaced(character), !isUnspaced(last.text.last!) || character.isPunctuation {
                    out[out.count - 1].text.append(character)
                } else {
                    out.append((String(character), out.isEmpty))
                }
            }
            return out
        }
    }

    /// Chinese, Japanese and Thai, which put no spaces between words.
    private static func isUnspaced(_ character: Character) -> Bool {
        guard let scalar = character.unicodeScalars.first?.value else { return false }
        return (0x3041 ... 0x30FF).contains(scalar) || (0x3400 ... 0x4DBF).contains(scalar)
            || (0x4E00 ... 0x9FFF).contains(scalar) || (0x0E00 ... 0x0E7F).contains(scalar)
    }
}
