import Foundation
import XCTest
@testable import HEX

/// Labs › Meetings. Every name and line here is made up.
@MainActor
final class MeetingTests: XCTestCase {
    private var scratch: URL!
    private var defaults: UserDefaults!
    private var suite = ""

    override func setUp() async throws {
        scratch = FileManager.default.temporaryDirectory.appendingPathComponent("MeetingTests-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: scratch, withIntermediateDirectories: true)
        suite = "MeetingTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: scratch)
        defaults.removePersistentDomain(forName: suite)
        MeetingMicrophoneHold.isHeld = false
    }

    // MARK: - Labs

    func testMeetingsIsOffUntilTurnedOn() {
        let settings = MeetingSettings(defaults: defaults)
        XCTAssertFalse(settings.isEnabled)
        XCTAssertTrue(settings.labelsAutomatically)
        XCTAssertTrue(settings.keepsAudio)
        XCTAssertFalse(settings.syncsAudio, "Audio stays on the iPhone unless asked for")
        settings.isEnabled = true
        XCTAssertTrue(MeetingSettings(defaults: defaults).isEnabled)
    }

    // MARK: - Bundle

    func testBundleRoundTrips() throws {
        let folder = MeetingFolder(root: scratch)
        var meeting = labelled()
        meeting.notes = "Ship Thursday"
        try folder.save(meeting)
        let loaded = try XCTUnwrap(folder.load(meeting.id))
        XCTAssertEqual(loaded.manifest, meeting.manifest)
        XCTAssertEqual(loaded.lines.map(\.text), meeting.lines.map(\.text))
        XCTAssertEqual(loaded.lines.map(\.speaker), meeting.lines.map(\.speaker))
        XCTAssertEqual(loaded.notes, "Ship Thursday")
        XCTAssertEqual(folder.loadAll().map(\.id), [meeting.id])
    }

    func testIDsAndTitles() throws {
        let date = Date(timeIntervalSince1970: 1_800_000_000.123)
        XCTAssertEqual(MeetingManifest.newID(at: date, random: 0xAB), "1800000000123-000000ab")
        let title = MeetingManifest.defaultTitle(at: date, locale: Locale(identifier: "en_US"), timeZone: TimeZone(identifier: "UTC")!)
        XCTAssertEqual(title, "Meeting · 8:00 AM")
    }

    /// The fields desktop Hex can't read a manifest without, under its names (`src/meeting.rs`).
    func testManifestHasWhatDesktopNeeds() throws {
        let json = try object(MeetingCodec.encode(labelled().manifest))
        XCTAssertEqual(json["schema_version"] as? Int, 1)
        XCTAssertEqual(json["status"] as? String, "complete")
        XCTAssertEqual(json["title_source"] as? String, "user")
        XCTAssertNotNil(json["created_at_ms"] as? Int)
        for (key, file) in [("system", "system.wav"), ("microphone", "microphone.wav")] {
            let track = try XCTUnwrap(json[key] as? [String: Any])
            XCTAssertEqual(track["file"] as? String, file)
            XCTAssertNotNil(track["samples"] as? Int)
            XCTAssertNotNil(track["dropped_packets"] as? Int)
        }
        XCTAssertNil(json["notes"], "Desktop keeps its own notes object there")
        let speakers = try XCTUnwrap(json["speakers"] as? [[String: Any]])
        XCTAssertEqual(speakers.map { $0["id"] as? String }, ["s1", "s2"])
        XCTAssertEqual(speakers.map { $0["from"] as? String }, ["voice", "voice"])
        XCTAssertEqual(speakers.map { $0["voice"] as? Int }, [1, 2])
    }

    func testReadsDesktopManifest() throws {
        let manifest = try MeetingCodec.manifest(from: Data("""
        {"schema_version":1,"id":"1800000000123-0a1b2c3d","title":"Design review","status":"complete",
         "created_at_ms":1800000000123,"ended_at_ms":1800000060123,"duration_ms":60000,
         "system":{"file":"system.wav","sample_rate":48000,"first_pts_us":null,"samples":10,"dropped_packets":0,"gaps":[]},
         "microphone":{"file":"microphone.wav","sample_rate":48000,"samples":10,"dropped_packets":1},
         "error":null,"notes":{"title":"Review","summary":"x"},"tags":["work"],"title_source":"calendar",
         "speakers":[{"id":"s1","name":"Maya","from":"calendar"},{"id":"s2","name":"Speaker 2","voice":2,"from":"voice"}]}
        """.utf8))
        XCTAssertEqual(manifest.titleSource, .calendar)
        XCTAssertEqual(manifest.speakers.map(\.name), ["Maya", "Speaker 2"])
        XCTAssertFalse(manifest.imported)
    }

    /// Blood Hex writes the time zone, and every optional field as null.
    func testReadsBloodManifest() throws {
        let manifest = try MeetingCodec.manifest(from: Data("""
        {"schema_version":1,"id":"1800000000123-0a1b2c3d","title":"Meeting","status":"interrupted","created_at_ms":1800000000123,
         "created_tz_offset_secs":-14400,"ended_at_ms":null,"duration_ms":null,
         "system":{"file":"system.wav","sample_rate":null,"samples":0,"dropped_packets":0,"gaps":[],"warning":null},
         "microphone":{"file":"microphone.wav","sample_rate":16000,"samples":0,"dropped_packets":0,"gaps":[],"warning":null},
         "title_source":null,"chapters":[],"retention_applies":true,"audio_removed_at_ms":null,"imported":false,"speakers":[]}
        """.utf8))
        XCTAssertEqual(manifest.status, .interrupted)
        XCTAssertEqual(manifest.createdTZOffsetSeconds, -14_400)
        XCTAssertNil(manifest.durationMS)
    }

    func testEveryTranscriptLineEndsInANewline() throws {
        let data = try MeetingCodec.encode(labelled().lines)
        XCTAssertEqual(data.last, 0x0A)
        XCTAssertEqual(MeetingCodec.lines(from: data), labelled().lines)
        XCTAssertEqual(MeetingCodec.lines(from: data + Data(#"{"source":"mic"#.utf8)).count, 2, "A torn last line is left out")
    }

    /// Desktop calls everything on the microphone You.
    func testOnlyYouStaysOnTheMicrophoneTrack() {
        var speakers = labelled().manifest.speakers
        let lines = labelled().lines
        XCTAssertEqual(MeetingCodec.tracked(lines, speakers: speakers).map(\.source), [.system, .system])
        speakers[0] = speakers[0].renamed("you")
        XCTAssertEqual(speakers[0].name, "You")
        XCTAssertEqual(MeetingCodec.tracked(lines, speakers: speakers).map(\.source), [.microphone, .system])
        XCTAssertEqual(MeetingCodec.tracked(lines, speakers: []).map(\.source), [.microphone, .microphone])
    }

    func testMarkdownPutsNotesAboveTheTranscript() {
        var meeting = labelled()
        XCTAssertEqual(meeting.markdown, """
        # Product sync

        **00:02 Speaker 1**  Shall we ship on Thursday?

        **1:01:07 Speaker 2**  If the export fix lands.

        """)
        meeting.notes = "  Ask Maya\n"
        XCTAssertTrue(meeting.markdown.hasPrefix("# Product sync\n\n## Notes\n\nAsk Maya\n\n## Transcript\n\n**00:02"))
    }

    // MARK: - Recording

    func testWriterFinishesItsHeader() throws {
        let url = scratch.appendingPathComponent("microphone.wav")
        let writer = try MeetingWAVWriter(url: url)
        append(16_000, to: writer)
        append(800, to: writer)
        XCTAssertEqual(writer.close(), 16_800)
        try assertWAV(url, samples: 16_800)
        XCTAssertEqual(try MeetingWAV.read(url, samples: 15_999 ..< 16_001), [1200, 1200])
    }

    func testRepairFitsTheHeaderAfterACrash() throws {
        let url = scratch.appendingPathComponent("microphone.wav")
        // What a kill leaves: the header from the start, more audio than it says, half a sample.
        try (MeetingWAV.header(dataBytes: 0) + Data(repeating: 7, count: 32_001)).write(to: url)
        XCTAssertEqual(try MeetingWAV.repair(url), 16_000)
        try assertWAV(url, samples: 16_000)
    }

    func testPausesAreLeftOutOfTheRecordingAndItsClock() throws {
        let microphone = FakeMicrophone()
        let recorder = MeetingRecorder(microphone: microphone)
        let url = scratch.appendingPathComponent("microphone.wav")
        try recorder.start(at: url)
        microphone.say(16_000)
        recorder.pause()
        XCTAssertEqual(recorder.state, .paused(.user))
        XCTAssertFalse(microphone.isRunning)
        XCTAssertEqual(recorder.seconds, 1)
        try assertWAV(url, samples: 16_000)
        microphone.say(16_000)
        try recorder.resume()
        microphone.say(32_000)
        XCTAssertEqual(recorder.stop(), 48_000)
        XCTAssertTrue(microphone.isReleased)
        try assertWAV(url, samples: 48_000)
    }

    func testACallPausesAndGoesOnUnlessThePersonHadPaused() throws {
        let microphone = FakeMicrophone()
        let recorder = MeetingRecorder(microphone: microphone)
        try recorder.start(at: scratch.appendingPathComponent("microphone.wav"))
        microphone.onEvent?(.interruptionBegan)
        XCTAssertEqual(recorder.state, .paused(.interruption))
        microphone.onEvent?(.interruptionEnded(shouldResume: true))
        XCTAssertEqual(recorder.state, .recording)
        recorder.pause()
        microphone.onEvent?(.interruptionBegan)
        microphone.onEvent?(.interruptionEnded(shouldResume: true))
        XCTAssertEqual(recorder.state, .paused(.user))
        _ = recorder.stop()
    }

    func testAnUnpluggedMicrophoneStartsTheNextOne() throws {
        let microphone = FakeMicrophone()
        let recorder = MeetingRecorder(microphone: microphone)
        try recorder.start(at: scratch.appendingPathComponent("microphone.wav"))
        microphone.say(1_600)
        microphone.onEvent?(.routeOldDeviceUnavailable(lostInput: true))
        XCTAssertEqual(microphone.starts, 2)
        microphone.say(1_600)
        XCTAssertEqual(recorder.stop(), 3_200)
    }

    func testAMeetingLeftByACrashWaitsToBeTranscribed() throws {
        let folder = MeetingFolder(root: scratch)
        let left = started("Design review")
        try folder.save(left)
        try (MeetingWAV.header(dataBytes: 0) + Data(count: 64_000)).write(to: folder.audio(left.id))
        let empty = started("Nothing", at: 1_800_000_100)
        try folder.save(empty)
        var done = labelled(at: 1_800_000_200)
        done.manifest.status = .transcribing
        try folder.save(done)

        folder.recover()

        let recovered = try XCTUnwrap(folder.load(left.id))
        XCTAssertEqual(recovered.manifest.status, .interrupted)
        XCTAssertEqual(recovered.manifest.durationMS, 2_000)
        XCTAssertEqual(recovered.manifest.endedAtMS, recovered.manifest.createdAtMS + 2_000)
        XCTAssertTrue(recovered.canRecover)
        try assertWAV(folder.audio(left.id), samples: 32_000)
        XCTAssertNil(folder.load(empty.id), "A recording with nothing in it goes")
        XCTAssertEqual(folder.load(done.id)?.manifest.status, .complete, "Its words were already written")
    }

    // MARK: - Chunks

    func testChunksEndInAPauseWithinTheEnginesLimit() {
        var envelope = [Float](repeating: 0.05, count: 700)
        for index in 239 ... 243 { envelope[index] = 0.001 }
        let chunks = MeetingChunker.chunks(envelope, totalMS: 70_000)
        XCTAssertEqual(Double(chunks.first?.endMS ?? 0), 24_100, accuracy: 200)
        XCTAssertTrue(chunks.allSatisfy { $0.endMS - $0.startMS <= MeetingChunker.maxMS })
        XCTAssertEqual(chunks.last?.endMS, 70_000)
        XCTAssertEqual(zip(chunks, chunks.dropFirst()).filter { $0.endMS != $1.startMS }.count, 0)
    }

    func testAnEmptyRoomIsNotTranscribed() {
        XCTAssertEqual(MeetingChunker.chunks([Float](repeating: 0.0001, count: 900), totalMS: 90_000), [])
    }

    func testTranscriberMovesWordsToTheirPlaceAndSkipsWhatFails() async throws {
        let url = scratch.appendingPathComponent("long.wav")
        try MeetingWAV.write([Int16](repeating: 3000, count: 16_000 * 60), to: url)
        let calls = Counter()
        let transcriber = MeetingTranscriber { piece in
            XCTAssertLessThanOrEqual(MeetingWAV.samples(at: piece), 28 * 16_000)
            if calls.next() == 2 { throw CocoaError(.fileReadCorruptFile) }
            return TimedTranscript(text: "hi", words: [MeetingWord(text: "hi", startMS: 100, endMS: 300)])
        }
        let progress = Counter()
        let output = try await transcriber.run(url) { XCTAssertLessThanOrEqual($0, 1); _ = progress.next() }
        XCTAssertGreaterThanOrEqual(calls.value, 3)
        XCTAssertEqual(progress.value, calls.value)
        XCTAssertEqual(output.words.count, calls.value - 1)
        XCTAssertEqual(output.words[0].startMS, 100)
        XCTAssertGreaterThan(output.words[1].startMS, 14_000)
        XCTAssertEqual(output.warnings.count, 1)
    }

    // MARK: - Alignment

    func testWordsGoToTheVoiceTheyOverlapMost() {
        let result = MeetingAlignment.align(
            [word("Hello", 0, 400), word("there.", 400, 900), word("Morning", 850, 1_500), word("everyone.", 1_500, 2_100)],
            turns: [turn("B", 0, 1_000), turn("A", 950, 2_200)]
        )
        XCTAssertEqual(result.lines.map(\.text), ["Hello there.", "Morning everyone."])
        XCTAssertEqual(result.lines.map(\.speaker), ["s1", "s2"])
        XCTAssertEqual(result.lines.map(\.startMS), [0, 850])
        XCTAssertEqual(result.lines.map(\.endMS), [900, 2_100])
    }

    func testVoicesAreNumberedAsTheyFirstSpeakAndTurnsMerge() {
        let result = MeetingAlignment.align(
            [word("One.", 0, 900), word("Two.", 1_000, 1_900), word("Three.", 2_000, 2_900), word("Four.", 3_000, 3_900)],
            turns: [turn("z9", 0, 950), turn("z9", 990, 1_950), turn("a1", 1_990, 2_950), turn("z9", 2_990, 4_000)]
        )
        XCTAssertEqual(result.speakers.map(\.name), ["Speaker 1", "Speaker 2"])
        XCTAssertEqual(result.lines.map(\.text), ["One. Two.", "Three.", "Four."])
        XCTAssertEqual(result.lines.map(\.speaker), ["s1", "s2", "s1"])
    }

    func testAStrayWordStaysInItsSentence() {
        let result = MeetingAlignment.align(
            [word("We", 0, 200), word("ship", 200, 500), word("on", 500, 650), word("Thursday.", 650, 1_300), word("Yes.", 1_350, 1_700)],
            turns: [turn("A", 0, 520), turn("B", 500, 660), turn("A", 660, 1_320), turn("B", 1_330, 1_800)]
        )
        XCTAssertEqual(result.lines.map(\.text), ["We ship on Thursday.", "Yes."])
        XCTAssertEqual(result.lines.map(\.speaker), ["s1", "s2"])
    }

    func testAWordBetweenTurnsGoesToTheNearest() {
        let result = MeetingAlignment.align(
            [word("Fine.", 0, 1_000), word("Well,", 1_900, 2_000), word("no.", 2_300, 3_000)],
            turns: [turn("A", 0, 1_000), turn("B", 2_200, 3_000)]
        )
        XCTAssertEqual(result.lines.map(\.text), ["Fine.", "Well, no."])
    }

    func testWithoutVoicesThereIsOneUnlabelledSpeaker() {
        let result = MeetingAlignment.align([word("Hello", 0, 400), word("again.", 9_000, 9_400)], turns: [])
        XCTAssertEqual(result.speakers, [])
        XCTAssertEqual(result.lines.map(\.speaker), [nil, nil])
        XCTAssertEqual(result.lines.map(\.startMS), [0, 9_000], "A long silence starts a new line")
    }

    func testTextWithoutTimesIsSpreadOverItsAudio() {
        let words = MeetingWordTiming.spread("I agree completely", over: 1_000 ... 4_000)
        XCTAssertEqual(words.map(\.text), ["I", "agree", "completely"])
        XCTAssertEqual(words.first?.startMS, 1_000)
        XCTAssertEqual(words.last?.endMS, 4_000)
        let chinese = MeetingWordTiming.spread("你好，世界", over: 0 ... 1_000)
        XCTAssertEqual(MeetingAlignment.align(chinese, turns: []).lines.map(\.text), ["你好，世界"])
    }

    // MARK: - Names

    func testNamesFollowDesktopsRules() {
        XCTAssertEqual(MeetingSpeakerName.clean("  Maya \n Lopez "), "Maya Lopez")
        XCTAssertEqual(MeetingSpeakerName.clean("**Maya**"), "Maya")
        XCTAssertEqual(MeetingSpeakerName.clean("YOU"), "You")
        for taken in ["", "  ", "Them", "speaker", "Notes", "Speaker 3"] { XCTAssertNil(MeetingSpeakerName.clean(taken), taken) }
    }

    func testARenameReachesEveryFile() async throws {
        let (controller, folder) = try await recorded()
        let id = try XCTUnwrap(controller.meetings.first?.id)
        controller.rename(speaker: "s2", to: "Maya", in: id)
        let saved = try XCTUnwrap(folder.load(id))
        XCTAssertEqual(saved.manifest.speakers.map(\.name), ["Speaker 1", "Maya"])
        XCTAssertEqual(saved.manifest.speakers[1].from, .user)
        let markdown = try String(contentsOf: folder.directory(id).appendingPathComponent(MeetingFile.markdown), encoding: .utf8)
        XCTAssertTrue(markdown.contains("Maya**  Morning everyone."))
        XCTAssertFalse(markdown.contains("Speaker 2"))
        controller.rename(speaker: "s2", to: "", in: id)
        XCTAssertEqual(controller.meeting(id)?.manifest.speakers[1], .voice(2))
    }

    // MARK: - From Record to transcript

    func testAMeetingGoesFromRecordToALabelledTranscript() async throws {
        let (controller, folder) = try await recorded()
        let meeting = try XCTUnwrap(controller.meetings.first)
        XCTAssertEqual(meeting.manifest.status, .complete)
        XCTAssertEqual(meeting.manifest.durationMS, 3_000)
        XCTAssertEqual(meeting.lines.map(\.speaker), ["s1", "s2"])
        XCTAssertFalse(meeting.manifest.imported)
        XCTAssertTrue(meeting.hasAudio)
        XCTAssertEqual(folder.words(meeting.id).count, 4)
        XCTAssertFalse(MeetingMicrophoneHold.isHeld)
    }

    func testTheMicrophoneIsHeldUntilTheMeetingEnds() async throws {
        let (controller, microphone, _) = make(labels: false)
        XCTAssertFalse(MeetingMicrophoneHold.isHeld)
        let id = await controller.start()
        XCTAssertNotNil(id)
        XCTAssertTrue(MeetingMicrophoneHold.isHeld)
        let again = await controller.start()
        XCTAssertEqual(again, id, "One meeting at a time")
        controller.recorder.pause()
        XCTAssertTrue(MeetingMicrophoneHold.isHeld, "A paused meeting still has it")
        microphone.say(10)
        controller.stop()
        XCTAssertFalse(MeetingMicrophoneHold.isHeld)
    }

    func testWithoutTheModelTheTranscriptStandsAndLabelsCanComeLater() async throws {
        let (controller, _) = try await recorded(labels: false)
        let meeting = try XCTUnwrap(controller.meetings.first)
        XCTAssertEqual(meeting.manifest.status, .complete)
        XCTAssertFalse(meeting.isLabelled)
        XCTAssertTrue(meeting.manifest.imported)
        XCTAssertTrue(meeting.hasAudio)
        XCTAssertNil(controller.problem(meeting.id))
    }

    func testAudioGoesOnlyOnceTheTranscriptIsDone() async throws {
        MeetingSettings(defaults: defaults).keepsAudio = false
        let (failing, folder) = try await recorded(transcribes: false)
        let failed = try XCTUnwrap(failing.meetings.first)
        XCTAssertEqual(failed.manifest.status, .failed)
        XCTAssertTrue(failed.canRecover)
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.audio(failed.id).path))
        XCTAssertNotNil(failing.problem(failed.id))

        let (controller, _) = try await recorded(root: "second")
        let done = try XCTUnwrap(controller.meetings.first)
        XCTAssertEqual(done.manifest.status, .complete)
        XCTAssertFalse(done.hasAudio)
        XCTAssertNotNil(done.manifest.audioRemovedAtMS)
    }

    func testFailedLabelsKeepTheTranscriptAndTheAudio() async throws {
        MeetingSettings(defaults: defaults).keepsAudio = false
        let (controller, _) = try await recorded(labelsFail: true)
        let meeting = try XCTUnwrap(controller.meetings.first)
        XCTAssertEqual(meeting.manifest.status, .complete)
        XCTAssertEqual(meeting.lines.count, 1)
        XCTAssertTrue(meeting.hasAudio, "It's needed to try again")
        XCTAssertNotNil(controller.problem(meeting.id))
    }

    func testCancellingLeavesTheRecordingToTranscribeLater() async throws {
        let (controller, microphone, _) = make(slow: true)
        let started = await controller.start()
        let id = try XCTUnwrap(started)
        microphone.say(16_000)
        controller.stop()
        try await Task.sleep(for: .milliseconds(50))
        controller.cancel(id)
        try await settled(controller)
        XCTAssertEqual(controller.meeting(id)?.manifest.status, .interrupted)
        XCTAssertEqual(controller.meeting(id)?.canRecover, true)
    }

    func testSearchReadsTitlesNotesNamesAndWords() {
        var meeting = labelled()
        meeting.notes = "Budget"
        for query in ["product", "budget", "export", "thursday sync", "Speaker 2"] { XCTAssertTrue(meeting.matches(query), query) }
        XCTAssertFalse(meeting.matches("product lunch"))
    }

    // MARK: - Sync

    func testTheCopyHasNoAudioUnlessAskedFor() throws {
        let target = scratch.appendingPathComponent("Sync")
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
        let audio = scratch.appendingPathComponent("microphone.wav")
        try MeetingWAV.write([1, 2, 3], to: audio)
        let meeting = labelled()
        let copy = target.appendingPathComponent(meeting.id)

        try MeetingExport(meeting, audio: nil).write(to: target)
        XCTAssertEqual(try names(copy), ["manifest.json", "transcript.md", "transcript.ndjson"])
        let manifest = try MeetingCodec.manifest(from: Data(contentsOf: copy.appendingPathComponent("manifest.json")))
        XCTAssertNotNil(manifest.audioRemovedAtMS, "The copy says it has no recording")

        try MeetingExport(meeting, audio: audio).write(to: target)
        XCTAssertEqual(try names(copy), ["manifest.json", "microphone.wav", "transcript.md", "transcript.ndjson"])
        let whole = try MeetingCodec.manifest(from: Data(contentsOf: copy.appendingPathComponent("manifest.json")))
        XCTAssertNil(whole.audioRemovedAtMS)
    }

    func testRenamesAndNotesChangeTheCopy() throws {
        let target = scratch.appendingPathComponent("Sync")
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
        var meeting = labelled()
        let first = try MeetingExport(meeting, audio: nil)
        XCTAssertEqual(first.digest, try MeetingExport(meeting, audio: nil).digest, "Nothing new, nothing to write")
        try first.write(to: target)

        meeting.manifest.speakers[0] = meeting.manifest.speakers[0].renamed("Maya")
        meeting.notes = "Ask about the export"
        let second = try MeetingExport(meeting, audio: nil)
        XCTAssertNotEqual(first.digest, second.digest)
        try second.write(to: target)
        let copy = target.appendingPathComponent(meeting.id)
        let markdown = try String(contentsOf: copy.appendingPathComponent("transcript.md"), encoding: .utf8)
        XCTAssertTrue(markdown.contains("Ask about the export"))
        XCTAssertTrue(markdown.contains("**00:02 Maya**"))
    }

    func testAFinishedMeetingReachesTheFolderAndSoDoesALaterRename() async throws {
        let target = scratch.appendingPathComponent("Sync")
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
        let sync = MeetingSyncFolder(defaults: defaults)
        sync.choose(target)
        XCTAssertEqual(sync.name, "Sync")
        let (controller, _) = try await recorded(sync: sync)
        let id = try XCTUnwrap(controller.meetings.first?.id)
        await controller.syncChanged()
        let copy = target.appendingPathComponent(id)
        XCTAssertEqual(try names(copy), ["manifest.json", "transcript.md", "transcript.ndjson"])
        XCTAssertNotNil(controller.meeting(id)?.synced)
        XCTAssertNotNil(sync.lastSynced)

        controller.rename(speaker: "s1", to: "Maya", in: id)
        await controller.syncChanged()
        let markdown = try String(contentsOf: copy.appendingPathComponent("transcript.md"), encoding: .utf8)
        XCTAssertTrue(markdown.contains("Maya"))

        controller.delete(id)
        XCTAssertTrue(FileManager.default.fileExists(atPath: copy.path), "Deleting here leaves the copy")
    }

    // MARK: - The model download

    func testSpeakerLabelsDownloadCancelsAndResumes() async throws {
        var runner = MeetingDiarizerStore.Runner()
        runner.isInstalled = { false }
        runner.freeBytes = { 1_000_000_000 }
        runner.finish = {}
        runner.remove = {}
        runner.download = { progress in
            progress(0.5)
            try await Task.sleep(for: .milliseconds(120))
        }
        let store = MeetingDiarizerStore(runner: runner)
        store.download()
        XCTAssertEqual(store.state, .downloading(0))
        store.cancel()
        XCTAssertEqual(store.state, .idle)
        store.download()
        try await wait { store.isReady }
        store.remove()
        XCTAssertEqual(store.state, .idle)

        runner.freeBytes = { 1_000 }
        let full = MeetingDiarizerStore(runner: runner)
        full.download()
        guard case .failed = full.state else { return XCTFail("Not enough room") }
    }

    /// The real downloads, speech model and speaker labels over a recording you name; skipped
    /// otherwise (`docs/meetings.md`).
    func testRealMeeting() async throws {
        let environment = ProcessInfo.processInfo.environment
        guard let path = environment["HEX_MEETING_WAV"], let voices = environment["HEX_MEETING_VOICES"].flatMap(Int.init) else {
            throw XCTSkip("Set HEX_MEETING_WAV and HEX_MEETING_VOICES")
        }
        let audio = URL(fileURLWithPath: path)
        if !MeetingDiarizerModel.isInstalled {
            try await MeetingDiarizerModel.download { _ in }
            try await MeetingDiarizerModel.finishInstall()
        }
        XCTAssertTrue(MeetingDiarizerModel.isInstalled)
        var began = Date()
        let turns = try await MeetingDiarizer.turns(in: audio) { _ in }
        print("speaker labels: \(Date().timeIntervalSince(began)) s, \(KeyboardParakeetDownload.bytesOnDisk(MeetingDiarizerModel.directory)) bytes on disk")

        let engine = ParakeetTranscriber()
        try await engine.prepare { _ in }
        began = Date()
        let output = try await MeetingTranscriber { try await engine.transcribeTimed($0) }.run(audio) { _ in }
        print("transcript: \(Date().timeIntervalSince(began)) s, \(output.words.count) words")
        let result = MeetingAlignment.align(output.words, turns: turns)
        for line in result.lines { print("line \(line.speaker ?? "-") \(line.startMS)-\(line.endMS) \(line.text)") }
        XCTAssertEqual(result.speakers.count, voices)
        XCTAssertEqual(output.warnings, [])
    }

    // MARK: - Review fixes

    func testCrashRecoveryPreservesAudioWhenRepairFails() throws {
        let folder = MeetingFolder(root: scratch)

        let unwritable = started("Read-only", at: 1_800_001_000)
        try folder.save(unwritable)
        let unwritableAudio = folder.audio(unwritable.id)
        try (MeetingWAV.header(dataBytes: 0) + Data(count: 64_000)).write(to: unwritableAudio)
        try FileManager.default.setAttributes([.posixPermissions: 0o444], ofItemAtPath: unwritableAudio.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: unwritableAudio.path) }

        let corrupt = started("Corrupt header", at: 1_800_001_100)
        try folder.save(corrupt)
        let corruptAudio = folder.audio(corrupt.id)
        try Data(repeating: 0x5A, count: 128).write(to: corruptAudio)

        let headerOnly = started("Header only", at: 1_800_001_200)
        try folder.save(headerOnly)
        try MeetingWAV.header(dataBytes: 0).write(to: folder.audio(headerOnly.id))

        folder.recover()

        XCTAssertEqual(folder.load(unwritable.id)?.manifest.status, .interrupted)
        XCTAssertTrue(FileManager.default.fileExists(atPath: unwritableAudio.path))
        XCTAssertEqual(folder.load(corrupt.id)?.manifest.status, .interrupted)
        XCTAssertTrue(FileManager.default.fileExists(atPath: corruptAudio.path))
        XCTAssertNil(folder.load(headerOnly.id), "A 0-sample WAV with no lines or notes is deleted")
    }

    func testClampedMillisecondsAndTranscriberBounds() async throws {
        let cap: Int64 = 1 << 62
        XCTAssertNil(MeetingWordTiming.clampedMilliseconds(.nan))
        XCTAssertNil(MeetingWordTiming.clampedMilliseconds(.infinity))
        XCTAssertNil(MeetingWordTiming.clampedMilliseconds(-.infinity))
        XCTAssertEqual(MeetingWordTiming.clampedMilliseconds(-5), 0)
        XCTAssertEqual(MeetingWordTiming.clampedMilliseconds(0), 0)
        XCTAssertEqual(MeetingWordTiming.clampedMilliseconds(1.2346), 1_235)
        XCTAssertEqual(MeetingWordTiming.clampedMilliseconds(1e20), cap)
        XCTAssertEqual(MeetingWordTiming.clampedMilliseconds(1e308), cap)
        XCTAssertEqual(MeetingWordTiming.clampedMilliseconds(-1e308), 0)

        XCTAssertTrue(MeetingChunker.chunks([0.5], totalMS: 0).isEmpty, "Sub-ms WAV emits no 0-sample chunk")

        let audio = scratch.appendingPathComponent("bounds.wav")
        try MeetingWAV.write([Int16](repeating: 2_000, count: 16_000), to: audio)
        let output = try await MeetingTranscriber { _ in
            TimedTranscript(text: "a b c", words: [
                MeetingWord(text: "a", startMS: -500, endMS: -100),
                MeetingWord(text: "b", startMS: 200, endMS: 50),
                MeetingWord(text: "c", startMS: .max, endMS: .max),
            ])
        }.run(audio) { _ in }
        XCTAssertEqual(output.words.map { [$0.startMS, $0.endMS] }, [[0, 0], [200, 200], [1_000, 1_000]])
    }

    func testMicrophoneLeaseExpiresAndClears() {
        let t0 = Date(timeIntervalSince1970: 1_800_000_000)
        XCTAssertFalse(MeetingMicrophoneLease.isActive(now: t0, defaults: defaults))
        MeetingMicrophoneLease.refresh(ttl: 5, now: t0, defaults: defaults)
        XCTAssertTrue(MeetingMicrophoneLease.isActive(now: t0, defaults: defaults))
        XCTAssertTrue(MeetingMicrophoneLease.isActive(now: t0.addingTimeInterval(4.9), defaults: defaults))
        XCTAssertFalse(MeetingMicrophoneLease.isActive(now: t0.addingTimeInterval(5.0), defaults: defaults))
        MeetingMicrophoneLease.refresh(ttl: 5, now: t0, defaults: defaults)
        MeetingMicrophoneLease.clear(defaults: defaults)
        XCTAssertFalse(MeetingMicrophoneLease.isActive(now: t0, defaults: defaults))
    }

    func testKeepAudioOffPreservesAudioOnWarningsSaveFailureAndUntilSynced() async throws {
        let settings = MeetingSettings(defaults: defaults)
        settings.keepsAudio = false

        // Skipped-chunk warning keeps audio for retry.
        let (warned, warnedMic, warnedFolder) = make(root: "warned", labels: false, warnings: ["transcription_skipped 0-1000"])
        let startedWarned = await warned.start()
        let warnedID = try XCTUnwrap(startedWarned)
        warnedMic.say(16_000)
        warned.stop()
        try await settled(warned)
        XCTAssertTrue(FileManager.default.fileExists(atPath: warnedFolder.audio(warnedID).path))

        // Failed save during finish keeps audio.
        let failFolder = MeetingFolder(root: scratch.appendingPathComponent("savefail"))
        let failMic = FakeMicrophone()
        var runner = MeetingDiarizerStore.Runner()
        runner.isInstalled = { true }
        let lockedDir = LockedURL()
        let failController = MeetingsController(
            dictation: nil,
            microphone: failMic,
            folder: failFolder,
            settings: settings,
            diarizer: MeetingDiarizerStore(runner: runner),
            sync: MeetingSyncFolder(defaults: defaults),
            engines: .init(
                transcribe: { _, _, _ in (MeetingTranscriber.Output(words: [MeetingWord(text: "Hi", startMS: 0, endMS: 500)], warnings: []), "en-US") },
                label: { _, _ in
                    if let dir = lockedDir.url {
                        try? FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: dir.path)
                    }
                    return [MeetingVoiceTurn(voice: "A", startMS: 0, endMS: 500)]
                }
            )
        )
        let startedFail = await failController.start()
        let failID = try XCTUnwrap(startedFail)
        let failDir = failFolder.directory(failID)
        lockedDir.url = failDir
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: failDir.path) }
        failMic.say(16_000)
        failController.stop()
        try await settled(failController)
        XCTAssertNotNil(failController.problem(failID))
        XCTAssertTrue(FileManager.default.fileExists(atPath: failFolder.audio(failID).path))

        // With Include audio + sync on, audio waits until syncChanged writes it.
        settings.syncsAudio = true
        let target = scratch.appendingPathComponent("SyncAudio")
        try FileManager.default.createDirectory(at: target, withIntermediateDirectories: true)
        let sync = MeetingSyncFolder(defaults: defaults)
        sync.choose(target)
        let (synced, syncedFolder) = try await recorded(root: "sync-audio-meetings", labels: false, sync: sync)
        let syncedID = try XCTUnwrap(synced.meetings.first?.id, synced.problem() ?? "no problem")
        XCTAssertTrue(FileManager.default.fileExists(atPath: syncedFolder.audio(syncedID).path), "Kept until synced")
        await synced.syncChanged()
        XCTAssertTrue(FileManager.default.fileExists(atPath: target.appendingPathComponent(syncedID).appendingPathComponent("microphone.wav").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: syncedFolder.audio(syncedID).path), "Removed once synced")
    }

    func testStopPreservesProblemAcrossTranscription() async throws {
        MeetingSettings(defaults: defaults).keepsAudio = false
        let (controller, mic, folder) = make(root: "stop-problem", labels: false)
        let startedID = await controller.start()
        let id = try XCTUnwrap(startedID)
        mic.say(16_000)
        controller.stop(problem: "Storage full")
        try await settled(controller)
        XCTAssertEqual(controller.problem(id), "Storage full")
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.audio(id).path))
    }

    func testSyncFolderGenerationGuardAndPendingRerun() async throws {
        let folderA = scratch.appendingPathComponent("SyncA")
        let folderB = scratch.appendingPathComponent("SyncB")
        try FileManager.default.createDirectory(at: folderA, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: folderB, withIntermediateDirectories: true)

        let gate = SyncGate()
        let sync = MeetingSyncFolder(defaults: defaults) { exports, _ in
            await gate.wait(exports: exports)
        }
        sync.choose(folderA)
        let export = try MeetingExport(labelled(), audio: nil)
        let inFlight = Task { await sync.write([export]) }
        try await wait { gate.calls == 1 }

        sync.choose(folderB)
        let bookmarkB = defaults.data(forKey: MeetingSyncFolder.bookmarkKey)
        gate.resume(with: .init(written: [export], bookmark: Data("stale".utf8)))
        let written = await inFlight.value
        XCTAssertTrue(written.isEmpty, "Stale write from before folder switch is ignored")
        XCTAssertNil(sync.lastSynced)
        XCTAssertEqual(sync.state, .idle)
        XCTAssertEqual(defaults.data(forKey: MeetingSyncFolder.bookmarkKey), bookmarkB)

        // Concurrent syncChanged while syncing re-runs once, and an empty sync skips the writer.
        let (controller, _) = try await recorded(root: "sync-pending", sync: sync)
        let id = try XCTUnwrap(controller.meetings.first?.id)
        let first = Task { await controller.syncChanged() }
        try await wait { gate.calls == 2 }
        controller.rename(speaker: "s1", to: "Maya", in: id)
        await controller.syncChanged()
        gate.resumeLast()
        try await wait { gate.calls == 3 }
        gate.resumeLast()
        await first.value
        let syncedAt = sync.lastSynced
        await controller.syncChanged()
        XCTAssertEqual(gate.calls, 3, "Nothing changed, so writer is not called")
        XCTAssertEqual(sync.lastSynced, syncedAt)
    }

    func testActivityTitleIsCappedAndWAVExcludedFromBackup() throws {
        let state = HexMeetingActivityAttributes.ContentState(
            runningSince: nil, elapsed: 12, title: String(repeating: "x", count: 300)
        )
        XCTAssertEqual(state.title.count, 120)

        let wav = scratch.appendingPathComponent("backup.wav")
        let writer = try MeetingWAVWriter(url: wav)
        writer.close()
        let excluded = try wav.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup
        XCTAssertEqual(excluded, true)
    }
    // MARK: - Helpers

    private func word(_ text: String, _ start: Int64, _ end: Int64) -> MeetingWord {
        MeetingWord(text: text, startMS: start, endMS: end)
    }

    private func turn(_ voice: String, _ start: Int64, _ end: Int64) -> MeetingVoiceTurn {
        MeetingVoiceTurn(voice: voice, startMS: start, endMS: end)
    }

    private func started(_ title: String, at seconds: Double = 1_800_000_000) -> Meeting {
        let date = Date(timeIntervalSince1970: seconds)
        return Meeting(manifest: MeetingManifest(id: MeetingManifest.newID(at: date, random: 7), title: title, titleSource: .user, createdAt: date))
    }

    private func labelled(at seconds: Double = 1_800_000_000) -> Meeting {
        var meeting = started("Product sync", at: seconds)
        meeting.manifest.status = .complete
        meeting.manifest.imported = false
        meeting.manifest.speakers = [.voice(1), .voice(2)]
        meeting.manifest.finish(samples: 32_000, at: Date(timeIntervalSince1970: seconds + 2))
        meeting.lines = [
            MeetingLine(startMS: 2_000, endMS: 4_000, text: "Shall we ship on Thursday?", speaker: "s1", source: .system),
            MeetingLine(startMS: 3_667_000, endMS: 3_669_000, text: "If the export fix lands.", speaker: "s2", source: .system),
        ]
        return meeting
    }

    private func make(
        root: String = "meetings", labels: Bool = true, labelsFail: Bool = false, transcribes: Bool = true, slow: Bool = false,
        warnings: [String] = [], sync: MeetingSyncFolder? = nil
    ) -> (MeetingsController, FakeMicrophone, MeetingFolder) {
        let words = [word("Hello", 0, 400), word("there.", 400, 900), word("Morning", 1_000, 1_500), word("everyone.", 1_500, 2_100)]
        let turns = [turn("B", 0, 950), turn("A", 960, 2_200)]
        let folder = MeetingFolder(root: scratch.appendingPathComponent(root))
        let microphone = FakeMicrophone()
        var runner = MeetingDiarizerStore.Runner()
        runner.isInstalled = { labels }
        let controller = MeetingsController(
            dictation: nil,
            microphone: microphone,
            folder: folder,
            settings: MeetingSettings(defaults: defaults),
            diarizer: MeetingDiarizerStore(runner: runner),
            sync: sync ?? MeetingSyncFolder(defaults: defaults),
            engines: .init(
                transcribe: { _, _, progress in
                    if slow { try await Task.sleep(for: .seconds(30)) }
                    guard transcribes else { throw CocoaError(.featureUnsupported) }
                    progress(1)
                    return (MeetingTranscriber.Output(words: words, warnings: warnings), "en-US")
                },
                label: { _, _ in
                    if labelsFail { throw CocoaError(.featureUnsupported) }
                    return turns
                }
            )
        )
        return (controller, microphone, folder)
    }

    /// A three-second meeting, all the way to the end of its transcript.
    private func recorded(
        root: String = "meetings", labels: Bool = true, labelsFail: Bool = false, transcribes: Bool = true, sync: MeetingSyncFolder? = nil
    ) async throws -> (MeetingsController, MeetingFolder) {
        let (controller, microphone, folder) = make(root: root, labels: labels, labelsFail: labelsFail, transcribes: transcribes, sync: sync)
        await controller.start()
        microphone.say(48_000)
        controller.stop()
        try await settled(controller)
        return (controller, folder)
    }

    private func settled(_ controller: MeetingsController) async throws {
        try await wait { controller.stages.isEmpty }
    }

    private func wait(_ done: () -> Bool) async throws {
        for _ in 0 ..< 500 where !done() { try await Task.sleep(for: .milliseconds(10)) }
        XCTAssertTrue(done())
    }

    private func append(_ count: Int, to writer: MeetingWAVWriter) {
        [Int16](repeating: 1200, count: count).withUnsafeBufferPointer(writer.append)
    }

    private func object(_ data: Data) throws -> [String: Any] {
        try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    private func names(_ folder: URL) throws -> [String] {
        try FileManager.default.contentsOfDirectory(atPath: folder.path).sorted()
    }

    private func assertWAV(_ url: URL, samples: Int, file: StaticString = #filePath, line: UInt = #line) throws {
        let data = try Data(contentsOf: url)
        XCTAssertEqual(data.count, 44 + samples * 2, file: file, line: line)
        XCTAssertEqual(data.prefix(44), MeetingWAV.header(dataBytes: samples * 2), file: file, line: line)
    }
}

private nonisolated final class LockedURL: @unchecked Sendable {
    private let lock = NSLock()
    private var stored: URL?
    var url: URL? {
        get { lock.withLock { stored } }
        set { lock.withLock { stored = newValue } }
    }
}

private nonisolated final class SyncGate: @unchecked Sendable {
    private let lock = NSLock()
    private var pending: (exports: [MeetingExport], continuation: CheckedContinuation<MeetingSyncFolder.Outcome, Never>)?
    private var count = 0
    var calls: Int { lock.withLock { count } }

    func wait(exports: [MeetingExport]) async -> MeetingSyncFolder.Outcome {
        await withCheckedContinuation { continuation in
            lock.withLock {
                count += 1
                pending = (exports, continuation)
            }
        }
    }

    func resume(with outcome: MeetingSyncFolder.Outcome) {
        let item = lock.withLock { () -> (exports: [MeetingExport], continuation: CheckedContinuation<MeetingSyncFolder.Outcome, Never>)? in
            defer { pending = nil }
            return pending
        }
        item?.continuation.resume(returning: outcome)
    }

    func resumeLast() {
        let item = lock.withLock { () -> (exports: [MeetingExport], continuation: CheckedContinuation<MeetingSyncFolder.Outcome, Never>)? in
            defer { pending = nil }
            return pending
        }
        if let item {
            item.continuation.resume(returning: .init(written: item.exports))
        }
    }
}
private nonisolated final class Counter: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0
    var value: Int { lock.withLock { count } }
    func next() -> Int { lock.withLock { count += 1; return count } }
}

@MainActor
private final class FakeMicrophone: MeetingMicrophone {
    var onEvent: ((AudioSystemEvent) -> Void)?
    private(set) var starts = 0
    private(set) var isReleased = false
    private var sink: (@Sendable (UnsafeBufferPointer<Int16>) -> Void)?
    var isRunning: Bool { sink != nil }

    func requestPermission() async -> Bool { true }

    func start(_ sink: @escaping @Sendable (UnsafeBufferPointer<Int16>) -> Void) throws {
        starts += 1
        self.sink = sink
    }

    func stop() { sink = nil }
    func release() { stop(); isReleased = true }

    func say(_ count: Int) {
        guard let sink else { return }
        [Int16](repeating: 1200, count: count).withUnsafeBufferPointer(sink)
    }
}
