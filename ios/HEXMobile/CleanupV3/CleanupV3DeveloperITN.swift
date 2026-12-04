import Foundation

/// Deterministic developer ITN for Cleanup v3 (`src/dictation/cleanup/v2/post/dev_itn.rs`).
nonisolated enum CleanupV3DeveloperITN {
    private static let devFileExtensions: Set<String> = [
        "c", "cpp", "css", "env", "gguf", "go", "graphql", "h", "hpp", "html", "java", "js",
        "json", "jsonl", "jsx", "kt", "lock", "lua", "md", "mdx", "ndjson", "nix", "onnx",
        "plist", "proto", "py", "rb", "rs", "scss", "sh", "sql", "swift", "tf", "toml", "ts",
        "tsx", "wgsl", "xcprivacy", "yaml", "yml", "zig", "zsh",
    ]

    private static let compoundFileMiddles: Set<String> = [
        "config", "d", "gen", "generated", "min", "module", "pb", "spec", "stories", "test",
    ]

    private static let proseStemStoplist: Set<String> = [
        "a", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be", "been", "big", "black",
        "blue", "both", "but", "by", "can", "connect", "could", "did", "do", "does", "each", "eight",
        "even", "every", "five", "for", "four", "from", "get", "got", "green", "had", "has", "have",
        "he", "her", "here", "him", "his", "how", "if", "in", "into", "is", "it", "its", "just", "let",
        "little", "may", "me", "might", "must", "my", "nine", "no", "nor", "not", "of", "on", "one",
        "only", "onto", "or", "our", "over", "polka", "put", "red", "say", "see", "set", "seven",
        "she", "should", "single", "six", "small", "so", "some", "ten", "than", "that", "the", "their",
        "them", "then", "there", "these", "they", "this", "those", "three", "tiny", "to", "too", "two",
        "under", "up", "us", "use", "very", "was", "we", "were", "what", "when", "where", "white",
        "who", "why", "will", "with", "would", "yet", "you", "your",
    ]

    private static let openDevWrappers: Set<Character> = ["(", "[", "{", "\"", "'", "\u{201c}", "\u{2018}", "`"]
    private static let closeDevPunct: Set<Character> = [
        ",", ".", "?", "!", ";", ":", ")", "]", "}", "\"", "'", "\u{201d}", "\u{2019}", "`",
    ]

    static func normalizeDeveloperTokens(_ text: String) -> String {
        guard text.range(of: "dot", options: [.caseInsensitive, .literal]) != nil else {
            return text
        }
        return text
            .split(separator: "\n", omittingEmptySubsequences: false)
            .map { normalizeDeveloperLine(String($0)) }
            .joined(separator: "\n")
    }

    private struct SpacePiece {
        let gap: String
        let token: String
    }

    private static func normalizeDeveloperLine(_ line: String) -> String {
        let pieces = splitPreservingSpaces(line)
        guard pieces.count >= 3 else { return line }
        var out = ""
        var index = 0
        while index < pieces.count {
            let piece = pieces[index]
            let tail = Array(pieces[index...])
            if let (joined, consumed) = trySpokenVersion(tail) {
                out.append(piece.gap)
                out.append(joined)
                index += consumed
                continue
            }
            if let (joined, consumed) = trySpokenExtension(tail) {
                out.append(piece.gap)
                out.append(joined)
                index += consumed
                continue
            }
            out.append(piece.gap)
            out.append(piece.token)
            index += 1
        }
        return out
    }

    private static func splitPreservingSpaces(_ line: String) -> [SpacePiece] {
        var pieces: [SpacePiece] = []
        var cursor = line.startIndex
        while cursor < line.endIndex {
            let gapStart = cursor
            while cursor < line.endIndex && (line[cursor] == " " || line[cursor] == "\t") {
                cursor = line.index(after: cursor)
            }
            let tokStart = cursor
            while cursor < line.endIndex && line[cursor] != " " && line[cursor] != "\t" {
                cursor = line.index(after: cursor)
            }
            if tokStart < cursor {
                pieces.append(SpacePiece(
                    gap: String(line[gapStart..<tokStart]),
                    token: String(line[tokStart..<cursor])
                ))
            } else if gapStart < cursor {
                pieces.append(SpacePiece(gap: String(line[gapStart..<cursor]), token: ""))
            }
        }
        return pieces
    }

    private static func isBareDot(_ piece: SpacePiece) -> Bool {
        piece.gap == " " && piece.token.caseInsensitiveCompare("dot") == .orderedSame
    }

    private static func splitCloseDevPunct(_ raw: String) -> (String, String) {
        var core = raw
        while let ch = core.last, closeDevPunct.contains(ch) {
            core.removeLast()
        }
        return (core, String(raw.dropFirst(core.count)))
    }

    private static func parseVersionNumberAt(_ pieces: [SpacePiece], requireSingleSpace: Bool) -> (String, Int, String)? {
        guard let first = pieces.first else { return nil }
        if requireSingleSpace && first.gap != " " { return nil }
        guard !first.token.isEmpty,
              let firstChar = first.token.first,
              !openDevWrappers.contains(firstChar) else {
            return nil
        }
        let (core, trail) = splitCloseDevPunct(first.token)
        guard !core.isEmpty else { return nil }
        if isNumericVersionSegment(core) {
            return (core, 1, trail)
        }
        if let (tensVal, isTens) = spokenCardinal(core),
           isTens,
           trail.isEmpty,
           pieces.count >= 2,
           pieces[1].gap == " ",
           let nextFirst = pieces[1].token.first,
           !openDevWrappers.contains(nextFirst) {
            let (nextCore, nextTrail) = splitCloseDevPunct(pieces[1].token)
            if let onesVal = spokenOnesNonzero(nextCore) {
                return (String(tensVal + onesVal), 2, nextTrail)
            }
        }
        if let (val, _) = spokenCardinal(core) {
            return (String(val), 1, trail)
        }
        return nil
    }

    private static func isNumericVersionSegment(_ core: String) -> Bool {
        let parts = core.split(separator: ".", omittingEmptySubsequences: false)
        return (1...2).contains(parts.count) && parts.allSatisfy { part in
            (1...4).contains(part.utf8.count) && part.utf8.allSatisfy { $0 >= 0x30 && $0 <= 0x39 }
        }
    }

    private static func spokenOnesNonzero(_ word: String) -> UInt32? {
        switch word.lowercased() {
        case "one": 1
        case "two": 2
        case "three": 3
        case "four": 4
        case "five": 5
        case "six": 6
        case "seven": 7
        case "eight": 8
        case "nine": 9
        default: nil
        }
    }

    private static func spokenCardinal(_ word: String) -> (UInt32, Bool)? {
        let lower = word.lowercased()
        if let hyphen = lower.firstIndex(of: "-") {
            let left = String(lower[..<hyphen])
            let right = String(lower[lower.index(after: hyphen)...])
            guard let (tens, isTens) = spokenCardinal(left),
                  isTens,
                  let ones = spokenOnesNonzero(right) else {
                return nil
            }
            return (tens + ones, false)
        }
        return switch lower {
        case "zero": (0, false)
        case "one": (1, false)
        case "two": (2, false)
        case "three": (3, false)
        case "four": (4, false)
        case "five": (5, false)
        case "six": (6, false)
        case "seven": (7, false)
        case "eight": (8, false)
        case "nine": (9, false)
        case "ten": (10, false)
        case "eleven": (11, false)
        case "twelve": (12, false)
        case "thirteen": (13, false)
        case "fourteen": (14, false)
        case "fifteen": (15, false)
        case "sixteen": (16, false)
        case "seventeen": (17, false)
        case "eighteen": (18, false)
        case "nineteen": (19, false)
        case "twenty": (20, true)
        case "thirty": (30, true)
        case "forty": (40, true)
        case "fifty": (50, true)
        case "sixty": (60, true)
        case "seventy": (70, true)
        case "eighty": (80, true)
        case "ninety": (90, true)
        default: nil
        }
    }

    private static func trySpokenVersion(_ pieces: [SpacePiece]) -> (String, Int)? {
        guard let firstTok = pieces.first?.token, !firstTok.isEmpty else { return nil }
        let lead = String(firstTok.prefix(while: { openDevWrappers.contains($0) }))
        let head = String(firstTok.dropFirst(lead.count))

        let prefix: String
        var cursor: Int
        var segments: [String]
        if head == "v" || head == "V" {
            guard pieces.count >= 2,
                  let (major, step, majorTrail) = parseVersionNumberAt(Array(pieces.dropFirst()), requireSingleSpace: true),
                  majorTrail.isEmpty else {
                return nil
            }
            prefix = head
            cursor = 1 + step
            segments = [major]
        } else if head.caseInsensitiveCompare("version") == .orderedSame && head.allSatisfy(\.isLetter) {
            guard pieces.count >= 2,
                  let (major, step, majorTrail) = parseVersionNumberAt(Array(pieces.dropFirst()), requireSingleSpace: true),
                  majorTrail.isEmpty else {
                return nil
            }
            prefix = "\(head) "
            cursor = 1 + step
            segments = [major]
        } else if (head.hasPrefix("v") || head.hasPrefix("V")),
                  isNumericVersionSegment(String(head.dropFirst())) {
            prefix = String(head.prefix(1))
            cursor = 1
            segments = [String(head.dropFirst())]
        } else {
            return nil
        }

        var dots = 0
        var finalTrail = ""
        while dots < 3,
              cursor < pieces.count,
              isBareDot(pieces[cursor]),
              cursor + 1 < pieces.count,
              let (seg, step, trail) = parseVersionNumberAt(Array(pieces[(cursor + 1)...]), requireSingleSpace: true) {
            segments.append(seg)
            cursor += 1 + step
            dots += 1
            finalTrail = trail
            if !trail.isEmpty { break }
        }
        guard dots > 0 else { return nil }
        return ("\(lead)\(prefix)\(segments.joined(separator: "."))\(finalTrail)", cursor)
    }

    private static func trySpokenExtension(_ pieces: [SpacePiece]) -> (String, Int)? {
        guard pieces.count >= 3, !pieces[0].token.isEmpty else { return nil }
        let firstTok = pieces[0].token
        let lead = String(firstTok.prefix(while: { openDevWrappers.contains($0) }))
        let stem = String(firstTok.dropFirst(lead.count))
        guard isValidFilenameStem(stem), isBareDot(pieces[1]) else { return nil }

        let tok2 = pieces[2].token
        guard pieces[2].gap == " ",
              !tok2.isEmpty,
              let tok2First = tok2.first,
              !openDevWrappers.contains(tok2First) else {
            return nil
        }

        let midLower = tok2.lowercased()
        if compoundFileMiddles.contains(midLower),
           pieces.count >= 5,
           isBareDot(pieces[3]),
           pieces[4].gap == " ",
           !pieces[4].token.isEmpty,
           let tok4First = pieces[4].token.first,
           !openDevWrappers.contains(tok4First) {
            let (extCore, trail) = splitCloseDevPunct(pieces[4].token)
            let extLower = extCore.lowercased()
            if devFileExtensions.contains(extLower),
               !followedBySpokenDomainTLD(pieces, nextIdx: 5, trail: trail) {
                return ("\(lead)\(stem).\(midLower).\(extLower)\(trail)", 5)
            }
        }

        let (extCore, trail) = splitCloseDevPunct(tok2)
        let extLower = extCore.lowercased()
        guard devFileExtensions.contains(extLower),
              !followedBySpokenDomainTLD(pieces, nextIdx: 3, trail: trail) else {
            return nil
        }
        return ("\(lead)\(stem).\(extLower)\(trail)", 3)
    }

    private static func followedBySpokenDomainTLD(_ pieces: [SpacePiece], nextIdx: Int, trail: String) -> Bool {
        guard trail.isEmpty,
              nextIdx + 1 < pieces.count,
              isBareDot(pieces[nextIdx]),
              pieces[nextIdx + 1].gap == " " else {
            return false
        }
        let (tldCore, _) = splitCloseDevPunct(pieces[nextIdx + 1].token)
        return CleanupV3Post.emailTLDs.contains(tldCore.lowercased())
    }

    private static func isValidFilenameStem(_ stem: String) -> Bool {
        guard !stem.isEmpty,
              !stem.contains("@"),
              !stem.contains("://"),
              !stem.contains("..") else {
            return false
        }
        let base: String
        if let slash = stem.lastIndex(of: "/") {
            let dir = stem[..<slash]
            guard !dir.isEmpty,
                  dir.utf8.allSatisfy({ isAsciiAlnum($0) || $0 == 0x5F || $0 == 0x2D || $0 == 0x2E || $0 == 0x2F }) else {
                return false
            }
            base = String(stem[stem.index(after: slash)...])
        } else {
            base = stem
        }
        let bytes = Array(base.utf8)
        guard (2...64).contains(bytes.count),
              isAsciiAlnum(bytes[0]) || bytes[0] == 0x5F,
              isAsciiAlnum(bytes[bytes.count - 1]),
              bytes.allSatisfy({ isAsciiAlnum($0) || $0 == 0x5F || $0 == 0x2D || $0 == 0x2E }),
              bytes.contains(where: { ($0 >= 0x41 && $0 <= 0x5A) || ($0 >= 0x61 && $0 <= 0x7A) }) else {
            return false
        }
        return !proseStemStoplist.contains(base.lowercased())
    }

    private static func isAsciiAlnum(_ byte: UInt8) -> Bool {
        (byte >= 0x30 && byte <= 0x39)
            || (byte >= 0x41 && byte <= 0x5A)
            || (byte >= 0x61 && byte <= 0x7A)
    }
}
