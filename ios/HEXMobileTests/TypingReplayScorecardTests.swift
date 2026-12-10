import CoreGraphics
import XCTest
@testable import HEX

/// The zero-text replay scorecard: real v1 lines parse, Welford statistics are exact,
/// small key buckets are dropped, layout/width/orientation/hand buckets stay apart, no
/// logged text can reach the JSON, and the output stays small.
final class TypingReplayScorecardTests: XCTestCase {
    private let portrait = "0123456789abcdef"
    private let landscape = "fedcba9876543210"

    private static let letters = "abcdefghijklmnopqrstuvwxyz"
    private static let defaultKeys: [(String, CGRect)] = letters.enumerated().map { index, letter in
        (String(letter), CGRect(x: CGFloat(index) * 14, y: 0, width: 14, height: 44))
    }

    // MARK: - Fixtures

    private func event(
        _ type: String,
        seq: Int,
        session: String = "abc123def456",
        fields: [TypingLogField],
        detail: TypingLogEvent.Detail? = nil
    ) -> String {
        TypingLogEncoder.line(TypingLogEvent(
            type: type,
            wallMS: 1_795_089_600_000 + Int64(seq),
            monoMS: 5_000 + Double(seq),
            session: session,
            seq: seq,
            fields: fields,
            detail: detail
        ))
    }

    private func session(
        seq: Int = 1,
        surface: String = "full",
        adaptive: Bool? = nil,
        active: Bool? = nil,
        hitTest: Bool? = nil,
        smartContext: String? = nil,
        availableMB: Int? = nil,
        extra: [TypingLogField] = []
    ) -> String {
        var settings: [TypingLogField] = []
        if let adaptive { settings.append(TypingLogField("adaptiveTouch", .bool(adaptive))) }
        if let active { settings.append(TypingLogField("adaptiveTouchActive", .bool(active))) }
        if let hitTest { settings.append(TypingLogField("adaptiveTouchHitTest", .bool(hitTest))) }
        if let smartContext { settings.append(TypingLogField("smartContextState", .string(smartContext))) }
        if let availableMB { settings.append(TypingLogField("keyboardAvailMB", .int(availableMB))) }
        return event("session_start", seq: seq, fields: [
            TypingLogField("trigger", .string("appear")),
            TypingLogField("surface", .string(surface)),
            TypingLogField("settings", .object(settings)),
        ] + extra)
    }

    private func layout(
        seq: Int = 1,
        hash: String? = nil,
        width: CGFloat = 375,
        orientation: String = "portrait",
        keys: [(String, CGRect)]? = nil,
        extra: [TypingLogField] = []
    ) -> String {
        let hash = hash ?? portrait
        let keys = keys ?? Self.defaultKeys
        let detail = TypingLogEvent.Detail(key: hash) {
            [TypingLogField("keys", .array(keys.map { id, frame in
                .object([
                    TypingLogField("id", .string(id)),
                    TypingLogField("label", .string(id)),
                    TypingLogField("frame", .rect(frame)),
                ])
            }))]
        }
        return event("layout", seq: seq, fields: [
            TypingLogField("hash", .string(hash)),
            TypingLogField("cause", .string("session")),
            TypingLogField("orientation", .string(orientation)),
            TypingLogField("width", .pt(width)),
        ] + extra, detail: detail)
    }

    private func touch(
        seq: Int = 1,
        x: CGFloat,
        y: CGFloat = 10,
        key: String? = "a",
        layout: String? = nil,
        phase: String = "began",
        under: TypingLogValue? = nil
    ) -> String {
        var fields: [TypingLogField] = [
            TypingLogField("phase", .string(phase)),
            TypingLogField("id", .int(0)),
            TypingLogField("x", .pt(x)),
            TypingLogField("y", .pt(y)),
            TypingLogField("r", .pt(12)),
            TypingLogField("rt", .pt(4)),
            TypingLogField("ts", .ms(1_000)),
            TypingLogField("layout", .text(layout ?? portrait)),
            TypingLogField("key", .text(key)),
        ]
        if let under { fields.append(TypingLogField("under", under)) }
        return event("touch", seq: seq, fields: fields)
    }

    private func edit(_ op: String, seq: Int = 1, _ fields: [TypingLogField]) -> String {
        event("edit", seq: seq, fields: [TypingLogField("op", .string(op))] + fields)
    }

    private func ui(_ action: String, seq: Int = 1, _ fields: [TypingLogField]) -> String {
        event("ui", seq: seq, fields: [TypingLogField("action", .string(action))] + fields)
    }

    // MARK: - Reading

    private func object(_ card: TypingReplayScorecard) throws -> [String: Any] {
        let data = try card.jsonData()
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    private func section(_ root: [String: Any], _ key: String) throws -> [String: Any] {
        try XCTUnwrap(root[key] as? [String: Any], key)
    }

    private func stats(_ root: [String: Any], layout: String, hand: String, key: String) throws -> [Double] {
        let buckets = try XCTUnwrap(root["keys"] as? [[String: Any]])
        let bucket = try XCTUnwrap(
            buckets.first { $0["layout"] as? String == layout && $0["hand"] as? String == hand },
            "bucket \(layout)/\(hand)"
        )
        let stats = try XCTUnwrap(bucket["stats"] as? [String: Any])
        let values = try XCTUnwrap(stats[key] as? [Any], "key \(key)")
        return values.compactMap { ($0 as? NSNumber)?.doubleValue }
    }

    // MARK: - Parsing

    func testRealV1LinesParseAndMalformedLinesAreIgnored() throws {
        let ndjson = [
            session(adaptive: true, active: true, hitTest: false, smartContext: "loaded"),
            layout(),
            touch(x: 7, y: 10),
            touch(x: 7, y: 10, phase: "moved"),
            touch(x: 7, y: 10, phase: "ended"),
            edit("insert", seq: 4, [
                TypingLogField("inserted", .string("word ")),
                TypingLogField("src", .string("key")),
            ]),
            "not json at all",
            #"{"v":2,"type":"touch","phase":"began","key":"a"}"#,
            event("future_type", seq: 9, fields: []),
            "",
        ].joined(separator: "\n")

        let root = try object(TypingReplayScorecard.aggregate(ndjson: ndjson))
        XCTAssertEqual(root["schemaVersion"] as? Int, 1)
        XCTAssertEqual(root["kind"] as? String, "typing_replay_scorecard")
        XCTAssertEqual(root["ignoredLines"] as? Int, 2)

        let counts = try section(root, "counts")
        XCTAssertEqual(counts["sessions"] as? Int, 1)
        XCTAssertEqual(counts["keystrokes"] as? Int, 1, "only a began touch is a keystroke")
        XCTAssertEqual(counts["words"] as? Int, 1)
        XCTAssertEqual(counts["swipes"] as? Int, 0)
        XCTAssertEqual(counts["layouts"] as? Int, 1)

        let adaptive = try section(root, "adaptiveTouch")
        XCTAssertEqual(adaptive["enabledSessions"] as? Int, 1)
        XCTAssertEqual(adaptive["activeSessions"] as? Int, 1)
        XCTAssertEqual(adaptive["hitTestSessions"] as? Int, 0)
    }

    func testDictationBarSessionsAreNotTypingSessions() throws {
        let ndjson = [
            session(seq: 1, surface: "bar", smartContext: "yielded"),
            session(seq: 2, surface: "full", smartContext: "loaded"),
        ].joined(separator: "\n")
        let root = try object(TypingReplayScorecard.aggregate(ndjson: ndjson))
        XCTAssertEqual(try section(root, "counts")["sessions"] as? Int, 1)
        let smart = try section(root, "lm")["smartContextState"] as? [String: Int]
        XCTAssertEqual(smart, ["loaded": 1])
    }

    func testStreamingFileMatchesInMemoryAggregation() throws {
        var lines = [session(adaptive: true, smartContext: "loaded"), layout()]
        for index in 0..<200 {
            lines.append(touch(seq: index + 2, x: CGFloat(index % 20) + 40, key: "a"))
        }
        let ndjson = lines.joined(separator: "\n")
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("typing-scorecard-\(UUID().uuidString).ndjson")
        try Data(ndjson.utf8).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }

        let streamed = try TypingReplayScorecard.aggregate(contentsOf: url)
        let inMemory = TypingReplayScorecard.aggregate(ndjson: ndjson)
        XCTAssertEqual(try streamed.jsonString(), try inMemory.jsonString())
        XCTAssertEqual(try object(streamed)["droppedKeys"] as? Int, 0)
    }

    // MARK: - Welford

    func testWelfordMeanVarianceAndCovarianceMatchAnalyticalValues() throws {
        let keys = [("a", CGRect(x: 0, y: 0, width: 20, height: 40))]
        var lines = [layout(keys: keys)]
        let points: [(CGFloat, CGFloat)] = [(1, 2), (3, 4), (5, 6), (7, 8), (9, 10)]
        for (index, point) in points.enumerated() {
            lines.append(touch(seq: index + 2, x: point.0, y: point.1, key: "a"))
        }

        let root = try object(TypingReplayScorecard.aggregate(ndjson: lines.joined(separator: "\n")))
        let values = try stats(root, layout: portrait, hand: "left", key: "a")
        XCTAssertEqual(values.count, 6, "n, meanDx, meanDy, varDx, varDy, covXy")
        XCTAssertEqual(values[0], 5, accuracy: 0)
        XCTAssertEqual(values[1], -5, accuracy: 0.0001, "mean x 5 minus the key centre's 10")
        XCTAssertEqual(values[2], -14, accuracy: 0.0001, "mean y 6 minus the key centre's 20")
        XCTAssertEqual(values[3], 10, accuracy: 0.0001, "sample variance of 1,3,5,7,9")
        XCTAssertEqual(values[4], 10, accuracy: 0.0001, "sample variance of 2,4,6,8,10")
        XCTAssertEqual(values[5], 10, accuracy: 0.0001, "sample covariance of the same points")

        XCTAssertEqual(root["keyStats"] as? [String], ["n", "meanDx", "meanDy", "varDx", "varDy", "covXy"])
    }

    func testRoundedNumbersHaveNoBinaryTail() throws {
        var lines = [layout()]
        lines.append(edit("autocorrect", seq: 2, [
            TypingLogField("inserted", .string("from ")),
            TypingLogField("lm_state", .string("hit")),
            TypingLogField("lm_ms", .number(1.83, places: 2)),
            TypingLogField("lm_delta", .number(0.42, places: 2)),
        ]))
        for index in 0..<5 {
            lines.append(touch(seq: 10 + index, x: CGFloat(index) + 8, y: CGFloat(index) + 18, key: "a"))
        }

        let json = try TypingReplayScorecard
            .aggregate(ndjson: lines.joined(separator: "\n"))
            .jsonString()
        XCTAssertTrue(json.contains(#""mean":1.83"#), json)
        XCTAssertTrue(json.contains(#""p50":0.42"#), json)
        XCTAssertFalse(json.contains("1.8300000000000001"), json)
        XCTAssertFalse(json.contains("0.41999999999999998"), json)
    }

    // MARK: - Privacy floor

    func testKeysUnderFiveSamplesAreDroppedAndFiveAreKept() throws {
        var lines = [layout()]
        for index in 0..<4 {
            lines.append(touch(seq: index + 2, x: 20 + CGFloat(index), key: "a"))
        }
        for index in 0..<5 {
            lines.append(touch(seq: index + 10, x: 34 + CGFloat(index), key: "b"))
        }

        let root = try object(TypingReplayScorecard.aggregate(ndjson: lines.joined(separator: "\n")))
        let buckets = try XCTUnwrap(root["keys"] as? [[String: Any]])
        let statsDictionary = try XCTUnwrap(buckets.first?["stats"] as? [String: Any])
        XCTAssertNil(statsDictionary["a"], "4 samples must never be emitted")
        XCTAssertNotNil(statsDictionary["b"], "5 samples are the floor")
        XCTAssertEqual(root["droppedKeys"] as? Int, 1)
    }

    func testBelowFloorBucketKeepsNoKeyEvenWithManyUnresolvedTouches() throws {
        var lines = [layout()]
        for index in 0..<4 {
            lines.append(touch(seq: index + 2, x: 20 + CGFloat(index), key: "a"))
        }
        lines.append(event("touch", seq: 20, fields: [
            TypingLogField("phase", .string("began")),
            TypingLogField("x", .pt(20)),
            TypingLogField("y", .pt(10)),
            TypingLogField("key", .string("a")),
            TypingLogField("layout", .string("not-a-hash")),
        ]))

        let root = try object(TypingReplayScorecard.aggregate(ndjson: lines.joined(separator: "\n")))
        XCTAssertEqual((root["keys"] as? [Any])?.count, 0)
        XCTAssertEqual(root["unresolvedTouches"] as? Int, 1)
    }

    // MARK: - Buckets

    func testLayoutWidthOrientationAndHandBucketsStaySeparated() throws {
        let keys = [("a", CGRect(x: 0, y: 0, width: 20, height: 40))]
        var lines = [
            layout(seq: 1, hash: portrait, width: 375, orientation: "portrait", keys: keys),
            layout(seq: 2, hash: landscape, width: 390, orientation: "landscape", keys: keys),
        ]
        for index in 0..<5 {
            lines.append(touch(seq: 10 + index, x: 100 + CGFloat(index), key: "a", layout: portrait))
            lines.append(touch(seq: 20 + index, x: 300 + CGFloat(index), key: "a", layout: portrait))
            lines.append(touch(seq: 30 + index, x: 100 + CGFloat(index), key: "a", layout: landscape))
        }

        let root = try object(TypingReplayScorecard.aggregate(ndjson: lines.joined(separator: "\n")))
        let buckets = try XCTUnwrap(root["keys"] as? [[String: Any]])
        XCTAssertEqual(buckets.count, 3)
        XCTAssertEqual(Set(buckets.compactMap { $0["hand"] as? String }), ["left", "right"])
        XCTAssertEqual(buckets.filter { $0["width"] as? Int == 390 }.count, 1)
        XCTAssertEqual(buckets.first { $0["width"] as? Int == 390 }?["orientation"] as? String, "landscape")

        let left = try stats(root, layout: portrait, hand: "left", key: "a")
        let right = try stats(root, layout: portrait, hand: "right", key: "a")
        let turned = try stats(root, layout: landscape, hand: "left", key: "a")
        XCTAssertEqual(left[1], 92, accuracy: 0.0001, "mean x 102 against the centre 10")
        XCTAssertEqual(right[1], 292, accuracy: 0.0001)
        XCTAssertEqual(turned[1], 92, accuracy: 0.0001, "the other layout's samples never leak in")
    }

    // MARK: - Privacy

    func testSentinelProseNeverAppearsInTheSerializedOutput() throws {
        let secret = "PurpleOtter SENTINEL 4821 zq"
        let ndjson = [
            session(
                smartContext: secret,
                extra: [
                    TypingLogField("note", .string(secret)),
                    TypingLogField("device", .string(secret)),
                    TypingLogField("locale", .string(secret)),
                ]
            ),
            layout(keys: [(secret, CGRect(x: 0, y: 0, width: 20, height: 40))],
                   extra: [TypingLogField("host", .string(secret))]),
            touch(x: 10, y: 10, key: secret),
            touch(x: 10, y: 10, key: "a", layout: secret),
            edit("autocorrect", seq: 3, [
                TypingLogField("from", .string(secret)),
                TypingLogField("to", .string(secret)),
                TypingLogField("deleted", .string(secret)),
                TypingLogField("inserted", .string(secret + " ")),
                TypingLogField("lm_state", .string(secret)),
                TypingLogField("unknown", .string(secret)),
            ]),
            edit("autocorrect_undo", seq: 4, [TypingLogField("src", .string(secret))]),
            ui("swipe_end", seq: 5, [TypingLogField("chosenRank", .string(secret))]),
        ].joined(separator: "\n")

        let json = try TypingReplayScorecard.aggregate(ndjson: ndjson).jsonString()
        XCTAssertFalse(json.contains("PurpleOtter"), json)
        XCTAssertFalse(json.contains("SENTINEL"), json)
        XCTAssertFalse(json.contains("4821"), json)
        XCTAssertFalse(json.contains(secret), json)
        XCTAssertTrue(json.contains(#""other""#), "unknown states map onto a fixed enum")
        XCTAssertNotNil(try JSONSerialization.jsonObject(with: Data(json.utf8)))
    }

    // MARK: - Aggregate buckets

    func testAutocorrectLMAdaptiveAndSwipeBuckets() throws {
        var lines = [
            session(seq: 1, adaptive: true, active: true, hitTest: true, smartContext: "loaded", availableMB: 400),
            session(seq: 2, adaptive: true, active: false, hitTest: true, smartContext: "unloaded", availableMB: 600),
            session(seq: 3, adaptive: false, active: false, hitTest: false, smartContext: "loaded"),
            session(seq: 4, surface: "bar", adaptive: true, smartContext: "yielded"),
            layout(seq: 5),
        ]

        for index in 0..<10 {
            lines.append(edit("autocorrect", seq: 100 + index, [
                TypingLogField("from", .string("form")),
                TypingLogField("to", .string("from")),
                TypingLogField("deleted", .string("form")),
                TypingLogField("inserted", .string("from ")),
                TypingLogField("editDist", .int(index % 5)),
                TypingLogField("keyDist", .int(index % 6)),
                TypingLogField("lm_state", .string(index.isMultiple(of: 2) ? "hit" : "off")),
                TypingLogField("lm_ms", .number(Double(index + 1), places: 2)),
                TypingLogField("lm_delta", .number(Double(index) * 0.5, places: 2)),
                TypingLogField("lm_changed_pick", .bool(index < 3)),
            ]))
        }
        for index in 0..<2 {
            lines.append(edit("autocorrect", seq: 200 + index, [
                TypingLogField("from", .string("a")),
                TypingLogField("to", .string("b")),
                TypingLogField("inserted", .string("b ")),
                TypingLogField("src", .string("context_model")),
                TypingLogField("lm_state", .string("multi_token")),
            ]))
        }
        lines.append(edit("autocorrect", seq: 210, [
            TypingLogField("from", .string("omw")),
            TypingLogField("to", .string("on my way")),
            TypingLogField("inserted", .string("on my way ")),
            TypingLogField("textReplacement", .bool(true)),
        ]))

        lines.append(edit("autocorrect_undo", seq: 300, [TypingLogField("src", .string("strip"))]))
        lines.append(edit("autocorrect_undo", seq: 301, [TypingLogField("src", .string("strip"))]))
        lines.append(edit("autocorrect_undo", seq: 302, [
            TypingLogField("src", .string("backspace_retroactive")),
        ]))
        lines.append(edit("autocorrect_undo", seq: 303, [
            TypingLogField("revertedVia", .string("retype")),
        ]))
        lines.append(edit("autocorrect_undo", seq: 304, [TypingLogField("src", .string("something"))]))

        let ranks: [Any] = [1, 1, 1, 2, 2, 3, 4, "miss", "miss", 7]
        for (index, rank) in ranks.enumerated() {
            lines.append(ui("swipe_end", seq: 400 + index, [TypingLogField("chosenRank", .numberValue(rank))]))
        }
        for index in 0..<5 {
            lines.append(edit("insert", seq: 500 + index, [
                TypingLogField("inserted", .string("word")),
                TypingLogField("src", .string("swipe")),
                TypingLogField("decode_us", .int((index + 1) * 100)),
            ]))
        }

        let root = try object(TypingReplayScorecard.aggregate(ndjson: lines.joined(separator: "\n")))

        let counts = try section(root, "counts")
        XCTAssertEqual(counts["sessions"] as? Int, 3)
        XCTAssertEqual(counts["words"] as? Int, 13)
        XCTAssertEqual(counts["swipes"] as? Int, 10)
        XCTAssertEqual(counts["layouts"] as? Int, 1)

        let autocorrect = try section(root, "autocorrect")
        XCTAssertEqual(autocorrect["triggered"] as? Int, 10)
        XCTAssertEqual(autocorrect["textReplacement"] as? Int, 1)
        XCTAssertEqual(autocorrect["editDist"] as? [String: Int], ["0": 2, "1": 2, "2": 2, "3": 2, "4plus": 2])
        XCTAssertEqual(autocorrect["keyDist"] as? [String: Int], ["0": 2, "1": 2, "2": 2, "3": 2, "4plus": 2])
        XCTAssertEqual(autocorrect["undone"] as? [String: Int], ["strip": 2, "backspace": 1, "retype": 1, "other": 1])
        XCTAssertEqual(try section(autocorrect, "retroactiveT1")["accepted"] as? Int, 2)
        XCTAssertEqual(try section(autocorrect, "retroactiveT1")["undone"] as? Int, 1)

        let lm = try section(root, "lm")
        XCTAssertEqual(lm["state"] as? [String: Int], ["hit": 5, "off": 5, "multi_token": 2])
        XCTAssertEqual(lm["smartContextState"] as? [String: Int], ["loaded": 2, "unloaded": 1])
        XCTAssertEqual(lm["changedPick"] as? Int, 3)
        let prefetch = try section(lm, "prefetchMS")
        XCTAssertEqual(prefetch["n"] as? Int, 10)
        XCTAssertEqual(prefetch["mean"] as? Double, 5.5)
        XCTAssertEqual(prefetch["p50"] as? Double, 5)
        XCTAssertEqual(prefetch["p95"] as? Double, 10)
        let delta = try section(lm, "deltaLogProb")
        XCTAssertEqual(delta["n"] as? Int, 10)
        XCTAssertEqual(delta["mean"] as? Double, 2.25)
        XCTAssertEqual(delta["p50"] as? Double, 2)
        XCTAssertEqual(delta["p95"] as? Double, 4.5)

        let adaptive = try section(root, "adaptiveTouch")
        XCTAssertEqual(adaptive["enabledSessions"] as? Int, 2)
        XCTAssertEqual(adaptive["activeSessions"] as? Int, 1)
        XCTAssertEqual(adaptive["hitTestSessions"] as? Int, 2)

        let swipe = try section(root, "swipe")
        XCTAssertEqual(swipe["chosenRank"] as? [String: Int], ["1": 3, "2": 2, "3": 1, "4": 1, "miss": 2, "other": 1])
        let decode = try section(swipe, "decodeUs")
        XCTAssertEqual(decode["n"] as? Int, 5)
        XCTAssertEqual(decode["p50"] as? Double, 300)
        XCTAssertEqual(decode["p95"] as? Double, 500)

        let memory = try section(try section(root, "memory"), "availMB")
        XCTAssertEqual(memory["n"] as? Int, 2)
        XCTAssertEqual(memory["mean"] as? Double, 500)
        XCTAssertEqual(memory["p50"] as? Double, 400)
        XCTAssertEqual(memory["p95"] as? Double, 600)
    }

    func testOlderSwipeRowsFallBackToMilliseconds() throws {
        let ndjson = [
            layout(),
            ui("swipe_end", seq: 2, [
                TypingLogField("chosenRank", .int(1)),
                TypingLogField("ms", .ms(1.5)),
            ]),
            ui("swipe_end", seq: 3, [
                TypingLogField("chosenRank", .int(1)),
                TypingLogField("ms", .ms(2.5)),
            ]),
        ].joined(separator: "\n")
        let root = try object(TypingReplayScorecard.aggregate(ndjson: ndjson))
        let decode = try section(try section(root, "swipe"), "decodeUs")
        XCTAssertEqual(decode["n"] as? Int, 2)
        XCTAssertEqual(decode["p50"] as? Double, 1500)
        XCTAssertEqual(decode["p95"] as? Double, 2500)
    }

    // MARK: - Size

    func testMultiThousandEventFixtureStaysCompact() throws {
        var lines = [
            session(seq: 1, adaptive: true, active: true, smartContext: "loaded", availableMB: 512),
            layout(seq: 2),
        ]
        let frames = Dictionary(uniqueKeysWithValues: Self.defaultKeys)
        var seq = 10
        for index in 0..<3_000 {
            let key = String(Self.letters[Self.letters.index(Self.letters.startIndex, offsetBy: index % 26)])
            let frame = frames[key]!
            let jitter = CGFloat((index % 7) - 3) * 0.35
            lines.append(touch(seq: seq, x: frame.midX + jitter, y: frame.midY + jitter, key: key))
            seq += 1
        }
        for index in 0..<200 {
            lines.append(edit("autocorrect", seq: seq, [
                TypingLogField("from", .string("form")),
                TypingLogField("to", .string("from")),
                TypingLogField("inserted", .string("from ")),
                TypingLogField("editDist", .int(1)),
                TypingLogField("keyDist", .int(1)),
                TypingLogField("lm_state", .string("hit")),
                TypingLogField("lm_ms", .number(1.25, places: 2)),
                TypingLogField("lm_delta", .number(0.5, places: 2)),
            ]))
            seq += 1
        }

        let card = TypingReplayScorecard.aggregate(ndjson: lines.joined(separator: "\n"))
        let data = try card.jsonData()
        XCTAssertGreaterThan(data.count, 1_500, "the fixture has real per-key statistics")
        XCTAssertLessThan(data.count, 5_500, "scorecards stay 2-5 KB, not a log dump")

        let root = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let buckets = try XCTUnwrap(root["keys"] as? [[String: Any]])
        XCTAssertEqual(buckets.count, 2, "one layout, one hand per side")
        for bucket in buckets {
            let stats = try XCTUnwrap(bucket["stats"] as? [String: Any])
            XCTAssertEqual(stats.count, 13, "each side keeps its 13 letters")
        }
    }
}

private extension TypingLogValue {
    /// Rank values are mixed (1...4 or "miss"), as the swipe row logs them.
    static func numberValue(_ value: Any) -> TypingLogValue {
        if let int = value as? Int { return .int(int) }
        return .string(String(describing: value))
    }
}
