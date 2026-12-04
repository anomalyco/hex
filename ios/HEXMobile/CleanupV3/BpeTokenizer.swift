import Foundation

/// Hugging Face byte-level BPE tokenizer (`src/dictation/cleanup/v2/bpe.rs`).
///
/// Encodes each word independently (`is_split_into_words`, `add_prefix_space = false`):
/// NFC normalization, leftmost-longest added-token extraction, GPT-2 regex pre-tokenization,
/// byte-level symbol mapping, and lowest-rank-first BPE merges. Packs words into overlapping
/// whole-word windows with optional ASR/style prefix tokens after `[CLS]`.
nonisolated final class BpeTokenizer: Sendable {
    enum TokenizerError: Error, Equatable, LocalizedError {
        case unreadable(String)
        case unsupported(String)
        case missingByte
        case missingSpecialToken(String)

        var errorDescription: String? {
            switch self {
            case .unreadable(let message):
                "the cleanup tokenizer is unreadable: \(message)"
            case .unsupported(let what):
                "the cleanup tokenizer's \(what) is not supported"
            case .missingByte:
                "the cleanup tokenizer is missing a byte"
            case .missingSpecialToken(let name):
                "cleanup tokenizer lacks special token \(name)"
            }
        }
    }

    /// One model window's worth of whole words (`bpe::Window`).
    struct Window: Equatable, Sendable {
        let wordRange: Range<Int>
        let inputIDs: [Int32]
        let firstTokenPositions: [Int]
    }

    private struct TokenizerFile: Decodable {
        let added_tokens: [AddedToken]?
        let normalizer: TypedComponent?
        let pre_tokenizer: PreTokenizerComponent?
        let model: ModelComponent
    }

    private struct AddedToken: Decodable {
        let id: UInt32
        let content: String
    }

    private struct TypedComponent: Decodable {
        let type: String
    }

    private struct PreTokenizerComponent: Decodable {
        let type: String
        let add_prefix_space: Bool?
        let use_regex: Bool?
    }

    private struct ModelComponent: Decodable {
        let type: String
        let vocab: [String: UInt32]
        let merges: [MergeEntry]
    }

    private enum MergeEntry: Decodable {
        case pair(String, String)
        case joined(String)

        init(from decoder: Decoder) throws {
            let container = try decoder.singleValueContainer()
            if let pair = try? container.decode([String].self), pair.count == 2 {
                self = .pair(pair[0], pair[1])
            } else if let joined = try? container.decode(String.self) {
                self = .joined(joined)
            } else {
                throw DecodingError.dataCorruptedError(
                    in: container,
                    debugDescription: "Expected merge pair or space-joined string"
                )
            }
        }
    }

    private struct MergeResult: Sendable {
        let rank: UInt32
        let merged: UInt32
    }

    private static let piecesRegex: NSRegularExpression = {
        let pattern = "'s|'t|'re|'ve|'m|'ll|'d| ?\\p{L}+| ?\\p{N}+| ?[^\\s\\p{L}\\p{N}]+|\\s+"
        return try! NSRegularExpression(pattern: pattern, options: [])
    }()

    static let byteChars: [Unicode.Scalar] = {
        var chars = [Unicode.Scalar](repeating: Unicode.Scalar(0), count: 256)
        var next: UInt32 = 256
        for byte in 0..<256 {
            let printable = (byte >= 0x21 && byte <= 0x7E)
                || (byte >= 0xA1 && byte <= 0xAC)
                || (byte >= 0xAE && byte <= 0xFF)
            if printable {
                chars[byte] = Unicode.Scalar(byte)!
            } else {
                chars[byte] = Unicode.Scalar(next)!
                next += 1
            }
        }
        return chars
    }()

    private let vocab: [String: UInt32]
    private let merges: [UInt64: MergeResult]
    private let byteTokenIDs: [UInt32?]
    private let addedTokens: [(content: String, id: UInt32)]
    let clsID: UInt32
    let sepID: UInt32

    private init(
        vocab: [String: UInt32],
        merges: [UInt64: MergeResult],
        byteTokenIDs: [UInt32?],
        addedTokens: [(content: String, id: UInt32)],
        clsID: UInt32,
        sepID: UInt32
    ) {
        self.vocab = vocab
        self.merges = merges
        self.byteTokenIDs = byteTokenIDs
        self.addedTokens = addedTokens
        self.clsID = clsID
        self.sepID = sepID
    }

    static func fromJSON(_ json: String) throws -> BpeTokenizer {
        try fromJSON(Data(json.utf8))
    }

    static func fromJSON(_ data: Data) throws -> BpeTokenizer {
        let file: TokenizerFile
        do {
            file = try JSONDecoder().decode(TokenizerFile.self, from: data)
        } catch {
            throw TokenizerError.unreadable(error.localizedDescription)
        }

        guard file.model.type == "BPE" else {
            throw TokenizerError.unsupported("model")
        }
        if let normalizer = file.normalizer, normalizer.type != "NFC" {
            throw TokenizerError.unsupported("normalizer")
        }
        guard let pre = file.pre_tokenizer,
              pre.type == "ByteLevel",
              (pre.add_prefix_space ?? false) == false,
              (pre.use_regex ?? true) == true else {
            throw TokenizerError.unsupported("pre-tokenizer")
        }

        let vocab = file.model.vocab
        var byteTokenIDs = [UInt32?](repeating: nil, count: 256)
        for byte in 0..<256 {
            byteTokenIDs[byte] = vocab[String(byteChars[byte])]
        }
        for byte in 0..<0x80 where byteTokenIDs[byte] == nil {
            throw TokenizerError.missingByte
        }

        var merges: [UInt64: MergeResult] = [:]
        merges.reserveCapacity(file.model.merges.count)
        for (rank, entry) in file.model.merges.enumerated() {
            let left: String
            let right: String
            switch entry {
            case .pair(let l, let r):
                left = l
                right = r
            case .joined(let joined):
                guard let space = joined.firstIndex(of: " ") else { continue }
                left = String(joined[..<space])
                right = String(joined[joined.index(after: space)...])
            }
            let mergedText = left + right
            if let leftID = vocab[left],
               let rightID = vocab[right],
               let mergedID = vocab[mergedText] {
                let key = Self.pairKey(leftID, rightID)
                if merges[key] == nil {
                    merges[key] = MergeResult(rank: UInt32(rank), merged: mergedID)
                }
            }
        }

        let allAdded = file.added_tokens ?? []
        func special(_ name: String) throws -> UInt32 {
            guard let token = allAdded.first(where: { $0.content == name }) else {
                throw TokenizerError.missingSpecialToken(name)
            }
            return token.id
        }
        let clsID = try special("[CLS]")
        let sepID = try special("[SEP]")

        let addedTokens = allAdded
            .filter { !$0.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            .map { (content: $0.content, id: $0.id) }
            .sorted { $0.content.utf8.count > $1.content.utf8.count }

        return BpeTokenizer(
            vocab: vocab,
            merges: merges,
            byteTokenIDs: byteTokenIDs,
            addedTokens: addedTokens,
            clsID: clsID,
            sepID: sepID
        )
    }

    func tokenID(for token: String) -> UInt32? {
        vocab[token]
    }

    func prefixID(_ token: String) throws -> Int32 {
        guard let found = addedTokens.first(where: { $0.content == token }),
              let id = Int32(exactly: found.id) else {
            throw TokenizerError.missingSpecialToken(token)
        }
        return id
    }

    func encodeWord(_ word: String) -> [UInt32] {
        let normalized = word.precomposedStringWithCanonicalMapping
        var ids: [UInt32] = []
        var rest = normalized[...]

        while !rest.isEmpty {
            var bestRange: Range<String.Index>?
            var bestTokenID: UInt32 = 0
            var bestLength = 0

            for (content, id) in addedTokens {
                guard let range = rest.range(of: content) else { continue }
                let length = content.utf8.count
                if let current = bestRange {
                    if range.lowerBound < current.lowerBound
                        || (range.lowerBound == current.lowerBound && length > bestLength) {
                        bestRange = range
                        bestTokenID = id
                        bestLength = length
                    }
                } else {
                    bestRange = range
                    bestTokenID = id
                    bestLength = length
                }
            }

            guard let match = bestRange else {
                encodeText(String(rest), into: &ids)
                break
            }
            if match.lowerBound > rest.startIndex {
                encodeText(String(rest[..<match.lowerBound]), into: &ids)
            }
            ids.append(bestTokenID)
            rest = rest[match.upperBound...]
        }

        return ids
    }

    /// Overlapping whole-word windows (`bpe.rs::overlapping`).
    func overlapping(
        words: [String],
        maxTokens: Int = 512,
        prefix: [Int32] = [],
        overlap: Int = 16
    ) -> [Window] {
        guard !words.isEmpty else { return [] }
        let room = max(1, max(0, maxTokens - (2 + prefix.count)))
        let encoded: [[UInt32]] = words.map { word in
            var ids = encodeWord(word)
            if ids.count > room {
                ids.removeSubrange(room...)
            }
            return ids
        }

        var windows: [Window] = []
        var start = 0
        while start < words.count {
            var ids: [Int32] = [Int32(clsID)]
            ids.append(contentsOf: prefix)
            var first: [Int] = []
            var end = start
            var used = 0
            while end < words.count && used + encoded[end].count <= room {
                first.append(ids.count)
                ids.append(contentsOf: encoded[end].map { Int32($0) })
                used += encoded[end].count
                end += 1
            }
            ids.append(Int32(sepID))
            windows.append(Window(
                wordRange: start..<end,
                inputIDs: ids,
                firstTokenPositions: first
            ))
            if end == words.count {
                break
            }
            let back = min(overlap, max(0, (end - start) - 1))
            start = max(start + 1, end - back)
        }
        return windows
    }

    private func encodeText(_ text: String, into ids: inout [UInt32]) {
        guard !text.isEmpty else { return }
        let nsText = text as NSString
        let matches = Self.piecesRegex.matches(
            in: text,
            options: [],
            range: NSRange(location: 0, length: nsText.length)
        )
        for match in matches {
            guard let range = Range(match.range, in: text) else { continue }
            encodePiece(text[range], into: &ids)
        }
    }

    private func encodePiece(_ piece: Substring, into ids: inout [UInt32]) {
        var symbols: [UInt32] = []
        symbols.reserveCapacity(piece.utf8.count)
        for byte in piece.utf8 {
            if let id = byteTokenIDs[Int(byte)] {
                symbols.append(id)
            }
        }
        while symbols.count >= 2 {
            var bestRank = UInt32.max
            var bestIndex = -1
            var bestMerged: UInt32 = 0
            for index in 0..<(symbols.count - 1) {
                if let candidate = merges[Self.pairKey(symbols[index], symbols[index + 1])],
                   candidate.rank < bestRank {
                    bestRank = candidate.rank
                    bestIndex = index
                    bestMerged = candidate.merged
                }
            }
            guard bestIndex >= 0 else { break }
            symbols[bestIndex] = bestMerged
            symbols.remove(at: bestIndex + 1)
        }
        ids.append(contentsOf: symbols)
    }

    @inline(__always)
    private static func pairKey(_ left: UInt32, _ right: UInt32) -> UInt64 {
        (UInt64(left) << 32) | UInt64(right)
    }
}