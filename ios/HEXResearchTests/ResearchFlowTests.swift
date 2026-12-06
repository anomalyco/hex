import XCTest
@testable import HEXResearch

final class ResearchFlowTests: XCTestCase {
    func testKeyboardStateFollowsLiveSetup() {
        XCTAssertEqual(ResearchFlow.Keyboard(added: false, fullAccess: .unconfirmed), .notAdded)
        XCTAssertEqual(ResearchFlow.Keyboard(added: true, fullAccess: .unconfirmed), .unconfirmed)
        // iOS doesn't always say which keyboards are on: the try box can still confirm it.
        XCTAssertEqual(ResearchFlow.Keyboard(added: nil, fullAccess: .unconfirmed), .unconfirmed)
        XCTAssertEqual(ResearchFlow.Keyboard(added: true, fullAccess: .off), .fullAccessOff)
        XCTAssertEqual(ResearchFlow.Keyboard(added: nil, fullAccess: .on), .ready)
        XCTAssertEqual(ResearchFlow.Keyboard(added: true, fullAccess: .on), .ready)
        // A Full Access "on" outlives the keyboard: iOS listing it as missing wins.
        XCTAssertEqual(ResearchFlow.Keyboard(added: false, fullAccess: .on), .notAdded)
        XCTAssertEqual(ResearchFlow.Keyboard(added: false, fullAccess: .off), .notAdded)
        XCTAssertFalse(ResearchFlow.Keyboard.notAdded.needsTryBox)
        XCTAssertTrue(ResearchFlow.Keyboard.unconfirmed.needsTryBox)
        XCTAssertTrue(ResearchFlow.Keyboard.fullAccessOff.needsTryBox)
        XCTAssertFalse(ResearchFlow.Keyboard.ready.needsTryBox)
    }

    func testChecklistShowsOnlyWhatsMissing() {
        func step(_ keyboard: ResearchFlow.Keyboard, connected: Bool = false,
                  skipKeyboard: Bool = false, skipUpload: Bool = false) -> ResearchFlow.Step {
            ResearchFlow.step(keyboard: keyboard, uploadConnected: connected,
                              skippedKeyboard: skipKeyboard, skippedUpload: skipUpload)
        }
        XCTAssertEqual(step(.notAdded), .keyboard)
        XCTAssertEqual(step(.fullAccessOff, connected: true), .keyboard)
        XCTAssertEqual(step(.ready), .upload)
        XCTAssertEqual(step(.ready, connected: true), .train)
        XCTAssertEqual(step(.ready, skipUpload: true), .train)
        XCTAssertEqual(step(.notAdded, skipKeyboard: true), .upload)
        XCTAssertEqual(step(.unconfirmed, skipKeyboard: true, skipUpload: true), .train)
    }

    func testSpaceOrReturnCommitsTheWord() {
        XCTAssertNil(ResearchFlow.committedWord(""))
        XCTAssertNil(ResearchFlow.committedWord("quic"))
        XCTAssertNil(ResearchFlow.committedWord(" "), "A keyboard's space before a swipe never commits.")
        XCTAssertNil(ResearchFlow.committedWord("  people"))
        XCTAssertEqual(ResearchFlow.committedWord("quick "), "quick")
        XCTAssertEqual(ResearchFlow.committedWord("quick\n"), "quick")
        XCTAssertEqual(ResearchFlow.committedWord(" people "), "people")
        XCTAssertEqual(ResearchFlow.committedWord("camelCase extra"), "camelCase")
        XCTAssertEqual(ResearchFlow.committedWord("mañana "), "mañana")
    }

    func testNextSwipedWordArrivingWithTheSpaceIsKept() {
        XCTAssertNil(ResearchFlow.commitment("quick"))
        XCTAssertEqual(ResearchFlow.commitment("quick ")?.word, "quick")
        XCTAssertEqual(ResearchFlow.commitment("quick ")?.rest, "")
        // Hex's keyboard holds a swiped word's space until the next swipe.
        XCTAssertEqual(ResearchFlow.commitment("quick brown")?.word, "quick")
        XCTAssertEqual(ResearchFlow.commitment("quick brown")?.rest, "brown")
        XCTAssertEqual(ResearchFlow.commitment(" quick \n brown ")?.rest, "brown ")
    }

    private func pack(_ id: String) -> PromptDrill.Pack { ResearchFlow.pack(id) }

    func testSentencesAreTheDefaultPack() {
        XCTAssertEqual(PromptDrill.packs.first?.id, "sentences")
        XCTAssertTrue(PromptDrill.packs[0].sentences)
        XCTAssertEqual(ResearchFlow.pack("removed-pack").id, "sentences")
        XCTAssertEqual(ResearchFlow.pack("swipe").id, "swipe")
    }

    func testSpaceAdvancesWordByWordWithContiguousWindows() throws {
        let vocabulary = try PromptDrill.vocabulary()
        let sentences = pack("sentences").train
        var stream = ResearchFlow.Stream(pack: pack("sentences"), split: .train, startMS: 1000, seed: 1, shuffle: false)
        let first = sentences[0].split(separator: " ").map(String.init)
        XCTAssertEqual(stream.line, first)
        XCTAssertEqual(stream.nextLine, sentences[1].split(separator: " ").map(String.init))
        XCTAssertEqual(stream.target, first[0])
        XCTAssertFalse(stream.commit("  ", vocabulary: vocabulary, at: 1100), "Empty input never ends a word.")
        XCTAssertTrue(stream.attempts.isEmpty)

        XCTAssertTrue(stream.commit(first[0], vocabulary: vocabulary, at: 1500))
        XCTAssertTrue(stream.commit("typo", vocabulary: vocabulary, at: 2100))
        XCTAssertEqual(stream.wordIndex, 2)
        XCTAssertEqual(stream.target, first[2])
        XCTAssertEqual(stream.lineMatches, [true, false])
        XCTAssertEqual(stream.matched, 1)
        XCTAssertEqual(stream.accuracy, 0.5)

        // Each word's window starts where the last one ended, so no touch belongs to two words.
        XCTAssertEqual(stream.attempts[0].startMS, 1000)
        XCTAssertEqual(stream.attempts[0].endMS, 1500)
        XCTAssertEqual(stream.attempts[1].startMS, 1500)
        // Labels come from the committed vocabulary; a free-typed miss is index 0, never a guess.
        XCTAssertEqual(stream.attempts[0].targetIdx, vocabulary.index(first[0]))
        XCTAssertEqual(stream.attempts[0].committedIdx, stream.attempts[0].targetIdx)
        XCTAssertEqual(stream.attempts[1].committedIdx, 0)
    }

    func testLastWordRollsStraightIntoTheNextSentence() throws {
        let vocabulary = try PromptDrill.vocabulary()
        let sentences = pack("sentences").train.map { $0.split(separator: " ").map(String.init) }
        var stream = ResearchFlow.Stream(pack: pack("sentences"), split: .train, startMS: 0, seed: 1, shuffle: false)
        var now = 0.0
        for (offset, word) in sentences[0].enumerated() {
            XCTAssertEqual(stream.lineNumber, 0)
            XCTAssertEqual(stream.wordIndex, offset)
            now += 400
            XCTAssertTrue(stream.commit(word, vocabulary: vocabulary, at: now))
        }
        // No pause, no button: the next sentence is already the line, and a new one waits under it.
        XCTAssertEqual(stream.lineNumber, 1)
        XCTAssertEqual(stream.wordIndex, 0)
        XCTAssertEqual(stream.line, sentences[1])
        XCTAssertEqual(stream.nextLine, sentences[2])
        XCTAssertEqual(stream.target, sentences[1][0])
        XCTAssertTrue(stream.lineMatches.isEmpty)
        XCTAssertTrue(stream.commit(sentences[1][0], vocabulary: vocabulary, at: now + 400))
        XCTAssertEqual(stream.attempts.last?.startMS, now, "The new sentence's first word starts at the old one's end.")
        XCTAssertEqual(stream.words, sentences[0].count + 1)
        XCTAssertEqual(stream.accuracy, 1)
    }

    func testStreamNeverRunsOutAndUsesOnlyTheChosenSplit() throws {
        let vocabulary = try PromptDrill.vocabulary()
        for candidate in PromptDrill.packs {
            for split in PromptDrill.Split.allCases {
                var stream = ResearchFlow.Stream(pack: candidate, split: split, startMS: 0, seed: 7)
                let allowed = Set(candidate.words(split))
                var seen: Set<String> = []
                // Several passes through the deck.
                for step in 0..<(candidate.words(split).count * 3) {
                    let target = stream.target
                    XCTAssertTrue(allowed.contains(target), "\(candidate.id)/\(split): \(target)")
                    seen.insert(target)
                    XCTAssertTrue(stream.commit(target, vocabulary: vocabulary, at: Double(step + 1) * 300))
                }
                XCTAssertEqual(seen, allowed, "\(candidate.id)/\(split) shows every prompt")
                if !candidate.sentences {
                    XCTAssertEqual(stream.line.count, ResearchFlow.Stream.wordsPerLine)
                    XCTAssertEqual(stream.nextLine.count, ResearchFlow.Stream.wordsPerLine)
                }
            }
        }
    }

    func testDeckDealsEveryPromptBeforeRepeating() {
        let items = ["a", "b", "c", "d", "e"]
        var deck = ResearchFlow.Deck(items, seed: 42)
        var previous: String?
        for _ in 0..<20 {
            let pass = (0..<items.count).map { _ in deck.next() }
            XCTAssertEqual(Set(pass), Set(items))
            XCTAssertNotEqual(pass.first, previous, "A new pass never repeats the prompt that just ended the last.")
            previous = pass.last
        }
        var first = ResearchFlow.Deck(items, seed: 9), second = ResearchFlow.Deck(items, seed: 9)
        XCTAssertEqual((0..<12).map { _ in first.next() }, (0..<12).map { _ in second.next() }, "Seeded order is reproducible.")
    }

    func testSentenceBatchesLeaveOnceTheSentenceIsDone() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = ResearchFlow.Stream(pack: pack("sentences"), split: .train, startMS: 0, seed: 3)
        var now = 0.0
        var batches: [[PromptDrill.Attempt]] = []
        var lengths: [Int] = []
        for _ in 0..<5 {
            lengths.append(stream.line.count)
            for _ in stream.line.indices {
                XCTAssertNil(stream.takeBatch(), "Nothing leaves mid-sentence.")
                now += 300
                stream.commit(stream.target, vocabulary: vocabulary, at: now)
            }
            while let batch = stream.takeBatch() { batches.append(batch) }
        }
        // A sentence of up to 8 words is one batch; a longer one goes in pieces of 5 and the rest.
        let expected = lengths.flatMap { $0 <= ResearchFlow.Stream.batchSentenceWords ? [$0] : [5, $0 - 5] }
        XCTAssertEqual(batches.map(\.count), expected)
        XCTAssertEqual(batches.flatMap { $0 }.map(\.endMS), stream.attempts.map(\.endMS))

        // Done mid-sentence: the half-typed sentence still goes.
        stream.commit(stream.target, vocabulary: vocabulary, at: now + 300)
        stream.commit(stream.target, vocabulary: vocabulary, at: now + 600)
        XCTAssertNil(stream.takeBatch())
        XCTAssertEqual(stream.takeRest().map(\.count), [2])
        XCTAssertTrue(stream.takeRest().isEmpty)
    }

    func testWordPackBatchesAreFiveWords() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = ResearchFlow.Stream(pack: pack("swipe"), split: .train, startMS: 0, seed: 5)
        var batches: [[PromptDrill.Attempt]] = []
        for step in 0..<13 {
            stream.commit(stream.target, vocabulary: vocabulary, at: Double(step + 1) * 300)
            while let batch = stream.takeBatch() { batches.append(batch) }
        }
        XCTAssertEqual(batches.map(\.count), [5, 5])
        XCTAssertEqual(stream.takeRest().map(\.count), [3])
    }

    func testWordsPerMinuteRunsFromTheFirstKeystroke() throws {
        let vocabulary = try PromptDrill.vocabulary()
        var stream = ResearchFlow.Stream(pack: pack("core"), split: .train, startMS: 0, seed: 1)
        XCTAssertNil(stream.wordsPerMinute)
        stream.noteInput(at: 10_000)
        stream.noteInput(at: 11_000)
        for step in 1...10 { stream.commit(stream.target, vocabulary: vocabulary, at: 10_000 + Double(step) * 1_200) }
        // 10 words in 12 seconds, counted from the first keystroke, not from Start.
        XCTAssertEqual(stream.wordsPerMinute, 50)
    }

    func testSwipedWordsArrivingTogetherStillAdvanceOneAtATime() throws {
        // Hex's keyboard holds a swiped word's space until the next swipe arrives, so the field
        // reads "the quick" when "quick" lands: "the" commits and "quick" is the next word's start.
        let vocabulary = try PromptDrill.vocabulary()
        var stream = ResearchFlow.Stream(pack: pack("sentences"), split: .train, startMS: 0, seed: 1, shuffle: false)
        var input = "the quick"
        var steps = 0
        while let next = ResearchFlow.commitment(input) {
            XCTAssertTrue(stream.commit(next.word, vocabulary: vocabulary, at: Double(steps + 1) * 500))
            input = next.rest
            steps += 1
        }
        XCTAssertEqual(steps, 1)
        XCTAssertEqual(input, "quick")
        XCTAssertEqual(stream.target, "quick")
        XCTAssertEqual(stream.attempts.map(\.committedIdx), [vocabulary.index("the")])
        input += " brown "
        while let next = ResearchFlow.commitment(input) {
            stream.commit(next.word, vocabulary: vocabulary, at: 2_000)
            input = next.rest
        }
        XCTAssertEqual(stream.attempts.count, 3)
        XCTAssertEqual(stream.target, "fox")
        XCTAssertEqual(stream.accuracy, 1)
    }

    func testReceiverStatusShowsHostAndConfirmedLabelOnly() throws {
        let labeled = try XCTUnwrap(ResearchFlow.Receiver(endpoint: "https://receiver.example/v1/drops/keyboard.touch",
                                                          label: "anomaly-dev"))
        XCTAssertEqual(labeled.host, "receiver.example")
        XCTAssertEqual(labeled.name, "anomaly-dev")
        let manual = try XCTUnwrap(ResearchFlow.Receiver(endpoint: "https://receiver.example/v1/drops/keyboard.touch",
                                                         label: nil))
        XCTAssertEqual(manual.name, "receiver.example")
        XCTAssertEqual(ResearchFlow.Receiver(endpoint: "https://receiver.example/v1/drops/keyboard.touch", label: "")?.name,
                       "receiver.example")
        XCTAssertNil(ResearchFlow.Receiver(endpoint: "not a url", label: "anomaly-dev"))
    }

    func testSentTodayCountsOnlyTheStoredDay() throws {
        XCTAssertEqual(ResearchFlow.sentToday(storedDay: "2026-12-04", count: 3, today: "2026-12-04"), 3)
        XCTAssertEqual(ResearchFlow.sentToday(storedDay: "2026-12-03", count: 3, today: "2026-12-04"), 0)
        XCTAssertEqual(ResearchFlow.sentToday(storedDay: "", count: 0, today: "2026-12-04"), 0)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "UTC"))
        XCTAssertEqual(ResearchFlow.day(Date(timeIntervalSince1970: 0), calendar: calendar), "1970-01-01")
    }

    #if DEBUG
    func testLaunchArgumentsTouchOnlyResearchKeys() throws {
        let name = "research-flow-tests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        defaults.set(true, forKey: ResearchFlow.Key.skippedKeyboard)
        defaults.set("holdout", forKey: ResearchFlow.Key.split)
        defaults.set(false, forKey: ResearchFlow.Key.autoSendDrills)
        defaults.set(true, forKey: "experiments.typingLogs")
        ResearchFlow.applyLaunchArguments(["--research-reset", "--research-skip-upload"], defaults: defaults)
        XCTAssertNil(defaults.object(forKey: ResearchFlow.Key.skippedKeyboard))
        XCTAssertNil(defaults.object(forKey: ResearchFlow.Key.split))
        XCTAssertNil(defaults.object(forKey: ResearchFlow.Key.autoSendDrills), "Auto-send goes back to its default, on.")
        XCTAssertTrue(defaults.bool(forKey: ResearchFlow.Key.skippedUpload))
        XCTAssertTrue(defaults.bool(forKey: "experiments.typingLogs"), "Resetting the checklist never changes logging.")
    }
    #endif
}