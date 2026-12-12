#if HEX_RESEARCH
import Foundation
import UIKit

/// Turns finished practice words into upload-sized envelopes. Pure apart from the
/// encoder and log reader it's given, so unit tests cover splitting and retries directly.
nonisolated enum DrillBatch {
    /// Under the receiver's 32 KiB envelope limit, with room to spare.
    static let maxBytes = 30_000
    /// TypingLogger flushes every 2 s while the keyboard is up. A word committed this long
    /// ago has every touch on disk, so reading it never catches a half-written gesture.
    static let settleMS: Double = 2_600

    struct Piece: Sendable {
        let attempts: [PromptDrill.Attempt]
        let payload: KeyboardTouchPayload
        let bytes: Data
        var words: Int { attempts.count }
    }

    struct Output: Sendable {
        var pieces: [Piece] = []
        /// Words dropped because even on their own they couldn't be read or didn't fit.
        var skipped = 0
        /// Why the last word was dropped, in plain English.
        var failure: String?
    }

    /// Failures that mean the keyboard's log hasn't caught up yet, rather than a bad word.
    static func waitsForLog(_ error: Error) -> Bool {
        guard let failure = error as? ResearchSieve.Failure else { return false }
        return [.incomplete, .noTouches, .missingLayout, .noLog, .unreadable].contains(failure)
    }

    /// What the end-of-session summary says about words that couldn't be sent.
    static func reason(_ error: Error) -> String {
        switch error as? ResearchSieve.Failure {
        case .noLog?: "No log file from Hex Research Keyboard yet"
        case .unreadable?: "Couldn’t read the keyboard’s log file"
        case .noTouches?: "No touches from Hex Research Keyboard for those words"
        case .incomplete?: "The keyboard was still saving those words"
        case .missingLayout?: "The keyboard layout is missing from its log"
        case .tooLarge?: "A word was too large to send"
        case .invalid?, .multipleSessions?: "Touches didn’t line up with Hex Research Keyboard’s log"
        case nil: "Couldn’t read the keyboard’s log file"
        }
    }

    /// Encodes `attempts` as one envelope, or halves it until every piece fits under `maxBytes`
    /// and reads cleanly, down to single words; a word that still fails is skipped.
    /// While `giveUp` is false, a log that hasn't caught up throws instead, so the whole batch
    /// is tried again later rather than losing words that are still being written.
    static func split(_ attempts: [PromptDrill.Attempt], giveUp: Bool,
                      encode: ([PromptDrill.Attempt]) throws -> (KeyboardTouchPayload, Data)) throws -> Output {
        var output = Output()
        try split(attempts[...], giveUp: giveUp, encode: encode, into: &output)
        return output
    }

    private static func split(_ attempts: ArraySlice<PromptDrill.Attempt>, giveUp: Bool,
                              encode: ([PromptDrill.Attempt]) throws -> (KeyboardTouchPayload, Data),
                              into output: inout Output) throws {
        guard !attempts.isEmpty else { return }
        var failure = "A word was too large to send"
        do {
            let (payload, bytes) = try encode(Array(attempts))
            if bytes.count <= maxBytes {
                output.pieces.append(Piece(attempts: Array(attempts), payload: payload, bytes: bytes))
                return
            }
        } catch let error where !giveUp && waitsForLog(error) {
            throw error
        } catch {
            // Too big, or one word in it can't be labeled: smaller pieces isolate it.
            failure = reason(error)
        }
        guard attempts.count > 1 else {
            output.skipped += 1
            output.failure = failure
            return
        }
        let middle = attempts.startIndex + attempts.count / 2
        try split(attempts[..<middle], giveUp: giveUp, encode: encode, into: &output)
        try split(attempts[middle...], giveUp: giveUp, encode: encode, into: &output)
    }

    struct Job: Sendable {
        let attempts: [PromptDrill.Attempt]
        let split: PromptDrill.Split
        let giveUp: Bool
    }

    /// The keyboard's log as it is right now, read the way a live log must be read.
    static func readRows(_ read: () throws -> Data = { try ResearchSession.readLiveLogs() }) -> Result<[ResearchSieve.Row], Error> {
        Result {
            do { return try ResearchSieve.rows(read(), live: true) } catch let failure as ResearchSieve.Failure {
                throw failure
            } catch {
                throw ResearchSieve.Failure.unreadable
            }
        }
    }

    /// Encodes every job against one read of the log. Nil for a job whose words aren't
    /// readable yet: try it again on the next pass. A job that gives up always gets an
    /// output, its words skipped with the reason, so nothing waits forever.
    static func encode(_ jobs: [Job], rows: Result<[ResearchSieve.Row], Error>, vocabulary: PromptDrill.Vocabulary,
                       device: KeyboardTouchPayload.Device, participant: String, autoSent: Bool) -> [Output?] {
        let raw: [ResearchSieve.Row]
        switch rows {
        case .success(let read): raw = read
        case .failure(let error):
            return jobs.map { $0.giveUp ? Output(skipped: $0.attempts.count, failure: reason(error)) : nil }
        }
        return jobs.map { job in
            do {
                return try split(job.attempts, giveUp: job.giveUp) { attempts in
                    let payload = try PromptDrill.encode(raw, attempts: attempts, vocabulary: vocabulary, device: device)
                    return (payload, try ResearchDrop.encode(payload, split: job.split, participantHash: participant,
                                                             autoSent: autoSent))
                }
            } catch {
                return job.giveUp ? Output(skipped: job.attempts.count, failure: reason(error)) : nil
            }
        }
    }
}

/// One practice session's uploads, for the live pill and the end-of-session summary.
nonisolated struct DrillStats: Equatable, Sendable {
    var sentBatches = 0
    var sentWords = 0
    /// Batches still waiting to encode or send.
    var waitingBatches = 0
    var skippedWords = 0
    var refusedBatches = 0
    /// The receiver's last refusal: an HTTP status, or 0 when uploads aren't configured.
    var refusal: Int?
    /// The receiver's own reason for it, such as `unpinned_policy_hash`.
    var refusalReason: String?
    /// Why words were last skipped.
    var lastFailure: String?

    /// Never claims a session went out unless something did.
    func headline(offline: Bool) -> String {
        if waitingBatches > 0 { return offline ? "Saved · waiting for connection" : "Sending…" }
        if sentBatches > 0 { return refusedBatches == 0 && skippedWords == 0 ? "Session sent" : "Partially sent" }
        if refusedBatches > 0 { return "Upload refused" }
        return "Nothing sent"
    }

    /// What went wrong, in plain words, or nil when nothing did.
    var problems: [String] {
        var lines: [String] = []
        if refusedBatches > 0 {
            let batches = refusedBatches == 1 ? "1 batch" : "\(refusedBatches) batches"
            if refusal == 0 {
                lines.append("Uploads aren’t set up, so \(batches) weren’t sent.")
            } else {
                lines.append("The receiver refused \(batches): HTTP \(refusal ?? 0)"
                             + (refusalReason.map { " · \($0)" } ?? "") + ".")
            }
        }
        if skippedWords > 0 {
            let words = skippedWords == 1 ? "1 word" : "\(skippedWords) words"
            lines.append("\(words) skipped: \(lastFailure ?? "no readable touches from Hex Research Keyboard").")
        }
        if lines.isEmpty, sentBatches == 0, waitingBatches == 0 {
            lines.append((lastFailure ?? "No words were captured from Hex Research Keyboard") + ".")
        }
        return lines
    }

    /// The typing bar's quiet status after the word count: "sending…", "10 sent ✓", "1 skipped".
    func pill(offline: Bool) -> String? {
        var parts: [String] = []
        if waitingBatches > 0 {
            parts.append(offline ? "\(waitingBatches) queued" : "sending…")
        } else if sentWords > 0 {
            parts.append("\(sentWords) sent ✓")
        } else if refusedBatches > 0 {
            parts.append("refused")
        }
        if skippedWords > 0 { parts.append("\(skippedWords) skipped") }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}

/// Ready-to-send drill envelopes on disk, so a drop survives iOS ending the app mid-upload
/// or offline. Only finished `KeyboardTouchPayload` envelopes go here, never the typing log;
/// files are owner-only, readable after first unlock, and deleted once the receiver answers.
nonisolated struct DrillOutbox: Sendable {
    static let folderName = "HEXResearchPendingDrops"

    struct Item: Equatable, Sendable {
        let url: URL
        let words: Int
        let bytes: Data
    }

    enum Failure: Error { case full }

    let directory: URL
    /// Past either cap a new envelope stays in memory only, still sent while the app runs.
    var maxFiles = 200
    var maxBytes = 10 * 1024 * 1024

    static var standard: DrillOutbox? {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            .map { DrillOutbox(directory: $0.appendingPathComponent(folderName, isDirectory: true)) }
    }

    /// Saves one envelope; its file name keeps the order and the word count.
    @discardableResult
    func save(_ bytes: Data, words: Int, now: Date = Date()) throws -> URL {
        let manager = FileManager.default
        try manager.createDirectory(at: directory, withIntermediateDirectories: true,
                                    attributes: [.posixPermissions: 0o700])
        var folder = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        let queued = files()
        let total = queued.reduce(0) { $0 + ((try? $1.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0) }
        guard queued.count < maxFiles, total + bytes.count <= maxBytes else { throw Failure.full }
        let stamp = String(format: "%013lld", Int64(now.timeIntervalSince1970 * 1000))
        let name = "\(stamp)-\(max(0, words))w-\(UUID().uuidString.lowercased())"
        let temporary = directory.appendingPathComponent(name + ".tmp")
        let url = directory.appendingPathComponent(name + ".json")
        guard manager.createFile(atPath: temporary.path, contents: bytes, attributes: [
            .posixPermissions: 0o600,
            .protectionKey: FileProtectionType.completeUntilFirstUserAuthentication,
        ]) else { throw CocoaError(.fileWriteUnknown) }
        try manager.moveItem(at: temporary, to: url)
        return url
    }

    /// Everything still waiting, oldest first. Anything unreadable is removed.
    func load() -> [Item] {
        if let names = try? FileManager.default.contentsOfDirectory(atPath: directory.path) {
            for name in names where name.hasSuffix(".tmp") {
                try? FileManager.default.removeItem(at: directory.appendingPathComponent(name))
            }
        }
        return files().compactMap { url in
            let parts = url.deletingPathExtension().lastPathComponent.split(separator: "-")
            guard parts.count >= 2, parts[1].hasSuffix("w"), let words = Int(parts[1].dropLast()),
                  let bytes = try? Data(contentsOf: url), !bytes.isEmpty, bytes.count <= ResearchDrop.maxEnvelopeBytes else {
                remove(url)
                return nil
            }
            return Item(url: url, words: words, bytes: bytes)
        }
    }

    func remove(_ url: URL) {
        try? FileManager.default.removeItem(at: url)
    }

    private func files() -> [URL] {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []
        return names.filter { $0.hasSuffix(".json") }.sorted().map { directory.appendingPathComponent($0) }
    }
}

/// Sends practice drills in the background while the user keeps typing. Batches wait until
/// the keyboard's logger has flushed their words, then encode, split to fit and upload in
/// order; envelopes wait on disk until the receiver answers, so a send cut short by iOS or
/// a lost connection goes out on the next launch. Nothing here ever interrupts typing:
/// every outcome lands in `stats` for the quiet counter and the end-of-session summary.
///
/// Only prompt drills come through here, and only while auto-send is on with a receiver
/// connected; everything is stamped with `ResearchDrop.drillAutoPolicy`.
@MainActor @Observable
final class DrillUploader {
    typealias Stats = DrillStats
    typealias Encoder = @MainActor ([DrillBatch.Job], PromptDrill.Vocabulary) async -> [DrillBatch.Output?]
    typealias Sender = @Sendable (Data) async throws -> Void

    /// Past this many reads a batch gives up whatever the log says, so nothing loops forever.
    static let maxTries = 8

    private struct Batch {
        let id = UUID()
        let session: UUID
        let attempts: [PromptDrill.Attempt]
        let split: PromptDrill.Split
        let vocabulary: PromptDrill.Vocabulary
        var tries = 0
        var lastEndMS: Double { attempts.last?.endMS ?? 0 }
    }

    private struct Envelope {
        let id = UUID()
        /// Nil for an envelope left on disk by an earlier launch.
        let session: UUID?
        let words: Int
        let bytes: Data
        var file: URL?
    }

    /// Called after every accepted upload, for the sent-today count.
    var onSent: () -> Void = {}
    private(set) var working = false
    /// The last send failed for a reason worth retrying, such as no connection.
    private(set) var offline = false
    private var counts: [UUID: Stats] = [:]
    private var batches: [Batch] = []
    private var outbox: [Envelope] = []
    /// Sessions whose keyboard was dismissed: their log is flushed, so stop waiting on it soon.
    private var finished: Set<UUID> = []
    private var loop: Task<Void, Never>?
    private var backgroundTask = UIBackgroundTaskIdentifier.invalid
    private let clock: @MainActor () -> Double
    private let store: DrillOutbox?
    private let send: Sender
    private let encode: Encoder
    /// Off in tests, which call `tick()` themselves.
    private let runsLoop: Bool

    init(clock: @escaping @MainActor () -> Double = { Date().timeIntervalSince1970 * 1000 },
         outbox: DrillOutbox? = .standard,
         send: Sender? = nil,
         encode: Encoder? = nil,
         runsLoop: Bool = true) {
        self.clock = clock
        store = outbox
        self.send = send ?? { try await ResearchTransport().send($0) }
        self.encode = encode ?? { jobs, vocabulary in await DrillUploader.encodeFromLog(jobs, vocabulary: vocabulary) }
        self.runsLoop = runsLoop
        self.outbox = (outbox?.load() ?? []).map { Envelope(session: nil, words: $0.words, bytes: $0.bytes, file: $0.url) }
    }

    var hasWork: Bool { !batches.isEmpty || !outbox.isEmpty }
    /// Envelopes encoded and waiting to send, on disk where possible.
    var queuedEnvelopes: Int { outbox.count }

    func stats(_ session: UUID) -> Stats {
        var stats = counts[session] ?? Stats()
        stats.waitingBatches = batches.filter { $0.session == session }.count
            + outbox.filter { $0.session == session }.count
        return stats
    }

    func enqueue(_ attempts: [PromptDrill.Attempt], session: UUID, split: PromptDrill.Split,
                 vocabulary: PromptDrill.Vocabulary) {
        guard !attempts.isEmpty else { return }
        batches.append(Batch(session: session, attempts: attempts, split: split, vocabulary: vocabulary))
        start()
    }

    /// Holds a background task right away, before anything waits: leaving the app suspends
    /// it within moments, and the session's last words still have to be read and sent.
    func holdBackground() {
        guard runsLoop else { return }
        beginBackgroundTask()
    }

    /// The session's keyboard went away and flushed its log: send what's left now.
    func finish(_ session: UUID) {
        finished.insert(session)
        start()
        if runsLoop { Task { await tick() } }
    }

    /// Back in the foreground, or on launch: send whatever is still waiting, now.
    func resume() {
        offline = false
        start()
        if runsLoop, hasWork { Task { await tick() } }
    }

    private func start() {
        guard runsLoop else { return }
        guard loop == nil else { return }
        guard hasWork else {
            endBackgroundTask()
            return
        }
        // Let the last batches finish if the app goes to the background mid-upload.
        beginBackgroundTask()
        loop = Task { [weak self] in
            while let self, self.hasWork {
                await self.tick()
                guard self.hasWork else { break }
                try? await Task.sleep(for: .milliseconds(self.nextPassMS()))
            }
            self?.loop = nil
            self?.endBackgroundTask()
        }
    }

    /// Wakes when the next batch has settled, or backs off while offline.
    private func nextPassMS() -> Int {
        if offline { return 10_000 }
        let now = clock()
        let waits = batches.map { finished.contains($0.session) ? 300 : DrillBatch.settleMS - (now - $0.lastEndMS) }
        guard let soonest = waits.min() else { return 2_500 }
        return Int(min(2_500, max(300, soonest)))
    }

    private func beginBackgroundTask() {
        guard backgroundTask == .invalid else { return }
        backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Hex Research drills") { [weak self] in
            MainActor.assumeIsolated { self?.endBackgroundTask() }
        }
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    func tick() async {
        guard !working, hasWork else { return }
        working = true
        defer { working = false }
        await encodeSettled()
        await sendQueued()
    }

    private func encodeSettled() async {
        let now = clock()
        let ready = batches.filter { finished.contains($0.session) || now - $0.lastEndMS >= DrillBatch.settleMS }
        guard let vocabulary = ready.first?.vocabulary else { return }
        let jobs = ready.map { batch in
            // A dismissed keyboard has flushed: one retry covers its writer's last turn.
            // Still typing: give the log a few passes before calling a word unreadable.
            let giveUp = batch.tries >= Self.maxTries
                || (finished.contains(batch.session) ? batch.tries >= 1
                    : batch.tries >= 3 && now - batch.lastEndMS >= 15_000)
            return DrillBatch.Job(attempts: batch.attempts, split: batch.split, giveUp: giveUp)
        }
        let outputs = await encode(jobs, vocabulary)
        for (offset, batch) in ready.enumerated() {
            guard let index = batches.firstIndex(where: { $0.id == batch.id }) else { continue }
            var output = offset < outputs.count ? outputs[offset] : nil
            if output == nil, jobs[offset].giveUp {
                output = DrillBatch.Output(skipped: batch.attempts.count, failure: "Couldn’t read the keyboard’s log file")
            }
            guard let output else {
                batches[index].tries += 1
                continue
            }
            batches.remove(at: index)
            if output.skipped > 0 {
                counts[batch.session, default: Stats()].skippedWords += output.skipped
                counts[batch.session, default: Stats()].lastFailure = output.failure
            }
            for piece in output.pieces {
                let file = try? store?.save(piece.bytes, words: piece.words)
                outbox.append(Envelope(session: batch.session, words: piece.words, bytes: piece.bytes, file: file))
            }
        }
    }

    private func sendQueued() async {
        while let envelope = outbox.first {
            do {
                try await send(envelope.bytes)
                settle(envelope)
                offline = false
                if let session = envelope.session {
                    counts[session, default: Stats()].sentBatches += 1
                    counts[session, default: Stats()].sentWords += envelope.words
                }
                onSent()
            } catch let failure as ResearchTransport.Failure where failure.isFinal {
                // Retrying the same bytes would get the same answer.
                settle(envelope)
                guard let session = envelope.session else { continue }
                counts[session, default: Stats()].refusedBatches += 1
                if case .refused(let status, let reason) = failure {
                    counts[session, default: Stats()].refusal = status
                    counts[session, default: Stats()].refusalReason = reason
                } else {
                    counts[session, default: Stats()].refusal = 0
                    counts[session, default: Stats()].refusalReason = nil
                }
            } catch {
                offline = true
                return
            }
        }
    }

    /// The receiver answered for good: forget the envelope and its file.
    private func settle(_ envelope: Envelope) {
        outbox.removeAll { $0.id == envelope.id }
        if let file = envelope.file { store?.remove(file) }
    }

    /// Reads the keyboard's log off the main thread and encodes the jobs for auto-send.
    static func encodeFromLog(_ jobs: [DrillBatch.Job], vocabulary: PromptDrill.Vocabulary) async -> [DrillBatch.Output?] {
        let device = ResearchSession.currentDevice()
        guard let participant = try? ResearchKeychain.participant() else {
            let why = "Couldn’t open this app’s Keychain while the iPhone was locked"
            return jobs.map { $0.giveUp ? DrillBatch.Output(skipped: $0.attempts.count, failure: why) : nil }
        }
        return await Task.detached(priority: .utility) {
            DrillBatch.encode(jobs, rows: DrillBatch.readRows(), vocabulary: vocabulary, device: device,
                              participant: participant, autoSent: true)
        }.value
    }
}
#endif