import AVFAudio
import Darwin
import FluidAudio
import XCTest
@testable import HEX

final class StreamingAudioResamplerTests: XCTestCase {
    private var tempDirectory: URL!

    override func setUpWithError() throws {
        try super.setUpWithError()
        tempDirectory = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-streaming-resample-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDirectory, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        if let tempDirectory {
            try? FileManager.default.removeItem(at: tempDirectory)
        }
        tempDirectory = nil
        try super.tearDownWithError()
    }

    // MARK: - 48 kHz & 44.1 kHz Streaming Accuracy

    func testStreaming48kTo16kPreservesSpeechFrequenciesEnergyAndBoundaryContinuity() throws {
        let inputRate = 48_000.0
        let outputRate = 16_000.0
        let duration = 3.0
        let inputCount = Int(inputRate * duration) // 144,000 samples

        // Multi-tone speech-band signal: 440 Hz + 1,000 Hz + 3,200 Hz.
        let components: [(freq: Double, amp: Double)] = [
            (440.0, 0.45),
            (1_000.0, 0.30),
            (3_200.0, 0.20),
        ]
        let input = Self.makeMultiSine(sampleRate: inputRate, count: inputCount, components: components)

        // Pass A: realistic 4,096-frame WebKit capture chunks.
        let webChunksOut = try Self.streamFloats(
            input,
            inputRate: inputRate,
            outputRate: outputRate,
            chunkSize: 4_096
        )
        // Pass B: irregular prime-sized 373-frame chunks to stress chunk-boundary statefulness.
        let primeChunksOut = try Self.streamFloats(
            input,
            inputRate: inputRate,
            outputRate: outputRate,
            chunkSize: 373
        )
        // Reference: FluidAudio's whole-array AudioConverter (.balanced).
        let referenceOut = try AudioConverter(resamplerQuality: .balanced).resample(input, from: inputRate)

        let expectedCount = Int(outputRate * duration) // 48,000 samples
        XCTAssertEqual(webChunksOut.count, expectedCount, accuracy: 2)
        XCTAssertEqual(primeChunksOut.count, webChunksOut.count)

        // Chunk size invariance proves zero phase resets, drops, or clicks across boundaries.
        let maxChunkDelta = zip(webChunksOut, primeChunksOut).map { abs($0 - $1) }.max() ?? 1
        XCTAssertLessThan(maxChunkDelta, 1e-4, "Irregular 373-frame chunks must match 4,096-frame chunks")

        let overlap = min(webChunksOut.count, referenceOut.count)
        let maxRefDelta = zip(webChunksOut.prefix(overlap), referenceOut.prefix(overlap))
            .map { abs($0 - $1) }
            .max() ?? 1
        XCTAssertLessThan(maxRefDelta, 1e-3, "Streaming conversion must match FluidAudio's single-shot converter")

        // Interior RMS energy & tone amplitude preservation (excluding 64-sample FIR filter edges).
        let margin = 64
        let interior = Array(webChunksOut[margin..<(webChunksOut.count - margin)])
        let expectedRMS = sqrt(components.reduce(0.0) { $0 + ($1.amp * $1.amp) / 2.0 })
        let actualRMS = Self.rms(interior)
        XCTAssertEqual(actualRMS, expectedRMS, accuracy: expectedRMS * 0.015)

        for (freq, amp) in components {
            let measuredAmp = Self.toneAmplitude(interior, frequency: freq, sampleRate: outputRate)
            XCTAssertEqual(measuredAmp, amp, accuracy: amp * 0.02, "Tone at \(freq) Hz should preserve amplitude")
        }

        // Max sample-to-sample step bounded by analytical derivative sum * Ts + tiny margin (zero clicks).
        let maxTheoreticalSlope = components.reduce(0.0) { $0 + 2.0 * .pi * $1.freq * $1.amp } / outputRate
        var maxObservedStep = 0.0
        for i in (margin + 1)..<(webChunksOut.count - margin) {
            maxObservedStep = max(maxObservedStep, Double(abs(webChunksOut[i] - webChunksOut[i - 1])))
        }
        XCTAssertLessThan(maxObservedStep, maxTheoreticalSlope * 1.15, "Unexpected discontinuity/click in output")
    }

    func testStreaming48kTo16kAntiAliasesAboveNyquist() throws {
        let inputRate = 48_000.0
        let outputRate = 16_000.0
        let inputCount = 48_000 // 1.0 s
        // 12 kHz is above 16 kHz's 8 kHz Nyquist; naive 3:1 decimation aliases it to 4 kHz at 0 dB.
        let highTone = Self.makeMultiSine(sampleRate: inputRate, count: inputCount, components: [(12_000.0, 0.8)])
        let out = try Self.streamFloats(highTone, inputRate: inputRate, outputRate: outputRate, chunkSize: 1_024)

        XCTAssertEqual(out.count, 16_000, accuracy: 2)
        let interior = Array(out[64..<(out.count - 64)])
        XCTAssertLessThan(Self.rms(interior), 1e-3, "Anti-aliasing filter must suppress 12 kHz tone above Nyquist")
    }

    func testStreaming44_1kTo16kFractionalRatioPreservesFrequencyEnergyAndCount() throws {
        let inputRate = 44_100.0
        let outputRate = 16_000.0
        let duration = 2.0
        let inputCount = Int(inputRate * duration) // 88,200 samples
        let components: [(freq: Double, amp: Double)] = [
            (440.0, 0.50),
            (1_500.0, 0.30),
        ]
        let input = Self.makeMultiSine(sampleRate: inputRate, count: inputCount, components: components)

        let out = try Self.streamFloats(input, inputRate: inputRate, outputRate: outputRate, chunkSize: 1_024)
        let expectedCount = Int((Double(inputCount) * outputRate / inputRate).rounded()) // 32,000
        XCTAssertEqual(out.count, expectedCount, accuracy: 2)

        let interior = Array(out[64..<(out.count - 64)])
        let expectedRMS = sqrt(components.reduce(0.0) { $0 + ($1.amp * $1.amp) / 2.0 })
        XCTAssertEqual(Self.rms(interior), expectedRMS, accuracy: expectedRMS * 0.015)

        for (freq, amp) in components {
            let measuredAmp = Self.toneAmplitude(interior, frequency: freq, sampleRate: outputRate)
            XCTAssertEqual(measuredAmp, amp, accuracy: amp * 0.02, "44.1->16 kHz tone at \(freq) Hz preserved")
        }
    }

    // MARK: - Flush on Short & 60 s Buffers + KeyboardPCMFile WAV Output

    func testFlushBehaviorOnShortAnd60SecondBuffersViaKeyboardPCMFile() throws {
        let inputRate = 48_000.0

        // 1. Short 50 ms tap (2,400 frames @ 48 kHz -> 800 frames @ 16 kHz): flushes cleanly and counts as too short.
        let tapURL = tempDirectory.appendingPathComponent("short-tap.wav")
        let tapFile = try KeyboardPCMFile(url: tapURL, inputSampleRate: inputRate)
        let tapChunk = Self.makePCM16Data(sampleRate: inputRate, startFrame: 0, count: 2_400, frequency: 440, amplitude: 0.5)
        tapFile.append(tapChunk)
        let tapFrames = tapFile.close()
        XCTAssertEqual(Double(tapFrames), 800, accuracy: 2)
        XCTAssertTrue(EmptyCapture.isTooShort(frames: tapFrames, sampleRate: tapFile.outputSampleRate))

        // 2. Short 350 ms utterance (16,800 frames @ 48 kHz -> 5,600 frames @ 16 kHz): flushes tail so it passes minimum duration.
        let wordURL = tempDirectory.appendingPathComponent("short-word.wav")
        let wordFile = try KeyboardPCMFile(url: wordURL, inputSampleRate: inputRate)
        for offset in stride(from: 0, to: 16_800, by: 4_096) {
            let len = min(4_096, 16_800 - offset)
            wordFile.append(Self.makePCM16Data(sampleRate: inputRate, startFrame: offset, count: len, frequency: 440, amplitude: 0.5))
        }
        let wordFrames = wordFile.close()
        XCTAssertEqual(Double(wordFrames), 5_600, accuracy: 2)
        XCTAssertFalse(EmptyCapture.isTooShort(frames: wordFrames, sampleRate: wordFile.outputSampleRate))

        // 3. Full 60.0 s capture (2,880,000 frames @ 48 kHz in 4,096-frame WebKit chunks -> 960,000 frames @ 16 kHz).
        let longURL = tempDirectory.appendingPathComponent("sixty-seconds.wav")
        let longFile = try KeyboardPCMFile(url: longURL, inputSampleRate: inputRate)
        let total48kFrames = 60 * 48_000
        for offset in stride(from: 0, to: total48kFrames, by: 4_096) {
            let len = min(4_096, total48kFrames - offset)
            longFile.append(
                Self.makePCM16Data(
                    sampleRate: inputRate,
                    startFrame: offset,
                    count: len,
                    frequency: 500,
                    amplitude: 0.6
                )
            )
        }
        let writtenFrames = longFile.close()
        XCTAssertEqual(Double(writtenFrames), 960_000, accuracy: 4)

        let checkFile = try AVAudioFile(forReading: longURL)
        XCTAssertEqual(checkFile.fileFormat.sampleRate, 16_000, accuracy: 0.1)
        XCTAssertEqual(checkFile.fileFormat.channelCount, 1)
        XCTAssertEqual(checkFile.fileFormat.commonFormat, .pcmFormatInt16)
        XCTAssertEqual(checkFile.length, writtenFrames)

        let attrs = try FileManager.default.attributesOfItem(atPath: longURL.path)
        let fileBytes = (attrs[.size] as? NSNumber)?.intValue ?? 0
        // 60 s of 16 kHz PCM16 is ~1.92 MB (3x smaller than 5.76 MB at 48 kHz).
        XCTAssertGreaterThan(fileBytes, 1_919_000)
        XCTAssertLessThan(fileBytes, 1_930_000)

        // Verify flushed tail at the very end of the 60 s file still carries the 500 Hz signal.
        let loaded = try StreamingAudioResampler.loadMono16kHz(from: longURL)
        XCTAssertEqual(loaded.count, Int(writtenFrames))
        let tailSlice = Array(loaded[(loaded.count - 4_064)..<(loaded.count - 64)])
        let tailAmp = Self.toneAmplitude(tailSlice, frequency: 500, sampleRate: 16_000)
        XCTAssertEqual(tailAmp, 0.6, accuracy: 0.02, "Final 250 ms of 60 s recording must flush intact")
    }

    // MARK: - 16 kHz Fast-Path Bypass & Legacy Non-16 kHz Fallback

    func testFastPathBypassesDuplicateFullFileAllocationOn16kHzWAVAndFallsBackOn48kHz() throws {
        // 1. Passthrough capture when WebKit already provides 16 kHz mono Int16 chunks.
        let passthroughURL = tempDirectory.appendingPathComponent("passthrough-16k.wav")
        let passthroughFile = try KeyboardPCMFile(url: passthroughURL, inputSampleRate: 16_000)
        XCTAssertEqual(passthroughFile.persistentScratchBytes, 4_096 * MemoryLayout<Int16>.size, "16 kHz passthrough allocates no converter buffers")

        let total16kFrames = 80_000 // 5.0 s (well above the 16,384-frame read scratch cap)
        var sentSamples: [Int16] = []
        sentSamples.reserveCapacity(total16kFrames)
        for i in 0..<total16kFrames {
            let v = Int16((sin(2.0 * .pi * 440.0 * Double(i) / 16_000.0) * 16_000.0).rounded())
            sentSamples.append(v)
        }
        sentSamples.withUnsafeBytes { raw in
            let chunkBytes = 1_024 * MemoryLayout<Int16>.size
            var byteOffset = 0
            while byteOffset < raw.count {
                let end = min(byteOffset + chunkBytes, raw.count)
                passthroughFile.append(Data(raw[byteOffset..<end]))
                byteOffset = end
            }
        }
        let closedFrames = passthroughFile.close()
        XCTAssertEqual(Int(closedFrames), total16kFrames)

        // Verify exact Int16 bit-identity on 16 kHz passthrough WAV (looping across ExtAudioFileRead chunks).
        let rawReadFile = try AVAudioFile(forReading: passthroughURL, commonFormat: .pcmFormatInt16, interleaved: true)
        let verifyChunk = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: rawReadFile.processingFormat, frameCapacity: 16_384))
        var readBack: [Int16] = []
        readBack.reserveCapacity(total16kFrames)
        while rawReadFile.framePosition < rawReadFile.length {
            let remaining = AVAudioFrameCount(min(Int64(verifyChunk.frameCapacity), rawReadFile.length - rawReadFile.framePosition))
            verifyChunk.frameLength = 0
            try rawReadFile.read(into: verifyChunk, frameCount: remaining)
            let count = Int(verifyChunk.frameLength)
            if count == 0 { break }
            let ptr = try XCTUnwrap(verifyChunk.int16ChannelData?[0])
            readBack.append(contentsOf: UnsafeBufferPointer(start: ptr, count: count))
        }
        XCTAssertEqual(readBack.count, total16kFrames)
        for i in 0..<total16kFrames where readBack[i] != sentSamples[i] {
            XCTFail("Passthrough sample mismatch at \(i): got \(readBack[i]), expected \(sentSamples[i])")
            break
        }

        // 2. Fast-path Float32 loader (`StreamingAudioResampler` / `CohereNanoFrontend.loadAudio16kMono`):
        // uses <= 16,384-frame scratch buffer instead of allocating a full-file 80,000-frame AVAudioPCMBuffer.
        let report16k = try StreamingAudioResampler.loadMono16kHzWithReport(from: passthroughURL)
        XCTAssertTrue(report16k.usedFastPath)
        XCTAssertEqual(report16k.samples.count, total16kFrames)
        XCTAssertEqual(report16k.scratchBufferFrames, Int(StreamingAudioResampler.fileReadScratchFrames))
        XCTAssertLessThan(report16k.scratchBufferFrames, total16kFrames / 4, "Must not allocate a full-file PCM buffer")

        let cohereSamples = try CohereNanoFrontend.loadAudio16kMono(from: passthroughURL)
        XCTAssertEqual(cohereSamples.count, total16kFrames)

        // 3. FluidAudio disk-backed source maps `KeyboardPCMFile`'s 16 kHz PCM16 WAV in place (`PcmWavLayout`),
        // reading exact samples without writing a temporary `.raw` float conversion file.
        let (diskSource, _) = try AudioSourceFactory().makeDiskBackedSource(
            from: passthroughURL,
            targetSampleRate: 16_000
        )
        defer { diskSource.cleanup() }
        XCTAssertEqual(diskSource.sampleCount, total16kFrames)
        var probeWindow = [Float](repeating: 0, count: 1_024)
        try probeWindow.withUnsafeMutableBufferPointer { ptr in
            try diskSource.copySamples(into: ptr.baseAddress!, offset: 0, count: 1_024)
        }
        for i in 0..<1_024 {
            XCTAssertEqual(probeWindow[i], Float(sentSamples[i]) / 32_768.0, accuracy: 1e-6)
        }

        // 4. Safe fallback if a legacy 48 kHz WAV file is ever passed directly.
        let legacy48kURL = tempDirectory.appendingPathComponent("legacy-48k.wav")
        let format48k = try XCTUnwrap(AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48_000, channels: 1, interleaved: true))
        do {
            let writer = try AVAudioFile(forWriting: legacy48kURL, settings: format48k.settings, commonFormat: .pcmFormatInt16, interleaved: true)
            let frames48k: AVAudioFrameCount = 48_000 // 1.0 s
            let buf = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format48k, frameCapacity: frames48k))
            buf.frameLength = frames48k
            let dst = try XCTUnwrap(buf.int16ChannelData?[0])
            for i in 0..<Int(frames48k) {
                dst[i] = Int16((sin(2.0 * .pi * 440.0 * Double(i) / 48_000.0) * 16_000.0).rounded())
            }
            try writer.write(from: buf)
        }
        let fallbackReport = try StreamingAudioResampler.loadMono16kHzWithReport(from: legacy48kURL)
        XCTAssertFalse(fallbackReport.usedFastPath)
        XCTAssertEqual(fallbackReport.samples.count, 16_000, accuracy: 2)
        XCTAssertLessThanOrEqual(fallbackReport.scratchBufferFrames, Int(StreamingAudioResampler.fileReadScratchFrames))
        let fallbackAmp = Self.toneAmplitude(Array(fallbackReport.samples[64..<15_936]), frequency: 440, sampleRate: 16_000)
        XCTAssertEqual(fallbackAmp, 16_000.0 / 32_768.0, accuracy: 0.015)
    }

    // MARK: - Peak Memory & Scratch Buffer Bound Check

    func test60SecondStreamingCaptureStaysBoundedInScratchAndPhysicalFootprint() throws {
        let wavURL = tempDirectory.appendingPathComponent("footprint-60s.wav")
        let pcmFile = try KeyboardPCMFile(url: wavURL, inputSampleRate: 48_000)

        // Persistent scratch across the entire recording must stay under 64 KiB
        // (vs ~26.9 MB for 60 s and ~40.3 MB for 90 s in the old 48 kHz 3-buffer float resample).
        XCTAssertLessThan(pcmFile.persistentScratchBytes, 64 * 1_024)

        let reusableChunk = Self.makePCM16Data(
            sampleRate: 48_000,
            startFrame: 0,
            count: 4_096,
            frequency: 440,
            amplitude: 0.5
        )
        let baselineFootprint = Self.currentPhysicalFootprint()
        var peakDuringStream = baselineFootprint

        let totalChunks = (60 * 48_000) / 4_096 // ~60 s of 48 kHz capture
        for index in 0..<totalChunks {
            pcmFile.append(reusableChunk)
            if index.isMultiple(of: 64) {
                peakDuringStream = max(peakDuringStream, Self.currentPhysicalFootprint())
            }
        }
        let frames = pcmFile.close()
        peakDuringStream = max(peakDuringStream, Self.currentPhysicalFootprint())
        XCTAssertGreaterThan(frames, 950_000)

        // Post-stop FluidAudio disk-backed window read (how KeyboardParakeet reads >15 s clips):
        // maps the 16 kHz PCM16 WAV in place and pulls one 15 s window (240,000 floats = 0.92 MiB).
        let (source, _) = try AudioSourceFactory().makeDiskBackedSource(from: wavURL, targetSampleRate: 16_000)
        defer { source.cleanup() }
        var oneEncoderWindow = [Float](repeating: 0, count: ASRConstants.maxModelSamples)
        try oneEncoderWindow.withUnsafeMutableBufferPointer { ptr in
            try source.copySamples(into: ptr.baseAddress!, offset: 0, count: ptr.count)
        }
        let peakAfterWindow = max(peakDuringStream, Self.currentPhysicalFootprint())

        if baselineFootprint > 0 {
            let riseBytes = max(0, peakAfterWindow - baselineFootprint)
            // Old 60 s 48 kHz 3-buffer float spike cost ~26.9 MB (and ~40.3 MB at 90 s);
            // streaming 16 kHz capture + in-place window mapping stays well under 10 MB even with allocator slack.
            XCTAssertLessThan(
                riseBytes,
                10 * KeyboardParakeetBudget.megabyte,
                "Expected streaming 60 s capture + window read to stay bounded, rose \(riseBytes / 1_024) KiB"
            )
        }
    }

    // MARK: - Helpers

    private static func streamFloats(
        _ input: [Float],
        inputRate: Double,
        outputRate: Double,
        chunkSize: Int
    ) throws -> [Float] {
        let resampler = try StreamingAudioResampler(
            inputSampleRate: inputRate,
            outputSampleRate: outputRate,
            inputChannels: 1
        )
        var output: [Float] = []
        output.reserveCapacity(Int(ceil(Double(input.count) * outputRate / inputRate)) + 256)
        try input.withUnsafeBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            var offset = 0
            while offset < buf.count {
                let len = min(chunkSize, buf.count - offset)
                try resampler.append(floats: UnsafeBufferPointer(start: base + offset, count: len)) { converted in
                    output.append(contentsOf: converted)
                }
                offset += len
            }
        }
        try resampler.flushFloats { tail in
            output.append(contentsOf: tail)
        }
        return output
    }

    private static func makeMultiSine(
        sampleRate: Double,
        count: Int,
        components: [(freq: Double, amp: Double)]
    ) -> [Float] {
        var out = [Float](repeating: 0, count: count)
        for i in 0..<count {
            let t = Double(i) / sampleRate
            var sample = 0.0
            for (freq, amp) in components {
                sample += amp * sin(2.0 * .pi * freq * t)
            }
            out[i] = Float(sample)
        }
        return out
    }

    private static func makePCM16Data(
        sampleRate: Double,
        startFrame: Int,
        count: Int,
        frequency: Double,
        amplitude: Double
    ) -> Data {
        var pcm = [Int16](repeating: 0, count: count)
        for i in 0..<count {
            let t = Double(startFrame + i) / sampleRate
            let value = sin(2.0 * .pi * frequency * t) * amplitude * 32_767.0
            pcm[i] = Int16(max(-32_768.0, min(32_767.0, value.rounded())))
        }
        return pcm.withUnsafeBufferPointer { Data(buffer: $0) }
    }

    private static func rms(_ samples: [Float]) -> Double {
        guard !samples.isEmpty else { return 0 }
        var sumSq = 0.0
        for s in samples {
            let d = Double(s)
            sumSq += d * d
        }
        return sqrt(sumSq / Double(samples.count))
    }

    /// Phase-invariant single-bin DFT amplitude `2/N * |sum x[n] e^{-j 2π f n / fs}|`.
    private static func toneAmplitude(_ samples: [Float], frequency: Double, sampleRate: Double) -> Double {
        guard !samples.isEmpty else { return 0 }
        var re = 0.0
        var im = 0.0
        let omega = 2.0 * .pi * frequency / sampleRate
        for (n, s) in samples.enumerated() {
            let angle = omega * Double(n)
            let x = Double(s)
            re += x * cos(angle)
            im -= x * sin(angle)
        }
        return 2.0 * hypot(re, im) / Double(samples.count)
    }

    private static func currentPhysicalFootprint() -> Int {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(
            MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size
        )
        let kr = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        return kr == KERN_SUCCESS ? Int(info.phys_footprint) : 0
    }
}