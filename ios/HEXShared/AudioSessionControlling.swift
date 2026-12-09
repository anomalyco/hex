import AVFAudio

/// The `AVAudioSession` calls Hex makes, so tests can check how it records and lets go.
protocol AudioSessionControlling: AnyObject {
    var isOtherAudioPlaying: Bool { get }
    var category: AVAudioSession.Category { get }
    var mode: AVAudioSession.Mode { get }
    var categoryOptions: AVAudioSession.CategoryOptions { get }
    /// The inputs the current category offers.
    var microphones: [Microphone] { get }
    /// The inputs currently active on the audio route.
    var currentInputs: [Microphone] { get }
    /// Whether the active Bluetooth input port has full-bandwidth high-quality recording enabled
    /// (`bluetoothMicrophoneExtension?.highQualityRecording.isEnabled` on iOS 26+); nil when no
    /// Bluetooth microphone extension applies.
    var isBluetoothHighQualityRecordingEnabled: Bool? { get }
    func setCategory(
        _ category: AVAudioSession.Category,
        mode: AVAudioSession.Mode,
        options: AVAudioSession.CategoryOptions
    ) throws
    /// Records from `microphone`, or from iOS's choice for nil.
    func prefer(_ microphone: Microphone?) throws
    func setActive(_ active: Bool, options: AVAudioSession.SetActiveOptions) throws
    func setAllowHapticsAndSystemSoundsDuringRecording(_ inValue: Bool) throws
    func setPrefersNoInterruptionsFromSystemAlerts(_ inValue: Bool) throws
}

extension AudioSessionControlling {
    var isBluetoothHighQualityRecordingEnabled: Bool? { nil }
    func setAllowHapticsAndSystemSoundsDuringRecording(_ inValue: Bool) throws {}
    func setPrefersNoInterruptionsFromSystemAlerts(_ inValue: Bool) throws {}
}

extension AVAudioSession: AudioSessionControlling {
    var microphones: [Microphone] {
        (availableInputs ?? []).map(Microphone.init)
    }

    var currentInputs: [Microphone] {
        currentRoute.inputs.map(Microphone.init)
    }

    var isBluetoothHighQualityRecordingEnabled: Bool? {
        guard #available(iOS 26.0, *) else { return nil }
        return currentRoute.inputs.first { $0.bluetoothMicrophoneExtension != nil }?
            .bluetoothMicrophoneExtension?.highQualityRecording.isEnabled
    }

    func prefer(_ microphone: Microphone?) throws {
        try setPreferredInput(microphone.flatMap { wanted in
            availableInputs?.first { $0.uid == wanted.uid }
        })
    }
}

/// WebKit owns the recording session and does not notify players when it deactivates.
/// Keep the pulse mixable if audio still plays, so unducking creates no fresh interruption.
/// Resuming a paused player remains that player's decision.
nonisolated enum InterruptedAudio {
    static func restoreAfterWebCapture(_ session: AudioSessionControlling, playingAtStart: Bool) throws {
        guard playingAtStart else { return }
        let options: AVAudioSession.CategoryOptions = session.isOtherAudioPlaying ? [.mixWithOthers] : []
        try session.setCategory(.playback, mode: .default, options: options)
        do {
            try session.setActive(true, options: [])
        } catch {
            try? session.setActive(false, options: .notifyOthersOnDeactivation)
            throw error
        }
        try session.setActive(false, options: .notifyOthersOnDeactivation)
    }
}
