import Darwin
import Foundation

/// The typing model's tokenizer: byte-level BPE, as Hugging Face's `tokenizers` runs the
/// release's `tokenizer.json` (NFC, the GPT-2 word pattern, then the merges within each piece).
/// The keyboard never parses that JSON: Hex writes the vocabulary and merges once as one flat
/// table (`compile`), and this reads it in place from a mapped file, as the typing models are
/// read, so its pages are clean and file-backed and cost the keyboard's memory nothing.
nonisolated final class TypingLMTokenizer: @unchecked Sendable {
    enum TableError: Error, Equatable, LocalizedError {
        case unreadable
        /// A `tokenizer.json` this reader would tokenize differently than the model was trained.
        case unsupported(String)

        var errorDescription: String? {
            switch self {
            case .unreadable: "the typing model's tokenizer can't be read"
            case .unsupported(let part): "the typing model's tokenizer has a \(part) Hex doesn't read"
            }
        }
    }

    let vocabSize: Int
    /// The token every sequence starts with, where the tokenizer has one.
    let bos: Int32?
    let eos: Int32?
    let pad: Int32

    private let base: UnsafeRawPointer
    private let byteCount: Int
    private let isMapped: Bool
    private let mergeCount: Int
    private let indexedCount: Int
    private let offsetsAt: Int
    private let blobAt: Int
    private let indexAt: Int
    private let keysAt: Int
    private let ranksAt: Int
    private let mergedAt: Int

    /// A word's ids, kept so a keystroke's candidates never run the merges twice.
    private let cacheLock = NSLock()
    private var wordCache: [String: [Int32]] = [:]
    private static let cachedWords = 4096

    private static let magic: UInt32 = 0x4B54_5848  // "HXTK"
    private static let version: UInt32 = 1
    private static let headerBytes = 40
    private static let missing = UInt32.max

    /// The pattern `tokenizer.json` splits text with, which the table is only built for.
    static let pattern = #"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^\s\p{L}\p{N}]+|\s+"#

    /// The same pattern for `NSRegularExpression`, whose `\s` leaves out the vertical tab and
    /// the next-line character that the trainer's regex engine counts as spaces.
    private static let pieces: NSRegularExpression = {
        let space = #"\t\n\u000B\f\r\u0085\p{Z}"#
        let pattern = #"'s|'t|'re|'ve|'m|'ll|'d| ?\p{L}+| ?\p{N}+| ?[^"# + space + #"\p{L}\p{N}]+|["# + space + "]+"
        return try! NSRegularExpression(pattern: pattern)
    }()

    /// GPT-2's byte to character table: printable bytes stand for themselves, the rest for
    /// U+0100 upward in order (a space is U+0120).
    private static let byteScalars: [UInt32] = {
        var out = [UInt32](repeating: 0, count: 256)
        var next: UInt32 = 256
        for byte in 0..<256 {
            if (0x21...0x7E).contains(byte) || (0xA1...0xAC).contains(byte) || (0xAE...0xFF).contains(byte) {
                out[byte] = UInt32(byte)
            } else {
                out[byte] = next
                next += 1
            }
        }
        return out
    }()

    /// Maps the table at `url` (written by `compile`); nil when it isn't one.
    convenience init?(url: URL) {
        let fd = open(url.path, O_RDONLY)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0, info.st_size >= Self.headerBytes else { return nil }
        let size = Int(info.st_size)
        guard let mapped = mmap(nil, size, PROT_READ, MAP_PRIVATE, fd, 0), mapped != MAP_FAILED else { return nil }
        self.init(base: UnsafeRawPointer(mapped), byteCount: size, isMapped: true)
    }

    /// A table held in memory: the tests', or one built from a folder that only has the JSON.
    convenience init?(table: Data) {
        guard table.count >= Self.headerBytes else { return nil }
        let copy = UnsafeMutableRawPointer.allocate(byteCount: table.count, alignment: 8)
        table.copyBytes(to: copy.assumingMemoryBound(to: UInt8.self), count: table.count)
        self.init(base: UnsafeRawPointer(copy), byteCount: table.count, isMapped: false)
    }

    private init?(base: UnsafeRawPointer, byteCount: Int, isMapped: Bool) {
        func release() {
            if isMapped {
                munmap(UnsafeMutableRawPointer(mutating: base), byteCount)
            } else {
                base.deallocate()
            }
        }
        func u32(_ at: Int) -> UInt32 { base.loadUnaligned(fromByteOffset: at, as: UInt32.self) }
        guard u32(0) == Self.magic, u32(4) == Self.version else { release(); return nil }
        let vocab = Int(u32(8)), merges = Int(u32(12)), blob = Int(u32(16)), indexed = Int(u32(20))
        let pad = Int32(bitPattern: u32(32))
        guard vocab > 0, vocab <= 1 << 20, merges <= 1 << 22, indexed <= vocab, blob <= byteCount,
              pad >= 0, Int(pad) < vocab else { release(); return nil }
        let offsetsAt = Self.headerBytes + 4 * 256
        let blobAt = offsetsAt + 4 * (vocab + 1)
        var indexAt = blobAt + blob
        indexAt += (4 - indexAt % 4) % 4
        var keysAt = indexAt + 4 * indexed
        keysAt += (8 - keysAt % 8) % 8
        let ranksAt = keysAt + 8 * merges
        let mergedAt = ranksAt + 4 * merges
        guard mergedAt + 4 * merges == byteCount,
              base.loadUnaligned(fromByteOffset: offsetsAt + 4 * vocab, as: UInt32.self) == UInt32(blob) else {
            release()
            return nil
        }
        self.base = base
        self.byteCount = byteCount
        self.isMapped = isMapped
        self.vocabSize = vocab
        self.mergeCount = merges
        self.indexedCount = indexed
        let bos = Int32(bitPattern: u32(24)), eos = Int32(bitPattern: u32(28))
        self.bos = bos >= 0 && Int(bos) < vocab ? bos : nil
        self.eos = eos >= 0 && Int(eos) < vocab ? eos : nil
        self.pad = pad
        self.offsetsAt = offsetsAt
        self.blobAt = blobAt
        self.indexAt = indexAt
        self.keysAt = keysAt
        self.ranksAt = ranksAt
        self.mergedAt = mergedAt
    }

    deinit {
        if isMapped {
            munmap(UnsafeMutableRawPointer(mutating: base), byteCount)
        } else {
            base.deallocate()
        }
    }

    /// The tokenizer for an installed model: its table, or built from the JSON where a folder
    /// has only that (an override folder; never the keyboard's own).
    static func load(_ url: URL) -> TypingLMTokenizer? {
        if url.pathExtension == "json" {
            guard let json = try? Data(contentsOf: url), let table = try? compile(tokenizerJSON: json) else { return nil }
            return TypingLMTokenizer(table: table)
        }
        return TypingLMTokenizer(url: url)
    }

    // MARK: - Encoding

    /// The ids of `text` as it stands in a document. No special token is added, and none is
    /// read out of the text: "<|pad|>" typed in a message is only its characters.
    func encode(_ text: String) -> [Int32] {
        let normalized = text.precomposedStringWithCanonicalMapping
        guard !normalized.isEmpty else { return [] }
        var out: [Int32] = []
        let string = normalized as NSString
        Self.pieces.enumerateMatches(in: normalized, range: NSRange(location: 0, length: string.length)) { match, _, _ in
            guard let match, match.range.length > 0 else { return }
            encodePiece(Array(string.substring(with: match.range).utf8), into: &out)
        }
        return out
    }

    /// The ids of `word` as it follows other text on its line (a space goes before it), or
    /// with `startsText` as the first thing written.
    func encode(word: String, startsText: Bool = false) -> [Int32] {
        guard !word.isEmpty else { return [] }
        let key = (startsText ? "\u{0}" : " ") + word
        if let cached = cacheLock.withLock({ wordCache[key] }) { return cached }
        let normalized = word.precomposedStringWithCanonicalMapping
        let surface = startsText ? normalized : " " + normalized
        var out: [Int32] = []
        // Letters only is one piece of the pattern: no need to run it.
        if normalized.unicodeScalars.allSatisfy(Self.isLetter) {
            encodePiece(Array(surface.utf8), into: &out)
        } else {
            out = encode(surface)
        }
        cacheLock.withLock {
            if wordCache.count >= Self.cachedWords { wordCache.removeAll(keepingCapacity: true) }
            wordCache[key] = out
        }
        return out
    }

    /// How common token `id` is among the pieces the tokenizer learned, as a cost beside a
    /// word's -ln P: the natural log of its place among the merges, which were learned
    /// commonest first and numbered in that order after the special and byte tokens.
    func pieceCost(of id: Int32) -> Double {
        log(Double(max(1, Int(id) - (vocabSize - mergeCount) + 1)))
    }

    /// The characters token `id` stands for, when they are whole ones.
    func text(of id: Int32) -> String? {
        guard id >= 0, Int(id) < vocabSize else { return nil }
        return String(bytes: bytes(of: Int(id)), encoding: .utf8)
    }

    private static func isLetter(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .uppercaseLetter, .lowercaseLetter, .titlecaseLetter, .modifierLetter, .otherLetter: true
        default: false
        }
    }

    /// One piece of the pattern: its own token when the vocabulary has it (a piece that is a
    /// token always merges back into it), else its bytes merged lowest rank first, leftmost
    /// first among equals, as the trainer does.
    private func encodePiece(_ piece: [UInt8], into out: inout [Int32]) {
        guard !piece.isEmpty else { return }
        if let whole = piece.withUnsafeBufferPointer({ index(of: $0) }) {
            out.append(Int32(whole))
            return
        }
        var ids: [UInt32] = []
        ids.reserveCapacity(piece.count)
        for byte in piece {
            let id = base.loadUnaligned(fromByteOffset: Self.headerBytes + 4 * Int(byte), as: UInt32.self)
            if id != Self.missing { ids.append(id) }
        }
        while ids.count >= 2 {
            var bestRank = UInt32.max
            var bestAt = -1
            var bestMerged: UInt32 = 0
            for i in 0..<(ids.count - 1) {
                if let found = merge(ids[i], ids[i + 1]), found.rank < bestRank {
                    bestRank = found.rank
                    bestAt = i
                    bestMerged = found.merged
                }
            }
            guard bestAt >= 0 else { break }
            ids[bestAt] = bestMerged
            ids.remove(at: bestAt + 1)
        }
        for id in ids { out.append(Int32(id)) }
    }

    private func bytes(of id: Int) -> UnsafeRawBufferPointer {
        let start = Int(base.loadUnaligned(fromByteOffset: offsetsAt + 4 * id, as: UInt32.self))
        let end = Int(base.loadUnaligned(fromByteOffset: offsetsAt + 4 * (id + 1), as: UInt32.self))
        guard start <= end, blobAt + end <= byteCount else { return UnsafeRawBufferPointer(start: nil, count: 0) }
        return UnsafeRawBufferPointer(start: base.advanced(by: blobAt + start), count: end - start)
    }

    /// The token whose bytes are exactly `piece`, by binary search of the sorted index.
    private func index(of piece: UnsafeBufferPointer<UInt8>) -> UInt32? {
        var lo = 0, hi = indexedCount
        while lo < hi {
            let mid = (lo + hi) / 2
            let id = base.loadUnaligned(fromByteOffset: indexAt + 4 * mid, as: UInt32.self)
            let token = bytes(of: Int(id))
            let shared = min(token.count, piece.count)
            var order = shared == 0 ? 0 : Int(memcmp(token.baseAddress, piece.baseAddress, shared))
            if order == 0 { order = token.count - piece.count }
            if order == 0 { return id }
            if order < 0 { lo = mid + 1 } else { hi = mid }
        }
        return nil
    }

    private func merge(_ left: UInt32, _ right: UInt32) -> (rank: UInt32, merged: UInt32)? {
        let key = UInt64(left) << 32 | UInt64(right)
        var lo = 0, hi = mergeCount
        while lo < hi {
            let mid = (lo + hi) / 2
            let found = base.loadUnaligned(fromByteOffset: keysAt + 8 * mid, as: UInt64.self)
            if found == key {
                return (
                    base.loadUnaligned(fromByteOffset: ranksAt + 4 * mid, as: UInt32.self),
                    base.loadUnaligned(fromByteOffset: mergedAt + 4 * mid, as: UInt32.self)
                )
            }
            if found < key { lo = mid + 1 } else { hi = mid }
        }
        return nil
    }

    // MARK: - The table

    /// The table for a release's `tokenizer.json`. Throws rather than guess at a tokenizer that
    /// normalizes or splits text another way: its ids would not be the model's.
    static func compile(tokenizerJSON: Data) throws -> Data {
        guard let root = (try? JSONSerialization.jsonObject(with: tokenizerJSON)) as? [String: Any],
              let model = root["model"] as? [String: Any],
              let vocab = model["vocab"] as? [String: Any],
              let merges = model["merges"] as? [Any] else { throw TableError.unreadable }
        guard model["type"] as? String == "BPE" else { throw TableError.unsupported("model") }
        guard (root["normalizer"] as? [String: Any])?["type"] as? String == "NFC" else {
            throw TableError.unsupported("normalizer")
        }
        guard let pre = root["pre_tokenizer"] as? [String: Any], pre["type"] as? String == "Sequence",
              let steps = pre["pretokenizers"] as? [[String: Any]], steps.count == 2,
              steps[0]["type"] as? String == "Split", steps[0]["behavior"] as? String == "Isolated",
              steps[0]["invert"] as? Bool == false,
              (steps[0]["pattern"] as? [String: Any])?["Regex"] as? String == pattern,
              steps[1]["type"] as? String == "ByteLevel", steps[1]["add_prefix_space"] as? Bool == false,
              steps[1]["use_regex"] as? Bool == false else {
            throw TableError.unsupported("word pattern")
        }

        let count = vocab.count
        var ids: [String: UInt32] = [:]
        ids.reserveCapacity(count)
        for (token, value) in vocab {
            guard let id = (value as? NSNumber)?.intValue, id >= 0, id < count else { throw TableError.unsupported("vocabulary") }
            ids[token] = UInt32(id)
        }
        var special = Set<UInt32>()
        var bos = -1, eos = -1, pad = -1
        for entry in (root["added_tokens"] as? [[String: Any]]) ?? [] {
            guard let id = (entry["id"] as? NSNumber)?.intValue, let content = entry["content"] as? String,
                  ids[content] == UInt32(id) else { throw TableError.unsupported("special token") }
            special.insert(UInt32(id))
            switch content {
            case "<|begin_of_text|>": bos = id
            case "<|end_of_text|>": eos = id
            case "<|pad|>": pad = id
            default: break
            }
        }
        guard pad >= 0 else { throw TableError.unsupported("padding token") }

        var characters: [UInt32: UInt8] = [:]
        for (byte, scalar) in byteScalars.enumerated() { characters[scalar] = UInt8(byte) }
        var tokens = [[UInt8]?](repeating: nil, count: count)
        for (token, id) in ids {
            guard tokens[Int(id)] == nil else { throw TableError.unsupported("vocabulary") }
            if special.contains(id) {
                tokens[Int(id)] = Array(token.utf8)
                continue
            }
            var raw: [UInt8] = []
            raw.reserveCapacity(token.unicodeScalars.count)
            for scalar in token.unicodeScalars {
                guard let byte = characters[scalar.value] else { throw TableError.unsupported("vocabulary") }
                raw.append(byte)
            }
            guard !raw.isEmpty else { throw TableError.unsupported("vocabulary") }
            tokens[Int(id)] = raw
        }
        let bytes = tokens.compactMap { $0 }
        guard bytes.count == count else { throw TableError.unsupported("vocabulary") }

        var pairs: [UInt64: (rank: UInt32, merged: UInt32)] = [:]
        pairs.reserveCapacity(merges.count)
        for (rank, entry) in merges.enumerated() {
            let left: String, right: String
            if let pair = entry as? [String], pair.count == 2 {
                (left, right) = (pair[0], pair[1])
            } else if let joined = entry as? String, let space = joined.firstIndex(of: " ") {
                left = String(joined[..<space])
                right = String(joined[joined.index(after: space)...])
            } else {
                throw TableError.unsupported("merge")
            }
            guard let a = ids[left], let b = ids[right], let merged = ids[left + right] else {
                throw TableError.unsupported("merge")
            }
            let key = UInt64(a) << 32 | UInt64(b)
            if pairs[key] == nil { pairs[key] = (UInt32(rank), merged) }
        }
        let keys = pairs.keys.sorted()
        let indexed = (0..<count).filter { !special.contains(UInt32($0)) }
            .sorted { bytes[$0].lexicographicallyPrecedes(bytes[$1]) }

        var table = Data()
        func put(_ value: UInt32) { withUnsafeBytes(of: value.littleEndian) { table.append(contentsOf: $0) } }
        func align(_ to: Int) { while table.count % to != 0 { table.append(0) } }
        put(magic)
        put(version)
        put(UInt32(count))
        put(UInt32(keys.count))
        put(UInt32(bytes.reduce(0) { $0 + $1.count }))
        put(UInt32(indexed.count))
        put(UInt32(bitPattern: Int32(bos)))
        put(UInt32(bitPattern: Int32(eos)))
        put(UInt32(bitPattern: Int32(pad)))
        put(0)
        for byte in 0..<256 {
            put(Unicode.Scalar(byteScalars[byte]).flatMap { ids[String($0)] } ?? missing)
        }
        var offset: UInt32 = 0
        for token in bytes {
            put(offset)
            offset += UInt32(token.count)
        }
        put(offset)
        for token in bytes { table.append(contentsOf: token) }
        align(4)
        for id in indexed { put(UInt32(id)) }
        align(8)
        for key in keys { withUnsafeBytes(of: key.littleEndian) { table.append(contentsOf: $0) } }
        for key in keys { put(pairs[key]!.rank) }
        for key in keys { put(pairs[key]!.merged) }
        return table
    }
}