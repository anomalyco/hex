import Foundation
import zlib

/// Safe zip archive unpacker for Cleanup Tagger v3 (`src/dictation/cleanup/archive.rs`).
///
/// Reads the central directory directly without shelling out or importing external dependencies.
/// Rejects path traversal, entries outside `root`, symlinks, encrypted entries, multi-disk/zip64
/// archives, declared-size mismatches, total-byte/entry-count bombs, overwrites, and CRC-32 errors.
nonisolated enum CleanupV3Archive {
    static let localHeader: UInt32 = 0x0403_4b50
    static let centralHeader: UInt32 = 0x0201_4b50
    static let endOfCentral: UInt32 = 0x0605_4b50
    private static let localLength = 30
    private static let centralLength = 46
    private static let endLength = 22
    private static let longestComment = Int(UInt16.max)
    static let stored: UInt16 = 0
    static let deflated: UInt16 = 8
    static let encryptedFlag: UInt16 = 1
    static let unixCreator: UInt16 = 3
    private static let fileTypeMask: UInt32 = 0o170_000
    static let regularFileMode: UInt32 = 0o100_000
    static let directoryMode: UInt32 = 0o040_000

    struct Limits: Equatable, Sendable {
        let entries: Int
        let bytes: UInt64
    }

    enum ArchiveError: Error, Equatable, LocalizedError {
        case invalid(String)

        var errorDescription: String? {
            switch self {
            case .invalid(let reason): reason
            }
        }
    }

    private struct Entry {
        let relativePath: String
        let isDirectory: Bool
        let method: UInt16
        let crc: UInt32
        let compressed: UInt64
        let size: UInt64
        let localHeaderOffset: UInt64
        let rawName: Data
    }

    static func unpack(
        archive: URL,
        destination: URL,
        root: String,
        limits: Limits
    ) throws {
        try unpack(archive: archive, destination: destination, roots: [root], limits: limits)
    }

    /// As above for an archive with several things at its top level (the typing model's):
    /// every entry must be one of `roots` or inside one, and anything else fails the whole.
    static func unpack(
        archive: URL,
        destination: URL,
        roots: [String],
        limits: Limits
    ) throws {
        let handle = try FileHandle(forReadingFrom: archive)
        defer { try? handle.close() }

        let parsedEntries = try readEntries(from: handle, roots: roots, limits: limits)
        let fm = FileManager.default
        for entry in parsedEntries {
            let target = destination.appendingPathComponent(entry.relativePath, isDirectory: entry.isDirectory)
            if entry.isDirectory {
                try fm.createDirectory(at: target, withIntermediateDirectories: true)
                continue
            }
            try fm.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
            try writeEntry(from: handle, entry: entry, to: target)
        }
    }

    static func pathUnder(_ name: String, root: String) -> String? {
        if name.hasPrefix("/")
            || name.contains("\\")
            || name.contains("\0")
            || name.contains(":") {
            return nil
        }
        let stripped = name.hasSuffix("/") ? String(name.dropLast()) : name
        let parts = stripped.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard let first = parts.first, first == root else {
            return nil
        }
        var clean = [root]
        for part in parts.dropFirst() {
            if part.isEmpty || part == "." || part == ".." {
                return nil
            }
            clean.append(part)
        }
        return clean.joined(separator: "/")
    }

    private static func readEntries(
        from handle: FileHandle,
        roots: [String],
        limits: Limits
    ) throws -> [Entry] {
        let length = try handle.seekToEnd()
        let tailLength = min(length, UInt64(endLength + longestComment))
        try handle.seek(toOffset: length - tailLength)
        let tail = try readExact(from: handle, count: Int(tailLength))

        guard tail.count >= endLength else {
            throw ArchiveError.invalid("the archive has no directory")
        }
        var eocdOffset: Int?
        for at in stride(from: tail.count - endLength, through: 0, by: -1) {
            if u32(tail, at) == endOfCentral {
                eocdOffset = at
                break
            }
        }
        guard let endAt = eocdOffset else {
            throw ArchiveError.invalid("the archive has no directory")
        }

        let diskNumber = u16(tail, endAt + 4)
        let cdDisk = u16(tail, endAt + 6)
        let diskEntries = u16(tail, endAt + 8)
        let totalEntries = u16(tail, endAt + 10)
        let directoryLength = u32(tail, endAt + 12)
        let directoryStart = u32(tail, endAt + 16)

        guard diskNumber == 0, cdDisk == 0, diskEntries == totalEntries else {
            throw ArchiveError.invalid("the archive spans several disks")
        }
        guard totalEntries != UInt16.max,
              directoryLength != UInt32.max,
              directoryStart != UInt32.max else {
            throw ArchiveError.invalid("the archive is too large")
        }
        let count = Int(totalEntries)
        guard count <= limits.entries else {
            throw ArchiveError.invalid("the archive holds \(count) entries, more than \(limits.entries)")
        }
        guard UInt64(directoryStart) + UInt64(directoryLength) <= length else {
            throw ArchiveError.invalid("the archive's directory is cut short")
        }

        try handle.seek(toOffset: UInt64(directoryStart))
        let directory = try readExact(from: handle, count: Int(directoryLength))

        var entries: [Entry] = []
        entries.reserveCapacity(count)
        var at = 0
        var totalBytes: UInt64 = 0

        for _ in 0..<count {
            guard at + centralLength <= directory.count,
                  u32(directory, at) == centralHeader else {
                throw ArchiveError.invalid("the archive's directory is damaged")
            }
            let nameLength = Int(u16(directory, at + 28))
            let extraLength = Int(u16(directory, at + 30))
            let commentLength = Int(u16(directory, at + 32))
            let afterName = at + centralLength + nameLength
            let next = afterName + extraLength + commentLength
            guard next <= directory.count else {
                throw ArchiveError.invalid("the archive's directory is damaged")
            }

            let rawName = directory.subdata(in: (at + centralLength)..<afterName)
            guard let text = String(data: rawName, encoding: .utf8) else {
                throw ArchiveError.invalid("the archive names a file in no known encoding")
            }
            guard let relativePath = roots.lazy.compactMap({ pathUnder(text, root: $0) }).first else {
                throw ArchiveError.invalid("the archive holds a file outside \(roots.joined(separator: ", "))")
            }

            let isDir = text.hasSuffix("/")
            let madeBy = u16(directory, at + 4)
            let flags = u16(directory, at + 8)
            let method = u16(directory, at + 10)
            let crc = u32(directory, at + 16)
            let compressed = UInt64(u32(directory, at + 20))
            let size = UInt64(u32(directory, at + 24))
            let mode = u32(directory, at + 38) >> 16
            let kind = mode & fileTypeMask
            let plain = (madeBy >> 8) != unixCreator
                || kind == 0
                || kind == (isDir ? directoryMode : regularFileMode)
            guard plain else {
                throw ArchiveError.invalid("the archive holds something other than files and folders")
            }
            guard (flags & encryptedFlag) == 0 else {
                throw ArchiveError.invalid("the archive is encrypted")
            }
            guard method == stored || method == deflated else {
                throw ArchiveError.invalid("the archive is packed in a way Hex does not read")
            }
            guard !isDir || size == 0 else {
                throw ArchiveError.invalid("the archive's directory is damaged")
            }
            let (nextTotal, overflow) = totalBytes.addingReportingOverflow(size)
            guard !overflow, nextTotal <= limits.bytes else {
                throw ArchiveError.invalid("the archive unpacks to more than \(limits.bytes) bytes")
            }
            totalBytes = nextTotal

            entries.append(Entry(
                relativePath: relativePath,
                isDirectory: isDir,
                method: method,
                crc: crc,
                compressed: compressed,
                size: size,
                localHeaderOffset: UInt64(u32(directory, at + 42)),
                rawName: rawName
            ))
            at = next
        }

        return entries
    }

    private static func writeEntry(
        from archive: FileHandle,
        entry: Entry,
        to destination: URL
    ) throws {
        try archive.seek(toOffset: entry.localHeaderOffset)
        let header = try readExact(from: archive, count: localLength)
        guard u32(header, 0) == localHeader else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        let localNameLength = Int(u16(header, 26))
        let localExtraLength = UInt64(u16(header, 28))
        let localName = try readExact(from: archive, count: localNameLength)
        guard localName == entry.rawName else {
            throw ArchiveError.invalid("the archive names a file two different ways")
        }
        let dataStart = entry.localHeaderOffset + UInt64(localLength + localNameLength) + localExtraLength
        try archive.seek(toOffset: dataStart)

        let fd = open(destination.path, O_WRONLY | O_CREAT | O_EXCL, 0o644)
        guard fd >= 0 else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        let outHandle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? outHandle.close() }

        let (written, crc): (UInt64, UInt32)
        if entry.method == stored {
            (written, crc) = try copyStored(
                from: archive,
                compressedSize: entry.compressed,
                expectedSize: entry.size,
                into: outHandle
            )
        } else {
            (written, crc) = try inflateRawDeflate(
                from: archive,
                compressedSize: entry.compressed,
                expectedSize: entry.size,
                into: outHandle
            )
        }

        guard written == entry.size, crc == entry.crc else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        try outHandle.synchronize()
    }

    private static func copyStored(
        from archive: FileHandle,
        compressedSize: UInt64,
        expectedSize: UInt64,
        into outHandle: FileHandle
    ) throws -> (UInt64, UInt32) {
        var remaining = compressedSize
        var written: UInt64 = 0
        var crc = UInt32(zlib.crc32(0, nil, 0))
        let chunkSize = 64 * 1024
        while remaining > 0 {
            let ask = Int(min(UInt64(chunkSize), remaining))
            guard let chunk = try archive.read(upToCount: ask), !chunk.isEmpty else {
                throw ArchiveError.invalid("the archive's files are damaged")
            }
            remaining -= UInt64(chunk.count)
            written += UInt64(chunk.count)
            if written > expectedSize {
                throw ArchiveError.invalid("the archive holds more than it says")
            }
            crc = updateCRC32(crc, data: chunk)
            try outHandle.write(contentsOf: chunk)
        }
        return (written, crc)
    }

    private static func inflateRawDeflate(
        from archive: FileHandle,
        compressedSize: UInt64,
        expectedSize: UInt64,
        into outHandle: FileHandle
    ) throws -> (UInt64, UInt32) {
        guard compressedSize > 0 else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        var stream = z_stream()
        let initStatus = inflateInit2_(
            &stream,
            -MAX_WBITS,
            ZLIB_VERSION,
            Int32(MemoryLayout<z_stream>.size)
        )
        guard initStatus == Z_OK else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        defer { inflateEnd(&stream) }

        var remaining = compressedSize
        var written: UInt64 = 0
        var crc = UInt32(zlib.crc32(0, nil, 0))
        let chunkSize = 64 * 1024
        var outBuffer = [UInt8](repeating: 0, count: chunkSize)
        var reachedEnd = false

        while remaining > 0 && !reachedEnd {
            let ask = Int(min(UInt64(chunkSize), remaining))
            guard let inputChunk = try archive.read(upToCount: ask), !inputChunk.isEmpty else {
                throw ArchiveError.invalid("the archive's files are damaged")
            }
            remaining -= UInt64(inputChunk.count)

            try inputChunk.withUnsafeBytes { rawIn in
                guard let baseIn = rawIn.bindMemory(to: Bytef.self).baseAddress else { return }
                stream.next_in = UnsafeMutablePointer<Bytef>(mutating: baseIn)
                stream.avail_in = uInt(rawIn.count)

                while stream.avail_in > 0 && !reachedEnd {
                    var status: Int32 = Z_OK
                    var produced = 0
                    outBuffer.withUnsafeMutableBufferPointer { outPtr in
                        stream.next_out = outPtr.baseAddress
                        stream.avail_out = uInt(chunkSize)
                        status = inflate(&stream, Z_NO_FLUSH)
                        produced = chunkSize - Int(stream.avail_out)
                    }
                    if produced > 0 {
                        written += UInt64(produced)
                        if written > expectedSize {
                            throw ArchiveError.invalid("the archive holds more than it says")
                        }
                        let data = Data(outBuffer[0..<produced])
                        crc = updateCRC32(crc, data: data)
                        try outHandle.write(contentsOf: data)
                    }
                    if status == Z_STREAM_END {
                        reachedEnd = true
                        break
                    }
                    if status != Z_OK {
                        throw ArchiveError.invalid("the archive's files are damaged")
                    }
                    // Continue draining if output buffer filled up even when avail_in hit 0.
                    while produced == chunkSize && !reachedEnd {
                        produced = 0
                        outBuffer.withUnsafeMutableBufferPointer { outPtr in
                            stream.next_out = outPtr.baseAddress
                            stream.avail_out = uInt(chunkSize)
                            status = inflate(&stream, Z_NO_FLUSH)
                            produced = chunkSize - Int(stream.avail_out)
                        }
                        if produced > 0 {
                            written += UInt64(produced)
                            if written > expectedSize {
                                throw ArchiveError.invalid("the archive holds more than it says")
                            }
                            let data = Data(outBuffer[0..<produced])
                            crc = updateCRC32(crc, data: data)
                            try outHandle.write(contentsOf: data)
                        }
                        if status == Z_STREAM_END {
                            reachedEnd = true
                            break
                        }
                        if status != Z_OK && status != Z_BUF_ERROR {
                            throw ArchiveError.invalid("the archive's files are damaged")
                        }
                    }
                }
            }
        }

        guard reachedEnd else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        return (written, crc)
    }

    static func computeCRC32(_ data: Data) -> UInt32 {
        updateCRC32(UInt32(zlib.crc32(0, nil, 0)), data: data)
    }

    private static func updateCRC32(_ initial: UInt32, data: Data) -> UInt32 {
        data.withUnsafeBytes { raw in
            guard let ptr = raw.bindMemory(to: Bytef.self).baseAddress, !raw.isEmpty else {
                return initial
            }
            return UInt32(zlib.crc32(uLong(initial), ptr, uInt(raw.count)))
        }
    }

    private static func readExact(from handle: FileHandle, count: Int) throws -> Data {
        guard count > 0 else { return Data() }
        guard let data = try handle.read(upToCount: count), data.count == count else {
            throw ArchiveError.invalid("the archive's files are damaged")
        }
        return data
    }

    private static func u16(_ data: Data, _ offset: Int) -> UInt16 {
        UInt16(data[offset]) | (UInt16(data[offset + 1]) << 8)
    }

    private static func u32(_ data: Data, _ offset: Int) -> UInt32 {
        UInt32(data[offset])
            | (UInt32(data[offset + 1]) << 8)
            | (UInt32(data[offset + 2]) << 16)
            | (UInt32(data[offset + 3]) << 24)
    }
}