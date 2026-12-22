import Accelerate
import CoreML
import Darwin
import Foundation

/// Settings › Labs › Smart context autocorrect in the keyboard: the typing model, loaded from
/// the App Group and run in the keyboard's own process, on the Neural Engine. It makes no
/// network request and compiles no package: Hex downloads and prepares the model
/// (`TypingLMDownload`), and this loads only what is marked complete there.
///
/// Nothing here runs on the caller's thread but a lookup. Loading, tokenizing and every
/// prediction happen on one serial queue, so at most one prediction's buffers exist at a time;
/// a word boundary asks for the next word's odds (`prefetchBoundary`), a newer boundary
/// replaces a question not yet answered, and a keystroke reads the answer if it is there
/// (`snapshot`) or types exactly as without the model. The first word of a text or a line is
/// never asked about, and neither is a field the engine keeps it out of.
///
/// Memory decides everything else (`TypingLMBudget`): it loads only with room to spare, more
/// for the first load in this process, lets go at once on a memory warning (then not again for
/// five minutes), and steps aside for the keyboard's own dictation where the limit is tight.
nonisolated final class KeyboardNeuralLM: TypingLMScoring, @unchecked Sendable {
    static let shared = KeyboardNeuralLM()

    enum Status: Equatable, Sendable {
        case unloaded
        case loading
        case ready
        /// Let go while the keyboard dictates on an iPhone with little room (`yieldForDictation`).
        case yielded
        case unavailable(Reason)

        /// Compact name for `session_start.settings.smartContextState`.
        var logName: String {
            switch self {
            case .unloaded: "unloaded"
            case .loading: "loading"
            case .ready: "loaded"
            case .yielded: "yielded"
            case .unavailable(let reason): reason.rawValue
            }
        }
    }

    /// Structured lifecycle transition for opt-in typing logs (never carries typed text).
    struct LifecycleEvent: Equatable, Sendable {
        var state: String
        var reason: Reason?
        var loadMS: Double?
        var availMB: Int

        var logFields: [TypingLogField] {
            var fields = [TypingLogField("state", .string(state))]
            if let reason { fields.append(TypingLogField("reason", .string(reason.rawValue))) }
            if let loadMS { fields.append(TypingLogField("load_ms", .number(loadMS, places: 2))) }
            fields.append(TypingLogField("avail_mb", .int(availMB)))
            return fields
        }
    }

    enum Reason: String, Equatable, Sendable {
        case notInstalled
        case shortOfMemory
        case memoryWarning
        case notOnNeuralEngine
        case loadFailed
        /// The keyboard ended while it last loaded this model: not tried again for a week,
        /// or until the switch is turned on again.
        case loadInterrupted
    }

    /// Where the work runs: its own queue, or for tests and the typing gate the caller's
    /// thread, so every answer is there when the call returns.
    enum Execution: Sendable { case background, immediate }

    struct Memory: Sendable, CustomStringConvertible {
        var footprint: Int
        var available: Int
        /// The Neural Engine's memory for this process, outside the footprint iOS limits.
        var neural: Int

        var description: String {
            let mb = Double(TypingLMBudget.megabyte)
            return String(
                format: "[limit %.0f MB, footprint %.1f MB, available %.1f MB, neural %.0f MB]",
                Double(footprint + available) / mb, Double(footprint) / mb, Double(available) / mb, Double(neural) / mb
            )
        }

        static func current() -> Memory {
            var info = task_vm_info_data_t()
            var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
            let result = withUnsafeMutablePointer(to: &info) {
                $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) {
                    task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
                }
            }
            let available = Int(os_proc_available_memory())
            guard result == KERN_SUCCESS else { return Memory(footprint: 0, available: available, neural: 0) }
            return Memory(
                footprint: Int(info.phys_footprint),
                available: available,
                neural: Int(info.ledger_tag_neural_nofootprint + info.ledger_tag_neural_nofootprint_compressed)
            )
        }
    }

    /// The model's window: 32 tokens in, each position's odds for the next token out.
    static let window = 32
    /// How many whole words a boundary keeps for the strip (`TypingLMSnapshot.topWords`):
    /// enough that the valid ones fill three slots even when the model's best ids are pieces.
    static let stripWords = 24
    /// In the App Group: the compiled model a keyboard is loading, and when it began.
    static let loadingKey = "experiments.smartContextAutocorrect.loading"
    /// In the keyboard's own defaults: the compiled model Core ML has compiled here before.
    static let loadedKey = "typingLM.loaded"
    /// How long a load that the keyboard did not live through keeps the model set aside:
    /// whatever ended it then would most likely end it again.
    static let interruptedFor: TimeInterval = 7 * 24 * 60 * 60

    private let queue = DispatchQueue(label: "anomaly.hex.keyboard-neural-lm", qos: .userInitiated)
    private let lock = NSLock()
    private var state = Status.unloaded
    private var generation: UInt64 = 0
    private var cached: TypingLMSnapshot?
    /// Told on `queue` when a boundary's snapshot is stored (`setBoundaryObserver`).
    private var boundaryObserver: (@Sendable (String) -> Void)?
    /// The boundary being worked out, and the one the keyboard is at (asked again once loaded).
    private var pendingKey: String?
    private var wantedKey: String?
    private var memoryWarnedAt: Date?
    /// Why the last try loaded nothing, so a keyboard that tries every second says it once.
    private var lastGaveUp: Reason?
    private var cachedPrefetchMS: Double?
    private var logger: (@Sendable (String) -> Void)?
    private var lifecycleObserver: (@Sendable (LifecycleEvent) -> Void)?
    /// Owned by `queue`.
    private var runtime: Runtime?
    /// The table of the model's words the live decoder asked for, once built.
    private var wordRequest: TypingLMWordTable.Request?
    private var wordTable: TypingLMWordTable?

    private let execution: Execution
    private let locate: @Sendable () -> TypingLMModelStore.Installed?
    private let memory: @Sendable () -> Memory
    private let shared: UserDefaults?
    private let local: UserDefaults
    private let requiresNeuralEngine: Bool
    private let now: @Sendable () -> Date

    init(
        execution: Execution = .background,
        locate: @escaping @Sendable () -> TypingLMModelStore.Installed? = { TypingLMModelStore.installed() },
        memory: @escaping @Sendable () -> Memory = { Memory.current() },
        shared: UserDefaults? = KeyboardBridge.sharedDefaults,
        local: UserDefaults = .standard,
        requiresNeuralEngine: Bool = KeyboardNeuralLM.deviceHasNeuralEngine,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.execution = execution
        self.locate = locate
        self.memory = memory
        self.shared = shared
        self.local = local
        self.requiresNeuralEngine = requiresNeuralEngine
        self.now = now
    }

    var status: Status { lock.withLock { state } }

    /// Where it says what it did (the keyboard's probe log): states, memory and times, never text.
    func setLog(_ log: (@Sendable (String) -> Void)?) {
        lock.withLock { logger = log }
    }

    /// Observer for opt-in typing log `typing_model` lifecycle events; nil when logging is off.
    func setLifecycleObserver(_ observer: (@Sendable (LifecycleEvent) -> Void)?) {
        lock.withLock { lifecycleObserver = observer }
    }

    /// Told off the caller's thread once a boundary's odds are stored, with its context key: a
    /// strip showing that boundary's next word reads them then, without waiting for a key.
    func setBoundaryObserver(_ observer: (@Sendable (String) -> Void)?) {
        lock.withLock { boundaryObserver = observer }
    }

    var lastPrefetchMS: Double? { lock.withLock { cachedPrefetchMS } }

    func lookupState(leftContext: String) -> TypingLMLookupState {
        let key = TypingLMContext.key(leftContext)
        return lock.withLock {
            guard state == .ready else { return .unloaded }
            if key.isEmpty { return .word0 }
            if cached?.contextKey == key { return .hit }
            if pendingKey == key { return .notReady }
            if cached != nil { return .stale }
            return .notReady
        }
    }

    /// The simulator has no Neural Engine: there the model runs on the CPU, which is all a
    /// test needs. An iPhone always has one; without it the model would not load.
    static var deviceHasNeuralEngine: Bool {
        #if targetEnvironment(simulator)
        false
        #else
        true
        #endif
    }

    // MARK: - Lifecycle

    /// Loads the model when it is installed and memory allows. Call after the keyboard's first
    /// frame, and again whenever something that held it back may have changed; a model that is
    /// loaded, loading or set aside for dictation stays as it is.
    /// `memoryWarned`: iOS warned the keyboard's view controller about memory since it opened.
    func warmUp(memoryWarned: Bool = false) {
        guard lock.withLock({ startsLoad(from: state) }) else { return }
        dispatch { [self] in load(memoryWarned: memoryWarned) }
    }

    /// iOS warned the keyboard about memory: the model and its answers go at once (it is
    /// cheaper to load again than the speech model), and no load starts in this process for
    /// `TypingLMBudget.reloadAfterWarning`.
    func handleMemoryWarning() {
        let had: Bool = lock.withLock {
            let had = state == .ready || state == .loading
            generation &+= 1
            cached = nil
            cachedPrefetchMS = nil
            pendingKey = nil
            wantedKey = nil
            memoryWarnedAt = now()
            state = .unavailable(.memoryWarning)
            return had
        }
        dispatch { [self] in
            runtime = nil
            wordTable = nil
        }
        if had {
            let sample = memory()
            note("typing model: released for a memory warning \(sample)")
            reportLifecycle(LifecycleEvent(
                state: "memory_warning", reason: .memoryWarning, loadMS: nil,
                availMB: sample.available / TypingLMBudget.megabyte
            ))
        }
    }

    /// The keyboard starts dictating. Where its limit is tight (a 6 GB iPhone's 131 MB) the
    /// model steps aside until `resumeAfterDictation`; with more room both stay loaded.
    func yieldForDictation() {
        let measured = memory()
        guard TypingLMBudget.yieldsForDictation(footprint: measured.footprint, available: measured.available) else { return }
        let yielded: Bool = lock.withLock {
            guard state == .ready || state == .loading else { return false }
            generation &+= 1
            cached = nil
            cachedPrefetchMS = nil
            pendingKey = nil
            state = .yielded
            return true
        }
        guard yielded else { return }
        dispatch { [self] in runtime = nil }
        note("typing model: set aside for dictation \(measured)")
        reportLifecycle(LifecycleEvent(
            state: "yield_dictation", reason: nil, loadMS: nil,
            availMB: measured.available / TypingLMBudget.megabyte
        ))
    }

    /// The keyboard's dictation ended: a model set aside for it loads again.
    func resumeAfterDictation(memoryWarned: Bool = false) {
        let resumes: Bool = lock.withLock {
            guard state == .yielded else { return false }
            state = .unloaded
            return true
        }
        if resumes {
            reportLifecycle(LifecycleEvent(
                state: "resume_dictation", reason: nil, loadMS: nil,
                availMB: memory().available / TypingLMBudget.megabyte
            ))
            warmUp(memoryWarned: memoryWarned)
        }
    }

    /// The switch was turned off, or the model removed: everything goes.
    func unload() {
        lock.withLock {
            generation &+= 1
            cached = nil
            cachedPrefetchMS = nil
            pendingKey = nil
            wantedKey = nil
            lastGaveUp = nil
            state = .unloaded
        }
        dispatch { [self] in runtime = nil }
    }

    /// For tests: returns once everything asked so far has run.
    func waitUntilIdle() {
        queue.sync {}
    }

    // MARK: - TypingLMScoring

    func prefetchBoundary(leftContext: String) {
        let key = TypingLMContext.key(leftContext)
        let ticket: UInt64? = lock.withLock {
            guard !key.isEmpty else {
                // The start of a text or a line: the typing model's own odds, and no answer kept.
                generation &+= 1
                cached = nil
                pendingKey = nil
                wantedKey = nil
                return nil
            }
            wantedKey = key
            guard state == .ready, cached?.contextKey != key, pendingKey != key else { return nil }
            generation &+= 1
            pendingKey = key
            return generation
        }
        guard let ticket else { return }
        dispatch { [self] in prefetch(key, ticket: ticket) }
    }

    func snapshot(leftContext: String) -> TypingLMSnapshot? {
        guard let cached = lock.withLock({ cached }) else { return nil }
        let key = TypingLMContext.key(leftContext)
        return !key.isEmpty && cached.contextKey == key ? cached : nil
    }

    func scoreClause(
        left: String, candidates: [String], right: String,
        completion: @escaping @MainActor @Sendable ([String: Double]?) -> Void
    ) {
        let key = TypingLMContext.key(left)
        let words = Array(candidates.prefix(8))
        let deliver: @Sendable ([String: Double]?) -> Void = { [execution] scores in
            if execution == .immediate {
                MainActor.assumeIsolated { completion(scores) }
            } else {
                Task { @MainActor in completion(scores) }
            }
        }
        guard status == .ready, !words.isEmpty else { return deliver(nil) }
        if execution == .immediate {
            // Answered once the queue is free again: what the answer changes may ask the next question.
            let scores = queue.sync { runtime.flatMap { try? $0.scores(left: key, candidates: words, right: right) } }
            return deliver(scores)
        }
        queue.async { [self] in
            deliver(runtime.flatMap { try? $0.scores(left: key, candidates: words, right: right) })
        }
    }

    func readWords(_ request: TypingLMWordTable.Request?) {
        dispatch { [self] in
            guard request != wordRequest else { return }
            wordRequest = request
            wordTable = nil
            guard request != nil, runtime != nil else { return }
            // The boundary being typed after now is worked out again, with its words.
            let ticket: (key: String, generation: UInt64)? = lock.withLock {
                guard let key = wantedKey else { return nil }
                generation &+= 1
                pendingKey = key
                return (key, generation)
            }
            if let ticket { prefetch(ticket.key, ticket: ticket.generation) }
        }
    }

    func clearPrefetch() {
        lock.withLock {
            generation &+= 1
            cached = nil
            pendingKey = nil
            wantedKey = nil
        }
    }

    // MARK: - Loading (on `queue`)

    /// A load starts from nothing, or from what another try may find changed (nothing
    /// installed, too little memory). A load that failed, missed the Neural Engine or was
    /// cut short stays set aside in this process until `unload` (the switch turned off).
    private func startsLoad(from state: Status) -> Bool {
        switch state {
        case .unloaded: true
        case .unavailable(let reason): reason == .notInstalled || reason == .shortOfMemory || reason == .memoryWarning
        case .loading, .ready, .yielded: false
        }
    }

    private func dispatch(_ work: @escaping @Sendable () -> Void) {
        if execution == .immediate {
            queue.sync(execute: work)
        } else {
            queue.async(execute: work)
        }
    }

    private func note(_ message: @autoclosure () -> String) {
        guard let logger = lock.withLock({ logger }) else { return }
        logger(message())
    }

    private func reportLifecycle(_ event: @autoclosure () -> LifecycleEvent) {
        guard let observer = lock.withLock({ lifecycleObserver }) else { return }
        observer(event())
    }

    private func load(memoryWarned: Bool) {
        guard lock.withLock({ startsLoad(from: state) }) else { return }
        func giveUp(_ reason: Reason, _ measured: Memory? = nil) {
            let isNews: Bool = lock.withLock {
                state = .unavailable(reason)
                defer { lastGaveUp = reason }
                return lastGaveUp != reason
            }
            if isNews {
                let sample = measured ?? memory()
                note("typing model: not loaded (\(reason.rawValue)) \(sample)")
                reportLifecycle(LifecycleEvent(
                    state: "not_loaded", reason: reason, loadMS: nil,
                    availMB: sample.available / TypingLMBudget.megabyte
                ))
            }
        }
        let started = now()
        if memoryWarned || lock.withLock({ memoryWarnedAt }).map({ started.timeIntervalSince($0) < TypingLMBudget.reloadAfterWarning }) == true {
            return giveUp(.memoryWarning)
        }
        guard let installed = locate() else { return giveUp(.notInstalled) }
        let name = installed.model.lastPathComponent
        if wasInterrupted(loading: name, at: started) { return giveUp(.loadInterrupted) }
        let before = memory()
        let firstLoad = !hasLoadedBefore(name)
        guard TypingLMBudget.allowsLoad(
            footprint: before.footprint, available: before.available, firstLoad: firstLoad, quantization: installed.quantization
        ) else { return giveUp(.shortOfMemory, before) }
        guard lock.withLock({
            guard startsLoad(from: state) else { return false }
            state = .loading
            return true
        }) else { return }
        // If iOS ends the keyboard while this loads, the next one finds the note and leaves
        // the model alone rather than end the same way again.
        shared?.set("\(name)|\(started.timeIntervalSince1970)", forKey: Self.loadingKey)
        defer { shared?.removeObject(forKey: Self.loadingKey) }
        do {
            guard let tokenizer = TypingLMTokenizer.load(installed.tokenizer) else { throw LoadError.tokenizer }
            let configuration = MLModelConfiguration()
            // Never `.all`: the GPU's copy counts against the keyboard's own memory.
            configuration.computeUnits = .cpuAndNeuralEngine
            let model = try MLModel(contentsOf: installed.model, configuration: configuration)
            let loaded = try Runtime(model: model, tokenizer: tokenizer)
            // The first prediction, before any key waits on one.
            _ = try loaded.rows(for: [tokenizer.bos ?? tokenizer.pad])
            let after = memory()
            var onEngine = !requiresNeuralEngine || after.neural - before.neural >= TypingLMBudget.neuralEngineEvidence
            if !onEngine { onEngine = Self.plansNeuralEngine(installed.model) }
            guard onEngine else { return giveUp(.notOnNeuralEngine, after) }
            guard TypingLMBudget.allowsStaying(available: after.available) else { return giveUp(.shortOfMemory, after) }
            local.set(name, forKey: Self.loadedKey)
            // A memory warning or a dictation came while it loaded: it isn't kept.
            let wanted: String?? = lock.withLock {
                guard state == .loading else { return nil }
                state = .ready
                lastGaveUp = nil
                return .some(wantedKey)
            }
            guard let wanted else { return }
            runtime = loaded
            let loadSeconds = now().timeIntervalSince(started)
            note(String(
                format: "typing model: loaded in %.2f s (%@) %@",
                loadSeconds, firstLoad ? "first load" : "compiled before", after.description
            ))
            reportLifecycle(LifecycleEvent(
                state: "loaded", reason: nil, loadMS: loadSeconds * 1000,
                availMB: after.available / TypingLMBudget.megabyte
            ))
            if let key = wanted {
                let ticket: UInt64 = lock.withLock {
                    generation &+= 1
                    pendingKey = key
                    return generation
                }
                prefetch(key, ticket: ticket)
            }
        } catch {
            giveUp(.loadFailed)
        }
    }

    private enum LoadError: Error {
        case tokenizer
        case contract
    }

    private func wasInterrupted(loading name: String, at time: Date) -> Bool {
        guard let note = shared?.string(forKey: Self.loadingKey) else { return false }
        let parts = note.split(separator: "|")
        guard parts.count == 2, parts[0] == name, let began = Double(parts[1]) else { return false }
        let age = time.timeIntervalSince1970 - began
        return age >= 0 && age < Self.interruptedFor
    }

    /// Whether Core ML has compiled this model in this process's Caches before, and still
    /// holds what it compiled: iOS may empty Caches, and then a load is a first load again.
    private func hasLoadedBefore(_ name: String) -> Bool {
        guard local.string(forKey: Self.loadedKey) == name else { return false }
        let caches = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        var folders = [caches.appendingPathComponent("com.apple.e5rt.e5bundlecache", isDirectory: true)]
        if let bundle = Bundle.main.bundleIdentifier {
            folders.append(caches.appendingPathComponent(bundle, isDirectory: true)
                .appendingPathComponent("com.apple.e5rt.e5bundlecache", isDirectory: true))
        }
        return folders.contains { FileManager.default.fileExists(atPath: $0.path) }
    }

    /// Whether Core ML plans the model's work for the Neural Engine, where its memory there
    /// isn't reported: the weighted share of its operations, as the speech model's is read.
    private static func plansNeuralEngine(_ url: URL) -> Bool {
        let share = LockedValue(0.0)
        let done = DispatchSemaphore(value: 0)
        Task.detached(priority: .userInitiated) {
            share.set(await neuralEngineShare(url))
            done.signal()
        }
        done.wait()
        return share.get() >= TypingLMBudget.neuralEngineShare
    }

    private static func neuralEngineShare(_ url: URL) async -> Double {
        let configuration = MLModelConfiguration()
        configuration.computeUnits = .cpuAndNeuralEngine
        guard let plan = try? await MLComputePlan.load(contentsOf: url, configuration: configuration),
              case .program(let program) = plan.modelStructure else { return 0 }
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
        return total > 0 ? neural / total : 0
    }

    // MARK: - Predictions (on `queue`)

    private func prefetch(_ key: String, ticket: UInt64) {
        guard lock.withLock({ generation == ticket }), let runtime else { return }
        let started = DispatchTime.now().uptimeNanoseconds
        if wordTable == nil, let wordRequest {
            wordTable = TypingLMWordTable(tokenizer: runtime.tokenizer, request: wordRequest)
        }
        let odds = try? runtime.nextWordOdds(after: key, table: wordTable)
        let elapsedMS = Double(DispatchTime.now().uptimeNanoseconds - started) / 1_000_000
        var ready: String?
        lock.withLock {
            // A newer boundary took over while this ran: its answer is the one to keep.
            guard generation == ticket else { return }
            pendingKey = nil
            guard let odds else { return }
            cachedPrefetchMS = elapsedMS
            cached = TypingLMSnapshot(
                contextKey: odds.contextKey, prefetchMS: elapsedMS, topWords: odds.topWords(limit: Self.stripWords), words: odds.words
            ) { word, rarity in
                odds.logProb(of: word, rarity: rarity)
            }
            ready = odds.contextKey
        }
        // Outside the lock: the keyboard asks the snapshot a question as it hears.
        if let ready, let observer = lock.withLock({ boundaryObserver }) { observer(ready) }
    }

    /// The loaded model and its tokenizer.
    private struct Runtime {
        let model: MLModel
        let tokenizer: TypingLMTokenizer

        init(model: MLModel, tokenizer: TypingLMTokenizer) throws {
            // The release's contract: 32 token ids and their mask in, every position's logits out.
            let inputs = model.modelDescription.inputDescriptionsByName
            let window = NSNumber(value: KeyboardNeuralLM.window)
            guard inputs["input_ids"]?.multiArrayConstraint?.shape == [1, window],
                  inputs["attention_mask"]?.multiArrayConstraint?.shape == [1, window],
                  model.modelDescription.outputDescriptionsByName["logits"] != nil else { throw LoadError.contract }
            self.model = model
            self.tokenizer = tokenizer
        }

        /// The model's output for `ids` (at most the window, left-aligned, padded after).
        func rows(for ids: [Int32]) throws -> MLMultiArray {
            let window = KeyboardNeuralLM.window
            let shape = [1, NSNumber(value: window)]
            let input = try MLMultiArray(shape: shape, dataType: .int32)
            let mask = try MLMultiArray(shape: shape, dataType: .int32)
            for i in 0..<window {
                input[i] = NSNumber(value: i < ids.count ? ids[i] : tokenizer.pad)
                mask[i] = i < ids.count ? 1 : 0
            }
            let output = try model.prediction(from: MLDictionaryFeatureProvider(dictionary: [
                "input_ids": MLFeatureValue(multiArray: input),
                "attention_mask": MLFeatureValue(multiArray: mask),
            ]))
            guard let logits = output.featureValue(for: "logits")?.multiArrayValue, logits.shape.count == 3,
                  logits.shape[1].intValue == window, logits.shape[2].intValue == tokenizer.vocabSize else {
                throw LoadError.contract
            }
            return logits
        }

        /// `key`'s tokens, the newest that fit after the start token.
        private func context(_ key: String, room: Int) -> [Int32] {
            var ids = tokenizer.encode(key)
            if ids.count > room { ids.removeFirst(ids.count - room) }
            return ids
        }

        func nextWordOdds(after key: String, table: TypingLMWordTable? = nil) throws -> TypingLMSnapshot? {
            let head = tokenizer.bos.map { [$0] } ?? []
            let ids = head + context(key, room: KeyboardNeuralLM.window - head.count)
            guard !ids.isEmpty, var row = KeyboardNeuralLM.row(try rows(for: ids), at: ids.count - 1) else { return nil }
            KeyboardNeuralLM.logSoftmax(&row)
            let odds = row.map { Float16($0) }
            let tokenizer = tokenizer
            return TypingLMSnapshot(
                contextKey: key,
                topWords: KeyboardNeuralLM.wholeWords(in: odds, tokenizer: tokenizer, limit: KeyboardNeuralLM.stripWords),
                words: table.map { TypingLMWordOdds(table: $0, odds: odds) }
            ) { word, rarity in
                KeyboardNeuralLM.logProb(of: word, rarity: rarity, in: odds, tokenizer: tokenizer)
            }
        }

        /// Each candidate followed by `right`, after the same tokens of `left`: one prediction
        /// a candidate, every token of it and of `right` counted (never the first alone, and
        /// never averaged: the sum is the word's own probability).
        func scores(left key: String, candidates: [String], right: String) throws -> [String: Double] {
            let head = tokenizer.bos.map { [$0] } ?? []
            let after = right.isEmpty ? [] : tokenizer.encode(" " + TypingLMContext.plain(right))
            let words = candidates.map { ($0, tokenizer.encode(word: TypingLMContext.plain($0), startsText: key.isEmpty)) }
            let longest = words.map(\.1.count).max() ?? 0
            let room = KeyboardNeuralLM.window - head.count - longest - after.count
            guard room >= 0 else { return [:] }
            let before = head + (key.isEmpty ? [] : context(key, room: room))
            // Something must come before a word for the model to give its odds.
            guard !before.isEmpty else { return [:] }
            var out: [String: Double] = [:]
            for (word, ids) in words where !ids.isEmpty {
                let sequence = before + ids + after
                let logits = try rows(for: sequence)
                var total = 0.0
                var complete = true
                for position in before.count..<sequence.count {
                    guard var row = KeyboardNeuralLM.row(logits, at: position - 1) else {
                        complete = false
                        break
                    }
                    KeyboardNeuralLM.logSoftmax(&row)
                    total += Double(row[Int(sequence[position])])
                }
                if complete { out[word] = total }
            }
            return out
        }
    }

    // MARK: - Arithmetic

    /// The likeliest whole words after a boundary, read from its row once: at most `limit`,
    /// in odds order, each a single token the tokenizer spells with a space before it and a
    /// word after ("the", "I'm"), never a piece of a longer word, a control token or
    /// punctuation. Case variants collapse to the likelier spelling. The row itself is only
    /// scanned here, off the keystroke; the strip reads `TypingLMSnapshot.topWords`.
    static func wholeWords(in odds: [Float16], tokenizer: TypingLMTokenizer, limit: Int) -> [TypingLMSnapshot.Word] {
        guard limit > 0, !odds.isEmpty else { return [] }
        // A few times the words wanted: the best ids are mostly whole words, but pieces and
        // punctuation take some, and the concern is only that enough words survive.
        let pool = limit * 4
        var best: [(logProb: Float, id: Int32)] = []
        best.reserveCapacity(pool)
        for (id, value) in odds.enumerated() {
            let logProb = Float(value)
            if best.count == pool, logProb <= best[pool - 1].logProb { continue }
            let at = best.firstIndex { logProb > $0.logProb } ?? best.count
            best.insert((logProb, Int32(id)), at: at)
            if best.count > pool { best.removeLast() }
        }
        var words: [TypingLMSnapshot.Word] = []
        var seen: Set<String> = []
        words.reserveCapacity(limit)
        for candidate in best where words.count < limit {
            guard let text = tokenizer.text(of: candidate.id), text.hasPrefix(" ") else { continue }
            let word = String(text.dropFirst())
            guard (1...24).contains(word.count), word.allSatisfy({ $0.isLetter || $0 == "'" }),
                  word.first?.isLetter == true, word.last?.isLetter == true,
                  !word.contains("''"), seen.insert(word.lowercased()).inserted else { continue }
            words.append(.init(text: word, logProb: Double(candidate.logProb)))
        }
        return words
    }

    /// ln P(word) in either case of its first letter, from the odds of the one token it is
    /// written as after a space; nil when neither case is a single token that stands for the
    /// word (`rarity`: the typing model's -ln P of the word, `TypingLMSnapshot.logProb`).
    static func logProb(of word: String, rarity: Double? = nil, in odds: [Float16], tokenizer: TypingLMTokenizer) -> Double? {
        guard let first = word.first else { return nil }
        func single(_ form: String) -> Double? {
            let ids = tokenizer.encode(word: form)
            guard ids.count == 1, ids[0] >= 0, Int(ids[0]) < odds.count else { return nil }
            if let rarity, rarity - tokenizer.pieceCost(of: ids[0]) > TypingLMBlend.wholeWordSlack { return nil }
            return Double(odds[Int(ids[0])])
        }
        let rest = word.dropFirst()
        let lower = first.lowercased() + rest
        let upper = first.uppercased() + rest
        switch (single(lower), lower == upper ? nil : single(upper)) {
        case let (a?, b?):
            let peak = max(a, b)
            return peak + log(exp(a - peak) + exp(b - peak))
        case let (a?, nil): return a
        case let (nil, b?): return b
        case (nil, nil): return nil
        }
    }

    /// One position's logits. Core ML may pad the rows of what it hands back, so a row is
    /// found by the array's own strides, never by the vocabulary's size.
    static func row(_ logits: MLMultiArray, at position: Int) -> [Float]? {
        guard logits.shape.count == 3, position >= 0, position < logits.shape[1].intValue else { return nil }
        let count = logits.shape[2].intValue
        let rowStride = logits.strides[1].intValue
        let step = logits.strides[2].intValue
        let last = position * rowStride + (count - 1) * step
        var out = [Float](repeating: 0, count: count)
        let type = logits.dataType
        let read: Bool = logits.withUnsafeBytes { raw in
            switch type {
            case .float16:
                let values = raw.bindMemory(to: Float16.self)
                guard last < values.count else { return false }
                for i in 0..<count { out[i] = Float(values[position * rowStride + i * step]) }
            case .float32:
                let values = raw.bindMemory(to: Float.self)
                guard last < values.count else { return false }
                for i in 0..<count { out[i] = values[position * rowStride + i * step] }
            default:
                return false
            }
            return true
        }
        return read ? out : nil
    }

    /// Logits to natural-log probabilities, in place.
    static func logSoftmax(_ row: inout [Float]) {
        guard !row.isEmpty else { return }
        let count = vDSP_Length(row.count)
        var exponentials = [Float](repeating: 0, count: row.count)
        row.withUnsafeMutableBufferPointer { values in
            guard let base = values.baseAddress else { return }
            var peak: Float = 0
            vDSP_maxv(base, 1, &peak, count)
            var shift = -peak
            vDSP_vsadd(base, 1, &shift, base, 1, count)
            var length = Int32(values.count)
            vvexpf(&exponentials, base, &length)
            var sum: Float = 0
            vDSP_sve(exponentials, 1, &sum, count)
            var offset = -log(max(sum, .leastNormalMagnitude))
            vDSP_vsadd(base, 1, &offset, base, 1, count)
        }
    }
}

/// A value two threads hand each other once.
private nonisolated final class LockedValue<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Value

    init(_ value: Value) { self.value = value }

    func set(_ next: Value) { lock.withLock { value = next } }
    func get() -> Value { lock.withLock { value } }
}