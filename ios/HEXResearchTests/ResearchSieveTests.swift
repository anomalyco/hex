import XCTest
@testable import HEXResearch

final class ResearchSieveTests: XCTestCase {
    private let sensitive = ["pAssword-FAKE-9z!", "482193", "the tumor shrank after chemo", "lithium dose 900 mg",
                             "a0fe7f75-4f96-482b-92d7-70b1bcba2345"]
    private var fixture: String {
        """
        {"type":"session_start","session":"private-session","mt":900,"t":900,"document":"a0fe7f75-4f96-482b-92d7-70b1bcba2345"}
        {"type":"layout","session":"old-session","mt":950,"t":950,"hash":"raw-layout","language":"en","keys":[{"id":"b","frame":[40,0,40,50]},{"id":"a","frame":[0,0,40,50]}]}
        {"type":"context","session":"private-session","mt":999,"t":999,"before":"pAssword-FAKE-9z! 482193 the tumor shrank after chemo","after":"lithium dose 900 mg"}
        {"type":"touch","session":"private-session","mt":1000,"t":1000,"ts":1000,"id":1,"phase":"began","x":21.4,"y":24.6,"r":4,"key":"a","under":"b","layout":"raw-layout"}
        {"type":"touch","session":"private-session","mt":1010,"t":1010,"ts":1010,"id":1,"phase":"moved","x":41,"y":25,"key":"b","layout":"raw-layout"}
        {"type":"touch","session":"private-session","mt":1020,"t":1020,"ts":1020,"id":1,"phase":"ended","x":60,"y":25,"key":"b","layout":"raw-layout"}
        {"type":"ui","session":"private-session","mt":1021,"t":1021,"action":"swipe_end","points":3,"ms":1.234,"chosenRank":1,"topScore":-2.4,"margin":1.7,"partnerLanguage":"es","readings":["pAssword-FAKE-9z!","482193","the tumor shrank after chemo"]}
        {"type":"edit","session":"private-session","mt":1022,"t":1022,"op":"autocorrect","from":"pAssword-FAKE-9z!","to":"lithium dose 900 mg","editDist":2,"keyDist":1,"fromInDict":false,"toInDict":true,"decode_us":765}
        {"type":"edit","session":"private-session","mt":1023,"t":1023,"op":"autocorrect_undo","deleted":"lithium dose 900 mg","inserted":"pAssword-FAKE-9z!"}
        {"type":"ui","session":"private-session","mt":1024,"t":1024,"action":"language_swipe"}
        {"type":"ui","session":"private-session","mt":1025,"t":1025,"action":"keyboard_language","language":"es"}
        {"type":"dictation","session":"private-session","mt":1026,"t":1026,"text":"482193","raw":"the tumor shrank after chemo"}
        """
    }

    func testSensitiveFileIsStructurallyProjected() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".ndjson")
        defer { try? FileManager.default.removeItem(at: url) }
        try Data(fixture.utf8).write(to: url)
        let payload = try ResearchSieve.convert(Data(contentsOf: url))
        let data = try payload.json()
        let json = String(decoding: data, as: UTF8.self)
        for secret in sensitive + ["private-session", "old-session", "raw-layout", "context", "document", "dictation", "readings"] {
            XCTAssertFalse(json.contains(secret), secret)
        }
        XCTAssertEqual(payload.mode, .realDropFeatures)
        XCTAssertEqual(payload.layouts.count, 1)
        XCTAssertEqual(payload.layouts[0].layoutHash, "eeb7d9877e1d10e4")
        XCTAssertEqual(payload.layouts[0].keys.map(\.id), [97, 98])
        XCTAssertEqual(payload.events[0].touches[0].x, 21)
        XCTAssertEqual(payload.events[0].touches[0].y, 25)
        XCTAssertEqual(payload.events[0].touches.map(\.tRelMs), [0, 10, 20])
        XCTAssertEqual(payload.events[0].touches[0].underKeyId, 98)
        XCTAssertEqual(payload.events[0].swipe?.decodeUs, 1234)
        XCTAssertEqual(payload.events[0].swipe?.topScore, -2)
        XCTAssertEqual(payload.events[0].swipe?.margin, 2)
        XCTAssertEqual(payload.events[0].autocorrect?.undone, true)
        XCTAssertEqual(payload.events[0].autocorrect?.revertedVia, .stripRevert)
        XCTAssertEqual(payload.language.partner, .es)
        XCTAssertEqual(payload.language.switches.first?.via, .spaceSwipe)
        XCTAssertEqual(payload.language.switches.first?.atRelMs, 25)
        // A typed decode round trip also catches accidental non-Codable projection fields.
        _ = try JSONDecoder().decode(KeyboardTouchPayload.self, from: data)
    }

    func testSwiftProjectionMatchesCrucibleBridgeGolden() throws {
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "crucible-features", withExtension: "json"))
        let expected = try JSONSerialization.jsonObject(with: Data(contentsOf: url)) as! NSDictionary
        let actual = try JSONSerialization.jsonObject(with: ResearchSieve.convert(Data(fixture.utf8)).json()) as! NSDictionary
        XCTAssertEqual(actual, expected)
    }

    func testEveryOutputStringIsAnEnumOrHash() throws {
        let json = try JSONSerialization.jsonObject(with: ResearchSieve.convert(Data(fixture.utf8)).json())
        let enums: Set<String> = ["keyboard.touch", "real_drop_features", "ios", "touch", "phone", "en", "es",
                                  "began", "moved", "ended", "swipe", "space_swipe", "strip_revert"]
        func visit(_ node: Any) {
            if let text = node as? String {
                XCTAssertTrue(enums.contains(text) || text.range(of: "^[0-9a-f]{16}$", options: .regularExpression) != nil, text)
            } else if let dict = node as? [String: Any] { dict.values.forEach(visit) }
            else if let array = node as? [Any] { array.forEach(visit) }
        }
        visit(json)
    }

    func testMaliciousLanguageAndKeyNamesNeverEscape() throws {
        let text = fixture.replacingOccurrences(of: "\"language\":\"es\"", with: "\"language\":\"the tumor shrank after chemo\"")
            .replacingOccurrences(of: "\"partnerLanguage\":\"es\"", with: "\"partnerLanguage\":\"pAssword-FAKE-9z!\"")
            .replacingOccurrences(of: "\"key\":\"a\"", with: "\"key\":\"482193\"")
        let payload = try ResearchSieve.convert(Data(text.utf8))
        XCTAssertEqual(payload.events[0].touches[0].resolvedKeyId, 255)
        XCTAssertEqual(payload.language.partner, .other)
        XCTAssertEqual(payload.language.switches[0].to, .other)
    }

    func testContractKeyIDsAndRounding() throws {
        XCTAssertEqual(ResearchGeometry.keyID("a"), 97)
        XCTAssertEqual(ResearchGeometry.keyID("space"), 242)
        XCTAssertEqual(ResearchGeometry.keyID("á"), 128)
        XCTAssertEqual(ResearchGeometry.keyID("ß"), 157)
        XCTAssertEqual(ResearchGeometry.keyID(nil), 255)
        XCTAssertEqual(ResearchGeometry.keyID("password"), 255)
        XCTAssertEqual(try ResearchSieve.coordinate(-1.5), -1)
        XCTAssertThrowsError(try ResearchSieve.coordinate(32768))
        XCTAssertThrowsError(try ResearchSieve.count(-1))
    }

    func testExplicitOutsideKeyIsNotMissingHitTestEvidence() throws {
        let text = fixture.replacingOccurrences(of: "\"under\":\"b\"", with: "\"under\":null")
        let touches = try ResearchSieve.convert(Data(text.utf8)).events[0].touches
        XCTAssertEqual(touches[0].underKeyId, 255)
        XCTAssertNil(touches[1].underKeyId)
    }

    func testDuplicateLayoutDefinitionAndMissingGeometryFailClosed() {
        let conflict = fixture + "\n" + """
        {"type":"layout","hash":"raw-layout","keys":[{"id":"a","frame":[10,0,40,50]}]}
        """
        XCTAssertThrowsError(try ResearchSieve.convert(Data(conflict.utf8)))
        XCTAssertThrowsError(try ResearchSieve.convert(Data(fixture.replacingOccurrences(of: "\"layout\":\"raw-layout\"", with: "\"layout\":\"missing\"").utf8)))
        XCTAssertThrowsError(try ResearchSieve.convert(Data(fixture.replacingOccurrences(of: "\"id\":\"b\"", with: "\"id\":\"a\"").utf8)))
    }

    func testUnrelatedDayLayoutsDoNotBlockSelectedSession() throws {
        let text = fixture + "\n" + """
        {"type":"layout","hash":"unused-emoji-layout","keys":[{"id":"🦊","frame":[0,0,40,50]}]}
        """
        XCTAssertEqual(try ResearchSieve.convert(Data(text.utf8)).layouts.count, 1)
    }

    func testIncompleteAndBackwardsTouchesFailClosed() {
        let incomplete = fixture.replacingOccurrences(of: "\"phase\":\"ended\"", with: "\"phase\":\"moved\"")
        XCTAssertThrowsError(try ResearchSieve.convert(Data(incomplete.utf8)))
        let backwards = fixture.replacingOccurrences(of: "\"ts\":1020", with: "\"ts\":1005")
        XCTAssertThrowsError(try ResearchSieve.convert(Data(backwards.utf8)))
    }

    private func touch(_ id: Int, _ phase: String, _ time: Int) -> String {
        """
        {"type":"touch","session":"private-session","mt":\(time),"t":\(time),"ts":\(time),"id":\(id),"phase":"\(phase)","x":20,"y":25,"key":"a","layout":"raw-layout"}
        """
    }

    func testWindowIgnoresFingerThatBeganBeforeStart() throws {
        var rows = try ResearchSieve.rows(Data(fixture.utf8))
        rows += try ResearchSieve.rows(Data([
            touch(2, "began", 980), touch(2, "moved", 1005),
            touch(2, "ended", 1015), touch(3, "cancelled", 1016),
        ].joined(separator: "\n").utf8))
        rows.sort { ($0.t ?? 0) < ($1.t ?? 0) }
        let payload = try ResearchSieve.convert(rows, options: .init(startMS: 999, endMS: 1030))
        XCTAssertEqual(payload.events.count, 1)
        XCTAssertEqual(payload.events[0].touches.map(\.tRelMs), [0, 10, 20])
        XCTAssertEqual(payload.events[0].swipe?.chosenRank, .hit(1))
        // Outside windowed exports, orphaned samples still fail closed.
        XCTAssertThrowsError(try ResearchSieve.convert(rows))
    }

    func testWindowDropsRestingFingerAtEndButKeepsCompletedGesture() throws {
        var rows = try ResearchSieve.rows(Data(fixture.utf8))
        rows += try ResearchSieve.rows(Data([
            touch(2, "began", 1001), touch(2, "moved", 1015), touch(2, "ended", 1040),
        ].joined(separator: "\n").utf8))
        rows.sort { ($0.t ?? 0) < ($1.t ?? 0) }
        let payload = try ResearchSieve.convert(rows, options: .init(startMS: 999, endMS: 1030))
        XCTAssertEqual(payload.events.count, 1)
        XCTAssertEqual(payload.events[0].touches.map(\.phase), [.began, .moved, .ended])
        XCTAssertEqual(payload.events[0].swipe?.chosenRank, .hit(1))
        XCTAssertThrowsError(try ResearchSieve.convert(rows, options: .init(endMS: 1015)))
        XCTAssertThrowsError(try ResearchSieve.convert(rows.filter { ($0.t ?? 0) <= 1030 }))
    }

    func testParsedRowsAndDataProduceIdenticalPayloads() throws {
        let data = Data(fixture.utf8)
        let rows = try ResearchSieve.rows(data)
        XCTAssertEqual(try ResearchSieve.convert(data).json(), try ResearchSieve.convert(rows).json())
        let vocabulary = try PromptDrill.Vocabulary(words: ["alpha"])
        let attempts = [PromptDrill.Attempt(targetIdx: 1, committedIdx: 0, startMS: 999, endMS: 1030)]
        XCTAssertEqual(
            try PromptDrill.encode(data, attempts: attempts, vocabulary: vocabulary).json(),
            try PromptDrill.encode(rows, attempts: attempts, vocabulary: vocabulary).json()
        )
    }

    func testMultipleSessionsRequireSelectionAndRelativeOriginResets() throws {
        let text = fixture + "\n" + fixture.replacingOccurrences(of: "private-session", with: "second-session")
        XCTAssertThrowsError(try ResearchSieve.convert(Data(text.utf8)))
        let payload = try ResearchSieve.convert(Data(text.utf8), options: .init(session: "second-session"))
        XCTAssertEqual(payload.events.count, 1)
        XCTAssertEqual(payload.events[0].touches[0].tRelMs, 0)
    }

    func testLegacyMissingEvidenceIsNotInvented() throws {
        let text = fixture.replacingOccurrences(of: "\"chosenRank\":1,", with: "")
            .replacingOccurrences(of: "\"fromInDict\":false,", with: "")
        let event = try ResearchSieve.convert(Data(text.utf8)).events[0]
        XCTAssertEqual(event.interaction, .swipe)
        XCTAssertNil(event.swipe)
        XCTAssertNil(event.autocorrect)
    }

    func testMalformedInputDoesNotEchoSecretInErrors() {
        do { _ = try ResearchSieve.convert(Data("{\"type\":\"pAssword-FAKE-9z!".utf8)); XCTFail() }
        catch { XCTAssertFalse(error.localizedDescription.contains("pAssword")) }
    }

    func testBoundsAreRejected() {
        XCTAssertThrowsError(try ResearchSieve.convert(Data(fixture.replacingOccurrences(of: "\"x\":21.4", with: "\"x\":99999").utf8)))
        XCTAssertThrowsError(try ResearchSieve.convert(Data(fixture.replacingOccurrences(of: "\"decode_us\":765", with: "\"decode_us\":-1").utf8)))
        XCTAssertThrowsError(try ResearchSieve.convert(Data(fixture.utf8), options: .init(device: .init(hz: 501))))
    }

    func testVocabHashMatchesCrucibleAndSplitsAreDisjoint() throws {
        XCTAssertEqual(try PromptDrill.Vocabulary(words: ["beta", "alpha", "alpha"]).sha256,
                       "7c93b3993c49b4df563a1421dc9d9cba71b0f2ed5a6321532ac7c70aaa325ac6")
        let vocabulary = try PromptDrill.vocabulary()
        let train = Set(PromptDrill.packs.flatMap { $0.words(.train) })
        let holdout = Set(PromptDrill.packs.flatMap { $0.words(.holdout) })
        XCTAssertTrue(train.isDisjoint(with: holdout), "Split membership belongs to prompt packs, not index tables")
        XCTAssertEqual(Set(vocabulary.words), train.union(holdout).union([""]))
        XCTAssertEqual(vocabulary.index("pAssword-FAKE-9z!"), 0)
        for split in PromptDrill.Split.allCases {
            for word in PromptDrill.packs.flatMap({ $0.words(split) }) {
                XCTAssertGreaterThan(vocabulary.index(word), 0)
            }
        }
    }

    func testEveryPromptWordIsInTheCommittedVocabulary() throws {
        let url = try XCTUnwrap(Bundle.main.url(forResource: "vocabulary", withExtension: "json"))
        let bytes = try Data(contentsOf: url)
        // vocabulary.json is exactly the encoder's table for the packs' words: byte for byte.
        let expected = try PromptDrill.Vocabulary(words: Array(PromptDrill.allWords))
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        XCTAssertEqual(bytes, try encoder.encode(expected.words) + Data([10]))
        XCTAssertEqual(ResearchGeometry.sha256(bytes), expected.sha256)
        XCTAssertEqual(try PromptDrill.vocabulary().sha256, expected.sha256)
        XCTAssertEqual(Set(expected.words.dropFirst()), PromptDrill.allWords)

        var oov: [String] = []
        for pack in PromptDrill.packs {
            for split in PromptDrill.Split.allCases {
                for word in pack.words(split) where expected.index(word) == 0 { oov.append("\(pack.id)/\(split): \(word)") }
            }
            // Within each pack too, not only across them.
            XCTAssertTrue(Set(pack.words(.train)).isDisjoint(with: pack.words(.holdout)), pack.id)
            XCTAssertEqual(Set(pack.train).count, pack.train.count, "\(pack.id) repeats a train prompt")
            XCTAssertEqual(Set(pack.holdout).count, pack.holdout.count, "\(pack.id) repeats a holdout prompt")
        }
        XCTAssertEqual(oov, [], "Every target has an index; none is ever unknown.")
    }

    func testPromptBankIsBigEnoughToKeepGoing() {
        let sentences = PromptDrill.packs[0]
        XCTAssertEqual(sentences.id, "sentences")
        XCTAssertGreaterThanOrEqual(sentences.train.count, 36)
        XCTAssertGreaterThanOrEqual(sentences.holdout.count, 12)
        for sentence in sentences.train + sentences.holdout {
            let words = sentence.split(separator: " ", omittingEmptySubsequences: false)
            XCTAssertTrue((6...10).contains(words.count), sentence)
            // Space alone moves on: lowercase letters and single spaces, no punctuation.
            XCTAssertNotNil(sentence.range(of: "^[a-z]+( [a-z]+)*$", options: .regularExpression), sentence)
        }
        for pack in PromptDrill.packs.dropFirst() {
            XCTAssertFalse(pack.sentences)
            XCTAssertGreaterThanOrEqual(pack.train.count, 30, pack.id)
            XCTAssertGreaterThanOrEqual(pack.holdout.count, 14, pack.id)
            XCTAssertTrue(pack.prompts(.train).allSatisfy { !$0.contains(" ") }, pack.id)
        }
    }

    func testCommittedVocabularyResourcesMatchEncoder() throws {
        let url = try XCTUnwrap(Bundle.main.url(forResource: "vocabulary", withExtension: "json"))
        let bytes = try Data(contentsOf: url)
        let vocabulary = try PromptDrill.vocabulary()
        XCTAssertEqual(try JSONDecoder().decode([String].self, from: bytes), vocabulary.words)
        XCTAssertEqual(ResearchGeometry.sha256(bytes), vocabulary.sha256)
        // The same committed index table labels both splits.
        for split in PromptDrill.Split.allCases {
            let word = PromptDrill.packs[0].words(split)[0]
            let payload = try PromptDrill.encode(Data(fixture.utf8), attempts: [
                .init(targetIdx: vocabulary.index(word), committedIdx: 0, startMS: 999, endMS: 1030)
            ], vocabulary: vocabulary)
            XCTAssertEqual(payload.events[0].vocabRef?.vocabSha256, vocabulary.sha256)
            XCTAssertEqual(ResearchSummary(payload, vocabulary: vocabulary).words, 1)
        }
    }

    func testVocabularyUsesJavaScriptUTF16Order() throws {
        let vocabulary = try PromptDrill.Vocabulary(words: ["\u{E000}", "\u{10000}"])
        XCTAssertEqual(vocabulary.words, ["", "\u{10000}", "\u{E000}"])
    }

    func testResearchLogsCannotReadProductionDirectory() {
        XCTAssertEqual(TypingLogStore.folderName, "ResearchTypingLogs")
        if let directory = TypingLogStore.defaultDirectory {
            XCTAssertEqual(directory.lastPathComponent, "ResearchTypingLogs")
        }
    }

    func testPromptDrillOnlyEmitsVocabularyIndicesAndMeasuredRank() throws {
        let vocabulary = try PromptDrill.Vocabulary(words: ["alpha", "beta"])
        let text = fixture.replacingOccurrences(of: "\"pAssword-FAKE-9z!\",\"482193\",\"the tumor shrank after chemo\"", with: "\"alpha\",\"beta\",\"482193\"")
        let payload = try PromptDrill.encode(Data(text.utf8), attempts: [
            .init(targetIdx: 2, committedIdx: 1, startMS: 999, endMS: 1030)
        ], vocabulary: vocabulary)
        XCTAssertEqual(payload.mode, .promptDrill)
        XCTAssertEqual(payload.events[0].vocabRef?.top4Idx, [1, 2, 0])
        XCTAssertEqual(payload.events[0].swipe?.chosenRank, .hit(2))
        let json = String(decoding: try payload.json(), as: UTF8.self)
        for word in sensitive + ["alpha", "beta"] { XCTAssertFalse(json.contains(word)) }
    }

    func testPromptAttemptsKeepMonotonicGapsAndLanguageTransitions() throws {
        let later = try fixture.split(separator: "\n").map { line -> String in
            var row = try JSONSerialization.jsonObject(with: Data(line.utf8)) as! [String: Any]
            for key in ["t", "mt", "ts"] {
                if let value = row[key] as? Double { row[key] = value + 1000 }
            }
            if row["session"] as? String == "private-session" { row["session"] = "second-session" }
            return String(decoding: try JSONSerialization.data(withJSONObject: row), as: UTF8.self)
        }.joined(separator: "\n")
        let vocabulary = try PromptDrill.Vocabulary(words: ["alpha"])
        let payload = try PromptDrill.encode(Data((fixture + "\n" + later).utf8), attempts: [
            .init(targetIdx: 1, committedIdx: 0, startMS: 999, endMS: 1030),
            .init(targetIdx: 1, committedIdx: 0, startMS: 1999, endMS: 2030),
        ], vocabulary: vocabulary)
        XCTAssertEqual(payload.events[1].touches.first?.tRelMs, 1000)
        XCTAssertEqual(payload.language.switches.map(\.to), [.es, .en, .es])
    }

    func testEnvelopeHashAndHoldoutConsent() throws {
        let payload = try ResearchSieve.convert(Data(fixture.utf8))
        let bytes = try ResearchDrop.encode(payload, split: .holdout, participantHash: String(repeating: "a", count: 64),
                                            now: Date(timeIntervalSince1970: 1796256000))
        let envelope = try XCTUnwrap(JSONSerialization.jsonObject(with: bytes) as? [String: Any])
        let consent = try XCTUnwrap(envelope["consent"] as? [String: Any])
        let licence = try XCTUnwrap(envelope["licence"] as? [String: Any])
        XCTAssertEqual(consent["wordsIncluded"] as? Bool, false)
        XCTAssertEqual(consent["scope"] as? [String], ["eval", "arena"])
        XCTAssertEqual(licence["trainingAllowed"] as? Bool, false)
        XCTAssertEqual(envelope["contentSha256"] as? String,
                       ResearchGeometry.sha256(Data("crucible/drop-payload/v1\n".utf8) + (try payload.json())))
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: "crucible-envelope", withExtension: "json"))
        var expected = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: url)) as? [String: Any])
        var actual = envelope
        // The installation-independent fixture has a fixed random ID; every other field
        // was validated with Crucible's closed schema and admission gate.
        expected.removeValue(forKey: "dropId")
        actual.removeValue(forKey: "dropId")
        XCTAssertEqual(actual as NSDictionary, expected as NSDictionary)
    }

    func testTransportRejectsNonHTTPSCredentialsQueriesAndWrongRoutes() {
        for url in ["http://example.test/v1/drops/keyboard.touch", "https://a:b@example.test/v1/drops/keyboard.touch",
                    "https://example.test/v1/drops/keyboard.touch?secret=x", "https://example.test/read"] {
            XCTAssertThrowsError(try ResearchTransport.endpoint(url))
        }
        XCTAssertNoThrow(try ResearchTransport.endpoint("https://example.test/v1/drops/keyboard.touch"))
    }

    func testSummaryDoesNotInventAccuracyWithoutTargets() throws {
        let summary = ResearchSummary(try ResearchSieve.convert(Data(fixture.utf8)))
        XCTAssertNil(summary.offsetPoints)
        XCTAssertEqual(summary.swipeCount, 0)
        XCTAssertEqual(summary.undos, 1)
        XCTAssertEqual(summary.p50Us, 765)
        XCTAssertEqual(summary.p95Us, 1234)
        XCTAssertEqual(summary.words, 0, "A free-typing session has no prompted words.")
        XCTAssertGreaterThan(summary.touches, 0)
        XCTAssertGreaterThanOrEqual(summary.durationMS, 0)
    }
}
