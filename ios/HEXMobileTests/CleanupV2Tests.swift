import Foundation
import XCTest
@testable import HEX

final class CleanupV2Tests: XCTestCase {
    // MARK: - Helpers

    private static func tinyTokenizerJSON(addPrefixSpace: Bool = false) throws -> String {
        var vocab: [String: Int] = [:]
        for (byte, scalar) in BpeTokenizer.byteChars.enumerated() {
            vocab[String(scalar)] = byte
        }
        let extra = ["he", "hel", "lo", "hello", "[CLS]", "[SEP]", "[MASK]"]
        for (offset, token) in extra.enumerated() {
            vocab[token] = 256 + offset
        }
        let payload: [String: Any] = [
            "added_tokens": [
                ["id": 260, "content": "[CLS]"],
                ["id": 261, "content": "[SEP]"],
                ["id": 262, "content": "[MASK]"],
            ],
            "normalizer": ["type": "NFC"],
            "pre_tokenizer": [
                "type": "ByteLevel",
                "add_prefix_space": addPrefixSpace,
                "use_regex": true,
            ],
            "model": [
                "type": "BPE",
                "vocab": vocab,
                "merges": [["h", "e"], "he l", ["l", "o"], ["hel", "lo"]],
            ],
        ]
        let data = try JSONSerialization.data(withJSONObject: payload)
        return String(decoding: data, as: UTF8.self)
    }

    private static func fixtureURL(_ name: String) throws -> URL {
        let bundle = Bundle(for: CleanupV2Tests.self)
        if let url = bundle.url(forResource: name, withExtension: "json", subdirectory: "fixtures") {
            return url
        }
        if let url = bundle.url(forResource: name, withExtension: "json") {
            return url
        }
        throw XCTSkip("Fixture \(name).json not found in test bundle")
    }

    private func makeTempDirectory(_ suffix: String) throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-cleanup-v2-\(suffix)-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: dir) }
        return dir
    }

    private static func deletingLogits(
        words: [String],
        delete: Set<String>,
        puncts: [Int: CleanupV2Punct] = [:],
        cases: [Int: CleanupV2Case] = [:],
        config: CleanupV2DecodeConfig = .default
    ) -> CleanupV2ScoredLine {
        let wordLogits = words.enumerated().map { index, word -> CleanupV2WordLogits in
            let goes = delete.contains(CleanupV2ITN.norm(word))
            var action = [Float](repeating: -8.0, count: CleanupV2WordLogits.actionCount)
            action[goes ? 1 : 0] = 8.0
            var punct = [Float](repeating: -4.0, count: CleanupV2WordLogits.punctCount)
            punct[(puncts[index] ?? .none).rawValue] = 6.0
            var casing = [Float](repeating: -4.0, count: CleanupV2WordLogits.caseCount)
            casing[(cases[index] ?? .keep).rawValue] = 6.0
            let span = [Float](repeating: 0.0, count: CleanupV2WordLogits.spanCount)
            return CleanupV2WordLogits(action: action, punct: punct, casing: casing, span: span)
        }
        return CleanupV2ScoredLine(words: wordLogits, decode: config)
    }

    // MARK: - BPE Tokenizer

    func testBpeTokenizerMergesByRankAndSplitsLikeGPT2() throws {
        let bpe = try BpeTokenizer.fromJSON(try Self.tinyTokenizerJSON())
        XCTAssertEqual(bpe.encodeWord("hello"), [259])
        XCTAssertEqual(bpe.encodeWord("helo"), [257, UInt32(UnicodeScalar("o").value)])

        let quote = UInt32(UnicodeScalar("'").value)
        let s = UInt32(UnicodeScalar("s").value)
        let comma = UInt32(UnicodeScalar(",").value)
        XCTAssertEqual(bpe.encodeWord("hello's,"), [259, quote, s, comma])

        // Decomposed e + combining acute normalizes to NFC é (UTF-8: 0xC3, 0xA9).
        XCTAssertEqual(bpe.encodeWord("e\u{301}"), [0xC3, 0xA9])
        // Added tokens are cut out of words cleanly.
        XCTAssertEqual(bpe.encodeWord("hello[MASK]lo"), [259, 262, 258])
        XCTAssertEqual(bpe.tokenID(for: "hel"), 257)
    }

    func testBpeTokenizerWindowsWholeWordsAndRefusesUnsupportedConfigs() throws {
        let bpe = try BpeTokenizer.fromJSON(try Self.tinyTokenizerJSON())
        let words = ["hello", "helo", "hello", "lo"]
        let windows = bpe.windows(for: words, maxTokens: 5)
        XCTAssertEqual(windows.count, 2)
        XCTAssertEqual(windows[0].wordRange, 0..<2)
        XCTAssertEqual(windows[0].inputIDs, [260, 259, 257, 111, 261])
        XCTAssertEqual(windows[0].firstTokenPositions, [1, 2])
        XCTAssertEqual(windows[1].wordRange, 2..<4)
        XCTAssertEqual(windows[1].inputIDs, [260, 259, 258, 261])
        XCTAssertEqual(windows[1].firstTokenPositions, [1, 2])
        XCTAssertTrue(bpe.windows(for: [], maxTokens: 512).isEmpty)

        // An oversized word is truncated to fit one window.
        let longWindows = bpe.windows(for: ["helohelohelo"], maxTokens: 5)
        XCTAssertEqual(longWindows.count, 1)
        XCTAssertEqual(longWindows[0].inputIDs.count, 5)

        // Unsupported add_prefix_space or empty JSON is rejected.
        XCTAssertThrowsError(try BpeTokenizer.fromJSON(try Self.tinyTokenizerJSON(addPrefixSpace: true)))
        XCTAssertThrowsError(try BpeTokenizer.fromJSON("{}"))
    }

    // MARK: - GECToR Gating & runtime.json

    func testGectorConfidenceBiasAndMinEditProbGateDeletions() {
        let config = CleanupV2DecodeConfig.default
        // p(filler) = 0.60, p(keep) = 0.40: 0.40 + 0.20 = 0.60, strictly beaten only above 0.60;
        // use 0.61 vs 0.39 for clear separation against Float32 rounding.
        let sure: [Float] = [log(0.39), log(0.61), -100, -100, -100]
        XCTAssertEqual(CleanupV2Decoder.decodeAction(sure, config: config), .deleteFiller)

        // p(filler) = 0.55, p(keep) = 0.45: 0.45 + 0.20 = 0.65 > 0.55 -> KEEP.
        let close: [Float] = [log(0.45), log(0.55), -100, -100, -100]
        XCTAssertEqual(CleanupV2Decoder.decodeAction(close, config: config), .keep)

        // Unbiased delete wins argmax, but p < min_edit_prob (0.50) -> KEEP.
        let split: [Float] = [log(0.10), log(0.45), log(0.45), -100, -100]
        let unbiased = CleanupV2DecodeConfig(keepBias: -1.0, minEditProb: 0.50)
        XCTAssertEqual(CleanupV2Decoder.decodeAction(split, config: unbiased), .keep)
    }

    func testRuntimeJSONParsesAndValidatesSchema() throws {
        XCTAssertEqual(try CleanupV2RuntimeSettings.parse(nil), .default)

        let custom = #"{"max_seq_len": 256, "decode": {"keep_bias": 0.3, "min_edit_prob": 0.6, "delete_openers": true, "apply_case_punct": true}}"#
        let parsed = try CleanupV2RuntimeSettings.parse(custom)
        XCTAssertEqual(parsed.maxTokens, 256)
        XCTAssertEqual(parsed.decode, CleanupV2DecodeConfig(
            keepBias: 0.3,
            minEditProb: 0.6,
            deleteOpeners: true,
            useITN: true,
            applyCasePunct: true
        ))

        let exportedData = try Data(contentsOf: try Self.fixtureURL("runtime"))
        let exported = try CleanupV2RuntimeSettings.parse(exportedData)
        XCTAssertEqual(exported.decode.minEditProb, 0.5)
        XCTAssertEqual(exported.decode.deleteOpeners, false)

        let exportedText = String(decoding: exportedData, as: UTF8.self)
        let renamed = exportedText.replacingOccurrences(of: "DELETE_OPENER", with: "DELETE_INTRO")
        XCTAssertThrowsError(try CleanupV2RuntimeSettings.parse(renamed)) { error in
            XCTAssertTrue(error.localizedDescription.contains("action labels"))
        }
    }

    // MARK: - Punctuation Placement & Case Head

    func testPunctAfterAndCaseHeadRestoreMissingPunctuation() {
        let words = ["hello", "WORLD", "how", "are", "you", "ok", "next", "item"]
        let tags: [CleanupV2Tag] = [
            CleanupV2Tag(action: .keep, punct: .comma, casing: .title, span: .outside),
            CleanupV2Tag(action: .keep, punct: .period, casing: .lower, span: .outside),
            CleanupV2Tag(action: .keep, punct: .none, casing: .title, span: .outside),
            CleanupV2Tag(action: .keep, punct: .none, casing: .keep, span: .outside),
            CleanupV2Tag(action: .keep, punct: .question, casing: .keep, span: .outside),
            CleanupV2Tag(action: .keep, punct: .exclamation, casing: .upper, span: .outside),
            CleanupV2Tag(action: .keep, punct: .colon, casing: .title, span: .outside),
            CleanupV2Tag(action: .keep, punct: .bullet, casing: .keep, span: .outside),
        ]
        let rewrite = CleanupV2DecodeConfig(applyCasePunct: true)
        XCTAssertEqual(
            CleanupV2Decoder.render(words, tags: tags, config: rewrite),
            "Hello, world. How are you? OK! Next: item\n-"
        )
        // With applyCasePunct off, recognizer casing & punctuation stay untouched.
        XCTAssertEqual(
            CleanupV2Decoder.render(words, tags: tags, config: .default),
            "hello WORLD how are you ok next item"
        )
    }

    // MARK: - Guards (Round 4 Paired-Phrase, Correction-Run, Protection)

    func testPairedPhraseGuardNeverHalfDeletesIMeanOrYouKnow() {
        let words = ["I", "mean", "we", "should", "ship", "it."]
        // "I" is DeleteOpener (kept when deleteOpeners == false), "mean" is DeleteFiller -> both stay!
        let halfTags: [CleanupV2Tag] = [
            CleanupV2Tag(action: .deleteOpener),
            CleanupV2Tag(action: .deleteFiller),
            .keep, .keep, .keep, .keep,
        ]
        XCTAssertEqual(
            CleanupV2Decoder.render(words, tags: halfTags, config: .default),
            "I mean we should ship it."
        )

        // When both are DeleteFiller at sentence start (index 0), both go.
        let bothTags: [CleanupV2Tag] = [
            CleanupV2Tag(action: .deleteFiller),
            CleanupV2Tag(action: .deleteFiller),
            .keep, .keep, .keep, .keep,
        ]
        XCTAssertEqual(
            CleanupV2Decoder.render(words, tags: bothTags, config: .default),
            "We should ship it."
        )

        // After a sentence boundary, "I mean" tagged as fillers stays as conversational opener.
        let afterPeriod = ["Done.", "I", "mean", "we", "shipped", "it."]
        let afterPeriodTags: [CleanupV2Tag] = [
            .keep,
            CleanupV2Tag(action: .deleteFiller),
            CleanupV2Tag(action: .deleteFiller),
            .keep, .keep, .keep,
        ]
        XCTAssertEqual(
            CleanupV2Decoder.render(afterPeriod, tags: afterPeriodTags, config: .default),
            "Done. I mean we shipped it."
        )

        // Content "like" ("I like apples") stays even if tagged DeleteFiller.
        let contentLike = ["I", "like", "apples."]
        let contentLikeTags: [CleanupV2Tag] = [.keep, CleanupV2Tag(action: .deleteFiller), .keep]
        XCTAssertEqual(
            CleanupV2Decoder.render(contentLike, tags: contentLikeTags, config: .default),
            "I like apples."
        )
    }

    func testCorrectionRunGuardMatchesDesktopRules() {
        let C = CleanupV2Action.deleteCorrection
        let F = CleanupV2Action.deleteFiller
        let K = CleanupV2Action.keep

        let cases: [([String], [CleanupV2Action], [CleanupV2Action])] = [
            (["um", "sorry", "could", "you"], [F, C, K, K], [F, K, K, K]),
            (["honestly", "I", "mean", "it"], [K, C, C, K], [K, K, K, K]),
            (["came", "to", "four", "hundred", "twelve"], [K, K, C, K, K], [K, K, K, K, K]),
            (["Meet", "Tuesday,", "um,", "actually", "Wednesday."], [K, C, F, C, K], [K, C, F, C, K]),
            (["is", "Tuesday.", "Oh", "no", "wait,", "Wednesday.", "Alright,"], [K, C, C, C, C, C, C], [K, C, C, C, C, K, K]),
            (["Okay,", "sorry,", "let's", "start."], [C, C, K, K], [K, K, K, K]),
            (["pizza", "with", "mushrooms.", "Scratch", "that.", "Order"], [K, K, C, C, C, K], [K, K, K, K, K, K]),
            (["fifty", "megabytes", "of", "cache,", "I", "mean", "sixty"], [C, C, K, C, C, C, K], [K, K, K, K, K, K, K]),
        ]
        for (words, inputActions, expected) in cases {
            var actions = inputActions
            CleanupV2Decoder.guardCorrections(words, actions: &actions)
            XCTAssertEqual(actions, expected, "\(words)")
        }
    }

    func testProtectionGuardKeepsNamesNumbersVocabularyAndNegations() {
        let words = ["Tell", "Priya", "the", "kubectl", "rollout", "did", "not", "finish", "by", "5pm."]
        var tags = words.map { _ in CleanupV2Tag.keep }
        for index in [1, 3, 6, 9] {
            tags[index].action = .deleteFiller
        }
        let protected = CleanupGuard.protectedTerms(["kubectl"])
        let kept = CleanupV2Decoder.protect(words: words, tags: &tags, protectedTerms: protected)
        XCTAssertEqual(kept, 4)
        XCTAssertTrue(tags.allSatisfy { $0.action == .keep })

        // Verbatim phrase stutter ("Can't we can't we") is allowed while bare emphatic "No, no" stays.
        let stutter = ["Can't", "we", "can't", "we", "ship", "this?"]
        var stutterTags = stutter.map { _ in CleanupV2Tag.keep }
        stutterTags[0].action = .deleteRestart
        stutterTags[1].action = .deleteRestart
        XCTAssertEqual(CleanupV2Decoder.protect(words: stutter, tags: &stutterTags, protectedTerms: []), 0)

        let emphaticNo = ["No,", "no,", "wait", "until", "Friday."]
        var noTags = emphaticNo.map { _ in CleanupV2Tag.keep }
        noTags[0].action = .deleteRestart
        XCTAssertEqual(CleanupV2Decoder.protect(words: emphaticNo, tags: &noTags, protectedTerms: []), 1)
        XCTAssertEqual(noTags[0].action, .keep)
    }

    // MARK: - Clock Time Repair & Ship #1 Cleanup v2.1 Rules

    func testDottedClockTimesGetColonsWhileAmountsKeepDots() {
        func written(_ line: String) -> String {
            var words = line.split(whereSeparator: \.isWhitespace).map(String.init)
            CleanupV2ITN.repairClockTimes(&words)
            return words.joined(separator: " ")
        }
        for (heard, want) in [
            ("Let's meet on Thursday at 2.30.", "Let's meet on Thursday at 2:30."),
            ("Call me at 10.15 tomorrow", "Call me at 10:15 tomorrow"),
            ("done by 4.45, then lunch", "done by 4:45, then lunch"),
            ("Lunch is 12.30 pm", "Lunch is 12:30 pm"),
            ("Dinner at 7.05pm.", "Dinner at 7:05pm."),
        ] {
            XCTAssertEqual(written(heard), want)
        }
        for kept in [
            "Upgrade to version 2.30 today",
            "The pole is at 2.30 meters",
            "It costs $2.30 now",
            "Shares trading at 2.30 today",
            "Sold at 2.30 a share",
            "Rates at 0.50 percent",
            "Pi is about 3.14",
            "We ran at 2.305 load",
            "Done at. 2.30 left",
        ] {
            XCTAssertEqual(written(kept), kept)
        }
    }

    func testShip1MeridiemCarryCompoundVocabAndEmailAlignment() {
        let C = CleanupV2Action.deleteCorrection
        let F = CleanupV2Action.deleteFiller
        let K = CleanupV2Action.keep

        func rendered(_ text: String, _ actions: [CleanupV2Action], spans: [CleanupV2Span]? = nil) -> String {
            let words = text.split(whereSeparator: \.isWhitespace).map(String.init)
            let resolvedSpans = spans ?? Array(repeating: .outside, count: words.count)
            let tags = zip(actions, resolvedSpans).map { CleanupV2Tag(action: $0, span: $1) }
            return CleanupV2Decoder.renderV22(words, tags: tags, config: .default)
        }

        XCTAssertEqual(rendered("10 a.m., sorry, 10:30", [C, C, C, K]), "10:30 a.m.")
        XCTAssertEqual(rendered("10 a.m. Sorry, 10.30.", [C, C, C, K]), "10:30 a.m.")
        XCTAssertEqual(
            rendered("Let's meet at 2 p.m., um, no wait, 2:15?", [K, K, K, C, C, F, C, C, K]),
            "Let's meet at 2:15 p.m.?"
        )
        XCTAssertEqual(
            rendered("Let's meet at 10:00, sorry, 10:30.", [K, K, K, C, C, K]),
            "Let's meet at 10:30.",
            "never invents a meridiem when none was spoken"
        )
        XCTAssertEqual(
            rendered("I am, sorry, 10:30 works.", [C, C, C, K, K]),
            "10:30 works.",
            "never treats the verb am as a clock meridiem"
        )
        XCTAssertEqual(
            rendered("Meet at 10 a.m., sorry, 11:30 a.m.", [K, K, C, C, C, K, K]),
            "Meet at 11:30 a.m.",
            "never duplicates an already-spoken meridiem"
        )

        // Compound vocabulary join
        let vocab = CleanupV2Post.CompoundVocabulary(terms: [
            "CloudSync", "GraphEngine", "stream-kit", "query-core", "INLINE", "set-up",
        ])
        XCTAssertEqual(
            vocab.join("Switch the Cloud sync worker to stream kit."),
            "Switch the CloudSync worker to stream-kit."
        )
        XCTAssertEqual(
            vocab.join("Update Graph Engine's cache and (query core), please."),
            "Update GraphEngine's cache and (query-core), please."
        )
        XCTAssertEqual(
            vocab.join("Keep it in line and set up the test."),
            "Keep it in line and set up the test."
        )

        // Intra-utterance email surname alignment
        XCTAssertEqual(
            CleanupV2Post.alignEmailHandles(
                "Hi Elena Morales, I sent the summary to elena.morals@example.com today."
            ),
            "Hi Elena Morales, I sent the summary to elena.morales@example.com today."
        )
        XCTAssertEqual(
            CleanupV2Post.alignEmailHandles(
                "CC Elena Morales and Elena Morals at elena.morals@example.com."
            ),
            "CC Elena Morales and Elena Morals at elena.morals@example.com."
        )
    }

    // MARK: - Cleanup v2.2 (PR #3076): Run-on Punctuation Rescue, Mixed-Dot Emails, Function-Word Stutters

    func testDecodeTagsRecordsPunctSoftmaxConfidenceInBasisPoints() {
        let uniform = CleanupV2WordLogits(
            action: [0, 0, 0, 0, 0],
            punct: [Float](repeating: 0, count: CleanupV2WordLogits.punctCount),
            casing: [0, 0, 0, 0],
            span: [Float](repeating: 0, count: CleanupV2WordLogits.spanCount)
        )
        let uniformTags = CleanupV2Decoder.decodeTags([uniform], config: .default)
        XCTAssertEqual(uniformTags[0].punct, .none)
        XCTAssertEqual(uniformTags[0].punctProbBps, 1_250)

        var highPeriodPunct = [Float](repeating: 0, count: CleanupV2WordLogits.punctCount)
        highPeriodPunct[CleanupV2Punct.period.rawValue] = 6.0
        let highPeriod = CleanupV2WordLogits(
            action: [0, 0, 0, 0, 0],
            punct: highPeriodPunct,
            casing: [0, 0, 0, 0],
            span: [Float](repeating: 0, count: CleanupV2WordLogits.spanCount)
        )
        let highTags = CleanupV2Decoder.decodeTags([highPeriod], config: .default)
        XCTAssertEqual(highTags[0].punct, .period)
        XCTAssertGreaterThanOrEqual(highTags[0].punctProbBps, 9_500)
    }

    func testRunonPunctuationRescueOnlyFiresOnLongUnpunctuatedRunsWithHighConfidence() {
        let decode = CleanupV2DecodeConfig.default

        // 14 words (< 15): even with 0.99 PERIOD/QUESTION, stays completely untouched.
        let shortWords = "we should check the build first then ask if the tests are green today"
            .split(whereSeparator: \.isWhitespace).map(String.init)
        XCTAssertEqual(shortWords.count, 14)
        var shortTags = Array(repeating: CleanupV2Tag.keep, count: shortWords.count)
        shortTags[5].punct = .period
        shortTags[5].punctProbBps = 9_900
        shortTags[13].punct = .question
        shortTags[13].punctProbBps = 9_900
        XCTAssertEqual(
            CleanupV2Decoder.renderV22(shortWords, tags: shortTags, config: decode),
            shortWords.joined(separator: " ")
        )

        // Already-punctuated dictation (two short runs < 15 words): stays untouched.
        let punctWords = (
            "we checked the build logs early this morning already. "
            + "then we reviewed the draft plan with the whole team."
        ).split(whereSeparator: \.isWhitespace).map(String.init)
        var punctTags = Array(repeating: CleanupV2Tag.keep, count: punctWords.count)
        punctTags[4].punct = .period
        punctTags[4].punctProbBps = 9_800
        punctTags[14].punct = .question
        punctTags[14].punctProbBps = 9_800
        XCTAssertEqual(
            CleanupV2Decoder.renderV22(punctWords, tags: punctTags, config: decode),
            punctWords.joined(separator: " ")
        )

        // 19-word unpunctuated run-on: high-confidence PERIOD and QUESTION rescue,
        // capitalizing the next word (unless path-like), while < 8500 and COMMA stay untouched.
        let longWords = (
            "we should check the build first then review useState "
            + "and can we ship the release branch before Friday afternoon"
        ).split(whereSeparator: \.isWhitespace).map(String.init)
        XCTAssertEqual(longWords.count, 19)
        var longTags = Array(repeating: CleanupV2Tag.keep, count: longWords.count)
        longTags[5].punct = .period
        longTags[5].punctProbBps = 9_200
        longTags[7].punct = .period
        longTags[7].punctProbBps = 9_100
        longTags[9].punct = .period
        longTags[9].punctProbBps = 8_499
        longTags[15].punct = .comma
        longTags[15].punctProbBps = 9_900
        longTags[18].punct = .question
        longTags[18].punctProbBps = 9_600

        XCTAssertEqual(
            CleanupV2Decoder.renderV22(longWords, tags: longTags, config: decode),
            "we should check the build first. Then review. useState "
            + "and can we ship the release branch before Friday afternoon?"
        )
        // Frozen Round 4 parity renderer ignores punct_after when applyCasePunct is false.
        XCTAssertEqual(
            CleanupV2Decoder.render(longWords, tags: longTags, config: decode),
            longWords.joined(separator: " ")
        )
    }

    func testRunonPunctuationRescueSkipsURLsPathsEmailsAbbrevsAndPunctuatedWords() {
        let decode = CleanupV2DecodeConfig.default
        let words = (
            "please ask Dr Smith to check example.com and src/main.rs "
            + "and alex@example.com right away, then confirm the build status today"
        ).split(whereSeparator: \.isWhitespace).map(String.init)
        XCTAssertGreaterThanOrEqual(words.count, 15)
        var tags = Array(repeating: CleanupV2Tag.keep, count: words.count)
        // "Dr", "example.com", "src/main.rs", "alex@example.com", "away,"
        for index in [2, 6, 8, 10, 12] {
            tags[index].punct = .period
            tags[index].punctProbBps = 9_900
        }
        let last = words.count - 1
        tags[last].punct = .period
        tags[last].punctProbBps = 9_500
        XCTAssertEqual(
            CleanupV2Decoder.renderV22(words, tags: tags, config: decode),
            "please ask Dr Smith to check example.com and src/main.rs "
            + "and alex@example.com right away, then confirm the build status today."
        )
    }

    func testImmediateClosedClassFunctionStuttersCollapseSafelyInV22() {
        let decode = CleanupV2DecodeConfig.default
        func renderBoth(_ line: String) -> (v22: String, r4: String) {
            let words = line.split(whereSeparator: \.isWhitespace).map(String.init)
            let tags = Array(repeating: CleanupV2Tag.keep, count: words.count)
            return (
                CleanupV2Decoder.renderV22(words, tags: tags, config: decode),
                CleanupV2Decoder.render(words, tags: tags, config: decode)
            )
        }

        XCTAssertEqual(renderBoth("The the build is green.").v22, "The build is green.")
        XCTAssertEqual(
            renderBoth("We we should check the, the metrics and and ship it.").v22,
            "We should check the metrics and ship it."
        )
        XCTAssertEqual(
            renderBoth("I'm I'm ready because because it's it's green.").v22,
            "I'm ready because it's green."
        )
        XCTAssertEqual(
            renderBoth("I\u{2019}m I\u{2019}m ready and it\u{2019}s it\u{2019}s green.").v22,
            "I\u{2019}m ready and it\u{2019}s green."
        )
        // Frozen Round 4 renderer keeps them unchanged.
        XCTAssertEqual(renderBoth("The the build is green.").r4, "The the build is green.")

        for untouched in [
            "He had had enough.",
            "I know that that works.",
            "What it is is clear.",
            "No, no, wait until Friday.",
            "Yes, yes, very, very fast.",
            "The repo I pushed to to test it.",
            "The \"the\" tag stays.",
        ] {
            XCTAssertEqual(renderBoth(untouched).v22, untouched, untouched)
        }
    }

    func testMixedDotSpokenEmailsNormalizeWithoutTouchingProse() {
        XCTAssertEqual(
            CleanupV2Post.normalizeMixedDotEmails("Alex.smith at example.com"),
            "alex.smith@example.com"
        )
        XCTAssertEqual(
            CleanupV2Post.normalizeMixedDotEmails("Send it to First.Last at Gmail.com."),
            "Send it to first.last@gmail.com."
        )
        XCTAssertEqual(
            CleanupV2Post.normalizeMixedDotEmails("Copy (alex.j.smith at mail.company.co.uk), please."),
            "Copy (alex.j.smith@mail.company.co.uk), please."
        )
        XCTAssertEqual(
            CleanupV2Post.normalizeMixedDotEmails("Reach J.Doe at acme.org or alex.m at northwind.io."),
            "Reach j.doe@acme.org or alex.m@northwind.io."
        )
        XCTAssertEqual(
            CleanupV2Post.normalizeMixedDotEmails(
                "Email first.last at example dot com and first.last at example dot co dot uk."
            ),
            "Email first.last@example.com and first.last@example.co.uk."
        )

        for unchanged in [
            "Let's meet at noon.",
            "Look at file.rs",
            "Look at example.com",
            "Check billing.ts at github.com",
            "Read README.md at example.org",
            "Compare example.com at acme.io",
            "Upgrade v2.1 at example.com",
            "Meet at 10 a.m. at example.com",
            "Check https://alex.smith at example.com",
            "Email alex.smith at example.com/docs",
            "Alex.smith\nat example.com",
            "Alex.smith. At example.com",
            "Alex.smith at file.rs",
        ] {
            XCTAssertEqual(CleanupV2Post.normalizeMixedDotEmails(unchanged), unchanged, unchanged)
        }
    }

    func testEngineV22EndToEndMixedDotEmailAndLongRunonRescue() async {
        // Mixed-dot email normalizes and feeds straight into surname alignment.
        let keepEngine = CleanupV2Engine(scorer: { words in
            Self.deletingLogits(words: words, delete: [])
        })
        let aligned = await keepEngine.clean("Hi Elena Morales, email Elena.morals at example.com.")
        XCTAssertEqual(aligned, "Hi Elena Morales, email elena.morales@example.com.")

        // Long unpunctuated run-on (>= 15 words) rescues high-confidence PERIOD/QUESTION
        // end-to-end through decodeTags -> renderV22.
        let said = "we should check the build logs first then ask if the release branch is ready to ship today"
        let runonEngine = CleanupV2Engine(scorer: { words in
            var puncts: [Int: CleanupV2Punct] = [:]
            if words.count > 6 {
                puncts[6] = .period // after "first"
                puncts[words.count - 1] = .question // after "today"
            }
            return Self.deletingLogits(words: words, delete: [], puncts: puncts)
        })
        let rescued = await runonEngine.clean(said)
        XCTAssertEqual(
            rescued,
            "we should check the build logs first. Then ask if the release branch is ready to ship today?"
        )
    }

    // MARK: - Full 600-case Rust/Python Parity Fixtures

    private struct RenderParityFixture: Decodable {
        struct Case: Decodable {
            let words: [String]
            let actions: [String]
            let spans: [String]
            let cases: [String]
            let puncts: [String]
            let use_itn: Bool
            let delete_openers: Bool
            let apply_case_punct: Bool
            let cleaned: String
        }
        let cases: [Case]
    }

    private struct ModelParityFixture: Decodable {
        struct Case: Decodable {
            let words: [String]
            let logits: [[[Float]]]
            let actions: [String]
            let spans: [String]
            let cleaned: String
            let cleaned_case_punct: String
        }
        let keep_bias: Double
        let min_edit_prob: Double
        let cases: [Case]
    }

    func testRendererMatchesAll600RecordedParityCases() throws {
        let data = try Data(contentsOf: try Self.fixtureURL("render-parity"))
        let fixture = try JSONDecoder().decode(RenderParityFixture.self, from: data)
        XCTAssertEqual(fixture.cases.count, 600)

        var failures: [String] = []
        for (idx, item) in fixture.cases.enumerated() {
            let tags = try (0..<item.words.count).map { i in
                try XCTUnwrap(CleanupV2Tag(
                    action: item.actions[i],
                    punct: item.puncts[i],
                    casing: item.cases[i],
                    span: item.spans[i]
                ))
            }
            let config = CleanupV2DecodeConfig(
                keepBias: 0.20,
                minEditProb: 0.50,
                deleteOpeners: item.delete_openers,
                useITN: item.use_itn,
                applyCasePunct: item.apply_case_punct
            )
            let actual = CleanupV2Decoder.render(item.words, tags: tags, config: config)
            if actual != item.cleaned {
                failures.append("#\(idx): got '\(actual)' expected '\(item.cleaned)'")
            }
        }
        XCTAssertEqual(failures.prefix(5).map { $0 }, [], "\(failures.count) of 600 render-parity cases differed")
    }

    func testDecoderMatchesAllRecordedModelParityCases() throws {
        let data = try Data(contentsOf: try Self.fixtureURL("model-parity"))
        let fixture = try JSONDecoder().decode(ModelParityFixture.self, from: data)
        XCTAssertGreaterThan(fixture.cases.count, 0)

        let baseConfig = CleanupV2DecodeConfig(
            keepBias: fixture.keep_bias,
            minEditProb: fixture.min_edit_prob,
            deleteOpeners: false,
            useITN: true,
            applyCasePunct: false
        )
        var casePunctConfig = baseConfig
        casePunctConfig.applyCasePunct = true

        for (idx, item) in fixture.cases.enumerated() {
            let logits = item.logits.map { heads in
                CleanupV2WordLogits(action: heads[0], punct: heads[1], casing: heads[2], span: heads[3])
            }
            let tags = CleanupV2Decoder.decodeTags(logits, config: baseConfig)
            XCTAssertEqual(tags.map(\.action.label), item.actions, "case #\(idx) actions")
            XCTAssertEqual(tags.map(\.span.label), item.spans, "case #\(idx) spans")
            XCTAssertEqual(
                CleanupV2Decoder.render(item.words, tags: tags, config: baseConfig),
                item.cleaned,
                "case #\(idx) cleaned"
            )
            XCTAssertEqual(
                CleanupV2Decoder.render(item.words, tags: tags, config: casePunctConfig),
                item.cleaned_case_punct,
                "case #\(idx) cleaned_case_punct"
            )
        }
    }

    // MARK: - Engine, Model Store, Settings & Fallback

    func testSettingsOffByDefaultAndMissingModelGracefullyFallsBack() async throws {
        let suite = "hex.tests.cleanupv2.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        let settings = CleanupV2Settings(suiteName: suite)
        XCTAssertFalse(settings.isEnabled, "Labs › Clean up what I say v2 must be off by default")
        settings.isEnabled = true
        XCTAssertEqual(settings.isEnabled, CleanupV2Settings.isSupportedInBuild)

        let emptyDir = try makeTempDirectory("missing")
        XCTAssertFalse(CleanupV2ModelStore.isInstalled(in: emptyDir))

        let engine = CleanupV2Engine(directory: emptyDir, observeMemoryWarnings: false)
        XCTAssertFalse(engine.isAvailable)
        XCTAssertFalse(engine.isLoaded)
        engine.prepare()
        let result = await engine.clean("Um, ship it at 2.30")
        XCTAssertNil(result, "missing model returns nil so callers keep text unchanged or fall back")
    }

    func testModelStoreCompilesOncePerManifestAndUsesPrecompiledDirectly() throws {
        let dir = try makeTempDirectory("store")
        XCTAssertThrowsError(try CleanupV2ModelStore.resolveCompiledModelURL(in: dir))

        // Package without tokenizer is still not installed.
        let package = dir.appendingPathComponent(CleanupV2ModelStore.packageName, isDirectory: true)
        try FileManager.default.createDirectory(at: package, withIntermediateDirectories: true)
        try Data(#"{"version":1}"#.utf8).write(to: package.appendingPathComponent("Manifest.json"))
        XCTAssertFalse(CleanupV2ModelStore.isInstalled(in: dir))

        try Data("{}".utf8).write(to: dir.appendingPathComponent(CleanupV2ModelStore.tokenizerName))
        XCTAssertTrue(CleanupV2ModelStore.isInstalled(in: dir))

        var compileCalls = 0
        let fakeCompile: (URL, URL) throws -> Void = { _, staging in
            compileCalls += 1
            try FileManager.default.createDirectory(at: staging, withIntermediateDirectories: true)
        }
        let first = try CleanupV2ModelStore.resolveCompiledModelURL(in: dir, compile: fakeCompile)
        XCTAssertEqual(compileCalls, 1)
        let cached = try CleanupV2ModelStore.resolveCompiledModelURL(in: dir, compile: fakeCompile)
        XCTAssertEqual(cached, first)
        XCTAssertEqual(compileCalls, 1)

        // Updating Manifest.json recompiles and removes the stale compiled directory.
        try Data(#"{"version":2}"#.utf8).write(to: package.appendingPathComponent("Manifest.json"))
        let second = try CleanupV2ModelStore.resolveCompiledModelURL(in: dir, compile: fakeCompile)
        XCTAssertEqual(compileCalls, 2)
        XCTAssertNotEqual(second, first)
        XCTAssertFalse(FileManager.default.fileExists(atPath: first.path))

        // Pre-compiled CleanupTaggerV2.mlmodelc takes precedence without compiling.
        let precompiled = dir.appendingPathComponent(CleanupV2ModelStore.precompiledName, isDirectory: true)
        try FileManager.default.createDirectory(at: precompiled, withIntermediateDirectories: true)
        let direct = try CleanupV2ModelStore.resolveCompiledModelURL(in: dir, compile: { _, _ in
            XCTFail("should not compile when CleanupTaggerV2.mlmodelc is present")
        })
        XCTAssertEqual(direct, precompiled)
    }

    func testEnginePreservesLinesAppliesPunctuationAndHandlesTimeoutGracefully() async throws {
        let punctConfig = CleanupV2DecodeConfig(applyCasePunct: true)
        let engine = CleanupV2Engine(scorer: { words in
            var puncts: [Int: CleanupV2Punct] = [:]
            var cases: [Int: CleanupV2Case] = [:]
            if !words.isEmpty {
                cases[0] = .title
                puncts[words.count - 1] = .question
            }
            return Self.deletingLogits(
                words: words,
                delete: ["um", "uh"],
                puncts: puncts,
                cases: cases,
                config: punctConfig
            )
        })

        let cleaned = await engine.clean(
            "um are you free\n\n  uh check cloud sync with Elena Morales at elena.morals@example.com  ",
            protectedTerms: ["CloudSync"]
        )
        XCTAssertEqual(
            cleaned,
            "are you free?\n\n  check CloudSync with Elena Morales at elena.morales@example.com?  "
        )

        // Timeout returns nil cleanly without blocking.
        let slowEngine = CleanupV2Engine(
            scorer: { words in
                Thread.sleep(forTimeInterval: 0.12)
                return Self.deletingLogits(words: words, delete: ["um"])
            },
            budget: 0.02
        )
        let timedOut = await slowEngine.clean("Um, hello there")
        XCTAssertNil(timedOut)
    }

    @MainActor
    func testDictationPipelineUsesCleanupV2OverrideAndFallsBackWhenNil() async {
        let pipeline = DictationPipeline(style: .polished, language: "en-US")
        let stages = await pipeline.run("um hello world", cleanupOverride: { _ in
            "Hello, world!"
        })
        XCTAssertEqual(stages.tagged, "Hello, world!")
        XCTAssertEqual(stages.formatted, "Hello, world!")

        // Verbatim never invokes cleanupOverride.
        let verbatim = DictationPipeline(style: .verbatim, language: "en-US")
        let verbatimStages = await verbatim.run("um hello world", cleanupOverride: { _ in
            XCTFail("Verbatim must never invoke cleanupOverride")
            return "Hello, world!"
        })
        XCTAssertEqual(verbatimStages.formatted, "um hello world")

        // Returning nil gracefully falls back without crashing.
        let fallbackStages = await pipeline.run("hello world", cleanupOverride: { _ in nil })
        XCTAssertEqual(fallbackStages.formatted, "Hello world.")
    }

    @MainActor
    func testDictationControllerRoutesThroughCleanupV2WhenEnabledAndAvailable() async throws {
        let suite = "hex.tests.ctrlv2.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        let v2Settings = CleanupV2Settings(suiteName: suite)
        let spy = SpyCleanupV2(available: true, output: "Let's meet at 2:30 p.m.?")
        let audio = MinimalFakeAudioManager()
        let transcriber = MinimalFakeTranscriber(output: "um let's meet at 2 p.m. sorry 2:30")
        let vocab = CustomVocabularySettings(defaults: defaults)
        vocab.isEnabled = true
        vocab.terms = ["CloudSync"]

        let controller = DictationController(
            audio: audio,
            keyboardBridge: KeyboardBridge(defaults: defaults),
            transcriber: transcriber,
            transcriberFactory: { transcriber },
            now: { 100_000 },
            autoPrepareOnInit: false,
            cleanupSettings: AppleIntelligenceCleanupSettings(defaults: defaults),
            cleanupV2: spy,
            cleanupV2Settings: v2Settings,
            customVocabularySettings: vocab,
            typingJournalSettings: TypingJournalSettings(defaults: defaults)
        )
        controller.prepareModel()
        try await Task.sleep(for: .milliseconds(50))

        // Off by default: Cleanup v2 is never prepared or called.
        controller.startRecording(keyboardJobID: "v2-off", styleOverride: .polished)
        try await Task.sleep(for: .milliseconds(50))
        controller.finishRecording()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(spy.prepareCount, 0)
        XCTAssertEqual(spy.cleanedInputs.count, 0)

        // Turn Labs toggle on: prepare() runs on startRecording and clean() runs on finishRecording.
        guard CleanupV2Settings.isSupportedInBuild else { return }
        v2Settings.isEnabled = true
        controller.clearTranscript()
        controller.startRecording(keyboardJobID: "v2-on", styleOverride: .polished)
        try await Task.sleep(for: .milliseconds(50))
        XCTAssertEqual(spy.prepareCount, 1)
        controller.finishRecording()
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertEqual(spy.cleanedInputs, ["um let's meet at 2 p.m. sorry 2:30"])
        XCTAssertEqual(spy.lastProtectedTerms, ["CloudSync"])
        XCTAssertEqual(controller.transcript, "Let's meet at 2:30 p.m.?")
    }
}

private nonisolated final class SpyCleanupV2: CleanupV2Cleaning, @unchecked Sendable {
    private let lock = NSLock()
    let isAvailable: Bool
    private let output: String?
    private var _prepareCount = 0
    private var _cleanedInputs: [String] = []
    private var _lastProtectedTerms: [String] = []

    init(available: Bool, output: String?) {
        self.isAvailable = available
        self.output = output
    }

    var prepareCount: Int { lock.withLock { _prepareCount } }
    var cleanedInputs: [String] { lock.withLock { _cleanedInputs } }
    var lastProtectedTerms: [String] { lock.withLock { _lastProtectedTerms } }

    func prepare() { lock.withLock { _prepareCount += 1 } }
    func unload() {}

    func clean(_ text: String, protectedTerms: [String]) async -> String? {
        lock.withLock {
            _cleanedInputs.append(text)
            _lastProtectedTerms = protectedTerms
        }
        return output
    }
}

@MainActor
private final class MinimalFakeAudioCapture: ActiveAudioCapture {
    let url: URL
    var isRecording = true
    var currentTime: TimeInterval = 1.2

    init(url: URL) {
        self.url = url
        FileManager.default.createFile(atPath: url.path, contents: Data("wav".utf8))
    }

    func normalizedPowerLevel() -> Float { 0.5 }
    func stop() { isRecording = false }
}

@MainActor
private final class MinimalFakeAudioManager: AudioManaging {
    var isKeepaliveRunning = false
    var onSystemEvent: ((AudioSystemEvent) -> Void)?
    var onUnexpectedCaptureEnd: ((URL, Bool) -> Void)?

    func requestPermission() async -> Bool { true }
    func startKeepalive() throws { isKeepaliveRunning = true }
    func stopKeepalive() { isKeepaliveRunning = false }
    func deactivateSession() { isKeepaliveRunning = false }
    func beginCapture(at url: URL, maxDuration: TimeInterval, microphone: MicrophoneChoice) throws -> any ActiveAudioCapture {
        MinimalFakeAudioCapture(url: url)
    }
}

private actor MinimalFakeTranscriber: LocalTranscribing {
    nonisolated let engine: DictationEngine = .appleSpeech
    nonisolated let displayName = "Fake Speech"
    let languageName = "English"
    let output: String

    init(output: String) { self.output = output }
    func prepare(progressHandler: @escaping @Sendable (ModelPreparationProgress) -> Void) async throws {}
    func transcribe(_ audioURL: URL) async throws -> String { output }
}
