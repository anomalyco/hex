import Foundation

/// Vocabulary protection shared with the schema-3 safety kernel (`src/dictation/cleanup/guard.rs`).
nonisolated struct CleanupV3ProtectedTerms: Equatable, Sendable {
    private let terms: Set<String>

    init(_ rawTerms: [String] = []) {
        var collected: Set<String> = []
        for phrase in rawTerms {
            for piece in phrase.split(whereSeparator: { $0.unicodeScalars.allSatisfy(\.properties.isWhitespace) }) {
                let normalized = Self.bare(String(piece))
                if normalized.unicodeScalars.count >= 2 {
                    collected.insert(normalized)
                }
            }
        }
        self.terms = collected
    }

    func contains(_ word: String) -> Bool {
        terms.contains(Self.bare(word))
    }

    static func bare(_ word: String) -> String {
        let lowered = word.lowercased().precomposedStringWithCanonicalMapping
        let scalars = Array(lowered.unicodeScalars)
        var start = 0
        while start < scalars.count {
            let ch = scalars[start]
            if isWordScalar(ch) || ch == "$" || ch == "#" { break }
            start += 1
        }
        var end = scalars.count
        while end > start {
            let ch = scalars[end - 1]
            if isWordScalar(ch) || ch == "%" { break }
            end -= 1
        }
        var view = String.UnicodeScalarView()
        view.append(contentsOf: scalars[start..<end])
        return String(view)
    }

    fileprivate static func isNumericScalar(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .decimalNumber, .letterNumber, .otherNumber:
            true
        default:
            false
        }
    }

    fileprivate static func isWordScalar(_ scalar: Unicode.Scalar) -> Bool {
        scalar.properties.isAlphabetic || isNumericScalar(scalar) || scalar == "_"
    }
}

/// Permanent pure safety invariants (`src/dictation/cleanup/v2/safety.rs`).
nonisolated enum CleanupV3Safety {
    private static let fullwidthPunct: Set<Unicode.Scalar> = [
        "。", "、", "，", "！", "？", "：", "；",
    ]
    private static let codeSurfaceMarks: Set<Unicode.Scalar> = [
        "@", "/", "\\", "_", "`", "-",
    ]
    private static let negations: Set<String> = [
        "no", "not", "never", "none", "nothing", "nobody", "cannot", "neither", "nor", "without",
    ]
    private static let quotativeLeft: Set<String> = [
        "am", "is", "are", "was", "were", "be", "been",
        "i'm", "he's", "she's", "it's", "we're", "they're", "you're",
        "say", "says", "said", "go", "goes", "went",
    ]
    private static let quotativeRight: Set<String> = [
        "i", "we", "you", "he", "she", "they", "it",
        "let's", "wait", "stop", "hey", "wow", "oh", "what", "why", "how",
    ]

    static func surfaceLocked(_ word: String) -> Bool {
        let scalars = Array(word.unicodeScalars)
        if scalars.contains(where: CleanupV3Atoms.cjk)
            || scalars.contains(where: { fullwidthPunct.contains($0) })
            || scalars.contains(where: { codeSurfaceMarks.contains($0) })
            || word.hasPrefix("--") {
            return true
        }
        let hasNumeric = scalars.contains(where: CleanupV3ProtectedTerms.isNumericScalar)
        if hasNumeric {
            let normalized = CleanupV3ITN.norm(word)
            let allAsciiDigits = normalized.unicodeScalars.allSatisfy { $0.value >= 0x30 && $0.value <= 0x39 }
            if !allAsciiDigits {
                return true
            }
        }
        if zip(scalars, scalars.dropFirst()).contains(where: { $0.properties.isLowercase && $1.properties.isUppercase }) {
            return true
        }
        if word.contains(".") {
            let alnumParts = word.split(separator: ".", omittingEmptySubsequences: false).filter { part in
                part.unicodeScalars.contains {
                    $0.properties.isAlphabetic || CleanupV3ProtectedTerms.isNumericScalar($0)
                }
            }
            if alnumParts.count > 1 {
                return true
            }
        }
        return false
    }

    static func caseLocked(_ word: String) -> Bool {
        surfaceLocked(word) || word.unicodeScalars.contains(where: CleanupV3ProtectedTerms.isNumericScalar)
    }

    private static func isProtected(_ word: String, terms: CleanupV3ProtectedTerms) -> Bool {
        let bare = CleanupV3ITN.norm(word).replacingOccurrences(of: "\u{2019}", with: "'")
        return terms.contains(word)
            || caseLocked(word)
            || word.unicodeScalars.contains(where: CleanupV3Atoms.cjk)
            || word.contains("-")
            || negations.contains(bare)
            || bare.hasSuffix("n't")
    }

    private static func isQuotative(_ words: [String], at index: Int) -> Bool {
        guard index > 0, index + 1 < words.count, CleanupV3ITN.norm(words[index]) == "like" else {
            return false
        }
        let left = CleanupV3ITN.norm(words[index - 1]).replacingOccurrences(of: "\u{2019}", with: "'")
        let right = CleanupV3ITN.norm(words[index + 1]).replacingOccurrences(of: "\u{2019}", with: "'")
        guard quotativeLeft.contains(left) else { return false }
        let nextWord = words[index + 1]
        if let first = nextWord.unicodeScalars.first, first == "\"" || first == "\u{201c}" || first == "\u{2018}" {
            return true
        }
        return quotativeRight.contains(right)
    }

    @discardableResult
    static func enforce(
        words: [String],
        actions: inout [CleanupV3Action],
        paired: [Bool],
        terms: CleanupV3ProtectedTerms
    ) -> Int {
        var restored = 0
        var start = 0
        while start < actions.count {
            guard actions[start].isDelete else {
                start += 1
                continue
            }
            var end = start
            while end < actions.count && actions[end].isDelete {
                end += 1
            }
            let len = end - start

            var repeatEnd: Int?
            for split in stride(from: end, through: start + 1, by: -1) {
                let n = split - start
                guard end + n <= words.count,
                      actions[split..<end].allSatisfy({ $0 == .deleteFiller }),
                      actions[end..<(end + n)].allSatisfy({ !$0.isDelete }) else {
                    continue
                }
                let exactMatch = zip(words[start..<split], words[end..<(end + n)]).allSatisfy { left, right in
                    let nl = CleanupV3ITN.norm(left)
                    return !nl.isEmpty && nl == CleanupV3ITN.norm(right)
                }
                guard exactMatch else { continue }
                let firstNorm = CleanupV3ITN.norm(words[start])
                if n == 1 && (firstNorm == "no" || firstNorm == "not" || firstNorm == "never") {
                    continue
                }
                repeatEnd = split
                break
            }

            let veto = (start..<end).contains { i in
                if isQuotative(words, at: i) && actions[i] == .deleteFiller {
                    return true
                }
                let inRepeat = repeatEnd.map { i < $0 } ?? false
                return !paired[i] && !inRepeat && isProtected(words[i], terms: terms)
            }
            if veto {
                for index in start..<end {
                    actions[index] = .keep
                }
                restored += len
            }
            start = end
        }

        if !actions.isEmpty && actions.allSatisfy(\.isDelete) {
            restored += actions.count
            for index in actions.indices {
                actions[index] = .keep
            }
        }
        return restored
    }
}