import Foundation
import os

/// Settings › Labs › 14-language speech model transcriber inside `HEXMobile`.
/// Mirrors `ParakeetUltraTranscriber`, backed by the pure-Swift Core ML `CohereNanoRuntime`
/// running strictly on `.cpuAndNeuralEngine` from the shared App Group folder.
actor CohereNanoTranscriber: LocalTranscribing {
    enum TranscriberError: HexDescribedError {
        case notPrepared
        case emptyTranscript
        case notEnoughMemory
        case notDownloaded

        var errorDescription: String? {
            switch self {
            case .notPrepared:
                String(localized: "The 14-language speech model isn't ready.")
            case .emptyTranscript:
                String(localized: "No speech heard.")
            case .notEnoughMemory:
                String(localized: "Not enough memory for the 14-language speech model.")
            case .notDownloaded:
                String(localized: "The 14-language speech model isn't downloaded yet.")
            }
        }
    }

    static let name = DictationEngine.cohereNano.displayName
    nonisolated static var setAsideMessage: String {
        String(localized: "Hex closed while getting the 14-language speech model ready, likely short of memory.")
    }
    static let loadGuardModel = "cohereNano"
    static let compileRecordKey = "cohereNano.compiledForSystem"

    nonisolated static let loadMemory: UInt64 = CohereNanoModelStore.appLoadMemory

    nonisolated static func hasRoomToLoad(available: UInt64) -> Bool {
        CohereNanoModelStore.hasRoomToLoadInApp(available: available)
    }

    nonisolated let engine: DictationEngine = .cohereNano
    let languageIdentifier: String
    let languageTokenID: Int32
    private var runtime: CohereNanoRuntime?

    init(language: String, tokenID: Int32) {
        languageIdentifier = language
        languageTokenID = tokenID
    }

    var languageName: String {
        SpeechLanguagePicker.displayName(for: languageIdentifier)
    }

    /// Returns the resolved language and prompt token ID when the Labs switch is ON, the current
    /// dictation language is supported (or Automatic / auto-LID), the load guard has not set the
    /// model aside, and enough memory is available to load it.
    nonisolated static func chosenLanguage(
        settings: CohereNanoSettings = CohereNanoSettings(),
        languageSettings: LanguageSettings = LanguageSettings(),
        availableMemory: UInt64 = CohereNanoModelStore.currentAvailableMemory(),
        setAside: Bool = ParakeetLoadGuard(model: loadGuardModel).lastLoadWasInterrupted
    ) -> (identifier: String, tokenID: Int32)? {
        guard settings.isEnabled,
              !setAside,
              hasRoomToLoad(available: availableMemory),
              let resolved = CohereNanoSettings.resolvedLanguage(settings: languageSettings) else {
            return nil
        }
        return resolved
    }

    nonisolated static var isCompiled: Bool {
        ParakeetCompileRecord(key: compileRecordKey).isCurrent
    }

    func prepare(
        progressHandler: @escaping @Sendable (ModelPreparationProgress) -> Void
    ) async throws {
        guard runtime == nil else { return }
        guard let installed = CohereNanoModelStore.installed() else {
            throw TranscriberError.notDownloaded
        }

        let compiled = ParakeetCompileRecord(key: Self.compileRecordKey)
        let progress = ParakeetProgressFeed(
            ParakeetPreparationProgress(downloads: false, compiledBefore: compiled.isCurrent),
            emit: progressHandler
        )
        let ticker = Task {
            while !Task.isCancelled {
                progress.tick()
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
        defer { ticker.cancel() }

        let loads = ParakeetLoadGuard(model: Self.loadGuardModel)
        guard Self.hasRoomToLoad(available: CohereNanoModelStore.currentAvailableMemory()) else {
            loads.setAside()
            throw TranscriberError.notEnoughMemory
        }
        loads.begin()
        var loaded = false
        defer { loads.end(loaded: loaded) }

        progress.update { $0.startLoading(at: Date.now.timeIntervalSinceReferenceDate) }
        let created = try await Task.detached(priority: .userInitiated) {
            try CohereNanoRuntime(installed: installed)
        }.value
        try Task.checkCancellation()

        runtime = created
        loaded = true
        compiled.markCurrent()
        progress.update { $0.finish() }
    }

    func transcribe(_ audioURL: URL) async throws -> String {
        guard let runtime else {
            throw TranscriberError.notPrepared
        }
        let tokenID = languageTokenID
        let text = try await Task.detached(priority: .userInitiated) {
            try runtime.transcribe(audioURL: audioURL, languageTokenID: tokenID)
        }.value
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            throw TranscriberError.emptyTranscript
        }
        return trimmed
    }
}

extension CohereNanoTranscriber.TranscriberError: NoSpeechError {
    var meansNoSpeech: Bool { self == .emptyTranscript }
}
