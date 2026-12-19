import AVFAudio

/// Settings › Dictation › Microphone: what dictation records from while a car, headset or
/// headphones are connected. The app's recorder and the keyboard's capture page both follow it.
nonisolated enum MicrophoneChoice: String, CaseIterable, Sendable {
    /// A wired or USB headset's microphone, the car's in CarPlay, otherwise the iPhone's:
    /// Bluetooth headphones keep playing at full quality, and nothing waits for call audio.
    case automatic
    /// Always the iPhone's own microphone.
    case iPhone
    /// Bluetooth hands-free microphones too: AirPods, headsets and Bluetooth car kits, which
    /// record full-bandwidth audio on supported AirPods (iOS 26+) or call audio (8–16 kHz) elsewhere.
    case bluetooth

    var label: String {
        switch self {
        case .automatic: String(localized: "Automatic")
        case .iPhone: String(localized: "iPhone")
        case .bluetooth: String(localized: "Bluetooth")
        }
    }

    var detail: String {
        switch self {
        case .automatic: String(localized: "Wired or USB headset, CarPlay car mic, otherwise iPhone")
        case .iPhone: String(localized: "Keeps music playing and starts faster")
        case .bluetooth: String(localized: "AirPods and car mics; call quality when full quality isn't supported")
        }
    }

    /// Whether a capture may record from a Bluetooth hands-free microphone, which needs
    /// `.allowBluetoothHFP` in the session's category.
    var allowsBluetooth: Bool { self == .bluetooth }
}

/// An input iOS offers (`AVAudioSessionPortDescription`), as a value tests can make.
nonisolated struct Microphone: Equatable, Sendable {
    let uid: String
    let name: String
    let port: AVAudioSession.Port

    init(uid: String, name: String, port: AVAudioSession.Port) {
        self.uid = uid
        self.name = name
        self.port = port
    }

    init(_ description: AVAudioSessionPortDescription) {
        self.init(uid: description.uid, name: description.portName, port: description.portType)
    }
}

/// Which of the inputs iOS offers a dictation and the warm session record from.
nonisolated enum MicrophoneRoute {
    private static var systemSupportsHighQualityBluetooth: Bool {
        if #available(iOS 26.0, *) { return true }
        return false
    }

    /// The input a dictation records from; nil when none of the choice's kinds is offered.
    ///
    /// Automatic takes a wired or USB headset's microphone (close to the mouth, no call audio)
    /// and, in CarPlay, the car's: the one the car has for its driver, which Siri and calls
    /// use, where the iPhone's would hear the car's speakers and the road. A Bluetooth car kit
    /// can't be told from headphones, so it takes `bluetooth`.
    static func capture(_ choice: MicrophoneChoice, from inputs: [Microphone]) -> Microphone? {
        let order: [AVAudioSession.Port] = switch choice {
        case .iPhone: [.builtInMic]
        case .automatic: [.headsetMic, .usbAudio, .carAudio, .builtInMic]
        case .bluetooth: [.headsetMic, .usbAudio, .carAudio, .bluetoothHFP, .bluetoothLE, .builtInMic]
        }
        for port in order {
            if let input = inputs.first(where: { $0.port == port }) { return input }
        }
        return nil
    }

    /// The warm session's keepalive, which holds the microphone between dictations: always the
    /// iPhone's, so a warm session never keeps a car or headset in call audio for its minutes.
    /// Each dictation moves to its own input as it starts.
    static func keepalive(from inputs: [Microphone]) -> Microphone? {
        inputs.first { $0.port == .builtInMic }
    }

    /// Whether a Bluetooth recording asks iOS 26+ for full-bandwidth Bluetooth audio
    /// (`.bluetoothHighQualityRecording`), which is compatible only with `.default` mode and
    /// falls back to `.allowBluetoothHFP` when the headset or region doesn't support it.
    static func usesHighQualityBluetooth(
        allowingBluetooth: Bool,
        voiceIsolation: Bool = false,
        highQualityAvailable: Bool = systemSupportsHighQualityBluetooth
    ) -> Bool {
        allowingBluetooth && !voiceIsolation && highQualityAvailable
    }

    /// The session mode for recording: `.voiceChat` for Voice Isolation, `.default` when asking
    /// iOS 26+ for full-bandwidth Bluetooth recording, and `.measurement` otherwise (including
    /// the warm keepalive and built-in/wired microphones).
    static func mode(
        allowingBluetooth: Bool,
        voiceIsolation: Bool = false,
        highQualityAvailable: Bool = systemSupportsHighQualityBluetooth
    ) -> AVAudioSession.Mode {
        if voiceIsolation {
            return .voiceChat
        }
        return usesHighQualityBluetooth(
            allowingBluetooth: allowingBluetooth,
            voiceIsolation: false,
            highQualityAvailable: highQualityAvailable
        ) ? .default : .measurement
    }

    /// The category options for recording: `.mixWithOthers` keeps other apps' video and music
    /// playing, and A2DP keeps headphones in stereo while another microphone records.
    /// Bluetooth hands-free inputs are offered only when allowed; on iOS 26+ without Voice
    /// Isolation, `.bluetoothHighQualityRecording` joins `.allowBluetoothHFP` so supported
    /// AirPods record full-bandwidth audio and other headsets fall back to HFP.
    static func categoryOptions(
        allowingBluetooth: Bool,
        voiceIsolation: Bool = false,
        highQualityAvailable: Bool = systemSupportsHighQualityBluetooth
    ) -> AVAudioSession.CategoryOptions {
        var options: AVAudioSession.CategoryOptions = [
            .mixWithOthers,
            .allowBluetoothA2DP,
            .defaultToSpeaker,
        ]
        if allowingBluetooth {
            options.insert(.allowBluetoothHFP)
            if #available(iOS 26.0, *), !voiceIsolation, highQualityAvailable {
                options.insert(.bluetoothHighQualityRecording)
            }
        }
        return options
    }
}