import Accelerate
import AVFAudio
import Foundation

nonisolated enum StreamingAudioResamplerError: Error, LocalizedError, Equatable {
    case invalidFormat
    case converterUnavailable
    case conversionFailed

    var errorDescription: String? {
        switch self {
        case .invalidFormat:
            "Unsupported audio format."
        case .converterUnavailable:
            "Couldn't create audio resampler."
        case .conversionFailed:
            "Audio resampling failed."
        }
    }
}

/// Diagnostics returned by `StreamingAudioResampler.loadMono16kHzWithReport(from:)`.
nonisolated struct AudioLoadReport: Sendable {
    let samples: [Float]
    /// True when the input file was already 16 kHz mono and bypassed `AVAudioConverter`
    /// without allocating a full-file intermediate `AVAudioPCMBuffer`.
    let usedFastPath: Bool
    /// Frame capacity of the largest temporary read/convert scratch `AVAudioPCMBuffer` allocated.
    let scratchBufferFrames: Int
    let sourceSampleRate: Double
    let sourceChannels: Int
}

/// Incremental, stateful audio downsampler (e.g. 48 kHz or 44.1 kHz → 16 kHz mono) backed by a
/// single `AVAudioConverter` and fixed-capacity scratch buffers so live capture converts chunks
/// in O(1) memory without post-stop full-file resample spikes.
nonisolated final class StreamingAudioResampler {
    static let targetSampleRate: Double = 16_000
    static let defaultChunkFrames: AVAudioFrameCount = 4_096
    static let fileReadScratchFrames: AVAudioFrameCount = 16_384

    let inputSampleRate: Double
    let outputSampleRate: Double
    let inputChannels: AVAudioChannelCount
    let maxInputChunkFrames: AVAudioFrameCount

    var isPassthrough: Bool {
        inputSampleRate == outputSampleRate && inputChannels == 1
    }

    /// Total persistent scratch bytes held by this resampler across the entire recording.
    var persistentScratchBytes: Int {
        guard let inputBuffer, let outputBuffer else { return 0 }
        let inBytes = Int(inputBuffer.frameCapacity) * Int(inputChannels) * MemoryLayout<Float>.size
        let outBytes = Int(outputBuffer.frameCapacity) * MemoryLayout<Float>.size
        let pcmBytes = pcm16Scratch.capacity * MemoryLayout<Int16>.size
        let scaleBytes = floatScaleScratch.capacity * MemoryLayout<Float>.size
        return inBytes + outBytes + pcmBytes + scaleBytes
    }

    private let converter: AVAudioConverter?
    private let inputBuffer: AVAudioPCMBuffer?
    private let outputBuffer: AVAudioPCMBuffer?
    private var floatScaleScratch: [Float] = []
    private var pcm16Scratch: [Int16] = []
    private var hasFedFrames = false

    init(
        inputSampleRate: Double,
        outputSampleRate: Double = StreamingAudioResampler.targetSampleRate,
        inputChannels: AVAudioChannelCount = 1,
        maxInputChunkFrames: AVAudioFrameCount = StreamingAudioResampler.defaultChunkFrames
    ) throws {
        guard inputSampleRate > 0, outputSampleRate > 0, inputChannels >= 1, inputChannels <= 2, maxInputChunkFrames > 0 else {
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
            return
        }

        guard let inputFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: inputSampleRate,
            channels: inputChannels,
            interleaved: false
        ), let outputFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: outputSampleRate,
            channels: 1,
            interleaved: false
        ) else {
            throw StreamingAudioResamplerError.invalidFormat
        }
        guard let created = AVAudioConverter(from: inputFormat, to: outputFormat) else {
            throw StreamingAudioResamplerError.converterUnavailable
        }
        Self.configureConverter(created)

        let ratio = outputSampleRate / inputSampleRate
        let outCap = max(
            AVAudioFrameCount(256),
            AVAudioFrameCount(ceil(Double(maxInputChunkFrames) * ratio)) + 256
        )
        guard let inBuf = AVAudioPCMBuffer(pcmFormat: inputFormat, frameCapacity: maxInputChunkFrames),
              let outBuf = AVAudioPCMBuffer(pcmFormat: outputFormat, frameCapacity: outCap) else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        converter = created
        inputBuffer = inBuf
        outputBuffer = outBuf
        let scratchCount = Int(outCap)
        floatScaleScratch = [Float](repeating: 0, count: scratchCount)
        pcm16Scratch = [Int16](repeating: 0, count: scratchCount)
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
        guard let inputBuffer, let inChannels = inputBuffer.floatChannelData else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        let chunkCap = Int(maxInputChunkFrames)
        var frameOffset = 0
        while frameOffset < totalFrames {
            let sliceFrames = min(chunkCap, totalFrames - frameOffset)
            if channels == 1 {
                memcpy(inChannels[0], srcBase + frameOffset, sliceFrames * MemoryLayout<Float>.size)
            } else {
                for c in 0..<channels {
                    let src = srcBase + frameOffset * channels + c
                    let dst = inChannels[c]
                    for f in 0..<sliceFrames {
                        dst[f] = src[f * channels]
                    }
                }
            }
            inputBuffer.frameLength = AVAudioFrameCount(sliceFrames)
            hasFedFrames = true
            try drainLoadedInput(emitFloats: emitFloats)
            frameOffset += sliceFrames
        }
    }

    func flushFloats(emitFloats: (UnsafeBufferPointer<Float>) throws -> Void) throws {
        guard !isPassthrough, hasFedFrames, let converter, let outputBuffer else { return }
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
        let sampleCount = data.count / MemoryLayout<Int16>.size
        guard sampleCount > 0 else { return }
        // Copy unaligned Data bytes only if the pointer isn't 2-byte aligned.
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            if Int(bitPattern: base).isMultiple(of: MemoryLayout<Int16>.alignment) {
                let typed = UnsafeBufferPointer(
                    start: base.assumingMemoryBound(to: Int16.self),
                    count: sampleCount
                )
                try append(pcm16: typed, emitPCM16: emitPCM16)
            } else {
                var aligned = [Int16](repeating: 0, count: sampleCount)
                aligned.withUnsafeMutableBytes { dst in
                    memcpy(dst.baseAddress!, base, sampleCount * MemoryLayout<Int16>.size)
                }
                try aligned.withUnsafeBufferPointer { typed in
                    try append(pcm16: typed, emitPCM16: emitPCM16)
                }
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
        guard let inputBuffer, let inChannels = inputBuffer.floatChannelData else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        let chunkCap = Int(maxInputChunkFrames)
        var invScale: Float = 1.0 / 32_768.0
        var frameOffset = 0
        while frameOffset < totalFrames {
            let sliceFrames = min(chunkCap, totalFrames - frameOffset)
            for c in 0..<channels {
                vDSP_vflt16(
                    srcBase + frameOffset * channels + c,
                    vDSP_Stride(channels),
                    inChannels[c],
                    1,
                    vDSP_Length(sliceFrames)
                )
                vDSP_vsmul(
                    inChannels[c],
                    1,
                    &invScale,
                    inChannels[c],
                    1,
                    vDSP_Length(sliceFrames)
                )
            }
            inputBuffer.frameLength = AVAudioFrameCount(sliceFrames)
            hasFedFrames = true
            try drainLoadedInput { floats in
                try self.quantizeToPCM16(floats, emitPCM16: emitPCM16)
            }
            frameOffset += sliceFrames
        }
    }

    func flushPCM16(emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void) throws {
        try flushFloats { floats in
            try self.quantizeToPCM16(floats, emitPCM16: emitPCM16)
        }
    }

    func reset() {
        converter?.reset()
        hasFedFrames = false
    }

    // MARK: - Internal Conversion Helpers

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

    private func quantizeToPCM16(
        _ floats: UnsafeBufferPointer<Float>,
        emitPCM16: (UnsafeBufferPointer<Int16>) throws -> Void
    ) throws {
        let count = floats.count
        guard count > 0, let src = floats.baseAddress else { return }
        if count > pcm16Scratch.count {
            floatScaleScratch = [Float](repeating: 0, count: count)
            pcm16Scratch = [Int16](repeating: 0, count: count)
        }
        var upScale: Float = 32_768.0
        var lo: Float = -32_768.0
        var hi: Float = 32_767.0
        floatScaleScratch.withUnsafeMutableBufferPointer { scaled in
            let scaledPtr = scaled.baseAddress!
            vDSP_vsmul(src, 1, &upScale, scaledPtr, 1, vDSP_Length(count))
            vDSP_vclip(scaledPtr, 1, &lo, &hi, scaledPtr, 1, vDSP_Length(count))
            pcm16Scratch.withUnsafeMutableBufferPointer { pcm in
                vDSP_vfixr16(scaledPtr, 1, pcm.baseAddress!, 1, vDSP_Length(count))
            }
        }
        try pcm16Scratch.withUnsafeBufferPointer { pcm in
            try emitPCM16(UnsafeBufferPointer(start: pcm.baseAddress, count: count))
        }
    }

    // MARK: - Fast-Path 16 kHz Mono File Loader

    /// Loads any `AVAudioFile`-readable recording into 16 kHz mono float32 samples.
    /// When the file is already 16 kHz mono, reads through a 64 KB fixed scratch buffer straight
    /// into a single `[Float]` array, bypassing `AVAudioConverter` and avoiding any full-file
    /// duplicate `AVAudioPCMBuffer` allocation. Non-16 kHz or multi-channel files fall back to
    /// chunked anti-aliased `AVAudioConverter` resampling.
    static func loadMono16kHz(from url: URL) throws -> [Float] {
        try loadMono16kHzWithReport(from: url).samples
    }

    static func loadMono16kHzWithReport(from url: URL) throws -> AudioLoadReport {
        let file = try AVAudioFile(forReading: url)
        let totalSourceFrames = file.length
        let sourceFormat = file.processingFormat
        let sourceRate = sourceFormat.sampleRate
        let sourceChannels = Int(sourceFormat.channelCount)
        guard totalSourceFrames > 0 else {
            let already16kMono = sourceRate == targetSampleRate && sourceChannels == 1
            return AudioLoadReport(
                samples: [],
                usedFastPath: already16kMono,
                scratchBufferFrames: 0,
                sourceSampleRate: sourceRate,
                sourceChannels: sourceChannels
            )
        }

        let chunkCap = fileReadScratchFrames

        if sourceRate == targetSampleRate,
           sourceFormat.channelCount == 1,
           sourceFormat.commonFormat == .pcmFormatFloat32,
           !sourceFormat.isInterleaved {
            let scratchFrames = AVAudioFrameCount(min(Int64(chunkCap), totalSourceFrames))
            guard let scratch = AVAudioPCMBuffer(pcmFormat: sourceFormat, frameCapacity: scratchFrames),
                  let channel = scratch.floatChannelData?[0] else {
                throw StreamingAudioResamplerError.invalidFormat
            }
            let expected = Int(min(totalSourceFrames, 32_000_000))
            var samples: [Float] = []
            samples.reserveCapacity(expected + 1_024)
            while file.framePosition < totalSourceFrames {
                let remaining = totalSourceFrames - file.framePosition
                let toRead = AVAudioFrameCount(min(Int64(scratchFrames), remaining))
                scratch.frameLength = 0
                try file.read(into: scratch, frameCount: toRead)
                let readCount = Int(scratch.frameLength)
                if readCount == 0 { break }
                samples.append(contentsOf: UnsafeBufferPointer(start: channel, count: readCount))
            }
            return AudioLoadReport(
                samples: samples,
                usedFastPath: true,
                scratchBufferFrames: Int(scratchFrames),
                sourceSampleRate: sourceRate,
                sourceChannels: sourceChannels
            )
        }

        guard let targetFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: targetSampleRate,
            channels: 1,
            interleaved: false
        ), let converter = AVAudioConverter(from: sourceFormat, to: targetFormat) else {
            throw StreamingAudioResamplerError.converterUnavailable
        }
        configureConverter(converter)

        let inputChunkFrames = AVAudioFrameCount(min(Int64(chunkCap), totalSourceFrames))
        let ratio = targetSampleRate / max(sourceRate, 1)
        let outputChunkFrames = max(
            AVAudioFrameCount(4_096),
            AVAudioFrameCount(ceil(Double(inputChunkFrames) * ratio)) + 256
        )
        guard let inputBuffer = AVAudioPCMBuffer(pcmFormat: sourceFormat, frameCapacity: inputChunkFrames),
              let outputBuffer = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: outputChunkFrames) else {
            throw StreamingAudioResamplerError.invalidFormat
        }

        var samples: [Float] = []
        let estimated = Int(ceil(Double(totalSourceFrames) * ratio))
        if estimated > 0, estimated < 32_000_000 {
            samples.reserveCapacity(estimated + 1_024)
        }

        var reachedEOF = false
        var readError: Error?
        while true {
            outputBuffer.frameLength = 0
            var convertError: NSError?
            let status = converter.convert(to: outputBuffer, error: &convertError) { _, outStatus in
                if reachedEOF {
                    outStatus.pointee = .endOfStream
                    return nil
                }
                let remaining = totalSourceFrames - file.framePosition
                if remaining <= 0 {
                    reachedEOF = true
                    outStatus.pointee = .endOfStream
                    return nil
                }
                do {
                    inputBuffer.frameLength = 0
                    let toRead = AVAudioFrameCount(min(Int64(inputChunkFrames), remaining))
                    try file.read(into: inputBuffer, frameCount: toRead)
                    if inputBuffer.frameLength == 0 {
                        reachedEOF = true
                        outStatus.pointee = .endOfStream
                        return nil
                    }
                    outStatus.pointee = .haveData
                    return inputBuffer
                } catch {
                    readError = error
                    reachedEOF = true
                    outStatus.pointee = .endOfStream
                    return nil
                }
            }
            if let readError { throw readError }
            if let convertError { throw convertError }
            if status == .error {
                throw StreamingAudioResamplerError.conversionFailed
            }

            let produced = Int(outputBuffer.frameLength)
            if produced > 0, let channel = outputBuffer.floatChannelData?[0] {
                samples.append(contentsOf: UnsafeBufferPointer(start: channel, count: produced))
            }
            if status == .endOfStream || (status == .inputRanDry && reachedEOF) {
                break
            }
        }

        return AudioLoadReport(
            samples: samples,
            usedFastPath: false,
            scratchBufferFrames: Int(max(inputChunkFrames, outputChunkFrames)),
            sourceSampleRate: sourceRate,
            sourceChannels: sourceChannels
        )
    }
}

/// 16-bit mono PCM chunks from `KeyboardWebCapture`, incrementally resampled to 16 kHz mono and
/// written as a 16-bit PCM WAV file on a serial background queue so post-stop transcription never
/// allocates a full-file 48 kHz float conversion buffer.
nonisolated final class KeyboardPCMFile: @unchecked Sendable {
    static let targetSampleRate: Double = StreamingAudioResampler.targetSampleRate
    private static let writerQueue = DispatchQueue(label: "anomaly.hex.keyboard.pcm-writer", qos: .userInitiated)
    private static let writeScratchCapacity: AVAudioFrameCount = 4_096

    let url: URL
    let inputSampleRate: Double
    let outputSampleRate: Double

    private var file: AVAudioFile?
    private let resampler: StreamingAudioResampler
    private let writeBuffer: AVAudioPCMBuffer
    private var frames: AVAudioFramePosition = 0

    init(
        url: URL,
        inputSampleRate: Double,
        outputSampleRate: Double = KeyboardPCMFile.targetSampleRate
    ) throws {
        self.url = url
        self.inputSampleRate = inputSampleRate
        self.outputSampleRate = outputSampleRate
        guard let format = AVAudioFormat(
            commonFormat: .pcmFormatInt16,
            sampleRate: outputSampleRate,
            channels: 1,
            interleaved: true
        ), let scratch = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: Self.writeScratchCapacity) else {
            throw CocoaError(.featureUnsupported)
        }
        resampler = try StreamingAudioResampler(
            inputSampleRate: inputSampleRate,
            outputSampleRate: outputSampleRate,
            inputChannels: 1
        )
        writeBuffer = scratch
        file = try AVAudioFile(
            forWriting: url,
            settings: format.settings,
            commonFormat: .pcmFormatInt16,
            interleaved: true
        )
    }

    var persistentScratchBytes: Int {
        resampler.persistentScratchBytes + Int(writeBuffer.frameCapacity) * MemoryLayout<Int16>.size
    }

    func append(_ data: Data) {
        guard data.count >= MemoryLayout<Int16>.size else { return }
        Self.writerQueue.async { [self] in
            guard let file else { return }
            try? resampler.append(pcm16: data) { converted in
                try self.writePCM16(converted, to: file)
            }
        }
    }

    func close() -> AVAudioFramePosition {
        Self.writerQueue.sync {
            if let activeFile = file {
                try? resampler.flushPCM16 { tail in
                    try self.writePCM16(tail, to: activeFile)
                }
            }
            file = nil
            return frames
        }
    }

    private func writePCM16(_ samples: UnsafeBufferPointer<Int16>, to file: AVAudioFile) throws {
        guard samples.count > 0, let srcBase = samples.baseAddress,
              let dstBase = writeBuffer.int16ChannelData?[0] else { return }
        let cap = Int(writeBuffer.frameCapacity)
        var offset = 0
        while offset < samples.count {
            let chunk = min(cap, samples.count - offset)
            memcpy(dstBase, srcBase + offset, chunk * MemoryLayout<Int16>.size)
            writeBuffer.frameLength = AVAudioFrameCount(chunk)
            try file.write(from: writeBuffer)
            frames += AVAudioFramePosition(chunk)
            offset += chunk
        }
    }
}