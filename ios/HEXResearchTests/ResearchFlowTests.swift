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

    func testRoundAdvancesWordByWordWithContiguousWindows() throws {
        let vocabulary = try PromptDrill.vocabulary()
        let pack = PromptDrill.packs[0]
        var round = ResearchFlow.Round(pack: pack, split: .train, startMS: 1000, order: { $0 })
        XCTAssertEqual(round.prompts, pack.train)
        XCTAssertEqual(round.target, pack.train[0])
        XCTAssertEqual(round.position, 1)
        XCTAssertFalse(round.commit("  ", vocabulary: vocabulary, at: 1100), "Empty input never ends a word.")
        XCTAssertTrue(round.attempts.isEmpty)

        XCTAssertTrue(round.commit(pack.train[0], vocabulary: vocabulary, at: 1500))
        XCTAssertTrue(round.commit("typo", vocabulary: vocabulary, at: 2100))
        XCTAssertEqual(round.target, pack.train[2])
        XCTAssertEqual(round.position, 3)
        for (offset, word) in pack.train.dropFirst(2).enumerated() {
            XCTAssertTrue(round.commit(word, vocabulary: vocabulary, at: 3000 + Double(offset) * 500))
        }
        XCTAssertTrue(round.isFinished)
        XCTAssertNil(round.target)
        XCTAssertEqual(round.position, pack.train.count)
        XCTAssertFalse(round.commit("extra", vocabulary: vocabulary, at: 9000), "A finished round takes no more words.")
        XCTAssertEqual(round.attempts.count, pack.train.count)

        // Each word's window starts where the last one ended, so no touch belongs to two words.
        XCTAssertEqual(round.attempts[0].startMS, 1000)
        XCTAssertEqual(round.attempts[0].endMS, 1500)
        XCTAssertEqual(round.attempts[1].startMS, 1500)
        for (previous, next) in zip(round.attempts, round.attempts.dropFirst()) {
            XCTAssertEqual(previous.endMS, next.startMS)
        }
        // Labels come from the committed vocabulary; a free-typed miss is index 0, never a guess.
        XCTAssertEqual(round.attempts[0].targetIdx, vocabulary.index(pack.train[0]))
        XCTAssertEqual(round.attempts[0].committedIdx, round.attempts[0].targetIdx)
        XCTAssertEqual(round.attempts[1].committedIdx, 0)
    }

    func testRoundsDrawOnlyFromTheChosenSplit() {
        for pack in PromptDrill.packs {
            for split in PromptDrill.Split.allCases {
                let round = ResearchFlow.Round(pack: pack, split: split, startMS: 0)
                XCTAssertEqual(Set(round.prompts), Set(pack.words(split)))
                XCTAssertEqual(round.prompts.count, pack.words(split).count)
            }
        }
        XCTAssertEqual(ResearchFlow.pack("swipe").id, "swipe")
        XCTAssertEqual(ResearchFlow.pack("removed-pack").id, PromptDrill.packs[0].id)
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
        defaults.set(true, forKey: "experiments.typingLogs")
        ResearchFlow.applyLaunchArguments(["--research-reset", "--research-skip-upload"], defaults: defaults)
        XCTAssertNil(defaults.object(forKey: ResearchFlow.Key.skippedKeyboard))
        XCTAssertNil(defaults.object(forKey: ResearchFlow.Key.split))
        XCTAssertTrue(defaults.bool(forKey: ResearchFlow.Key.skippedUpload))
        XCTAssertTrue(defaults.bool(forKey: "experiments.typingLogs"), "Resetting the checklist never changes logging.")
    }
    #endif
}