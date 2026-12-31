import Accelerate
import Foundation

/// The recording's file: 16 kHz mono 16-bit PCM behind a plain 44-byte header, written as it is
/// spoken. The header is brought up to date every few seconds and at every pause, and
/// `repair` fits it to the bytes on disk after Hex was ended mid-recording, so a crash loses
/// at most the last moment.
nonisolated enum MeetingWAV {
    static let sampleRate = 16_000
    static let headerBytes = 44
    static let bytesPerSample = 2

    static func header(dataBytes: Int) -> Data {
        var data = Data(capacity: headerBytes)
        func u32(_ value: Int) { withUnsafeBytes(of: UInt32(clamping: value).littleEndian) { data.append(contentsOf: $0) } }
        func u16(_ value: Int) { withUnsafeBytes(of: UInt16(clamping: value).littleEndian) { data.append(contentsOf: $0) } }
        data.append(contentsOf: "RIFF".utf8)
        u32(36 + dataBytes)
        data.append(contentsOf: "WAVEfmt ".utf8)
        u32(16)
        u16(1)
        u16(1)
        u32(sampleRate)
        u32(sampleRate * bytesPerSample)
        u16(bytesPerSample)
        u16(16)
        data.append(contentsOf: "data".utf8)
        u32(dataBytes)
        return data
    }

    /// Keeps a recording (about 115 MB/hr) out of iCloud backups.
    static func excludeFromBackup(_ url: URL) {
        guard FileManager.default.fileExists(atPath: url.path) else { return }
        var target = url
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? target.setResourceValues(values)
    }

    /// Whole samples in the file, whatever its header says; 0 without one.
    static func samples(at url: URL) -> Int {
        let size = (try? FileManager.default.attributesOfItem(atPath: url.path)[.size] as? NSNumber)?.intValue ?? 0
        return max(0, size - headerBytes) / bytesPerSample
    }

    /// Fits the header to the audio on disk and returns the samples it holds. 0 when there is
    /// no recording worth keeping.
    @discardableResult
    static func repair(_ url: URL) throws -> Int {
        let count = samples(at: url)
        guard count > 0 else { return 0 }
        let handle = try FileHandle(forUpdating: url)
        defer { try? handle.close() }
        guard try handle.read(upToCount: 4) == Data("RIFF".utf8) else { return 0 }
        let bytes = count * bytesPerSample
        try handle.seek(toOffset: 0)
        try handle.write(contentsOf: header(dataBytes: bytes))
        // An odd last byte is half a sample.
        try handle.truncate(atOffset: UInt64(headerBytes + bytes))
        try handle.synchronize()
        return count
    }

    /// `range`'s samples, read from disk without loading the rest.
    static func read(_ url: URL, samples range: Range<Int>) throws -> [Int16] {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        try handle.seek(toOffset: UInt64(headerBytes + range.lowerBound * bytesPerSample))
        let data = try handle.read(upToCount: range.count * bytesPerSample) ?? Data()
        var out = [Int16](repeating: 0, count: data.count / bytesPerSample)
        _ = out.withUnsafeMutableBytes { data.copyBytes(to: $0, count: $0.count) }
        return out
    }

    static func write(_ samples: [Int16], to url: URL) throws {
        var data = header(dataBytes: samples.count * bytesPerSample)
        samples.withUnsafeBytes { data.append(contentsOf: $0) }
        try data.write(to: url)
    }

    /// The loudness (RMS, 0...1) of each `windowMS`, read a minute at a time.
    static func envelope(_ url: URL, windowMS: Int = 100) throws -> [Float] {
        let window = sampleRate * windowMS / 1000
        let total = samples(at: url)
        let step = window * 600
        var out: [Float] = []
        out.reserveCapacity(total / window + 1)
        for start in stride(from: 0, to: total, by: step) {
            try Task.checkCancellation()
            let chunk = try read(url, samples: start ..< min(total, start + step))
            for offset in stride(from: 0, to: chunk.count, by: window) {
                out.append(rms(chunk[offset ..< min(chunk.count, offset + window)]))
            }
        }
        return out
    }

    static func rms(_ samples: ArraySlice<Int16>) -> Float {
        guard !samples.isEmpty else { return 0 }
        return samples.withUnsafeBufferPointer { pointer in
            var floats = [Float](repeating: 0, count: pointer.count)
            vDSP_vflt16(pointer.baseAddress!, 1, &floats, 1, vDSP_Length(pointer.count))
            var value: Float = 0
            vDSP_rmsqv(floats, 1, &value, vDSP_Length(floats.count))
            return value / 32_768
        }
    }
}

/// Appends samples to a meeting's `microphone.wav` on its own queue, off the audio thread.
nonisolated final class MeetingWAVWriter: @unchecked Sendable {
    /// How much audio may be on disk past what the header says.
    static let headerInterval = MeetingWAV.sampleRate * 2

    private let queue = DispatchQueue(label: "anomaly.hex.meeting.wav", qos: .userInitiated)
    private let lock = NSLock()
    private var handle: FileHandle?
    private var written: Int
    private var inHeader: Int
    private var failure: Error?

    /// Starts a new recording, or goes on after what `url` already holds.
    init(url: URL) throws {
        if FileManager.default.fileExists(atPath: url.path) {
            written = try MeetingWAV.repair(url)
        } else {
            written = 0
            // Readable while the iPhone is locked: a meeting goes on in a pocket.
            FileManager.default.createFile(
                atPath: url.path,
                contents: MeetingWAV.header(dataBytes: 0),
                attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
            )
        }
        MeetingWAV.excludeFromBackup(url)
        inHeader = written
        let handle = try FileHandle(forUpdating: url)
        try handle.seekToEnd()
        self.handle = handle
    }

    /// Samples accepted so far: the meeting's clock, which stops while it is paused.
    var samples: Int { lock.withLock { written } }
    /// The first write that failed, such as a full iPhone.
    var error: Error? { lock.withLock { failure } }

    func append(_ samples: UnsafeBufferPointer<Int16>) {
        guard !samples.isEmpty else { return }
        let data = Data(buffer: samples)
        let count = samples.count
        queue.async { [self] in
            guard let handle, error == nil else { return }
            do {
                try handle.write(contentsOf: data)
                let total = lock.withLock {
                    written += count
                    return written
                }
                if total - inHeader >= Self.headerInterval { try writeHeader(handle, samples: total) }
            } catch {
                lock.withLock { failure = failure ?? error }
            }
        }
    }

    /// Everything appended is on disk with a header that says so.
    func flush() {
        queue.sync {
            guard let handle else { return }
            try? writeHeader(handle, samples: samples)
            try? handle.synchronize()
        }
    }

    /// Finishes the file and returns the samples it holds.
    @discardableResult
    func close() -> Int {
        flush()
        queue.sync {
            try? handle?.close()
            handle = nil
        }
        return samples
    }

    private func writeHeader(_ handle: FileHandle, samples: Int) throws {
        try handle.seek(toOffset: 0)
        try handle.write(contentsOf: MeetingWAV.header(dataBytes: samples * MeetingWAV.bytesPerSample))
        try handle.seekToEnd()
        inHeader = samples
    }
}
