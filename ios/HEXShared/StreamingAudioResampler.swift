import Accelerate
import AudioToolbox
import AVFAudio
import Darwin
import Foundation

nonisolated enum StreamingAudioResamplerError: Error, LocalizedError, Equatable {
    case invalidFormat
    case converterUnavailable
    case conversionFailed
    case wavSizeOverflow

    var errorDescription: String? {
        switch self {
        case .invalidFormat:
            "Unsupported audio format."
        case .converterUnavailable:
            "Couldn't create audio resampler."
        case .conversionFailed:
            "Audio resampling failed."
        case .wavSizeOverflow:
            "Audio recording exceeds WAV size limit."
        }
    }
}

/// Diagnostics returned by `StreamingAudioResampler.loadMono16kHzWithReport(from:)`.
nonisolated struct AudioLoadReport: Sendable {
    let samples: [Float]
    /// True when the input file was already at 16 kHz and bypassed `AVAudioConverter`
    /// without allocating a full-file intermediate `AVAudioPCMBuffer`.
    let usedFastPath: Bool
    /// Frame capacity of the largest temporary read/convert scratch `AVAudioPCMBuffer` allocated.
    let scratchBufferFrames: Int
    let sourceSampleRate: Double
    let sourceChannels: Int
}

/// Incremental, stateful audio resampler and channel downmixer (e.g. 48 kHz or 44.1 kHz → 16 kHz mono)
/// backed by a single mono `AVAudioConverter` and fixed-capacity scratch buffers so live capture
/// converts chunks in O(1) memory without post-stop full-file resample spikes.
nonisolated final class StreamingAudioResampler {
    static let targetSampleRate: Double = 16_000
    static let minSupportedSampleRate: Double = 800
    static let maxSupportedSampleRate: Double = 384_000
    static let maxSupportedChannels: AVAudioChannelCount = 32
    static let defaultChunkFrames: AVAudioFrameCount = 4_096
    static let fileReadScratchFrames: AVAudioFrameCount = 16_384
    private static let maxOutputScratchFrames: AVAudioFrameCount = 32_768
    private static let quantizeSliceSamples = 1_024

    let inputSampleRate: Double
    let outputSampleRate: Double
    let inputChannels: AVAudioChannelCount
    let maxInputChunkFrames: AVAudioFrameCount
    /// Total persistent heap scratch bytes held by this resampler across the entire recording.
    let persistentScratchBytes: Int

    var isPassthrough: Bool {
        inputSampleRate == outputSampleRate && inputChannels == 1
    }

    var maxScratchBufferFrames: Int {
        max(Int(inputBuffer?.frameCapacity ?? 0), Int(outputBuffer?.frameCapacity ?? 0))
    }

    private let converter: AVAudioConverter?
    private let inputBuffer: AVAudioPCMBuffer?
    private let outputBuffer: AVAudioPCMBuffer?
    private var pendingPCMBytes: [UInt8] = []
    private var hasFedFrames = false

    init(
        inputSampleRate: Double,
        outputSampleRate: Double = StreamingAudioResampler.targetSampleRate,
        inputChannels: AVAudioChannelCount = 1,
        maxInputChunkFrames: AVAudioFrameCount = StreamingAudioResampler.defaultChunkFrames
    ) throws {
        guard inputSampleRate.isFinite,
              outputSampleRate.isFinite,
              (Self.minSupportedSampleRate...Self.maxSupportedSampleRate).contains(inputSampleRate),
              (Self.minSupportedSampleRate...Self.maxSupportedSampleRate).contains(outputSampleRate),
              inputChannels >= 1,
              inputChannels <= Self.maxSupportedChannels,
              maxInputChunkFrames > 0 else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        self.inputSampleRate = inputSampleRate
        self.outputSampleRate = outputSampleRate
        self.inputChannels = inputChannels
        self.maxInputChunkFrames = maxInputChunkFrames

        if inputSampleRate == outputSampleRate && inputChannels == 1 {
            converter = nil
            inputBuffer = nil
            outputBuffer = nil
            persistentScratchBytes = 0
            return
        }

        // Always downmix multi-channel inputs to mono before `AVAudioConverter`: CoreAudio's
        // converter drops channels > 0 when `downmix` is off or when a file uses discrete channel tags.
        guard let monoInputFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: inputSampleRate,
            channels: 1,
            interleaved: false
        ), let inBuf = AVAudioPCMBuffer(pcmFormat: monoInputFormat, frameCapacity: maxInputChunkFrames) else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        if inputSampleRate == outputSampleRate {
            converter = nil
            inputBuffer = inBuf
            outputBuffer = nil
            persistentScratchBytes = Int(inBuf.frameCapacity) * MemoryLayout<Float>.size
            return
        }

        guard let outputFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: outputSampleRate,
            channels: 1,
            interleaved: false
        ) else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        guard let created = AVAudioConverter(from: monoInputFormat, to: outputFormat) else {
            throw StreamingAudioResamplerError.converterUnavailable
        }
        Self.configureConverter(created)

        let ratio = outputSampleRate / inputSampleRate
        let scaledFrames = ceil(Double(maxInputChunkFrames) * ratio) + 256
        let outCap = AVAudioFrameCount(min(Double(Self.maxOutputScratchFrames), max(256, scaledFrames)))
        guard let outBuf = AVAudioPCMBuffer(pcmFormat: outputFormat, frameCapacity: outCap) else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        converter = created
        inputBuffer = inBuf
        outputBuffer = outBuf
        persistentScratchBytes =
            (Int(inBuf.frameCapacity) + Int(outBuf.frameCapacity)) * MemoryLayout<Float>.size
    }

    /// Matches FluidAudio's `.balanced` resampler (flat to 7.5 kHz, clean anti-aliasing).
    static func configureConverter(_ converter: AVAudioConverter) {
        converter.sampleRateConverterAlgorithm = AVSampleRateConverterAlgorithm_Mastering
        converter.sampleRateConverterQuality = AVAudioQuality.medium.rawValue
    }

    // MARK: - Streaming Float32

    func append(
        floats samples: UnsafeBufferPointer<Float>,
        emitFloats: (UnsafeBufferPointer<Float>) throws -> Void
    ) throws {
        let channels = Int(inputChannels)
        let totalFrames = samples.count / channels
        guard totalFrames > 0, let srcBase = samples.baseAddress else { return }

        if isPassthrough {
            try emitFloats(UnsafeBufferPointer(start: srcBase, count: totalFrames))
            return
        }
        guard let inputBuffer, let monoDst = inputBuffer.floatChannelData?[0] else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        let chunkCap = Int(maxInputChunkFrames)
        var frameOffset = 0
        while frameOffset < totalFrames {
            let sliceFrames = min(chunkCap, totalFrames - frameOffset)
            Self.mixFloatsToMono(
                srcBase + frameOffset * channels,
                channels: channels,
                frames: sliceFrames,
                into: monoDst
            )
            if converter == nil {
                try emitFloats(UnsafeBufferPointer(start: monoDst, count: sliceFrames))
            } else {
                inputBuffer.frameLength = AVAudioFrameCount(sliceFrames)
                hasFedFrames = true
                try drainLoadedInput(emitFloats: emitFloats)
            }
            frameOffset += sliceFrames
        }
    }

    func flushFloats(emitFloats: (UnsafeBufferPointer<Float>) throws -> Void) throws {
        guard hasFedFrames, let converter, let outputBuffer else {
            hasFedFrames = false
            return
        }
        defer {
            converter.reset()
            hasFedFrames = false
        }
        while true {
            outputBuffer.frameLength = 0
            var convertError: NSError?
            let status = converter.convert(to: outputBuffer, error: &convertError) { _, outStatus in
                outStatus.pointee = .endOfStream
                return nil
            }
            if let convertError { throw convertError }
            if status == .error { throw StreamingAudioResamplerError.conversionFailed }

            let produced = Int(outputBuffer.frameLength)
            if produced > 0, let outChannel = outputBuffer.floatChannelData?[0] {
                try emitFloats(UnsafeBufferPointer(start: outChannel, count: produced))
            }
            if status == .endOfStream || produced == 0 {
                break
            }
        }
    }

    // MARK: - Streaming Int16

    func append(
        pcm16 data: Data,
        emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void
    ) throws {
        guard !data.isEmpty else { return }
        let frameBytes = Int(inputChannels) * MemoryLayout<Int16>.size
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var offset = 0
            if !pendingPCMBytes.isEmpty {
                let needed = frameBytes - pendingPCMBytes.count
                if raw.count < needed {
                    pendingPCMBytes.append(contentsOf: raw)
                    return
                }
                pendingPCMBytes.append(contentsOf: UnsafeRawBufferPointer(start: base, count: needed))
                offset = needed
                let stitched = pendingPCMBytes
                pendingPCMBytes.removeAll(keepingCapacity: true)
                try stitched.withUnsafeBytes { buf in
                    try appendAlignedPCM16Bytes(buf, emitPCM16: emitPCM16)
                }
            }
            let remaining = raw.count - offset
            let alignedBytes = (remaining / frameBytes) * frameBytes
            if alignedBytes > 0 {
                try appendAlignedPCM16Bytes(
                    UnsafeRawBufferPointer(start: base.advanced(by: offset), count: alignedBytes),
                    emitPCM16: emitPCM16
                )
                offset += alignedBytes
            }
            if offset < raw.count {
                pendingPCMBytes.append(
                    contentsOf: UnsafeRawBufferPointer(start: base.advanced(by: offset), count: raw.count - offset)
                )
            }
        }
    }

    func append(
        pcm16 samples: UnsafeBufferPointer<Int16>,
        emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void
    ) throws {
        let channels = Int(inputChannels)
        let totalFrames = samples.count / channels
        guard totalFrames > 0, let srcBase = samples.baseAddress else { return }

        if isPassthrough {
            try emitPCM16(UnsafeBufferPointer(start: srcBase, count: totalFrames))
            return
        }
        guard let inputBuffer, let monoDst = inputBuffer.floatChannelData?[0] else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        let chunkCap = Int(maxInputChunkFrames)
        var frameOffset = 0
        while frameOffset < totalFrames {
            let sliceFrames = min(chunkCap, totalFrames - frameOffset)
            Self.mixInt16ToMonoFloats(
                srcBase + frameOffset * channels,
                channels: channels,
                frames: sliceFrames,
                into: monoDst
            )
            if converter == nil {
                try Self.quantizeToPCM16(
                    UnsafeBufferPointer(start: monoDst, count: sliceFrames),
                    emitPCM16: emitPCM16
                )
            } else {
                inputBuffer.frameLength = AVAudioFrameCount(sliceFrames)
                hasFedFrames = true
                try drainLoadedInput { floats in
                    try Self.quantizeToPCM16(floats, emitPCM16: emitPCM16)
                }
            }
            frameOffset += sliceFrames
        }
    }

    func flushPCM16(emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void) throws {
        pendingPCMBytes.removeAll(keepingCapacity: true)
        try flushFloats { floats in
            try Self.quantizeToPCM16(floats, emitPCM16: emitPCM16)
        }
    }

    func reset() {
        pendingPCMBytes.removeAll(keepingCapacity: true)
        converter?.reset()
        hasFedFrames = false
    }

    // MARK: - Internal Conversion Helpers

    private func appendAlignedPCM16Bytes(
        _ raw: UnsafeRawBufferPointer,
        emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void
    ) throws {
        guard raw.count > 0, let rawBase = raw.baseAddress else { return }
        if Int(bitPattern: rawBase).isMultiple(of: MemoryLayout<Int16>.alignment) {
            try append(pcm16: raw.bindMemory(to: Int16.self), emitPCM16: emitPCM16)
            return
        }
        let channels = Int(inputChannels)
        let frameBytes = channels * MemoryLayout<Int16>.size
        let totalFrames = raw.count / frameBytes
        let sliceFramesCap = max(1, Self.quantizeSliceSamples / channels)
        try withUnsafeTemporaryAllocation(
            of: Int16.self,
            capacity: min(totalFrames, sliceFramesCap) * channels
        ) { aligned in
            let dst = aligned.baseAddress!
            var frameOffset = 0
            while frameOffset < totalFrames {
                let nFrames = min(sliceFramesCap, totalFrames - frameOffset)
                let nSamples = nFrames * channels
                memcpy(dst, rawBase.advanced(by: frameOffset * frameBytes), nSamples * MemoryLayout<Int16>.size)
                try append(pcm16: UnsafeBufferPointer(start: dst, count: nSamples), emitPCM16: emitPCM16)
                frameOffset += nFrames
            }
        }
    }

    private func drainLoadedInput(
        emitFloats: (UnsafeBufferPointer<Float>) throws -> Void
    ) throws {
        guard let converter, let inputBuffer, let outputBuffer else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        var consumedInput = false
        while true {
            outputBuffer.frameLength = 0
            var convertError: NSError?
            let status = converter.convert(to: outputBuffer, error: &convertError) { _, outStatus in
                if !consumedInput {
                    consumedInput = true
                    outStatus.pointee = .haveData
                    return inputBuffer
                }
                outStatus.pointee = .noDataNow
                return nil
            }
            if let convertError { throw convertError }
            if status == .error { throw StreamingAudioResamplerError.conversionFailed }

            let produced = Int(outputBuffer.frameLength)
            if produced > 0, let outChannel = outputBuffer.floatChannelData?[0] {
                try emitFloats(UnsafeBufferPointer(start: outChannel, count: produced))
            }
            if status == .inputRanDry || status == .endOfStream || produced == 0 {
                break
            }
        }
    }

    private static func mixFloatsToMono(
        _ src: UnsafePointer<Float>,
        channels: Int,
        frames: Int,
        into dst: UnsafeMutablePointer<Float>
    ) {
        if channels == 1 {
            memcpy(dst, src, frames * MemoryLayout<Float>.size)
            return
        }
        if channels == 2 {
            var half: Float = 0.5
            vDSP_vadd(src, 2, src + 1, 2, dst, 1, vDSP_Length(frames))
            vDSP_vsmul(dst, 1, &half, dst, 1, vDSP_Length(frames))
            return
        }
        var one: Float = 1.0
        var invChannels: Float = 1.0 / Float(channels)
        vDSP_vsmul(src, vDSP_Stride(channels), &one, dst, 1, vDSP_Length(frames))
        for c in 1..<channels {
            vDSP_vadd(dst, 1, src + c, vDSP_Stride(channels), dst, 1, vDSP_Length(frames))
        }
        vDSP_vsmul(dst, 1, &invChannels, dst, 1, vDSP_Length(frames))
    }

    private static func mixInt16ToMonoFloats(
        _ src: UnsafePointer<Int16>,
        channels: Int,
        frames: Int,
        into dst: UnsafeMutablePointer<Float>
    ) {
        if channels == 1 {
            var invScale: Float = 1.0 / 32_768.0
            vDSP_vflt16(src, 1, dst, 1, vDSP_Length(frames))
            vDSP_vsmul(dst, 1, &invScale, dst, 1, vDSP_Length(frames))
            return
        }
        var invScale: Float = 1.0 / (32_768.0 * Float(channels))
        let cap = min(frames, quantizeSliceSamples)
        withUnsafeTemporaryAllocation(of: Float.self, capacity: cap) { scratch in
            let scratchPtr = scratch.baseAddress!
            var offset = 0
            while offset < frames {
                let n = min(cap, frames - offset)
                let base = src + offset * channels
                let out = dst + offset
                vDSP_vflt16(base, vDSP_Stride(channels), out, 1, vDSP_Length(n))
                for c in 1..<channels {
                    vDSP_vflt16(base + c, vDSP_Stride(channels), scratchPtr, 1, vDSP_Length(n))
                    vDSP_vadd(out, 1, scratchPtr, 1, out, 1, vDSP_Length(n))
                }
                vDSP_vsmul(out, 1, &invScale, out, 1, vDSP_Length(n))
                offset += n
            }
        }
    }

    private static func quantizeToPCM16(
        _ floats: UnsafeBufferPointer<Float>,
        emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void
    ) throws {
        let count = floats.count
        guard count > 0, let src = floats.baseAddress else { return }
        let cap = min(count, quantizeSliceSamples)
        var upScale: Float = 32_768.0
        var lo: Float = -32_768.0
        var hi: Float = 32_767.0
        try withUnsafeTemporaryAllocation(of: Float.self, capacity: cap) { scaled in
            try withUnsafeTemporaryAllocation(of: Int16.self, capacity: cap) { pcm in
                let scaledPtr = scaled.baseAddress!
                let pcmPtr = pcm.baseAddress!
                var offset = 0
                while offset < count {
                    let n = min(cap, count - offset)
                    vDSP_vsmul(src + offset, 1, &upScale, scaledPtr, 1, vDSP_Length(n))
                    vDSP_vclip(scaledPtr, 1, &lo, &hi, scaledPtr, 1, vDSP_Length(n))
                    vDSP_vfixr16(scaledPtr, 1, pcmPtr, 1, vDSP_Length(n))
                    try emitPCM16(UnsafeBufferPointer(start: pcmPtr, count: n))
                    offset += n
                }
            }
        }
    }

    // MARK: - Fast-Path 16 kHz Mono File Loader

    /// Loads any `AVAudioFile`-readable recording into 16 kHz mono float32 samples.
    /// When the file is already at 16 kHz, reads through a bounded scratch buffer straight into a
    /// single `[Float]` array (downmixing multi-channel buffers in place), bypassing `AVAudioConverter`
    /// and avoiding any full-file duplicate `AVAudioPCMBuffer` allocation. Non-16 kHz files stream
    /// chunks through `StreamingAudioResampler`.
    static func loadMono16kHz(from url: URL) throws -> [Float] {
        try loadMono16kHzWithReport(from: url).samples
    }

    static func loadMono16kHzWithReport(from url: URL) throws -> AudioLoadReport {
        let file = try AVAudioFile(forReading: url, commonFormat: .pcmFormatFloat32, interleaved: false)
        let totalSourceFrames = file.length
        let sourceFormat = file.processingFormat
        let sourceRate = sourceFormat.sampleRate
        let sourceChannels = Int(sourceFormat.channelCount)
        guard sourceRate.isFinite,
              (minSupportedSampleRate...maxSupportedSampleRate).contains(sourceRate),
              sourceChannels >= 1,
              sourceChannels <= Int(maxSupportedChannels) else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        guard totalSourceFrames > 0 else {
            return AudioLoadReport(
                samples: [],
                usedFastPath: sourceRate == targetSampleRate,
                scratchBufferFrames: 0,
                sourceSampleRate: sourceRate,
                sourceChannels: sourceChannels
            )
        }

        let scratchFrames = AVAudioFrameCount(min(Int64(fileReadScratchFrames), totalSourceFrames))
        guard let scratch = AVAudioPCMBuffer(pcmFormat: sourceFormat, frameCapacity: scratchFrames),
              let channels = scratch.floatChannelData else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        let resampler: StreamingAudioResampler? = if sourceRate == targetSampleRate {
            nil
        } else {
            try StreamingAudioResampler(
                inputSampleRate: sourceRate,
                outputSampleRate: targetSampleRate,
                inputChannels: 1,
                maxInputChunkFrames: min(scratchFrames, defaultChunkFrames)
            )
        }

        var samples: [Float] = []
        let estimated = ceil(Double(totalSourceFrames) * (targetSampleRate / sourceRate))
        if estimated.isFinite, estimated > 0, estimated < 32_000_000 {
            samples.reserveCapacity(Int(estimated) + 256)
        }

        let isPacketized = file.fileFormat.streamDescription.pointee.mFormatID != kAudioFormatLinearPCM
        var readAny = false
        while true {
            let posBeforeRead = file.framePosition
            scratch.frameLength = 0
            do {
                try file.read(into: scratch)
            } catch {
                if isEndOfFileError(error) {
                    break
                }
                // Packetized codecs (AAC .m4a, IMA4/Opus .caf, MP3) report an estimated `file.length`
                // that can exceed decodable frames by encoder priming/padding and throw on the tail read.
                if isPacketized, readAny, totalSourceFrames - posBeforeRead <= Int64(fileReadScratchFrames) {
                    break
                }
                throw error
            }
            let readCount = Int(scratch.frameLength)
            if readCount == 0 { break }
            readAny = true

            let ch0 = channels[0]
            if sourceChannels > 1 {
                for c in 1..<sourceChannels {
                    vDSP_vadd(ch0, 1, channels[c], 1, ch0, 1, vDSP_Length(readCount))
                }
                var invChannels = 1.0 / Float(sourceChannels)
                vDSP_vsmul(ch0, 1, &invChannels, ch0, 1, vDSP_Length(readCount))
            }

            let monoSlice = UnsafeBufferPointer(start: ch0, count: readCount)
            if let resampler {
                try resampler.append(floats: monoSlice) { converted in
                    samples.append(contentsOf: converted)
                }
            } else {
                samples.append(contentsOf: monoSlice)
            }
        }

        if let resampler {
            try resampler.flushFloats { tail in
                samples.append(contentsOf: tail)
            }
        }

        return AudioLoadReport(
            samples: samples,
            usedFastPath: resampler == nil,
            scratchBufferFrames: max(Int(scratchFrames), resampler?.maxScratchBufferFrames ?? 0),
            sourceSampleRate: sourceRate,
            sourceChannels: sourceChannels
        )
    }

    private static func isEndOfFileError(_ error: Error) -> Bool {
        let ns = error as NSError
        return ns.domain == NSOSStatusErrorDomain && ns.code == Int(kAudioFileEndOfFileError)
    }
}

/// 16-bit mono PCM chunks from `KeyboardWebCapture`, incrementally resampled to 16 kHz mono and
/// written as a canonical 44-byte RIFF/WAVE 16-bit PCM file on a serial background queue so
/// post-stop transcription never allocates a full-file 48 kHz float conversion buffer.
nonisolated final class KeyboardPCMFile: @unchecked Sendable {
    static let targetSampleRate: Double = StreamingAudioResampler.targetSampleRate
    static let wavHeaderBytes = 44
    /// Maximum even PCM16 `data` payload that fits in a 32-bit RIFF chunk (`36 + dataBytes <= UInt32.max`).
    static let maxDataBytes = Int64(UInt32.max - 36) & ~1
    private static let writerQueue = DispatchQueue(label: "anomaly.hex.keyboard.pcm-writer", qos: .userInitiated)

    let url: URL
    let inputSampleRate: Double
    let outputSampleRate: Double
    let persistentScratchBytes: Int

    private let outputRateHz: UInt32
    private let resampler: StreamingAudioResampler
    private var fd: Int32
    private var isClosed = false
    private var writtenBytes: Int64 = 0
    private var frames: AVAudioFramePosition = 0
    private var failure: Error?

    init(
        url: URL,
        inputSampleRate: Double,
        outputSampleRate: Double = KeyboardPCMFile.targetSampleRate
    ) throws {
        guard outputSampleRate.isFinite else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        let roundedOutputRate = outputSampleRate.rounded()
        guard (StreamingAudioResampler.minSupportedSampleRate...StreamingAudioResampler.maxSupportedSampleRate)
            .contains(roundedOutputRate) else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        let rateHz = UInt32(roundedOutputRate)
        let exactOutputRate = Double(rateHz)
        let createdResampler = try StreamingAudioResampler(
            inputSampleRate: inputSampleRate,
            outputSampleRate: exactOutputRate,
            inputChannels: 1
        )

        let opened = url.path.withCString { cPath in
            Darwin.open(cPath, O_WRONLY | O_CREAT | O_TRUNC, mode_t(S_IRUSR | S_IWUSR))
        }
        guard opened >= 0 else {
            throw Self.posixError(errno)
        }
        do {
            try Self.writeWAVHeader(fd: opened, sampleRate: rateHz, dataBytes: 0, atOffset: nil)
        } catch {
            _ = Darwin.close(opened)
            try? FileManager.default.removeItem(at: url)
            throw error
        }

        self.url = url
        self.inputSampleRate = inputSampleRate
        self.outputSampleRate = exactOutputRate
        self.outputRateHz = rateHz
        self.resampler = createdResampler
        self.fd = opened
        self.persistentScratchBytes = createdResampler.persistentScratchBytes
    }

    deinit {
        if fd >= 0 {
            _ = Darwin.close(fd)
            fd = -1
        }
    }

    func append(_ data: Data) {
        guard !data.isEmpty else { return }
        Self.writerQueue.async { [self] in
            guard !isClosed, failure == nil, fd >= 0 else { return }
            do {
                try resampler.append(pcm16: data) { converted in
                    try self.writeSamplesLocked(converted)
                }
            } catch {
                self.failure = error
            }
        }
    }

    /// Flushes the resampler's FIR tail, updates the 44-byte RIFF/WAVE header, closes the file
    /// descriptor, and throws if any write or header update failed. Idempotent across repeat calls.
    @discardableResult
    func finish() throws -> AVAudioFramePosition {
        try Self.writerQueue.sync {
            if isClosed {
                if let failure { throw failure }
                return frames
            }
            isClosed = true
            defer {
                if fd >= 0 {
                    if Darwin.close(fd) != 0, failure == nil {
                        failure = Self.posixError(errno)
                    }
                    fd = -1
                }
            }
            if failure == nil {
                do {
                    try resampler.flushPCM16 { tail in
                        try self.writeSamplesLocked(tail)
                    }
                    try Self.writeWAVHeader(
                        fd: fd,
                        sampleRate: outputRateHz,
                        dataBytes: UInt32(writtenBytes),
                        atOffset: 0
                    )
                } catch {
                    failure = error
                }
            } else {
                resampler.reset()
            }
            if let failure { throw failure }
            return frames
        }
    }

    @discardableResult
    func close() -> AVAudioFramePosition {
        (try? finish()) ?? Self.writerQueue.sync { frames }
    }

    /// Aborts writing and closes the file descriptor without flushing the FIR tail. Idempotent.
    func cancel() {
        Self.writerQueue.sync {
            guard !isClosed else { return }
            isClosed = true
            resampler.reset()
            if fd >= 0 {
                _ = Darwin.close(fd)
                fd = -1
            }
        }
    }

    private func writeSamplesLocked(_ samples: UnsafeBufferPointer<Int16>) throws {
        guard samples.count > 0, let srcBase = samples.baseAddress else { return }
        let byteCount = Int64(samples.count) * Int64(MemoryLayout<Int16>.size)
        guard writtenBytes + byteCount <= Self.maxDataBytes else {
            throw StreamingAudioResamplerError.wavSizeOverflow
        }
        #if _endian(big)
        var littleEndianSamples = samples.map(\.littleEndian)
        try littleEndianSamples.withUnsafeBytes { raw in
            try Self.writeAll(fd: fd, base: raw.baseAddress!, count: raw.count)
        }
        #else
        try Self.writeAll(fd: fd, base: UnsafeRawPointer(srcBase), count: Int(byteCount))
        #endif
        writtenBytes += byteCount
        frames += AVAudioFramePosition(samples.count)
    }

    private static func writeWAVHeader(
        fd: Int32,
        sampleRate: UInt32,
        dataBytes: UInt32,
        atOffset: off_t?
    ) throws {
        try withUnsafeTemporaryAllocation(of: UInt8.self, capacity: wavHeaderBytes) { buf in
            let p = UnsafeMutableRawPointer(buf.baseAddress!)
            p.storeBytes(of: UInt32(0x4646_4952).littleEndian, toByteOffset: 0, as: UInt32.self)  // "RIFF"
            p.storeBytes(of: (UInt32(36) &+ dataBytes).littleEndian, toByteOffset: 4, as: UInt32.self)
            p.storeBytes(of: UInt32(0x4556_4157).littleEndian, toByteOffset: 8, as: UInt32.self)  // "WAVE"
            p.storeBytes(of: UInt32(0x2074_6D66).littleEndian, toByteOffset: 12, as: UInt32.self) // "fmt "
            p.storeBytes(of: UInt32(16).littleEndian, toByteOffset: 16, as: UInt32.self)
            p.storeBytes(of: UInt16(1).littleEndian, toByteOffset: 20, as: UInt16.self)           // PCM
            p.storeBytes(of: UInt16(1).littleEndian, toByteOffset: 22, as: UInt16.self)           // mono
            p.storeBytes(of: sampleRate.littleEndian, toByteOffset: 24, as: UInt32.self)
            p.storeBytes(of: (sampleRate &* 2).littleEndian, toByteOffset: 28, as: UInt32.self)   // byteRate
            p.storeBytes(of: UInt16(2).littleEndian, toByteOffset: 32, as: UInt16.self)           // blockAlign
            p.storeBytes(of: UInt16(16).littleEndian, toByteOffset: 34, as: UInt16.self)          // bitsPerSample
            p.storeBytes(of: UInt32(0x6174_6164).littleEndian, toByteOffset: 36, as: UInt32.self) // "data"
            p.storeBytes(of: dataBytes.littleEndian, toByteOffset: 40, as: UInt32.self)
            if let atOffset {
                try pwriteAll(fd: fd, base: UnsafeRawPointer(p), count: wavHeaderBytes, offset: atOffset)
            } else {
                try writeAll(fd: fd, base: UnsafeRawPointer(p), count: wavHeaderBytes)
            }
        }
    }

    private static func writeAll(fd: Int32, base: UnsafeRawPointer, count: Int) throws {
        var offset = 0
        while offset < count {
            let written = Darwin.write(fd, base.advanced(by: offset), count - offset)
            if written > 0 {
                offset += written
            } else if written < 0 && errno == EINTR {
                continue
            } else {
                throw posixError(written < 0 ? errno : EIO)
            }
        }
    }

    private static func pwriteAll(
        fd: Int32,
        base: UnsafeRawPointer,
        count: Int,
        offset baseOffset: off_t
    ) throws {
        var done = 0
        while done < count {
            let written = Darwin.pwrite(fd, base.advanced(by: done), count - done, baseOffset + off_t(done))
            if written > 0 {
                done += written
            } else if written < 0 && errno == EINTR {
                continue
            } else {
                throw posixError(written < 0 ? errno : EIO)
            }
        }
    }

    private static func posixError(_ code: Int32) -> NSError {
        NSError(domain: NSPOSIXErrorDomain, code: Int(code))
    }
}