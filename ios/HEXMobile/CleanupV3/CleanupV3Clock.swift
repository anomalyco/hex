import Foundation

/// Dotted, 24-hour military, and split-range clock formatting (`src/dictation/cleanup/v2/clock.rs`).
nonisolated enum CleanupV3Clock {
    private static let clockDotRegex = try! NSRegularExpression(
        pattern: "^([(\"'\\[]*)(\\d{1,2})\\.([0-5]\\d)(am|pm)?([,.?!;:)\"'\\]]*)$",
        options: [.caseInsensitive]
    )

    private static let leads: Set<String> = [
        "at", "by", "around", "until", "till", "til", "before", "after", "from", "between",
    ]
    private static let meridiems: Set<String> = [
        "am", "pm", "a.m", "p.m", "a.m.", "p.m.",
    ]
    private static let amountLeads: Set<String> = [
        "priced", "trading", "trades", "traded", "valued", "sold", "selling",
        "costs", "cost", "rated", "capped", "pegged", "peaked", "pinned",
        "locked", "measured", "clocked", "benchmarked", "stayed",
    ]
    private static let amountFollowers: Set<String> = [
        "percent", "percentage", "per", "times", "x", "a", "an", "each", "apiece",
        "points", "point", "gb", "mb", "kb", "tb", "ms", "ns", "us", "ghz", "mhz",
        "khz", "hz", "fps", "db", "px", "rem", "em", "people", "words", "lines",
        "items", "requests", "records", "users", "files", "rows", "columns",
        "ports", "years", "dollars",
    ]
    private static let nonTimeLeads: Set<String> = [
        "in", "since", "year", "port", "rfc", "iso", "over", "under",
    ]
    private static let directTimeAnchors: Set<String> = [
        "hours", "local", "utc", "gmt", "est", "pst", "cet",
    ]
    private static let possessiveTimeAnchors: Set<String> = [
        "your", "my", "our",
    ]
    private static let sentenceWrappers: Set<Unicode.Scalar> = [
        "\"", "'", "(", ")", "[", "]", "}", "\u{201d}", "\u{2019}",
    ]
    private static let sentenceEnds: Set<Unicode.Scalar> = [".", "?", "!"]
    private static let trailingPunct: Set<Unicode.Scalar> = [",", ".", "?", "!", ";", ":"]

    static func endsSentence(_ word: String) -> Bool {
        let scalars = Array(word.unicodeScalars)
        var end = scalars.count
        while end > 0 && sentenceWrappers.contains(scalars[end - 1]) {
            end -= 1
        }
        guard end > 0 else { return false }
        return sentenceEnds.contains(scalars[end - 1])
    }

    private static func isAmount(_ word: String) -> Bool {
        let normalized = CleanupV3ITN.norm(word)
        return CleanupV3ITN.isAmountWord(normalized) || amountFollowers.contains(normalized)
    }

    private static func isTimeAnchor(next: String, following: String) -> Bool {
        let n = CleanupV3ITN.norm(next)
        if directTimeAnchors.contains(n) { return true }
        return possessiveTimeAnchors.contains(n) && CleanupV3ITN.norm(following) == "time"
    }

    private static func hasTimeContext(before: String, lead: String, next: String, following: String) -> Bool {
        let normLead = CleanupV3ITN.norm(lead)
        let normBefore = CleanupV3ITN.norm(before)
        return !nonTimeLeads.contains(normLead)
            && !nonTimeLeads.contains(normBefore)
            && !amountLeads.contains(normBefore)
            && !isAmount(next)
            && (leads.contains(normLead) || isTimeAnchor(next: next, following: following))
    }

    private static func militaryTime(_ word: String, anchored: Bool) -> String? {
        let (core, suffix) = splitTrailingPunct(word)
        guard core.utf8.count == 4,
              core.utf8.allSatisfy({ $0 >= 0x30 && $0 <= 0x39 }) else {
            return nil
        }
        let hhText = String(core.prefix(2))
        let mmText = String(core.suffix(2))
        guard let hour = UInt32(hhText), let minute = UInt32(mmText),
              hour <= 23, minute <= 59,
              anchored || (hour != 19 && hour != 20) else {
            return nil
        }
        return "\(hhText):\(mmText)\(suffix)"
    }

    private static func clockTime(beforeLead: String, lead: String, word: String, next: String) -> String? {
        let nsWord = word as NSString
        guard let found = clockDotRegex.firstMatch(
            in: word,
            options: [],
            range: NSRange(location: 0, length: nsWord.length)
        ),
              let prefixRange = Range(found.range(at: 1), in: word),
              let hourRange = Range(found.range(at: 2), in: word),
              let minuteRange = Range(found.range(at: 3), in: word),
              let trailRange = Range(found.range(at: 5), in: word) else {
            return nil
        }
        let hourText = String(word[hourRange])
        guard let hour = UInt32(hourText), (1...23).contains(hour) else {
            return nil
        }
        let prefix = String(word[prefixRange])
        let minute = String(word[minuteRange])
        let meridiem: String = if found.range(at: 4).location != NSNotFound,
                                  let mRange = Range(found.range(at: 4), in: word) {
            String(word[mRange])
        } else {
            ""
        }
        let trail = String(word[trailRange])
        let follows = trail.isEmpty
            ? CleanupV3ITN.norm(next).replacingOccurrences(of: "\u{2019}", with: "'")
            : ""
        if CleanupV3ITN.isAmountWord(follows) || amountFollowers.contains(follows) {
            return nil
        }
        let timed = !meridiem.isEmpty || meridiems.contains(follows) || follows == "o'clock"
        if !timed && (!leads.contains(CleanupV3ITN.norm(lead)) || amountLeads.contains(CleanupV3ITN.norm(beforeLead))) {
            return nil
        }
        return "\(prefix)\(hourText):\(minute)\(meridiem)\(trail)"
    }

    static func clockTimes(_ words: inout [String]) {
        let read = words
        for at in words.indices {
            var lead = at >= 1 ? read[at - 1] : ""
            var beforeLead = at >= 2 ? read[at - 2] : ""
            if !lead.isEmpty && endsSentence(lead) {
                lead = ""
                beforeLead = ""
            }
            let next = at + 1 < read.count ? read[at + 1] : ""
            let following = at + 2 < read.count ? read[at + 2] : ""
            let military: String? = hasTimeContext(
                before: beforeLead,
                lead: lead,
                next: next,
                following: following
            ) ? militaryTime(read[at], anchored: isTimeAnchor(next: next, following: following)) : nil
            if let written = military ?? clockTime(beforeLead: beforeLead, lead: lead, word: read[at], next: next) {
                words[at] = written
            }
        }
    }

    /// Formats clocks while preserving untouched whitespace, including v3 atoms (`clock.rs::format_text`).
    static func formatText(_ text: String) -> String {
        var spans: [(range: Range<String.Index>, raw: String)] = []
        var cursor = text.startIndex
        while cursor < text.endIndex {
            while cursor < text.endIndex,
                  text[cursor].unicodeScalars.allSatisfy(\.properties.isWhitespace) {
                cursor = text.index(after: cursor)
            }
            let start = cursor
            while cursor < text.endIndex,
                  !text[cursor].unicodeScalars.allSatisfy(\.properties.isWhitespace) {
                cursor = text.index(after: cursor)
            }
            if start < cursor {
                spans.append((start..<cursor, String(text[start..<cursor])))
            }
        }
        guard !spans.isEmpty else { return text }

        let raw = spans.map(\.raw)
        var words = raw
        clockTimes(&words)

        var i = 0
        while i + 3 < raw.count {
            let h1 = UInt8(raw[i])
            let h2: UInt8? = raw[i + 2].hasSuffix(",") ? UInt8(raw[i + 2].dropLast()) : nil
            let (minute, minuteTrail) = splitTrailingPunct(raw[i + 3])
            let mm = UInt8(minute)
            let lead = i >= 1 ? raw[i - 1] : ""
            let before = i >= 2 ? raw[i - 2] : ""
            let next = i + 4 < raw.count ? raw[i + 4] : ""
            let following = i + 5 < raw.count ? raw[i + 5] : ""
            if (raw[i + 1] == "to" || raw[i + 1] == "until" || raw[i + 1] == "through"),
               raw[i].utf8.allSatisfy({ $0 >= 0x30 && $0 <= 0x39 }),
               let h1, h1 <= 23,
               let h2, h2 <= 23,
               minute.utf8.count == 2,
               minute.utf8.allSatisfy({ $0 >= 0x30 && $0 <= 0x39 }),
               let mm, mm <= 55, mm % 5 == 0,
               !endsSentence(lead),
               hasTimeContext(before: before, lead: lead, next: next, following: following) {
                let h2Prefix = String(raw[i + 2].dropLast())
                words[i] = "\(raw[i]):00"
                words[i + 2] = "\(h2Prefix):\(minute)\(minuteTrail)"
                words[i + 3] = ""
                i += 4
                continue
            }
            i += 1
        }

        var out = ""
        var end = text.startIndex
        for (idx, span) in spans.enumerated() {
            if !words[idx].isEmpty {
                out.append(contentsOf: text[end..<span.range.lowerBound])
                out.append(words[idx])
            }
            end = span.range.upperBound
        }
        out.append(contentsOf: text[end...])
        return out
    }

    private static func splitTrailingPunct(_ word: String) -> (String, String) {
        let scalars = Array(word.unicodeScalars)
        var end = scalars.count
        while end > 0 && trailingPunct.contains(scalars[end - 1]) {
            end -= 1
        }
        var head = String.UnicodeScalarView()
        head.append(contentsOf: scalars[0..<end])
        var tail = String.UnicodeScalarView()
        tail.append(contentsOf: scalars[end..<scalars.count])
        return (String(head), String(tail))
    }
}