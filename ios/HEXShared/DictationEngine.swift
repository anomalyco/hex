import Foundation

/// The speech engine Hex dictates with. Display copy lives in `displayName`; every decision
/// switches on the enum instead of comparing display strings.
nonisolated enum DictationEngine: Equatable, Sendable {
    /// Launch hasn't resolved the engine yet.
    case undecided
    /// iOS 26+ `SpeechAnalyzer` (`SpeechTranscriber` or `DictationTranscriber`).
    case appleSpeech
    /// Pre-iOS 26 on-device `SFSpeechRecognizer` (model managed by iOS, never downloaded by Hex).
    case onDeviceRecognizer
    /// FluidAudio Parakeet V2 (English).
    case parakeetV2
    /// FluidAudio Parakeet Ultra (multilingual).
    case parakeetUltra
    /// Opt-in Labs 14-language Core ML model (35 s int8_pc, auto-LID).
    case cohereNano

    var displayName: String {
        switch self {
        case .undecided: "Local speech"
        case .appleSpeech, .onDeviceRecognizer: "Apple Speech"
        case .parakeetV2: "Parakeet V2"
        case .parakeetUltra: "Parakeet Ultra"
        case .cohereNano: "Cohere Nano"
        }
    }

    var isAppleSpeech: Bool {
        self == .appleSpeech || self == .onDeviceRecognizer
    }

    /// Whether getting this engine ready downloads a model in Hex (not `SFSpeechRecognizer`,
    /// whose model iOS keeps).
    var downloads: Bool {
        self != .onDeviceRecognizer
    }

    /// Whether the keyboard's own speech preparation simply follows Hex's app engine: Apple
    /// Speech shares the same on-device model unless the keyboard can't get it
    /// (`keyboardNeedsHex`). With Parakeet in Hex the keyboard still needs Apple's model, which
    /// it dictates with until it has Parakeet loaded itself (the multilingual model's languages
    /// too: they never go to Hex).
    func keyboardSpeechFollowsApp(keyboardNeedsHex: Bool) -> Bool {
        switch self {
        case .appleSpeech, .onDeviceRecognizer:
            !keyboardNeedsHex
        case .undecided, .parakeetV2, .parakeetUltra, .cohereNano:
            false
        }
    }
}
