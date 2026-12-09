import Foundation

/// ASR family policy for schema-3 decoding (`src/dictation/cleanup/v2/v3/config.rs`).
nonisolated enum CleanupV3Asr: String, CaseIterable, Equatable, Sendable {
    case qwen3
    case parakeet
    case apple

    init(engine: DictationEngine) {
        switch engine {
        case .appleSpeech, .onDeviceRecognizer:
            self = .apple
        case .parakeetV2, .parakeetUltra:
            self = .parakeet
        case .undecided, .cohereNano:
            self = .qwen3
        }
    }

    var name: String { rawValue }

    var punctuated: Bool {
        self != .parakeet
    }
}

/// Per-ASR decode thresholds (`v3::config::Decode`).
nonisolated struct CleanupV3Decode: Equatable, Sendable, Decodable {
    var keepBias: Double
    var minSpanProb: Double
    var minPunctEditProb: Double
    var minNonseamPunctEditProb: Float
    var minCaseEditProb: Double
    var deleteOpeners: Bool
    var useItn: Bool

    static let defaultMinNonseamPunctEditProb: Float = 0.85

    static let `default` = CleanupV3Decode(
        keepBias: 0.2,
        minSpanProb: 0.5,
        minPunctEditProb: 0.95,
        minNonseamPunctEditProb: defaultMinNonseamPunctEditProb,
        minCaseEditProb: 0.95,
        deleteOpeners: false,
        useItn: true
    )

    init(
        keepBias: Double = 0.2,
        minSpanProb: Double = 0.5,
        minPunctEditProb: Double = 0.95,
        minNonseamPunctEditProb: Float = defaultMinNonseamPunctEditProb,
        minCaseEditProb: Double = 0.95,
        deleteOpeners: Bool = false,
        useItn: Bool = true
    ) {
        self.keepBias = keepBias
        self.minSpanProb = minSpanProb
        self.minPunctEditProb = minPunctEditProb
        self.minNonseamPunctEditProb = minNonseamPunctEditProb
        self.minCaseEditProb = minCaseEditProb
        self.deleteOpeners = deleteOpeners
        self.useItn = useItn
    }

    private enum CodingKeys: String, CodingKey {
        case keep_bias
        case min_span_prob
        case min_punct_edit_prob
        case min_nonseam_punct_edit_prob
        case min_case_edit_prob
        case delete_openers
        case use_itn
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        let d = Self.default
        self.keepBias = try c.decodeIfPresent(Double.self, forKey: .keep_bias) ?? d.keepBias
        self.minSpanProb = try c.decodeIfPresent(Double.self, forKey: .min_span_prob) ?? d.minSpanProb
        self.minPunctEditProb = try c.decodeIfPresent(Double.self, forKey: .min_punct_edit_prob) ?? d.minPunctEditProb
        self.minNonseamPunctEditProb = try c.decodeIfPresent(Float.self, forKey: .min_nonseam_punct_edit_prob) ?? d.minNonseamPunctEditProb
        self.minCaseEditProb = try c.decodeIfPresent(Double.self, forKey: .min_case_edit_prob) ?? d.minCaseEditProb
        self.deleteOpeners = try c.decodeIfPresent(Bool.self, forKey: .delete_openers) ?? d.deleteOpeners
        self.useItn = try c.decodeIfPresent(Bool.self, forKey: .use_itn) ?? d.useItn
    }

    var isValid: Bool {
        guard keepBias.isFinite else { return false }
        let probs = [
            minSpanProb,
            minPunctEditProb,
            minCaseEditProb,
            Double(minNonseamPunctEditProb),
        ]
        return probs.allSatisfy { $0.isFinite && (0.0...1.0).contains($0) }
    }
}

/// Surviving-pair punctuation readout weights `[9, 131]` + `bias[9]`.
nonisolated struct CleanupV3PairReadout: Equatable, Sendable, Decodable {
    var weight: [[Float]]
    var bias: [Float]

    var isValid: Bool {
        weight.count == 9
            && bias.count == 9
            && weight.allSatisfy { row in row.count == 131 && row.allSatisfy(\.isFinite) }
            && bias.allSatisfy(\.isFinite)
    }
}

/// Schema-3 `runtime.json` validation (`src/dictation/cleanup/v2/v3/config.rs`).
nonisolated struct CleanupV3Config: Equatable, Sendable {
    static let outputs = [
        "action_logits",
        "left_punct_proj",
        "right_punct_proj",
        "case_logits",
        "span_logits",
    ]
    static let widths = [15, 64, 64, 4, 11]
    static let punctNames = [
        "KEEP_RAW",
        "STRIP_PUNCT",
        "SET_COMMA",
        "SET_PERIOD",
        "SET_QUESTION",
        "SET_EXCLAMATION",
        "SET_COLON",
        "SET_NEWLINE",
        "SET_BULLET",
    ]
    static let caseNames = ["KEEP_RAW", "CAP_FIRST", "LOWER_FIRST", "ALL_CAPS"]
    static let spanNames = [
        "O", "B_NUMBER", "I_NUMBER", "B_EMAIL", "I_EMAIL",
        "B_URL", "I_URL", "B_CODE", "I_CODE", "B_UNIT", "I_UNIT",
    ]
    static let requiredPrefixTokens = [
        "<asr:qwen3>",
        "<asr:parakeet>",
        "<asr:apple>",
        "<style:prose>",
        "<style:casual>",
    ]

    enum ConfigError: Error, Equatable, LocalizedError {
        case invalid(String)

        var errorDescription: String? {
            switch self {
            case .invalid(let message): message
            }
        }
    }

    private struct RawConfig: Decodable {
        let schema_version: UInt32
        let max_seq_len: Int
        let expected_folded_matmuls: Int
        let action_crf: CleanupV3CRF
        let punct_pair: CleanupV3PairReadout
        let prefix_tokens: Bool?
        let decode: CleanupV3Decode?
        let decode_by_asr: [String: CleanupV3Decode]?
        let schema: RawSchema
    }

    private struct RawSchema: Decodable {
        let heads: [String: [String]]
    }

    var schemaVersion: UInt32
    var maxSeqLen: Int
    var expectedFoldedMatmuls: Int
    var actionCRF: CleanupV3CRF
    var punctPair: CleanupV3PairReadout
    var prefixTokens: Bool
    var decode: CleanupV3Decode
    var decodeByAsr: [String: CleanupV3Decode]

    static func parse(_ json: String) throws -> CleanupV3Config {
        try parse(Data(json.utf8))
    }

    static func parse(_ data: Data) throws -> CleanupV3Config {
        let raw: RawConfig
        do {
            raw = try JSONDecoder().decode(RawConfig.self, from: data)
        } catch {
            throw ConfigError.invalid("cleanup v3 runtime: \(error.localizedDescription)")
        }
        guard raw.schema_version == 3, (5...512).contains(raw.max_seq_len) else {
            throw ConfigError.invalid("cleanup v3 requires schema_version 3 and max_seq_len 5..512")
        }
        try raw.action_crf.validate(expectedSize: 15)
        guard raw.punct_pair.isValid else {
            throw ConfigError.invalid("cleanup v3 punct_pair must have finite weight[9,131] and bias[9]")
        }
        let baseDecode = raw.decode ?? .default
        let byAsr = raw.decode_by_asr ?? [:]
        guard baseDecode.isValid, byAsr.values.allSatisfy(\.isValid) else {
            throw ConfigError.invalid("cleanup v3 thresholds must be finite probabilities")
        }
        let expectedHeads: [(String, [String])] = [
            ("action", CleanupV3CRF.actionNames),
            ("punct_edit", punctNames),
            ("case_edit", caseNames),
            ("span", spanNames),
        ]
        for (name, labels) in expectedHeads {
            guard raw.schema.heads[name] == labels else {
                throw ConfigError.invalid("cleanup v3 \(name) labels do not match decoder")
            }
        }
        return CleanupV3Config(
            schemaVersion: raw.schema_version,
            maxSeqLen: raw.max_seq_len,
            expectedFoldedMatmuls: raw.expected_folded_matmuls,
            actionCRF: raw.action_crf,
            punctPair: raw.punct_pair,
            prefixTokens: raw.prefix_tokens ?? false,
            decode: baseDecode,
            decodeByAsr: byAsr
        )
    }

    func decode(for asr: CleanupV3Asr) -> CleanupV3Decode {
        decodeByAsr[asr.name] ?? decode
    }
}

/// One atom's five schema-3 heads (`src/dictation/cleanup/v2/v3.rs::Logits`).
nonisolated struct CleanupV3Logits: Equatable, Sendable {
    var action: [Float]
    var left: [Float]
    var right: [Float]
    var casing: [Float]
    var span: [Float]

    init(
        action: [Float] = [Float](repeating: 0, count: 15),
        left: [Float] = [Float](repeating: 0, count: 64),
        right: [Float] = [Float](repeating: 0, count: 64),
        casing: [Float] = [Float](repeating: 0, count: 4),
        span: [Float] = [Float](repeating: 0, count: 11)
    ) {
        self.action = action
        self.left = left
        self.right = right
        self.casing = casing
        self.span = span
    }

    static func fromHeads(_ heads: [[Float]], count: Int) throws -> [CleanupV3Logits] {
        guard heads.count == 5 else {
            throw CleanupV3Config.ConfigError.invalid("cleanup v3 head dimensions or values are invalid")
        }
        for (head, width) in zip(heads, CleanupV3Config.widths) {
            if head.count != count * width || head.contains(where: { !$0.isFinite }) {
                throw CleanupV3Config.ConfigError.invalid("cleanup v3 head dimensions or values are invalid")
            }
        }
        func row(_ head: [Float], _ i: Int, _ width: Int) -> [Float] {
            Array(head[(i * width)..<((i + 1) * width)])
        }
        return (0..<count).map { i in
            CleanupV3Logits(
                action: row(heads[0], i, 15),
                left: row(heads[1], i, 64),
                right: row(heads[2], i, 64),
                casing: row(heads[3], i, 4),
                span: row(heads[4], i, 11)
            )
        }
    }
}