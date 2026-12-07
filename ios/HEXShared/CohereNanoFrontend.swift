import Accelerate
import AVFoundation
import Foundation

/// Pure-Swift audio loader, silence gate, chunk splitter, Accelerate `vDSP` log-mel frontend,
/// and SentencePiece/BPE token decoder for `CohereNanoRuntime`. Contains zero network code and
/// zero Core ML compilation calls so it is safe inside `HEXKeyboard.appex`.
nonisolated enum CohereNanoFrontend {
    static let sampleRate: Double = 16_000
    static let nFFT = 512
    static let winLength = 400
    static let hopLength = 160
    static let nFreqs = 257
    static let nMels = 128
    static let maxMelFrames = 3504
    static let preEmphasis: Float = 0.97
    static let logGuard: Float = pow(2.0, -24.0)
    static let normEps: Float = 1e-5

    /// 35.0 s at 16 kHz (`3500` mel frames, safely within `t_mel = 3504`).
    static let maxChunkSamples = 560_000
    /// Lowest-RMS split search window: `[28.0 s, 34.5 s]` inside each oversized chunk.
    static let splitSearchStart = 448_000
    static let splitSearchEnd = 552_000
    static let splitWindowSamples = 1_600
    static let splitStrideSamples = 400
    /// Minimum RMS energy (−80 dBFS) below which audio is treated as silence.
    static let silenceRMSThreshold: Float = 1e-4

    private static let hannWindow: [Float] = {
        var win = [Float](repeating: 0, count: nFFT)
        let offset = (nFFT - winLength) / 2 // 56
        for i in 0..<winLength {
            win[offset + i] = 0.5 * (1.0 - cos(2.0 * Float.pi * Float(i) / Float(winLength - 1)))
        }
        return win
    }()

    /// Loads any `AVAudioFile`-readable recording into 16 kHz mono float32 PCM samples.
    static func loadAudio16kMono(from url: URL) throws -> [Float] {
        let file = try AVAudioFile(forReading: url)
        let totalSourceFrames = file.length
        guard totalSourceFrames > 0 else { return [] }

        let sourceFormat = file.processingFormat
        if sourceFormat.sampleRate == sampleRate,
           sourceFormat.channelCount == 1,
           sourceFormat.commonFormat == .pcmFormatFloat32,
           !sourceFormat.isInterleaved {
            let count = AVAudioFrameCount(totalSourceFrames)
            guard let buffer = AVAudioPCMBuffer(pcmFormat: sourceFormat, frameCapacity: count) else {
                throw CohereNanoRuntimeError.invalidAudio
            }
            try file.read(into: buffer)
            let readCount = Int(buffer.frameLength)
            guard readCount > 0, let channel = buffer.floatChannelData?[0] else { return [] }
            return Array(UnsafeBufferPointer(start: channel, count: readCount))
        }

        guard let targetFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: sampleRate,
            channels: 1,
            interleaved: false
        ), let converter = AVAudioConverter(from: sourceFormat, to: targetFormat) else {
            throw CohereNanoRuntimeError.invalidAudio
        }

        let inputChunkFrames: AVAudioFrameCount = 16_384
        let ratio = sampleRate / max(sourceFormat.sampleRate, 1)
        let outputChunkFrames = max(AVAudioFrameCount(4096), AVAudioFrameCount(ceil(Double(inputChunkFrames) * ratio)) + 64)
        guard let inputBuffer = AVAudioPCMBuffer(pcmFormat: sourceFormat, frameCapacity: inputChunkFrames),
              let outputBuffer = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: outputChunkFrames) else {
            throw CohereNanoRuntimeError.invalidAudio
        }

        var samples: [Float] = []
        let estimated = Int(ceil(Double(totalSourceFrames) * ratio))
        if estimated > 0, estimated < 32_000_000 {
            samples.reserveCapacity(estimated)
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

            let produced = Int(outputBuffer.frameLength)
            if produced > 0, let channel = outputBuffer.floatChannelData?[0] {
                samples.append(contentsOf: UnsafeBufferPointer(start: channel, count: produced))
            }
            if status == .endOfStream || (status == .inputRanDry && reachedEOF) {
                break
            }
            if status == .error {
                throw CohereNanoRuntimeError.invalidAudio
            }
        }
        return samples
    }

    static func isSilent(_ samples: ArraySlice<Float>, rmsThreshold: Float = silenceRMSThreshold) -> Bool {
        guard samples.count >= hopLength else { return true }
        var rms: Float = 0
        samples.withUnsafeBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            vDSP_rmsqv(base, 1, &rms, vDSP_Length(buf.count))
        }
        return !rms.isFinite || rms < rmsThreshold
    }

    /// Splits recordings longer than 35 s at the lowest-RMS 100 ms window inside `[28 s, 34.5 s]`.
    static func splitChunks(
        _ samples: [Float],
        maxSamples: Int = maxChunkSamples,
        searchStart: Int = splitSearchStart,
        searchEnd: Int = splitSearchEnd,
        windowSamples: Int = splitWindowSamples,
        strideSamples: Int = splitStrideSamples
    ) -> [ArraySlice<Float>] {
        guard samples.count > maxSamples else { return [samples[...]] }
        var chunks: [ArraySlice<Float>] = []
        var start = 0
        let total = samples.count
        let halfWin = windowSamples / 2

        samples.withUnsafeBufferPointer { buf in
            guard let base = buf.baseAddress else { return }
            while total - start > maxSamples {
                let lo = min(start + searchStart, total - windowSamples)
                let hi = min(start + searchEnd, total - windowSamples)
                var bestSplit = start + maxSamples
                if lo <= hi, windowSamples > 0 {
                    var bestEnergy = Float.infinity
                    var pos = lo
                    while pos <= hi {
                        var sumSq: Float = 0
                        vDSP_svesq(base + pos, 1, &sumSq, vDSP_Length(windowSamples))
                        if sumSq < bestEnergy {
                            bestEnergy = sumSq
                            bestSplit = pos + halfWin
                        }
                        pos += max(1, strideSamples)
                    }
                }
                if bestSplit <= start { bestSplit = min(start + maxSamples, total) }
                chunks.append(samples[start..<bestSplit])
                start = bestSplit
            }
            if start < total {
                chunks.append(samples[start..<total])
            }
        }
        return chunks
    }

    /// Transposes a row-major `(128, 257)` mel filterbank into `(257, 128)` for `vDSP_mmul`.
    static func loadTransposedMelFilters(from url: URL) throws -> [Float] {
        let data = try Data(contentsOf: url)
        let expectedCount = nMels * nFreqs
        guard data.count == expectedCount * MemoryLayout<Float>.size else {
            throw CohereNanoRuntimeError.invalidResourceSize(url.lastPathComponent)
        }
        var raw = [Float](repeating: 0, count: expectedCount)
        _ = raw.withUnsafeMutableBytes { data.copyBytes(to: $0, count: data.count) }
        var transposed = [Float](repeating: 0, count: expectedCount)
        vDSP_mtrans(raw, 1, &transposed, 1, vDSP_Length(nFreqs), vDSP_Length(nMels))
        return transposed
    }

    /// Exact NeMo/HuggingFace Conv2D subsampling lengths across 3 stride-2 layers.
    static func subsamplingStepLens(_ n: Int) -> (Int, Int, Int) {
        let l1 = (n + 2 - 3) / 2 + 1
        let l2 = (l1 + 2 - 3) / 2 + 1
        let l3 = (l2 + 2 - 3) / 2 + 1
        return (l1, l2, l3)
    }

    /// Pure-Swift Accelerate log-mel frontend matching `CohereAsrFeatureExtractor` (`dither = 0`).
    /// Returns row-major `(validFrames, 128)` normalized log-mel values.
    static func extractMel(
        samples: ArraySlice<Float>,
        melFiltersTransposed: [Float]
    ) -> (mel: [Float], validFrames: Int) {
        let count = samples.count
        let validFrames = min(count / hopLength, maxMelFrames)
        guard validFrames > 0 else { return ([], 0) }

        let pad = nFFT / 2 // 256 (center=True, constant=0)
        var padded = [Float](repeating: 0, count: count + 2 * pad)
        samples.withUnsafeBufferPointer { src in
            guard let sb = src.baseAddress, count > 0 else { return }
            padded[pad] = sb[0]
            for i in 1..<count {
                padded[pad + i] = sb[i] - preEmphasis * sb[i - 1]
            }
        }

        let log2n = vDSP_Length(9) // 2^9 = 512
        guard let fftSetup = vDSP_create_fftsetup(log2n, FFTRadix(kFFTRadix2)) else {
            return ([], 0)
        }
        defer { vDSP_destroy_fftsetup(fftSetup) }

        var powerSpec = [Float](repeating: 0, count: validFrames * nFreqs)
        var frame = [Float](repeating: 0, count: nFFT)
        var realBuf = [Float](repeating: 0, count: nFFT / 2)
        var imagBuf = [Float](repeating: 0, count: nFFT / 2)
        let win = hannWindow

        padded.withUnsafeBufferPointer { pb in
            guard let pBase = pb.baseAddress else { return }
            for f in 0..<validFrames {
                let start = f * hopLength
                vDSP_vmul(pBase + start, 1, win, 1, &frame, 1, vDSP_Length(nFFT))
                realBuf.withUnsafeMutableBufferPointer { rb in
                    imagBuf.withUnsafeMutableBufferPointer { ib in
                        var split = DSPSplitComplex(realp: rb.baseAddress!, imagp: ib.baseAddress!)
                        frame.withUnsafeBufferPointer { fb in
                            fb.baseAddress!.withMemoryRebound(to: DSPComplex.self, capacity: nFFT / 2) { cp in
                                vDSP_ctoz(cp, 2, &split, 1, vDSP_Length(nFFT / 2))
                            }
                        }
                        vDSP_fft_zrip(fftSetup, &split, 1, log2n, FFTDirection(kFFTDirection_Forward))
                        // vDSP_fft_zrip scales by 2x -> multiply real/imag by 0.5 before squaring.
                        let base = f * nFreqs
                        let dc = rb[0] * 0.5
                        let nyq = ib[0] * 0.5
                        powerSpec[base] = dc * dc
                        powerSpec[base + nFreqs - 1] = nyq * nyq
                        for k in 1..<(nFreqs - 1) {
                            let re = rb[k] * 0.5
                            let im = ib[k] * 0.5
                            powerSpec[base + k] = re * re + im * im
                        }
                    }
                }
            }
        }

        // (validFrames, 257) x (257, 128) -> (validFrames, 128)
        let totalMel = validFrames * nMels
        var linearMel = [Float](repeating: 0, count: totalMel)
        vDSP_mmul(
            powerSpec, 1,
            melFiltersTransposed, 1,
            &linearMel, 1,
            vDSP_Length(validFrames),
            vDSP_Length(nMels),
            vDSP_Length(nFreqs)
        )

        var guardedMel = [Float](repeating: 0, count: totalMel)
        var guardVal = logGuard
        vDSP_vsadd(linearMel, 1, &guardVal, &guardedMel, 1, vDSP_Length(totalMel))

        var mel = [Float](repeating: 0, count: totalMel)
        vForce.log(guardedMel, result: &mel)

        // Per-mel-bin normalization with Bessel variance (validFrames - 1).
        if validFrames > 1 {
            let invN = 1.0 / Float(validFrames)
            let invNm1 = 1.0 / Float(validFrames - 1)
            for m in 0..<nMels {
                var sum: Float = 0
                for f in 0..<validFrames { sum += mel[f * nMels + m] }
                let mean = sum * invN
                var vsum: Float = 0
                for f in 0..<validFrames {
                    let d = mel[f * nMels + m] - mean
                    vsum += d * d
                }
                let invStd = 1.0 / (sqrt(vsum * invNm1) + normEps)
                for f in 0..<validFrames {
                    mel[f * nMels + m] = (mel[f * nMels + m] - mean) * invStd
                }
            }
        }
        return (mel, validFrames)
    }

    /// Joins non-empty chunk transcripts with a space, omitting spaces between CJK characters.
    static func joinTranscripts(_ parts: [String]) -> String {
        let nonEmpty = parts
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        guard var joined = nonEmpty.first else { return "" }
        for part in nonEmpty.dropFirst() {
            if let last = joined.unicodeScalars.last,
               let first = part.unicodeScalars.first,
               isCJKNoSpace(last) && isCJKNoSpace(first) {
                joined.append(part)
            } else {
                joined.append(" ")
                joined.append(part)
            }
        }
        return joined
    }

    private static func isCJKNoSpace(_ scalar: UnicodeScalar) -> Bool {
        switch scalar.value {
        case 0x3000...0x303F, // CJK symbols & punctuation
             0x3040...0x309F, // Hiragana
             0x30A0...0x30FF, // Katakana
             0x3400...0x4DBF, // CJK Extension A
             0x4E00...0x9FFF, // CJK Unified Ideographs
             0xF900...0xFAFF, // CJK Compatibility Ideographs
             0xFF01...0xFF60, // Fullwidth forms
             0xFF65...0xFF9F, // Halfwidth Katakana
             0x20000...0x2FA1F: // CJK Extensions B–F
            true
        default:
            false
        }
    }
}

/// Minimal decoder for HuggingFace SentencePiece-BPE `tokenizer.json`:
/// `Replace("▁" -> " ") -> ByteFallback (<0xXX>) -> Fuse -> Strip`, skipping special tokens.
nonisolated struct CohereNanoTokenizer: Sendable {
    private let pieces: [String]
    private let byteFallback: [UInt8?]
    private let specialIDs: Set<Int>

    init(contentsOf url: URL, expectedVocabSize: Int = 16_384) throws {
        let data = try Data(contentsOf: url)
        guard let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
              let model = root["model"] as? [String: Any],
              let vocab = model["vocab"] as? [String: Int] else {
            throw CohereNanoRuntimeError.invalidTokenizer
        }

        var maxID = expectedVocabSize - 1
        for id in vocab.values where id > maxID { maxID = id }
        let added = root["added_tokens"] as? [[String: Any]] ?? []
        for entry in added {
            if let id = entry["id"] as? Int, id > maxID { maxID = id }
        }

        let size = maxID + 1
        var pieces = [String](repeating: "", count: size)
        var byteFallback = [UInt8?](repeating: nil, count: size)
        var specialIDs = Set<Int>()

        for (token, id) in vocab where id >= 0 && id < size {
            if let byte = Self.parseByteToken(token) {
                byteFallback[id] = byte
            } else {
                pieces[id] = token.replacingOccurrences(of: "\u{2581}", with: " ")
            }
            if Self.isControlToken(token) {
                specialIDs.insert(id)
            }
        }

        for entry in added {
            guard let id = entry["id"] as? Int, id >= 0 && id < size else { continue }
            if let content = entry["content"] as? String {
                if let byte = Self.parseByteToken(content) {
                    byteFallback[id] = byte
                } else {
                    pieces[id] = content.replacingOccurrences(of: "\u{2581}", with: " ")
                }
                if (entry["special"] as? Bool) == true || Self.isControlToken(content) {
                    specialIDs.insert(id)
                }
            } else if (entry["special"] as? Bool) == true {
                specialIDs.insert(id)
            }
        }

        self.pieces = pieces
        self.byteFallback = byteFallback
        self.specialIDs = specialIDs
    }

    func decode(_ tokenIDs: [Int]) -> String {
        var bytes: [UInt8] = []
        bytes.reserveCapacity(tokenIDs.count * 4)
        for id in tokenIDs {
            guard id >= 0 && id < pieces.count, !specialIDs.contains(id) else { continue }
            if let rawByte = byteFallback[id] {
                bytes.append(rawByte)
            } else {
                bytes.append(contentsOf: pieces[id].utf8)
            }
        }
        return String(decoding: bytes, as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func isControlToken(_ token: String) -> Bool {
        token.hasPrefix("<|") && token.hasSuffix("|>")
    }

    private static func parseByteToken(_ token: String) -> UInt8? {
        guard token.count == 6, token.hasPrefix("<0x"), token.hasSuffix(">") else { return nil }
        let start = token.index(token.startIndex, offsetBy: 3)
        let end = token.index(start, offsetBy: 2)
        return UInt8(token[start..<end], radix: 16)
    }
}
