import AVFAudio
import XCTest
@testable import HEX

/// No microphone or other app is needed: exercise the real session policy against its API.
final class RecordingAudioSession: AudioSessionControlling {
    enum Call: Equatable {
        case category(AVAudioSession.Mode, AVAudioSession.CategoryOptions)
        case active(Bool, AVAudioSession.SetActiveOptions)
    }

    var calls: [Call] = []
    var isOtherAudioPlaying = true
    var category: AVAudioSession.Category = .soloAmbient
    var mode: AVAudioSession.Mode = .default
    var categoryOptions: AVAudioSession.CategoryOptions = []
    var microphones: [Microphone] = []
    var currentInputs: [Microphone] = []
    var refuseNextCategory = false
    var refuseNextActivation = false
    var refuseDeactivation = false

    func setCategory(
        _ category: AVAudioSession.Category,
        mode: AVAudioSession.Mode,
        options: AVAudioSession.CategoryOptions
    ) throws {
        calls.append(.category(mode, options))
        if refuseNextCategory {
            refuseNextCategory = false
            throw NSError(domain: NSOSStatusErrorDomain, code: 560_557_684)
        }
        self.category = category
        self.mode = mode
        categoryOptions = options
    }

    func prefer(_ microphone: Microphone?) throws {}

    func setActive(_ active: Bool, options: AVAudioSession.SetActiveOptions) throws {
        calls.append(.active(active, options))
        if active, refuseNextActivation {
            refuseNextActivation = false
            throw NSError(domain: NSOSStatusErrorDomain, code: 560_557_684)
        }
        if !active, refuseDeactivation {
            throw NSError(domain: NSOSStatusErrorDomain, code: -1)
        }
    }
}

@MainActor
final class WhileDictatingAudioTests: XCTestCase {
    private var suite = ""
    private var defaults: UserDefaults!
    private let mixing: AVAudioSession.CategoryOptions = [.mixWithOthers, .allowBluetoothA2DP, .defaultToSpeaker]

    override func setUp() async throws {
        suite = "hex.audio.tests.\(UUID().uuidString)"
        defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suite)
    }

    private func manager(_ session: RecordingAudioSession) -> SystemAudioManager {
        SystemAudioManager(
            session: session,
            voiceIsolation: VoiceIsolationSettings(defaults: defaults),
            whileDictating: WhileDictatingAudioSettings(defaults: defaults)
        )
    }

    func testDelegatedLowerAudioLeavesTheEntireWarmSessionUntouched() throws {
        WhileDictatingAudioSettings(defaults: defaults).behavior = .lowerAudio
        VoiceIsolationSettings(defaults: defaults).isEnabled = true
        let session = RecordingAudioSession()
        let audio = manager(session)
        try audio.configureAudioSession(recordingFrom: nil)
        audio.delegatesLowerAudioToKeyboard = true
        for microphone in MicrophoneChoice.allCases {
            session.calls.removeAll()
            try audio.configureAudioSession(recordingFrom: microphone)
            XCTAssertTrue(session.calls.isEmpty, "no background category or activation mutation")
            XCTAssertEqual(session.categoryOptions, mixing)
            XCTAssertFalse(audio.appDucksOtherAudio)
            XCTAssertFalse(audio.sessionNeedsDeactivationToRestoreOtherAudio)
        }
        audio.delegatesLowerAudioToKeyboard = false
        try audio.configureAudioSession(recordingFrom: .automatic)
        XCTAssertTrue(audio.appDucksOtherAudio, "foreground and system-intent captures still duck")
        try audio.configureAudioSession(recordingFrom: nil)
        audio.delegatesLowerAudioToKeyboard = true
        WhileDictatingAudioSettings(defaults: defaults).behavior = .pauseMedia
        try audio.configureAudioSession(recordingFrom: .automatic)
        XCTAssertFalse(session.categoryOptions.contains(.mixWithOthers))
        XCTAssertTrue(audio.appDucksOtherAudio, "Pause media always stays in the app")
    }

    func testSettingsDefaultDoesNotWriteAndAllChoicesPersist() {
        let settings = WhileDictatingAudioSettings(defaults: defaults)
        XCTAssertEqual(settings.behavior, .doNothing)
        XCTAssertNil(defaults.object(forKey: WhileDictatingAudioSettings.behaviorKey))
        for value in WhileDictatingAudioBehavior.allCases {
            settings.behavior = value
            XCTAssertEqual(WhileDictatingAudioSettings(defaults: defaults).behavior, value)
            XCTAssertEqual(defaults.string(forKey: WhileDictatingAudioSettings.behaviorKey), value.rawValue)
        }
        defaults.set("future-choice", forKey: WhileDictatingAudioSettings.behaviorKey)
        XCTAssertEqual(settings.behavior, .doNothing)
        XCTAssertEqual(defaults.string(forKey: WhileDictatingAudioSettings.behaviorKey), "future-choice")
    }

    func testLaunchArgumentRequiresAnExplicitValidChoice() {
        let settings = WhileDictatingAudioSettings(defaults: defaults)
        for arguments in [[], [WhileDictatingAudioSettings.launchArgument],
                          [WhileDictatingAudioSettings.launchArgument, "invalid"]] {
            settings.applyLaunchArguments(arguments)
            XCTAssertNil(defaults.object(forKey: WhileDictatingAudioSettings.behaviorKey))
        }
        for value in WhileDictatingAudioBehavior.allCases {
            settings.applyLaunchArguments([WhileDictatingAudioSettings.launchArgument, value.rawValue])
            XCTAssertEqual(settings.behavior, value)
        }
    }

    func testOnlyActiveCaptureUsesTheLabAndIdleAlwaysMixes() throws {
        for behavior in WhileDictatingAudioBehavior.allCases {
            WhileDictatingAudioSettings(defaults: defaults).behavior = behavior
            for microphone in MicrophoneChoice.allCases {
                let session = RecordingAudioSession()
                let audio = manager(session)
                try audio.configureAudioSession(recordingFrom: nil)
                XCTAssertEqual(session.categoryOptions, mixing)
                XCTAssertEqual(session.mode, .measurement)

                try audio.configureAudioSession(recordingFrom: microphone)
                switch behavior {
                case .doNothing:
                    XCTAssertTrue(session.categoryOptions.contains(.mixWithOthers))
                    XCTAssertFalse(session.categoryOptions.contains(.duckOthers))
                case .lowerAudio:
                    XCTAssertTrue(session.categoryOptions.contains(.duckOthers))
                    XCTAssertTrue(session.categoryOptions.contains(.interruptSpokenAudioAndMixWithOthers))
                case .pauseMedia:
                    XCTAssertFalse(session.categoryOptions.contains(.mixWithOthers))
                    XCTAssertFalse(session.categoryOptions.contains(.duckOthers))
                }
                session.calls.removeAll()
                try audio.configureAudioSession(recordingFrom: nil)
                if behavior != .doNothing || microphone == .bluetooth {
                    XCTAssertEqual(session.calls.first, .active(false, .notifyOthersOnDeactivation))
                    XCTAssertTrue(session.calls.contains(.active(true, [])))
                } else {
                    XCTAssertFalse(session.calls.contains(.active(false, .notifyOthersOnDeactivation)))
                    XCTAssertFalse(session.calls.contains { if case .category = $0 { true } else { false } })
                }
                XCTAssertEqual(session.categoryOptions, mixing)
                XCTAssertEqual(session.mode, .measurement)
            }
        }
    }

    func testChangingTheLabWhileIdleNeverDucksEvenWithVoiceIsolation() throws {
        VoiceIsolationSettings(defaults: defaults).isEnabled = true
        let session = RecordingAudioSession()
        let audio = manager(session)
        for value in WhileDictatingAudioBehavior.allCases {
            WhileDictatingAudioSettings(defaults: defaults).behavior = value
            try audio.configureAudioSession(recordingFrom: nil)
            XCTAssertEqual(session.categoryOptions, mixing)
            XCTAssertEqual(session.mode, .measurement)
        }
        XCTAssertEqual(session.calls.filter { if case .category = $0 { true } else { false } }.count, 1)
    }

    func testBothBackgroundCategoryAndActivationRefusalsFallBackToMixing() throws {
        for value in [WhileDictatingAudioBehavior.lowerAudio, .pauseMedia] {
            WhileDictatingAudioSettings(defaults: defaults).behavior = value
            for refuseCategory in [true, false] {
                let session = RecordingAudioSession()
                let audio = manager(session)
                try audio.configureAudioSession(recordingFrom: nil)
                session.calls.removeAll()
                session.refuseNextCategory = refuseCategory
                session.refuseNextActivation = !refuseCategory
                try audio.configureAudioSession(recordingFrom: .automatic)
                XCTAssertEqual(session.categoryOptions, mixing)
                XCTAssertEqual(session.calls.last, .active(true, []))
                XCTAssertEqual(
                    session.calls.contains(.active(false, .notifyOthersOnDeactivation)),
                    !refuseCategory,
                    "a category applied before failed activation must notify before fallback"
                )
                XCTAssertEqual(WhileDictatingAudioSettings(defaults: defaults).behavior, value)
            }
        }
    }

    func testCapturePolicyIsReleasedEvenIfThePreferenceChangesBeforeStop() throws {
        let settings = WhileDictatingAudioSettings(defaults: defaults)
        settings.behavior = .lowerAudio
        let session = RecordingAudioSession()
        let audio = manager(session)
        try audio.configureAudioSession(recordingFrom: .automatic)
        settings.behavior = .doNothing
        XCTAssertTrue(audio.sessionNeedsDeactivationToRestoreOtherAudio)
        session.calls.removeAll()
        try audio.configureAudioSession(recordingFrom: nil)
        XCTAssertEqual(session.calls.first, .active(false, .notifyOthersOnDeactivation))
        XCTAssertEqual(session.categoryOptions, mixing)
    }

    func testFailedReleaseCannotBeHiddenByReactivatingKeepalive() throws {
        WhileDictatingAudioSettings(defaults: defaults).behavior = .pauseMedia
        let session = RecordingAudioSession()
        let audio = manager(session)
        try audio.configureAudioSession(recordingFrom: .automatic)
        session.calls.removeAll()
        session.refuseDeactivation = true
        XCTAssertThrowsError(try audio.configureAudioSession(recordingFrom: nil))
        XCTAssertEqual(session.calls, [.active(false, .notifyOthersOnDeactivation)])
    }

    func testKeyboardCategoryOptionsStayMixableWithoutDuckingForEveryLabChoice() {
        for behavior in WhileDictatingAudioBehavior.allCases {
            WhileDictatingAudioSettings(defaults: defaults).behavior = behavior
            for bluetooth in [false, true] {
                for isolation in [false, true] {
                    let options = MicrophoneRoute.categoryOptions(
                        allowingBluetooth: bluetooth, voiceIsolation: isolation
                    )
                    XCTAssertTrue(options.contains(.mixWithOthers))
                    XCTAssertFalse(options.contains(.duckOthers))
                    XCTAssertFalse(options.contains(.interruptSpokenAudioAndMixWithOthers))
                }
            }
        }
    }
}