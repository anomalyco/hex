import AVFAudio
import UIKit
import XCTest
@testable import HEX

@MainActor
final class KeyboardRuntimeFixesTests: XCTestCase {
    // MARK: - Shared UserDefaults & Batched Layout Rebuilds

    func testSharedAppGroupDefaultsReturnsSingleCachedInstance() {
        let first = KeyboardBridge.defaults(suiteName: KeyboardBridge.appGroup)
        let second = KeyboardBridge.defaults(suiteName: KeyboardBridge.appGroup)
        if let first, let second {
            XCTAssertTrue(first === second, "production App Group lookups reuse one cached UserDefaults instance")
        }
    }

    func testEngineBatchUpdatesCoalesceMultipleGeometryChangesIntoOneLayoutRebuild() {
        let target = FixtureTextTarget(text: "")
        let engine = FullKeyboardEngine(suggestionExecution: .immediate, target: target)
        let startRevision = engine.layoutRevision

        engine.performBatchUpdates {
            engine.orientation = .landscape
            engine.horizontalInset = 44
            engine.width = 812
            engine.availableHeight = 198
            engine.showsNumberRow = true
        }

        XCTAssertEqual(
            engine.layoutRevision,
            startRevision + 1,
            "five layout-affecting mutations inside performBatchUpdates rebuild KeyboardLayout once"
        )
        XCTAssertEqual(engine.layout.width, 812)
    }

    // MARK: - LiveFieldTyping Truncated Context Window & Multi-Scalar UTF-16 Deletion

    func testLiveFieldTypingTakesBackLongParagraphWhenHostTruncatesContextBeforeInput() throws {
        let field = WindowedTextTarget(text: "Intro: ", windowLimit: 60)
        let typing = try XCTUnwrap(LiveFieldTyping(target: field))
        let longSpeech = (1...25).map { "sentence\($0)" }.joined(separator: " ")

        typing.show(longSpeech)
        XCTAssertGreaterThan(typing.typed.count, 60)
        XCTAssertEqual(field.documentContextBeforeInput?.count, 60)

        XCTAssertTrue(
            typing.takeBack(),
            "takeBack() must remove all live-typed text even when the host clips documentContextBeforeInput"
        )
        XCTAssertEqual(field.fullText, "Intro: ")

        // Same guarantee when a hidden keyboard leaves >60 chars for the next keyboard to resume.
        field.insertText(longSpeech)
        let resumed = try XCTUnwrap(LiveFieldTyping(resuming: longSpeech, in: field))
        XCTAssertTrue(resumed.takeBack())
        XCTAssertEqual(field.fullText, "Intro: ")
    }

    func testLiveFieldTypingDeletesMultiScalarEmojiOnUTF16UnitProxyWithoutOrphanScalars() throws {
        let field = UTF16UnitDeletingTarget(text: "Status:")
        let typing = try XCTUnwrap(LiveFieldTyping(target: field))

        typing.show("Ship it 👍🏽🇺🇸")
        XCTAssertEqual(field.fullText, "Status: Ship it 👍🏽🇺🇸")

        typing.show("Shipped!")
        XCTAssertEqual(field.fullText, "Status: Shipped!")

        XCTAssertTrue(typing.takeBack())
        XCTAssertEqual(field.fullText, "Status:")
    }

    // MARK: - CleanupV3 Newline & Paragraph Preservation

    func testCleanupTaggerPreservesNewlinesAndParagraphBreaks() async throws {
        let configJSON = """
        {
          "schema_version": 3,
          "max_seq_len": 512,
          "expected_folded_matmuls": 45,
          "prefix_tokens": true,
          "action_crf": {
            "start": [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
            "end": [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
            "trans": [
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
            ]
          },
          "punct_pair": {
            "weight": [
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,40,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],
              [0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]
            ],
            "bias": [20,0,0,0,0,0,0,0,0]
          },
          "schema": {
            "heads": {
              "action": ["KEEP","B_OPENER","I_OPENER","S_FILLER","B_FILLER","I_FILLER","E_FILLER","S_RESTART","B_RESTART","I_RESTART","E_RESTART","B_REPARANDUM","I_REPARANDUM","B_CUE","I_CUE"],
              "punct_edit": ["KEEP_RAW","STRIP_PUNCT","SET_COMMA","SET_PERIOD","SET_QUESTION","SET_EXCLAMATION","SET_COLON","SET_NEWLINE","SET_BULLET"],
              "case_edit": ["KEEP_RAW","CAP_FIRST","LOWER_FIRST","ALL_CAPS"],
              "span": ["O","B_NUMBER","I_NUMBER","B_EMAIL","I_EMAIL","B_URL","I_URL","B_CODE","I_CODE","B_UNIT","I_UNIT"]
            }
          }
        }
        """
        let config = try CleanupV3Config.parse(configJSON)
        let engine = CleanupV3Engine(scorer: { words, _, _ in
            let logits = words.map { word -> CleanupV3Logits in
                var l = CleanupV3Logits()
                let norm = CleanupV3ITN.norm(word)
                l.action[norm == "um" || norm == "uh" ? 3 : 0] = 20
                l.casing[0] = 20
                l.span[0] = 20
                return l
            }
            return (logits, config)
        })

        let input = "First line, um, here.\n\n  \nSecond line, uh, there."
        let rawCleaned = await engine.clean(input)
        let cleaned = try XCTUnwrap(rawCleaned)
        XCTAssertTrue(cleaned.contains("\n\n  \n"), "paragraph and blank-line whitespace preserved: \(cleaned.debugDescription)")
        XCTAssertEqual(
            cleaned.components(separatedBy: "\n"),
            ["First line here.", "", "  ", "Second line there."]
        )
    }

    // MARK: - Bluetooth High-Quality Fallback & Route Switching

    func testBluetoothHighQualityRecordingFallsBackWhenSetCategoryThrowsAndReappliesOnAirPodsSwitch() throws {
        guard #available(iOS 26.0, *) else { return }

        let iPhone = Microphone(uid: "built-in", name: "iPhone Microphone", port: .builtInMic)
        let carKit = Microphone(uid: "car-hfp", name: "Car Hands-Free", port: .bluetoothHFP)
        let airPods = Microphone(uid: "airpods-pro", name: "AirPods Pro", port: .bluetoothHFP)

        // 1. A session that throws when `.bluetoothHighQualityRecording` is passed falls back
        //    cleanly to `.measurement` + `.allowBluetoothHFP` without suppressing alerts.
        let throwingSession = ThrowingHQAudioSession(connected: [iPhone, carKit], throwsOnHQ: true)
        let throwingAudio = SystemAudioManager(session: throwingSession)
        try throwingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertEqual(throwingSession.mode, .measurement)
        XCTAssertTrue(throwingSession.categoryOptions.contains(.allowBluetoothHFP))
        XCTAssertFalse(throwingSession.categoryOptions.contains(.bluetoothHighQualityRecording))
        XCTAssertFalse(throwingSession.prefersNoInterruptionsFromSystemAlerts)

        let callsAfterFirst = throwingSession.setCategoryCount
        try throwingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertEqual(throwingSession.setCategoryCount, callsAfterFirst, "settled fallback does not repeat setCategory on same device")

        // 2. Switching from a non-HQ car kit to AirPods re-applies `.bluetoothHighQualityRecording`.
        let switchingSession = ThrowingHQAudioSession(connected: [iPhone, carKit], throwsOnHQ: false)
        switchingSession.stripsHQOption = true
        let switchingAudio = SystemAudioManager(session: switchingSession)
        try switchingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertFalse(switchingSession.categoryOptions.contains(.bluetoothHighQualityRecording))

        switchingSession.connected = [iPhone, airPods]
        switchingSession.stripsHQOption = false
        try switchingAudio.configureAudioSession(recordingFrom: .bluetooth)
        XCTAssertEqual(switchingSession.mode, .default)
        XCTAssertTrue(
            switchingSession.categoryOptions.contains(.bluetoothHighQualityRecording),
            "switching Bluetooth input UID from car kit to AirPods re-enables high-quality recording"
        )
        XCTAssertTrue(switchingSession.prefersNoInterruptionsFromSystemAlerts)
    }

    // MARK: - DictationController .opening Snapshot & Queued Handoff Resume

    func testOpeningKeyboardJobPublishesStartingHeartbeatAndResumesHandoffAfterInFlightJob() async throws {
        let suite = "hex.tests.runtime.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        var now: TimeInterval = 1_700_000_000
        let bridge = KeyboardBridge(defaults: defaults)
        let audio = GatedPermissionAudioManager()
        let transcriber = QuickStubTranscriber()
        let controller = DictationController(
            audio: audio,
            keyboardBridge: bridge,
            transcriber: transcriber,
            transcriberFactory: { transcriber },
            now: { now },
            autoPrepareOnInit: false
        )
        controller.prepareModel()
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(controller.phase, .ready)

        // Start a keyboard recording while permission is awaiting: snapshot must be `.starting` with live heartbeat.
        audio.holdNextPermissionRequest = true
        controller.startRecording(keyboardJobID: "job-opening")
        let openingSnap = bridge.snapshot()
        XCTAssertEqual(openingSnap.state, .starting)
        XCTAssertEqual(openingSnap.jobID, "job-opening")
        XCTAssertEqual(openingSnap.heartbeat, now)

        try await Task.sleep(for: .milliseconds(20))
        audio.resumePermission(granted: true)
        try await Task.sleep(for: .milliseconds(30))
        XCTAssertEqual(controller.phase, .recording)

        // Queue a new cold-start URL handoff while the first recording is still active.
        now += 1.0
        controller.handleKeyboardLaunch(.startRecording(jobID: "job-queued", requestedAt: now, style: .casual))
        XCTAssertEqual(controller.pendingHandoff?.jobID, "job-queued")

        // Finishing the first recording transcribes it and automatically starts `job-queued`!
        controller.finishRecording()
        for _ in 0..<20 where bridge.snapshot().jobID != "job-queued" {
            try await Task.sleep(for: .milliseconds(20))
        }
        XCTAssertEqual(controller.phase, .recording)
        XCTAssertEqual(bridge.snapshot().jobID, "job-queued")
        XCTAssertNil(controller.pendingHandoff)
        controller.cancelCurrentJob()
    }
}

// MARK: - Test Doubles

@MainActor
private final class WindowedTextTarget: KeyboardTextTarget {
    var fullText: String
    let windowLimit: Int
    var autocapitalizationType: UITextAutocapitalizationType? = .sentences
    var keyboardType: UIKeyboardType? = .default
    var returnKeyType: UIReturnKeyType? = .default
    var keyboardAppearance: UIKeyboardAppearance?
    var smartQuotesType: UITextSmartQuotesType?
    var smartDashesType: UITextSmartDashesType?

    init(text: String, windowLimit: Int) {
        self.fullText = text
        self.windowLimit = windowLimit
    }

    var hasText: Bool { !fullText.isEmpty }
    var documentContextBeforeInput: String? { String(fullText.suffix(windowLimit)) }
    var documentContextAfterInput: String? { "" }

    func insertText(_ text: String) { fullText.append(text) }
    func deleteBackward() {
        if !fullText.isEmpty { fullText.removeLast() }
    }
}

@MainActor
private final class UTF16UnitDeletingTarget: KeyboardTextTarget {
    private var units: [UInt16]
    var autocapitalizationType: UITextAutocapitalizationType? = .sentences
    var keyboardType: UIKeyboardType? = .default
    var returnKeyType: UIReturnKeyType? = .default
    var keyboardAppearance: UIKeyboardAppearance?
    var smartQuotesType: UITextSmartQuotesType?
    var smartDashesType: UITextSmartDashesType?

    init(text: String) {
        self.units = Array(text.utf16)
    }

    var fullText: String { String(decoding: units, as: UTF16.self) }
    var hasText: Bool { !units.isEmpty }
    var documentContextBeforeInput: String? { fullText }
    var documentContextAfterInput: String? { "" }

    func insertText(_ text: String) { units.append(contentsOf: text.utf16) }
    func deleteBackward() {
        if !units.isEmpty { units.removeLast() }
    }
}

private final class ThrowingHQAudioSession: AudioSessionControlling {
    var connected: [Microphone]
    var throwsOnHQ: Bool
    var stripsHQOption = false
    var isOtherAudioPlaying = false
    private(set) var category: AVAudioSession.Category = .soloAmbient
    private(set) var mode: AVAudioSession.Mode = .default
    private(set) var categoryOptions: AVAudioSession.CategoryOptions = []
    private(set) var prefersNoInterruptionsFromSystemAlerts = false
    private(set) var setCategoryCount = 0
    private var allowsBluetooth = false

    init(connected: [Microphone], throwsOnHQ: Bool) {
        self.connected = connected
        self.throwsOnHQ = throwsOnHQ
    }

    var microphones: [Microphone] {
        connected.filter { allowsBluetooth || ($0.port != .bluetoothHFP && $0.port != .bluetoothLE) }
    }

    var currentInputs: [Microphone] { microphones }

    var isBluetoothHighQualityRecordingEnabled: Bool? {
        guard #available(iOS 26.0, *) else { return nil }
        return mode == .default && categoryOptions.contains(.bluetoothHighQualityRecording)
    }

    func setCategory(
        _ category: AVAudioSession.Category,
        mode: AVAudioSession.Mode,
        options: AVAudioSession.CategoryOptions
    ) throws {
        setCategoryCount += 1
        if #available(iOS 26.0, *), throwsOnHQ, options.contains(.bluetoothHighQualityRecording) {
            throw NSError(domain: NSOSStatusErrorDomain, code: -50)
        }
        self.category = category
        self.mode = mode
        var effective = options
        if #available(iOS 26.0, *), stripsHQOption {
            effective.remove(.bluetoothHighQualityRecording)
        }
        self.categoryOptions = effective
        self.allowsBluetooth = effective.contains(.allowBluetoothHFP)
    }

    func prefer(_: Microphone?) throws {}
    func setActive(_: Bool, options _: AVAudioSession.SetActiveOptions) throws {}
    func setAllowHapticsAndSystemSoundsDuringRecording(_: Bool) throws {}
    func setPrefersNoInterruptionsFromSystemAlerts(_ inValue: Bool) throws {
        prefersNoInterruptionsFromSystemAlerts = inValue
    }
}

@MainActor
private final class StubCapture: ActiveAudioCapture {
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
private final class GatedPermissionAudioManager: AudioManaging {
    var isKeepaliveRunning = false
    var holdNextPermissionRequest = false
    private var continuation: CheckedContinuation<Bool, Never>?
    var onSystemEvent: ((AudioSystemEvent) -> Void)?
    var onUnexpectedCaptureEnd: ((URL, Bool) -> Void)?

    func requestPermission() async -> Bool {
        if holdNextPermissionRequest {
            holdNextPermissionRequest = false
            return await withCheckedContinuation { self.continuation = $0 }
        }
        return true
    }

    func resumePermission(granted: Bool) {
        continuation?.resume(returning: granted)
        continuation = nil
    }

    func startKeepalive() throws { isKeepaliveRunning = true }
    func stopKeepalive() { isKeepaliveRunning = false }
    func deactivateSession() { isKeepaliveRunning = false }
    func beginCapture(at url: URL, maxDuration _: TimeInterval, microphone _: MicrophoneChoice) throws -> any ActiveAudioCapture {
        isKeepaliveRunning = false
        return StubCapture(url: url)
    }
}

private actor QuickStubTranscriber: LocalTranscribing {
    nonisolated let engine: DictationEngine = .appleSpeech
    let languageName = "English"
    func prepare(progressHandler _: @escaping @Sendable (ModelPreparationProgress) -> Void) async throws {}
    func transcribe(_: URL) async throws -> String { "First dictation done." }
}