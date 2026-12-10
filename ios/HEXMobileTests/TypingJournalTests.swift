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

    private func sampleKey(_ letter: String = "a") -> KeyboardKey {
        KeyboardKey(
            kind: .character(letter),
            row: 1,
            frame: CGRect(x: 0, y: 0, width: 32, height: 42),
            hitFrame: CGRect(x: 0, y: 0, width: 32, height: 42),
            label: letter
        )
    }

    private func sampleDictationFix() -> DictationEditResult {
        DictationEditResult(
            outcome: .edited,
            pairs: [DictationEditPair(kind: .substituted, heard: "cloud", inserted: "cloud", meant: "Claude")],
            wordCount: 5,
            changedWordCount: 1
        )
    }

    func testRapidCorrectionsAndTapBatchesCoalesceIntoOneBackgroundWrite() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        let journal = TypingJournal(directory: directory, settings: settings, saveInterval: 0.15)
        let key = sampleKey()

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

    func testRemoveTypingFixRemovesOnlyTargetPairAndPreservesOtherLearning() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        settings.learnsPerLanguage = true
        let journal = TypingJournal(directory: directory, settings: settings, saveInterval: 60)
        let key = sampleKey()

        for _ in 0 ..< 12 {
            journal.recordTap(on: key, at: CGPoint(x: 19, y: 22))
        }
        journal.record(.retyped, typed: "yuja", final: "yuma", language: "en")
        journal.record(.picked, typed: "yuja", final: "yuma", language: "en")
        journal.record(.retyped, typed: "Meducino", final: "Mendocino", language: "en")
        journal.record(.retyped, typed: "Meducino", final: "Mendocino", language: "en")
        // Rejections (including one sharing the same words) are not typing fixes and must stay intact.
        journal.record(.undone, typed: "the", final: "teh", language: "en")
        journal.record(.keptTyped, typed: "yuja", final: "yuma", language: "en")
        journal.recordDictation(sampleDictationFix(), language: "en-US")
        journal.recordDictation(sampleDictationFix(), language: "en-US")
        journal.flush()

        XCTAssertEqual(
            journal.typingLearning(for: .english).typos,
            ["yuja": "yuma", "meducino": "Mendocino"]
        )
        XCTAssertEqual(
            TypingJournal.load(from: url).typingFixes,
            [
                TypingJournalFix(typed: "Meducino", final: "Mendocino", count: 2),
                TypingJournalFix(typed: "yuja", final: "yuma", count: 2),
            ]
        )

        TypingJournal.removeTypingFix(typed: "yuja", final: "yuma", in: directory, settings: settings)

        let stored = TypingJournal.load(from: url)
        XCTAssertEqual(
            stored.typingFixes,
            [TypingJournalFix(typed: "Meducino", final: "Mendocino", count: 2)]
        )
        XCTAssertEqual(stored.tapCount, 12, "per-key tap stats stay intact")
        XCTAssertEqual(stored.dictationOutcomes.count, 2, "dictation outcomes stay intact")
        XCTAssertEqual(
            TypingJournal.storedDictationCorrections(settings: settings, directory: directory, language: "en-US"),
            [DictationCorrection(heard: "cloud", meant: "Claude")],
            "dictation fixes stay intact"
        )
        XCTAssertEqual(
            stored.corrections.filter { $0.kind == .undone || $0.kind == .keptTyped }.count,
            2,
            "rejected autocorrections stay intact"
        )
        XCTAssertEqual(TypingLearning.derive(from: stored.corrections).typos, ["meducino": "Mendocino"])
        XCTAssertEqual(TypingLearning.derive(from: stored.corrections).rejected, ["teh", "yuma"])
        XCTAssertEqual(journal.typingLearning.typos, ["meducino": "Mendocino"])
        XCTAssertEqual(journal.typingLearning(for: .english).typos, ["meducino": "Mendocino"])
    }

    func testUpdateTypingFixUpdatesSpellingKeepsEditedPairTeachingAndIgnoresInvalidEdits() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        settings.learnsPerLanguage = true
        let journal = TypingJournal(directory: directory, settings: settings, saveInterval: 60)

        journal.record(.retyped, typed: "Meducino", final: "Menducino", language: "en")
        journal.record(.retyped, typed: "Meducino", final: "Menducino", language: "en")
        // Editing a retyped slip to a non-neighbour replacement ("yuja" -> "yuzu", not an `isSlip`)
        // must remain a valid teaching pair so it neither vanishes from insights nor stops teaching.
        journal.record(.retyped, typed: "yuja", final: "yuma", language: "en")
        journal.record(.retyped, typed: "yuja", final: "yuma", language: "en")
        // Editing an autocorrected pair promotes it so `TypingLearning` learns the user's spelling.
        journal.record(.autocorrected, typed: "bonjor", final: "bonjur", language: "fr")
        journal.record(.autocorrected, typed: "bonjor", final: "bonjur", language: "fr")
        journal.flush()

        TypingJournal.updateTypingFix(
            fromTyped: "Meducino",
            fromFinal: "Menducino",
            toTyped: "  Meducino ",
            toFinal: " Mendocino\n",
            in: directory,
            settings: settings
        )
        XCTAssertFalse(TypingLearning.isSlip(typed: "yuja", final: "yuzu"))
        TypingJournal.updateTypingFix(
            fromTyped: "yuja",
            fromFinal: "yuma",
            toTyped: "yuja",
            toFinal: "yuzu",
            in: directory,
            settings: settings
        )
        TypingJournal.updateTypingFix(
            fromTyped: "bonjor",
            fromFinal: "bonjur",
            toTyped: "bonjor",
            toFinal: "bonjour",
            in: directory,
            settings: settings
        )

        let stampAfterValidEdits = settings.editedAt
        XCTAssertGreaterThan(stampAfterValidEdits, 0)

        // Empty, identical `toTyped == toFinal`, unchanged, and unknown pairs are all no-ops.
        TypingJournal.updateTypingFix(
            fromTyped: "Meducino",
            fromFinal: "Mendocino",
            toTyped: "   ",
            toFinal: "Mendocino",
            in: directory,
            settings: settings
        )
        TypingJournal.updateTypingFix(
            fromTyped: "Meducino",
            fromFinal: "Mendocino",
            toTyped: "Mendocino",
            toFinal: "Mendocino",
            in: directory,
            settings: settings
        )
        TypingJournal.updateTypingFix(
            fromTyped: "Meducino",
            fromFinal: "Mendocino",
            toTyped: "Meducino",
            toFinal: "Mendocino",
            in: directory,
            settings: settings
        )
        TypingJournal.updateTypingFix(
            fromTyped: "missing",
            fromFinal: "pair",
            toTyped: "missing",
            toFinal: "fixed",
            in: directory,
            settings: settings
        )
        XCTAssertEqual(settings.editedAt, stampAfterValidEdits, "invalid or unchanged edits perform no write")

        let stored = TypingJournal.load(from: url)
        XCTAssertEqual(
            stored.typingFixes,
            [
                TypingJournalFix(typed: "Meducino", final: "Mendocino", count: 2),
                TypingJournalFix(typed: "bonjor", final: "bonjour", count: 2),
                TypingJournalFix(typed: "yuja", final: "yuzu", count: 2),
            ]
        )
        XCTAssertEqual(
            TypingLearning.derive(from: stored.corrections).typos,
            [
                "meducino": "Mendocino",
                "bonjor": "bonjour",
                "yuja": "yuzu",
            ]
        )
        XCTAssertEqual(
            journal.typingLearning(for: .english).typos,
            ["meducino": "Mendocino", "yuja": "yuzu"]
        )
        XCTAssertEqual(
            journal.typingLearning(for: .french).typos,
            ["bonjor": "bonjour"]
        )
    }

    func testRunningKeyboardWithPendingTapsPicksUpEditsWithoutClobberingDiskOnFlush() {
        let url = directory.appendingPathComponent(TypingJournal.fileName)
        let keyboard = TypingJournal(directory: directory, settings: settings, saveInterval: 60)
        let key = sampleKey()

        for _ in 0 ..< 10 {
            keyboard.recordTap(on: key, at: CGPoint(x: 17, y: 20))
        }
        keyboard.record(.retyped, typed: "yuja", final: "yuma", language: "en")
        keyboard.record(.retyped, typed: "yuja", final: "yuma", language: "en")
        keyboard.record(.retyped, typed: "Meducino", final: "Menducino", language: "en")
        keyboard.record(.retyped, typed: "Meducino", final: "Menducino", language: "en")
        keyboard.flush()

        // 1. Sub-threshold pending taps (`unsavedTaps < 40`, `needsSave == false`) in the running keyboard.
        for _ in 0 ..< 15 {
            keyboard.recordTap(on: key, at: CGPoint(x: 17, y: 20))
        }
        TypingJournal.removeTypingFix(typed: "yuja", final: "yuma", in: directory, settings: settings)

        XCTAssertEqual(keyboard.typingLearning.typos, ["meducino": "Menducino"])
        XCTAssertEqual(keyboard.current.tapCount, 25)

        keyboard.flush()
        var stored = TypingJournal.load(from: url)
        XCTAssertEqual(stored.tapCount, 25, "pending taps merge cleanly on flush")
        XCTAssertEqual(
            stored.typingFixes,
            [TypingJournalFix(typed: "Meducino", final: "Menducino", count: 2)],
            "removed fix is never resurrected by a subsequent keyboard flush"
        )

        // 2. Batch-threshold pending taps (`unsavedTaps >= 40`, `needsSave == true` with debounce armed).
        for _ in 0 ..< 50 {
            keyboard.recordTap(on: key, at: CGPoint(x: 17, y: 20))
        }
        TypingJournal.updateTypingFix(
            fromTyped: "Meducino",
            fromFinal: "Menducino",
            toTyped: "Meducino",
            toFinal: "Mendocino",
            in: directory,
            settings: settings
        )

        XCTAssertEqual(keyboard.typingLearning.typos, ["meducino": "Mendocino"])
        keyboard.flush()

        stored = TypingJournal.load(from: url)
        XCTAssertEqual(stored.tapCount, 75)
        XCTAssertEqual(
            stored.typingFixes,
            [TypingJournalFix(typed: "Meducino", final: "Mendocino", count: 2)],
            "edited fix stays updated after a queued keyboard tap batch flushes"
        )
    }
}
