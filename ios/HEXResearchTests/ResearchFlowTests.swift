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

    private func pack(_ id: String) -> PromptDrill.Pack { ResearchFlow.pack(id) }

    func testSentencesAreTheDefaultPack() {
        XCTAssertEqual(PromptDrill.packs.first?.id, "sentences")
        XCTAssertTrue(PromptDrill.packs[0].sentences)
        XCTAssertEqual(ResearchFlow.pack("removed-pack").id, "sentences")
        XCTAssertEqual(ResearchFlow.pack("swipe").id, "swipe")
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