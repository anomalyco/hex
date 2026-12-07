import Compression
import Foundation

/// HXVB v1 membership-only pages, written by `pack-valid-words.py`. The mapping is owned
/// by HexWordList. There is no retained decoded vocabulary, index, or page cache: a lookup
/// inflates one bounded page into temporary scratch and visits at most 32 front-coded words.
nonisolated struct CompactValidWords {
    let base: UnsafePointer<UInt8>
    let byteCount: Int
    let pages: Int

    init?(base: UnsafePointer<UInt8>, byteCount: Int) {
        guard byteCount >= 32 else { return nil }
        func u32(_ at: Int) -> Int {
            Int(UInt32(littleEndian: UnsafeRawPointer(base).loadUnaligned(fromByteOffset: at, as: UInt32.self)))
        }
        let count = u32(8), pages = u32(12)
        guard u32(0) == 0x42565848, u32(4) == 1, u32(16) == 1024, u32(20) == 32,
              count > 0, pages == (count + 1023) / 1024,
              pages <= (byteCount - 28) / 4,
              u32(24) == 24 + (pages + 1) * 4,
              u32(24 + pages * 4) == byteCount else { return nil }
        self.base = base
        self.byteCount = byteCount
        self.pages = pages
    }

    private func u32(_ at: Int) -> Int {
        Int(UInt32(littleEndian: UnsafeRawPointer(base).loadUnaligned(fromByteOffset: at, as: UInt32.self)))
    }

    private func page(_ index: Int) -> (key: UnsafeBufferPointer<UInt8>, payload: UnsafeBufferPointer<UInt8>, size: Int)? {
        let start = u32(24 + 4 * index), end = u32(28 + 4 * index)
        guard start >= 24 + (pages + 1) * 4, end <= byteCount, end - start >= 6 else { return nil }
        let keySize = Int(base[start]) | Int(base[start + 1]) << 8
        guard keySize > 0, keySize <= 255, keySize + 6 < end - start else { return nil }
        let size = u32(start + 2 + keySize)
        guard size >= 8, size <= 65535 else { return nil }
        return (
            UnsafeBufferPointer(start: base + start + 2, count: keySize),
            UnsafeBufferPointer(start: base + start + keySize + 6, count: end - start - keySize - 6),
            size
        )
    }

    private func compare(_ a: UnsafeBufferPointer<UInt8>, _ b: UnsafeBufferPointer<UInt8>) -> Int {
        for i in 0..<min(a.count, b.count) where a[i] != b[i] { return Int(a[i]) - Int(b[i]) }
        return a.count - b.count
    }

    func contains(_ word: String) -> Bool {
        var word = word
        return word.withUTF8 { key in
            guard !key.isEmpty else { return false }
            var lo = 0, hi = pages
            while lo < hi {
                let mid = (lo + hi) / 2
                guard let candidate = page(mid) else { return false }
                if compare(candidate.key, key) <= 0 { lo = mid + 1 } else { hi = mid }
            }
            guard lo > 0, let selected = page(lo - 1) else { return false }
            return withUnsafeTemporaryAllocation(of: UInt8.self, capacity: selected.size) { scratch in
                let size = compression_decode_buffer(
                    scratch.baseAddress!, scratch.count, selected.payload.baseAddress!,
                    selected.payload.count, nil, COMPRESSION_ZLIB
                )
                guard size == selected.size else { return false }
                let raw = UnsafeBufferPointer(scratch)
                func u16(_ at: Int) -> Int { Int(raw[at]) | Int(raw[at + 1]) << 8 }
                let count = u16(0), restarts = u16(2)
                guard count > 0, count <= 1024, restarts == (count + 31) / 32,
                      4 + restarts * 2 < size else { return false }
                func start(_ block: Int) -> Int? {
                    let at = u16(4 + block * 2)
                    guard at >= 4 + restarts * 2, at + 2 < size, raw[at] == 0,
                          at + 2 + Int(raw[at + 1]) <= size else { return nil }
                    return at
                }
                var left = 0, right = restarts
                while left < right {
                    let mid = (left + right) / 2
                    guard let at = start(mid) else { return false }
                    let first = UnsafeBufferPointer(start: raw.baseAddress! + at + 2, count: Int(raw[at + 1]))
                    if compare(first, key) <= 0 { left = mid + 1 } else { right = mid }
                }
                guard left > 0, var cursor = start(left - 1) else { return false }
                return withUnsafeTemporaryAllocation(of: UInt8.self, capacity: 512) { decoded in
                    var length = 0
                    for _ in 0..<min(32, count - (left - 1) * 32) {
                        guard cursor + 2 <= size else { return false }
                        let prefix = Int(raw[cursor]), suffix = Int(raw[cursor + 1])
                        cursor += 2
                        guard prefix <= length, prefix + suffix <= decoded.count, cursor + suffix <= size else { return false }
                        for i in 0..<suffix { decoded[prefix + i] = raw[cursor + i] }
                        cursor += suffix
                        length = prefix + suffix
                        let order = compare(UnsafeBufferPointer(start: decoded.baseAddress!, count: length), key)
                        if order == 0 { return true }
                        if order > 0 { return false }
                    }
                    return false
                }
            }
        }
    }
}