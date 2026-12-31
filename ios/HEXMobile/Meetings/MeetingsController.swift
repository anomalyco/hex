import Foundation
import Observation

/// Labs › Meetings: one meeting recording at a time, the ones being transcribed, and the list.
@MainActor
@Observable
final class MeetingsController {
    static let shared = MeetingsController(dictation: DictationController.shared)

    /// Where a meeting is between Stop and its transcript.
    enum Stage: Equatable {
        case waiting
        /// Getting the speech model ready.
        case preparing(Double)
        case transcribing(Double)
        case labeling(Double)
    }

    /// What reads a recording. Tests and simulator scenes bring their own.
    struct Engines {
        var transcribe: @MainActor (
            _ audio: URL,
            _ preparing: @escaping @Sendable (Double) -> Void,
            _ progress: @escaping @Sendable (Double) -> Void
        ) async throws -> (output: MeetingTranscriber.Output, language: String?)
        var label: @Sendable (_ audio: URL, _ progress: @escaping @Sendable (Double) -> Void) async throws -> [MeetingVoiceTurn]
    }

    private(set) var meetings: [Meeting] = []
    /// The meeting being recorded or paused.
    private(set) var activeID: String?
    private(set) var stages: [String: Stage] = [:]
    /// Why the last thing asked of a meeting didn't work, by meeting; the list's own under "".
    private(set) var problems: [String: String] = [:]
    /// Screens something other than a tap on a row asked for; Home goes there and clears it.
    private(set) var requestedPath: [MeetingRoute]?
    let recorder: MeetingRecorder
    let diarizer: MeetingDiarizerStore
    let sync: MeetingSyncFolder
    @ObservationIgnored let settings: MeetingSettings
    @ObservationIgnored let folder: MeetingFolder
    @ObservationIgnored private let engines: Engines
    @ObservationIgnored private let dictation: DictationController?
    @ObservationIgnored private let now: () -> Date
    @ObservationIgnored private let activity = MeetingActivity()
    @ObservationIgnored private var starting = false
    @ObservationIgnored private var opened = false
    @ObservationIgnored private var queue: [(id: String, transcribes: Bool)] = []
    @ObservationIgnored private var working: (id: String, task: Task<Void, Never>)?
    @ObservationIgnored private var saves: [String: Task<Void, Never>] = [:]
    @ObservationIgnored private var syncing: Task<Void, Never>?
    @ObservationIgnored private var syncPending = false
    /// Brings the Live Activity the latest minute.
    @ObservationIgnored private var listening: Task<Void, Never>?

    init(
        dictation: DictationController?,
        microphone: (any MeetingMicrophone)? = nil,
        folder: MeetingFolder = MeetingFolder(),
        settings: MeetingSettings = MeetingSettings(),
        diarizer: MeetingDiarizerStore? = nil,
        sync: MeetingSyncFolder? = nil,
        engines: Engines? = nil,
        now: @escaping () -> Date = { Date() }
    ) {
        self.dictation = dictation
        self.folder = folder
        self.settings = settings
        self.diarizer = diarizer ?? MeetingDiarizerStore()
        self.sync = sync ?? MeetingSyncFolder()
        self.engines = engines ?? Self.onDevice(dictation)
        self.now = now
        recorder = MeetingRecorder(
            microphone: microphone ?? SystemMeetingMicrophone { dictation?.microphone ?? .automatic }
        )
        recorder.onStateChange = { [weak self] in self?.showActivity() }
        recorder.onFailure = { [weak self] _ in
            self?.stop(problem: String(localized: "Recording stopped: Hex couldn't write to this iPhone's storage."))
        }
    }

    private static func onDevice(_ dictation: DictationController?) -> Engines {
        Engines(
            transcribe: { audio, preparing, progress in
                let engine = try await MeetingEngine.ready(dictation ?? .shared) { preparing($0.fractionCompleted) }
                let output = try await MeetingTranscriber { try await engine.transcribeTimed($0) }.run(audio, progress: progress)
                return (output, await engine.languageIdentifier)
            },
            label: { try await MeetingDiarizer.turns(in: $0, progress: $1) }
        )
    }

    /// Reads the list, first giving back what a crash left mid-way. Once per launch.
    func open() {
        guard !opened else { return }
        opened = true
        if activeID == nil { MeetingMicrophoneLease.clear() }
        folder.recover(now: now())
        meetings = folder.loadAll()
        activity.end()
        Task { [weak self] in
            await HexMeetingCommandBus.shared.register { [weak self] command in
                switch command {
                case .pause: self?.recorder.pause()
                case .stop: self?.stop()
                }
            }
        }
        syncAll()
    }

    func meeting(_ id: String) -> Meeting? { meetings.first { $0.id == id } }
    func stage(_ id: String) -> Stage? { stages[id] }
    func problem(_ id: String = "") -> String? { problems[id] }
    func dismissProblem(_ id: String = "") { problems[id] = nil }
    var active: Meeting? { activeID.flatMap(meeting) }
    /// The meeting being transcribed, for Home's row.
    var processing: Meeting? {
        let underWay = meetings.filter { stages[$0.id] != nil }
        return underWay.first { stages[$0.id] != .waiting } ?? underWay.first
    }

    /// Cleans up a Live Activity or lease left by a crash while Labs › Meetings is off.
    func endStaleActivity() {
        guard activeID == nil else { return }
        MeetingMicrophoneLease.clear()
        activity.end()
    }

    func go(to path: [MeetingRoute]?) { requestedPath = path }

    /// The Live Activity was tapped: the meeting under way, or the list.
    func openFromLink() {
        go(to: [.list] + (activeID.map { [.meeting($0)] } ?? []))
    }

    // MARK: - Recording

    /// Starts a meeting and returns its id, or nil with a problem to show.
    @discardableResult
    func start() async -> String? {
        guard activeID == nil, !starting else { return activeID }
        starting = true
        defer { starting = false }
        problems[""] = nil
        guard await recorder.requestPermission() else {
            problems[""] = String(localized: "Allow microphone access in Settings.")
            return nil
        }
        guard dictation?.yieldsMicrophoneToMeeting() ?? true else {
            problems[""] = String(localized: "Finish your dictation first.")
            return nil
        }
        let date = now()
        let manifest = MeetingManifest(
            id: MeetingManifest.newID(at: date),
            title: MeetingManifest.defaultTitle(at: date),
            titleSource: .default,
            createdAt: date
        )
        let meeting = Meeting(manifest: manifest)
        MeetingMicrophoneHold.isHeld = true
        do {
            try folder.save(meeting)
            meetings.insert(meeting, at: 0)
            activeID = meeting.id
            try recorder.start(at: folder.audio(meeting.id))
            return meeting.id
        } catch {
            MeetingMicrophoneHold.isHeld = false
            activeID = nil
            meetings.removeAll { $0.id == meeting.id }
            folder.delete(meeting.id)
            activity.end()
            problems[""] = UserFacingError.message(for: error, context: .microphone)
            return nil
        }
    }

    func resume() {
        guard let activeID else { return }
        do {
            try recorder.resume()
            problems[activeID] = nil
        } catch {
            problems[activeID] = UserFacingError.message(for: error, context: .microphone)
        }
    }

    /// Keeps this moment: its time on a line of its own in the notes.
    func mark(_ id: String) {
        guard id == activeID, let meeting = meeting(id) else { return }
        setNotes(MeetingMarks.adding(recorder.seconds, to: meeting.notes), id)
    }

    /// Ends the recording and transcribes it.
    func stop(problem: String? = nil) {
        guard let id = activeID else { return }
        let samples = recorder.stop()
        activeID = nil
        MeetingMicrophoneHold.isHeld = false
        activity.end()
        problems[id] = problem
        change(id) { meeting in
            meeting.manifest.status = .transcribing
            meeting.manifest.finish(samples: samples, at: now())
            meeting.audioBytes = Int64(samples * MeetingWAV.bytesPerSample)
        }
        enqueue(id, transcribes: true, keepProblem: problems[id] != nil)
    }

    private func showActivity() {
        listening?.cancel()
        guard let active, recorder.isActive else { return }
        let elapsed = recorder.elapsed
        activity.show(.init(
            runningSince: recorder.state == .recording ? now().addingTimeInterval(-elapsed) : nil,
            elapsed: elapsed,
            title: active.manifest.title,
            levels: recorder.scope.levels(endingAt: elapsed, step: 1, count: 60).map { UInt8($0 * 255) }
        ))
        guard recorder.state == .recording else { return }
        // Its waveform moves on by itself, as often as a glance needs.
        listening = Task { [weak self] in
            try? await Task.sleep(for: .seconds(15))
            if !Task.isCancelled { self?.showActivity() }
        }
    }

    // MARK: - Listening back

    /// Whether a recording may play now. Not over one being made, nor over a dictation.
    func canListen(_ id: String) -> Bool {
        problems[id] = nil
        if activeID != nil {
            problems[id] = String(localized: "Stop the meeting you're recording to listen to this one.")
        } else if !(dictation?.yieldsMicrophoneToMeeting() ?? true) {
            problems[id] = String(localized: "Finish your dictation first.")
        }
        return problems[id] == nil
    }

    func report(_ problem: String, _ id: String) { problems[id] = problem }

    /// A recording's shape from end to end, for the wave that shows it being read.
    func wave(_ id: String) async -> [Float] {
        #if DEBUG
        if let made = MeetingsFixture.wave { return made }
        #endif
        let audio = folder.audio(id)
        return await Task.detached(priority: .userInitiated) {
            MeetingScope.overview((try? MeetingWAV.envelope(audio)) ?? [], count: MeetingReadingWave.columns)
        }.value
    }

    // MARK: - Transcript and speakers

    /// Transcribes an interrupted or failed meeting, or one again.
    func transcribe(_ id: String) {
        guard id != activeID, stages[id] == nil, let meeting = meeting(id), meeting.hasAudio else { return }
        change(id) { $0.manifest.status = .transcribing }
        enqueue(id, transcribes: true)
    }

    /// Tells the voices apart in a meeting that has its transcript and its audio.
    func labelSpeakers(_ id: String) {
        guard let meeting = meeting(id), meeting.hasAudio, !meeting.lines.isEmpty, diarizer.isReady else { return }
        enqueue(id, transcribes: false)
    }

    /// Stops work on a meeting. Without a transcript yet it waits to be transcribed later.
    func cancel(_ id: String) {
        queue.removeAll { $0.id == id }
        if working?.id == id {
            working?.task.cancel()
        } else {
            settle(id)
        }
    }

    private func enqueue(_ id: String, transcribes: Bool, keepProblem: Bool = false) {
        guard stages[id] == nil else { return }
        if !keepProblem { problems[id] = nil }
        stages[id] = .waiting
        queue.append((id, transcribes))
        workNext()
    }

    private func workNext() {
        guard working == nil, !queue.isEmpty else { return }
        let job = queue.removeFirst()
        // iOS gives a few more seconds after Hex leaves the screen, and the rest waits for its
        // return.
        let background = BackgroundTime("Meeting transcription")
        working = (job.id, Task { [weak self] in
            await self?.process(job.id, transcribes: job.transcribes)
            background.end()
            self?.working = nil
            self?.workNext()
        })
    }

    private func process(_ id: String, transcribes: Bool) async {
        let audio = folder.audio(id)
        do {
            if transcribes {
                let result = try await engines.transcribe(
                    audio,
                    report(id) { .preparing($0) },
                    report(id) { .transcribing($0) }
                )
                try Task.checkCancellation()
                try folder.save(words: result.output.words, id)
                let plain = MeetingAlignment.align(result.output.words, turns: [])
                change(id) { meeting in
                    meeting.lines = plain.lines
                    meeting.manifest.speakers = []
                    meeting.manifest.imported = true
                    meeting.manifest.diarizerVersion = nil
                    meeting.manifest.transcriptLanguage = result.language
                    meeting.manifest.warnings = result.output.warnings
                }
            }
            guard let meeting = meeting(id) else {
                stages[id] = nil
                return
            }
            if diarizer.isReady, !meeting.lines.isEmpty, !transcribes || settings.labelsAutomatically {
                try await label(id, audio: audio)
            }
            finish(id)
        } catch where error is CancellationError || Task.isCancelled {
            settle(id)
        } catch {
            change(id) { meeting in
                guard meeting.lines.isEmpty else { return }
                meeting.manifest.status = .failed
                meeting.manifest.error = "transcription_failed"
            }
            problems[id] = UserFacingError.message(for: error, context: .transcription)
            settle(id)
        }
    }

    private func label(_ id: String, audio: URL) async throws {
        stages[id] = .labeling(0)
        do {
            let turns = try await engines.label(audio, report(id) { .labeling($0) })
            try Task.checkCancellation()
            let labelled = MeetingAlignment.align(folder.words(id), turns: turns)
            guard !labelled.speakers.isEmpty else {
                problems[id] = String(localized: "Hex couldn't tell any voices apart.")
                return
            }
            change(id) { meeting in
                meeting.lines = labelled.lines
                meeting.manifest.speakers = labelled.speakers
                meeting.manifest.imported = false
                meeting.manifest.diarizerVersion = MeetingManifest.currentDiarizer
            }
        } catch where !(error is CancellationError || Task.isCancelled) {
            // The transcript stands without its labels, and the audio stays to try again.
            problems[id] = (error as? MeetingDiarizer.Failure)?.errorDescription
                ?? String(localized: "Hex couldn't label the speakers. Try again.")
        }
    }

    private func finish(_ id: String) {
        stages[id] = nil
        let saved = change(id) { meeting in
            meeting.manifest.status = .complete
            meeting.manifest.error = nil
        }
        if saved { pruneAudioIfDone(id, synced: false) }
        scheduleSync()
    }

    /// Removes a finished recording when Keep audio is off, once saving, warnings, labels and
    /// any audio sync have all succeeded.
    private func pruneAudioIfDone(_ id: String, synced: Bool) {
        guard !settings.keepsAudio,
              problems[id] == nil,
              let meeting = meeting(id),
              meeting.hasAudio,
              meeting.manifest.status == .complete,
              meeting.manifest.warnings.isEmpty else { return }
        if settings.syncsAudio, sync.isOn, !synced { return }
        deleteAudio(id)
    }

    /// Work on `id` ended early: with a transcript it is complete, without one it waits.
    private func settle(_ id: String) {
        stages[id] = nil
        guard let meeting = meeting(id), meeting.manifest.status == .transcribing else { return }
        change(id) { $0.manifest.status = meeting.lines.isEmpty ? .interrupted : .complete }
        scheduleSync()
    }

    /// Progress from any thread, only ever forward within a stage.
    private func report(_ id: String, _ stage: @escaping @Sendable (Double) -> Stage) -> @Sendable (Double) -> Void {
        { [weak self] fraction in
            Task { @MainActor [weak self] in
                guard let self, let shown = self.stages[id], stage(fraction).follows(shown) else { return }
                self.stages[id] = stage(fraction)
            }
        }
    }

    // MARK: - Changes

    /// Applies a change and writes it down. A failed write shows as the meeting's problem.
    @discardableResult
    private func change(_ id: String, _ edit: (inout Meeting) -> Void) -> Bool {
        guard let index = meetings.firstIndex(where: { $0.id == id }) else { return false }
        edit(&meetings[index])
        saves[id]?.cancel()
        saves[id] = nil
        do {
            try folder.save(meetings[index])
            return true
        } catch {
            problems[id] = String(localized: "Hex couldn't save this meeting. Check this iPhone's storage.")
            return false
        }
    }

    /// As `change`, once typing stops for a moment.
    private func changeSoon(_ id: String, _ edit: (inout Meeting) -> Void) {
        guard let index = meetings.firstIndex(where: { $0.id == id }) else { return }
        edit(&meetings[index])
        saves[id]?.cancel()
        saves[id] = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            guard !Task.isCancelled else { return }
            self?.change(id) { _ in }
            self?.scheduleSync()
        }
    }

    func setTitle(_ title: String, _ id: String) {
        let typed = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let meeting = meeting(id), typed != meeting.manifest.title else { return }
        changeSoon(id) { meeting in
            meeting.manifest.title = typed.isEmpty ? MeetingManifest.defaultTitle(at: meeting.manifest.createdAt) : typed
            meeting.manifest.titleSource = typed.isEmpty ? .default : .user
        }
        if id == activeID { showActivity() }
    }

    func setNotes(_ notes: String, _ id: String) {
        guard meeting(id)?.notes != notes else { return }
        changeSoon(id) { $0.notes = notes }
    }

    /// Calls a speaker `name` on every line they said. Nothing typed makes them Speaker 2 again.
    func rename(speaker: String, to name: String, in id: String) {
        change(id) { meeting in
            guard let index = meeting.manifest.speakers.firstIndex(where: { $0.id == speaker }) else { return }
            meeting.manifest.speakers[index] = meeting.manifest.speakers[index].renamed(name)
        }
        scheduleSync()
    }

    /// Writes typing down now: Hex is leaving the screen.
    func saveNow() {
        for id in saves.keys { change(id) { _ in } }
    }

    func deleteAudio(_ id: String) {
        guard stages[id] == nil, id != activeID else { return }
        folder.deleteAudio(id)
        change(id) { meeting in
            meeting.audioBytes = 0
            meeting.manifest.audioRemovedAtMS = Int64((now().timeIntervalSince1970 * 1000).rounded())
        }
    }

    func delete(_ id: String) {
        guard id != activeID else { return }
        cancel(id)
        stages[id] = nil
        saves[id]?.cancel()
        saves[id] = nil
        problems[id] = nil
        meetings.removeAll { $0.id == id }
        folder.delete(id)
    }

    // MARK: - Sync

    private func scheduleSync() {
        guard sync.isOn else { return }
        syncing?.cancel()
        syncing = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            await self?.syncChanged()
        }
    }

    /// Sync now, a folder picked, and Hex back in front: whatever the folder doesn't have yet.
    func syncAll() {
        guard sync.isOn else { return }
        Task { await syncChanged() }
    }

    func syncChanged() async {
        guard sync.isOn else { return }
        if sync.state == .syncing {
            syncPending = true
            return
        }
        repeat {
            syncPending = false
            let exports = meetings.compactMap { meeting -> MeetingExport? in
                guard meeting.manifest.status == .complete, stages[meeting.id] == nil else { return nil }
                let audio = settings.syncsAudio && meeting.hasAudio ? folder.audio(meeting.id) : nil
                guard let export = try? MeetingExport(meeting, audio: audio), export.digest != meeting.synced?.digest else { return nil }
                return export
            }
            guard !exports.isEmpty else { continue }
            for export in await sync.write(exports) {
                let record = MeetingSyncRecord(at: now(), digest: export.digest)
                folder.save(record, export.id)
                if let index = meetings.firstIndex(where: { $0.id == export.id }) { meetings[index].synced = record }
                if export.audio != nil { pruneAudioIfDone(export.id, synced: true) }
            }
        } while syncPending && sync.isOn && sync.state != .syncing
    }

    /// Syncs to a folder just picked, or to none. Either way nothing counts as copied yet.
    func chooseSyncFolder(_ url: URL?) {
        if let url { sync.choose(url) } else { sync.disconnect() }
        for index in meetings.indices {
            meetings[index].synced = nil
            folder.save(nil as MeetingSyncRecord?, meetings[index].id)
        }
        syncAll()
    }

    #if DEBUG
    func show(fixture meetings: [Meeting], active: String? = nil, stages: [String: Stage] = [:]) {
        opened = true
        self.meetings = meetings
        activeID = active
        self.stages = stages
    }
    #endif
}

extension MeetingsController.Stage {
    var fraction: Double {
        switch self {
        case .waiting: 0
        case .preparing(let value), .transcribing(let value), .labeling(let value): value
        }
    }

    private var order: Int {
        switch self {
        case .waiting: 0
        case .preparing: 1
        case .transcribing: 2
        case .labeling: 3
        }
    }

    func follows(_ shown: Self) -> Bool {
        order != shown.order ? order > shown.order : fraction >= shown.fraction
    }
}

extension DictationController {
    /// A meeting is about to record: the warm microphone goes cold. False while a dictation is
    /// recording or being transcribed.
    func yieldsMicrophoneToMeeting() -> Bool {
        guard !capture.isBusy, phase != .requestingPermission else { return false }
        if keyboardSessionEnabled { endWarmSession() }
        return true
    }
}
