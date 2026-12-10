import CoreML
import Darwin
import FluidAudio
import Foundation

/// Settings › Dictation › Speech model in keyboard (on unless turned off): the keyboard's own dictation
/// transcribed with Parakeet on the Neural Engine, in the keyboard's process, so Hex needn't be
/// open or warm.
/// English uses Parakeet V2; a language Settings › Dictation › Model: Multilingual dictates uses Parakeet
/// Ultra. Both load from the App Group (`SpeechModelStore`), after the keyboard's first frame
/// and launch work (`warmUp`), and stay loaded while the keyboard's process lives, until a
/// memory warning. The first load compiles the model for the Neural Engine (17 s for V2, 12 s
/// for Ultra on an iPhone 17 Pro on FluidAudio 0.15.5; re-measure on 0.18.x); dictation never
/// waits for it. Whenever the experiment is off
/// or the model isn't loaded, on the Neural Engine and within the keyboard's memory
/// (`KeyboardParakeetBudget`), `KeyboardTranscription` uses Apple's speech recognition,
/// exactly as with the experiment off.
@MainActor
final class KeyboardParakeet {
    static let shared = KeyboardParakeet()

    struct Choice: Equatable {
        let multilingual: Bool
        /// BCP 47: the language the text goes through Hex's steps in.
        let language: String

        var directory: URL { multilingual ? SpeechModelStore.availableParakeetUltra : SpeechModelStore.parakeetV2 }
        var engineName: String { multilingual ? "Parakeet Ultra (keyboard)" : "Parakeet V2 (keyboard)" }
        var label: String { multilingual ? "parakeet-ultra" : "parakeet-v2" }
    }

    struct Transcript {
        let text: String
        let language: SpeechLanguage
        let engine: String
    }

    private struct Loaded {
        let multilingual: Bool
        let manager: AsrManager
        let seconds: Double
        let cold: Bool
        let at: Date
    }

    private var loaded: Loaded?
    private var loadTask: Task<Void, Never>?
    /// Models that didn't load or didn't run on the Neural Engine in this process.
    private var setAside: Set<Bool> = []
    /// Whether this process counted what the last one left running (`KeyboardParakeetKillGuard`).
    private var notedLaunch = false
    private var memoryWarnedAt: Date?
    private var isTranscribing = false
    /// A live-words read (`preview`) still running, which the dictation's own read waits for.
    private var previewInFlight: Task<String?, Never>?
    /// The dictation's own read is waiting for `previewInFlight`: no new live-words read starts.
    private var dictationWaiting = false
    private var releasesAfterTranscription = false
    private var lastNote = ""

    /// A load is under way (the first one compiles the model, and its footprint rises).
    var isLoading: Bool { loadTask != nil }

    /// A load past this is logged; it goes on, and Hex's row stops saying it's getting ready.
    static let loadPatience: TimeInterval = 180
    /// Evidence the model is on the Neural Engine: the keyboard's Neural Engine memory, which
    /// rose 468 MB (V2) and 607 MB (Ultra) on the iPhone 17 Pro (measured on FluidAudio 0.15.5;
    /// re-measure on a physical iPhone on 0.18.5).
    static let neuralEngineEvidence = 100 * KeyboardParakeetBudget.megabyte
    /// After a memory warning, no new load in this process for this long.
    static let reloadAfterWarning: TimeInterval = 300
    /// A load this long compiled the model: on an iPhone 17 Pro on FluidAudio 0.15.5 a load
    /// Core ML had compiled before took 0.3 s, one that compiled 11.6 s (Ultra) to 16.5 s (V2).
    static let compilingLoad: TimeInterval = 5

    /// The model the keyboard would transcribe with, or nil for Apple's speech recognition,
    /// resolved from the shared `KeyboardParakeetPlan`.
    nonisolated static func choice() -> Choice? {
        guard let picked = KeyboardParakeetPlan.current().modelChoice else { return nil }
        return Choice(multilingual: picked.model.isMultilingual, language: picked.language)
    }

    /// After the keyboard's first frame and launch work: notes the keyboard's memory limit for
    /// Hex's download, then loads the model it would use, off the main thread, when it fits.
    /// `memoryWarned`: iOS warned the keyboard's view controller about memory since it opened.
    func warmUp(memoryWarned: Bool = false) {
        let measured = Self.memory()
        if measured.available > 0 {
            KeyboardParakeetSettings().recordKeyboardLimit(measured.footprint + measured.available)
        }
        if !notedLaunch {
            notedLaunch = true
            KeyboardParakeetKillGuard.noteLaunch()
        }
        // Never load Parakeet alongside the Labs 14-language model inside the keyboard extension.
        if KeyboardCohereNano.wantsTakeover() {
            releaseForOtherModel()
            return
        }
        // No model for this keyboard (`KeyboardParakeetPlan`): Hex reads the same plan and says
        // why itself (a limit under 131 MB, another language, nothing downloaded).
        guard let choice = Self.choice() else { return }
        let settings = KeyboardParakeetSettings()
        if loaded?.multilingual == choice.multilingual {
            // Still loaded: say so again if Hex cleared it (the switch turned off and on).
            if settings.keyboardState?.state != .ready {
                settings.setKeyboardState(.ready, multilingual: choice.multilingual)
            }
            return
        }
        // Try again in Hex, or a model Hex removed: what didn't load in this process may load now.
        if settings.purgesCompiled {
            setAside.removeAll()
            KeyboardParakeetKillGuard.forget()
        }
        // A load or transcription of this model ended the keyboard twice in a row: loading it
        // again would most likely end it again, and iOS would show the system keyboard each time.
        if KeyboardParakeetKillGuard.isSetAside(multilingual: choice.multilingual) {
            note("parakeet: \(choice.label) set aside, it ended the keyboard twice in a row \(Self.memory())")
            settings.setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .loadFailed)
            return
        }
        // A load in flight said `.preparing`; one set aside said why when it was.
        guard loadTask == nil, !setAside.contains(choice.multilingual) else { return }
        // iOS warned this keyboard about memory (this view controller, or within
        // `reloadAfterWarning`): no load, and the page says so rather than what an older
        // keyboard last said.
        if memoryWarned || memoryWarnedAt.map({ Date().timeIntervalSince($0) < Self.reloadAfterWarning }) == true {
            note("parakeet: \(choice.label) not loaded after a memory warning")
            settings.setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .shortOfMemory)
            return
        }
        let memory = Self.memory()
        guard KeyboardParakeetBudget.allowsLoad(footprint: memory.footprint, available: memory.available) else {
            note("parakeet: \(choice.label) not loaded, short of memory \(memory)")
            // What was free goes with it, for Settings' line; it stays on the iPhone.
            settings.setKeyboardState(
                .unavailable, multilingual: choice.multilingual, reason: .shortOfMemory, free: memory.available
            )
            return
        }
        guard Self.hasNeuralEngine else {
            note("parakeet: no Neural Engine here")
            setAside.insert(choice.multilingual)
            settings.setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .noNeuralEngine)
            return
        }
        if loaded != nil { release(reason: "language changed") }
        // Hex removed the model the person switched away from: its compiled copy goes too.
        if settings.purgesCompiled {
            settings.purgesCompiled = false
            Self.purgeCompiledModels()
        }
        settings.setKeyboardState(.preparing, multilingual: choice.multilingual)
        KeyboardProbeLog.shared.write("parakeet: loading \(choice.label) \(memory)")
        let started = Date()
        let checksPlanFirst = ProcessInfo.processInfo.operatingSystemVersion.majorVersion < 27
        let loads = KeyboardParakeetKillGuard.loads(multilingual: choice.multilingual)
        loads.begin()
        loadTask = Task { [weak self] in
            var loadedOK = false
            defer { loads.end(loaded: loadedOK) }
            let precheckedPlan = checksPlanFirst ? await Self.plansNeuralEngine(choice) : nil
            if Task.isCancelled { return }
            if let precheckedPlan, !precheckedPlan {
                guard let self else { return }
                self.loadTask = nil
                self.setAside.insert(choice.multilingual)
                settings.setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .notOnNeuralEngine)
                KeyboardProbeLog.shared.write("parakeet: \(choice.label) not on the Neural Engine, Apple's speech recognition \(Self.memory())")
                return
            }
            let neuralBefore = Self.memory().neural
            do {
                let manager = try await Self.load(choice)
                let after = Self.memory()
                guard let self, !Task.isCancelled,
                      self.memoryWarnedAt.map({ $0 < started }) ?? true else {
                    await manager.cleanup()
                    return
                }
                let onEngine: Bool
                if let precheckedPlan {
                    onEngine = precheckedPlan
                } else if after.neural - neuralBefore >= Self.neuralEngineEvidence {
                    onEngine = true
                } else if after.neural == 0 {
                    // Release the 4 loaded models BEFORE inspecting MLComputePlan so the encoder
                    // is never resident twice in the 60 MB keyboard extension.
                    await manager.cleanup()
                    if await Self.plansNeuralEngine(choice), !Task.isCancelled,
                       self.memoryWarnedAt.map({ $0 < started }) ?? true {
                        let reloaded = try await Self.load(choice)
                        guard !Task.isCancelled, self.memoryWarnedAt.map({ $0 < started }) ?? true else {
                            await reloaded.cleanup()
                            return
                        }
                        self.loadTask = nil
                        let seconds = Date().timeIntervalSince(started)
                        let cold = seconds >= Self.compilingLoad
                        self.loaded = Loaded(multilingual: choice.multilingual, manager: reloaded, seconds: seconds, cold: cold, at: Date())
                        loadedOK = true
                        settings.setKeyboardState(.ready, multilingual: choice.multilingual)
                        settings.setLoadedOnce(true, multilingual: choice.multilingual)
                        return
                    }
                    onEngine = false
                } else {
                    onEngine = false
                }
                self.loadTask = nil
                let seconds = Date().timeIntervalSince(started)
                guard onEngine else {
                    await manager.cleanup()
                    self.setAside.insert(choice.multilingual)
                    settings.setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .notOnNeuralEngine)
                    KeyboardProbeLog.shared.write("parakeet: \(choice.label) not on the Neural Engine, Apple's speech recognition \(Self.memory())")
                    return
                }
                let cold = seconds >= Self.compilingLoad
                self.loaded = Loaded(multilingual: choice.multilingual, manager: manager, seconds: seconds, cold: cold, at: Date())
                loadedOK = true
                settings.setKeyboardState(.ready, multilingual: choice.multilingual)
                settings.setLoadedOnce(true, multilingual: choice.multilingual)
                KeyboardProbeLog.shared.write(
                    "parakeet: \(choice.label) loaded in \(String(format: "%.1f", seconds)) s (\(cold ? "cold" : "warm")) \(after)"
                )
            } catch is CancellationError {
                self?.loadTask = nil
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.loadTask = nil
                self.setAside.insert(choice.multilingual)
                settings.setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .loadFailed)
                KeyboardProbeLog.shared.write("parakeet: \(choice.label) didn't load: \(error) \(Self.memory())")
            }
        }
        // A load still going isn't one the keyboard can't use, so it's only logged. It used to
        // say `.unavailable`: a keyboard suspended mid-load that came back after 3 minutes said
        // so seconds before the load finished.
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(Self.loadPatience))
            guard let self, self.loadTask != nil, self.loaded == nil else { return }
            KeyboardProbeLog.shared.write("parakeet: \(choice.label) still loading after \(Int(Self.loadPatience)) s")
        }
    }

    /// Transcribes `url` with the loaded model, or returns nil for Apple's speech recognition
    /// (with the reason in the probe log): the experiment off, the model not loaded yet, another
    /// transcription running, a recording longer than `KeyboardParakeetBudget.longestAudio` or
    /// without the room it needs, nothing heard, or an error.
    func transcribe(_ url: URL, audioSeconds: Double) async -> Transcript? {
        guard let choice = Self.choice() else { return nil }
        // A live-words read still running ends first, so the dictation never goes to Apple's
        // speech recognition for it; no new one starts meanwhile (talk, Send, talk keeps the
        // capture and its live words going).
        if let preview = previewInFlight {
            dictationWaiting = true
            _ = await preview.value
            dictationWaiting = false
        }
        let before = Self.memory()
        func fallback(_ reason: String) -> Transcript? {
            KeyboardProbeLog.shared.write("parakeet: dictation engine=apple (\(reason)) audio=\(String(format: "%.1f", audioSeconds)) s \(before)")
            return nil
        }
        guard let loaded, loaded.multilingual == choice.multilingual else {
            return fallback(loadTask != nil ? "\(choice.label) still loading" : "\(choice.label) not loaded")
        }
        guard !isTranscribing else { return fallback("another transcription running") }
        // Recordings past the keyboard's 90 s Parakeet cap hand over to Apple's speech recognition.
        guard audioSeconds <= KeyboardParakeetBudget.longestAudio else {
            return fallback("longer than \(Int(KeyboardParakeetBudget.longestAudio)) s")
        }
        guard KeyboardParakeetBudget.allowsTranscription(
            footprint: before.footprint, available: before.available, audioSeconds: audioSeconds
        ) else {
            return fallback("short of memory for \(String(format: "%.0f", audioSeconds)) s of audio")
        }
        isTranscribing = true
        let runs = KeyboardParakeetKillGuard.loads(multilingual: choice.multilingual)
        runs.begin()
        var ranOK = false
        defer {
            runs.end(loaded: ranOK)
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
            let manager = loaded.manager
            let layers = await manager.decoderLayerCount
            var state = TdtDecoderState.make(decoderLayers: layers)
            let result = try await manager.transcribe(url, decoderState: &state)
            ranOK = true
            let seconds = Date().timeIntervalSince(started)
            let peak = sampler.stop()
            let text = result.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { return fallback("\(choice.label) heard nothing") }
            KeyboardProbeLog.shared.write(String(
                format: "parakeet: dictation engine=%@ limit=%.0f MB footprint before=%.1f MB peak=%.1f MB load=%.1f s (%@, %.0f s ago) transcribe=%.2f s audio=%.1f s neural=%.0f MB",
                choice.label, Self.mb(before.footprint + before.available), Self.mb(before.footprint), Self.mb(peak),
                loaded.seconds, loaded.cold ? "cold" : "warm", Date().timeIntervalSince(loaded.at), seconds, audioSeconds,
                Self.mb(Self.memory().neural)
            ))
            return Transcript(
                text: text,
                language: SpeechLanguage(locale: Locale(identifier: choice.language), module: .speech),
                engine: choice.engineName
            )
        } catch {
            _ = sampler.stop()
            return fallback("\(choice.label) failed: \(error)")
        }
    }

    /// Whether the dictation starting now would be read by Parakeet, so live words can come
    /// from it too (Settings › Labs › Live words from the speech model): the model the keyboard
    /// would use is loaded, and the 14-language model isn't taking over.
    var readsLiveWords: Bool {
        guard ParakeetLiveWordsSettings().isEnabled, !KeyboardCohereNano.wantsTakeover(),
              let choice = Self.choice(), let loaded else { return false }
        return loaded.multilingual == choice.multilingual
    }

    /// Live words: the recording so far (16 kHz) read with the loaded model, or nil when it
    /// can't run now (the model not loaded, another read running, past `longestAudio`, short of
    /// memory, or an error). `reuse` is the recording's, so windows already read aren't decoded
    /// again. The dictation's own read (`transcribe`) waits for one still running.
    func preview(_ samples: [Float], reuse: BatchWindowReuseContext) async -> String? {
        guard let choice = Self.choice(), let loaded, loaded.multilingual == choice.multilingual,
              !isTranscribing, !dictationWaiting else { return nil }
        let seconds = Double(samples.count) / ParakeetLiveWords.sampleRate
        let memory = Self.memory()
        guard KeyboardParakeetBudget.allowsTranscription(
            footprint: memory.footprint, available: memory.available, audioSeconds: seconds
        ) else { return nil }
        isTranscribing = true
        let manager = loaded.manager
        let read = Task { [weak self] () -> String? in
            // Cleared before the read's value is seen, so `transcribe` waiting on it finds no read running.
            defer { self?.endPreview() }
            let layers = await manager.decoderLayerCount
            var state = TdtDecoderState.make(decoderLayers: layers)
            guard let result = try? await manager.transcribe(samples, decoderState: &state, reuse: reuse) else {
                return nil
            }
            return result.text.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        previewInFlight = read
        return await read.value
    }

    private func endPreview() {
        previewInFlight = nil
        isTranscribing = false
        if releasesAfterTranscription {
            releasesAfterTranscription = false
            release(reason: "memory warning")
        }
    }

    /// iOS warned the keyboard about memory: the model goes, now or once its transcription
    /// ends, and no new load starts in this process for `reloadAfterWarning`.
    func handleMemoryWarning() {
        memoryWarnedAt = Date()
        if let inFlight = loadTask {
            loadTask = nil
            inFlight.cancel()
            if KeyboardParakeetSettings().isEnabled, let choice = Self.choice() {
                KeyboardParakeetSettings().setKeyboardState(.unavailable, multilingual: choice.multilingual, reason: .shortOfMemory)
            }
            KeyboardProbeLog.shared.write("parakeet: load cancelled for a memory warning \(Self.memory())")
        }
        guard loaded != nil else { return }
        if isTranscribing {
            releasesAfterTranscription = true
        } else {
            release(reason: "memory warning")
        }
    }

    /// Unloads Parakeet when another in-keyboard speech model takes over.
    func releaseForOtherModel() {
        if let inFlight = loadTask {
            loadTask = nil
            inFlight.cancel()
        }
        guard loaded != nil else { return }
        if isTranscribing {
            releasesAfterTranscription = true
        } else {
            release(reason: "14-language model active")
        }
    }

    private func release(reason: String) {
        guard let current = loaded else { return }
        loaded = nil
        Task { await current.manager.cleanup() }
        if KeyboardParakeetSettings().isEnabled {
            KeyboardParakeetSettings().setKeyboardState(nil)
        }
        KeyboardProbeLog.shared.write("parakeet: released (\(reason)) \(Self.memory())")
    }

    private func note(_ message: String) {
        guard message != lastNote else { return }
        lastNote = message
        KeyboardProbeLog.shared.write(message)
    }

    /// Removes Core ML's compiled copies in the keyboard's Caches (`com.apple.e5rt.e5bundlecache`,
    /// 234 MB for English's model on an iPhone 17 Pro), once Hex removed the model the person
    /// switched away from (`KeyboardParakeetSettings.purgesCompiled`). Only before a load, with
    /// nothing loaded: the picked model compiles again (12 to 17 s, Apple's speech recognition
    /// meanwhile). The Neural Engine's own cache is iOS's (`com.apple.aned`), out of reach.
    nonisolated static func purgeCompiledModels() {
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        var folders = [caches.appendingPathComponent("com.apple.e5rt.e5bundlecache", isDirectory: true)]
        if let bundle = Bundle.main.bundleIdentifier {
            folders.append(caches.appendingPathComponent(bundle, isDirectory: true)
                .appendingPathComponent("com.apple.e5rt.e5bundlecache", isDirectory: true))
        }
        for folder in folders where FileManager.default.fileExists(atPath: folder.path) {
            let removed = (try? FileManager.default.removeItem(at: folder)) != nil
            KeyboardProbeLog.shared.write("parakeet: compiled copies \(removed ? "removed" : "not removed") at \(folder.lastPathComponent)")
        }
    }

    // MARK: - Loading

    /// The four models as the app loads Parakeet (the preprocessor on the CPU, the rest on the
    /// CPU and Neural Engine, never the GPU, which a keyboard may only use in the background
    /// role), off the main thread; one chunk at a time.
    nonisolated private static func load(_ choice: Choice) async throws -> AsrManager {
        try Task.checkCancellation()
        let models = try loadModels(choice)
        try Task.checkCancellation()
        // Recordings longer than one 15 s encoder window map the 16 kHz mono PCM16 WAV in place
        // (`PcmWavLayout`) rather than materializing a whole-recording [Float] buffer.
        let manager = AsrManager(
            config: ASRConfig(
                parallelChunkConcurrency: 1,
                streamingThreshold: ASRConstants.maxModelSamples
            )
        )
        try await manager.loadModels(models)
        return manager
    }

    /// Mirrors `AsrModels.loadLocal(from:version:)` with `AsrModelVersion.ultra` / `.v2`,
    /// checking `Task.checkCancellation()` before each `.mlmodelc` bundle so a memory warning
    /// during encoder compilation stops before loading the decoder and joint.
    nonisolated private static func loadModels(_ choice: Choice) throws -> AsrModels {
        let directory = choice.directory
        let version: AsrModelVersion = choice.multilingual ? .ultra : .v2
        func model(_ name: String, _ units: MLComputeUnits) throws -> MLModel {
            try Task.checkCancellation()
            let configuration = AsrModels.defaultConfiguration()
            configuration.computeUnits = units
            return try MLModel(contentsOf: directory.appendingPathComponent(name), configuration: configuration)
        }
        let preprocessor = try model(ModelNames.ASR.preprocessorFile, .cpuOnly)
        let encoder = try model(ModelNames.ASR.encoderFile, .cpuAndNeuralEngine)
        let decoder = try model(ModelNames.ASR.decoderFile, .cpuAndNeuralEngine)
        let joint = try model(choice.multilingual ? ModelNames.ASR.jointV3File : ModelNames.ASR.jointFile, .cpuAndNeuralEngine)
        let data = try Data(contentsOf: directory.appendingPathComponent(ModelNames.ASR.vocabularyFile))
        var vocabulary: [Int: String] = [:]
        for (key, token) in (try JSONSerialization.jsonObject(with: data) as? [String: String]) ?? [:] {
            if let id = Int(key) { vocabulary[id] = token }
        }
        guard (0..<version.blankId).allSatisfy({ vocabulary[$0] != nil }) else {
            throw AsrModelsError.loadingFailed("Local vocabulary must contain every token before the blank ID")
        }
        let configuration = AsrModels.defaultConfiguration()
        return AsrModels(
            encoder: encoder,
            preprocessor: preprocessor,
            decoder: decoder,
            joint: joint,
            configuration: configuration,
            vocabulary: vocabulary,
            version: version
        )
    }

    nonisolated private static var hasNeuralEngine: Bool {
        MLModel.availableComputeDevices.contains { device in
            if case .neuralEngine = device { return true }
            return false
        }
    }

    /// Whether Core ML puts most of the encoder's work on the Neural Engine.
    nonisolated private static func plansNeuralEngine(_ choice: Choice) async -> Bool {
        let configuration = AsrModels.defaultConfiguration()
        configuration.computeUnits = .cpuAndNeuralEngine
        guard let plan = try? await MLComputePlan.load(
            contentsOf: choice.directory.appendingPathComponent(ModelNames.ASR.encoderFile),
            configuration: configuration
        ), case .program(let program) = plan.modelStructure else { return false }
        var neural = 0.0
        var total = 0.0
        func walk(_ block: MLModelStructure.Program.Block) {
            for operation in block.operations {
                let weight = plan.estimatedCost(of: operation)?.weight ?? 0
                total += weight
                if case .neuralEngine = plan.deviceUsage(for: operation)?.preferred { neural += weight }
                operation.blocks.forEach(walk)
            }
        }
        program.functions.values.forEach { walk($0.block) }
        return total > 0 && neural / total >= 0.5
    }

    // MARK: - Memory

    struct Memory: CustomStringConvertible {
        let footprint: Int
        let available: Int
        /// The Neural Engine's memory for this process, outside the footprint iOS limits.
        let neural: Int

        var description: String {
            String(
                format: "[limit %.0f MB, footprint %.1f MB, available %.1f MB, neural %.0f MB]",
                KeyboardParakeet.mb(footprint + available), KeyboardParakeet.mb(footprint),
                KeyboardParakeet.mb(available), KeyboardParakeet.mb(neural)
            )
        }
    }

    nonisolated static func memory() -> Memory {
        var info = task_vm_info_data_t()
        var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
        let result = withUnsafeMutablePointer(to: &info) {
            $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
            }
        }
        guard result == KERN_SUCCESS else { return Memory(footprint: 0, available: os_proc_available_memory(), neural: 0) }
        return Memory(
            footprint: Int(info.phys_footprint),
            available: os_proc_available_memory(),
            neural: Int(info.ledger_tag_neural_nofootprint + info.ledger_tag_neural_nofootprint_compressed)
        )
    }

    nonisolated static func mb(_ bytes: Int) -> Double {
        Double(bytes) / Double(KeyboardParakeetBudget.megabyte)
    }
}

/// The highest footprint while a transcription runs, sampled every 20 ms.
nonisolated final class FootprintPeak: @unchecked Sendable {
    private let lock = NSLock()
    private var peak = 0
    private var timer: DispatchSourceTimer?

    func start() {
        #if DEBUG
        let timer = DispatchSource.makeTimerSource(queue: .global(qos: .utility))
        timer.schedule(deadline: .now(), repeating: .milliseconds(20), leeway: .milliseconds(5))
        timer.setEventHandler { [weak self] in
            self?.record(KeyboardParakeet.memory().footprint)
        }
        timer.resume()
        self.timer = timer
        #else
        record(KeyboardParakeet.memory().footprint)
        #endif
    }

    private func record(_ footprint: Int) {
        lock.withLock { peak = max(peak, footprint) }
    }

    func stop() -> Int {
        timer?.cancel()
        timer = nil
        record(KeyboardParakeet.memory().footprint)
        return lock.withLock { peak }
    }
}

/// The keyboard's transcription: Parakeet where `KeyboardParakeet` can, else Apple's speech
/// recognition exactly as before (`KeyboardSpeech`). Returns the engine's name with the text.
@available(iOS 26.0, *)
enum KeyboardTranscription {
    static func transcribe(_ url: URL, hints: [String], audioSeconds: Double) async throws -> (String, SpeechLanguage, String) {
        if CohereNanoSettings().isEnabled,
           let cohere = await KeyboardCohereNano.shared.transcribe(url, audioSeconds: audioSeconds) {
            noteLanguage(cohere.language)
            return (cohere.text, cohere.language, cohere.engine)
        }
        if let parakeet = await KeyboardParakeet.shared.transcribe(url, audioSeconds: audioSeconds) {
            noteLanguage(parakeet.language)
            return (parakeet.text, parakeet.language, parakeet.engine)
        }
        let started = Date()
        let (text, language) = try await KeyboardSpeech.transcribe(url, hints: hints)
        if KeyboardParakeetSettings().isEnabled {
            KeyboardProbeLog.shared.write(String(
                format: "parakeet: dictation engine=apple transcribe=%.2f s audio=%.1f s %@",
                Date().timeIntervalSince(started), audioSeconds, KeyboardParakeet.memory().description
            ))
        }
        let engine = language.module == .dictation ? "Apple Speech (keyboard, DictationTranscriber)" : "Apple Speech (keyboard)"
        noteLanguage(language)
        return (text, language, engine)
    }

    /// For Settings' Translate what I say, which checks the pair the keyboard translates.
    private static func noteLanguage(_ language: SpeechLanguage) {
        DictationTranslationSettings().noteKeyboardDictation(in: language.identifier, languages: LanguageSettings())
    }
}
