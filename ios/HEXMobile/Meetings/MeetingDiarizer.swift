import CoreML
import FluidAudio
import Foundation
import Observation

/// The speaker-label model on disk: pyannote's Community-1 pipeline in Core ML
/// (`FluidInference/speaker-diarization-coreml`), which finds speech, fingerprints each voice
/// and groups them, however many there are. Downloaded only when asked for, never in the app.
nonisolated enum MeetingDiarizerModel {
    static let source = "speaker-diarization-coreml"
    /// What the four models and their parameters weigh, for the button before a download.
    static let downloadBytes: Int64 = 21_600_000
    /// Room for the files and what Core ML compiles from them.
    static let freeSpaceNeeded: Int64 = 120_000_000
    static let marker = ".hex-complete"
    private static let variant = "offline"

    /// `Application Support/models`, out of backups: it can be downloaded again.
    static var root: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("models", isDirectory: true)
    }

    static var directory: URL {
        root.appendingPathComponent(Repo.diarizer.folderName, isDirectory: true)
    }

    static var isInstalled: Bool {
        FileManager.default.fileExists(atPath: directory.appendingPathComponent(marker).path)
    }

    /// Downloads what is missing: a file cut off goes on from where it stopped.
    static func download(progress: @escaping @Sendable (Double) -> Void) async throws {
        var folder = root
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        let fraction = MeetingProgressReading()
        try await StallWatch.run(
            limit: .seconds(60),
            progress: { fraction.value },
            operation: {
                // FluidAudio's download reports 0 to 50%, leaving the rest for a compile.
                try await ModelHub.download(.diarizer, to: root, variant: variant, progressHandler: { event in
                    fraction.value = event.fractionCompleted
                    progress(min(1, event.fractionCompleted * 2))
                })
            }
        )
    }

    /// Loads the models once, which compiles them for this iPhone, and marks them complete.
    static func finishInstall() async throws {
        _ = try await load()
        try Task.checkCancellation()
        FileManager.default.createFile(atPath: directory.appendingPathComponent(marker).path, contents: Data())
    }

    static func remove() {
        try? FileManager.default.removeItem(at: directory)
    }

    /// Never the GPU: iOS takes it away from an app in the background.
    static func load() async throws -> OfflineDiarizerModels {
        let configuration = MLModelConfiguration()
        configuration.computeUnits = .cpuAndNeuralEngine
        return try await OfflineDiarizerModels.load(from: root, configuration: configuration)
    }
}

nonisolated final class MeetingProgressReading: @unchecked Sendable {
    private let lock = NSLock()
    private var stored = 0.0

    var value: Double {
        get { lock.withLock { stored } }
        set { lock.withLock { stored = newValue } }
    }
}

/// Tells the voices in a recording apart.
nonisolated enum MeetingDiarizer {
    /// More people than this around one iPhone are noise, not voices.
    static let maxSpeakers = 12

    enum Failure: HexDescribedError {
        case notInstalled

        var errorDescription: String? {
            String(localized: "Download speaker labels in Meetings settings first.")
        }
    }

    /// Who talks when in `audio`, read from disk as it goes. Empty when nobody does.
    static func turns(in audio: URL, progress: @escaping @Sendable (Double) -> Void) async throws -> [MeetingVoiceTurn] {
        guard MeetingDiarizerModel.isInstalled else { throw Failure.notInstalled }
        var config = OfflineDiarizerConfig.default
        config.clustering.maxSpeakers = maxSpeakers
        let manager = OfflineDiarizerManager(config: config)
        manager.initialize(models: try await MeetingDiarizerModel.load())
        try Task.checkCancellation()
        do {
            let result = try await manager.process(audio, progressCallback: { done, total in
                progress(min(1, Double(done) / Double(max(1, total))))
            })
            return result.segments.compactMap { segment in
                guard let start = MeetingWordTiming.clampedMilliseconds(Double(segment.startTimeSeconds)),
                      let end = MeetingWordTiming.clampedMilliseconds(Double(segment.endTimeSeconds)) else { return nil }
                return MeetingVoiceTurn(
                    voice: segment.speakerId,
                    startMS: start,
                    endMS: max(start, end)
                )
            }
        } catch OfflineDiarizationError.noSpeechDetected {
            return []
        }
    }
}

/// The download behind Meetings › Settings › Speaker labels.
@MainActor
@Observable
final class MeetingDiarizerStore {
    enum State: Equatable {
        case idle
        case downloading(Double)
        case preparing
        case ready
        case failed(String)
    }

    struct Runner {
        var isInstalled: () -> Bool = { MeetingDiarizerModel.isInstalled }
        var freeBytes: () -> Int64? = { KeyboardParakeetDownload.freeBytes() }
        var download: @Sendable (@escaping @Sendable (Double) -> Void) async throws -> Void = {
            try await MeetingDiarizerModel.download(progress: $0)
        }
        var finish: @Sendable () async throws -> Void = { try await MeetingDiarizerModel.finishInstall() }
        var remove: () -> Void = { MeetingDiarizerModel.remove() }
        var installedBytes: () -> Int64 = { KeyboardParakeetDownload.bytesOnDisk(MeetingDiarizerModel.directory) }
    }

    private(set) var state: State
    @ObservationIgnored private let runner: Runner
    @ObservationIgnored private var task: Task<Void, Never>?
    @ObservationIgnored private var generation = 0

    init(runner: Runner = Runner()) {
        self.runner = runner
        state = runner.isInstalled() ? .ready : .idle
    }

    var isReady: Bool { state == .ready }
    var installedBytes: Int64 { isReady ? runner.installedBytes() : 0 }

    /// Starts the download, or goes on with one that stopped.
    func download() {
        guard task == nil, !isReady else { return }
        if let free = runner.freeBytes(), free < MeetingDiarizerModel.freeSpaceNeeded {
            let needed = KeyboardParakeetDownload.format(MeetingDiarizerModel.freeSpaceNeeded)
            state = .failed(String(localized: "Free up \(needed) to download speaker labels."))
            return
        }
        state = .downloading(0)
        generation += 1
        let (run, runner) = (generation, runner)
        let background = BackgroundTime("Download speaker labels")
        task = Task { [weak self] in
            defer { background.end() }
            do {
                try await runner.download { [weak self] fraction in
                    Task { @MainActor [weak self] in self?.show(fraction, run: run) }
                }
                self?.enter(.preparing, run: run)
                try await runner.finish()
                self?.end(.ready, run: run)
            } catch is CancellationError {
                self?.end(.idle, run: run)
            } catch {
                self?.end(.failed(String(localized: "Speaker labels didn't download. Check your connection and try again.")), run: run)
            }
        }
    }

    /// Stops the download and keeps what arrived.
    func cancel() {
        generation += 1
        task?.cancel()
        task = nil
        state = runner.isInstalled() ? .ready : .idle
    }

    func remove() {
        cancel()
        runner.remove()
        state = .idle
    }

    private func show(_ fraction: Double, run: Int) {
        guard run == generation, case .downloading(let shown) = state, fraction >= shown else { return }
        state = .downloading(fraction)
    }

    private func enter(_ next: State, run: Int) {
        guard run == generation else { return }
        state = next
    }

    private func end(_ next: State, run: Int) {
        guard run == generation else { return }
        task = nil
        state = next
    }

    #if DEBUG
    func show(fixture: State) { state = fixture }
    #endif
}
