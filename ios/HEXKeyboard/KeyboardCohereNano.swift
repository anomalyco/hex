import CoreML
import Darwin
import Foundation

/// In-keyboard runtime manager for Settings › Labs › 14-language speech model (`HEXKeyboard`).
/// Contains ZERO network code and ZERO Core ML package compilation; loads only pre-compiled
/// `.mlmodelc` bundles placed in the shared App Group by `HEXMobile`, gated to 8 GB+ iPhones
/// (`physicalMemory >= 7_000_000_000`).
@MainActor
final class KeyboardCohereNano {
    static let shared = KeyboardCohereNano()

    struct Choice: Equatable {
        let language: String
        let tokenID: Int32
        let installed: CohereNanoModelStore.Installed
    }

    private struct Loaded {
        let directory: URL
        let runtime: CohereNanoRuntime
        let seconds: Double
        let cold: Bool
        let at: Date
    }

    nonisolated static let loadGuardModel = "keyboardCohereNano"
    static let engineName = "Cohere Nano (keyboard)"
    static let longestAudio: Double = 35.0
    static let loadPatience: TimeInterval = 180
    static let neuralEngineEvidence = KeyboardParakeet.neuralEngineEvidence
    static let reloadAfterWarning: TimeInterval = 300
    static let compilingLoad: TimeInterval = 5

    private var loaded: Loaded?
    private var loadTask: Task<Void, Never>?
    private var setAside = false
    private var notedLaunch = false
    private var memoryWarnedAt: Date?
    private var isTranscribing = false
    private var releasesAfterTranscription = false
    private var lastNote = ""

    var isLoading: Bool { loadTask != nil }

    nonisolated static func loadGuard(
        defaults: UserDefaults = KeyboardBridge.sharedDefaults ?? .standard
    ) -> ParakeetLoadGuard {
        ParakeetLoadGuard(model: loadGuardModel, defaults: defaults)
    }

    /// True whenever the 14-language model is eligible to take over keyboard dictation so
    /// `KeyboardParakeet` does not load alongside it.
    nonisolated static func wantsTakeover() -> Bool {
        choice() != nil
    }

    nonisolated static func choice() -> Choice? {
        guard CohereNanoSettings().isEnabled,
              KeyboardParakeetSettings().isEnabled,
              CohereNanoModelStore.isKeyboardEligible(),
              !loadGuard().lastLoadWasInterrupted,
              let resolved = CohereNanoSettings.resolvedLanguage(),
              let installed = CohereNanoModelStore.installed() else {
            return nil
        }
        return Choice(language: resolved.identifier, tokenID: resolved.tokenID, installed: installed)
    }

    func warmUp(memoryWarned: Bool = false) {
        let measured = KeyboardParakeet.memory()
        if measured.available > 0 {
            KeyboardParakeetSettings().recordKeyboardLimit(measured.footprint + measured.available)
        }
        if !notedLaunch {
            notedLaunch = true
            Self.loadGuard().noteLaunch()
        }
        let settings = CohereNanoSettings()
        guard let choice = Self.choice() else {
            releaseIfUnused()
            return
        }
        if let current = loaded, current.directory == choice.installed.directory {
            if settings.keyboardState?.state != .ready {
                settings.setKeyboardState(.ready)
            }
            return
        }
        guard loadTask == nil, !setAside else { return }

        if memoryWarned || memoryWarnedAt.map({ Date().timeIntervalSince($0) < Self.reloadAfterWarning }) == true {
            note("cohere-nano: not loaded after a memory warning")
            settings.setKeyboardState(.unavailable, note: "shortOfMemory")
            return
        }
        let memory = KeyboardParakeet.memory()
        guard KeyboardParakeetBudget.allowsLoad(footprint: memory.footprint, available: memory.available) else {
            note("cohere-nano: not loaded, short of memory \(memory)")
            settings.setKeyboardState(.unavailable, note: "shortOfMemory")
            return
        }
        guard Self.hasNeuralEngine else {
            note("cohere-nano: no Neural Engine here")
            setAside = true
            settings.setKeyboardState(.unavailable, note: "noNeuralEngine")
            return
        }
        if loaded != nil {
            release(reason: "bundle changed")
        }

        settings.setKeyboardState(.preparing)
        KeyboardProbeLog.shared.write("cohere-nano: loading \(memory)")
        let started = Date()
        let checksPlanFirst = ProcessInfo.processInfo.operatingSystemVersion.majorVersion < 27
        let installed = choice.installed

        loadTask = Task { [weak self] in
            let precheckedPlan = checksPlanFirst ? await Self.plansNeuralEngine(installed.encoder) : nil
            if Task.isCancelled { return }
            if let precheckedPlan, !precheckedPlan {
                guard let self else { return }
                self.loadTask = nil
                self.setAside = true
                settings.setKeyboardState(.unavailable, note: "notOnNeuralEngine")
                KeyboardProbeLog.shared.write("cohere-nano: not on Neural Engine \(KeyboardParakeet.memory())")
                return
            }
            let loads = Self.loadGuard()
            loads.begin()
            var finishedOK = false
            defer { loads.end(loaded: finishedOK) }

            let neuralBefore = KeyboardParakeet.memory().neural
            do {
                var runtime: CohereNanoRuntime? = try await Task.detached(priority: .utility) {
                    try CohereNanoRuntime(installed: installed)
                }.value
                let after = KeyboardParakeet.memory()
                guard let self, !Task.isCancelled,
                      self.memoryWarnedAt.map({ $0 < started }) ?? true else {
                    runtime = nil
                    return
                }
                let onEngine: Bool
                if let precheckedPlan {
                    onEngine = precheckedPlan
                } else if after.neural - neuralBefore >= Self.neuralEngineEvidence {
                    onEngine = true
                } else if after.neural == 0 {
                    // Release before inspecting MLComputePlan so encoder weights aren't doubled.
                    runtime = nil
                    if await Self.plansNeuralEngine(installed.encoder),
                       !Task.isCancelled,
                       self.memoryWarnedAt.map({ $0 < started }) ?? true {
                        runtime = try await Task.detached(priority: .utility) {
                            try CohereNanoRuntime(installed: installed)
                        }.value
                        onEngine = !Task.isCancelled && (self.memoryWarnedAt.map({ $0 < started }) ?? true)
                    } else {
                        onEngine = false
                    }
                } else {
                    onEngine = false
                }
                self.loadTask = nil
                let seconds = Date().timeIntervalSince(started)
                guard onEngine, let readyRuntime = runtime else {
                    runtime = nil
                    self.setAside = true
                    settings.setKeyboardState(.unavailable, note: "notOnNeuralEngine")
                    KeyboardProbeLog.shared.write("cohere-nano: not on Neural Engine \(KeyboardParakeet.memory())")
                    return
                }
                finishedOK = true
                let cold = seconds >= Self.compilingLoad
                self.loaded = Loaded(
                    directory: installed.directory,
                    runtime: readyRuntime,
                    seconds: seconds,
                    cold: cold,
                    at: Date()
                )
                settings.setKeyboardState(.ready)
                let finalMem = KeyboardParakeet.memory()
                KeyboardProbeLog.shared.write(
                    "cohere-nano: loaded in \(String(format: "%.1f", seconds)) s (\(cold ? "cold" : "warm")) \(finalMem)"
                )
            } catch is CancellationError {
                self?.loadTask = nil
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.loadTask = nil
                self.setAside = true
                settings.setKeyboardState(.unavailable, note: "loadFailed")
                KeyboardProbeLog.shared.write("cohere-nano: didn't load: \(error) \(KeyboardParakeet.memory())")
            }
        }

        Task { [weak self] in
            try? await Task.sleep(for: .seconds(Self.loadPatience))
            guard let self, self.loadTask != nil, self.loaded == nil else { return }
            KeyboardProbeLog.shared.write("cohere-nano: still loading after \(Int(Self.loadPatience)) s")
        }
    }

    func transcribe(_ url: URL, audioSeconds: Double) async -> KeyboardParakeet.Transcript? {
        guard let choice = Self.choice() else { return nil }
        let before = KeyboardParakeet.memory()
        func fallback(_ reason: String) -> KeyboardParakeet.Transcript? {
            KeyboardProbeLog.shared.write(
                "cohere-nano: dictation fallback (\(reason)) audio=\(String(format: "%.1f", audioSeconds)) s \(before)"
            )
            return nil
        }
        guard let loaded, loaded.directory == choice.installed.directory else {
            return fallback(loadTask != nil ? "still loading" : "not loaded")
        }
        guard !isTranscribing else { return fallback("another transcription running") }
        guard audioSeconds <= Self.longestAudio else {
            return fallback("longer than \(Int(Self.longestAudio)) s")
        }
        guard KeyboardParakeetBudget.allowsTranscription(
            footprint: before.footprint,
            available: before.available,
            audioSeconds: audioSeconds
        ) else {
            return fallback("short of memory for \(String(format: "%.0f", audioSeconds)) s of audio")
        }

        isTranscribing = true
        defer {
            isTranscribing = false
            if releasesAfterTranscription {
                releasesAfterTranscription = false
                release(reason: "memory warning")
            }
        }
        let sampler = FootprintPeak()
        sampler.start()
        let started = Date()
        do {
            let runtime = loaded.runtime
            let tokenID = choice.tokenID
            let text = try await Task.detached(priority: .userInitiated) {
                try runtime.transcribe(audioURL: url, languageTokenID: tokenID)
            }.value
            let seconds = Date().timeIntervalSince(started)
            let peak = sampler.stop()
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return fallback("heard nothing") }
            let after = KeyboardParakeet.memory()
            KeyboardProbeLog.shared.write(String(
                format: "cohere-nano: dictation engine=%@ limit=%.0f MB footprint before=%.1f MB peak=%.1f MB available=%.1f MB load=%.1f s (%@, %.0f s ago) transcribe=%.2f s audio=%.1f s neural=%.0f MB",
                Self.engineName,
                KeyboardParakeet.mb(before.footprint + before.available),
                KeyboardParakeet.mb(before.footprint),
                KeyboardParakeet.mb(peak),
                KeyboardParakeet.mb(after.available),
                loaded.seconds,
                loaded.cold ? "cold" : "warm",
                Date().timeIntervalSince(loaded.at),
                seconds,
                audioSeconds,
                KeyboardParakeet.mb(after.neural)
            ))
            return KeyboardParakeet.Transcript(
                text: trimmed,
                language: SpeechLanguage(locale: Locale(identifier: choice.language), module: .speech),
                engine: Self.engineName
            )
        } catch {
            _ = sampler.stop()
            return fallback("failed: \(error)")
        }
    }

    func handleMemoryWarning() {
        memoryWarnedAt = Date()
        if let inFlight = loadTask {
            loadTask = nil
            inFlight.cancel()
            if CohereNanoSettings().isEnabled {
                CohereNanoSettings().setKeyboardState(.unavailable, note: "shortOfMemory")
            }
            KeyboardProbeLog.shared.write("cohere-nano: load cancelled for a memory warning \(KeyboardParakeet.memory())")
        }
        guard loaded != nil else { return }
        if isTranscribing {
            releasesAfterTranscription = true
        } else {
            release(reason: "memory warning")
        }
    }

    func releaseIfUnused() {
        if !CohereNanoSettings().isEnabled {
            setAside = false
        }
        if let inFlight = loadTask {
            loadTask = nil
            inFlight.cancel()
        }
        guard loaded != nil else { return }
        if isTranscribing {
            releasesAfterTranscription = true
        } else {
            release(reason: "disabled or unavailable")
        }
    }

    private func release(reason: String) {
        guard loaded != nil else { return }
        loaded = nil
        if CohereNanoSettings().isEnabled {
            CohereNanoSettings().setKeyboardState(nil)
        }
        KeyboardProbeLog.shared.write("cohere-nano: released (\(reason)) \(KeyboardParakeet.memory())")
    }

    private func note(_ message: String) {
        guard message != lastNote else { return }
        lastNote = message
        KeyboardProbeLog.shared.write(message)
    }

    nonisolated private static var hasNeuralEngine: Bool {
        MLModel.availableComputeDevices.contains { device in
            if case .neuralEngine = device { return true }
            return false
        }
    }

    nonisolated private static func plansNeuralEngine(_ encoderURL: URL) async -> Bool {
        let config = MLModelConfiguration()
        config.computeUnits = .cpuAndNeuralEngine
        guard let plan = try? await MLComputePlan.load(contentsOf: encoderURL, configuration: config),
              case .program(let program) = plan.modelStructure else {
            return false
        }
        var neural = 0.0
        var total = 0.0
        func walk(_ block: MLModelStructure.Program.Block) {
            for operation in block.operations {
                let weight = plan.estimatedCost(of: operation)?.weight ?? 0
                total += weight
                if case .neuralEngine = plan.deviceUsage(for: operation)?.preferred {
                    neural += weight
                }
                operation.blocks.forEach(walk)
            }
        }
        program.functions.values.forEach { walk($0.block) }
        return total > 0 && neural / total >= 0.5
    }
}
