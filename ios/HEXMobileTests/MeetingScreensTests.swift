import Foundation
import XCTest
@testable import HEX

/// What Meetings' screens work out for themselves: marks in the notes, who talked how much, words
/// found, and the waveform's levels. Every name and line here is made up.
@MainActor
final class MeetingScreensTests: XCTestCase {
    // MARK: - Marks

    func testAMarkIsALineOfItsOwnInTheNotes() {
        XCTAssertEqual(MeetingMarks.adding(532, to: ""), "[8:52] ")
        XCTAssertEqual(MeetingMarks.adding(3_858, to: "Ship on Thursday\n\n"), "Ship on Thursday\n[1:04:18] ")
    }

    func testMarksAreFoundAgainHoweverTheyWereEdited() {
        let notes = "Ship on Thursday\n[1:08] New labels\n• [08:52] Search [1:04:18]\n- [2:03]\n[12] not a time"
        XCTAssertEqual(MeetingMarks.times(in: notes), [68, 532, 3_858, 123])
        let lines = MeetingMarks.lines(in: notes)
        XCTAssertEqual(lines.map(\.seconds), [nil, 68, 532, 123, nil])
        XCTAssertEqual(lines.map(\.text), ["Ship on Thursday", "New labels", "Search [1:04:18]", "", "[12] not a time"])
    }

    func testThePreviewIsTheFirstLineWithWordsOnIt() {
        XCTAssertEqual(MeetingMarks.preview(of: "[0:12] \n\n[8:52] Search is first"), "Search is first")
        XCTAssertNil(MeetingMarks.preview(of: "[0:12] \n"))
        var meeting = meeting([line(0, 1_000, "s1", "Good morning.")])
        XCTAssertEqual(meeting.preview, "Good morning.")
        meeting.notes = "Two things today"
        XCTAssertEqual(meeting.preview, "Two things today")
    }

    func testMarkingWritesTheClockIntoTheNotesOnlyWhileRecording() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("MeetingScreensTests-\(UUID().uuidString)")
        let suite = "MeetingScreensTests-\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer {
            try? FileManager.default.removeItem(at: folder)
            defaults.removePersistentDomain(forName: suite)
            MeetingMicrophoneHold.isHeld = false
        }
        let controller = MeetingsController(
            dictation: nil, microphone: SilentMicrophone(), folder: MeetingFolder(root: folder),
            settings: MeetingSettings(defaults: defaults), sync: MeetingSyncFolder(defaults: defaults),
            engines: .init(transcribe: { _, _, _ in (MeetingTranscriber.Output(words: [], warnings: []), nil) }, label: { _, _ in [] })
        )
        let started = await controller.start()
        let id = try XCTUnwrap(started)
        controller.setNotes("Agenda", id)
        controller.mark(id)
        XCTAssertEqual(controller.meeting(id)?.notes, "Agenda\n[0:00] ")
        XCTAssertFalse(controller.canListen(id), "Nothing plays while a meeting has the microphone")
        XCTAssertNotNil(controller.problem(id))
        controller.stop()
        controller.mark(id)
        XCTAssertEqual(controller.meeting(id)?.notes, "Agenda\n[0:00] ")
        XCTAssertTrue(controller.canListen(id))
        XCTAssertNil(controller.problem(id))
    }

    // MARK: - Who talked

    func testSharesAddUpToAHundred() {
        let shares = MeetingTalk.shares(meeting([
            line(0, 1_000, "s1"), line(1_000, 2_000, "s2"), line(2_000, 3_000, "s3"), line(3_500, 3_500, "s1"),
        ]))
        XCTAssertEqual(shares.map(\.percent), [34, 33, 33])
        XCTAssertEqual(shares.map(\.turns), [2, 1, 1])
        XCTAssertEqual(MeetingTalk.shares(meeting([])).map(\.percent), [0, 0, 0])
    }

    func testLinesInARowAreOneTurnAndOneStretch() {
        let lines = [line(0, 10_000, "s1"), line(10_100, 20_000, "s1"), line(30_000, 40_000, "s1"), line(40_000, 50_000, "s2")]
        XCTAssertEqual(MeetingTalk.shares(meeting(lines)).map(\.turns), [1, 1, 0])
        XCTAssertEqual(MeetingTalk.stretches(lines, durationMS: 100_000), [
            .init(speaker: "s1", start: 0, end: 0.2), .init(speaker: "s1", start: 0.3, end: 0.4), .init(speaker: "s2", start: 0.4, end: 0.5),
        ])
        XCTAssertEqual(MeetingTalk.line(at: 25_000, in: lines), 1)
        XCTAssertNil(MeetingTalk.line(at: -1, in: lines))
    }

    // MARK: - Finding words

    func testFindIgnoresCaseAndAccents() {
        let lines = [line(0, 1, "s1", "Thursday, then. thursday!"), line(1, 2, "s2", "The café on Thursday")]
        XCTAssertEqual(MeetingFind.matches("Thursday", in: lines), [.init(line: 0, order: 0), .init(line: 0, order: 1), .init(line: 1, order: 0)])
        XCTAssertEqual(MeetingFind.matches("cafe", in: lines), [.init(line: 1, order: 0)])
        XCTAssertTrue(MeetingFind.matches("  ", in: lines).isEmpty)
    }

    // MARK: - Clocks

    func testClocks() {
        XCTAssertEqual(MeetingClock.text(0), "00:00")
        XCTAssertEqual(MeetingClock.text(532), "08:52")
        XCTAssertEqual(MeetingClock.text(3_858), "1:04:18")
        XCTAssertEqual(MeetingFormat.moment(2_900), "0:02")
        XCTAssertEqual(MeetingFormat.moment(3_852_000), "1:04:12")
    }

    // MARK: - The waveform

    func testTheScopeKeepsTheRecordingsOwnTime() {
        let scope = MeetingScope()
        XCTAssertEqual(scope.levels(endingAt: 0, step: 0.1, count: 4), [0, 0, 0, 0])
        for _ in 0 ..< 20 { feed(scope, amplitude: 40, seconds: 0.1) }
        for _ in 0 ..< 10 { feed(scope, amplitude: 9_000, seconds: 0.1) }
        XCTAssertEqual(scope.reading.seconds, 3, accuracy: 0.001)
        XCTAssertGreaterThan(scope.levels(endingAt: 2.8, step: 0.1, count: 1)[0], 0.5)
        XCTAssertLessThan(scope.levels(endingAt: 1.5, step: 0.1, count: 1)[0], 0.2)
        scope.reset()
        XCTAssertEqual(scope.reading.seconds, 0)
        XCTAssertEqual(scope.levels(endingAt: 2.8, step: 0.1, count: 1), [0])
    }

    func testTheClockFollowsTheMicrophoneWithoutJumpingBack() {
        let clock = MeetingScopeClock()
        clock.advance(to: 100, reading: .init(seconds: 5, heardAt: 100), isRunning: true)
        var last = clock.time
        // Samples come in every tenth of a second; frames twelve times as often.
        for frame in 1 ... 240 {
            let now = 100 + Double(frame) / 120
            let burst = (Double(frame) / 12).rounded(.down) / 10
            clock.advance(to: now, reading: .init(seconds: 5 + burst, heardAt: 100 + burst), isRunning: true)
            XCTAssertGreaterThanOrEqual(clock.time, last)
            XCTAssertLessThan(clock.time - last, 0.03)
            last = clock.time
        }
        XCTAssertEqual(clock.time, 7, accuracy: 0.25)
        for frame in 1 ... 240 { clock.advance(to: 102 + Double(frame) / 120, reading: .init(seconds: 7, heardAt: 102), isRunning: false) }
        XCTAssertEqual(clock.time, 7, accuracy: 0.01)
        XCTAssertEqual(clock.calm, 1, accuracy: 0.01)
    }

    func testAnOverviewFitsAnyRecording() {
        XCTAssertEqual(MeetingScope.overview([], count: 3), [0, 0, 0])
        XCTAssertEqual(MeetingScope.overview([0.1], count: 3), [1, 1, 1])
        let levels = MeetingScope.overview([0, 0, 0.1, 0.1, 0.4, 0.4], count: 3)
        XCTAssertEqual(levels[0], 0)
        XCTAssertEqual(levels[1], 0.5, accuracy: 0.001)
        XCTAssertEqual(levels[2], 1, accuracy: 0.001)

        var talk = [Float](repeating: 0.1, count: 100)
        talk[40] = 1
        let slammed = MeetingScope.overview(talk, count: 100)
        XCTAssertEqual(slammed[40], 1)
        XCTAssertEqual(slammed[41], 1, accuracy: 0.001, "one slammed door doesn't flatten the talk")
    }

    // MARK: - Helpers

    private func line(_ start: Int64, _ end: Int64, _ speaker: String, _ text: String = "Yes.") -> MeetingLine {
        MeetingLine(startMS: start, endMS: end, text: text, speaker: speaker)
    }

    private func meeting(_ lines: [MeetingLine]) -> Meeting {
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        var manifest = MeetingManifest(id: MeetingManifest.newID(at: date, random: 7), title: "Product sync", titleSource: .user, createdAt: date)
        manifest.speakers = [.voice(1), .voice(2), .voice(3)]
        return Meeting(manifest: manifest, lines: lines)
    }

    private func feed(_ scope: MeetingScope, amplitude: Int16, seconds: Double) {
        let samples = (0 ..< Int(seconds * Double(MeetingWAV.sampleRate))).map { $0 % 100 < 50 ? amplitude : -amplitude }
        samples.withUnsafeBufferPointer { scope.add($0) }
    }
}

@MainActor
private final class SilentMicrophone: MeetingMicrophone {
    var onEvent: ((AudioSystemEvent) -> Void)?
    func requestPermission() async -> Bool { true }
    func start(_ sink: @escaping @Sendable (UnsafeBufferPointer<Int16>) -> Void) throws {}
    func stop() {}
    func release() {}
}