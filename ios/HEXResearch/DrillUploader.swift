#if HEX_RESEARCH
import Foundation
import UIKit

/// Turns finished practice words into upload-sized envelopes. Pure apart from the
/// encoder it's given, so unit tests cover splitting and retries directly.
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
    }

    /// Failures that mean the keyboard's log hasn't caught up yet, rather than a bad word.
    static func waitsForLog(_ error: Error) -> Bool {
        guard let failure = error as? ResearchSieve.Failure else { return false }
        return failure == .incomplete || failure == .noTouches || failure == .missingLayout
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
        }
        guard attempts.count > 1 else {
            output.skipped += 1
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

    /// Reads the flushed log once and encodes every job. Nil for a job whose words aren't
    /// readable yet (or when the log itself couldn't be read): try it again on the next pass.
    static func encode(_ jobs: [Job], vocabulary: PromptDrill.Vocabulary, device: KeyboardTouchPayload.Device,
                       participant: String, autoSent: Bool) -> [Output?] {
        guard let rows = try? ResearchSieve.rows(ResearchSession.readLogs()) else {
            return jobs.map { _ in nil }
        }
        return jobs.map { job in
            try? split(job.attempts, giveUp: job.giveUp) { attempts in
                let payload = try PromptDrill.encode(rows, attempts: attempts, vocabulary: vocabulary, device: device)
                return (payload, try ResearchDrop.encode(payload, split: job.split, participantHash: participant,
                                                         autoSent: autoSent))
            }
        }
    }
}

/// Sends practice drills in the background while the user keeps typing. Batches wait until
/// the keyboard's logger has flushed their words, then encode, split to fit and upload in
/// order; failed sends stay queued and retry. Nothing here ever interrupts typing: every
/// outcome lands in `stats` for the quiet counter and the end-of-session summary.
///
/// Only prompt drills come through here, and only while auto-send is on with a receiver
/// connected; everything is stamped with `ResearchDrop.drillAutoPolicy`.
@MainActor @Observable
final class DrillUploader {
    struct Stats: Equatable, Sendable {
        var sentBatches = 0
        var sentWords = 0
        /// Batches still waiting to encode or send.
        var waitingBatches = 0
        var skippedWords = 0
        var refusedBatches = 0
        /// The receiver's last refusal: an HTTP status, or 0 when uploads aren't configured.
        var refusal: Int?
    }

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
        let session: UUID
        let words: Int
        let bytes: Data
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
    private let transport = ResearchTransport()
    private let clock: @MainActor () -> Double

    init(clock: @escaping @MainActor () -> Double = { Date().timeIntervalSince1970 * 1000 }) {
        self.clock = clock
    }

    var hasWork: Bool { !batches.isEmpty || !outbox.isEmpty }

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

    /// The session's keyboard went away and flushed its log: send what's left now.
    func finish(_ session: UUID) {
        finished.insert(session)
        start()
        Task { await tick() }
    }

    private func start() {
        guard loop == nil else { return }
        // Let the last batches finish if the app goes to the background mid-upload.
        if backgroundTask == .invalid {
            backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Hex Research drills") { [weak self] in
                MainActor.assumeIsolated { self?.endBackgroundTask() }
            }
        }
        loop = Task { [weak self] in
            while let self, self.hasWork {
                await self.tick()
                guard self.hasWork else { break }
                try? await Task.sleep(for: .seconds(self.offline ? 10 : 2.5))
            }
            self?.loop = nil
            self?.endBackgroundTask()
        }
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    private func tick() async {
        guard !working, hasWork else { return }
        working = true
        defer { working = false }
        await encodeSettled()
        await sendQueued()
    }

    private func encodeSettled() async {
        let now = clock()
        let ready = batches.filter { finished.contains($0.session) || now - $0.lastEndMS >= DrillBatch.settleMS }
        guard let vocabulary = ready.first?.vocabulary,
              let participant = try? ResearchKeychain.participant() else { return }
        let jobs = ready.map { batch in
            // A dismissed keyboard has flushed: one retry covers its writer's last turn.
            // Still typing: give the log a few passes before calling a word unreadable.
            let giveUp = finished.contains(batch.session) ? batch.tries >= 1
                : batch.tries >= 3 && now - batch.lastEndMS >= 15_000
            return DrillBatch.Job(attempts: batch.attempts, split: batch.split, giveUp: giveUp)
        }
        let device = ResearchSession.currentDevice()
        let outputs = await Task.detached(priority: .utility) {
            DrillBatch.encode(jobs, vocabulary: vocabulary, device: device, participant: participant, autoSent: true)
        }.value
        for (batch, output) in zip(ready, outputs) {
            guard let index = batches.firstIndex(where: { $0.id == batch.id }) else { continue }
            guard let output else {
                batches[index].tries += 1
                continue
            }
            batches.remove(at: index)
            counts[batch.session, default: Stats()].skippedWords += output.skipped
            outbox += output.pieces.map { Envelope(session: batch.session, words: $0.words, bytes: $0.bytes) }
        }
    }

    private func sendQueued() async {
        while let envelope = outbox.first {
            do {
                try await transport.send(envelope.bytes)
                outbox.removeFirst()
                offline = false
                counts[envelope.session, default: Stats()].sentBatches += 1
                counts[envelope.session, default: Stats()].sentWords += envelope.words
                onSent()
            } catch let failure as ResearchTransport.Failure where failure.isFinal {
                // Retrying the same bytes would get the same answer.
                outbox.removeFirst()
                counts[envelope.session, default: Stats()].refusedBatches += 1
                if case .refused(let status) = failure {
                    counts[envelope.session, default: Stats()].refusal = status
                } else {
                    counts[envelope.session, default: Stats()].refusal = 0
                }
            } catch {
                offline = true
                return
            }
        }
    }
}
#endif