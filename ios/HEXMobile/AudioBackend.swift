import AVFAudio
import Foundation
import os

nonisolated enum AudioSystemEvent: Equatable, Sendable {
    case interruptionBegan
    case interruptionEnded(shouldResume: Bool)
    /// An audio device disconnected. `lostInput` is true only when an active input route
    /// disappeared (not an output-only disconnect such as AirPods removed while recording
    /// on the iPhone's built-in microphone).
    case routeOldDeviceUnavailable(lostInput: Bool)
    case routeNewDeviceAvailable
    case mediaServicesReset
}

@MainActor
protocol ActiveAudioCapture: AnyObject {
    var url: URL { get }
    var isRecording: Bool { get }
    var currentTime: TimeInterval { get }
    func normalizedPowerLevel() -> Float
    func averagePowerDB() -> Float
    func stop()
}

extension ActiveAudioCapture {
    func averagePowerDB() -> Float {
        DotScopeSimulation.loudness(fromNormalized: normalizedPowerLevel())
    }
}

@MainActor
protocol AudioManaging: AnyObject {
    var isKeepaliveRunning: Bool { get }
    var recordPermission: AVAudioApplication.recordPermission { get }
    var delegatesLowerAudioToKeyboard: Bool { get set }
    var appDucksOtherAudio: Bool { get }
    var sessionNeedsDeactivationToRestoreOtherAudio: Bool { get }
    var onSystemEvent: ((AudioSystemEvent) -> Void)? { get set }
    var onUnexpectedCaptureEnd: ((URL, Bool) -> Void)? { get set }

    func requestPermission() async -> Bool
    /// Holds the iPhone's microphone between dictations (`MicrophoneRoute.keepalive`).
    func startKeepalive() throws
    func stopKeepalive()
    func deactivateSession()
    /// Records from `microphone`'s input for this route (`MicrophoneRoute.capture`).
    func beginCapture(at url: URL, maxDuration: TimeInterval, microphone: MicrophoneChoice) throws -> any ActiveAudioCapture
}

extension AudioManaging {
    var recordPermission: AVAudioApplication.recordPermission { AVAudioApplication.shared.recordPermission }
    var delegatesLowerAudioToKeyboard: Bool { get { false } set {} }
    var appDucksOtherAudio: Bool { false }
    var sessionNeedsDeactivationToRestoreOtherAudio: Bool { false }
}

/// Keeps AVAudioRecorders that stopped or failed to start alive until their audio queue is
/// done calling back.
///
/// A recorder's AudioQueue input callback reads the recorder (a weak reference inside it) on
/// the queue's own thread. When the queue fails or stops from inside that callback (no
/// microphone, a lost route), it is disposed asynchronously and callbacks it already fetched
/// are still delivered. Freeing the recorder in that window crashed Hex in `objc_loadWeak`
/// (`AudioRecorderAQInputCallback`) when the microphone failed during the keyboard's switch to
/// Hex. Nothing reports when the last callback has run, so a retired recorder is held for
/// `holdTime`: the queue takes about a millisecond to wind down, and a stopped recorder costs
/// next to nothing to keep.
@MainActor
final class RetiredRecorders {
    static let shared = RetiredRecorders()
    static let holdTime: Duration = .seconds(5)

    private var held: [UInt64: AnyObject] = [:]
    private var nextToken: UInt64 = 0

    /// Recorders still held.
    var count: Int { held.count }

    func hold(_ recorder: AnyObject, for duration: Duration = holdTime) {
        nextToken &+= 1
        let token = nextToken
        held[token] = recorder
        Task { [weak self] in
            try? await Task.sleep(for: duration)
            self?.held[token] = nil
        }
    }
}

@MainActor
private final class RecorderCaptureAdapter: NSObject, ActiveAudioCapture, AVAudioRecorderDelegate {
    let url: URL
    private let recorder: AVAudioRecorder
    private let onTeardown: @MainActor () -> Void
    private let onFinish: @MainActor (URL, Bool) -> Void
    private var explicitlyStopped = false

    init(
        url: URL,
        recorder: AVAudioRecorder,
        onTeardown: @escaping @MainActor () -> Void,
        onFinish: @escaping @MainActor (URL, Bool) -> Void
    ) {
        self.url = url
        self.recorder = recorder
        self.onTeardown = onTeardown
        self.onFinish = onFinish
        super.init()
        recorder.delegate = self
    }

    var isRecording: Bool {
        recorder.isRecording
    }

    var currentTime: TimeInterval {
        recorder.currentTime
    }

    func averagePowerDB() -> Float {
        recorder.updateMeters()
        return recorder.averagePower(forChannel: 0)
    }

    func normalizedPowerLevel() -> Float {
        let decibels = averagePowerDB()
        return max(0, min(1, (decibels + 48) / 48))
    }

    func stop() {
        guard !explicitlyStopped else { return }
        explicitlyStopped = true
        recorder.delegate = nil
        recorder.stop()
        onTeardown()
        // The controller drops this capture next; its queue may still be calling back.
        RetiredRecorders.shared.hold(recorder)
    }

    nonisolated func audioRecorderDidFinishRecording(
        _ recorder: AVAudioRecorder,
        successfully flag: Bool
    ) {
        Task { @MainActor [weak self] in
            guard let self, !self.explicitlyStopped else { return }
            self.onTeardown()
            self.onFinish(self.url, flag)
        }
    }
}

@MainActor
final class SystemAudioManager: AudioManaging {
    private static let log = Logger(subsystem: "anomaly.hex.mobile", category: "audio")
    private let session: any AudioSessionControlling
    private let voiceIsolation: VoiceIsolationSettings
    private let whileDictating: WhileDictatingAudioSettings
    private var engine = AVAudioEngine()
    private var tapInstalled = false
    private var suppressedAlertInterruptions = false
    private var activeCaptureToken: UInt64 = 0
    private var sessionActive = false
    /// The session a meeting records with (`SystemMeetingMicrophone`), rather than dictation's.
    var isForMeeting = false
    var delegatesLowerAudioToKeyboard = false
    var appDucksOtherAudio: Bool {
        sessionActive && (session.categoryOptions.contains(.duckOthers)
            || !session.categoryOptions.contains(.mixWithOthers))
    }

    var sessionNeedsDeactivationToRestoreOtherAudio: Bool {
        sessionActive && (
            session.mode == .voiceChat
                || session.categoryOptions.contains(.allowBluetoothHFP)
                || session.categoryOptions.contains(.duckOthers)
                || session.categoryOptions.contains(.interruptSpokenAudioAndMixWithOthers)
                || !session.categoryOptions.contains(.mixWithOthers)
        )
    }
    private var lastHighQualityBluetoothInputUID: String?
    private var routeAddedNewDevice = false
    private var fellBackFromHighQualityBluetooth = false
    nonisolated(unsafe) private var observers: [NSObjectProtocol] = []

    var onSystemEvent: ((AudioSystemEvent) -> Void)?
    var onUnexpectedCaptureEnd: ((URL, Bool) -> Void)?

    var isKeepaliveRunning: Bool {
        engine.isRunning
    }

    init(
        session: any AudioSessionControlling = AVAudioSession.sharedInstance(),
        voiceIsolation: VoiceIsolationSettings = VoiceIsolationSettings(),
        whileDictating: WhileDictatingAudioSettings = WhileDictatingAudioSettings()
    ) {
        self.session = session
        self.voiceIsolation = voiceIsolation
        self.whileDictating = whileDictating
        installNotifications()
    }

    deinit {
        for token in observers {
            NotificationCenter.default.removeObserver(token)
        }
    }

    func requestPermission() async -> Bool {
        await withCheckedContinuation { continuation in
            AVAudioApplication.requestRecordPermission { granted in
                continuation.resume(returning: granted)
            }
        }
    }

    func startKeepalive() throws {
        stopKeepalive()
        try configureAudioSession(recordingFrom: nil)

        // Changing the session (a dictation's own input, or a route change) can move the
        // hardware to another sample rate. An engine built before that keeps the old input
        // format, and installTap raises an Objective-C exception Swift can't catch, so build a
        // fresh engine for the current route and tap with the format the hardware reports.
        engine = AVAudioEngine()
        let input = engine.inputNode
        let format = input.inputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0,
              input.outputFormat(forBus: 0).sampleRate == format.sampleRate
        else {
            throw CocoaError(.coderInvalidValue)
        }

        input.installTap(
            onBus: 0,
            bufferSize: 4_096,
            format: format,
            block: Self.discardSamples
        )
        tapInstalled = true
        engine.prepare()
        do {
            try engine.start()
            try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
        } catch {
            // Leave nothing half-installed: no tap on an engine that never ran.
            stopKeepalive()
            throw error
        }
    }

    func stopKeepalive() {
        if tapInstalled {
            engine.inputNode.removeTap(onBus: 0)
            tapInstalled = false
        }
        if engine.isRunning {
            engine.stop()
        }
        engine.reset()
    }

    private func resetAlertInterruptionPreference() {
        guard suppressedAlertInterruptions else { return }
        suppressedAlertInterruptions = false
        if #available(iOS 26.0, *) {
            try? session.setPrefersNoInterruptionsFromSystemAlerts(false)
        }
    }

    private func teardownCapture(token: UInt64) {
        guard activeCaptureToken == token else { return }
        resetAlertInterruptionPreference()
    }

    func deactivateSession() {
        // The session is the app's: dictation letting go of it must not end a meeting's recording.
        guard isForMeeting || !MeetingMicrophoneHold.isHeld else { return }
        activeCaptureToken &+= 1
        stopKeepalive()
        lastHighQualityBluetoothInputUID = nil
        routeAddedNewDevice = false
        fellBackFromHighQualityBluetooth = false
        resetAlertInterruptionPreference()
        do {
            try releaseSession()
        } catch {
            // releaseSession logs the error; keepalive must not reactivate over a failed release.
        }
    }

    private func releaseSession() throws {
        do {
            try session.setActive(false, options: .notifyOthersOnDeactivation)
            sessionActive = false
        } catch {
            let code = (error as NSError).code
            Self.log.error("audio_session_deactivation_failed code=\(code, privacy: .public)")
            throw error
        }
    }

    func beginCapture(
        at url: URL,
        maxDuration: TimeInterval,
        microphone: MicrophoneChoice
    ) throws -> any ActiveAudioCapture {
        activeCaptureToken &+= 1
        let captureToken = activeCaptureToken
        stopKeepalive()
        try configureAudioSession(recordingFrom: microphone)

        let settings: [String: Any] = [
            AVFormatIDKey: kAudioFormatLinearPCM,
            AVSampleRateKey: 16_000,
            AVNumberOfChannelsKey: 1,
            AVLinearPCMBitDepthKey: 16,
            AVLinearPCMIsBigEndianKey: false,
            AVLinearPCMIsFloatKey: false,
        ]
        let recorder: AVAudioRecorder
        do {
            recorder = try AVAudioRecorder(url: url, settings: settings)
        } catch {
            resetAlertInterruptionPreference()
            throw error
        }
        recorder.isMeteringEnabled = true
        recorder.prepareToRecord()
        guard recorder.record(forDuration: maxDuration) else {
            // The microphone didn't start (none in the simulator, or one another app holds).
            // The recorder's queue made it this far and is still winding down: freeing the
            // recorder here crashed Hex on the queue's thread.
            recorder.stop()
            resetAlertInterruptionPreference()
            RetiredRecorders.shared.hold(recorder)
            throw CocoaError(.fileWriteUnknown)
        }

        if #available(iOS 26.0, *),
           MicrophoneRoute.usesHighQualityBluetooth(allowingBluetooth: microphone.allowsBluetooth, voiceIsolation: voiceIsolation.isEnabled),
           let highQualityEnabled = session.isBluetoothHighQualityRecordingEnabled {
            let portRaw = session.currentInputs.first?.port.rawValue ?? "default"
            Self.log.notice(
                "Bluetooth capture port=\(portRaw, privacy: .public) highQualityRecording.isEnabled=\(highQualityEnabled, privacy: .public)"
            )
        }

        return RecorderCaptureAdapter(
            url: url,
            recorder: recorder,
            onTeardown: { [weak self] in self?.teardownCapture(token: captureToken) },
            onFinish: { [weak self] finishedURL, ok in
                self?.onUnexpectedCaptureEnd?(finishedURL, ok)
            }
        )
    }

    /// The default capture and every idle keepalive mix with other audio. Labs › While
    /// dictating changes only active capture; restoration deactivates before idle mixing.
    /// Background keyboard Lower audio is asserted by the foreground extension.
    ///
    /// A dictation records from Settings › Microphone's input for this route
    /// (`MicrophoneRoute.capture`): with Automatic (the default) a wired headset's
    /// microphone, the car's in CarPlay, else the iPhone's; Bluetooth hands-free microphones
    /// only with Bluetooth, the one choice that adds `.allowBluetoothHFP` (and on iOS 26+
    /// without Voice Isolation, `.bluetoothHighQualityRecording` in `.default` mode). The
    /// keepalive (`choice` nil) stays on the iPhone's microphone without HFP, so a warm session
    /// never holds a car or headset in call audio between dictations. The input is always set,
    /// never left to an earlier preference or to iOS, which routes HFP and CarPlay first.
    ///
    /// No preferred sample rate: `.playAndRecord` runs the microphone and the output at one
    /// hardware rate, so asking for 16 kHz moved everything the iPhone played and recorded (a
    /// screen recording's audio too) to 16 kHz for as long as Hex held the session, and back
    /// at its end. The hardware keeps its own rate: the recorder writes 16 kHz itself, and the
    /// keepalive taps whatever format the hardware reports.
    ///
    /// Labs › Voice isolation records in `.voiceChat` mode, whose voice processing lets
    /// Control Center's Mic Mode offer Voice Isolation while Hex records; high-quality
    /// Bluetooth recording on iOS 26+ uses `.default` mode (the only mode it supports), and
    /// every other path keeps `.measurement`.
    ///
    /// The category is set only when it changes: on iOS 27 setting it again, even unchanged,
    /// while Hex is in the background asks iOS to interrupt others, which it refuses there
    /// ("can't stop others because it is in the background"), so a warm session's dictation
    /// failed with "Another app is using audio" (cannotInterruptOthers, TestFlight build 129).
    func configureAudioSession(recordingFrom choice: MicrophoneChoice?) throws {
        // A foreground keyboard owns Lower audio for its background capture. Preserve the
        // entire live warm route: even an unchanged setCategory can fail on iOS 27.
        let delegated = choice != nil && delegatesLowerAudioToKeyboard && whileDictating.behavior == .lowerAudio
        if delegated && sessionActive { return }
        let choice = delegated ? nil : choice
        if choice == nil, sessionNeedsDeactivationToRestoreOtherAudio {
            try releaseSession()
        }
        do {
            try configureRequestedSession(recordingFrom: choice)
        } catch where (error as NSError).code == 560_557_684 {
            // iOS refuses interrupting category transitions from the background. Keep the
            // live mixing route, or activate a plain built-in mixing route if it changed.
            Self.log.notice("audio_session_background_fallback code=560557684")
            // setCategory may have succeeded on the live warm session before setActive
            // refused. Release its duck/pause assertion before falling back to mixing.
            if sessionNeedsDeactivationToRestoreOtherAudio {
                try releaseSession()
            }
            try configureRequestedSession(recordingFrom: choice == nil ? nil : .iPhone, fallback: true)
        }
    }

    private func configureRequestedSession(recordingFrom choice: MicrophoneChoice?, fallback: Bool = false) throws {
        let allowingBluetooth = !fallback && (choice?.allowsBluetooth ?? false)
        // Voice processing belongs to the dictation, never the idle warm window.
        let voiceIsolationEnabled = !fallback && choice != nil && voiceIsolation.isEnabled
        let wantsHighQualityBluetooth = MicrophoneRoute.usesHighQualityBluetooth(
            allowingBluetooth: allowingBluetooth,
            voiceIsolation: voiceIsolationEnabled
        )
        if !wantsHighQualityBluetooth {
            lastHighQualityBluetoothInputUID = nil
            fellBackFromHighQualityBluetooth = false
        }
        let currentBluetoothUID = wantsHighQualityBluetooth
            ? MicrophoneRoute.capture(.bluetooth, from: session.microphones)?.uid
            : nil
        let sameSettledBluetoothDevice = wantsHighQualityBluetooth
            && !routeAddedNewDevice
            && lastHighQualityBluetoothInputUID != nil
            && currentBluetoothUID == lastHighQualityBluetoothInputUID

        var effectiveHighQuality = wantsHighQualityBluetooth && !(sameSettledBluetoothDevice && fellBackFromHighQualityBluetooth)
        let behavior: WhileDictatingAudioBehavior = choice == nil || fallback ? .doNothing : whileDictating.behavior
        let options = captureOptions(MicrophoneRoute.categoryOptions(
            allowingBluetooth: allowingBluetooth,
            voiceIsolation: voiceIsolationEnabled,
            highQualityAvailable: effectiveHighQuality
        ), behavior: behavior)
        let mode = MicrophoneRoute.mode(
            allowingBluetooth: allowingBluetooth,
            voiceIsolation: voiceIsolationEnabled,
            highQualityAvailable: effectiveHighQuality
        )
        // `.voiceChat` adds `.allowBluetoothHFP` itself. On iOS 26+, a non-HQ Bluetooth car kit
        // may strip `.bluetoothHighQualityRecording` from `categoryOptions` while keeping
        // `.default` mode: tolerate that omission ONLY while staying on the same Bluetooth input
        // so switching from a car kit to AirPods re-applies `setCategory` instead of pinning HFP.
        var implicit: AVAudioSession.CategoryOptions = mode == .voiceChat ? [.allowBluetoothHFP] : []
        if #available(iOS 26.0, *), effectiveHighQuality, sameSettledBluetoothDevice {
            implicit.insert(.bluetoothHighQualityRecording)
        }
        if session.category != .playAndRecord || session.mode != mode
            || session.categoryOptions.subtracting(implicit) != options.subtracting(implicit) {
            routeAddedNewDevice = false
            do {
                try session.setCategory(.playAndRecord, mode: mode, options: options)
                fellBackFromHighQualityBluetooth = false
            } catch where effectiveHighQuality && (error as NSError).code != 560_557_684 {
                let fallbackMode = MicrophoneRoute.mode(
                    allowingBluetooth: allowingBluetooth,
                    voiceIsolation: false,
                    highQualityAvailable: false
                )
                let fallbackOptions = captureOptions(MicrophoneRoute.categoryOptions(
                    allowingBluetooth: allowingBluetooth,
                    voiceIsolation: false,
                    highQualityAvailable: false
                ), behavior: behavior)
                try session.setCategory(.playAndRecord, mode: fallbackMode, options: fallbackOptions)
                effectiveHighQuality = false
                fellBackFromHighQualityBluetooth = true
            }
        }
        try session.setActive(true, options: [])
        sessionActive = true
        try? session.setAllowHapticsAndSystemSoundsDuringRecording(true)
        if #available(iOS 26.0, *), effectiveHighQuality {
            try? session.setPrefersNoInterruptionsFromSystemAlerts(true)
            suppressedAlertInterruptions = true
        } else {
            resetAlertInterruptionPreference()
        }
        let inputs = session.microphones
        let input = choice.map { MicrophoneRoute.capture($0, from: inputs) } ?? MicrophoneRoute.keepalive(from: inputs)
        if wantsHighQualityBluetooth {
            lastHighQualityBluetoothInputUID = input?.uid
        }
        try? session.prefer(input)
    }

    /// The app's own capture policy, including background system-intent recordings.
    private func captureOptions(
        _ base: AVAudioSession.CategoryOptions,
        behavior: WhileDictatingAudioBehavior
    ) -> AVAudioSession.CategoryOptions {
        switch behavior {
        case .doNothing:
            return base
        case .lowerAudio:
            return base.union([.duckOthers, .interruptSpokenAudioAndMixWithOthers])
        case .pauseMedia:
            return base.subtracting(.mixWithOthers)
        }
    }

    /// Whether an `.oldDeviceUnavailable` route change actually removed an active input device.
    /// Disconnecting A2DP headphones while recording from the iPhone's built-in microphone leaves
    /// the built-in mic in both `previousInputs` and `currentInputs`, so active dictation keeps
    /// recording instead of being cut off mid-sentence.
    nonisolated static func didLoseAudioInput(
        previousInputs: [Microphone]?,
        currentInputs: [Microphone]
    ) -> Bool {
        guard let previousInputs else { return true }
        guard !previousInputs.isEmpty else { return false }
        return previousInputs.contains { previous in
            !currentInputs.contains { current in
                current.uid == previous.uid && current.port == previous.port
            }
        }
    }

    nonisolated private static func discardSamples(
        _ buffer: AVAudioPCMBuffer,
        at time: AVAudioTime
    ) {}

    private func installNotifications() {
        let center = NotificationCenter.default

        // Xcode 27's SDK ships with Swift 6.4. Older SDKs keep the legacy observer below.
        #if compiler(>=6.4)
        if #available(iOS 27.0, *) {
            observers.append(center.addObserver(
                forName: AVAudioSession.resumptionRecommendationNotification,
                object: AVAudioSession.sharedInstance(), queue: .main
            ) { [weak self] notification in
                let context = notification.userInfo?[AVAudioSession.resumptionContextKey]
                    as? AVAudioSession.ResumptionContext
                MainActor.assumeIsolated {
                    guard let context else { return }
                    self?.onSystemEvent?(.interruptionEnded(shouldResume: context.recommendation == .shouldResume))
                }
            })
        }
        #endif

        observers.append(
            center.addObserver(
                forName: AVAudioSession.interruptionNotification,
                object: AVAudioSession.sharedInstance(),
                queue: .main
            ) { [weak self] notification in
                let typeRaw = notification.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt
                let optionsRaw = notification.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt
                MainActor.assumeIsolated {
                    guard let self,
                          let typeRaw,
                          let type = AVAudioSession.InterruptionType(rawValue: typeRaw) else {
                        return
                    }
                    switch type {
                    case .began:
                        self.onSystemEvent?(.interruptionBegan)
                    case .ended:
                        #if compiler(>=6.4)
                        if #available(iOS 27.0, *) { return }
                        #endif
                        let options = AVAudioSession.InterruptionOptions(rawValue: optionsRaw ?? 0)
                        self.onSystemEvent?(.interruptionEnded(shouldResume: options.contains(.shouldResume)))
                    @unknown default:
                        break
                    }
                }
            }
        )

        observers.append(
            center.addObserver(
                forName: AVAudioSession.routeChangeNotification,
                object: AVAudioSession.sharedInstance(),
                queue: .main
            ) { [weak self] notification in
                let reasonRaw = notification.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
                let previousInputs = (notification.userInfo?[AVAudioSessionRouteChangePreviousRouteKey] as? AVAudioSessionRouteDescription)?
                    .inputs
                    .map(Microphone.init)
                MainActor.assumeIsolated {
                    guard let self,
                          let reasonRaw,
                          let reason = AVAudioSession.RouteChangeReason(rawValue: reasonRaw) else {
                        return
                    }
                    switch reason {
                    case .oldDeviceUnavailable:
                        let lostInput = Self.didLoseAudioInput(
                            previousInputs: previousInputs,
                            currentInputs: self.session.currentInputs
                        )
                        self.onSystemEvent?(.routeOldDeviceUnavailable(lostInput: lostInput))
                    case .newDeviceAvailable:
                        self.routeAddedNewDevice = true
                        self.onSystemEvent?(.routeNewDeviceAvailable)
                    default:
                        break
                    }
                }
            }
        )

        observers.append(
            center.addObserver(
                forName: AVAudioSession.mediaServicesWereResetNotification,
                object: AVAudioSession.sharedInstance(),
                queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    self.tapInstalled = false
                    self.sessionActive = false
                    self.suppressedAlertInterruptions = false
                    self.lastHighQualityBluetoothInputUID = nil
                    self.routeAddedNewDevice = false
                    self.fellBackFromHighQualityBluetooth = false
                    self.engine = AVAudioEngine()
                    self.onSystemEvent?(.mediaServicesReset)
                }
            }
        )
    }
}