import CoreML
import CryptoKit
import Foundation
import UIKit

/// Labs › Clean up what I say v2 switch in the shared App Group.
/// Off by default and gated to Debug/Dev builds until the 32.7 MB bundle downloader ships
/// (matching desktop's `Dev` audience in `src/labs/feature.rs`). Runs strictly inside the
/// main container app (`HEXMobile`), never in `HEXKeyboard`.
nonisolated struct CleanupV2Settings: Sendable {
    static let enabledKey = "experiments.cleanupTaggerV2"

    static var isSupportedInBuild: Bool {
        #if DEBUG
        true
        #else
        false
        #endif
    }

    private let suiteName: String?

    init(suiteName: String? = KeyboardBridge.appGroup) {
        self.suiteName = suiteName
    }

    private var defaults: UserDefaults? {
        guard let suiteName else { return .standard }
        return UserDefaults(suiteName: suiteName)
    }

    var isEnabled: Bool {
        get {
            guard Self.isSupportedInBuild else { return false }
            return defaults?.bool(forKey: Self.enabledKey) ?? false
        }
        nonmutating set {
            guard Self.isSupportedInBuild else { return }
            defaults?.set(newValue, forKey: Self.enabledKey)
        }
    }
}

/// Decoded `runtime.json` configuration for Cleanup Tagger v2.
nonisolated struct CleanupV2RuntimeSettings: Equatable, Sendable {
    let decode: CleanupV2DecodeConfig
    let maxTokens: Int

    static let `default` = CleanupV2RuntimeSettings(decode: .default, maxTokens: 512)

    enum SettingsError: Error, Equatable, LocalizedError {
        case unreadable(String)
        case schemaMismatch(String)

        var errorDescription: String? {
            switch self {
            case .unreadable(let message):
                "The cleanup v2 runtime.json is unreadable: \(message)"
            case .schemaMismatch(let head):
                "The cleanup v2 model's \(head) labels are not this decoder's"
            }
        }
    }

    private struct RuntimeFile: Decodable {
        let max_seq_len: Int?
        let decode: DecodeFile?
        let schema: SchemaFile?
    }

    private struct DecodeFile: Decodable {
        let keep_bias: Double?
        let min_edit_prob: Double?
        let delete_openers: Bool?
        let use_itn: Bool?
        let apply_case_punct: Bool?
    }

    private struct SchemaFile: Decodable {
        let heads: [String: [String]]
    }

    static func parse(_ json: String?) throws -> CleanupV2RuntimeSettings {
        guard let json else { return .default }
        return try parse(Data(json.utf8))
    }

    static func parse(_ data: Data) throws -> CleanupV2RuntimeSettings {
        let file: RuntimeFile
        do {
            file = try JSONDecoder().decode(RuntimeFile.self, from: data)
        } catch {
            throw SettingsError.unreadable(error.localizedDescription)
        }

        if let schema = file.schema {
            for (head, expected) in CleanupV2Decoder.schemaLabels {
                let found = schema.heads[head] ?? []
                if found != expected {
                    throw SettingsError.schemaMismatch(head)
                }
            }
        }

        let defaults = CleanupV2DecodeConfig.default
        let d = file.decode
        let decode = CleanupV2DecodeConfig(
            keepBias: d?.keep_bias ?? defaults.keepBias,
            minEditProb: d?.min_edit_prob ?? defaults.minEditProb,
            deleteOpeners: d?.delete_openers ?? defaults.deleteOpeners,
            useITN: d?.use_itn ?? defaults.useITN,
            applyCasePunct: d?.apply_case_punct ?? defaults.applyCasePunct
        )
        let maxTokens = min(512, max(3, file.max_seq_len ?? 512))
        return CleanupV2RuntimeSettings(decode: decode, maxTokens: maxTokens)
    }
}

/// Container-app-only model storage for Cleanup Tagger v2 (`Application Support/models/cleanup-v2/`).
///
/// Kept out of the App Group so `HEXKeyboard` never loads or allocates memory for the 32.7 MB bundle.
nonisolated enum CleanupV2ModelStore {
    static let packageName = "CleanupTaggerV2.mlpackage"
    static let precompiledName = "CleanupTaggerV2.mlmodelc"
    static let tokenizerName = "tokenizer.json"
    static let runtimeName = "runtime.json"

    enum StoreError: Error, Equatable, LocalizedError {
        case notInstalled
        case compileFailed(String)

        var errorDescription: String? {
            switch self {
            case .notInstalled:
                "The cleanup v2 model is not installed"
            case .compileFailed(let message):
                "Could not compile the cleanup v2 model: \(message)"
            }
        }
    }

    /// Container app's `Application Support/models/cleanup-v2/` (or `HEX_CLEANUP_V2_DIR` in Debug).
    static var defaultDirectory: URL {
        #if DEBUG
        if let override = ProcessInfo.processInfo.environment["HEX_CLEANUP_V2_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        #endif
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support
            .appendingPathComponent("models", isDirectory: true)
            .appendingPathComponent("cleanup-v2", isDirectory: true)
    }

    /// Ensures the directory exists and is excluded from iCloud backups.
    static func prepareDirectory(_ directory: URL = defaultDirectory) {
        var folder = directory
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    /// Whether the folder holds a Core ML model (`.mlpackage` or pre-compiled `.mlmodelc`) and `tokenizer.json`.
    static func isInstalled(in directory: URL = defaultDirectory) -> Bool {
        let fm = FileManager.default
        let tokenizerPath = directory.appendingPathComponent(tokenizerName).path
        guard fm.fileExists(atPath: tokenizerPath) else { return false }
        return isDirectory(directory.appendingPathComponent(precompiledName))
            || isDirectory(directory.appendingPathComponent(packageName))
    }

    /// Returns a compiled `.mlmodelc` URL inside `directory`, compiling `CleanupTaggerV2.mlpackage` once
    /// per manifest digest when no pre-compiled `.mlmodelc` is present.
    static func resolveCompiledModelURL(
        in directory: URL,
        compile: (URL, URL) throws -> Void = compilePackage
    ) throws -> URL {
        let fm = FileManager.default
        guard fm.fileExists(atPath: directory.appendingPathComponent(tokenizerName).path) else {
            throw StoreError.notInstalled
        }
        let precompiled = directory.appendingPathComponent(precompiledName)
        if isDirectory(precompiled) {
            return precompiled
        }
        let package = directory.appendingPathComponent(packageName)
        guard isDirectory(package) else {
            throw StoreError.notInstalled
        }

        let manifest = package.appendingPathComponent("Manifest.json")
        let manifestData: Data
        do {
            manifestData = try Data(contentsOf: manifest)
        } catch {
            throw StoreError.compileFailed(error.localizedDescription)
        }
        let digest = SHA256.hash(data: manifestData)
            .map { String(format: "%02x", $0) }
            .joined()
        let name = "CleanupTaggerV2.\(digest.prefix(16)).mlmodelc"
        let target = directory.appendingPathComponent(name, isDirectory: true)
        if isDirectory(target) {
            return target
        }

        let staging = directory.appendingPathComponent(".CleanupTaggerV2.compiling", isDirectory: true)
        try? fm.removeItem(at: staging)
        do {
            try compile(package, staging)
            try fm.moveItem(at: staging, to: target)
        } catch {
            try? fm.removeItem(at: staging)
            throw StoreError.compileFailed(error.localizedDescription)
        }

        // Clean up compiled artifacts from earlier model exports.
        if let entries = try? fm.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil) {
            for entry in entries {
                let fileName = entry.lastPathComponent
                if fileName != name
                    && fileName.hasPrefix("CleanupTaggerV2.")
                    && fileName.hasSuffix(".mlmodelc") {
                    try? fm.removeItem(at: entry)
                }
            }
        }
        return target
    }

    private static func compilePackage(from source: URL, to destination: URL) throws {
        let box = CompileResultBox()
        let done = DispatchSemaphore(value: 0)
        Task.detached(priority: .utility) {
            do {
                let temporary = try await MLModel.compileModel(at: source)
                box.set(.success(temporary))
            } catch {
                box.set(.failure(error))
            }
            done.signal()
        }
        done.wait()
        let temporary = try box.get()
        do {
            try FileManager.default.moveItem(at: temporary, to: destination)
        } catch {
            try? FileManager.default.removeItem(at: temporary)
            throw error
        }
    }

    private static func isDirectory(_ url: URL) -> Bool {
        var isDir: ObjCBool = false
        return FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) && isDir.boolValue
    }
}

/// Container-app seam for Cleanup Tagger v2; production uses `CleanupV2Engine.shared`, tests inject a stub.
nonisolated protocol CleanupV2Cleaning: Sendable {
    var isAvailable: Bool { get }
    func prepare()
    func unload()
    func clean(_ text: String, protectedTerms: [String]) async -> String?
}

/// One line's decoded logits + decode settings, returned by a Core ML run or a test scorer.
nonisolated struct CleanupV2ScoredLine: Equatable, Sendable {
    let words: [CleanupV2WordLogits]
    let decode: CleanupV2DecodeConfig
}

/// On-device Core ML Cleanup Tagger v2 engine for Hex Mobile's container app.
///
/// Loads the 32.7 MB INT8 four-head ModernBERT tagger lazily from `models/cleanup-v2/`,
/// warms it in the background on a serial queue, releases it on memory warnings, and falls
/// back gracefully (returning `nil`) when the model is not installed, fails, or misses its budget.
nonisolated final class CleanupV2Engine: CleanupV2Cleaning, @unchecked Sendable {
    static let shared = CleanupV2Engine()

    static let warmTimeBudget: TimeInterval = 0.150
    static let coldTimeBudget: TimeInterval = 1.000
    private static let warmUpLine =
        "Um, so I was going to send the notes at two thirty, actually let's meet tomorrow."

    enum EngineError: Error, Equatable, LocalizedError {
        case emptyInput
        case badOutputShape(String)

        var errorDescription: String? {
            switch self {
            case .emptyInput:
                "The cleanup v2 model was given no words"
            case .badOutputShape(let name):
                "The cleanup v2 model's \(name) has the wrong shape"
            }
        }
    }

    typealias LineScorer = @Sendable ([String]) throws -> CleanupV2ScoredLine

    private struct Loaded {
        let model: MLModel
        let tokenizer: BpeTokenizer
        let settings: CleanupV2RuntimeSettings
    }

    private let queue = DispatchQueue(label: "anomaly.hex.cleanup-tagger-v2", qos: .userInitiated)
    private let directory: URL
    private let computeUnits: MLComputeUnits
    private let injectedScorer: LineScorer?
    private let defaultBudgetOverride: TimeInterval?
    private var loaded: Loaded?
    private var memoryWarningObserver: NSObjectProtocol?

    /// Defaults to `.cpuOnly` so INT8 weights stay memory-mapped and run in ~2-4 ms without
    /// the Neural Engine's multi-second cold-load penalty (matching desktop `src/cleanup_tagger.swift`).
    init(
        directory: URL = CleanupV2ModelStore.defaultDirectory,
        computeUnits: MLComputeUnits = .cpuOnly,
        observeMemoryWarnings: Bool = true
    ) {
        self.directory = directory
        self.computeUnits = computeUnits
        self.injectedScorer = nil
        self.defaultBudgetOverride = nil
        if observeMemoryWarnings {
            memoryWarningObserver = NotificationCenter.default.addObserver(
                forName: UIApplication.didReceiveMemoryWarningNotification,
                object: nil,
                queue: nil
            ) { [weak self] _ in
                self?.unload()
            }
        }
    }

    /// Deterministic test initializer that runs the full line/guard/render/v2.1 pipeline
    /// through an injected scorer without touching disk or Core ML.
    init(scorer: @escaping LineScorer, budget: TimeInterval? = nil) {
        self.directory = CleanupV2ModelStore.defaultDirectory
        self.computeUnits = .cpuOnly
        self.injectedScorer = scorer
        self.defaultBudgetOverride = budget
    }

    deinit {
        if let memoryWarningObserver {
            NotificationCenter.default.removeObserver(memoryWarningObserver)
        }
    }

    var isAvailable: Bool {
        if injectedScorer != nil { return true }
        return CleanupV2ModelStore.isInstalled(in: directory)
    }

    var isLoaded: Bool {
        queue.sync { loaded != nil }
    }

    /// Loads and warms the Core ML model in the background; no-op if not installed.
    func prepare() {
        guard injectedScorer == nil, CleanupV2ModelStore.isInstalled(in: directory) else { return }
        queue.async {
            _ = try? self.loadedOnQueue()
        }
    }

    /// Releases the loaded model from memory; the next dictation loads it lazily if enabled.
    func unload() {
        queue.async {
            self.loaded = nil
        }
    }

    func clean(_ text: String, protectedTerms: [String] = []) async -> String? {
        let budget = defaultBudgetOverride ?? (isLoaded ? Self.warmTimeBudget : Self.coldTimeBudget)
        return await clean(text, protectedTerms: protectedTerms, within: budget)
    }

    /// Runs Cleanup v2 within `budget`. Returns `nil` when the model is not installed,
    /// fails, or exceeds the budget so the caller can keep the transcript unchanged or fall back.
    func clean(
        _ text: String,
        protectedTerms: [String] = [],
        within budget: TimeInterval
    ) async -> String? {
        guard isAvailable else { return nil }
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return text }
        let gate = CleanupV2OnceGate()
        return await withCheckedContinuation { (continuation: CheckedContinuation<String?, Never>) in
            queue.async {
                let cleaned = try? self.cleanOnQueue(text, protectedTerms: protectedTerms)
                if gate.claim() {
                    continuation.resume(returning: cleaned)
                }
            }
            DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + budget) {
                if gate.claim() {
                    continuation.resume(returning: nil)
                }
            }
        }
    }

    /// Synchronous single-line Core ML helper exposed for direct testing with windowed BPE.
    static func scoreWords(
        _ words: [String],
        tokenizer: BpeTokenizer,
        settings: CleanupV2RuntimeSettings,
        runWindow: ([Int32]) throws -> [CleanupV2WordLogits]
    ) throws -> CleanupV2ScoredLine {
        var collected: [CleanupV2WordLogits] = []
        collected.reserveCapacity(words.count)
        for window in tokenizer.windows(for: words, maxTokens: settings.maxTokens) {
            let heads = try runWindow(window.inputIDs)
            guard heads.count == window.inputIDs.count else {
                throw EngineError.badOutputShape("token count")
            }
            for position in window.firstTokenPositions {
                guard position < heads.count else {
                    throw EngineError.badOutputShape("firstTokenPosition")
                }
                collected.append(heads[position])
            }
        }
        guard collected.count == words.count else {
            throw EngineError.badOutputShape("word count")
        }
        return CleanupV2ScoredLine(words: collected, decode: settings.decode)
    }

    // MARK: Queue-Isolated Pipeline

    private func cleanOnQueue(_ text: String, protectedTerms: [String]) throws -> String {
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        let lineWords: [[String]] = lines.map { line in
            line.split(whereSeparator: \.isWhitespace).map(String.init)
        }
        guard lineWords.contains(where: { !$0.isEmpty }) else {
            return text
        }

        let protected = CleanupGuard.protectedTerms(protectedTerms)
        let compounds = CleanupV2Post.CompoundVocabulary(terms: protectedTerms)

        var cleanedLines: [String] = []
        cleanedLines.reserveCapacity(lines.count)
        for (line, words) in zip(lines, lineWords) {
            if words.isEmpty {
                cleanedLines.append(line)
                continue
            }
            let scored = try scoreLineOnQueue(words)
            guard scored.words.count == words.count else {
                throw EngineError.badOutputShape("word count")
            }
            var tags = CleanupV2Decoder.decodeTags(scored.words, config: scored.decode)
            CleanupV2Decoder.protect(words: words, tags: &tags, protectedTerms: protected)
            let rendered = compounds.join(
                CleanupV2Decoder.renderV22(words, tags: tags, config: scored.decode)
            )
            if rendered.isEmpty || rendered == words.joined(separator: " ") {
                cleanedLines.append(line)
                continue
            }
            let leading = String(line.prefix(while: \.isWhitespace))
            let trailing = String(line.reversed().prefix(while: \.isWhitespace).reversed())
            cleanedLines.append("\(leading)\(rendered)\(trailing)")
        }

        let joined = cleanedLines.joined(separator: "\n")
        let normalized = CleanupV2Post.normalizeMixedDotEmails(joined)
        return CleanupV2Post.alignEmailHandles(normalized)
    }

    private func scoreLineOnQueue(_ words: [String]) throws -> CleanupV2ScoredLine {
        if let injectedScorer {
            return try injectedScorer(words)
        }
        let state = try loadedOnQueue()
        return try Self.scoreWords(words, tokenizer: state.tokenizer, settings: state.settings) { inputIDs in
            try Self.runCoreML(model: state.model, inputIDs: inputIDs)
        }
    }

    private func loadedOnQueue() throws -> Loaded {
        if let loaded { return loaded }
        let compiledURL = try CleanupV2ModelStore.resolveCompiledModelURL(in: directory)
        let tokenizerData = try Data(contentsOf: directory.appendingPathComponent(CleanupV2ModelStore.tokenizerName))
        let tokenizer = try BpeTokenizer.fromJSON(tokenizerData)

        let runtimeURL = directory.appendingPathComponent(CleanupV2ModelStore.runtimeName)
        let runtimeData = try? Data(contentsOf: runtimeURL)
        let settings = try runtimeData.map { try CleanupV2RuntimeSettings.parse($0) } ?? .default

        let configuration = MLModelConfiguration()
        configuration.computeUnits = computeUnits
        let model: MLModel
        do {
            model = try MLModel(contentsOf: compiledURL, configuration: configuration)
        } catch {
            // Recompile on next load if a cached compiled artifact became unreadable.
            if compiledURL.lastPathComponent.hasPrefix("CleanupTaggerV2.") {
                try? FileManager.default.removeItem(at: compiledURL)
            }
            throw error
        }

        let state = Loaded(model: model, tokenizer: tokenizer, settings: settings)
        loaded = state
        // Warm up once behind the speaker so the first dictation stays inside the 150 ms budget.
        let warmWords = Self.warmUpLine.split(separator: " ").map(String.init)
        _ = try? Self.scoreWords(warmWords, tokenizer: tokenizer, settings: settings) { ids in
            try Self.runCoreML(model: model, inputIDs: ids)
        }
        return state
    }

    private static func runCoreML(model: MLModel, inputIDs: [Int32]) throws -> [CleanupV2WordLogits] {
        let count = inputIDs.count
        guard count > 0 else { throw EngineError.emptyInput }

        let ids = try MLMultiArray(shape: [1, NSNumber(value: count)], dataType: .int32)
        let mask = try MLMultiArray(shape: [1, NSNumber(value: count)], dataType: .int32)
        ids.withUnsafeMutableBufferPointer(ofType: Int32.self) { buffer, strides in
            let step = strides[1]
            for position in 0..<count {
                buffer[position * step] = inputIDs[position]
            }
        }
        mask.withUnsafeMutableBufferPointer(ofType: Int32.self) { buffer, strides in
            let step = strides[1]
            for position in 0..<count {
                buffer[position * step] = 1
            }
        }

        let input = try MLDictionaryFeatureProvider(dictionary: [
            "input_ids": MLFeatureValue(multiArray: ids),
            "attention_mask": MLFeatureValue(multiArray: mask),
        ])
        let output = try model.prediction(from: input)

        let actions = try readHead(output, name: "action_logits", length: count, classes: CleanupV2WordLogits.actionCount)
        let puncts = try readHead(output, name: "punct_logits", length: count, classes: CleanupV2WordLogits.punctCount)
        let cases = try readHead(output, name: "case_logits", length: count, classes: CleanupV2WordLogits.caseCount)
        let spans = try readHead(output, name: "span_logits", length: count, classes: CleanupV2WordLogits.spanCount)

        var result: [CleanupV2WordLogits] = []
        result.reserveCapacity(count)
        for index in 0..<count {
            result.append(CleanupV2WordLogits(
                action: actions[index],
                punct: puncts[index],
                casing: cases[index],
                span: spans[index]
            ))
        }
        return result
    }

    private static func readHead(
        _ output: MLFeatureProvider,
        name: String,
        length: Int,
        classes: Int
    ) throws -> [[Float]] {
        guard let scores = output.featureValue(for: name)?.multiArrayValue,
              scores.shape.count == 3,
              scores.shape[1].intValue == length,
              scores.shape[2].intValue == classes else {
            throw EngineError.badOutputShape(name)
        }
        let rowStride = scores.strides[1].intValue
        let classStride = scores.strides[2].intValue
        var rows = [[Float]](repeating: [Float](repeating: 0, count: classes), count: length)
        if scores.dataType == .float32 {
            scores.withUnsafeBufferPointer(ofType: Float.self) { buffer in
                for row in 0..<length {
                    for col in 0..<classes {
                        rows[row][col] = buffer[row * rowStride + col * classStride]
                    }
                }
            }
        } else {
            for row in 0..<length {
                for col in 0..<classes {
                    rows[row][col] = scores[[0, NSNumber(value: row), NSNumber(value: col)]].floatValue
                }
            }
        }
        return rows
    }
}

private nonisolated final class CompileResultBox: @unchecked Sendable {
    private let lock = NSLock()
    private var result: Result<URL, Error> = .failure(
        CleanupV2ModelStore.StoreError.compileFailed("The cleanup model did not compile.")
    )

    func set(_ value: Result<URL, Error>) {
        lock.withLock { result = value }
    }

    func get() throws -> URL {
        try lock.withLock { try result.get() }
    }
}

private nonisolated final class CleanupV2OnceGate: @unchecked Sendable {
    private let lock = NSLock()
    private var claimed = false

    func claim() -> Bool {
        lock.withLock {
            guard !claimed else { return false }
            claimed = true
            return true
        }
    }
}
