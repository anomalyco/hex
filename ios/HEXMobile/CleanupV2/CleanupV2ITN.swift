import Foundation

/// Span categories emitted by Cleanup Tagger v2's BIO span head.
nonisolated enum CleanupV2SpanKind: CaseIterable, Equatable, Sendable {
    case number
    case unit
    case email
    case url
    case code
}

/// Deterministic inverse text normalization (ITN) grammars and dotted clock-time repair.
///
/// Mirrors `src/dictation/cleanup/v2/itn.rs` and `src/dictation/cleanup/v2/clock.rs`:
/// only spans tagged by the model are formatted, and unrecognized spans stay as heard.
nonisolated enum CleanupV2ITN {
    private static let onesTable: [String: UInt64] = [
        "zero": 0, "oh": 0, "one": 1, "two": 2, "three": 3, "four": 4,
        "five": 5, "six": 6, "seven": 7, "eight": 8, "nine": 9, "ten": 10,
        "eleven": 11, "twelve": 12, "thirteen": 13, "fourteen": 14,
        "fifteen": 15, "sixteen": 16, "seventeen": 17, "eighteen": 18, "nineteen": 19,
    ]

    private static let tensTable: [String: UInt64] = [
        "twenty": 20, "thirty": 30, "forty": 40, "fifty": 50,
        "sixty": 60, "seventy": 70, "eighty": 80, "ninety": 90,
    ]

    private static let scalesTable: [String: UInt64] = [
        "thousand": 1_000,
        "million": 1_000_000,
        "billion": 1_000_000_000,
    ]

    private static let ordinalsTable: [String: (value: UInt64, suffix: String)] = [
        "first": (1, "st"), "second": (2, "nd"), "third": (3, "rd"), "fourth": (4, "th"),
        "fifth": (5, "th"), "sixth": (6, "th"), "seventh": (7, "th"), "eighth": (8, "th"),
        "ninth": (9, "th"), "tenth": (10, "th"), "eleventh": (11, "th"), "twelfth": (12, "th"),
        "thirteenth": (13, "th"), "fourteenth": (14, "th"), "fifteenth": (15, "th"),
        "sixteenth": (16, "th"), "seventeenth": (17, "th"), "eighteenth": (18, "th"),
        "nineteenth": (19, "th"), "twentieth": (20, "th"), "thirtieth": (30, "th"),
        "fortieth": (40, "th"), "fiftieth": (50, "th"), "sixtieth": (60, "th"),
        "seventieth": (70, "th"), "eightieth": (80, "th"), "ninetieth": (90, "th"),
    ]

    private static let currenciesTable: [String: String] = [
        "dollar": "$", "dollars": "$", "buck": "$", "bucks": "$",
        "euro": "\u{20ac}", "euros": "\u{20ac}",
        "pound": "\u{a3}", "pounds": "\u{a3}",
    ]

    private static let unitsTable: [String: String] = [
        "millisecond": "millisecond", "milliseconds": "milliseconds", "ms": "ms",
        "second": "second", "seconds": "seconds", "sec": "s", "secs": "s",
        "minute": "minute", "minutes": "minutes", "min": "min", "mins": "min",
        "hour": "hour", "hours": "hours", "hr": "hr", "hrs": "hrs",
        "kilogram": "kg", "kilograms": "kg", "kilo": "kg", "kilos": "kg",
        "gram": "g", "grams": "g",
        "milligram": "milligram", "milligrams": "milligrams",
        "pound": "lb", "pounds": "lb", "ounce": "oz", "ounces": "oz",
        "kilometer": "km", "kilometers": "km", "kilometre": "km", "kilometres": "km",
        "meter": "m", "meters": "m", "metre": "m", "metres": "m",
        "centimeter": "cm", "centimeters": "cm", "millimeter": "mm", "millimeters": "mm",
        "mile": "mi", "miles": "mi", "foot": "ft", "feet": "ft", "inch": "in", "inches": "in",
        "byte": "B", "bytes": "B", "kilobyte": "KB", "kilobytes": "KB",
        "megabyte": "MB", "megabytes": "MB", "meg": "MB", "megs": "MB",
        "gigabyte": "GB", "gigabytes": "GB", "gig": "GB", "gigs": "GB",
        "terabyte": "TB", "terabytes": "TB",
        "hertz": "Hz", "kilohertz": "kHz", "megahertz": "MHz", "gigahertz": "GHz",
        "watt": "W", "watts": "W", "kilowatt": "kW", "kilowatts": "kW",
        "volt": "V", "volts": "V", "amp": "A", "amps": "A",
        "pixel": "px", "pixels": "px", "mph": "mph",
    ]

    private static let symbolsTable: [String: String] = [
        "at": "@", "dot": ".", "period": ".", "point": ".", "slash": "/", "backslash": "\\",
        "colon": ":", "dash": "-", "hyphen": "-", "minus": "-", "underscore": "_",
        "plus": "+", "hash": "#", "pound": "#", "question": "?", "equals": "=",
        "ampersand": "&", "tilde": "~",
    ]

    private static let webTLDs: Set<String> = [
        "com", "org", "net", "io", "dev", "ai", "co", "app", "edu", "gov",
        "ly", "gg", "xyz", "me", "uk", "ca", "de", "fr", "jp", "sh", "so", "to",
    ]

    private static let integerRegex = try! NSRegularExpression(pattern: "^(?:\\d{1,3}(?:,\\d{3})+|\\d+)$")
    private static let digitsRegex = try! NSRegularExpression(pattern: "^\\d+$")
    private static let digitRegex = try! NSRegularExpression(pattern: "^\\d$")
    private static let decimalRegex = try! NSRegularExpression(pattern: "^(?:\\d{1,3}(?:,\\d{3})+|\\d+)\\.\\d+$")
    private static let writtenRegex = try! NSRegularExpression(
        pattern: "^(?:[$\u{20ac}\u{a3}]?\\d[\\d,]*(?:\\.\\d+)?(?:%|k|st|nd|rd|th)?|\\d{1,2}:\\d{2}(?:am|pm)?)$"
    )
    private static let hostTLDRegex = try! NSRegularExpression(pattern: "[a-z0-9]\\.([a-z]{2,})$")
    private static let codeMarkRegex = try! NSRegularExpression(pattern: "[_/\\-.:@#=~+]")
    private static let identifierRegex = try! NSRegularExpression(pattern: "^[a-z][a-z0-9]*$")
    private static let leadRegex = try! NSRegularExpression(pattern: "^[(\\[{\"\u{201c}\u{2018}\u{2014}\u{2013}]+")
    private static let trailRegex = try! NSRegularExpression(pattern: "[,.?!:;)\\]}\u{201d}\u{2019}\"]+$")

    // MARK: Clock-time constants (clock.rs)

    private static let clockDotRegex = try! NSRegularExpression(
        pattern: "^(\\d{1,2})\\.([0-5]\\d)(am|pm)?([,.?!;:]*)$"
    )
    private static let clockLeads: Set<String> = [
        "at", "by", "around", "until", "till", "til", "before", "after", "since",
    ]
    private static let clockMeridiems: Set<String> = [
        "am", "pm", "a.m", "p.m", "a.m.", "p.m.",
    ]
    private static let clockAmountLeads: Set<String> = [
        "priced", "trading", "trades", "traded", "valued", "sold", "selling",
        "costs", "cost", "rated", "capped", "pegged",
    ]
    private static let clockAmountFollowers: Set<String> = [
        "percent", "percentage", "per", "times", "x", "a", "an", "each", "apiece", "points", "point",
    ]

    private static let quoteBrackets = CharacterSet(charactersIn: "\"\'()[]{}\u{201c}\u{201d}\u{2018}\u{2019}`")
    private static let trailingPunct: Set<Character> = [",", ".", "?", "!", ";", ":"]

    static func isDigitWord(_ word: String) -> Bool {
        if let value = onesTable[word] { return value < 10 }
        return false
    }

    private static func digitWord(_ word: String) -> UInt64? {
        guard let value = onesTable[word], value < 10 else { return nil }
        return value
    }

    static func isOnes(_ word: String) -> Bool {
        onesTable[word] != nil
    }

    static func isTens(_ word: String) -> Bool {
        tensTable[word] != nil
    }

    static func isAmountWord(_ word: String) -> Bool {
        unitsTable[word] != nil || currenciesTable[word] != nil
    }

    /// Quotes and brackets stripped from both ends, trailing punctuation stripped, lowercased.
    static func norm(_ token: String) -> String {
        var result = token.trimmingCharacters(in: quoteBrackets)
        while let last = result.last, trailingPunct.contains(last) {
            result.removeLast()
        }
        if result.contains("\u{2019}") {
            result = result.replacingOccurrences(of: "\u{2019}", with: "'")
        }
        return result.lowercased()
    }

    private static func norms(_ tokens: [String]) -> [String] {
        tokens.map(norm).filter { !$0.isEmpty }
    }

    private static func matches(_ regex: NSRegularExpression, _ text: String) -> Bool {
        let range = NSRange(location: 0, length: (text as NSString).length)
        return regex.firstMatch(in: text, options: [], range: range) != nil
    }

    private static func parseDigits(_ text: String) -> UInt64? {
        UInt64(text.replacingOccurrences(of: ",", with: ""))
    }

    private static func grouped(_ value: UInt64) -> String {
        let digits = String(value)
        var out = ""
        let count = digits.count
        for (index, ch) in digits.enumerated() {
            if index > 0 && (count - index) % 3 == 0 {
                out.append(",")
            }
            out.append(ch)
        }
        return out
    }

    private static func isDigitString(_ words: [String]) -> Bool {
        words.count >= 2 && words.allSatisfy { isDigitWord($0) || matches(digitRegex, $0) }
    }

    private static func digitString(_ words: [String]) -> String {
        words.map { word in
            if let value = digitWord(word) { return String(value) }
            return word
        }.joined()
    }

    private enum LastKind {
        case one, teen, ten, hundred, scale, num
    }

    private static func intWords(_ words: [String]) -> UInt64? {
        guard !words.isEmpty else { return nil }
        if words.count == 1 && matches(integerRegex, words[0]) {
            return parseDigits(words[0])
        }
        if isDigitString(words) {
            return nil
        }
        var total: UInt64 = 0
        var current: UInt64 = 0
        var last: LastKind?
        var any = false

        for word in words {
            if word == "and" {
                guard any, last == .hundred || last == .scale else { return nil }
                continue
            }
            if matches(digitsRegex, word) {
                guard last == nil, let parsed = UInt64(word) else { return nil }
                current = parsed
                last = .num
            } else if let value = onesTable[word] {
                if word == "oh" || last == .one || last == .teen || last == .num { return nil }
                if last == .ten && value >= 10 { return nil }
                let (sum, overflow) = current.addingReportingOverflow(value)
                guard !overflow else { return nil }
                current = sum
                last = value >= 10 ? .teen : .one
            } else if let value = tensTable[word] {
                if last == .one || last == .teen || last == .ten || last == .num { return nil }
                let (sum, overflow) = current.addingReportingOverflow(value)
                guard !overflow else { return nil }
                current = sum
                last = .ten
            } else if word == "hundred" {
                if last == .hundred { return nil }
                if current == 0 {
                    current = 100
                } else if current < 100 {
                    current *= 100
                } else {
                    return nil
                }
                last = .hundred
            } else if let scale = scalesTable[word] {
                if last == .scale { return nil }
                let factor = max(1, current)
                let (scaled, mulOverflow) = factor.multipliedReportingOverflow(by: scale)
                guard !mulOverflow else { return nil }
                let (sum, addOverflow) = total.addingReportingOverflow(scaled)
                guard !addOverflow else { return nil }
                total = sum
                current = 0
                last = .scale
            } else {
                return nil
            }
            any = true
        }
        guard any else { return nil }
        let (finalValue, overflow) = total.addingReportingOverflow(current)
        return overflow ? nil : finalValue
    }

    private struct ParsedNumber {
        let whole: UInt64?
        let written: String
    }

    private static func numberValue(_ words: [String]) -> ParsedNumber? {
        guard !words.isEmpty else { return nil }
        if words.count == 1 && matches(decimalRegex, words[0]) {
            return ParsedNumber(whole: nil, written: words[0].replacingOccurrences(of: ",", with: ""))
        }
        if let point = words.firstIndex(of: "point") {
            let left = Array(words[..<point])
            let right = Array(words[(point + 1)...])
            guard !right.isEmpty else { return nil }
            let leftValue: UInt64
            if left.isEmpty {
                leftValue = 0
            } else {
                guard let parsed = intWords(left) else { return nil }
                leftValue = parsed
            }
            var fraction = ""
            for word in right {
                if let digit = digitWord(word) {
                    fraction.append(String(digit))
                } else if matches(digitsRegex, word) {
                    fraction.append(word)
                } else {
                    return nil
                }
            }
            return ParsedNumber(whole: nil, written: "\(leftValue).\(fraction)")
        }
        guard let value = intWords(words) else { return nil }
        return ParsedNumber(whole: value, written: String(value))
    }

    private static func formatAmount(_ symbol: String, _ parsed: ParsedNumber) -> String {
        if let whole = parsed.whole {
            return whole >= 1000 ? "\(symbol)\(grouped(whole))" : "\(symbol)\(whole)"
        }
        return "\(symbol)\(parsed.written)"
    }

    private static func parseHour(_ word: String) -> UInt64? {
        guard let value = intWords([word]), (1...12).contains(value) else { return nil }
        return value
    }

    private static func formatTime(_ words: [String]) -> String? {
        guard words.count >= 2 else { return nil }
        var core = words
        var ampm = ""
        if let last = core.last, ["am", "pm", "a.m.", "p.m."].contains(last) {
            ampm = core.removeLast().replacingOccurrences(of: ".", with: "")
        } else if core.count >= 3 {
            let tail0 = core[core.count - 2]
            let tail1 = core[core.count - 1]
            if (tail0 == "a" && tail1 == "m") || (tail0 == "p" && tail1 == "m") {
                ampm = tail0 + tail1
                core.removeLast(2)
            }
        }
        guard !core.isEmpty else { return nil }
        func suffixed(_ text: String) -> String {
            ampm.isEmpty ? text : "\(text) \(ampm)"
        }
        if core.count == 2 && core[1] == "o'clock" {
            return parseHour(core[0]).map { suffixed("\($0):00") }
        }
        if !ampm.isEmpty && core.count == 1 {
            return parseHour(core[0]).map { "\($0) \(ampm)" }
        }
        if core.count >= 2 {
            guard let hh = parseHour(core[0]) else { return nil }
            let rest = Array(core.dropFirst())
            if rest[0] == "oh" && rest.count == 2 {
                guard !ampm.isEmpty,
                      let mm = intWords(Array(rest.dropFirst())),
                      (1...9).contains(mm) else { return nil }
                return String(format: "%llu:%02llu %@", hh, mm, ampm)
            }
            guard let mm = intWords(rest), (10...59).contains(mm) else { return nil }
            return suffixed(String(format: "%llu:%02llu", hh, mm))
        }
        return nil
    }

    static func number(_ tokens: [String]) -> String? {
        let normalized = norms(tokens)
        let count = normalized.count
        guard count > 0 else { return nil }

        if count == 1 && matches(writtenRegex, normalized[0]) {
            return tokens[0]
        }
        if count >= 4 && (normalized[count - 1] == "cent" || normalized[count - 1] == "cents") {
            if let at = normalized.firstIndex(where: { currenciesTable[$0] != nil }), at > 0 {
                let symbol = currenciesTable[normalized[at]] ?? ""
                var centsSlice = Array(normalized[(at + 1)..<(count - 1)])
                if centsSlice.first == "and" {
                    centsSlice.removeFirst()
                }
                if let whole = intWords(Array(normalized[..<at])),
                   let cents = intWords(centsSlice),
                   cents < 100 {
                    let wholeText = whole >= 1000 ? grouped(whole) : String(whole)
                    return String(format: "%@%@.%02llu", symbol, wholeText, cents)
                }
            }
        }
        if count >= 2,
           let symbol = currenciesTable[normalized[count - 1]],
           let parsed = numberValue(Array(normalized[..<(count - 1)])) {
            return formatAmount(symbol, parsed)
        }
        if count >= 2,
           normalized[count - 1] == "percent" || normalized[count - 1] == "percentage",
           let parsed = numberValue(Array(normalized[..<(count - 1)])) {
            return "\(parsed.written)%"
        }
        if let time = formatTime(normalized) {
            return time
        }
        if let ordinal = ordinalsTable[normalized[count - 1]] {
            if count == 1 {
                return "\(ordinal.value)\(ordinal.suffix)"
            }
            if let prefix = intWords(Array(normalized[..<(count - 1)])) {
                let (sum, overflow) = prefix.addingReportingOverflow(ordinal.value)
                if !overflow {
                    return "\(sum)\(ordinal.suffix)"
                }
            }
        }
        if count >= 2,
           normalized[count - 1] == "k" || normalized[count - 1] == "grand",
           let value = intWords(Array(normalized[..<(count - 1)])) {
            return "\(value)k"
        }
        if isDigitString(normalized) {
            return digitString(normalized)
        }
        if count >= 3 && normalized[count - 2] == "oh" {
            let last = normalized[count - 1]
            let digit: UInt64? = digitWord(last) ?? (matches(digitRegex, last) ? UInt64(last) : nil)
            if let prefix = intWords(Array(normalized[..<(count - 2)])),
               let digit,
               (10...99).contains(prefix) {
                return "\(prefix)0\(digit)"
            }
        }
        return numberValue(normalized)?.written
    }

    static func unit(_ tokens: [String]) -> String? {
        let normalized = norms(tokens)
        let count = normalized.count
        guard count >= 2 else { return nil }
        if count >= 3,
           normalized[count - 2] == "degree" || normalized[count - 2] == "degrees",
           normalized[count - 1] == "fahrenheit" || normalized[count - 1] == "celsius",
           let parsed = numberValue(Array(normalized[..<(count - 2)])) {
            let scale = normalized[count - 1] == "fahrenheit" ? "\u{b0}F" : "\u{b0}C"
            return "\(parsed.written) \(scale)"
        }
        guard let written = unitsTable[normalized[count - 1]],
              let parsed = numberValue(Array(normalized[..<(count - 1)])) else {
            return nil
        }
        if ["second", "minute", "hour", "milligram"].contains(normalized[count - 1]),
           let whole = parsed.whole, whole != 1 {
            return nil
        }
        return "\(parsed.written) \(written)"
    }

    private static func symbolJoin(_ words: [String]) -> String {
        var out = ""
        var index = 0
        while index < words.count {
            let word = words[index]
            let next = index + 1 < words.count ? words[index + 1] : nil
            if word == "forward" && next == "slash" {
                out.append("/")
                index += 2
                continue
            }
            if word == "colon" && next == "colon" {
                out.append("::")
                index += 2
                continue
            }
            out.append(symbolsTable[word] ?? word)
            index += 1
        }
        return out
    }

    static func email(_ tokens: [String]) -> String? {
        let normalized = norms(tokens)
        guard !normalized.isEmpty else { return nil }
        let atIndex = normalized.firstIndex(of: "at")
        if atIndex == nil && !normalized.joined().contains("@") {
            return nil
        }
        if let atIndex {
            let local = Array(normalized[..<atIndex])
            guard !local.isEmpty else { return nil }
            for i in 0..<(max(0, local.count - 1)) {
                if symbolsTable[local[i]] == nil && symbolsTable[local[i + 1]] == nil {
                    return nil
                }
            }
        }
        let joined = symbolJoin(normalized)
        guard joined.filter({ $0 == "@" }).count == 1,
              let atPos = joined.firstIndex(of: "@") else {
            return nil
        }
        let local = joined[..<atPos]
        let domain = joined[joined.index(after: atPos)...]
        guard !local.isEmpty, domain.contains("."),
              let lastDot = domain.lastIndex(of: ".") else {
            return nil
        }
        let tld = domain[domain.index(after: lastDot)...]
        guard tld.count >= 2 && tld.allSatisfy(\.isLetter) else { return nil }
        return joined
    }

    static func url(_ tokens: [String]) -> String? {
        let normalized = norms(tokens)
        guard !normalized.isEmpty else { return nil }
        let joined = symbolJoin(normalized)
        let hasScheme = joined.hasPrefix("http://") || joined.hasPrefix("https://") || joined.hasPrefix("www.")
        let host = String(joined.split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false).first ?? "")
        let nsHost = host as NSString
        let bare: Bool
        if let match = hostTLDRegex.firstMatch(in: host, options: [], range: NSRange(location: 0, length: nsHost.length)),
           let tldRange = Range(match.range(at: 1), in: host) {
            let tld = String(host[tldRange])
            bare = webTLDs.contains(tld) && (joined.contains("/") || normalized.contains("dot"))
        } else {
            bare = false
        }
        return (hasScheme || bare) ? joined : nil
    }

    static func code(_ tokens: [String]) -> String? {
        let normalized = norms(tokens)
        guard !normalized.isEmpty else { return nil }
        if normalized.contains(where: { symbolsTable[$0] != nil || $0 == "forward" }) {
            let joined = symbolJoin(normalized)
            return matches(codeMarkRegex, joined) ? joined : nil
        }
        if (2...6).contains(normalized.count) && normalized.allSatisfy({ matches(identifierRegex, $0) }) {
            var out = normalized[0]
            for word in normalized.dropFirst() {
                if let first = word.first {
                    out.append(String(first).uppercased())
                    out.append(contentsOf: word.dropFirst())
                }
            }
            return out
        }
        return nil
    }

    static func format(_ kind: CleanupV2SpanKind, tokens: [String]) -> String? {
        switch kind {
        case .number: number(tokens)
        case .unit: unit(tokens)
        case .email: email(tokens)
        case .url: url(tokens)
        case .code: code(tokens)
        }
    }

    /// Formats a span while preserving leading and trailing punctuation around it.
    static func formatWithPunctuation(_ kind: CleanupV2SpanKind, tokens: [String]) -> String? {
        guard !tokens.isEmpty else { return format(kind, tokens: tokens) }
        var cores = tokens
        var lead = ""
        let first = cores[0]
        let nsFirst = first as NSString
        if let found = leadRegex.firstMatch(in: first, options: [], range: NSRange(location: 0, length: nsFirst.length)),
           found.range.length < nsFirst.length,
           let range = Range(found.range, in: first) {
            lead = String(first[range])
            cores[0] = String(first[range.upperBound...])
        }
        let lastIndex = cores.count - 1
        let last = cores[lastIndex]
        let nsLast = last as NSString
        var trail = ""
        if let found = trailRegex.firstMatch(in: last, options: [], range: NSRange(location: 0, length: nsLast.length)),
           found.range.length < nsLast.length,
           let range = Range(found.range, in: last) {
            trail = String(last[range])
            cores[lastIndex] = String(last[..<range.lowerBound])
        }
        return format(kind, tokens: cores).map { "\(lead)\($0)\(trail)" }
    }

    // MARK: Dotted clock-time repair (clock.rs)

    private static func clockTime(beforeLead: String, lead: String, word: String, next: String) -> String? {
        let nsWord = word as NSString
        guard let found = clockDotRegex.firstMatch(
            in: word,
            options: [],
            range: NSRange(location: 0, length: nsWord.length)
        ),
              let hourRange = Range(found.range(at: 1), in: word),
              let minuteRange = Range(found.range(at: 2), in: word),
              let trailRange = Range(found.range(at: 4), in: word),
              let hour = UInt32(word[hourRange]),
              (1...23).contains(hour) else {
            return nil
        }
        let minute = String(word[minuteRange])
        let meridiem: String = if found.range(at: 3).location != NSNotFound,
                                  let mRange = Range(found.range(at: 3), in: word) {
            String(word[mRange])
        } else {
            ""
        }
        let trail = String(word[trailRange])
        let follows = trail.isEmpty ? norm(next) : ""
        if isAmountWord(follows) || clockAmountFollowers.contains(follows) {
            return nil
        }
        let timed = !meridiem.isEmpty || clockMeridiems.contains(follows) || follows == "o'clock"
        if !timed && (!clockLeads.contains(norm(lead)) || clockAmountLeads.contains(norm(beforeLead))) {
            return nil
        }
        return "\(hour):\(minute)\(meridiem)\(trail)"
    }

    /// Rewrites dotted clock times ("at 2.30" -> "at 2:30") while leaving decimals and versions intact.
    static func repairClockTimes(_ words: inout [String]) {
        let read = words
        for at in words.indices {
            var lead = at >= 1 ? read[at - 1] : ""
            var beforeLead = at >= 2 ? read[at - 2] : ""
            if !lead.isEmpty && CleanupV2Decoder.endsSentence(lead) {
                lead = ""
                beforeLead = ""
            }
            let next = at + 1 < read.count ? read[at + 1] : ""
            if let written = clockTime(beforeLead: beforeLead, lead: lead, word: read[at], next: next) {
                words[at] = written
            }
        }
    }
}
