import XCTest
@testable import HEXResearch

/// Whole-line typing: word alignment against the prompt, each word's timing window as the
/// field is edited, and how finished lines become upload batches.
final class ResearchAlignmentTests: XCTestCase {
    private func words(_ text: String) -> [String] { text.split(separator: " ").map(String.init) }

    private func align(_ typed: String, _ target: String, partial: Bool = false,
                       lastIsPrefix: Bool = false) -> ResearchFlow.Alignment {
        ResearchFlow.align(typed: words(typed), target: words(target), partial: partial, lastIsPrefix: lastIsPrefix)
    }

    /// A sentence pack with exactly these prompts, dealt in order.
    private func pack(_ prompts: [String], sentences: Bool = true) -> PromptDrill.Pack {
        PromptDrill.Pack(id: "test", title: "Test", hint: "", sentences: sentences, train: prompts, holdout: prompts)
    }

    private func makeStream(_ prompts: [String], sentences: Bool = true) -> ResearchFlow.Stream {
        ResearchFlow.Stream(pack: pack(prompts, sentences: sentences), split: .train, startMS: 0, seed: 1, shuffle: false)
    }

    /// Types `keys` one character at a time into the field, as a keyboard does; "⌫" is Backspace.
    /// Returns the field's text afterwards.
    @discardableResult
    private func typeKeys(_ keys: String, into stream: inout ResearchFlow.Stream, field: String = "",
                      clock: inout Double, step: Double = 100) throws -> String {
        let vocabulary = try PromptDrill.vocabulary()
        var field = field
        for key in keys {
            if key == "⌫" { if !field.isEmpty { field.removeLast() } } else { field.append(key) }
            clock += step
            if let carry = stream.type(field, vocabulary: vocabulary, at: clock) { field = carry }
        }
        return field
    }

    // MARK: Alignment

    func testExactLineAlignsOneToOne() {
        let alignment = align("the quick brown fox", "the quick brown fox")
        XCTAssertEqual(alignment.targets, [.typed(0), .typed(1), .typed(2), .typed(3)])
        XCTAssertEqual(alignment.typed, [0, 1, 2, 3])
    }

    func testTyposAndAutocorrectMissesStayPairedWithTheirTarget() {
        // The most valuable drill signal: never thrown away, never shifted.
        XCTAssertEqual(align("the quick brown fox can juno over the fence",
                             "the quick brown fox can jump over the fence").targets[5], .typed(5))
        XCTAssertEqual(align("the wuuxk brown", "the quick brown").targets, [.typed(0), .typed(1), .typed(2)])
        XCTAssertEqual(align("teh quick", "the quick").targets, [.typed(0), .typed(1)])
        XCTAssertEqual(align("i recieve mail", "i receive mail").targets, [.typed(0), .typed(1), .typed(2)])
    }

    func testSkippedMiddleWordDoesNotShiftTheRest() {
        let alignment = align("we should coffee before the meeting tomorrow morning",
                              "we should grab coffee before the meeting tomorrow morning")
        XCTAssertEqual(alignment.targets, [.typed(0), .typed(1), .skipped, .typed(2), .typed(3), .typed(4),
                                           .typed(5), .typed(6), .typed(7)])
    }

    func testAccidentalSpaceInsideAWordDropsOnlyThatWord() {
        let alignment = align("please send me the ad dress when you", "please send me the address when you get a chance",
                              partial: true)
        XCTAssertEqual(alignment.targets[4], .split(4, 5))
        XCTAssertEqual(alignment.targets[5], .typed(6), "\"when\" still lines up with when")
        XCTAssertEqual(alignment.typed[4], nil)
        XCTAssertEqual(alignment.typed[5], nil)
        XCTAssertEqual(Array(alignment.targets[7...]), [.pending, .pending, .pending])
    }

    func testMissedSpaceJoinsTwoTargetsAndDropsThem() {
        let alignment = align("we should grabcoffee before", "we should grab coffee before")
        XCTAssertEqual(alignment.targets, [.typed(0), .typed(1), .joined(2), .joined(2), .typed(3)])
    }

    func testStrayLetterBetweenWordsIsLeftOut() {
        let alignment = align("the x quick brown", "the quick brown")
        XCTAssertEqual(alignment.targets, [.typed(0), .typed(2), .typed(3)])
        XCTAssertEqual(alignment.typed, [0, nil, 1, 2])
    }

    func testHalfTypedLineLeavesTheRestPending() {
        let alignment = align("we should co", "we should grab coffee before", partial: true, lastIsPrefix: true)
        XCTAssertEqual(alignment.targets, [.typed(0), .typed(1), .skipped, .typed(2), .pending])
        XCTAssertEqual(align("", "we should", partial: true).targets, [.pending, .pending])
        XCTAssertEqual(ResearchFlow.similarity("co", "coffee", prefix: true), 1)
        XCTAssertLessThan(ResearchFlow.similarity("co", "coffee"), 0.5)
    }

    // MARK: Line input

    func testDoubleAndLeadingSpacesNeverMakeAWord() {
        var input = ResearchFlow.LineInput(startMS: 0)
        input.update(" ", at: 10)
        XCTAssertTrue(input.tokens.isEmpty, "A keyboard's space before a swipe is no word.")
        input.update(" the", at: 20)
        input.update(" the ", at: 30)
        input.update(" the  ", at: 40)
        input.update(" the  quick ", at: 50)
        XCTAssertEqual(input.tokens.map(\.text), ["the", "quick"])
        XCTAssertEqual(input.tokens[0].endMS, 30, "The second space doesn't move the word's end.")
        XCTAssertEqual(input.tokens[1].startMS, 30)
        XCTAssertTrue(input.tokens.allSatisfy(\.committed))
    }

    func testBackspaceAcrossASpaceReopensTheWord() {
        var input = ResearchFlow.LineInput(startMS: 0)
        var clock = 0.0
        for text in ["a", "ad", "ad ", "ad d", "ad ", "ad", "add", "addr", "address", "address "] {
            clock += 100
            input.update(text, at: clock)
        }
        XCTAssertEqual(input.tokens.count, 1)
        XCTAssertEqual(input.tokens[0].text, "address")
        XCTAssertEqual(input.tokens[0].startMS, 0)
        XCTAssertEqual(input.tokens[0].endMS, 1000, "One window from its first letter to its real space.")
        XCTAssertFalse(input.tokens[0].excluded)
    }

    func testBackspacingAWholeWordGivesTheRetypedWordTheWindow() {
        var input = ResearchFlow.LineInput(startMS: 0)
        input.update("quick ", at: 100)
        input.update("quick brwon", at: 200)
        input.update("quick ", at: 300)
        input.update("quick brown ", at: 400)
        XCTAssertEqual(input.tokens.map(\.text), ["quick", "brown"])
        XCTAssertEqual(input.tokens[1].startMS, 100)
        XCTAssertEqual(input.tokens[1].endMS, 400)
    }

    func testNextSwipeArrivingWithTheSpaceEndsTheWordAtItsLastEdit() {
        // Hex holds a swiped word's space until the next swipe: "the" then "the quick" at once.
        var input = ResearchFlow.LineInput(startMS: 0)
        input.update("the", at: 500)
        input.update("the quick", at: 1_200)
        XCTAssertEqual(input.tokens[0].endMS, 500)
        XCTAssertEqual(input.tokens[1].startMS, 500)
        XCTAssertFalse(input.tokens[1].committed)
    }

    func testEditingBehindTheCursorExcludesWhatItTouches() {
        var input = ResearchFlow.LineInput(startMS: 0)
        input.update("the quick brown ", at: 300)
        input.update("the quack brown ", at: 400)
        XCTAssertEqual(input.tokens.map(\.excluded), [false, true, false])
        input.update("the quack brown fox ", at: 500)
        XCTAssertTrue(input.tokens[3].excluded, "The next word's window holds the edit's touches.")
        input.update("the quack brown fox jumps ", at: 600)
        XCTAssertFalse(input.tokens[4].excluded)
    }

    // MARK: Stream

    func testWholeSentenceWithBackspaceAcrossAFatFingeredSpace() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = makeStream(["the quick brown fox can jump over the fence", "we should grab coffee before the meeting tomorrow morning"])
        var clock = 0.0
        var field = try typeKeys("the quick brown fox can ju ", into: &stream, clock: &clock)
        XCTAssertEqual(stream.lineNumber, 0)
        field = try typeKeys("⌫mp over the fence", into: &stream, field: field, clock: &clock)
        XCTAssertEqual(stream.lineNumber, 0, "Not finished until a space follows the last word.")
        XCTAssertEqual(stream.words, 8)
        field = try typeKeys(" ", into: &stream, field: field, clock: &clock)
        XCTAssertEqual(field, "", "The field clears once per sentence.")
        XCTAssertEqual(stream.lineNumber, 1)
        XCTAssertEqual(stream.line, words("we should grab coffee before the meeting tomorrow morning"))
        XCTAssertEqual(stream.attempts.count, 9)
        XCTAssertEqual(stream.accuracy, 1)
        XCTAssertEqual(stream.attempts.map(\.targetIdx), words("the quick brown fox can jump over the fence").map(vocabulary.index))
        // Windows run end to end: no touch belongs to two words.
        for (previous, next) in zip(stream.attempts, stream.attempts.dropFirst()) {
            XCTAssertEqual(previous.endMS, next.startMS)
        }
        let batch = try XCTUnwrap(stream.takeBatch())
        XCTAssertEqual(batch.count, 9, "A finished sentence leaves as one batch, right away.")
        XCTAssertNil(stream.takeBatch())
    }

    func testSkippedWordIsOmittedAndSpaceAfterTheLastWordStillRollsOn() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = makeStream(["we should grab coffee before the meeting tomorrow morning", "the quick brown fox can jump over the fence"])
        var clock = 0.0
        var field = try typeKeys("we should co", into: &stream, clock: &clock)
        XCTAssertEqual(stream.wordStates().prefix(5), [.matched, .matched, .skipped, .active, .waiting])
        XCTAssertEqual(stream.target, "coffee", "The highlight follows the word actually being typed.")
        field = try typeKeys("ffee before the meeting tomorrow morning ", into: &stream, field: field, clock: &clock)
        XCTAssertEqual(field, "")
        XCTAssertEqual(stream.lineNumber, 1)
        let kept = stream.attempts.map { vocabulary.words[$0.targetIdx] }
        XCTAssertEqual(kept, words("we should coffee before the meeting tomorrow morning"))
        XCTAssertTrue(stream.attempts.allSatisfy { $0.targetIdx == $0.committedIdx }, "No word shifted onto its neighbor.")
    }

    func testTypoIsKeptAndStrayAndSplitWordsAreLeftOut() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = makeStream(["the quick brown fox can jump over the fence", "please send me the address when you get a chance", "the cat jumped onto the couch and fell asleep"])
        var clock = 0.0
        try typeKeys("the x quick brown fox can juno over the fence ", into: &stream, clock: &clock)
        XCTAssertEqual(stream.lineNumber, 1)
        XCTAssertEqual(stream.attempts.count, 9)
        let jump = try XCTUnwrap(stream.attempts.first { $0.targetIdx == vocabulary.index("jump") })
        XCTAssertEqual(jump.committedIdx, 0, "juno is kept as an out-of-vocabulary miss for jump.")
        XCTAssertEqual(stream.matched, 8)

        try typeKeys("please send me the ad dress when you get a chance ", into: &stream, clock: &clock)
        XCTAssertEqual(stream.lineNumber, 2)
        let second = stream.attempts.dropFirst(9).map { vocabulary.words[$0.targetIdx] }
        XCTAssertEqual(second, words("please send me the when you get a chance"))
        XCTAssertTrue(stream.attempts.dropFirst(9).allSatisfy { $0.targetIdx == $0.committedIdx })
    }

    func testReturnFinishesTheSentenceEarly() throws {
        var stream = makeStream(["we should grab coffee before the meeting tomorrow morning", "the quick brown fox can jump over the fence"])
        var clock = 0.0
        let field = try typeKeys("we should\n", into: &stream, clock: &clock)
        XCTAssertEqual(field, "")
        XCTAssertEqual(stream.lineNumber, 1)
        XCTAssertEqual(stream.attempts.count, 2)
        XCTAssertEqual(try typeKeys("\n", into: &stream, clock: &clock), "", "Return on an empty field just clears it.")
        XCTAssertEqual(stream.lineNumber, 1)
    }

    func testWordsTypedPastTheLastWordCarryIntoTheNextLine() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = makeStream(["the quick brown fox can jump over the fence", "we should grab coffee before the meeting tomorrow morning"])
        var clock = 0.0
        var field = try typeKeys("the quick brown fox can jump over the fence", into: &stream, clock: &clock)
        // The next swipe arrives with the space.
        clock += 400
        field = try XCTUnwrap(stream.type(field + " we", vocabulary: vocabulary, at: clock))
        XCTAssertEqual(field, "we")
        XCTAssertEqual(stream.lineNumber, 1)
        XCTAssertEqual(stream.input.tokens.first?.startMS, stream.attempts.last?.endMS)
        XCTAssertEqual(stream.target, "we")
    }

    func testDoneKeepsAHalfTypedLineButNotAnUnfinishedWrongWord() throws {
        var stream = makeStream(["we should grab coffee before the meeting tomorrow morning", "the quick brown fox can jump over the fence"])
        var clock = 0.0
        let vocabulary = try PromptDrill.vocabulary()
        try typeKeys("we should gr", into: &stream, clock: &clock)
        XCTAssertEqual(stream.takeRest(vocabulary: vocabulary).map(\.count), [2])
        XCTAssertEqual(stream.words, 2)

        var exact = makeStream(["we should grab coffee before the meeting tomorrow morning", "the quick brown fox can jump over the fence"])
        try typeKeys("we should grab", into: &exact, clock: &clock)
        XCTAssertEqual(exact.takeRest(vocabulary: vocabulary).map(\.count), [3])
        XCTAssertTrue(exact.takeRest(vocabulary: vocabulary).isEmpty)
    }

    func testWordPackLinesLeaveAsTheyFinish() throws {
        var stream = ResearchFlow.Stream(pack: ResearchFlow.pack("swipe"), split: .train, startMS: 0, seed: 5)
        var clock = 0.0
        var batches: [[PromptDrill.Attempt]] = []
        for _ in 0..<2 {
            XCTAssertEqual(stream.line.count, ResearchFlow.Stream.wordsPerLine)
            try typeKeys(stream.line.joined(separator: " ") + " ", into: &stream, clock: &clock)
            while let batch = stream.takeBatch() { batches.append(batch) }
        }
        XCTAssertEqual(batches.map(\.count), [6, 6])
        XCTAssertEqual(stream.lineNumber, 2)
    }

    func testStreamNeverRunsOutAndUsesOnlyTheChosenSplit() throws {
        let vocabulary = try PromptDrill.vocabulary()
        for candidate in PromptDrill.packs {
            for split in PromptDrill.Split.allCases {
                var stream = ResearchFlow.Stream(pack: candidate, split: split, startMS: 0, seed: 7)
                let allowed = Set(candidate.words(split))
                var seen: Set<String> = []
                let lines = candidate.sentences ? candidate.prompts(split).count * 2
                    : candidate.prompts(split).count * 3 / ResearchFlow.Stream.wordsPerLine + 2
                for step in 0..<lines {
                    XCTAssertTrue(allowed.isSuperset(of: stream.line), "\(candidate.id)/\(split): \(stream.line)")
                    seen.formUnion(stream.line)
                    let number = stream.lineNumber
                    XCTAssertEqual(stream.type(stream.line.joined(separator: " ") + " ", vocabulary: vocabulary,
                                               at: Double(step + 1) * 3_000), "")
                    XCTAssertEqual(stream.lineNumber, number + 1)
                }
                XCTAssertEqual(seen, allowed, "\(candidate.id)/\(split) shows every prompt")
                XCTAssertEqual(stream.accuracy, 1)
            }
        }
    }

    func testWordsPerMinuteRunsFromTheFirstKeystroke() throws {
        var stream = makeStream(["the quick brown fox can jump over the fence", "we should grab coffee before the meeting tomorrow morning"])
        XCTAssertNil(stream.wordsPerMinute)
        var clock = 10_000.0
        // 9 words, 44 keys at 100 ms: the clock starts at the first letter, not at Start.
        try typeKeys("the quick brown fox can jump over the fence ", into: &stream, clock: &clock)
        let minutes = (clock - 10_100) / 60_000
        XCTAssertEqual(stream.wordsPerMinute, Int((9 / minutes).rounded()))
    }
}