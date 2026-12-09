import UIKit
import XCTest
@testable import HEX

@MainActor
final class TypingJournalPersistenceTests: XCTestCase {
    private var directory: URL!
    private var suiteName: String!
    private var defaults: UserDefaults!
    private var settings: TypingJournalSettings!

    override func setUp() async throws {
        directory = FileManager.default.temporaryDirectory.appendingPathComponent("journal-persist-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        suiteName = "TypingJournalPersistenceTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
        settings = TypingJournalSettings(defaults: defaults)
        settings.isEnabled = true
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: directory)
        defaults.removePersistentDomain(forName: suiteName)
    }

    func testRapidCorrectionsAndTapBatchesCoalesceIntoOneBackgroundWrite() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        let journal = TypingJournal(directory: directory, settings: settings, saveInterval: 0.15)
        let key = KeyboardKey(
            kind: .character("a"),
            row: 1,
            frame: CGRect(x: 0, y: 0, width: 32, height: 42),
            hitFrame: CGRect(x: 0, y: 0, width: 32, height: 42),
            label: "a"
        )

        for index in 0 ..< 25 {
            journal.record(.autocorrected, typed: "teh\(index)", final: "the\(index)", language: "en")
        }
        for _ in 0 ..< 50 {
            journal.recordTap(on: key, at: CGPoint(x: 18, y: 21))
        }

        // In-memory learning updates synchronously without blocking the main actor on disk I/O.
        XCTAssertEqual(journal.current.corrections.count, 25)
        XCTAssertEqual(journal.current.tapCount, 50)
        XCTAssertEqual(journal.writeCount, 0)
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))

        let coalesced = expectation(description: "coalesced background write finished")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { coalesced.fulfill() }
        wait(for: [coalesced], timeout: 2)

        XCTAssertEqual(journal.writeCount, 1, "25 corrections and 50 taps in one window coalesce into one write")
        let stored = TypingJournal.load(from: url)
        XCTAssertEqual(stored.corrections.count, 25)
        XCTAssertEqual(stored.tapCount, 50)
    }

    func testFlushPersistsImmediatelyCancelsPendingTimerAndSkipsCleanJournal() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        let journal = TypingJournal(directory: directory, settings: settings, saveInterval: 0.25)

        journal.record(.retyped, typed: "wrod", final: "word", language: "en")
        journal.record(.retyped, typed: "wrod", final: "word", language: "en")
        XCTAssertEqual(journal.writeCount, 0)
        XCTAssertTrue(TypingJournal.load(from: url).isEmpty)

        journal.flush()
        XCTAssertEqual(journal.writeCount, 1)
        XCTAssertEqual(TypingJournal.load(from: url).corrections.count, 2)

        // A second flush when clean performs zero disk writes.
        journal.flush()
        XCTAssertEqual(journal.writeCount, 1)

        // The cancelled debounce timer does not fire a duplicate write later.
        let quiet = expectation(description: "cancelled timer stays quiet")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { quiet.fulfill() }
        wait(for: [quiet], timeout: 2)
        XCTAssertEqual(journal.writeCount, 1)
    }

    func testLifecycleBackgroundNotificationFlushesPendingEdits() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        let journal = TypingJournal(directory: directory, settings: settings, saveInterval: 60)

        journal.record(.picked, typed: "bonjor", final: "bonjour", language: "fr")
        XCTAssertEqual(journal.writeCount, 0)
        XCTAssertTrue(TypingJournal.load(from: url).isEmpty)

        NotificationCenter.default.post(name: .NSExtensionHostDidEnterBackground, object: nil)
        XCTAssertEqual(journal.writeCount, 1)
        XCTAssertEqual(TypingJournal.load(from: url).corrections.map(\.final), ["bonjour"])
    }
}
