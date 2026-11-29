import Foundation

/// Cleanup v2.2 post-tagger consistency passes (mirrors `src/dictation/cleanup/v2/post.rs`):
/// 1. Preserve spoken `a.m.`/`p.m.` deleted inside a time self-correction onto a bare 12-hour repair.
/// 2. Join 2-3 adjacent plain words matching an active mixed-case or technical kebab-case vocabulary term.
/// 3. Normalize mixed-dot spoken emails ("Alex.smith at example.com" -> "alex.smith@example.com").
/// 4. Align a 1-edit `first.<near_last>@domain` email surname to an explicit `First Last` in the same dictation.
nonisolated enum CleanupV2Post {
    private static let attachedTimeMeridiemRegex = try! NSRegularExpression(
        pattern: "^(\\d{1,2})(?:[:.][0-5]\\d)?(a\\.m\\.?|p\\.m\\.?|am|pm)$",
        options: .caseInsensitive
    )
    private static let standaloneMeridiemRegex = try! NSRegularExpression(
        pattern: "^(a\\.m\\.?|p\\.m\\.?|am|pm)$",
        options: .caseInsensitive
    )
    private static let clockTokenRegex = try! NSRegularExpression(
        pattern: "^(\\d{1,2})(?:[:.][0-5]\\d)?$"
    )
    private static let bareClockRepairRegex = try! NSRegularExpression(
        pattern: "^([(\\[{\"\u{201c}\u{2018}]*)(\\d{1,2})[:.]([0-5]\\d)([,.?!:;)\\]}\"\u{201d}\u{2019}]*)$"
    )
    private static let emailHandleRegex = try! NSRegularExpression(
        pattern: "\\b([A-Za-z]+)\\.([A-Za-z]{4,})@([A-Za-z0-9](?:[A-Za-z0-9.-]*[A-Za-z0-9])?)"
    )
    /// Matches a dotted email local part followed by spoken "at" and either a dotted domain
    /// ("example.com") or a spoken-dot domain ("example dot com"), never crossing newlines.
    private static let mixedDotEmailRegex = try! NSRegularExpression(
        pattern: "([A-Za-z][A-Za-z0-9_-]*(?:\\.[A-Za-z][A-Za-z0-9_-]*)+)[ \\t]+[Aa][Tt][ \\t]+([A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:(?:\\.|[ \\t]+[Dd][Oo][Tt][ \\t]+)[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+)"
    )
    private static let spokenDotRegex = try! NSRegularExpression(
        pattern: "[ \\t]+[Dd][Oo][Tt][ \\t]+"
    )
    /// Recognized email domain TLDs for mixed-dot email normalization (excludes source-code
    /// extensions like `.rs`, `.ts`, `.sh`, `.so`).
    private static let emailTLDs: Set<String> = [
        "com", "org", "net", "io", "dev", "ai", "co", "app", "edu", "gov", "ly", "gg", "xyz", "me",
        "uk", "ca", "de", "fr", "jp", "us", "au", "eu", "nl", "ch", "se", "nz", "in", "br", "es",
        "it", "info", "biz",
    ]
    /// File extensions and web TLDs that disqualify a dotted left-hand token from being treated
    /// as an email local part ("billing.ts at github.com", "example.com at github.com").
    private static let localBlockedSuffixes: Set<String> = [
        "rs", "ts", "tsx", "js", "jsx", "py", "go", "sh", "so", "md", "json", "toml", "yaml",
        "yml", "txt", "html", "css", "scss", "sql", "swift", "kt", "java", "rb", "php", "cpp",
        "hpp", "csv", "xml", "pdf", "png", "jpg", "jpeg", "svg", "gif", "mp3", "mp4", "wav",
        "zip", "tar", "gz", "dmg", "pkg", "app", "exe", "dll", "log", "env", "lock", "bak", "tmp",
        "cfg", "ini", "conf", "com", "org", "net", "io", "dev", "ai", "edu", "gov", "xyz", "gg",
    ]

    private static let meridiemOrOClock: Set<String> = ["am", "pm", "a.m", "p.m", "a.m.", "p.m.", "o'clock"]
    private static let nonClockFollowers: Set<String> = [
        "percent", "percentage", "per", "times", "x", "each", "apiece",
        "points", "point", "people", "person", "items", "days", "weeks", "months", "years",
    ]
    private static let openQuotesBrackets: Set<Character> = ["(", "[", "{", "\"", "'", "\u{201c}", "\u{2018}"]
    private static let closePunct: Set<Character> = [
        ",", ".", "?", "!", ";", ":", ")", "]", "}", "\"", "'", "\u{201d}", "\u{2019}",
    ]
    private static let quoteBrackets = CharacterSet(charactersIn: "\"\'()[]{}\u{201c}\u{201d}\u{2018}\u{2019}`")
    private static let softTrailing: Set<Character> = [",", "?", "!", ";", ":"]

    private static func canonicalMeridiem(_ raw: String) -> String {
        let dotted = raw.contains(".")
        let first = raw.first ?? "a"
        let upper = first.isUppercase
        let isAM = first == "a" || first == "A"
        switch (isAM, dotted, upper) {
        case (true, true, true): return "A.M."
        case (true, true, false): return "a.m."
        case (true, false, true): return "AM"
        case (true, false, false): return "am"
        case (false, true, true): return "P.M."
        case (false, true, false): return "p.m."
        case (false, false, true): return "PM"
        case (false, false, false): return "pm"
        }
    }

    private static func isClockPredecessor(_ token: String) -> Bool {
        let cleaned = CleanupV2ITN.norm(token)
        if cleaned.isEmpty || cleaned == "i" { return false }
        let ns = cleaned as NSString
        if let match = clockTokenRegex.firstMatch(in: cleaned, options: [], range: NSRange(location: 0, length: ns.length)),
           let hourRange = Range(match.range(at: 1), in: cleaned),
           let hour = UInt32(cleaned[hourRange]) {
            return (1...12).contains(hour)
        }
        return cleaned == "o'clock" || CleanupV2ITN.isOnes(cleaned) || CleanupV2ITN.isTens(cleaned)
    }

    static func deletedTimeMeridiem(_ deletedWords: [String]) -> String? {
        var found: String?
        for (index, word) in deletedWords.enumerated() {
            var trimmed = word.trimmingCharacters(in: quoteBrackets)
            while let last = trimmed.last, softTrailing.contains(last) {
                trimmed.removeLast()
            }
            let nsTrimmed = trimmed as NSString
            let fullRange = NSRange(location: 0, length: nsTrimmed.length)
            if let cap = attachedTimeMeridiemRegex.firstMatch(in: trimmed, options: [], range: fullRange),
               let hourRange = Range(cap.range(at: 1), in: trimmed),
               let merRange = Range(cap.range(at: 2), in: trimmed) {
                if let hour = UInt32(trimmed[hourRange]), (1...12).contains(hour) {
                    found = canonicalMeridiem(String(trimmed[merRange]))
                }
                continue
            }
            if standaloneMeridiemRegex.firstMatch(in: trimmed, options: [], range: fullRange) != nil,
               index > 0,
               isClockPredecessor(deletedWords[index - 1]) {
                found = canonicalMeridiem(trimmed)
                continue
            }
            if index >= 2 {
                let prev = CleanupV2ITN.norm(deletedWords[index - 1])
                let curr = CleanupV2ITN.norm(word)
                if ((prev == "a" && curr == "m") || (prev == "p" && curr == "m"))
                    && isClockPredecessor(deletedWords[index - 2]) {
                    let upper = deletedWords[index - 1].first(where: \.isLetter)?.isUppercase ?? false
                    let raw = "\(prev).\(curr)."
                    found = upper ? raw.uppercased() : raw
                }
            }
        }
        return found
    }

    static func restoreMeridiems(_ out: inout [String], repairs: [(index: Int, meridiem: String)]) {
        for (at, meridiem) in repairs {
            guard at < out.count else { continue }
            let token = out[at]
            let nsToken = token as NSString
            guard let cap = bareClockRepairRegex.firstMatch(
                in: token,
                options: [],
                range: NSRange(location: 0, length: nsToken.length)
            ),
                  let leadRange = Range(cap.range(at: 1), in: token),
                  let hourRange = Range(cap.range(at: 2), in: token),
                  let minuteRange = Range(cap.range(at: 3), in: token),
                  let trailRange = Range(cap.range(at: 4), in: token),
                  let hour = UInt32(token[hourRange]),
                  (1...12).contains(hour) else {
                continue
            }
            if at + 1 < out.count {
                let nextNorm = CleanupV2ITN.norm(out[at + 1])
                if meridiemOrOClock.contains(nextNorm)
                    || CleanupV2ITN.isAmountWord(nextNorm)
                    || nonClockFollowers.contains(nextNorm) {
                    continue
                }
            }
            let lead = String(token[leadRange])
            let minute = String(token[minuteRange])
            let trail = String(token[trailRange])
            let cleanTrail = (meridiem.hasSuffix(".") && trail.hasPrefix("."))
                ? String(trail.dropFirst())
                : trail
            out[at] = "\(lead)\(hour):\(minute) \(meridiem)\(cleanTrail)"
        }
    }

    // MARK: Compound Vocabulary Join

    private static let kebabMaxChars = 48
    private static let kebabPrefixStoplist: Set<String> = [
        "re", "pre", "post", "non", "sub", "co", "de", "un", "anti", "auto", "bi", "inter", "intra",
        "macro", "micro", "mid", "mini", "multi", "over", "under", "out", "self", "cross", "semi",
        "super", "ultra", "hyper", "meta", "pseudo", "quasi", "vice", "ex", "pro", "all", "well",
        "ill", "high", "low", "long", "short", "full", "part", "real", "end", "one", "two", "three",
        "four", "five", "six", "seven", "eight", "nine", "ten", "twenty", "thirty", "forty", "fifty",
        "sixty", "seventy", "eighty", "ninety", "first", "second", "third", "next", "last", "old",
        "new", "good", "bad", "hard", "soft", "fast", "slow", "open", "closed", "free", "read",
        "write", "opt", "log", "sign", "check", "set", "follow", "stand", "start", "break", "roll",
        "drop", "pick", "pop", "pull", "push", "put", "cut", "run", "hand", "hands", "side", "step",
        "day", "year", "time", "user", "client", "server", "fine", "top", "bottom", "left", "right",
        "front", "back", "in", "on", "up", "off", "by", "to", "for", "of", "at", "no", "so", "as",
    ]
    private static let kebabSuffixStoplist: Set<String> = [
        "in", "out", "up", "down", "on", "off", "by", "to", "for", "of", "at", "into", "onto", "over",
        "under", "away", "back", "through", "around", "along", "apart", "aside", "ahead", "only",
        "free", "safe", "wise", "like", "wide", "based", "driven", "oriented", "aware", "friendly",
        "ready", "specific", "related", "bound", "first", "last", "most", "less", "more", "known",
        "made", "built", "born", "grown", "held", "kept", "left", "sent", "seen", "done", "gone",
        "run", "set", "cut", "put", "led", "fed", "paid", "said", "read", "time", "term", "scale",
        "level", "grade", "style", "type", "kind", "side", "hand", "way", "day", "days", "week",
        "weeks", "month", "months", "year", "years", "hour", "hours", "minute", "minutes", "second",
        "seconds", "old", "new", "offs", "ups", "ins", "outs", "ons",
    ]
    private static let kebabNumberWords: Set<String> = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen",
        "nineteen", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
        "hundred", "thousand", "half", "quarter", "first", "second", "third", "fourth", "fifth",
    ]
    private static let kebabMiddlePrepositions: Set<String> = [
        "to", "by", "of", "in", "on", "or", "and", "for", "the", "a", "an", "as", "at",
    ]

    static func isTechnicalKebab(_ text: String) -> Bool {
        guard (5...kebabMaxChars).contains(text.utf8.count), text.contains("-") else { return false }
        let parts = text.split(separator: "-", omittingEmptySubsequences: false).map(String.init)
        guard (2...3).contains(parts.count) else { return false }
        guard parts.allSatisfy({ part in
            part.utf8.count >= 2 && part.utf8.allSatisfy { $0 >= 97 && $0 <= 122 }
        }) else { return false }
        guard parts.contains(where: { $0.utf8.count >= 3 }) else { return false }
        guard !parts.contains(where: { kebabNumberWords.contains($0) }) else { return false }
        guard !kebabPrefixStoplist.contains(parts[0]),
              !kebabSuffixStoplist.contains(parts[parts.count - 1]) else { return false }
        if parts.count == 3 && kebabMiddlePrepositions.contains(parts[1]) {
            return false
        }
        return true
    }

    struct CompoundVocabulary: Sendable {
        private let byAlnum: [String: String]

        init(terms: [String]) {
            var map: [String: String] = [:]
            for raw in terms {
                let term = raw.trimmingCharacters(in: .whitespacesAndNewlines)
                if term.isEmpty
                    || term.contains(where: \.isWhitespace)
                    || term.contains(where: { $0 == "@" || $0 == "/" || $0 == "\\" || $0 == ":" }) {
                    continue
                }
                let mixedCase = term.dropFirst().contains(where: \.isUppercase)
                    && term.contains(where: \.isLowercase)
                let hyphenated = term.contains("-")
                    && !term.hasPrefix("-")
                    && !term.hasSuffix("-")
                    && (mixedCase || CleanupV2Post.isTechnicalKebab(term))
                if !mixedCase && !hyphenated { continue }
                let key = CleanupV2Post.alnumLower(term)
                if key.count >= 5 && map[key] == nil {
                    map[key] = term
                }
            }
            self.byAlnum = map
        }

        func join(_ rendered: String) -> String {
            guard !byAlnum.isEmpty, !rendered.isEmpty else { return rendered }
            return rendered
                .split(separator: "\n", omittingEmptySubsequences: false)
                .map { joinSubline(String($0)) }
                .joined(separator: "\n")
        }

        private func joinSubline(_ line: String) -> String {
            let leadingSpaces = line.prefix(while: { $0 == " " })
            let trimmed = String(line.dropFirst(leadingSpaces.count))
            guard !trimmed.isEmpty else { return line }
            let tokens = trimmed.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
            var out: [String] = []
            out.reserveCapacity(tokens.count)
            var index = 0
            while index < tokens.count {
                var matched: (String, Int)?
                for span in [3, 2] where index + span <= tokens.count {
                    if let joined = trySpan(Array(tokens[index..<(index + span)])) {
                        matched = (joined, span)
                        break
                    }
                }
                if let (joined, span) = matched {
                    out.append(joined)
                    index += span
                } else {
                    out.append(tokens[index])
                    index += 1
                }
            }
            return String(leadingSpaces) + out.joined(separator: " ")
        }

        private func trySpan(_ span: [String]) -> String? {
            guard let first = span.first, let last = span.last, span.count >= 2 else { return nil }
            let lead = String(first.prefix(while: { CleanupV2Post.openQuotesBrackets.contains($0) }))
            let firstCore = String(first.dropFirst(lead.count))
            guard CleanupV2Post.isPlainAlnum(firstCore) else { return nil }
            var key = CleanupV2Post.alnumLower(firstCore)
            if span.count > 2 {
                for middle in span[1..<(span.count - 1)] {
                    guard CleanupV2Post.isPlainAlnum(middle) else { return nil }
                    key.append(CleanupV2Post.alnumLower(middle))
                }
            }
            let trimChars: Set<Character> = [",", ".", "?", "!", ";", ":", ")", "]", "}", "\"", "\u{201d}"]
            var trimmedLast = last
            while let ch = trimmedLast.last, trimChars.contains(ch) {
                trimmedLast.removeLast()
            }
            let trail = String(last.dropFirst(trimmedLast.count))
            let lastCore: String
            let possessive: String
            if trimmedLast.hasSuffix("'s") {
                lastCore = String(trimmedLast.dropLast(2))
                possessive = "'s"
            } else if trimmedLast.hasSuffix("\u{2019}s") {
                lastCore = String(trimmedLast.dropLast(2))
                possessive = "\u{2019}s"
            } else {
                lastCore = trimmedLast
                possessive = ""
            }
            guard CleanupV2Post.isPlainAlnum(lastCore) else { return nil }
            key.append(CleanupV2Post.alnumLower(lastCore))
            guard let canonical = byAlnum[key] else { return nil }
            return "\(lead)\(canonical)\(possessive)\(trail)"
        }
    }

    private static func isPlainAlnum(_ token: String) -> Bool {
        !token.isEmpty && token.allSatisfy { $0.isLetter || $0.isNumber }
    }

    private static func alnumLower(_ text: String) -> String {
        String(text.filter { $0.isLetter || $0.isNumber }).lowercased()
    }

    // MARK: Intra-utterance Email Surname Alignment

    private static func isTitleName(_ word: String, minChars: Int) -> Bool {
        guard let first = word.first, first.isLetter, first.isUppercase else { return false }
        var count = 1
        for ch in word.dropFirst() {
            guard ch.isLetter && ch.isLowercase else { return false }
            count += 1
        }
        return count >= minChars
    }

    private static func editDistance(_ left: String, _ right: String) -> Int {
        let r = Array(right)
        var prev = Array(0...r.count)
        var curr = [Int](repeating: 0, count: r.count + 1)
        for (i, lc) in left.enumerated() {
            curr[0] = i + 1
            for (j, rc) in r.enumerated() {
                let cost = lc == rc ? 0 : 1
                curr[j + 1] = min(prev[j + 1] + 1, min(curr[j] + 1, prev[j] + cost))
            }
            swap(&prev, &curr)
        }
        return prev[r.count]
    }

    private static func matchCase(_ template: String, lowerValue: String) -> String {
        if !template.isEmpty && template.allSatisfy(\.isUppercase) {
            return lowerValue.uppercased()
        }
        if let first = template.first, first.isUppercase, template.dropFirst().allSatisfy(\.isLowercase) {
            if let lFirst = lowerValue.first {
                return String(lFirst).uppercased() + lowerValue.dropFirst()
            }
        }
        return lowerValue
    }

    /// Normalizes mixed-dot spoken emails where ASR already inserted dots into the local part
    /// (and usually the domain) while leaving "at" as a spoken word
    /// ("Alex.smith at example.com" -> "alex.smith@example.com").
    ///
    /// Guarded strictly so normal prose ("meet at noon", "look at example.com",
    /// "check billing.ts at github.com", "v2.1 at example.com") stays untouched.
    static func normalizeMixedDotEmails(_ text: String) -> String {
        guard text.contains(".") else { return text }
        let nsText = text as NSString
        let matches = mixedDotEmailRegex.matches(
            in: text,
            options: [],
            range: NSRange(location: 0, length: nsText.length)
        )
        guard !matches.isEmpty else { return text }

        var out = ""
        var cursor = text.startIndex
        var changed = false

        for match in matches {
            guard let fullRange = Range(match.range, in: text),
                  let localRange = Range(match.range(at: 1), in: text),
                  let domainRange = Range(match.range(at: 2), in: text) else {
                continue
            }
            let leftOK: Bool = if fullRange.lowerBound == text.startIndex {
                true
            } else {
                {
                    let ch = text[text.index(before: fullRange.lowerBound)]
                    return ch.isWhitespace || openQuotesBrackets.contains(ch)
                }()
            }
            let rightOK: Bool = if fullRange.upperBound == text.endIndex {
                true
            } else {
                {
                    let ch = text[fullRange.upperBound]
                    return ch.isWhitespace || closePunct.contains(ch)
                }()
            }
            if !leftOK || !rightOK {
                continue
            }

            let localLower = String(text[localRange]).lowercased()
            let segments = localLower.split(separator: ".", omittingEmptySubsequences: false)
            guard segments.contains(where: { $0.count >= 2 }) else { continue }
            if let suffix = segments.last, localBlockedSuffixes.contains(String(suffix)) {
                continue
            }

            let rawDomain = String(text[domainRange])
            let nsDomain = rawDomain as NSString
            let domainLower = spokenDotRegex.stringByReplacingMatches(
                in: rawDomain,
                options: [],
                range: NSRange(location: 0, length: nsDomain.length),
                withTemplate: "."
            ).lowercased()
            guard let dotIndex = domainLower.lastIndex(of: ".") else { continue }
            let tld = String(domainLower[domainLower.index(after: dotIndex)...])
            guard emailTLDs.contains(tld) else { continue }

            out.append(contentsOf: text[cursor..<fullRange.lowerBound])
            out.append(localLower)
            out.append("@")
            out.append(domainLower)
            cursor = fullRange.upperBound
            changed = true
        }

        guard changed else { return text }
        out.append(contentsOf: text[cursor...])
        return out
    }

    static func alignEmailHandles(_ text: String) -> String {
        guard text.contains("@") else { return text }
        let tokens = text.split(whereSeparator: \.isWhitespace).map(String.init)
        var spokenNames: [(first: String, last: String)] = []
        if tokens.count >= 2 {
            for index in 0..<(tokens.count - 1) {
                let firstRaw = String(tokens[index].drop(while: { openQuotesBrackets.contains($0) }))
                guard isTitleName(firstRaw, minChars: 3) else { continue }
                var secondTrimmed = tokens[index + 1]
                while let last = secondTrimmed.last, closePunct.contains(last) {
                    secondTrimmed.removeLast()
                }
                let secondRaw: String
                if secondTrimmed.hasSuffix("'s") || secondTrimmed.hasSuffix("\u{2019}s") {
                    secondRaw = String(secondTrimmed.dropLast(2))
                } else {
                    secondRaw = secondTrimmed
                }
                guard isTitleName(secondRaw, minChars: 4) else { continue }
                let entry = (first: firstRaw.lowercased(), last: secondRaw.lowercased())
                if !spokenNames.contains(where: { $0.first == entry.first && $0.last == entry.last }) {
                    spokenNames.append(entry)
                }
            }
        }
        guard !spokenNames.isEmpty else { return text }

        let nsText = text as NSString
        let matches = emailHandleRegex.matches(
            in: text,
            options: [],
            range: NSRange(location: 0, length: nsText.length)
        )
        guard !matches.isEmpty else { return text }

        var result = ""
        var cursor = text.startIndex
        for match in matches {
            guard let fullRange = Range(match.range, in: text),
                  let firstRange = Range(match.range(at: 1), in: text),
                  let lastRange = Range(match.range(at: 2), in: text),
                  let domainRange = Range(match.range(at: 3), in: text) else {
                continue
            }
            result.append(contentsOf: text[cursor..<fullRange.lowerBound])
            let rawFirst = String(text[firstRange])
            let rawLast = String(text[lastRange])
            let domain = String(text[domainRange])
            let firstLower = rawFirst.lowercased()
            let lastLower = rawLast.lowercased()

            var replacement = String(text[fullRange])
            if !spokenNames.contains(where: { $0.first == firstLower && $0.last == lastLower }) {
                var candidate: String?
                var ambiguous = false
                for (f, l) in spokenNames where f == firstLower && editDistance(lastLower, l) == 1 {
                    if let prev = candidate, prev != l {
                        ambiguous = true
                        break
                    }
                    candidate = l
                }
                if !ambiguous, let targetLast = candidate {
                    let alignedLast = matchCase(rawLast, lowerValue: targetLast)
                    replacement = "\(rawFirst).\(alignedLast)@\(domain)"
                }
            }
            result.append(replacement)
            cursor = fullRange.upperBound
        }
        result.append(contentsOf: text[cursor...])
        return result
    }
}
