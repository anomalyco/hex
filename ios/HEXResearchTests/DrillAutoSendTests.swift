import XCTest
@testable import HEXResearch

/// Practice drills that upload while you type: which policy they carry, and how batches
/// stay under the receiver's 32 KiB envelope limit.
final class DrillAutoSendTests: XCTestCase {
    private let participant = String(repeating: "a", count: 64)
    private let targets = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"]
    private let letters = Array("abcdefghij").map(String.init)

    /// A research keyboard log with one swiped word per target: `moves` samples each, like a
    /// real swipe, and a recognizer result naming the target.
    private func swipeLog(words: Int, moves: Int) throws -> (rows: [ResearchSieve.Row], attempts: [PromptDrill.Attempt],
                                                             vocabulary: PromptDrill.Vocabulary) {
        let vocabulary = try PromptDrill.Vocabulary(words: targets)
        let keys = letters.enumerated().map { "{\"id\":\"\($1)\",\"frame\":[\($0 * 36),0,36,50]}" }
        var lines = ["{\"type\":\"layout\",\"session\":\"s\",\"mt\":0,\"t\":0,\"hash\":\"L\",\"language\":\"en\",\"keys\":[\(keys.joined(separator: ","))]}"]
        var attempts: [PromptDrill.Attempt] = []
        func touch(_ id: Int, _ phase: String, _ time: Int, _ x: Double) -> String {
            let key = letters[min(letters.count - 1, Int(x / 36))]
            return "{\"type\":\"touch\",\"session\":\"s\",\"mt\":\(time),\"t\":\(time),\"ts\":\(time),\"id\":\(id),\"phase\":\"\(phase)\",\"x\":\(x),\"y\":25.4,\"r\":4,\"key\":\"\(key)\",\"layout\":\"L\"}"
        }
        for word in 0..<words {
            let base = 1000 + word * 1000
            lines.append(touch(word + 1, "began", base, 4.5))
            for move in 0..<moves {
                lines.append(touch(word + 1, "moved", base + 1 + move, Double((move * 7) % 355) + 0.5))
            }
            lines.append(touch(word + 1, "ended", base + moves + 1, 200.5))
            let target = targets[word % targets.count]
            lines.append("{\"type\":\"ui\",\"session\":\"s\",\"mt\":\(base + moves + 2),\"t\":\(base + moves + 2),\"action\":\"swipe_end\",\"points\":\(moves + 2),\"decode_us\":4100,\"chosenRank\":1,\"topScore\":-3.2,\"margin\":1.1,\"readings\":[\"\(target)\"]}")
            attempts.append(.init(targetIdx: vocabulary.index(target), committedIdx: vocabulary.index(target),
                                  startMS: Double(base - 10), endMS: Double(base + moves + 5)))
        }
        return (try ResearchSieve.rows(Data(lines.joined(separator: "\n").utf8)), attempts, vocabulary)
    }

    /// Any valid drill payload, for tests that only care about envelope sizes.
    private func tinyPayload() throws -> KeyboardTouchPayload {
        let log = try swipeLog(words: 1, moves: 3)
        return try PromptDrill.encode(log.rows, attempts: log.attempts, vocabulary: log.vocabulary)
    }

    private func envelope(_ bytes: Data) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [String: Any])
    }

    func testBothPoliciesArePinned() {
        XCTAssertEqual(ResearchDrop.policy,
                       "hex-keyboard-zero-prose/v1\nclosed-keyboard-contract;no-media;no-words;preview-required\n")
        XCTAssertEqual(ResearchDrop.policyHash, "af3707125c169826d6fdc854cedf2fd0a8e6fe4743e8668f6131f3cb5abb67b9")
        XCTAssertEqual(ResearchDrop.drillAutoPolicy,
                       "hex-keyboard-zero-prose/v2\nclosed-keyboard-contract;no-media;no-words;drill-auto-send\n")
        XCTAssertEqual(ResearchDrop.drillAutoPolicyHash, "f28bb587707c59f480dad1bba5b3e9c9e9e3e62e9165eff20f5ea958b0c1d0d5")
        XCTAssertEqual(ResearchDrop.maxEnvelopeBytes, 32 * 1024)
    }

    func testOnlyAutoSentPromptDrillsCarryTheDrillPolicy() throws {
        let log = try swipeLog(words: 2, moves: 20)
        let drill = try PromptDrill.encode(log.rows, attempts: log.attempts, vocabulary: log.vocabulary)
        XCTAssertEqual(drill.mode, .promptDrill)

        let auto = try envelope(ResearchDrop.encode(drill, split: .train, participantHash: participant, autoSent: true))
        XCTAssertEqual((auto["edgeScreen"] as? [String: Any])?["policyHash"] as? String, ResearchDrop.drillAutoPolicyHash)
        // The receiver's closed consent enum is unchanged: still a prompt drill, words never included.
        XCTAssertEqual((auto["consent"] as? [String: Any])?["mode"] as? String, "prompt-drill")
        XCTAssertEqual((auto["consent"] as? [String: Any])?["wordsIncluded"] as? Bool, false)
        XCTAssertEqual((auto["consent"] as? [String: Any])?["policyVersion"] as? Int, 1)

        // Auto-send off: the same drill is previewed, under the preview-required policy.
        let reviewed = try envelope(ResearchDrop.encode(drill, split: .train, participantHash: participant))
        XCTAssertEqual((reviewed["edgeScreen"] as? [String: Any])?["policyHash"] as? String, ResearchDrop.policyHash)
        XCTAssertEqual((reviewed["consent"] as? [String: Any])?["mode"] as? String, "prompt-drill")

        // A real-typing drop is never sent without a preview.
        let real = try ResearchSieve.convert(log.rows, options: .init(startMS: 0, endMS: 1_500))
        XCTAssertEqual(real.mode, .realDropFeatures)
        XCTAssertThrowsError(try ResearchDrop.encode(real, split: .train, participantHash: participant, autoSent: true))
        let drop = try envelope(ResearchDrop.encode(real, split: .train, participantHash: participant))
        XCTAssertEqual((drop["edgeScreen"] as? [String: Any])?["policyHash"] as? String, ResearchDrop.policyHash)
        XCTAssertEqual((drop["consent"] as? [String: Any])?["mode"] as? String, "per-drop-previewed")
    }

    func testSwipeHeavyBatchSplitsUnderTheEnvelopeLimit() throws {
        let log = try swipeLog(words: 8, moves: 110)
        func encode(_ attempts: [PromptDrill.Attempt]) throws -> (KeyboardTouchPayload, Data) {
            let payload = try PromptDrill.encode(log.rows, attempts: attempts, vocabulary: log.vocabulary)
            return (payload, try ResearchDrop.encode(payload, split: .train, participantHash: participant, autoSent: true))
        }
        // As one envelope these words would be refused with 413 envelope_too_large.
        do {
            let whole = try encode(log.attempts).1
            XCTAssertGreaterThan(whole.count, DrillBatch.maxBytes)
        } catch {
            XCTAssertEqual(error as? ResearchSieve.Failure, .tooLarge)
        }

        let output = try DrillBatch.split(log.attempts, giveUp: false, encode: encode)
        XCTAssertGreaterThan(output.pieces.count, 1)
        XCTAssertEqual(output.skipped, 0)
        XCTAssertEqual(output.pieces.map(\.words).reduce(0, +), log.attempts.count, "Every word still goes out.")
        XCTAssertEqual(output.pieces.flatMap(\.attempts).map(\.targetIdx), log.attempts.map(\.targetIdx), "In order.")
        for piece in output.pieces {
            XCTAssertLessThanOrEqual(piece.bytes.count, DrillBatch.maxBytes)
            let body = try envelope(piece.bytes)
            XCTAssertEqual((body["edgeScreen"] as? [String: Any])?["policyHash"] as? String, ResearchDrop.drillAutoPolicyHash)
            let events = try XCTUnwrap((body["payload"] as? [String: Any])?["events"] as? [[String: Any]])
            XCTAssertEqual(events.count, piece.words)
            XCTAssertTrue(events.allSatisfy { ($0["touches"] as? [Any])?.count ?? 0 <= 512 })
        }
    }

    func testOversizedPiecesHalveDownToOneWordAndSkipOnlyWhatCannotFit() throws {
        let attempts = (0..<5).map { PromptDrill.Attempt(targetIdx: $0 + 1, committedIdx: 0, startMS: 0, endMS: 1) }
        let payload = try tinyPayload()
        var calls: [[Int]] = []
        // About 9 KB a word, and word 3 alone is too big for any envelope.
        let output = try DrillBatch.split(attempts, giveUp: false) { batch in
            calls.append(batch.map(\.targetIdx))
            let size = batch.reduce(0) { $0 + ($1.targetIdx == 3 ? 40_000 : 9_000) }
            return (payload, Data(count: size))
        }
        XCTAssertEqual(output.pieces.map { $0.attempts.map(\.targetIdx) }, [[1, 2], [4, 5]])
        XCTAssertEqual(output.skipped, 1)
        XCTAssertEqual(calls.first, [1, 2, 3, 4, 5])
    }

    func testAWordStillBeingWrittenHoldsTheBatchUntilGivingUp() throws {
        let attempts = (0..<4).map { PromptDrill.Attempt(targetIdx: $0 + 1, committedIdx: 0, startMS: 0, endMS: 1) }
        let payload = try tinyPayload()
        func encode(_ batch: [PromptDrill.Attempt]) throws -> (KeyboardTouchPayload, Data) {
            if batch.contains(where: { $0.targetIdx == 4 }) { throw ResearchSieve.Failure.incomplete }
            return (payload, Data(count: 100))
        }
        // While typing goes on, the whole batch waits for the log rather than losing a word.
        XCTAssertThrowsError(try DrillBatch.split(attempts, giveUp: false, encode: encode)) {
            XCTAssertEqual($0 as? ResearchSieve.Failure, .incomplete)
        }
        let output = try DrillBatch.split(attempts, giveUp: true, encode: encode)
        XCTAssertEqual(output.pieces.flatMap(\.attempts).map(\.targetIdx), [1, 2, 3])
        XCTAssertEqual(output.skipped, 1)

        // A word that can't be labeled (two swipes in one word) never blocks its neighbors.
        let invalid = try DrillBatch.split(attempts, giveUp: false) { batch in
            if batch.contains(where: { $0.targetIdx == 2 }) { throw ResearchSieve.Failure.invalid }
            return (payload, Data(count: 100))
        }
        XCTAssertEqual(invalid.pieces.flatMap(\.attempts).map(\.targetIdx), [1, 3, 4])
        XCTAssertEqual(invalid.skipped, 1)
    }

    func testOnlyRetryableRefusalsStayQueued() {
        XCTAssertTrue(ResearchTransport.Failure.refused(413).isFinal)
        XCTAssertTrue(ResearchTransport.Failure.refused(401).isFinal)
        XCTAssertTrue(ResearchTransport.Failure.configuration.isFinal)
        XCTAssertFalse(ResearchTransport.Failure.refused(429).isFinal)
        XCTAssertFalse(ResearchTransport.Failure.refused(408).isFinal)
        XCTAssertFalse(ResearchTransport.Failure.refused(503).isFinal)
        XCTAssertFalse(ResearchTransport.Failure.refused(0).isFinal)
    }

    @MainActor
    func testBatchesWaitForTheLoggerToFlush() {
        // TypingLogger flushes every 2 s; reading sooner could split a gesture.
        XCTAssertGreaterThan(DrillBatch.settleMS, TypingLogger.flushInterval * 1000)
        XCTAssertLessThan(DrillBatch.maxBytes, ResearchDrop.maxEnvelopeBytes)
    }
}