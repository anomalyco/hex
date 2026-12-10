import CoreML
import Foundation

nonisolated enum CohereNanoRuntimeError: Error, LocalizedError, Equatable {
    case invalidResourceSize(String)
    case invalidTokenizer
    case invalidModelShape
    case invalidAudio
    case nonFiniteLogits
    case missingOutput(String)

    var errorDescription: String? {
        switch self {
        case .invalidResourceSize:
            String(localized: "The 14-language speech model files are damaged.")
        case .invalidTokenizer:
            String(localized: "The 14-language speech model vocabulary couldn't be read.")
        case .invalidModelShape:
            String(localized: "The 14-language speech model has an unexpected layout.")
        case .invalidAudio:
            String(localized: "Couldn't read the recording.")
        case .nonFiniteLogits:
            String(localized: "The 14-language speech model produced an invalid result.")
        case .missingOutput:
            String(localized: "The 14-language speech model didn't return a result.")
        }
    }
}

/// Core ML runtime for the 14-language 35 s `int8_pc` encoder + external-embedding decoder.
/// Runs strictly on `.cpuAndNeuralEngine` (never `.all` / GPU), memory-maps the `int8` token
/// embedding table (`.mappedIfSafe`), contains ZERO network code and ZERO Core ML package compilation
/// calls, and releases per-chunk KV buffers after every call so idle footprint stays minimal.
///
/// Callers must serialize `transcribe` calls on a single instance.
nonisolated final class CohereNanoRuntime: @unchecked Sendable {
    static let tMel = 3504
    static let tEnc = 438
    static let melBins = 128
    static let vocabSize = 16_384
    static let embedDim = 1024
    static let decoderLayers = 4
    static let kvHeads = 4
    static let crossHeads = 8
    static let headDim = 128
    static let maxDecodeTokens = 256
    static let eosTokenID = 3
    /// `[▁, <|startofcontext|>, <|startoftranscript|>, <|pnc|>, <|verbatim|>]`
    static let promptPrefix: [Int32] = [13764, 7, 4, 5, 221]
    /// Stops a chunk cleanly if greedy decoding emits the exact same token more than 16 times in a row.
    static let maxConsecutiveRepeat = 16
    private static let maskNegInf = Float16(-10_000.0)

    private let encoder: MLModel
    private let decoder: MLModel
    private let embedTokensData: Data
    private let embedScalesData: Data
    private let ropeCosData: Data
    private let ropeSinData: Data
    private let melFiltersTransposed: [Float]
    private let tokenizer: CohereNanoTokenizer

    init(installed: CohereNanoModelStore.Installed) throws {
        try Task.checkCancellation()
        embedTokensData = try Self.mapFile(
            installed.embedTokens,
            expectedBytes: Self.vocabSize * Self.embedDim
        )
        embedScalesData = try Self.mapFile(
            installed.embedScales,
            expectedBytes: Self.vocabSize * MemoryLayout<Float16>.size
        )
        ropeCosData = try Self.mapFile(
            installed.ropeCos,
            expectedBytes: Self.maxDecodeTokens * Self.headDim * MemoryLayout<Float16>.size
        )
        ropeSinData = try Self.mapFile(
            installed.ropeSin,
            expectedBytes: Self.maxDecodeTokens * Self.headDim * MemoryLayout<Float16>.size
        )
        melFiltersTransposed = try CohereNanoFrontend.loadTransposedMelFilters(from: installed.melFilters)
        tokenizer = try CohereNanoTokenizer(contentsOf: installed.tokenizer, expectedVocabSize: Self.vocabSize)

        try Task.checkCancellation()
        let config = MLModelConfiguration()
        // Never `.all`: GPU copies spike memory inside the app and keyboard extension.
        config.computeUnits = .cpuAndNeuralEngine
        encoder = try MLModel(contentsOf: installed.encoder, configuration: config)

        try Task.checkCancellation()
        decoder = try MLModel(contentsOf: installed.decoder, configuration: config)

        guard Self.matchesShape(encoder, input: "mel", expected: [1, Self.tMel, Self.melBins]),
              Self.matchesShape(decoder, input: "token_embed", expected: [1, 1, Self.embedDim]),
              Self.matchesShape(decoder, input: "cross_k", expected: [Self.decoderLayers, Self.crossHeads, Self.tEnc, Self.headDim]) else {
            throw CohereNanoRuntimeError.invalidModelShape
        }
    }

    func transcribe(
        audioURL: URL,
        languageTokenID: Int32 = CohereNanoSettings.autoLanguageTokenID
    ) throws -> String {
        let samples = try CohereNanoFrontend.loadAudio16kMono(from: audioURL)
        return try transcribe(samples: samples, languageTokenID: languageTokenID)
    }

    func transcribe(
        samples: [Float],
        languageTokenID: Int32 = CohereNanoSettings.autoLanguageTokenID
    ) throws -> String {
        guard !CohereNanoFrontend.isSilent(samples[...]) else { return "" }
        let chunks = CohereNanoFrontend.splitChunks(samples)
        var parts: [String] = []
        parts.reserveCapacity(chunks.count)
        for chunk in chunks {
            try Task.checkCancellation()
            guard !CohereNanoFrontend.isSilent(chunk) else { continue }
            let text = try autoreleasepool {
                try transcribeChunk(chunk, languageTokenID: languageTokenID)
            }
            // A pair of quotes the model wrapped a whole chunk in goes before the chunks are
            // joined, so each one is still read as the raw model text (#3716).
            let unwrapped = CohereNanoFrontend.unwrapped(text)
            if !unwrapped.isEmpty {
                parts.append(unwrapped)
            }
        }
        return CohereNanoFrontend.joinTranscripts(parts)
    }

    private func transcribeChunk(_ samples: ArraySlice<Float>, languageTokenID: Int32) throws -> String {
        let (melF32, validMel) = CohereNanoFrontend.extractMel(
            samples: samples,
            melFiltersTransposed: melFiltersTransposed
        )
        guard validMel > 0 else { return "" }

        let melArr = try MLMultiArray(shape: [1, NSNumber(value: Self.tMel), NSNumber(value: Self.melBins)], dataType: .float16)
        let m1Arr = try MLMultiArray(shape: [1, 1, NSNumber(value: Self.tMel / 2), 1], dataType: .float16)
        let m2Arr = try MLMultiArray(shape: [1, 1, NSNumber(value: Self.tMel / 4), 1], dataType: .float16)
        let m3Arr = try MLMultiArray(shape: [1, 1, NSNumber(value: Self.tMel / 8), 1], dataType: .float16)
        let emArr = try MLMultiArray(shape: [1, NSNumber(value: Self.tEnc)], dataType: .float16)

        let melPtr = melArr.dataPointer.bindMemory(to: Float16.self, capacity: Self.tMel * Self.melBins)
        memset(melPtr, 0, Self.tMel * Self.melBins * MemoryLayout<Float16>.size)
        let activeMelCount = validMel * Self.melBins
        for i in 0..<activeMelCount {
            melPtr[i] = Float16(melF32[i])
        }

        let (l1, l2, l3) = CohereNanoFrontend.subsamplingStepLens(validMel)
        Self.fillBinaryMask(m1Arr, count: Self.tMel / 2, valid: l1)
        Self.fillBinaryMask(m2Arr, count: Self.tMel / 4, valid: l2)
        Self.fillBinaryMask(m3Arr, count: Self.tMel / 8, valid: l3)
        Self.fillBinaryMask(emArr, count: Self.tEnc, valid: l3)

        let encProvider = try MLDictionaryFeatureProvider(dictionary: [
            "mel": MLFeatureValue(multiArray: melArr),
            "sub_mask1": MLFeatureValue(multiArray: m1Arr),
            "sub_mask2": MLFeatureValue(multiArray: m2Arr),
            "sub_mask3": MLFeatureValue(multiArray: m3Arr),
            "enc_mask": MLFeatureValue(multiArray: emArr),
        ])
        let encOut = try encoder.prediction(from: encProvider)
        guard let srcCK = encOut.featureValue(for: "cross_k")?.multiArrayValue,
              let srcCV = encOut.featureValue(for: "cross_v")?.multiArrayValue else {
            throw CohereNanoRuntimeError.missingOutput("cross_kv")
        }

        let ckArr = try MLMultiArray(
            shape: [NSNumber(value: Self.decoderLayers), NSNumber(value: Self.crossHeads), NSNumber(value: Self.tEnc), NSNumber(value: Self.headDim)],
            dataType: .float16
        )
        let cvArr = try MLMultiArray(
            shape: [NSNumber(value: Self.decoderLayers), NSNumber(value: Self.crossHeads), NSNumber(value: Self.tEnc), NSNumber(value: Self.headDim)],
            dataType: .float16
        )
        Self.copyFloat16(from: srcCK, to: ckArr)
        Self.copyFloat16(from: srcCV, to: cvArr)

        let cbArr = try MLMultiArray(shape: [1, 1, 1, NSNumber(value: Self.tEnc)], dataType: .float16)
        let cbPtr = cbArr.dataPointer.bindMemory(to: Float16.self, capacity: Self.tEnc)
        for i in 0..<Self.tEnc {
            cbPtr[i] = i < l3 ? Float16(0.0) : Self.maskNegInf
        }

        let skArr = try MLMultiArray(
            shape: [NSNumber(value: Self.decoderLayers), NSNumber(value: Self.kvHeads), NSNumber(value: Self.maxDecodeTokens), NSNumber(value: Self.headDim)],
            dataType: .float16
        )
        let svArr = try MLMultiArray(
            shape: [NSNumber(value: Self.decoderLayers), NSNumber(value: Self.kvHeads), NSNumber(value: Self.maxDecodeTokens), NSNumber(value: Self.headDim)],
            dataType: .float16
        )
        let cacheCount = Self.decoderLayers * Self.kvHeads * Self.maxDecodeTokens * Self.headDim
        let skPtr = skArr.dataPointer.bindMemory(to: Float16.self, capacity: cacheCount)
        let svPtr = svArr.dataPointer.bindMemory(to: Float16.self, capacity: cacheCount)
        memset(skPtr, 0, cacheCount * MemoryLayout<Float16>.size)
        memset(svPtr, 0, cacheCount * MemoryLayout<Float16>.size)

        let tokEmbArr = try MLMultiArray(shape: [1, 1, NSNumber(value: Self.embedDim)], dataType: .float16)
        let cosArr = try MLMultiArray(shape: [1, 1, 1, NSNumber(value: Self.headDim)], dataType: .float16)
        let sinArr = try MLMultiArray(shape: [1, 1, 1, NSNumber(value: Self.headDim)], dataType: .float16)
        let sbArr = try MLMultiArray(shape: [1, 1, 1, NSNumber(value: Self.maxDecodeTokens + 1)], dataType: .float16)

        let tokEmbPtr = tokEmbArr.dataPointer.bindMemory(to: Float16.self, capacity: Self.embedDim)
        let cosPtr = cosArr.dataPointer.bindMemory(to: Float16.self, capacity: Self.headDim)
        let sinPtr = sinArr.dataPointer.bindMemory(to: Float16.self, capacity: Self.headDim)
        let sbPtr = sbArr.dataPointer.bindMemory(to: Float16.self, capacity: Self.maxDecodeTokens + 1)

        let decProvider = try MLDictionaryFeatureProvider(dictionary: [
            "token_embed": MLFeatureValue(multiArray: tokEmbArr),
            "rope_cos": MLFeatureValue(multiArray: cosArr),
            "rope_sin": MLFeatureValue(multiArray: sinArr),
            "self_k_cache": MLFeatureValue(multiArray: skArr),
            "self_v_cache": MLFeatureValue(multiArray: svArr),
            "self_attn_bias": MLFeatureValue(multiArray: sbArr),
            "cross_k": MLFeatureValue(multiArray: ckArr),
            "cross_v": MLFeatureValue(multiArray: cvArr),
            "cross_attn_bias": MLFeatureValue(multiArray: cbArr),
        ])

        func runStep(tokenID: Int, step: Int) throws -> MLMultiArray {
            guard tokenID >= 0 && tokenID < Self.vocabSize else {
                throw CohereNanoRuntimeError.nonFiniteLogits
            }
            fillTokenEmbedding(tokenID: tokenID, into: tokEmbPtr)
            let ropeByteOffset = step * Self.headDim * MemoryLayout<Float16>.size
            let ropeBytes = Self.headDim * MemoryLayout<Float16>.size
            _ = ropeCosData.withUnsafeBytes { raw in
                memcpy(cosPtr, raw.baseAddress!.advanced(by: ropeByteOffset), ropeBytes)
            }
            _ = ropeSinData.withUnsafeBytes { raw in
                memcpy(sinPtr, raw.baseAddress!.advanced(by: ropeByteOffset), ropeBytes)
            }
            for i in 0..<Self.maxDecodeTokens {
                sbPtr[i] = i < step ? Float16(0.0) : Self.maskNegInf
            }
            sbPtr[Self.maxDecodeTokens] = Float16(0.0)

            let decOut = try decoder.prediction(from: decProvider)
            guard let nkArr = decOut.featureValue(for: "new_self_k")?.multiArrayValue,
                  let nvArr = decOut.featureValue(for: "new_self_v")?.multiArrayValue,
                  let logits = decOut.featureValue(for: "logits")?.multiArrayValue else {
                throw CohereNanoRuntimeError.missingOutput("decoder")
            }
            Self.scatterSelfKV(from: nkArr, into: skPtr, step: step)
            Self.scatterSelfKV(from: nvArr, into: svPtr, step: step)
            return logits
        }

        let prompt = Self.promptPrefix + [languageTokenID]
        var lastLogits: MLMultiArray?
        for (step, tokenID) in prompt.enumerated() {
            lastLogits = try runStep(tokenID: Int(tokenID), step: step)
        }
        guard let initialLogits = lastLogits else { return "" }

        var generated: [Int] = []
        generated.reserveCapacity(64)
        var nextToken = try Self.argmaxFinite(initialLogits)
        var step = prompt.count
        var prevToken = -1
        var repeatCount = 0

        while nextToken != Self.eosTokenID {
            if nextToken == prevToken {
                repeatCount += 1
                if repeatCount > Self.maxConsecutiveRepeat { break }
            } else {
                prevToken = nextToken
                repeatCount = 1
            }
            generated.append(nextToken)
            guard step < Self.maxDecodeTokens else { break }
            let logits = try runStep(tokenID: nextToken, step: step)
            nextToken = try Self.argmaxFinite(logits)
            step += 1
        }
        return tokenizer.decode(generated)
    }

    /// Reads one 1,024-byte row from the mmap'd `int8` table and dequantizes it with its `fp16` scale.
    private func fillTokenEmbedding(tokenID: Int, into dest: UnsafeMutablePointer<Float16>) {
        let scale: Float = embedScalesData.withUnsafeBytes { raw in
            Float(raw.bindMemory(to: Float16.self)[tokenID])
        }
        embedTokensData.withUnsafeBytes { raw in
            let row = raw.baseAddress!
                .advanced(by: tokenID * Self.embedDim)
                .assumingMemoryBound(to: Int8.self)
            for j in 0..<Self.embedDim {
                dest[j] = Float16(Float(row[j]) * scale)
            }
        }
    }

    private static func fillBinaryMask(_ array: MLMultiArray, count: Int, valid: Int) {
        let ptr = array.dataPointer.bindMemory(to: Float16.self, capacity: count)
        for i in 0..<count {
            ptr[i] = i < valid ? Float16(1.0) : Float16(0.0)
        }
    }

    private static func isCompact(_ array: MLMultiArray) -> Bool {
        let shape = array.shape.map(\.intValue)
        let strides = array.strides.map(\.intValue)
        guard shape.count == strides.count else { return false }
        var expected = 1
        for i in stride(from: shape.count - 1, through: 0, by: -1) {
            if shape[i] > 1 && strides[i] != expected { return false }
            expected *= shape[i]
        }
        return true
    }

    private static func copyFloat16(from src: MLMultiArray, to dst: MLMultiArray) {
        let count = dst.count
        let dstPtr = dst.dataPointer.bindMemory(to: Float16.self, capacity: count)
        if src.dataType == .float16 && isCompact(src) && isCompact(dst) {
            memcpy(dstPtr, src.dataPointer, count * MemoryLayout<Float16>.size)
            return
        }
        let s = src.strides.map(\.intValue)
        let srcPtr = src.dataPointer.bindMemory(to: Float16.self, capacity: src.count)
        var outIdx = 0
        for l in 0..<decoderLayers {
            for h in 0..<crossHeads {
                for t in 0..<tEnc {
                    let base = l * s[0] + h * s[1] + t * s[2]
                    for d in 0..<headDim {
                        dstPtr[outIdx] = srcPtr[base + d * s[3]]
                        outIdx += 1
                    }
                }
            }
        }
    }

    private static func scatterSelfKV(from src: MLMultiArray, into dst: UnsafeMutablePointer<Float16>, step: Int) {
        let rowBytes = headDim * MemoryLayout<Float16>.size
        let layerHeads = decoderLayers * kvHeads
        if src.dataType == .float16 && isCompact(src) {
            let srcPtr = src.dataPointer.bindMemory(to: Float16.self, capacity: layerHeads * headDim)
            for lh in 0..<layerHeads {
                memcpy(dst + (lh * maxDecodeTokens + step) * headDim, srcPtr + lh * headDim, rowBytes)
            }
            return
        }
        let s = src.strides.map(\.intValue)
        let srcPtr = src.dataPointer.bindMemory(to: Float16.self, capacity: src.count)
        for l in 0..<decoderLayers {
            for h in 0..<kvHeads {
                let lh = l * kvHeads + h
                let dstRow = dst + (lh * maxDecodeTokens + step) * headDim
                let base = l * s[0] + h * s[1]
                for d in 0..<headDim {
                    dstRow[d] = srcPtr[base + d * s[3]]
                }
            }
        }
    }

    private static func argmaxFinite(_ logits: MLMultiArray) throws -> Int {
        let n = logits.count
        guard n > 0 else { throw CohereNanoRuntimeError.nonFiniteLogits }
        var bestIdx = 0
        var bestVal = -Float.infinity
        if logits.dataType == .float16 {
            let ptr = logits.dataPointer.bindMemory(to: Float16.self, capacity: n)
            let stride = logits.strides.last?.intValue ?? 1
            for i in 0..<n {
                let v = Float(ptr[i * stride])
                guard v.isFinite else { throw CohereNanoRuntimeError.nonFiniteLogits }
                if v > bestVal {
                    bestVal = v
                    bestIdx = i
                }
            }
            return bestIdx
        }
        if logits.dataType == .float32 {
            let ptr = logits.dataPointer.bindMemory(to: Float.self, capacity: n)
            let stride = logits.strides.last?.intValue ?? 1
            for i in 0..<n {
                let v = ptr[i * stride]
                guard v.isFinite else { throw CohereNanoRuntimeError.nonFiniteLogits }
                if v > bestVal {
                    bestVal = v
                    bestIdx = i
                }
            }
            return bestIdx
        }
        throw CohereNanoRuntimeError.invalidModelShape
    }

    private static func mapFile(_ url: URL, expectedBytes: Int) throws -> Data {
        let data = try Data(contentsOf: url, options: .mappedIfSafe)
        guard data.count == expectedBytes else {
            throw CohereNanoRuntimeError.invalidResourceSize(url.lastPathComponent)
        }
        return data
    }

    private static func matchesShape(_ model: MLModel, input name: String, expected: [Int]) -> Bool {
        guard let shape = model.modelDescription.inputDescriptionsByName[name]?.multiArrayConstraint?.shape else {
            return false
        }
        return shape.map(\.intValue) == expected
    }
}
