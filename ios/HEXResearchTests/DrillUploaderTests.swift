import XCTest
@testable import HEXResearch

/// Background drill uploads: the disk outbox, refusals with the receiver's reason, giving up
/// on an unreadable log instead of looping, honest summaries, and reading a live log.
@MainActor
final class DrillUploaderTests: XCTestCase {
    private var folder: URL!

    override func setUp() async throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("drill-uploader-\(UUID().uuidString)")
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: folder)
    }

    private var outbox: DrillOutbox { DrillOutbox(directory: folder) }

    private func attempts(_ count: Int, endMS: Double = 1_000) -> [PromptDrill.Attempt] {
        (0..<count).map { PromptDrill.Attempt(targetIdx: $0 + 1, committedIdx: $0 + 1, startMS: 0, endMS: endMS) }
    }

    private func vocabulary() throws -> PromptDrill.Vocabulary { try PromptDrill.Vocabulary(words: ["alpha", "bravo", "charlie"]) }

    private let payload = KeyboardTouchPayload(mode: .promptDrill, device: .init(), language: .init(primary: .en),
                                               layouts: [], events: [])

    /// An encoder that turns each job into one envelope naming its word count.
    private func encodesEverything() -> DrillUploader.Encoder {
        { jobs, _ in
            jobs.map { job in
                DrillBatch.Output(pieces: [.init(attempts: job.attempts, payload: self.payload,
                                                 bytes: Data("{\"words\":\(job.attempts.count)}".utf8))])
            }
        }
    }

    private actor Recorder {
        var sent: [Data] = []
        var failures: [Error] = []
        func record(_ data: Data) throws {
            if !failures.isEmpty { throw failures.removeFirst() }
            sent.append(data)
        }
        func fail(with errors: [Error]) { failures = errors }
    }

    // MARK: Outbox

    func testOutboxSavesOwnerOnlyFilesAndReloadsThemInOrder() throws {
        let first = try outbox.save(Data("one".utf8), words: 3, now: Date(timeIntervalSince1970: 1))
        try outbox.save(Data("two".utf8), words: 5, now: Date(timeIntervalSince1970: 2))
        let mode = try FileManager.default.attributesOfItem(atPath: first.path)[.posixPermissions] as? NSNumber
        XCTAssertEqual(mode?.intValue, 0o600)
        let items = outbox.load()
        XCTAssertEqual(items.map(\.words), [3, 5])
        XCTAssertEqual(items.map(\.bytes), [Data("one".utf8), Data("two".utf8)])
        outbox.remove(first)
        XCTAssertEqual(outbox.load().map(\.words), [5])
    }

    func testOutboxRefusesPastItsCaps() throws {
        var small = outbox
        small.maxFiles = 1
        try small.save(Data("one".utf8), words: 1)
        XCTAssertThrowsError(try small.save(Data("two".utf8), words: 1))
        var tight = DrillOutbox(directory: folder.appendingPathComponent("bytes"))
        tight.maxBytes = 4
        XCTAssertThrowsError(try tight.save(Data("too big".utf8), words: 1))
    }

    // MARK: Uploader

    func testEnvelopeWaitsOnDiskUntilTheReceiverTakesIt() async throws {
        let recorder = Recorder()
        await recorder.fail(with: [URLError(.notConnectedToInternet)])
        var now = 10_000.0
        let session = UUID()
        let uploader = DrillUploader(clock: { now }, outbox: outbox, send: { try await recorder.record($0) },
                                     encode: encodesEverything(), runsLoop: false)
        uploader.enqueue(attempts(2), session: session, split: .train, vocabulary: try vocabulary())
        now += DrillBatch.settleMS
        await uploader.tick()
        XCTAssertTrue(uploader.offline)
        XCTAssertEqual(outbox.load().map(\.words), [2], "Saved before the send, so a killed app still has it.")
        XCTAssertEqual(uploader.stats(session).headline(offline: true), "Saved · waiting for connection")

        // The next launch picks it up and sends it.
        var sent = 0
        let relaunched = DrillUploader(clock: { now }, outbox: outbox, send: { try await recorder.record($0) },
                                       encode: encodesEverything(), runsLoop: false)
        relaunched.onSent = { sent += 1 }
        XCTAssertEqual(relaunched.queuedEnvelopes, 1)
        await relaunched.tick()
        let delivered = await recorder.sent
        XCTAssertEqual(delivered, [Data("{\"words\":2}".utf8)])
        XCTAssertEqual(sent, 1)
        XCTAssertTrue(outbox.load().isEmpty, "Deleted once the receiver said 2xx.")
    }

    func testRefusalIsDeletedAndExplainedWithTheReceiversReason() async throws {
        let recorder = Recorder()
        await recorder.fail(with: [ResearchTransport.Failure.refused(400, reason: "unpinned_policy_hash")])
        let session = UUID()
        let uploader = DrillUploader(clock: { 0 }, outbox: outbox, send: { try await recorder.record($0) },
                                     encode: encodesEverything(), runsLoop: false)
        uploader.enqueue(attempts(3), session: session, split: .train, vocabulary: try vocabulary())
        uploader.finish(session)
        await uploader.tick()
        XCTAssertTrue(outbox.load().isEmpty, "A permanent refusal never retries the same bytes.")
        let stats = uploader.stats(session)
        XCTAssertEqual(stats.refusedBatches, 1)
        XCTAssertEqual(stats.refusal, 400)
        XCTAssertEqual(stats.refusalReason, "unpinned_policy_hash")
        XCTAssertEqual(stats.headline(offline: false), "Upload refused")
        XCTAssertTrue(stats.problems.contains { $0.contains("HTTP 400 · unpinned_policy_hash") })
        XCTAssertFalse(uploader.hasWork)
    }

    func testUnreadableLogGivesUpInsteadOfLoopingForever() async throws {
        var now = 0.0
        let session = UUID()
        var calls = 0
        let uploader = DrillUploader(clock: { now }, outbox: outbox, send: { _ in XCTFail("nothing to send") },
                                     encode: { jobs, _ in
                                         calls += 1
                                         // Like a log that never reads: nil until the job gives up.
                                         return DrillBatch.encode(jobs, rows: .failure(ResearchSieve.Failure.unreadable),
                                                                  vocabulary: try! PromptDrill.Vocabulary(words: ["alpha"]),
                                                                  device: .init(), participant: "", autoSent: true)
                                     }, runsLoop: false)
        uploader.enqueue(attempts(4), session: session, split: .train, vocabulary: try vocabulary())
        for _ in 0..<20 where uploader.hasWork {
            now += 6_000
            await uploader.tick()
        }
        XCTAssertFalse(uploader.hasWork, "The batch is gone, not retried forever.")
        XCTAssertLessThanOrEqual(calls, DrillUploader.maxTries + 1)
        let stats = uploader.stats(session)
        XCTAssertEqual(stats.skippedWords, 4)
        XCTAssertEqual(stats.lastFailure, "Couldn’t read the keyboard’s log file")
        XCTAssertEqual(stats.headline(offline: false), "Nothing sent")
        XCTAssertEqual(stats.problems, ["4 words skipped: Couldn’t read the keyboard’s log file."])
    }

    func testEncoderReturningNothingStillEndsOnceTheSessionFinishes() async throws {
        let session = UUID()
        let uploader = DrillUploader(clock: { 0 }, outbox: outbox, send: { _ in }, encode: { jobs, _ in jobs.map { _ in nil } },
                                     runsLoop: false)
        uploader.enqueue(attempts(2), session: session, split: .train, vocabulary: try vocabulary())
        uploader.finish(session)
        await uploader.tick()
        XCTAssertTrue(uploader.hasWork, "One more look after the keyboard flushes.")
        await uploader.tick()
        XCTAssertFalse(uploader.hasWork)
        XCTAssertEqual(uploader.stats(session).skippedWords, 2)
    }

    func testNoLogReadsAsNoLogAndOnlyGivesUpWhenAsked() throws {
        let vocabulary = try PromptDrill.Vocabulary(words: ["alpha"])
        let jobs = [DrillBatch.Job(attempts: attempts(1), split: .train, giveUp: false),
                    DrillBatch.Job(attempts: attempts(2), split: .train, giveUp: true)]
        let outputs = DrillBatch.encode(jobs, rows: DrillBatch.readRows { throw ResearchSieve.Failure.noLog },
                                        vocabulary: vocabulary, device: .init(), participant: "", autoSent: true)
        XCTAssertNil(outputs[0])
        XCTAssertEqual(outputs[1]?.skipped, 2)
        XCTAssertEqual(outputs[1]?.failure, "No log file from Hex Research Keyboard yet")
        if case .failure(let error) = DrillBatch.readRows({ throw CocoaError(.fileReadNoSuchFile) }) {
            XCTAssertEqual(error as? ResearchSieve.Failure, .unreadable)
        } else {
            XCTFail("A missing file is a failure")
        }
    }

    // MARK: Summary

    func testHeadlineNeverClaimsASendThatDidNotHappen() {
        func headline(_ edit: (inout DrillStats) -> Void, offline: Bool = false) -> String {
            var stats = DrillStats()
            edit(&stats)
            return stats.headline(offline: offline)
        }
        XCTAssertEqual(headline { _ in }, "Nothing sent")
        XCTAssertEqual(headline { $0.skippedWords = 12 }, "Nothing sent")
        XCTAssertEqual(headline { $0.waitingBatches = 1 }, "Sending…")
        XCTAssertEqual(headline({ $0.waitingBatches = 1 }, offline: true), "Saved · waiting for connection")
        XCTAssertEqual(headline { $0.sentBatches = 2; $0.sentWords = 12 }, "Session sent")
        XCTAssertEqual(headline { $0.sentBatches = 2; $0.skippedWords = 1 }, "Partially sent")
        XCTAssertEqual(headline { $0.sentBatches = 2; $0.refusedBatches = 1 }, "Partially sent")
        XCTAssertEqual(headline { $0.refusedBatches = 1; $0.refusal = 401 }, "Upload refused")
        var nothing = DrillStats()
        nothing.lastFailure = "No log file from Hex Research Keyboard yet"
        XCTAssertEqual(nothing.problems, ["No log file from Hex Research Keyboard yet."])
    }

    func testPillShowsWhatsHappeningQuietly() {
        var stats = DrillStats()
        XCTAssertNil(stats.pill(offline: false))
        stats.waitingBatches = 1
        XCTAssertEqual(stats.pill(offline: false), "sending…")
        XCTAssertEqual(stats.pill(offline: true), "1 queued")
        stats.waitingBatches = 0
        stats.sentWords = 10
        stats.sentBatches = 2
        XCTAssertEqual(stats.pill(offline: false), "10 sent ✓")
        stats.skippedWords = 1
        XCTAssertEqual(stats.pill(offline: false), "10 sent ✓ · 1 skipped")
    }

    // MARK: Transport

    func testRefusalReasonIsTheReceiversShortPrintableError() {
        XCTAssertEqual(ResearchTransport.reason(Data(#"{"error":"unpinned_policy_hash"}"#.utf8)), "unpinned_policy_hash")
        XCTAssertEqual(ResearchTransport.reason(Data("{\"error\":\"bad\\u0007\\n token\"}".utf8)), "bad token")
        XCTAssertEqual(ResearchTransport.reason(Data(#"{"error":"\#(String(repeating: "x", count: 400))"}"#.utf8))?.count, 256)
        XCTAssertNil(ResearchTransport.reason(Data("<html>nope</html>".utf8)))
        XCTAssertNil(ResearchTransport.reason(Data(#"{"message":"no error key"}"#.utf8)))
        XCTAssertNil(ResearchTransport.reason(Data(#"{"error":42}"#.utf8)))
        XCTAssertTrue(ResearchTransport.Failure.refused(400, reason: "unpinned_policy_hash").isFinal)
        XCTAssertTrue(ResearchTransport.Failure.refused(400, reason: "x").errorDescription?.contains("HTTP 400 · x") ?? false)
    }

    // MARK: Live log

    func testLiveReadIgnoresTheLineStillBeingWritten() throws {
        let whole = #"{"type":"ui","session":"s","t":1,"action":"globe"}"#
        let data = Data((whole + "\n" + #"{"type":"touch","session":"s","t":2,"ph"#).utf8)
        XCTAssertEqual(try ResearchSieve.rows(data, live: true).count, 1)
        XCTAssertThrowsError(try ResearchSieve.rows(data), "A finished export still fails closed.")
        // A damaged line that isn't a touch or layout is passed over; a touch the app can't read is not.
        let damaged = Data((whole + "\n{not json\n" + whole + "\n").utf8)
        XCTAssertEqual(try ResearchSieve.rows(damaged, live: true).count, 2)
        let badTouch = Data((#"{"type":"touch","session":"s","t":2,"id":1,"phase":"wobble"}"# + "\n").utf8)
        XCTAssertThrowsError(try ResearchSieve.rows(badTouch, live: true))
    }

    func testLiveLogsSayWhenThereIsNoLogAndTrimEachFilesTail() throws {
        XCTAssertThrowsError(try ResearchSession.readLiveLogs(directory: folder)) {
            XCTAssertEqual($0 as? ResearchSieve.Failure, .noLog)
        }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let line = #"{"type":"ui","session":"s","t":1,"action":"globe"}"#
        try Data((line + "\n" + #"{"type":"touch","se"#).utf8).write(to: folder.appendingPathComponent("2026-12-05.ndjson"))
        try Data((line + "\n").utf8).write(to: folder.appendingPathComponent("2026-12-06.ndjson"))
        let data = try ResearchSession.readLiveLogs(directory: folder)
        XCTAssertEqual(String(decoding: data, as: UTF8.self), line + "\n" + line + "\n")
        XCTAssertEqual(try ResearchSieve.rows(data, live: true).count, 2)
    }

    // MARK: Two thumbs

    /// "ab" then "ba", typed fast with two thumbs: the second word's first key comes down
    /// before the first word's Space lifts (rollover), and the app sees each space a little late.
    private func rolloverLog() throws -> [ResearchSieve.Row] {
        let keys = ["a", "b", "space"].enumerated().map { "{\"id\":\"\($1)\",\"frame\":[\($0 * 40),0,40,50]}" }
        var lines = ["{\"type\":\"layout\",\"session\":\"s\",\"mt\":0,\"t\":0,\"hash\":\"L\",\"language\":\"en\",\"keys\":[\(keys.joined(separator: ","))]}"]
        func touch(_ id: Int, _ phase: String, _ time: Int, _ key: String) {
            let x = ["a": 20, "b": 60, "space": 100][key]!
            lines.append("{\"type\":\"touch\",\"session\":\"s\",\"mt\":\(time),\"t\":\(time),\"ts\":\(time),\"id\":\(id),\"phase\":\"\(phase)\",\"x\":\(x),\"y\":25,\"key\":\"\(key)\",\"layout\":\"L\"}")
        }
        touch(1, "began", 1000, "a"); touch(1, "ended", 1050, "a")
        touch(2, "began", 1100, "b"); touch(2, "ended", 1150, "b")
        touch(3, "began", 1200, "space")
        touch(4, "began", 1250, "b")   // second thumb, before Space lifts
        touch(3, "ended", 1280, "space")
        touch(4, "ended", 1300, "b")
        touch(5, "began", 1350, "a"); touch(5, "ended", 1400, "a")
        touch(6, "began", 1450, "space"); touch(6, "ended", 1500, "space")
        return try ResearchSieve.rows(Data(lines.joined(separator: "\n").utf8))
    }

    func testOverlappingThumbsKeepEveryTouchInExactlyOneWord() throws {
        let vocabulary = try PromptDrill.Vocabulary(words: ["ab", "ba"])
        // The app saw the first space at 1260 (after the rollover) and the second at 1510.
        let attempts = [
            PromptDrill.Attempt(targetIdx: vocabulary.index("ab"), committedIdx: vocabulary.index("ab"), startMS: 900, endMS: 1260),
            PromptDrill.Attempt(targetIdx: vocabulary.index("ba"), committedIdx: vocabulary.index("ba"), startMS: 1260, endMS: 1510),
        ]
        let payload = try PromptDrill.encode(try rolloverLog(), attempts: attempts, vocabulary: vocabulary)
        XCTAssertEqual(payload.events.count, 2, "Neither word is dropped.")
        func keys(_ event: KeyboardTouchPayload.Event) -> [Int] {
            event.touches.filter { $0.phase == .began }.map(\.resolvedKeyId)
        }
        XCTAssertEqual(keys(payload.events[0]), [97, 98, 242], "a, b, then its Space, whole.")
        XCTAssertEqual(keys(payload.events[1]), [98, 97, 242], "The early b belongs to the second word.")
        let total = payload.events.flatMap(\.touches).count
        XCTAssertEqual(total, 12, "Every logged touch sample, each once.")
    }

    func testBoundariesNeverSnapAcrossASwipe() throws {
        let rows = try ResearchSieve.rows(Data("""
        {"type":"touch","session":"s","t":1000,"id":1,"phase":"began","key":"space"}
        {"type":"ui","session":"s","t":1200,"action":"swipe_end"}
        """.utf8))
        let boundaries = ResearchSieve.Boundaries(rows)
        XCTAssertEqual(boundaries.snap(1100), 1000)
        XCTAssertEqual(boundaries.snap(1300), 1300, "A swiped word ends where the app saw it.")
        XCTAssertEqual(boundaries.snap(2000), 2000, "Too far from any Space to move.")
        XCTAssertEqual(boundaries.snap(1100, after: 1000), 1100)
    }
}