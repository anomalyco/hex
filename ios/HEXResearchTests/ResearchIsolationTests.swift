import XCTest
@testable import HEXResearch

/// Hex Research shares Hex's App Group: nothing it reads or writes there may be Hex's.
final class ResearchIsolationTests: XCTestCase {
    private func makeDefaults() -> (UserDefaults, String) {
        let name = "research-isolation-\(UUID().uuidString)"
        addTeardownBlock { UserDefaults.standard.removePersistentDomain(forName: name) }
        return (UserDefaults(suiteName: name)!, name)
    }

    func testTypingLogSwitchIsResearchOwn() {
        let (defaults, _) = makeDefaults()
        XCTAssertEqual(TypingLogSettings.enabledKey, "research.typingLogs")
        XCTAssertEqual(TypingLogStore.folderName, "ResearchTypingLogs")

        // Hex's switch on never turns research logging on.
        defaults.set(true, forKey: "experiments.typingLogs")
        let settings = TypingLogSettings(defaults: defaults)
        XCTAssertFalse(settings.isEnabled)

        // Start training, and turning it off again, never touch Hex's switch.
        settings.isEnabled = true
        XCTAssertTrue(defaults.bool(forKey: "research.typingLogs"))
        settings.isEnabled = false
        XCTAssertEqual(defaults.object(forKey: "experiments.typingLogs") as? Bool, true)
        defaults.removeObject(forKey: "experiments.typingLogs")
        settings.isEnabled = true
        XCTAssertNil(defaults.object(forKey: "experiments.typingLogs"))

        // Hex's once-only turn-off is Hex's: Hex Research neither runs it nor marks it done.
        settings.turnOffOnce()
        XCTAssertTrue(settings.isEnabled)
        XCTAssertNil(defaults.object(forKey: TypingLogSettings.turnedOffKey))
    }

    @MainActor
    func testHexKeyboardsFullAccessNeverMakesResearchLookSetUp() throws {
        let (defaults, _) = makeDefaults()
        let hexOn = try JSONEncoder().encode(KeyboardFullAccessReport(isOn: true, at: 100, launchedAt: 50))
        defaults.set(hexOn, forKey: "keyboard.fullAccessOn")
        defaults.set(100.0, forKey: "keyboard.fullAccessSeenAt")
        defaults.set(100.0, forKey: "keyboard.shownAt")

        let bridge = KeyboardBridge(defaults: defaults)
        XCTAssertNil(bridge.fullAccessOnReport)
        XCTAssertNil(bridge.fullAccessOffReport)
        XCTAssertEqual(bridge.fullAccess(activeSince: 0), .unconfirmed)
        XCTAssertFalse(bridge.isKeyboardShown(now: 101))
        XCTAssertNotEqual(KeyboardBridge.fullAccessDarwinNotification, "anomaly.hex.mobile.keyboard.fullAccess")
    }

    @MainActor
    func testKeyboardBridgeWritesOnlyResearchKeys() {
        let (defaults, name) = makeDefaults()
        let bridge = KeyboardBridge(defaults: defaults)
        bridge.recordFullAccess(KeyboardFullAccessReport(isOn: true, at: 200, launchedAt: 150))
        bridge.recordFullAccess(KeyboardFullAccessReport(isOn: false, at: 300, launchedAt: 150))
        bridge.send(.start, jobID: "job")
        bridge.setModelInstalled(true)
        bridge.publish(.offline)
        bridge.warmDuration = .oneHour
        bridge.style = .polished
        bridge.microphone = .automatic
        bridge.lastInsertedResultID = "result"
        bridge.appMicrophoneAllowed = true
        bridge.lastEmptyDictationAt = 5
        bridge.heldDictation = KeyboardHeldDictation(id: "held", text: "text", heard: nil, document: nil, finishedAt: 1)
        bridge.recordKeyboardShown(at: 1)
        bridge.recordKeyboardHidden(at: 2)
        bridge.recordSuccessfulDictation()

        let keys = defaults.persistentDomain(forName: name)?.keys.sorted() ?? []
        XCTAssertGreaterThanOrEqual(keys.count, 15)
        for key in keys {
            XCTAssertTrue(key.hasPrefix("research."), "\(key) is Hex's")
        }
        XCTAssertNotNil(defaults.data(forKey: "research.keyboard.fullAccessOn"))
        XCTAssertNotNil(defaults.data(forKey: "research.keyboard.fullAccessOff"))
        XCTAssertEqual(KeyboardBridge(defaults: defaults).fullAccessOnReport?.at, 200)
        XCTAssertEqual(KeyboardBridge.fullAccessDarwinNotification, "anomaly.hex.mobile.research.keyboard.fullAccess")
    }

    @MainActor
    func testStaleFullAccessNeverAddsAKeyboardIOSListsAsMissing() {
        let id = KeyboardSetupMonitor.keyboardBundleID
        XCTAssertEqual(id, "anomaly.hex.mobile.research.keyboard")
        func added(_ listed: [String], on: TimeInterval?) -> Bool {
            KeyboardSetupMonitor.researchKeyboardAdded(listed: listed, fullAccessOnAt: on, activeSince: 100)
        }
        XCTAssertTrue(added(["en_US@sw=QWERTY", id], on: nil))
        XCTAssertFalse(added(["en_US@sw=QWERTY", "anomaly.hex.mobile.keyboard"], on: nil), "Hex's keyboard isn't this one")
        XCTAssertFalse(added(["en_US@sw=QWERTY"], on: 50), "an on from before the app came forward")
        XCTAssertTrue(added(["en_US@sw=QWERTY"], on: 150), "the keyboard ran with Full Access just now")
    }
}